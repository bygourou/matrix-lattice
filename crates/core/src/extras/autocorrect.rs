//! The Autocorrect feature (W10): spelling and grammar checks of the composer text by a LanguageTool
//! server. The settings and the ignored matches are in the extras store, the API key in the keyring.
//! Text is sent only while the feature is on for the account, and only to the server of the
//! settings. The handler in `mod.rs` only dispatches here.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use url::Url;

use crate::api::extras::{
    AUTOCORRECT_DEFAULT_LANGUAGE, AUTOCORRECT_DEFAULT_SERVER, AUTOCORRECT_MAX_CHARS,
    AUTOCORRECT_MIN_CHARS, AutocorrectIgnored, AutocorrectKind, AutocorrectMatch,
    AutocorrectSettings, ComposerText, FeatureId, Secret, ServerUrl, Username,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;
use crate::ports::SecretStore;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::gif::{self, ClientSlot};
use super::store::{ExtrasStore, keyring_error};

/// Store key of the server URL.
const KEY_SERVER: &str = "autocorrect.server_url";
/// Store key of the language.
const KEY_LANGUAGE: &str = "autocorrect.language";
/// Store key of the user name.
const KEY_USERNAME: &str = "autocorrect.username";
/// Store key of the native spellcheck switch.
const KEY_NATIVE_OFF: &str = "autocorrect.native_spellcheck_off";
/// The time one check may take: a long text is slow to check on a local server.
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// The size of the largest answer of the server that is read.
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
/// The number of replacements kept per match.
const MAX_REPLACEMENTS: usize = 5;
/// The longest rule ID, in characters.
const MAX_RULE_CHARS: usize = 200;
/// The longest user name, in characters.
const MAX_USERNAME_CHARS: usize = 200;
/// The longest language code, in characters.
const MAX_LANGUAGE_CHARS: usize = 16;
/// The longest matched text that can be ignored, in characters.
const MAX_IGNORED_CHARS: usize = 500;

/// The client of a server on this machine. It never uses a system proxy: the text and the key go
/// in clear over http, and must not be handed to a proxy.
static LOCAL_CHECK_CLIENT: ClientSlot = ClientSlot::new(local_check_client);
/// The client of a remote server (https). It uses the system proxy, TLS protects the form.
static REMOTE_CHECK_CLIENT: ClientSlot = ClientSlot::new(remote_check_client);

/// The client of a server on this machine. The device proxy is never used.
fn local_check_client(_proxy: Option<&str>) -> Result<reqwest::Client, String> {
    check_client(true, None)
}

/// The client of a remote server, with the device proxy.
fn remote_check_client(proxy: Option<&str>) -> Result<reqwest::Client, String> {
    check_client(false, proxy)
}

/// Builds a check client: no redirect (the form never goes to another host), the [`CHECK_TIMEOUT`],
/// no proxy at all when `local`, otherwise the device `proxy` (see [`gif::with_proxy`]).
fn check_client(local: bool, proxy: Option<&str>) -> Result<reqwest::Client, String> {
    let user_agent = format!("{} ({})", brand::APP_NAME, brand::APP_URL);
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(CHECK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    builder = if local {
        builder.no_proxy()
    } else {
        gif::with_proxy(builder, proxy)
    };
    builder.build().map_err(|err| err.without_url().to_string())
}

/// The settings the UI sends with [`ExtrasCmd::SetAutocorrectSettings`], before they are checked.
pub(super) struct SettingsInput {
    /// The server URL as typed.
    pub(super) server_url: ServerUrl,
    /// The language as typed.
    pub(super) language: String,
    /// The user name as typed.
    pub(super) username: Username,
    /// The native spellcheck switch.
    pub(super) native_spellcheck_off: bool,
}

/// Handles `ExtrasCmd::GetAutocorrectSettings`.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.autocorrect_order.lock().await;
    let result = for_account(state, ctx, |store, secrets, user_id| {
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetAutocorrectSettings`: checks the values, stores them in one transaction,
/// then answers with the settings. Nothing is stored when a value is refused.
pub(super) async fn set(
    state: &Arc<StoreState>,
    request: RequestId,
    input: SettingsInput,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match normalized(input) {
        Ok(values) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                let native_off = if values.native_spellcheck_off {
                    "true"
                } else {
                    "false"
                };
                store.set_autocorrect_settings(&[
                    (KEY_SERVER, values.server_url.0.as_str()),
                    (KEY_LANGUAGE, values.language.as_str()),
                    (KEY_USERNAME, values.username.0.as_str()),
                    (KEY_NATIVE_OFF, native_off),
                ])?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::SetAutocorrectApiKey`: stores the trimmed key in the keyring, or deletes the
/// stored one when the key is missing or blank. Answers with the settings, which never show the key.
pub(super) async fn set_key(
    state: &Arc<StoreState>,
    request: RequestId,
    key: Option<Secret>,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let key = key
        .map(|key| key.0.trim().to_owned())
        .filter(|key| !key.is_empty());
    let result = for_account(state, ctx, move |store, secrets, user_id| {
        let name = key_name(user_id);
        match &key {
            Some(key) => secrets.set(&name, key).map_err(keyring_error)?,
            None => secrets.delete(&name).map_err(keyring_error)?,
        }
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::IgnoreAutocorrectMatch`: stores the ignored match, then answers with the
/// settings.
pub(super) async fn ignore(
    state: &Arc<StoreState>,
    request: RequestId,
    rule: String,
    text: ComposerText,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match checked_ignored(&rule, &text) {
        Ok((rule, text)) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                store.ignore_autocorrect(&rule, &text)?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::EnableAutocorrectRule` and `ExtrasCmd::DisableAutocorrectRule`: answers with
/// the settings.
pub(super) async fn set_disabled(
    state: &Arc<StoreState>,
    request: RequestId,
    rule: String,
    disabled: bool,
    ctx: &CoreCtx,
) {
    let _order = state.autocorrect_order.lock().await;
    let result = match checked_rule(&rule) {
        Ok(rule) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                store.set_autocorrect_rule_disabled(&rule, disabled)?;
                settings_now(store, secrets, user_id)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::ClearAutocorrectIgnored`: removes every ignored match, then answers with the
/// settings.
pub(super) async fn clear_ignored(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.autocorrect_order.lock().await;
    let result = for_account(state, ctx, |store, secrets, user_id| {
        store.clear_autocorrect_ignored()?;
        settings_now(store, secrets, user_id)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::CheckText`: checks the text with the server of the settings, and answers
/// with the matches the settings allow. Refused with `FeatureOff` while the feature is off, and
/// nothing is sent then. When the account changes during the check, the answer is an `Other`
/// error ("account changed") and no match is given.
pub(super) async fn check(
    state: &Arc<StoreState>,
    request: RequestId,
    text: ComposerText,
    ctx: &CoreCtx,
) {
    match check_text(state, text, ctx).await {
        Ok(matches) => ctx.emit(Event::Extras(ExtrasEvt::AutocorrectMatches {
            request,
            matches,
        })),
        Err(err) => {
            // The error names the status or the failure kind only: never the text or the key.
            tracing::warn!(error = %err, "autocorrect check failed");
            ctx.error(Area::Extras, Some(request), err.kind());
        }
    }
}

/// The check of one text, for the logged-in account. The text is sent only when the feature is on
/// and the text is of a checkable length. The key is read once, before the send. The ignored and
/// disabled lists are read again after the answer, so a match ignored meanwhile is dropped.
async fn check_text(
    state: &Arc<StoreState>,
    text: ComposerText,
    ctx: &CoreCtx,
) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let later = Arc::clone(&store);
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let (settings, key) = features::blocking(move || {
        require_feature(&store)?;
        let key = read_key(secrets.as_ref(), &user_id);
        let settings = read_settings(&store, key.is_some())?;
        Ok((settings, key))
    })
    .await?;
    still_owner(ctx, &owner)?;
    if !should_check(&text.0) {
        return Ok(Vec::new());
    }
    let base = normalize_server(&settings.server_url.0)?;
    let body = check_body(
        &text.0,
        &settings.language,
        &settings.username.0,
        key.as_deref(),
    );
    let answer = send_check(&base, body, ctx.config().proxy.as_deref()).await?;
    still_owner(ctx, &owner)?;
    let text = text.0;
    let matches = features::blocking(move || {
        require_feature(&later)?;
        let settings = read_settings(&later, false)?;
        matches_of(&text, &answer, &settings)
    })
    .await?;
    still_owner(ctx, &owner)?;
    Ok(matches)
}

/// Fails with `FeatureOff` when Autocorrect is off for the account of `store`.
fn require_feature(store: &ExtrasStore) -> Result<(), ExtrasError> {
    if store.enabled_features()?.contains(&FeatureId::Autocorrect) {
        Ok(())
    } else {
        Err(ExtrasError::FeatureOff)
    }
}

/// Posts the form to `{base}/v2/check` and returns the body of the answer. A server on this
/// machine is reached without a proxy; a remote one through the device `proxy`. A redirect is not
/// followed, so it is an error status.
async fn send_check(base: &str, body: String, proxy: Option<&str>) -> Result<Vec<u8>, ExtrasError> {
    let client = if local_server(base) {
        LOCAL_CHECK_CLIENT.get(proxy)?
    } else {
        REMOTE_CHECK_CLIENT.get(proxy)?
    };
    let response = client
        .post(format!("{base}/v2/check"))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await
        .map_err(gif::network)?;
    gif::check_status(response.status())?;
    gif::read_capped(response, MAX_ANSWER_BYTES).await
}

/// Whether the normalized server URL `base` is on this machine.
fn local_server(base: &str) -> bool {
    Url::parse(base).is_ok_and(|url| is_loopback(&url))
}

/// The matches of a server answer, kept as the settings allow, with byte offsets into `text`.
fn matches_of(
    text: &str,
    answer: &[u8],
    settings: &AutocorrectSettings,
) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
    let found = parse_matches(answer)?;
    Ok(select(text, found, settings))
}

/// The form of a check: the text, the language, and the user name and the key when they are set.
/// languagetool.org's premium API takes the key as `apiKey` next to `username`; a self-hosted
/// server (no user name) gets it as `token`, which compatible servers such as grammalocald read.
fn check_body(text: &str, language: &str, username: &str, key: Option<&str>) -> String {
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("text", text)
        .append_pair("language", language);
    if !username.is_empty() {
        form.append_pair("username", username);
    }
    if let Some(key) = key {
        let field = if username.is_empty() {
            "token"
        } else {
            "apiKey"
        };
        form.append_pair(field, key);
    }
    form.finish()
}

/// A match of the server answer, before the filters of [`select`].
#[derive(Debug, PartialEq)]
struct Raw {
    /// The start, in UTF-16 code units as the server counts them.
    offset: usize,
    /// The length, in UTF-16 code units.
    length: usize,
    /// The rule ID.
    rule: String,
    /// Spelling or grammar.
    kind: AutocorrectKind,
    /// The explanation of the server.
    message: String,
    /// The first replacements of the server.
    replacements: Vec<String>,
}

/// The matches of a server answer. Malformed matches are skipped, and a missing list is an error.
/// The error never carries the answer.
fn parse_matches(bytes: &[u8]) -> Result<Vec<Raw>, ExtrasError> {
    let answer: Value = serde_json::from_slice(bytes)
        .map_err(|_| ExtrasError::CheckerAnswer("the answer is not JSON"))?;
    let items =
        answer
            .get("matches")
            .and_then(Value::as_array)
            .ok_or(ExtrasError::CheckerAnswer(
                "the answer has no list of matches",
            ))?;
    Ok(items.iter().filter_map(parse_match).collect())
}

/// One match of the server answer. `None` when its offset or length is missing or not a number.
fn parse_match(item: &Value) -> Option<Raw> {
    let offset = usize::try_from(item.get("offset")?.as_u64()?).ok()?;
    let length = usize::try_from(item.get("length")?.as_u64()?).ok()?;
    let rule = item.get("rule");
    let rule_id = rule
        .and_then(|rule| rule.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let issue_type = rule
        .and_then(|rule| rule.get("issueType"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let category = rule
        .and_then(|rule| rule.get("category"))
        .and_then(|category| category.get("id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let message = item
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let replacements: Vec<String> = item
        .get("replacements")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.get("value").and_then(Value::as_str))
                .take(MAX_REPLACEMENTS)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(Raw {
        offset,
        length,
        rule: rule_id.to_owned(),
        kind: classify(issue_type, category),
        message: message.to_owned(),
        replacements,
    })
}

/// Spelling when the issue type is `misspelling` or the category is `TYPOS`, grammar otherwise.
fn classify(issue_type: &str, category: &str) -> AutocorrectKind {
    if issue_type == "misspelling" || category == "TYPOS" {
        AutocorrectKind::Spelling
    } else {
        AutocorrectKind::Grammar
    }
}

/// The matches to show, with byte offsets into `text`, in order. Dropped: an empty match, a match
/// of a disabled rule, a match ignored for its rule and text, a match whose offsets do not fall on
/// characters of `text`, and a match that overlaps an earlier kept one (the first by start wins).
fn select(text: &str, found: Vec<Raw>, settings: &AutocorrectSettings) -> Vec<AutocorrectMatch> {
    let disabled: HashSet<&str> = settings.disabled_rules.iter().map(String::as_str).collect();
    let ignored: HashSet<(&str, &str)> = settings
        .ignored
        .iter()
        .map(|item| (item.rule.as_str(), item.text.0.as_str()))
        .collect();
    let mut kept: Vec<AutocorrectMatch> = found
        .into_iter()
        .filter_map(|raw| {
            if raw.length == 0 || disabled.contains(raw.rule.as_str()) {
                return None;
            }
            let start = utf16_to_byte(text, raw.offset)?;
            let end = utf16_to_byte(text, raw.offset.checked_add(raw.length)?)?;
            if end <= start || ignored.contains(&(raw.rule.as_str(), &text[start..end])) {
                return None;
            }
            Some(AutocorrectMatch {
                start,
                end,
                kind: raw.kind,
                rule: raw.rule,
                message: raw.message,
                replacements: raw.replacements,
            })
        })
        .collect();
    kept.sort_by_key(|found| found.start);
    let mut last_end: Option<usize> = None;
    kept.retain(|found| {
        if last_end.is_some_and(|last| found.start < last) {
            return false;
        }
        last_end = Some(found.end);
        true
    });
    kept
}

/// The byte offset in `text` of the UTF-16 offset `units`, the unit the server counts in. `None`
/// when the offset is past the end, or inside a character (a surrogate pair).
fn utf16_to_byte(text: &str, units: usize) -> Option<usize> {
    let mut seen = 0usize;
    for (byte, ch) in text.char_indices() {
        if seen == units {
            return Some(byte);
        }
        if seen > units {
            return None;
        }
        seen += ch.len_utf16();
    }
    (seen == units).then_some(text.len())
}

/// Whether a text is checked: 3 to 20 000 characters once trimmed, and not a slash command.
fn should_check(text: &str) -> bool {
    let trimmed = text.trim();
    text.chars().count() <= AUTOCORRECT_MAX_CHARS
        && trimmed.chars().count() >= AUTOCORRECT_MIN_CHARS
        && !text.trim_start().starts_with('/')
}

/// The server URL as the checks use it: no trailing `/`, no `/v2` path (the check adds it). Its
/// scheme is `https`, or `http` for a server on this machine only. No user name, password, query
/// or fragment.
fn normalize_server(raw: &str) -> Result<String, ExtrasError> {
    let trimmed = raw.trim();
    if trimmed.trim_matches('/').is_empty() {
        return Err(ExtrasError::InvalidAutocorrect("the server URL is empty"));
    }
    let mut url = Url::parse(trimmed)
        .map_err(|_| ExtrasError::InvalidAutocorrect("the server URL is not a URL"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ExtrasError::InvalidAutocorrect(
            "the server URL must not carry a user name or a password",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ExtrasError::InvalidAutocorrect(
            "the server URL must not have a query or a fragment",
        ));
    }
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(&url) => {}
        "http" => {
            return Err(ExtrasError::InvalidAutocorrect(
                "only a server on this machine may use http://",
            ));
        }
        _ => {
            return Err(ExtrasError::InvalidAutocorrect(
                "the server URL must start with https:// or http://",
            ));
        }
    }
    let path = url.path().trim_end_matches('/');
    let path = path
        .strip_suffix("/v2")
        .unwrap_or(path)
        .trim_end_matches('/')
        .to_owned();
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Whether the host of `url` is this machine: `localhost`, a loopback address, or an IPv4-mapped
/// loopback address (`[::ffff:127.0.0.1]`). A name that only starts with them is not.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| mapped.is_loopback())
        }
        None => false,
    }
}

/// The language code: `auto` when empty, otherwise letters, digits, `-` or `_`.
fn normalize_language(raw: &str) -> Result<String, ExtrasError> {
    let language = raw.trim();
    if language.is_empty() {
        return Ok(AUTOCORRECT_DEFAULT_LANGUAGE.to_owned());
    }
    let valid = language.chars().count() <= MAX_LANGUAGE_CHARS
        && language
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if valid {
        Ok(language.to_owned())
    } else {
        Err(ExtrasError::InvalidAutocorrect(
            "the language is not a language code",
        ))
    }
}

/// The settings with their values checked and trimmed.
fn normalized(input: SettingsInput) -> Result<SettingsInput, ExtrasError> {
    let server_url = normalize_server(&input.server_url.0)?;
    let language = normalize_language(&input.language)?;
    let username = input.username.0.trim().to_owned();
    if username.chars().count() > MAX_USERNAME_CHARS {
        return Err(ExtrasError::InvalidAutocorrect("the user name is too long"));
    }
    Ok(SettingsInput {
        server_url: ServerUrl(server_url),
        language,
        username: Username(username),
        native_spellcheck_off: input.native_spellcheck_off,
    })
}

/// A rule ID, trimmed: it must not be empty nor too long.
fn checked_rule(raw: &str) -> Result<String, ExtrasError> {
    let rule = raw.trim();
    if rule.is_empty() {
        Err(ExtrasError::InvalidAutocorrect("the rule ID is empty"))
    } else if rule.chars().count() > MAX_RULE_CHARS {
        Err(ExtrasError::InvalidAutocorrect("the rule ID is too long"))
    } else {
        Ok(rule.to_owned())
    }
}

/// The rule and the matched text of an ignored match: the text is kept as it is, it must not be
/// blank nor too long.
fn checked_ignored(rule: &str, text: &ComposerText) -> Result<(String, String), ExtrasError> {
    let rule = checked_rule(rule)?;
    if text.0.trim().is_empty() {
        Err(ExtrasError::InvalidAutocorrect("the ignored text is empty"))
    } else if text.0.chars().count() > MAX_IGNORED_CHARS {
        Err(ExtrasError::InvalidAutocorrect(
            "the ignored text is too long",
        ))
    } else {
        Ok((rule, text.0.clone()))
    }
}

/// The keyring entry of the LanguageTool key of `user_id`.
fn key_name(user_id: &str) -> String {
    format!("{user_id}/languagetool-api-key")
}

/// The API key of `user_id`, read once: `None` when none is stored, when it is empty, or when the
/// keyring cannot be read. An unreadable keyring means no key: a local server still checks. The
/// failure is logged at debug level, never with the key or the text.
fn read_key(secrets: &dyn SecretStore, user_id: &str) -> Option<String> {
    match secrets.get(&key_name(user_id)) {
        Ok(key) => key.filter(|key| !key.is_empty()),
        Err(err) => {
            tracing::debug!(error = %err, "LanguageTool key unreadable: checking without a key");
            None
        }
    }
}

/// The settings of the account, with the defaults for the values never stored. `has_api_key` is
/// given by the caller, who read the key once.
fn read_settings(
    store: &ExtrasStore,
    has_api_key: bool,
) -> Result<AutocorrectSettings, ExtrasError> {
    let server_url = store
        .autocorrect_setting(KEY_SERVER)?
        .unwrap_or_else(|| AUTOCORRECT_DEFAULT_SERVER.to_owned());
    let language = store
        .autocorrect_setting(KEY_LANGUAGE)?
        .unwrap_or_else(|| AUTOCORRECT_DEFAULT_LANGUAGE.to_owned());
    let username = store.autocorrect_setting(KEY_USERNAME)?.unwrap_or_default();
    let native_spellcheck_off = store
        .autocorrect_setting(KEY_NATIVE_OFF)?
        .is_some_and(|value| value == "true");
    let ignored = store
        .autocorrect_ignored()?
        .into_iter()
        .map(|(rule, text)| AutocorrectIgnored {
            rule,
            text: ComposerText(text),
        })
        .collect();
    let disabled_rules = store.autocorrect_disabled_rules()?;
    Ok(AutocorrectSettings {
        server_url: ServerUrl(server_url),
        language,
        username: Username(username),
        native_spellcheck_off,
        has_api_key,
        ignored,
        disabled_rules,
    })
}

/// The settings of the account, the key read from the keyring for `has_api_key` only: the key
/// itself never leaves the keyring.
fn settings_now(
    store: &ExtrasStore,
    secrets: &dyn SecretStore,
    user_id: &str,
) -> Result<AutocorrectSettings, ExtrasError> {
    read_settings(store, read_key(secrets, user_id).is_some())
}

/// Runs `f` on a blocking thread with the store and the keyring of the logged-in account. Fails
/// with `NoAccount` when nobody is logged in, and with `AccountChanged` when the account changed
/// during the work: the answer must not go to another account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &dyn SecretStore, &str) -> Result<T, ExtrasError> + Send + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let secrets = Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let value = features::blocking(move || f(&store, secrets.as_ref(), &user_id)).await?;
    still_owner(ctx, &owner)?;
    Ok(value)
}

/// Fails with `AccountChanged` when the logged-in account is no longer `owner`.
fn still_owner(ctx: &CoreCtx, owner: &str) -> Result<(), ExtrasError> {
    if features::logged_in_user(ctx).as_deref() == Some(owner) {
        Ok(())
    } else {
        Err(ExtrasError::AccountChanged)
    }
}

/// Emits the settings after a change or a read, or the error the UI can show.
fn answer(request: RequestId, result: Result<AutocorrectSettings, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(settings) => ctx.emit(Event::Extras(ExtrasEvt::AutocorrectSettings {
            request,
            settings,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests;

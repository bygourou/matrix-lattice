//! 2.17 Account notification rules: the default mode of direct and group chats, the mention,
//! invite and call rules, the keywords, and the email notifications. The rules are read from
//! and written to the account push rules; email notifications are email pushers.

use matrix_sdk::Client;
use matrix_sdk::notification_settings::{
    IsEncrypted, IsOneToOne, NotificationSettings, RoomNotificationMode,
};
use matrix_sdk::ruma::api::client::push::{
    EmailPusherData, PusherIds, PusherInit, PusherKind, get_pushers,
};
use matrix_sdk::ruma::push::{PredefinedOverrideRuleId, PredefinedUnderrideRuleId, RuleKind};

use crate::api::rooms::{
    AccountNotificationSettings, ChatCategory, NotifyMode, NotifyRule, RoomsEvt,
};
use crate::api::{Event, RequestId};
use crate::ctx::CoreCtx;

use super::{RoomsError, report};

/// Pusher app id of email notifications (Element's value).
const EMAIL_APP_ID: &str = "m.email";
/// Language of the email notifications.
const PUSHER_LANG: &str = "en";
/// The error for a default mode of `Default`: an account has no default of that kind.
const DEFAULT_IS_NOT_A_MODE: &str = "default is not a valid account mode";
/// The error for a default mode of `Mute`: the SDK writes no actions for it, as for mentions
/// only, so it would not mute anything.
const MUTE_IS_NOT_A_MODE: &str = "mute is not a valid account mode";

/// Answers `RoomsEvt::NotificationSettings`.
pub(super) async fn get(request: RequestId, ctx: &CoreCtx) {
    match read_settings(ctx).await {
        Ok(settings) => ctx.emit(Event::Rooms(RoomsEvt::NotificationSettings {
            request,
            settings,
        })),
        Err(err) => {
            tracing::warn!(error = %err, "account notification settings read failed");
            report(request, &err, ctx);
        }
    }
}

/// Sets the default mode of one kind of chat. Answers `RoomsEvt::ActionDone`.
///
/// Two writes, unencrypted then encrypted, with no rollback: if the second fails, the first
/// stays applied and the error is reported, so the UI re-reads the settings after an error.
/// Setting a default also re-enables the underride rule when it is disabled.
pub(super) async fn set_default_mode(
    request: RequestId,
    category: ChatCategory,
    mode: NotifyMode,
    ctx: &CoreCtx,
) {
    let outcome = write_default_mode(category, mode, ctx).await;
    answer(request, outcome, ctx);
}

/// Turns one rule on or off. Answers `RoomsEvt::ActionDone`.
pub(super) async fn set_rule(request: RequestId, rule: NotifyRule, enabled: bool, ctx: &CoreCtx) {
    let outcome = write_rule(rule, enabled, ctx).await;
    answer(request, outcome, ctx);
}

/// Adds a keyword that notifies. Answers `RoomsEvt::ActionDone`.
pub(super) async fn add_keyword(request: RequestId, keyword: String, ctx: &CoreCtx) {
    let outcome = write_keyword(&keyword, true, ctx).await;
    answer(request, outcome, ctx);
}

/// Removes a keyword. Answers `RoomsEvt::ActionDone`.
pub(super) async fn remove_keyword(request: RequestId, keyword: String, ctx: &CoreCtx) {
    let outcome = write_keyword(&keyword, false, ctx).await;
    answer(request, outcome, ctx);
}

/// Turns email notifications on or off for an address. Answers `RoomsEvt::ActionDone`.
pub(super) async fn set_email(request: RequestId, email: String, enabled: bool, ctx: &CoreCtx) {
    let outcome = write_email(&email, enabled, ctx).await;
    answer(request, outcome, ctx);
}

/// Emits `ActionDone`, or reports the failure.
fn answer(request: RequestId, outcome: Result<(), RoomsError>, ctx: &CoreCtx) {
    match outcome {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "account notification change failed");
            report(request, &err, ctx);
        }
    }
}

/// The logged-in client.
fn logged_in(ctx: &CoreCtx) -> Result<Client, RoomsError> {
    ctx.client().ok_or(RoomsError::NotLoggedIn)
}

/// Maps a notification settings failure, which carries only its text.
fn sdk_error(err: impl std::fmt::Display) -> RoomsError {
    RoomsError::Sdk(err.to_string())
}

/// The category's chats: one-to-one chats are the rooms with exactly two members.
fn one_to_one(category: ChatCategory) -> IsOneToOne {
    match category {
        ChatCategory::DirectMessages => IsOneToOne::Yes,
        ChatCategory::GroupChats => IsOneToOne::No,
    }
}

/// Reads the whole account settings.
async fn read_settings(ctx: &CoreCtx) -> Result<AccountNotificationSettings, RoomsError> {
    let client = logged_in(ctx)?;
    let settings = client.notification_settings().await;
    let email_addresses = email_addresses(&client).await?;

    let mut keywords: Vec<String> = settings.enabled_keywords().await.into_iter().collect();
    keywords.sort();

    Ok(AccountNotificationSettings {
        // The unencrypted default is the one reported; the encrypted one is set alongside it.
        direct_messages: default_mode(&settings, ChatCategory::DirectMessages).await,
        group_chats: default_mode(&settings, ChatCategory::GroupChats).await,
        user_mentions: rule_enabled(&settings, NotifyRule::UserMentions).await,
        room_mentions: rule_enabled(&settings, NotifyRule::RoomMentions).await,
        invites: rule_enabled(&settings, NotifyRule::Invites).await,
        calls: rule_enabled(&settings, NotifyRule::Calls).await,
        keywords,
        email_addresses,
    })
}

/// The default mode of a category, for unencrypted rooms.
async fn default_mode(settings: &NotificationSettings, category: ChatCategory) -> NotifyMode {
    let mode = settings
        .get_default_room_notification_mode(IsEncrypted::No, one_to_one(category))
        .await;
    from_sdk(mode)
}

/// Whether a rule is on. A rule the server does not define is off.
async fn rule_enabled(settings: &NotificationSettings, rule: NotifyRule) -> bool {
    let (kind, rule_id) = rule_of(rule);
    settings
        .is_push_rule_enabled(kind, rule_id)
        .await
        .unwrap_or(false)
}

/// The push rule behind a toggle.
fn rule_of(rule: NotifyRule) -> (RuleKind, &'static str) {
    match rule {
        NotifyRule::UserMentions => (
            RuleKind::Override,
            PredefinedOverrideRuleId::IsUserMention.as_str(),
        ),
        NotifyRule::RoomMentions => (
            RuleKind::Override,
            PredefinedOverrideRuleId::IsRoomMention.as_str(),
        ),
        NotifyRule::Invites => (
            RuleKind::Override,
            PredefinedOverrideRuleId::InviteForMe.as_str(),
        ),
        NotifyRule::Calls => (
            RuleKind::Underride,
            PredefinedUnderrideRuleId::Call.as_str(),
        ),
    }
}

/// The addresses of the email pushers, sorted.
async fn email_addresses(client: &Client) -> Result<Vec<String>, RoomsError> {
    let response = client
        .send(get_pushers::v3::Request::new())
        .await
        .map_err(RoomsError::Http)?;
    let mut addresses: Vec<String> = response
        .pushers
        .into_iter()
        .filter(|pusher| {
            matches!(pusher.kind, PusherKind::Email(_)) && pusher.ids.app_id == EMAIL_APP_ID
        })
        .map(|pusher| pusher.ids.pushkey)
        .collect();
    addresses.sort();
    Ok(addresses)
}

/// Sets the default mode for the encrypted and the unencrypted rooms of a category.
async fn write_default_mode(
    category: ChatCategory,
    mode: NotifyMode,
    ctx: &CoreCtx,
) -> Result<(), RoomsError> {
    let mode = to_sdk(mode)?;
    let settings = logged_in(ctx)?.notification_settings().await;
    for is_encrypted in [IsEncrypted::No, IsEncrypted::Yes] {
        settings
            .set_default_room_notification_mode(is_encrypted, one_to_one(category), mode)
            .await
            .map_err(sdk_error)?;
    }
    Ok(())
}

/// Turns one rule on or off.
async fn write_rule(rule: NotifyRule, enabled: bool, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let settings = logged_in(ctx)?.notification_settings().await;
    let (kind, rule_id) = rule_of(rule);
    settings
        .set_push_rule_enabled(kind, rule_id, enabled)
        .await
        .map_err(sdk_error)
}

/// Adds or removes a keyword, trimmed. A blank keyword is refused.
async fn write_keyword(keyword: &str, add: bool, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let keyword = trimmed(keyword, "keyword is empty")?;
    let settings = logged_in(ctx)?.notification_settings().await;
    if add {
        settings
            .add_keyword(keyword.to_owned())
            .await
            .map_err(sdk_error)
    } else {
        settings.remove_keyword(keyword).await.map_err(sdk_error)
    }
}

/// Registers or deletes the email pusher of an address, trimmed.
async fn write_email(email: &str, enabled: bool, ctx: &CoreCtx) -> Result<(), RoomsError> {
    let address = trimmed(email, "email address is empty")?;
    let pusher = logged_in(ctx)?.pusher();
    if enabled {
        let init = PusherInit {
            ids: PusherIds::new(address.to_owned(), EMAIL_APP_ID.to_owned()),
            kind: PusherKind::Email(EmailPusherData::new()),
            app_display_name: brand::APP_NAME.to_owned(),
            device_display_name: brand::APP_NAME.to_owned(),
            profile_tag: None,
            lang: PUSHER_LANG.to_owned(),
        };
        pusher
            .set(init.into(), true)
            .await
            .map_err(RoomsError::from_sdk)
    } else {
        pusher
            .delete(PusherIds::new(address.to_owned(), EMAIL_APP_ID.to_owned()))
            .await
            .map_err(RoomsError::from_sdk)
    }
}

/// The text without surrounding spaces; an error when nothing is left.
fn trimmed<'a>(text: &'a str, empty: &str) -> Result<&'a str, RoomsError> {
    let text = text.trim();
    if text.is_empty() {
        Err(RoomsError::Sdk(empty.to_owned()))
    } else {
        Ok(text)
    }
}

/// The SDK mode of a contract mode that an account default can take. `Default` and `Mute`
/// are refused: an account default is all messages or mentions only.
fn to_sdk(mode: NotifyMode) -> Result<RoomNotificationMode, RoomsError> {
    match mode {
        NotifyMode::Default => Err(RoomsError::Sdk(DEFAULT_IS_NOT_A_MODE.to_owned())),
        NotifyMode::AllMessages => Ok(RoomNotificationMode::AllMessages),
        NotifyMode::MentionsOnly => Ok(RoomNotificationMode::MentionsAndKeywordsOnly),
        NotifyMode::Mute => Err(RoomsError::Sdk(MUTE_IS_NOT_A_MODE.to_owned())),
    }
}

/// Maps the SDK mode to the contract's. A user-defined mode is never `Default`.
fn from_sdk(mode: RoomNotificationMode) -> NotifyMode {
    match mode {
        RoomNotificationMode::AllMessages => NotifyMode::AllMessages,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotifyMode::MentionsOnly,
        RoomNotificationMode::Mute => NotifyMode::Mute,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A mock server, a logged-in client synced with `account` as account data, and a core
    /// context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness() -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "account_data": { "events": [account_rules()] },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// Push rules: user mentions on, room mentions, invites and calls off, the message rule
    /// notifies and the one-to-one rule only mentions; keywords `alpha` and `beta` on, `gamma` off.
    fn account_rules() -> Value {
        json!({
            "type": "m.push_rules",
            "content": { "global": {
                "override": [
                    { "rule_id": ".m.rule.is_user_mention", "default": true, "enabled": true,
                      "actions": ["notify"] },
                    { "rule_id": ".m.rule.is_room_mention", "default": true, "enabled": false,
                      "conditions": [], "actions": ["notify"] },
                    { "rule_id": ".m.rule.invite_for_me", "default": true, "enabled": false,
                      "conditions": [], "actions": ["notify"] },
                ],
                "content": [
                    { "rule_id": "alpha", "default": false, "enabled": true, "pattern": "alpha",
                      "actions": ["notify"] },
                    { "rule_id": "beta", "default": false, "enabled": true, "pattern": "beta",
                      "actions": ["notify"] },
                    { "rule_id": "gamma", "default": false, "enabled": false, "pattern": "gamma",
                      "actions": ["notify"] },
                ],
                "sender": [],
                "room": [],
                "underride": [
                    { "rule_id": ".m.rule.message", "default": true, "enabled": true,
                      "conditions": [], "actions": ["notify"] },
                    { "rule_id": ".m.rule.encrypted", "default": true, "enabled": true,
                      "conditions": [], "actions": ["notify"] },
                    { "rule_id": ".m.rule.room_one_to_one", "default": true, "enabled": true,
                      "conditions": [], "actions": [] },
                    { "rule_id": ".m.rule.encrypted_room_one_to_one", "default": true,
                      "enabled": true, "conditions": [], "actions": [] },
                    { "rule_id": ".m.rule.call", "default": true, "enabled": false,
                      "conditions": [], "actions": ["notify"] },
                ],
            } },
        })
    }

    /// The request an event answers, if it answers one.
    fn request_of(evt: &Event) -> Option<RequestId> {
        match evt {
            Event::Rooms(RoomsEvt::NotificationSettings { request, .. })
            | Event::Rooms(RoomsEvt::ActionDone { request }) => Some(*request),
            Event::Error { request, .. } => *request,
            _ => None,
        }
    }

    async fn answer_to(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
        await_event(rx, TIMEOUT, |evt| request_of(evt) == Some(request)).await
    }

    #[tokio::test]
    async fn get_reads_rules_keywords_and_email_pushers() {
        let mut h = harness().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/pushers"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "pushers": [
                { "pushkey": "me@example.org", "kind": "email", "app_id": "m.email",
                  "app_display_name": "Lattice", "device_display_name": "Lattice",
                  "lang": "en", "data": {} },
                { "pushkey": "key", "kind": "http", "app_id": "app",
                  "app_display_name": "App", "device_display_name": "Dev", "lang": "en",
                  "data": { "url": "https://push.example.org" } },
                { "pushkey": "other@example.org", "kind": "email", "app_id": "other.app",
                  "app_display_name": "Other", "device_display_name": "Other", "lang": "en",
                  "data": {} },
            ] })),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        get(request, &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::NotificationSettings {
                request,
                settings: AccountNotificationSettings {
                    direct_messages: NotifyMode::MentionsOnly,
                    group_chats: NotifyMode::AllMessages,
                    user_mentions: true,
                    room_mentions: false,
                    invites: false,
                    calls: false,
                    keywords: vec!["alpha".to_owned(), "beta".to_owned()],
                    // The email pusher of another app is not an address of ours.
                    email_addresses: vec!["me@example.org".to_owned()],
                },
            }))
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_group_default_all_messages_sets_notify_and_sound() {
        let mut h = harness().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/underride/\.m\.rule\.(message|encrypted)/actions$",
            ))
            .and(body_partial_json(json!({
                "actions": ["notify", { "set_tweak": "sound", "value": "default" }],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(2)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_default_mode(
            request,
            ChatCategory::GroupChats,
            NotifyMode::AllMessages,
            &h.ctx,
        )
        .await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_default_mode_rejects_mute_without_writing() {
        let mut h = harness().await;
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/.*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_default_mode(
            request,
            ChatCategory::DirectMessages,
            NotifyMode::Mute,
            &h.ctx,
        )
        .await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: crate::api::Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other(MUTE_IS_NOT_A_MODE.to_owned()),
            })
        );
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_rule_puts_the_enabled_flag_of_each_rule() {
        let mut h = harness().await;
        // The rule, its push rule path, and the value written.
        let cases = [
            (
                NotifyRule::UserMentions,
                "override/.m.rule.is_user_mention",
                false,
            ),
            (
                NotifyRule::RoomMentions,
                "override/.m.rule.is_room_mention",
                true,
            ),
            (NotifyRule::Calls, "underride/.m.rule.call", true),
        ];
        for (_, route, enabled) in cases {
            Mock::given(method("PUT"))
                .and(path_regex(format!(
                    r"^/_matrix/client/v3/pushrules/global/{}/enabled$",
                    regex_escape(route)
                )))
                .and(body_partial_json(json!({ "enabled": enabled })))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .expect(1)
                .mount(h.server.server())
                .await;
        }

        for (rule, _, enabled) in cases {
            let request = RequestId::next();
            set_rule(request, rule, enabled, &h.ctx).await;
            let got = answer_to(&mut h.rx, request).await;
            assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        }
        h.server.server().verify().await;
    }

    /// Escapes the dots of a rule path for a regex.
    fn regex_escape(route: &str) -> String {
        route.replace('.', r"\.")
    }

    #[tokio::test]
    async fn set_default_mode_sets_encrypted_and_unencrypted_rules() {
        let mut h = harness().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/underride/\.m\.rule\.(encrypted_)?room_one_to_one/actions$",
            ))
            .and(body_partial_json(json!({ "actions": [] })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(2)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_default_mode(
            request,
            ChatCategory::DirectMessages,
            NotifyMode::MentionsOnly,
            &h.ctx,
        )
        .await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_default_mode_rejects_default() {
        let mut h = harness().await;
        let request = RequestId::next();

        set_default_mode(
            request,
            ChatCategory::GroupChats,
            NotifyMode::Default,
            &h.ctx,
        )
        .await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: crate::api::Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other(DEFAULT_IS_NOT_A_MODE.to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn set_rule_enables_invites() {
        let mut h = harness().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/override/\.m\.rule\.invite_for_me/enabled$",
            ))
            .and(body_partial_json(json!({ "enabled": true })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_rule(request, NotifyRule::Invites, true, &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn add_keyword_puts_a_trimmed_content_rule() {
        let mut h = harness().await;
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/content/.*$",
            ))
            .and(body_partial_json(json!({ "pattern": "delta" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        add_keyword(request, "  delta ".to_owned(), &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn add_blank_keyword_is_refused() {
        let mut h = harness().await;
        let request = RequestId::next();

        add_keyword(request, "   ".to_owned(), &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: crate::api::Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Other("keyword is empty".to_owned()),
            })
        );
    }

    #[tokio::test]
    async fn set_email_enabled_appends_an_email_pusher() {
        let mut h = harness().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/pushers/set"))
            .and(body_partial_json(json!({
                "kind": "email",
                "app_id": "m.email",
                "pushkey": "me@example.org",
                "append": true,
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_email(request, "me@example.org".to_owned(), true, &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }

    #[tokio::test]
    async fn set_email_disabled_deletes_the_email_pusher() {
        let mut h = harness().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/pushers/set"))
            .and(body_partial_json(json!({
                "app_id": "m.email",
                "pushkey": "me@example.org",
                "kind": null,
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(h.server.server())
            .await;
        let request = RequestId::next();

        set_email(request, "me@example.org".to_owned(), false, &h.ctx).await;

        let got = answer_to(&mut h.rx, request).await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        h.server.server().verify().await;
    }
}

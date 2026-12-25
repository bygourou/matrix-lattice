use std::path::Path;
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::json;
use tokio::sync::broadcast;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::api::ErrorKind;
use crate::api::ExtrasCmd;
use crate::ctx::AreaHandler;
use crate::extras::ExtrasHandler;
use crate::test_util::{self, await_event};

/// The answer of a server that found `helo` (misspelled) in `helo world`.
fn one_match() -> Value {
    json!({
        "matches": [{
            "message": "Possible spelling mistake found.",
            "offset": 0,
            "length": 4,
            "rule": {
                "id": "MORFOLOGIK_RULE_EN_US",
                "issueType": "misspelling",
                "category": {"id": "TYPOS", "name": "Possible Typo"}
            },
            "replacements": [{"value": "hello"}, {"value": "help"}]
        }]
    })
}

/// Settings with no ignored matches and no disabled rules.
fn settings(language: &str) -> AutocorrectSettings {
    AutocorrectSettings {
        server_url: ServerUrl(AUTOCORRECT_DEFAULT_SERVER.to_owned()),
        language: language.to_owned(),
        username: Username(String::new()),
        native_spellcheck_off: false,
        has_api_key: false,
        ignored: Vec::new(),
        disabled_rules: Vec::new(),
    }
}

/// A raw match of the given offset, length and rule, for the filters.
fn raw(offset: usize, length: usize, rule: &str) -> Raw {
    Raw {
        offset,
        length,
        rule: rule.to_owned(),
        kind: AutocorrectKind::Grammar,
        message: String::new(),
        replacements: Vec::new(),
    }
}

/// One check of `text` at `base`: the form, the send, the answer.
async fn check_at(
    base: &str,
    text: &str,
    key: Option<&str>,
    settings: &AutocorrectSettings,
) -> Result<Vec<AutocorrectMatch>, ExtrasError> {
    let body = check_body(text, &settings.language, &settings.username.0, key);
    let answer = send_check(base, body, None).await?;
    matches_of(text, &answer, settings)
}

#[test]
fn normalize_server_strips_the_slash_and_the_v2_path() {
    assert_eq!(
        normalize_server("http://127.0.0.1:8091").unwrap(),
        "http://127.0.0.1:8091"
    );
    assert_eq!(
        normalize_server("http://127.0.0.1:8091/").unwrap(),
        "http://127.0.0.1:8091"
    );
    assert_eq!(
        normalize_server("  https://lt.example.org/v2/  ").unwrap(),
        "https://lt.example.org"
    );
    assert_eq!(
        normalize_server("https://lt.example.org/api/v2").unwrap(),
        "https://lt.example.org/api"
    );
}

#[test]
fn normalize_server_takes_tabs_and_newlines_around_the_url_away() {
    assert_eq!(
        normalize_server("\thttp://127.0.0.1:8091/\n").unwrap(),
        "http://127.0.0.1:8091"
    );
}

#[test]
fn normalize_server_refuses_an_empty_url() {
    assert!(matches!(
        normalize_server("  /  "),
        Err(ExtrasError::InvalidAutocorrect(_))
    ));
}

#[test]
fn normalize_server_allows_http_only_on_this_machine() {
    assert!(normalize_server("http://localhost:8091").is_ok());
    assert!(normalize_server("http://[::1]:8091").is_ok());
    assert!(normalize_server("http://[::ffff:127.0.0.1]:8091").is_ok());
    assert!(matches!(
        normalize_server("http://lt.example.org"),
        Err(ExtrasError::InvalidAutocorrect(_))
    ));
    assert!(matches!(
        normalize_server("ftp://127.0.0.1"),
        Err(ExtrasError::InvalidAutocorrect(_))
    ));
}

#[test]
fn http_is_refused_for_names_and_addresses_that_only_look_local() {
    for spoof in [
        "http://127.0.0.1.evil.com:8091",
        "http://localhost.evil.com:8091",
        "http://0.0.0.0:8091",
        "http://[::ffff:10.0.0.1]:8091",
    ] {
        assert!(
            matches!(
                normalize_server(spoof),
                Err(ExtrasError::InvalidAutocorrect(_))
            ),
            "{spoof} must not be taken for this machine"
        );
    }
}

#[test]
fn normalize_server_refuses_credentials_and_queries() {
    assert!(normalize_server("https://user:pw@lt.example.org").is_err());
    assert!(normalize_server("https://lt.example.org/?key=1").is_err());
}

#[test]
fn normalize_language_defaults_to_auto_and_checks_the_code() {
    assert_eq!(normalize_language("").unwrap(), "auto");
    assert_eq!(normalize_language(" en-US ").unwrap(), "en-US");
    assert!(normalize_language("fr; drop").is_err());
}

#[test]
fn misspellings_and_typos_are_spelling_the_rest_is_grammar() {
    assert_eq!(classify("misspelling", ""), AutocorrectKind::Spelling);
    assert_eq!(classify("", "TYPOS"), AutocorrectKind::Spelling);
    assert_eq!(classify("grammar", "GRAMMAR"), AutocorrectKind::Grammar);
    assert_eq!(classify("", ""), AutocorrectKind::Grammar);
}

#[test]
fn a_text_is_checked_between_three_and_twenty_thousand_characters() {
    assert!(should_check("hello there"));
    assert!(!should_check("hi"));
    assert!(!should_check("   "));
    assert!(!should_check("/shrug hello"));
    assert!(!should_check(&"a".repeat(AUTOCORRECT_MAX_CHARS + 1)));
    assert!(should_check(&"a".repeat(AUTOCORRECT_MAX_CHARS)));
}

#[test]
fn utf16_offsets_map_to_byte_offsets_and_refuse_a_split_character() {
    // "a" is one unit and one byte; the emoji is two units and four bytes.
    let text = "a\u{1F600}b";
    assert_eq!(utf16_to_byte(text, 0), Some(0));
    assert_eq!(utf16_to_byte(text, 1), Some(1));
    assert_eq!(utf16_to_byte(text, 2), None, "inside the emoji");
    assert_eq!(utf16_to_byte(text, 3), Some(5));
    assert_eq!(utf16_to_byte(text, 4), Some(6));
    assert_eq!(utf16_to_byte(text, 5), None, "past the end");
}

#[test]
fn select_keeps_the_match_with_byte_offsets_after_an_emoji() {
    let text = "\u{1F600} tes";
    // "tes" starts at unit 3 (emoji 2 units, space 1 unit).
    let found = vec![raw(3, 3, "FR_SPELL")];
    let kept = select(text, found, &settings("fr"));
    assert_eq!(kept.len(), 1);
    assert_eq!(&text[kept[0].start..kept[0].end], "tes");
}

#[test]
fn select_drops_empty_disabled_ignored_and_out_of_range_matches() {
    let text = "Ceci est un tes. Il pleut teh pill.";
    let found = vec![
        raw(12, 3, "FR_SPELL"),
        raw(0, 4, "UPPERCASE"),
        raw(26, 3, "FR_SPELL"),
        raw(5, 0, "EMPTY"),
        raw(500, 2, "OUT"),
    ];
    let kept = select(text, found, &settings("fr"));
    let rules: Vec<&str> = kept.iter().map(|m| m.rule.as_str()).collect();
    assert_eq!(rules, ["UPPERCASE", "FR_SPELL", "FR_SPELL"]);

    let mut disabled = settings("fr");
    disabled.disabled_rules = vec!["UPPERCASE".to_owned()];
    let kept = select(
        text,
        vec![raw(12, 3, "FR_SPELL"), raw(0, 4, "UPPERCASE")],
        &disabled,
    );
    assert_eq!(kept.len(), 1);

    let mut ignored = settings("fr");
    ignored.ignored = vec![AutocorrectIgnored {
        rule: "FR_SPELL".to_owned(),
        text: ComposerText("tes".to_owned()),
    }];
    let kept = select(
        text,
        vec![raw(12, 3, "FR_SPELL"), raw(26, 3, "FR_SPELL")],
        &ignored,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0].start, 26,
        "the ignored word for the same rule is dropped"
    );
}

#[test]
fn select_drops_a_match_that_overlaps_an_earlier_one_and_keeps_the_first() {
    let text = "abcdefgh";
    // "abcde" (0..5) and "defg" (3..7) overlap: the one that starts first is kept.
    let found = vec![raw(3, 4, "LATER"), raw(0, 5, "FIRST"), raw(6, 2, "AFTER")];

    let kept = select(text, found, &settings("en"));

    let rules: Vec<&str> = kept.iter().map(|m| m.rule.as_str()).collect();
    assert_eq!(rules, ["FIRST", "AFTER"]);
}

#[test]
fn parse_matches_reads_the_server_fields_and_skips_malformed_ones() {
    let mut answer = one_match();
    answer["matches"]
        .as_array_mut()
        .unwrap()
        .push(json!({"message": "no offset"}));
    let bytes = serde_json::to_vec(&answer).unwrap();

    let found = parse_matches(&bytes).unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].offset, 0);
    assert_eq!(found[0].length, 4);
    assert_eq!(found[0].rule, "MORFOLOGIK_RULE_EN_US");
    assert_eq!(found[0].kind, AutocorrectKind::Spelling);
    assert_eq!(found[0].replacements, ["hello", "help"]);
}

#[test]
fn parse_matches_refuses_an_answer_without_a_list() {
    assert!(matches!(
        parse_matches(b"{\"software\": {}}"),
        Err(ExtrasError::CheckerAnswer(_))
    ));
    assert!(matches!(
        parse_matches(b"<html>"),
        Err(ExtrasError::CheckerAnswer(_))
    ));
}

#[test]
fn check_body_sends_the_user_name_and_the_key_only_when_set() {
    let bare = check_body("helo world", "auto", "", None);
    assert!(bare.contains("text=helo+world"), "{bare}");
    assert!(bare.contains("language=auto"), "{bare}");
    assert!(!bare.contains("username"), "{bare}");
    assert!(!bare.contains("apiKey"), "{bare}");

    let full = check_body("helo", "fr", "alice", Some("secret-key"));
    assert!(full.contains("username=alice"), "{full}");
    assert!(full.contains("apiKey=secret-key"), "{full}");

    // A self-hosted server (no user name) gets the key as `token`.
    let hosted = check_body("helo", "fr", "", Some("secret-key"));
    assert!(hosted.contains("token=secret-key"), "{hosted}");
    assert!(!hosted.contains("apiKey"), "{hosted}");
}

#[test]
fn the_key_name_is_per_account() {
    assert_eq!(
        format!("@alice:example.org/{KEY_NAME}"),
        "@alice:example.org/languagetool-api-key"
    );
}

#[tokio::test]
async fn check_posts_the_text_and_reads_the_matches() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .and(body_string_contains("text=helo+world"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
        .mount(&server)
        .await;

    let matches = check_at(&server.uri(), "helo world", None, &settings("auto"))
        .await
        .unwrap();

    assert_eq!(matches.len(), 1);
    assert_eq!((matches[0].start, matches[0].end), (0, 4));
    assert_eq!(matches[0].kind, AutocorrectKind::Spelling);
    assert_eq!(matches[0].replacements, ["hello", "help"]);
}

#[tokio::test]
async fn check_sends_the_key_when_one_is_set() {
    let server = MockServer::start().await;
    // Only a request with the key is answered: without it the server would answer 404.
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .and(body_string_contains("token=secret-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
        .mount(&server)
        .await;

    let matches = check_at(
        &server.uri(),
        "helo world",
        Some("secret-key"),
        &settings("auto"),
    )
    .await
    .unwrap();

    assert_eq!(matches.len(), 1);
}

#[tokio::test]
async fn check_refuses_an_error_status() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let err = check_at(&server.uri(), "helo world", None, &settings("auto"))
        .await
        .unwrap_err();

    assert!(matches!(err, ExtrasError::Http(500)), "{err:?}");
}

#[tokio::test]
async fn check_does_not_follow_a_redirect_to_another_host() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "http://example.invalid/"),
        )
        .mount(&server)
        .await;

    let err = send_check(&server.uri(), "text=helo".to_owned(), None)
        .await
        .unwrap_err();

    assert!(matches!(err, ExtrasError::Http(302)), "{err:?}");
}

#[tokio::test]
async fn check_refuses_an_answer_over_the_cap() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b' '; MAX_ANSWER_BYTES + 1]))
        .mount(&server)
        .await;

    let err = send_check(&server.uri(), "text=helo".to_owned(), None)
        .await
        .unwrap_err();

    assert!(matches!(err, ExtrasError::TooLarge), "{err:?}");
}

#[tokio::test]
async fn check_on_this_machine_never_uses_the_proxy() {
    // A device proxy is set, but the server is on loopback: the form goes to the server, and
    // the proxy (which expects no request, checked when it is dropped) gets none.
    let proxy = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&proxy)
        .await;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"matches":[]}"#))
        .expect(1)
        .mount(&server)
        .await;

    let answer = send_check(&server.uri(), "text=helo".to_owned(), Some(&proxy.uri())).await;

    assert!(answer.is_ok(), "{answer:?}");
}

#[tokio::test]
async fn a_non_json_answer_is_refused_and_its_body_is_not_in_the_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>secret-body-text</html>"))
        .mount(&server)
        .await;

    let err = check_at(&server.uri(), "helo world", None, &settings("auto"))
        .await
        .unwrap_err();

    assert!(matches!(err, ExtrasError::CheckerAnswer(_)), "{err:?}");
    let shown = format!("{err} {err:?}");
    assert!(!shown.contains("secret-body-text"), "{shown}");
}

/// A context in `dir` with the in-memory fakes of `test_util`.
/// A check through the `/v2` form of the server URL (as the QA setup types it) reaches `/v2/check`
/// and answers with the matches.
#[tokio::test]
async fn check_text_through_a_v2_url_answers_with_the_matches() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
        .mount(&server_mock)
        .await;
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();
    enable_autocorrect(&handler, &ctx, &mut rx).await;
    let set = RequestId::next();
    let url = format!("{}/v2", server_mock.uri());
    send(&handler, &ctx, &mut rx, point_at(set, &url), set).await;

    let check = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::CheckText {
            request: check,
            text: ComposerText("helo world".to_owned()),
        },
        check,
    )
    .await;
    let Some(Event::Extras(ExtrasEvt::AutocorrectMatches { matches, .. })) = answer else {
        panic!("no matches answer: {answer:?}");
    };
    assert_eq!(matches.len(), 1);
}

/// A server error on a check is answered as an error carrying its status, and no matches.
#[tokio::test]
async fn check_text_answers_a_server_error_with_its_status() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"error": "check failed"})))
        .mount(&server_mock)
        .await;
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();
    enable_autocorrect(&handler, &ctx, &mut rx).await;
    let set = RequestId::next();
    let url = format!("{}/v2", server_mock.uri());
    send(&handler, &ctx, &mut rx, point_at(set, &url), set).await;

    let check = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::CheckText {
            request: check,
            text: ComposerText("teh cat".to_owned()),
        },
        check,
    )
    .await;
    assert!(
        matches!(
            &answer,
            Some(Event::Error { kind: ErrorKind::Other(message), .. }) if message == "HTTP status 500"
        ),
        "{answer:?}"
    );
}

fn new_ctx(dir: &Path) -> (CoreCtx, broadcast::Receiver<Event>) {
    let (events, rx) = broadcast::channel(64);
    (CoreCtx::new(test_util::test_config(dir), events), rx)
}

/// The answer to `request`: a settings or matches answer, or an error carrying the request.
async fn next_answer(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Option<Event> {
    await_event(rx, Duration::from_secs(30), move |evt| match evt {
        Event::Extras(ExtrasEvt::AutocorrectSettings { request: r, .. }) => *r == request,
        Event::Extras(ExtrasEvt::AutocorrectMatches { request: r, .. }) => *r == request,
        Event::Error {
            request: Some(r), ..
        } => *r == request,
        _ => false,
    })
    .await
}

/// Handles `cmd` and returns its answer.
async fn send(
    handler: &ExtrasHandler,
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
    cmd: ExtrasCmd,
    request: RequestId,
) -> Option<Event> {
    handler.handle(cmd, ctx).await;
    next_answer(rx, request).await
}

/// Turns the Autocorrect feature on for the logged-in account.
async fn enable_autocorrect(
    handler: &ExtrasHandler,
    ctx: &CoreCtx,
    rx: &mut broadcast::Receiver<Event>,
) {
    let set = RequestId::next();
    handler
        .handle(
            ExtrasCmd::SetFeature {
                request: set,
                feature: FeatureId::Autocorrect,
                enabled: true,
            },
            ctx,
        )
        .await;
    let answer = await_event(rx, Duration::from_secs(30), move |evt| {
        matches!(
            evt,
            Event::Extras(ExtrasEvt::Features {
                request: Some(r), ..
            }) if *r == set
        )
    })
    .await;
    assert!(answer.is_some(), "the feature was not set");
}

/// The settings command that points the account at `url`, answered to `request`.
fn point_at(request: RequestId, url: &str) -> ExtrasCmd {
    ExtrasCmd::SetAutocorrectSettings {
        request,
        server_url: ServerUrl(url.to_owned()),
        language: "en-US".to_owned(),
        username: Username(String::new()),
        native_spellcheck_off: false,
    }
}

#[tokio::test]
async fn check_text_is_refused_while_the_feature_is_off_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server_mock = MockServer::start().await;
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();
    let set = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        point_at(set, &server_mock.uri()),
        set,
    )
    .await;
    assert!(matches!(
        answer,
        Some(Event::Extras(ExtrasEvt::AutocorrectSettings { .. }))
    ));

    let check = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::CheckText {
            request: check,
            text: ComposerText("helo world".to_owned()),
        },
        check,
    )
    .await;

    assert!(
        matches!(answer, Some(Event::Error { kind, .. }) if kind == ExtrasError::FeatureOff.kind())
    );
    assert!(
        server_mock
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
}

#[tokio::test]
async fn check_text_answers_with_the_server_matches_and_drops_the_ignored_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(ResponseTemplate::new(200).set_body_json(one_match()))
        .mount(&server_mock)
        .await;
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();
    enable_autocorrect(&handler, &ctx, &mut rx).await;
    let set = RequestId::next();
    send(
        &handler,
        &ctx,
        &mut rx,
        point_at(set, &server_mock.uri()),
        set,
    )
    .await;

    let check = RequestId::next();
    let first = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::CheckText {
            request: check,
            text: ComposerText("helo world".to_owned()),
        },
        check,
    )
    .await;
    let Some(Event::Extras(ExtrasEvt::AutocorrectMatches { matches, .. })) = first else {
        panic!("no matches answer: {first:?}");
    };
    assert_eq!(matches.len(), 1);

    let ignore = RequestId::next();
    send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::IgnoreAutocorrectMatch {
            request: ignore,
            rule: "MORFOLOGIK_RULE_EN_US".to_owned(),
            text: ComposerText("helo".to_owned()),
        },
        ignore,
    )
    .await;

    let again = RequestId::next();
    let second = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::CheckText {
            request: again,
            text: ComposerText("helo world".to_owned()),
        },
        again,
    )
    .await;
    let Some(Event::Extras(ExtrasEvt::AutocorrectMatches { matches, .. })) = second else {
        panic!("no matches answer: {second:?}");
    };
    assert!(matches.is_empty(), "the ignored match came back");
}

#[tokio::test]
async fn an_account_switch_during_a_check_answers_account_changed_with_no_match() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v2/check"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(one_match())
                .set_delay(Duration::from_millis(300)),
        )
        .mount(&server_mock)
        .await;
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();
    enable_autocorrect(&handler, &ctx, &mut rx).await;
    let set = RequestId::next();
    send(
        &handler,
        &ctx,
        &mut rx,
        point_at(set, &server_mock.uri()),
        set,
    )
    .await;
    let other = server
        .client_builder()
        .logged_in_with_token(
            "token".to_owned(),
            matrix_sdk::ruma::OwnedUserId::try_from("@bob:localhost").unwrap(),
            matrix_sdk::ruma::OwnedDeviceId::from("BOBDEVICE"),
        )
        .build()
        .await;

    let check = RequestId::next();
    let command = ExtrasCmd::CheckText {
        request: check,
        text: ComposerText("helo world".to_owned()),
    };
    let switch = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        ctx.set_client(Some(other));
    };
    tokio::join!(handler.handle(command, &ctx), switch);

    match next_answer(&mut rx, check).await {
        Some(Event::Error { kind, .. }) => {
            assert_eq!(kind, ErrorKind::Other("account changed".to_owned()));
        }
        other => panic!("no account-changed error: {other:?}"),
    }
}

#[tokio::test]
async fn the_key_is_stored_in_the_keyring_and_only_its_presence_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();

    let read = RequestId::next();
    let defaults = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::GetAutocorrectSettings { request: read },
        read,
    )
    .await;
    let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = defaults else {
        panic!("no settings answer: {defaults:?}");
    };
    assert_eq!(settings.server_url.0, AUTOCORRECT_DEFAULT_SERVER);
    assert_eq!(settings.language, "auto");
    assert!(!settings.has_api_key);

    let set = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::SetAutocorrectApiKey {
            request: set,
            key: Some(Secret("lt-secret-key".to_owned())),
        },
        set,
    )
    .await;

    let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = answer else {
        panic!("no settings answer: {answer:?}");
    };
    assert!(settings.has_api_key);
    let line = format!("{settings:?}");
    assert!(!line.contains("lt-secret-key"), "{line}");
    let owner = features::logged_in_user(&ctx).unwrap();
    let secrets = ctx.secrets();
    assert_eq!(
        secrets
            .get(&format!("{owner}/{KEY_NAME}"))
            .unwrap()
            .as_deref(),
        Some("lt-secret-key")
    );
}

#[tokio::test]
async fn settings_with_an_unsafe_server_are_refused_and_nothing_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let (ctx, mut rx) = new_ctx(dir.path());
    let server = MatrixMockServer::new().await;
    ctx.set_client(Some(server.client_builder().build().await));
    let handler = ExtrasHandler::default();

    let set = RequestId::next();
    let answer = send(
        &handler,
        &ctx,
        &mut rx,
        point_at(set, "http://lt.example.org"),
        set,
    )
    .await;

    assert!(matches!(answer, Some(Event::Error { .. })), "{answer:?}");
    let read = RequestId::next();
    let defaults = send(
        &handler,
        &ctx,
        &mut rx,
        ExtrasCmd::GetAutocorrectSettings { request: read },
        read,
    )
    .await;
    let Some(Event::Extras(ExtrasEvt::AutocorrectSettings { settings, .. })) = defaults else {
        panic!("no settings answer: {defaults:?}");
    };
    assert_eq!(settings.server_url.0, AUTOCORRECT_DEFAULT_SERVER);
}

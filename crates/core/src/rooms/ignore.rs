//! Ignored users: the `m.ignored_user_list` account data, read from and written to the server.
//! Ignored users' events are hidden by the SDK's sync processing.
//!
//! The SDK's own `ignore_user` and `account_data` read the local store, which a write does not
//! update. So the list is fetched from the server each time, and changed by a read-modify-write
//! under a process-wide lock.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use matrix_sdk::Client;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::events::ignored_user_list::{IgnoredUser, IgnoredUserListEventContent};

use crate::api::rooms::RoomsEvt;
use crate::api::{Event, RequestId, UserId};
use crate::ctx::CoreCtx;

use super::{RoomsError, report, report_command};

/// Serialises the read-modify-write of the ignored list, so two commands cannot overwrite each
/// other's change.
static IGNORE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// Answers `RoomsEvt::IgnoredUsers`, sorted by user ID.
pub(super) async fn list(request: RequestId, ctx: &CoreCtx) {
    match read_ignored(ctx).await {
        Ok(users) => ctx.emit(Event::Rooms(RoomsEvt::IgnoredUsers { request, users })),
        Err(err) => {
            tracing::warn!(error = %err, "ignored users read failed");
            report(request, &err, ctx);
        }
    }
}

/// Ignores a user. Answers `RoomsEvt::ActionDone`.
pub(super) async fn ignore(request: RequestId, user: UserId, ctx: &CoreCtx) {
    match change_ignore(ctx, &user, true).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "ignore user failed");
            report_command(request, &err, ctx);
        }
    }
}

/// Stops ignoring a user. Answers `RoomsEvt::ActionDone`.
pub(super) async fn unignore(request: RequestId, user: UserId, ctx: &CoreCtx) {
    match change_ignore(ctx, &user, false).await {
        Ok(()) => ctx.emit(Event::Rooms(RoomsEvt::ActionDone { request })),
        Err(err) => {
            tracing::warn!(error = %err, "unignore user failed");
            report_command(request, &err, ctx);
        }
    }
}

/// The ignored users of the account, sorted. No account data means no ignored user.
async fn read_ignored(ctx: &CoreCtx) -> Result<Vec<UserId>, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let users = fetch_ignored(&client).await?;
    Ok(users.keys().map(|id| UserId::from(id.as_str())).collect())
}

/// The ignored list as the server holds it. A 404 (no account data yet) is an empty list.
async fn fetch_ignored(client: &Client) -> Result<BTreeMap<OwnedUserId, IgnoredUser>, RoomsError> {
    let Some(raw) = client
        .account()
        .fetch_account_data(GlobalAccountDataEventType::IgnoredUserList)
        .await
        .map_err(RoomsError::from_sdk)?
    else {
        return Ok(BTreeMap::new());
    };
    let content: IgnoredUserListEventContent =
        serde_json::from_str(raw.json().get()).map_err(|err| RoomsError::Sdk(err.to_string()))?;
    Ok(content.ignored_users)
}

/// Adds or removes the user in the server's ignored list, and writes the list back when it
/// changed. Adding a user who is already ignored, or removing one who is not, writes nothing.
async fn change_ignore(ctx: &CoreCtx, user: &UserId, ignore: bool) -> Result<(), RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    let id = OwnedUserId::try_from(user.as_str())
        .map_err(|_| RoomsError::Sdk("invalid user id".to_owned()))?;
    let lock = IGNORE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    let mut users = fetch_ignored(&client).await?;
    let changed = if ignore {
        users.insert(id, IgnoredUser::default()).is_none()
    } else {
        users.remove(&id).is_some()
    };
    if !changed {
        return Ok(());
    }
    client
        .account()
        .set_account_data(IgnoredUserListEventContent::new(users))
        .await
        .map_err(RoomsError::from_sdk)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::api::{Area, ErrorKind};
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A mock server, a logged-in client, and a core context on it.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    /// The server's copy of the ignored list: a PUT replaces it, a GET answers it, and a GET
    /// before any content is a 404, as the spec has it.
    #[derive(Clone)]
    struct ListServer(Arc<Mutex<Option<Value>>>);

    impl Respond for ListServer {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let mut stored = self.0.lock().unwrap();
            if request.method == "PUT" {
                *stored = request.body_json().ok();
                return ResponseTemplate::new(200).set_body_json(json!({}));
            }
            match stored.as_ref() {
                Some(content) => ResponseTemplate::new(200).set_body_json(content),
                None => ResponseTemplate::new(404)
                    .set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "no data" })),
            }
        }
    }

    /// Mounts the account data endpoint, starting from `account` (`None` for no account data).
    async fn harness(account: Option<Value>) -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(path_regex(r"/account_data/m\.ignored_user_list$"))
            .respond_with(ListServer(Arc::new(Mutex::new(account))))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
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

    /// The `m.ignored_user_list` content, ignoring `users`.
    fn ignored_list(users: &[&str]) -> Value {
        let ignored: serde_json::Map<String, Value> = users
            .iter()
            .map(|user| ((*user).to_owned(), json!({})))
            .collect();
        json!({ "ignored_users": ignored })
    }

    /// The user IDs of every ignored list sent to the server, in the order they were sent.
    async fn sent_lists(server: &MatrixMockServer) -> Vec<Vec<String>> {
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        requests
            .iter()
            .filter(|req| {
                req.method == "PUT"
                    && req
                        .url
                        .path()
                        .ends_with("/account_data/m.ignored_user_list")
            })
            .map(|req| {
                let body: Value = req.body_json().unwrap_or_default();
                body["ignored_users"]
                    .as_object()
                    .map(|users| users.keys().cloned().collect())
                    .unwrap_or_default()
            })
            .collect()
    }

    #[tokio::test]
    async fn ignore_puts_the_ignored_list() {
        let mut h = harness(Some(ignored_list(&["@carol:localhost"]))).await;
        let request = RequestId::next();

        ignore(request, UserId::from("@bob:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        assert_eq!(
            sent_lists(&h.server).await,
            vec![vec![
                "@bob:localhost".to_owned(),
                "@carol:localhost".to_owned()
            ]]
        );
    }

    #[tokio::test]
    async fn ignore_twice_keeps_both_users() {
        let mut h = harness(None).await;
        let first = RequestId::next();
        let second = RequestId::next();

        ignore(first, UserId::from("@alice:localhost"), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == first)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::ActionDone { request: first }))
        );

        ignore(second, UserId::from("@bob:localhost"), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == second)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::ActionDone { request: second }))
        );
        assert_eq!(
            sent_lists(&h.server).await,
            vec![
                vec!["@alice:localhost".to_owned()],
                vec!["@alice:localhost".to_owned(), "@bob:localhost".to_owned()],
            ]
        );
    }

    #[tokio::test]
    async fn ignore_then_unignore_puts_empty_list() {
        let mut h = harness(None).await;
        let first = RequestId::next();
        let second = RequestId::next();

        ignore(first, UserId::from("@alice:localhost"), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == first)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::ActionDone { request: first }))
        );

        unignore(second, UserId::from("@alice:localhost"), &h.ctx).await;
        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == second)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::ActionDone { request: second }))
        );
        assert_eq!(
            sent_lists(&h.server).await,
            vec![vec!["@alice:localhost".to_owned()], Vec::<String>::new()]
        );
    }

    #[tokio::test]
    async fn unignore_puts_the_list_without_the_user() {
        let mut h = harness(Some(ignored_list(&["@bob:localhost", "@carol:localhost"]))).await;
        let request = RequestId::next();

        unignore(request, UserId::from("@bob:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        assert_eq!(
            sent_lists(&h.server).await,
            vec![vec!["@carol:localhost".to_owned()]]
        );
    }

    #[tokio::test]
    async fn unignore_absent_user_answers_without_put() {
        let mut h = harness(Some(ignored_list(&["@carol:localhost"]))).await;
        let request = RequestId::next();

        unignore(request, UserId::from("@bob:localhost"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::ActionDone { request: got }) if *got == request)
        })
        .await;
        assert_eq!(got, Some(Event::Rooms(RoomsEvt::ActionDone { request })));
        assert!(sent_lists(&h.server).await.is_empty());
    }

    #[tokio::test]
    async fn ignore_invalid_user_reports_other() {
        let mut h = harness(None).await;
        let request = RequestId::next();

        ignore(request, UserId::from("not a user"), &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert!(
            matches!(
                got,
                Some(Event::Error {
                    kind: ErrorKind::Other(_),
                    ..
                })
            ),
            "unexpected answer: {got:?}"
        );
        assert!(sent_lists(&h.server).await.is_empty());
    }

    #[tokio::test]
    async fn get_ignored_users_lists_sorted() {
        let mut h = harness(Some(ignored_list(&[
            "@carol:localhost",
            "@alice:localhost",
            "@bob:localhost",
        ])))
        .await;
        let request = RequestId::next();

        list(request, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::IgnoredUsers { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::IgnoredUsers {
                request,
                users: vec![
                    UserId::from("@alice:localhost"),
                    UserId::from("@bob:localhost"),
                    UserId::from("@carol:localhost"),
                ],
            }))
        );
    }

    #[tokio::test]
    async fn get_ignored_users_empty_without_account_data() {
        let mut h = harness(None).await;
        let request = RequestId::next();

        list(request, &h.ctx).await;

        let got = await_event(&mut h.rx, TIMEOUT, |evt| {
            matches!(evt, Event::Rooms(RoomsEvt::IgnoredUsers { request: got, .. }) if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Rooms(RoomsEvt::IgnoredUsers {
                request,
                users: Vec::new(),
            }))
        );
    }

    #[tokio::test]
    async fn logged_out_answers_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let request = RequestId::next();

        list(request, &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, |evt| {
            matches!(evt, Event::Error { area: Area::Rooms, request: Some(got), .. } if *got == request)
        })
        .await;
        assert_eq!(
            got,
            Some(Event::Error {
                area: Area::Rooms,
                request: Some(request),
                kind: ErrorKind::Auth,
            })
        );
    }
}

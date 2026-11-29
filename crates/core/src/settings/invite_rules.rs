//! Who can invite the user (W16.2): Element's "Allow users to invite you to rooms" switch.
//!
//! Two account data types, read and written the way element-web does
//! (`InviteRulesAccountSettings.tsx`, `BlockInvitesConfigController.ts`,
//! `InviteRulesConfigController.ts`):
//!
//! - `m.invite_permission_config` (MSC4380, `default_action: "block"`), used when the server has
//!   the feature `org.matrix.msc4380.stable`. Blocking is preferred over MSC4155 when both exist.
//! - `org.matrix.msc4155.invite_permission_config` (`blocked_users` holding `"*"`), used when the
//!   server has the feature `org.matrix.msc4155`.
//!
//! The server enforces the block. Element does not hide blocked invites on the client, so this
//! module does not either. Allowing clears both rules, as Element does.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use matrix_sdk::Client;
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::api::FeatureFlag;
use matrix_sdk::ruma::events::{AnyGlobalAccountDataEvent, GlobalAccountDataEventType};
use matrix_sdk::ruma::serde::Raw;
use serde_json::{Map, Value};

use crate::api::{Event, SettingsEvt};
use crate::ctx::CoreCtx;

use super::SettingsError;

/// The stable rule (MSC4380).
const STABLE_TYPE: &str = "m.invite_permission_config";
/// The MSC4155 rule.
const MSC4155_TYPE: &str = "org.matrix.msc4155.invite_permission_config";
/// The server feature that enables the stable rule.
const MSC4380_FEATURE: &str = "org.matrix.msc4380.stable";
/// The server feature that enables the MSC4155 rule.
const MSC4155_FEATURE: &str = "org.matrix.msc4155";
/// The `blocked_users` entry that blocks every invite.
const BLOCK_ALL: &str = "*";
/// Key of the sync task in [`CoreCtx::replace_task`].
const TASK_KEY: &str = "settings.invite_rules";

/// What the server supports and the state of the switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rules {
    /// Whether the server supports at least one invite rule.
    pub(super) supported: bool,
    /// Whether every invite is blocked.
    pub(super) block_all: bool,
}

/// Which invite rules the server supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Support {
    /// The stable rule (MSC4380).
    stable: bool,
    /// The MSC4155 rule.
    msc4155: bool,
}

/// Reads the switch from the server (not the local store), for the settings tab.
pub(super) async fn read(client: &Client) -> Result<Rules, SettingsError> {
    let support = support(client).await?;
    let (stable, msc4155) = contents(client, false).await?;
    Ok(Rules {
        supported: support.stable || support.msc4155,
        block_all: block_all(support, &stable, &msc4155),
    })
}

/// Blocks (`block`) or allows every invite. Returns whether the server content changed.
/// Read-merge-write against the server: unknown keys of both rules are kept.
pub(super) async fn write(client: &Client, block: bool) -> Result<bool, SettingsError> {
    let support = support(client).await?;
    if !(support.stable || support.msc4155) {
        return Err(SettingsError::Unsupported);
    }
    let (mut stable, mut msc4155) = contents(client, false).await?;
    // Blocking uses the rule the server supports, the stable one first; allowing clears both.
    let (stable_changed, msc4155_changed) = if block {
        if support.stable {
            (set_stable_block(&mut stable, true), false)
        } else {
            (false, set_msc4155_block(&mut msc4155, true))
        }
    } else {
        (
            set_stable_block(&mut stable, false),
            set_msc4155_block(&mut msc4155, false),
        )
    };
    // Only the rules that changed are sent.
    if stable_changed {
        put(client, STABLE_TYPE, stable).await?;
    }
    if msc4155_changed {
        put(client, MSC4155_TYPE, msc4155).await?;
    }
    Ok(stable_changed || msc4155_changed)
}

/// Whether the server supports each invite rule (cached by the SDK after the first answer).
async fn support(client: &Client) -> Result<Support, SettingsError> {
    let features = client
        .unstable_features()
        .await
        .map_err(|err| SettingsError::Server(matrix_sdk::Error::Http(Box::new(err))))?;
    Ok(Support {
        stable: features.contains(&FeatureFlag::from(MSC4380_FEATURE)),
        msc4155: features.contains(&FeatureFlag::from(MSC4155_FEATURE)),
    })
}

/// Both rules' contents: from the server when `local` is false, from the store when true.
async fn contents(
    client: &Client,
    local: bool,
) -> Result<(Map<String, Value>, Map<String, Value>), SettingsError> {
    Ok((
        content(client, STABLE_TYPE, local).await?,
        content(client, MSC4155_TYPE, local).await?,
    ))
}

/// One rule's content as an object; an absent rule is an empty object.
async fn content(
    client: &Client,
    event_type: &str,
    local: bool,
) -> Result<Map<String, Value>, SettingsError> {
    let event_type = GlobalAccountDataEventType::from(event_type.to_owned());
    let raw = if local {
        client.account().account_data_raw(event_type).await?
    } else {
        client.account().fetch_account_data(event_type).await?
    };
    match raw {
        None => Ok(Map::new()),
        Some(raw) => raw
            .deserialize_as_unchecked()
            .map_err(|err| SettingsError::Malformed(err.to_string())),
    }
}

/// Sends one rule's content (replacing the account data of that type).
async fn put(
    client: &Client,
    event_type: &str,
    content: Map<String, Value>,
) -> Result<(), SettingsError> {
    let json = serde_json::value::to_raw_value(&Value::Object(content))
        .map_err(|err| SettingsError::Malformed(err.to_string()))?;
    let event_type = GlobalAccountDataEventType::from(event_type.to_owned());
    client
        .account()
        .set_account_data_raw(event_type, Raw::from_json(json))
        .await?;
    Ok(())
}

/// Whether every invite is blocked, by the rules the server supports.
fn block_all(support: Support, stable: &Map<String, Value>, msc4155: &Map<String, Value>) -> bool {
    (support.stable && block_stable(stable)) || (support.msc4155 && blocks_all(msc4155))
}

/// Whether the stable rule blocks invites.
fn block_stable(content: &Map<String, Value>) -> bool {
    content.get("default_action").and_then(Value::as_str) == Some("block")
}

/// Whether the MSC4155 rule blocks every invite.
fn blocks_all(content: &Map<String, Value>) -> bool {
    blocked_users(content).iter().any(|user| user == BLOCK_ALL)
}

/// The `blocked_users` of an MSC4155 rule (empty when absent or malformed).
fn blocked_users(content: &Map<String, Value>) -> Vec<String> {
    content
        .get("blocked_users")
        .and_then(Value::as_array)
        .map(|users| {
            users
                .iter()
                .filter_map(|user| user.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Sets the stable rule to block (`default_action: "block"`) or allow (the key removed).
/// Returns whether it changed. Other keys of the content are kept.
fn set_stable_block(content: &mut Map<String, Value>, block: bool) -> bool {
    if block_stable(content) == block {
        return false;
    }
    if block {
        content.insert("default_action".to_owned(), Value::from("block"));
    } else {
        content.remove("default_action");
    }
    true
}

/// Sets the MSC4155 rule to block (`"*"` added to `blocked_users`) or allow (removed).
/// Returns whether it changed. Other users and keys are kept.
fn set_msc4155_block(content: &mut Map<String, Value>, block: bool) -> bool {
    if blocks_all(content) == block {
        return false;
    }
    let mut users = blocked_users(content);
    if block {
        users.push(BLOCK_ALL.to_owned());
    } else {
        users.retain(|user| user != BLOCK_ALL);
    }
    content.insert(
        "blocked_users".to_owned(),
        Value::Array(users.into_iter().map(Value::from).collect()),
    );
    true
}

/// Remembers the last state the UI was told, so one change is announced once: by the write
/// that made it, or by the sync echo of that write, whichever comes first.
#[derive(Debug, Default)]
pub(super) struct InviteSync {
    /// The sync task is running (started once).
    started: AtomicBool,
    /// The last `block_all` the UI was given.
    last: Mutex<Option<bool>>,
    /// The echo handler of the current client.
    attached: Mutex<Option<Attachment>>,
}

impl InviteSync {
    /// Starts the task that follows the client and its echoes. Runs once.
    pub(super) fn ensure_started(self: &Arc<Self>, ctx: &CoreCtx) {
        if self.started.swap(true, Ordering::AcqRel) {
            return;
        }
        let task = tokio::spawn(run(Arc::clone(self), ctx.clone()));
        ctx.replace_task(TASK_KEY, task.abort_handle());
    }

    /// Records `block_all` as the UI's state. Returns whether it differs from the last one.
    pub(super) fn record(&self, block_all: bool) -> bool {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *last != Some(block_all);
        *last = Some(block_all);
        changed
    }

    /// Registers the echo handler on `client`; dropping the attachment removes it.
    fn attach(self: &Arc<Self>, client: &Client, ctx: &CoreCtx) -> Attachment {
        let (sync, ctx, reader) = (Arc::clone(self), ctx.clone(), client.clone());
        let handle = client.add_event_handler(move |raw: Raw<AnyGlobalAccountDataEvent>| {
            let (sync, ctx, reader) = (Arc::clone(&sync), ctx.clone(), reader.clone());
            async move { sync.on_echo(&ctx, &reader, &raw).await }
        });
        Attachment {
            client: client.clone(),
            handle: Some(handle),
        }
    }

    /// Handles a global account data event from sync: when it is one of the two rules, the
    /// new state is read from the store (already updated) and announced if it changed.
    async fn on_echo(&self, ctx: &CoreCtx, client: &Client, raw: &Raw<AnyGlobalAccountDataEvent>) {
        let kind = raw.get_field::<String>("type").ok().flatten();
        if !matches!(kind.as_deref(), Some(STABLE_TYPE | MSC4155_TYPE)) {
            return;
        }
        match read_local(client).await {
            Ok(rules) => self.announce(ctx, rules.block_all),
            Err(err) => tracing::warn!(error = %err, "invite rules echo could not be read"),
        }
    }

    /// Emits `InviteRulesChanged` when `block_all` is new to the UI.
    pub(super) fn announce(&self, ctx: &CoreCtx, block_all: bool) {
        if self.record(block_all) {
            ctx.emit(Event::Settings(SettingsEvt::InviteRulesChanged {
                block_all,
            }));
        }
    }
}

/// The state from the local store, for echoes (no request).
async fn read_local(client: &Client) -> Result<Rules, SettingsError> {
    let support = support(client).await?;
    let (stable, msc4155) = contents(client, true).await?;
    Ok(Rules {
        supported: support.stable || support.msc4155,
        block_all: block_all(support, &stable, &msc4155),
    })
}

/// Follows the logged-in client: attaches the echo handler to each client, and drops it when
/// the client changes (logout). Ends when the core is gone.
async fn run(sync: Arc<InviteSync>, ctx: CoreCtx) {
    // The handler of the attachment holds `sync`, and `sync` holds the attachment: the task
    // must detach it whenever it ends, an abort at core stop included, or the handler keeps
    // the context (and the core's event sender) alive.
    let _detach = DetachOnDrop(Arc::clone(&sync));
    let mut changes = ctx.client_changes();
    loop {
        let current = changes.borrow_and_update().clone();
        let attachment = current.map(|client| sync.attach(&client, &ctx));
        *sync.attached.lock().unwrap_or_else(PoisonError::into_inner) = attachment;
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Drops the attached echo handler of its [`InviteSync`] when the sync task ends.
struct DetachOnDrop(Arc<InviteSync>);

impl Drop for DetachOnDrop {
    fn drop(&mut self) {
        let attached = self
            .0
            .attached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(attached);
    }
}

/// The echo handler of one client. Dropping it unregisters the handler.
struct Attachment {
    /// The client the handler belongs to.
    client: Client,
    /// The registration to remove on drop.
    handle: Option<EventHandlerHandle>,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment").finish_non_exhaustive()
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.client.remove_event_handler(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, Respond, ResponseTemplate};

    use crate::api::{Area, RequestId, SettingsCmd};
    use crate::ctx::AreaHandler;
    use crate::settings::SettingsHandler;
    use crate::test_util::{self, await_event};

    use super::*;

    /// The rules on the mock homeserver, by event type.
    #[derive(Clone, Default)]
    struct Stored(Arc<Mutex<BTreeMap<String, Value>>>);

    impl Stored {
        fn get(&self, kind: &str) -> Option<Value> {
            self.0.lock().unwrap().get(kind).cloned()
        }

        fn put(&self, kind: &str, content: Value) {
            self.0.lock().unwrap().insert(kind.to_owned(), content);
        }
    }

    /// Answers the account data endpoint of the two rules: GET serves the stored content, PUT
    /// stores the body.
    struct Account {
        stored: Stored,
        put: bool,
    }

    impl Respond for Account {
        fn respond(&self, request: &Request) -> ResponseTemplate {
            let kind = request
                .url
                .path()
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            if self.put {
                let content: Value = serde_json::from_slice(&request.body).unwrap();
                self.stored.put(&kind, content);
                return ResponseTemplate::new(200).set_body_json(json!({}));
            }
            match self.stored.get(&kind) {
                Some(content) => ResponseTemplate::new(200).set_body_json(content),
                None => ResponseTemplate::new(404).set_body_json(json!({
                    "errcode": "M_NOT_FOUND",
                    "error": "Account data not found"
                })),
            }
        }
    }

    /// A logged-in client whose server supports `features` and stores `stored` (by type).
    async fn setup(
        features: &[&'static str],
        stored: &[(&str, Value)],
    ) -> (MatrixMockServer, Client, Stored) {
        let server = MatrixMockServer::new().await;
        let mut versions = server.mock_versions();
        for feature in features {
            versions = versions.with_feature(feature, true);
        }
        versions.ok().mount().await;
        let state = Stored::default();
        for (kind, content) in stored {
            state.put(kind, content.clone());
        }
        for put in [true, false] {
            Mock::given(method(if put { "PUT" } else { "GET" }))
                .and(path_regex(
                    r"^/_matrix/client/v3/user/[^/]+/account_data/(m\.invite_permission_config|org\.matrix\.msc4155\.invite_permission_config)$",
                ))
                .respond_with(Account {
                    stored: state.clone(),
                    put,
                })
                .mount(server.server())
                .await;
        }
        // No cached versions: the features come from the mocked `/versions`.
        let client = server.client_builder().no_server_versions().build().await;
        (server, client, state)
    }

    /// The core context on `client`, and its event receiver.
    fn core(dir: &tempfile::TempDir, client: Client) -> (CoreCtx, broadcast::Receiver<Event>) {
        let (events, rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        (ctx, rx)
    }

    /// Runs one command through the settings handler and returns the events it emitted.
    async fn run_cmd(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        cmd: SettingsCmd,
    ) -> Vec<Event> {
        SettingsHandler::default().handle(cmd, ctx).await;
        let mut events = Vec::new();
        while let Ok(evt) = rx.try_recv() {
            events.push(evt);
        }
        events
    }

    #[test]
    fn stable_rule_blocks_only_with_block_action() {
        assert!(block_stable(
            json!({"default_action": "block"}).as_object().unwrap()
        ));
        assert!(!block_stable(
            json!({"default_action": "allow"}).as_object().unwrap()
        ));
        assert!(!block_stable(json!({}).as_object().unwrap()));
    }

    #[test]
    fn msc4155_rule_blocks_only_with_star() {
        assert!(blocks_all(
            json!({"blocked_users": ["@a:x", "*"]}).as_object().unwrap()
        ));
        assert!(!blocks_all(
            json!({"blocked_users": ["@a:x"]}).as_object().unwrap()
        ));
        assert!(!blocks_all(
            json!({"blocked_users": "*"}).as_object().unwrap()
        ));
    }

    #[test]
    fn block_all_ignores_rules_the_server_does_not_support() {
        let blocking = json!({"default_action": "block"});
        let star = json!({"blocked_users": ["*"]});
        let stable_only = Support {
            stable: true,
            msc4155: false,
        };
        let msc4155_only = Support {
            stable: false,
            msc4155: true,
        };
        let (blocking, star) = (blocking.as_object().unwrap(), star.as_object().unwrap());
        let empty = Map::new();
        assert!(block_all(stable_only, blocking, &empty));
        assert!(!block_all(stable_only, &empty, star));
        assert!(block_all(msc4155_only, &empty, star));
        assert!(!block_all(msc4155_only, blocking, &empty));
    }

    #[test]
    fn set_stable_block_keeps_other_keys() {
        let mut content = json!({"default_action": "allow", "other": 1})
            .as_object()
            .unwrap()
            .clone();
        assert!(set_stable_block(&mut content, true));
        assert_eq!(
            content,
            json!({"default_action": "block", "other": 1})
                .as_object()
                .unwrap()
                .clone()
        );
        assert!(set_stable_block(&mut content, false));
        assert_eq!(content, json!({"other": 1}).as_object().unwrap().clone());
        assert!(!set_stable_block(&mut content, false));
    }

    #[test]
    fn set_msc4155_block_keeps_other_users() {
        let mut content = json!({"blocked_users": ["@a:x"], "allowed_users": ["@b:x"]})
            .as_object()
            .unwrap()
            .clone();
        assert!(set_msc4155_block(&mut content, true));
        assert_eq!(
            blocked_users(&content),
            vec!["@a:x".to_owned(), "*".to_owned()]
        );
        assert_eq!(content.get("allowed_users"), Some(&json!(["@b:x"])));
        assert!(set_msc4155_block(&mut content, false));
        assert_eq!(blocked_users(&content), vec!["@a:x".to_owned()]);
        assert!(!set_msc4155_block(&mut content, false));
    }

    #[tokio::test]
    async fn get_reads_block_from_stable_rule() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _) = setup(
            &[MSC4380_FEATURE],
            &[(STABLE_TYPE, json!({"default_action": "block"}))],
        )
        .await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        let events = run_cmd(&ctx, &mut rx, SettingsCmd::GetInviteRules { request }).await;

        assert_eq!(
            events,
            vec![Event::Settings(SettingsEvt::InviteRules {
                request,
                supported: true,
                block_all: true,
            })]
        );
    }

    #[tokio::test]
    async fn get_reports_no_support_when_server_has_no_rule() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _) = setup(&[], &[]).await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        let events = run_cmd(&ctx, &mut rx, SettingsCmd::GetInviteRules { request }).await;

        assert_eq!(
            events,
            vec![Event::Settings(SettingsEvt::InviteRules {
                request,
                supported: false,
                block_all: false,
            })]
        );
    }

    #[tokio::test]
    async fn block_writes_stable_rule_then_announces_and_answers_done() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, stored) = setup(&[MSC4380_FEATURE], &[]).await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        let events = run_cmd(
            &ctx,
            &mut rx,
            SettingsCmd::SetInviteRulesBlockAll {
                request,
                block: true,
            },
        )
        .await;

        assert_eq!(
            events,
            vec![
                Event::Settings(SettingsEvt::InviteRulesChanged { block_all: true }),
                Event::Settings(SettingsEvt::Done { request }),
            ]
        );
        assert_eq!(
            stored.get(STABLE_TYPE),
            Some(json!({"default_action": "block"}))
        );
        assert_eq!(stored.get(MSC4155_TYPE), None);
    }

    #[tokio::test]
    async fn block_falls_back_to_msc4155_rule_when_stable_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, stored) = setup(
            &[MSC4155_FEATURE],
            &[(MSC4155_TYPE, json!({"blocked_users": ["@a:x"]}))],
        )
        .await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        run_cmd(
            &ctx,
            &mut rx,
            SettingsCmd::SetInviteRulesBlockAll {
                request,
                block: true,
            },
        )
        .await;

        assert_eq!(
            stored.get(MSC4155_TYPE),
            Some(json!({"blocked_users": ["@a:x", "*"]}))
        );
        assert_eq!(stored.get(STABLE_TYPE), None);
    }

    #[tokio::test]
    async fn allow_clears_both_rules_and_keeps_other_users() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, stored) = setup(
            &[MSC4380_FEATURE, MSC4155_FEATURE],
            &[
                (STABLE_TYPE, json!({"default_action": "block"})),
                (MSC4155_TYPE, json!({"blocked_users": ["*", "@a:x"]})),
            ],
        )
        .await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        let events = run_cmd(
            &ctx,
            &mut rx,
            SettingsCmd::SetInviteRulesBlockAll {
                request,
                block: false,
            },
        )
        .await;

        assert_eq!(
            events,
            vec![
                Event::Settings(SettingsEvt::InviteRulesChanged { block_all: false }),
                Event::Settings(SettingsEvt::Done { request }),
            ]
        );
        assert_eq!(stored.get(STABLE_TYPE), Some(json!({})));
        assert_eq!(
            stored.get(MSC4155_TYPE),
            Some(json!({"blocked_users": ["@a:x"]}))
        );
    }

    #[tokio::test]
    async fn set_without_any_rule_support_answers_with_error_not_done() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, stored) = setup(&[], &[]).await;
        let (ctx, mut rx) = core(&dir, client);

        let request = RequestId::next();
        let events = run_cmd(
            &ctx,
            &mut rx,
            SettingsCmd::SetInviteRulesBlockAll {
                request,
                block: true,
            },
        )
        .await;

        assert_eq!(
            events,
            vec![Event::Error {
                area: Area::Settings,
                request: Some(request),
                kind: crate::api::ErrorKind::Other(SettingsError::Unsupported.to_string()),
            }]
        );
        assert_eq!(stored.get(STABLE_TYPE), None);
    }

    #[tokio::test]
    async fn set_without_session_answers_with_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);

        let request = RequestId::next();
        let events = run_cmd(
            &ctx,
            &mut rx,
            SettingsCmd::SetInviteRulesBlockAll {
                request,
                block: true,
            },
        )
        .await;

        assert_eq!(
            events,
            vec![Event::Error {
                area: Area::Settings,
                request: Some(request),
                kind: crate::api::ErrorKind::Auth,
            }]
        );
    }

    #[tokio::test]
    async fn announce_emits_only_new_states() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client, _) = setup(&[], &[]).await;
        let (ctx, mut rx) = core(&dir, client);
        let sync = InviteSync::default();

        sync.announce(&ctx, true);
        sync.announce(&ctx, true);
        sync.announce(&ctx, false);

        let got = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Settings(SettingsEvt::InviteRulesChanged { block_all: true })
            )
        })
        .await;
        assert!(got.is_some());
        let rest: Vec<Event> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert_eq!(
            rest,
            vec![Event::Settings(SettingsEvt::InviteRulesChanged {
                block_all: false
            })]
        );
    }
}

# Notifications and push rules

**Contents** (line ranges in this file):
- 10-17 intro  ·  18-27 Which API for what
- 29-142 1. Account notification settings (2.13, 2.17)  ·  144-163 1.1 Rule IDs used by the global modes
- 165-195 2. Push-rule decision during sync (W7.4)  ·  197-273 3. NotificationClient (W7.4, body and decryption)
- 275-281 4. Unread counters  ·  283-293 Pitfalls
- 295-306 Test support

matrix-sdk 0.19.1 / matrix-sdk-ui 0.19.1 — used by W2 (2.13, 2.17), consumed by W7.4

Source paths are relative to `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
Imports: `matrix_sdk::notification_settings::{NotificationSettings, IsEncrypted, IsOneToOne, RoomNotificationMode}`,
`matrix_sdk::{NotificationSettingsError, Room}`, `matrix_sdk::sync::Notification`,
`matrix_sdk_ui::notification_client::*` (NotificationClient, NotificationProcessSetup, NotificationStatus, NotificationItem),
rule types from `ruma::push`.

## Which API for what

| Need | Use |
|---|---|
| Per-room mode (2.13), default modes, rule toggles, keywords (2.17) | `Client::notification_settings()` → `NotificationSettings` (section 1) |
| "Message that should notify" for desktop notifications (W7.4) | `Client::register_notification_handler` (section 2) for the push-rule decision, `NotificationClient` (section 3) for body and sender |
| Server unread counters for a room (badges) | `Room::unread_notification_counts()` (section 4) |

`NotificationSettings` evaluates no event: it keeps a copy of the account push rules and sends changes to the server.
Incoming-event notifications come from sync, which evaluates the same rules (section 2).

## 1. Account notification settings (2.13, 2.17)

### Client::notification_settings — 2.13, 2.17
```rust
pub async fn notification_settings(&self) -> NotificationSettings
```
`matrix-sdk-0.19.1/src/client/mod.rs:3572`. Not a `Result`: if reading the push rules fails, it silently uses an empty ruleset.

### NotificationSettings (type) — 2.13, 2.17
```rust
#[derive(Debug, Clone)]
pub struct NotificationSettings { /* private */ }
```
`matrix-sdk-0.19.1/src/notification_settings/mod.rs:81`. Clone shares the cached rules (`Arc`).

### NotificationSettings::subscribe_to_changes — 2.17
```rust
pub fn subscribe_to_changes(&self) -> Receiver<()>
```
`mod.rs:124`. `Receiver` is `tokio::sync::broadcast::Receiver<()>`; the value carries no data, so re-query the getters.
Gotcha: it fires only when a `PushRulesEvent` arrives through sync (`mod.rs:110`). A local change is seen here after the
server echoes it back through sync, not right after the call. The channel holds 100 messages; a `Lagged` error means
"refresh everything".

### IsEncrypted / IsOneToOne — 2.13, 2.17
`pub enum IsEncrypted { Yes, No }` (`mod.rs:51`) and `pub enum IsOneToOne { Yes, No }` (`mod.rs:66`), both `From<bool>`. `IsOneToOne::Yes` = exactly two members. They pick the underride rule (section 1.1).

### RoomNotificationMode — 2.13, 2.17
```rust
pub enum RoomNotificationMode { AllMessages, MentionsAndKeywordsOnly, Mute }
```
Defined in `matrix-sdk-base-0.19.1/src/notification_settings.rs:21`, re-exported at `matrix-sdk-0.19.1/src/notification_settings/mod.rs:42`.
Derives were not checked: clone the value rather than assume `Copy`.

### get_user_defined_room_notification_mode — 2.13
```rust
pub async fn get_user_defined_room_notification_mode(&self, room_id: &RoomId) -> Option<RoomNotificationMode>
```
`mod.rs:129`. `None` = the room follows the default. `Mute` comes from an override rule; the other two from a room rule (`rules.rs:69-92`).

### set_room_notification_mode — 2.13
```rust
pub async fn set_room_notification_mode(&self, room_id: &RoomId, mode: RoomNotificationMode) -> Result<(), NotificationSettingsError>
```
`mod.rs:305`. Gotcha: returns early if the room already has that mode; otherwise it writes the new rule and deletes the room's other
custom rules. Rule written (`mod.rs:317-330`), rule id = room id in every case:
- `AllMessages`: kind `Room`, notifies.
- `MentionsAndKeywordsOnly`: kind `Room`, does not notify.
- `Mute`: kind `Override`, does not notify.

### unmute_room — 2.13
```rust
pub async fn unmute_room(&self, room_id: &RoomId, is_encrypted: IsEncrypted, is_one_to_one: IsOneToOne) -> Result<(), NotificationSettingsError>
```
`mod.rs:383`. No user rule → sets `AllMessages`. Room is `Mute` → if the default for that room is also `Mute`, sets `AllMessages`;
otherwise deletes the room's user rules. Any other user mode → no-op.

### delete_user_defined_room_rules — 2.13
```rust
pub async fn delete_user_defined_room_rules(&self, room_id: &RoomId) -> Result<(), NotificationSettingsError>
```
`mod.rs:358`. Puts the room back on the default mode ("reset to default").

### get_default_room_notification_mode — 2.17
```rust
pub async fn get_default_room_notification_mode(&self, is_encrypted: IsEncrypted, is_one_to_one: IsOneToOne) -> RoomNotificationMode
```
`mod.rs:143`. Reads the underride rule for the room type (section 1.1): `AllMessages` if that rule is enabled and notifies,
otherwise `MentionsAndKeywordsOnly` (`rules.rs:110-125`). Never returns `Mute`.

### set_default_room_notification_mode — 2.17
```rust
pub async fn set_default_room_notification_mode(&self, is_encrypted: IsEncrypted, is_one_to_one: IsOneToOne, mode: RoomNotificationMode) -> Result<(), NotificationSettingsError>
```
`mod.rs:198`. Gotcha: only `AllMessages` writes actions `[Notify, SetTweak(Sound::Default)]`. `MentionsAndKeywordsOnly` and
`Mute` both write an empty action list, so `Mute` as a global default does not mute anything by itself and is not a
`.m.rule.master` override.

### get_rooms_with_user_defined_rules — 2.13
`pub async fn get_rooms_with_user_defined_rules(&self, enabled: Option<bool>) -> Vec<String>` (`mod.rs:152`). Room ids; `None` = both states.

### is_push_rule_enabled / set_push_rule_enabled — 2.17
```rust
pub async fn is_push_rule_enabled(&self, kind: RuleKind, rule_id: impl AsRef<str>) -> Result<bool, NotificationSettingsError>
pub async fn set_push_rule_enabled(&self, kind: RuleKind, rule_id: impl AsRef<str>, enabled: bool) -> Result<(), NotificationSettingsError>
```
`mod.rs:162` and `mod.rs:171`. Gotcha: an unknown id gives `NotificationSettingsError::RuleNotFound(String)`. The ids
`.m.rule.is_user_mention` and `.m.rule.is_room_mention` are special-cased in `rules.rs:236-241`: read it before using them.

### set_underride_push_rule_actions — 2.17
```rust
pub async fn set_underride_push_rule_actions(&self, rule_id: PredefinedUnderrideRuleId, actions: Vec<Action>) -> Result<(), NotificationSettingsError>
```
`mod.rs:243`. For the per-type rules (section 1.1 table, `.m.rule.call`).

### create_custom_conditional_push_rule — 2.17 (only if needed)
```rust
pub async fn create_custom_conditional_push_rule(&self, rule_id: String, rule_kind: RuleKind, actions: Vec<Action>, conditions: Vec<ruma::push::PushCondition>) -> Result<(), NotificationSettingsError>
```
`mod.rs:276`. Only `Override` and `Underride` are accepted (`mod.rs:289-290`).

### Keywords — 2.17
The getter is NOT `get_keywords`; it is `enabled_keywords` (`mod.rs:417`):
```rust
pub async fn enabled_keywords(&self) -> IndexSet<String>
pub async fn contains_keyword_rules(&self) -> bool                                                      // mod.rs:157
pub async fn add_keyword(&self, keyword: String) -> Result<(), NotificationSettingsError>              // mod.rs:426
pub async fn remove_keyword(&self, keyword: &str) -> Result<(), NotificationSettingsError>             // mod.rs:459
```
Keywords are `Content` rules. `add_keyword` re-enables an existing disabled rule for the keyword instead of creating one.
`remove_keyword` deletes every rule for the keyword and is a no-op if none exist.

### Pusher (email toggle) — 2.17, NOT VERIFIED
`Client::pusher()` (`matrix-sdk-0.19.1/src/client/mod.rs:933`) → `Pusher::set(&self, pusher: ruma::api::client::push::Pusher, append: bool)` (`src/pusher.rs:37`) / `delete` (`:47`). Email is a pusher, not a push rule: the W2 owner must confirm that "email toggle" means this.

## 1.1 Rule IDs used by the global modes

`set_default_room_notification_mode` / `get_default_room_notification_mode` use the underride rule picked by
`(IsEncrypted, IsOneToOne)` (`notification_settings/rules.rs:287-298`):

| IsEncrypted | IsOneToOne | PredefinedUnderrideRuleId | Rule id |
|---|---|---|---|
| No | No | `Message` | `.m.rule.message` |
| Yes | No | `Encrypted` | `.m.rule.encrypted` |
| No | Yes | `RoomOneToOne` | `.m.rule.room_one_to_one` |
| Yes | Yes | `EncryptedRoomOneToOne` | `.m.rule.encrypted_room_one_to_one` |

Source: `ruma-common-0.20.2/src/push/predefined.rs:636` (snake_case with the `.m.rule.` prefix). Other underride id in the
enum: `Call` (`.m.rule.call`). Poll rules exist only under the `unstable-msc3930` feature (`.org.matrix.msc3930.rule.poll_start`
...), and the SDK helper for them is `pub(crate)`: do not use it.

Override ids (`predefined.rs:570`): `.m.rule.master`, `.m.rule.suppress_notices`, `.m.rule.invite_for_me`,
`.m.rule.member_event`, `.m.rule.is_user_mention`, `.m.rule.is_room_mention`, `.m.rule.tombstone`, `.m.rule.reaction`,
`.m.rule.room.server_acl`, `.m.rule.suppress_edits`. `.m.rule.roomnotif` and `.m.rule.contains_display_name` are deprecated.
A per-room `Mute` is an Override whose id is the room id.

## 2. Push-rule decision during sync (W7.4)

### Client::register_notification_handler — W7.4
```rust
pub async fn register_notification_handler<H, Fut>(&self, handler: H) -> &Self
where
    H: Fn(Notification, Room, Client) -> Fut + SendOutsideWasm + SyncOutsideWasm + 'static,
    Fut: Future<Output = ()> + SendOutsideWasm + 'static,
```
`matrix-sdk-0.19.1/src/client/mod.rs:1380`. Handlers are never removed (no drop guard is returned). `Room` is `matrix_sdk::Room`.

### matrix_sdk::sync::Notification — W7.4
```rust
pub struct Notification {
    pub actions: Vec<Action>,                       // ruma::push::Action
    pub event: RawAnySyncOrStrippedTimelineEvent,
}
```
`matrix-sdk-base-0.19.1/src/sync.rs:409`, re-exported by `matrix-sdk-0.19.1/src/sync.rs:23`. `actions` = push-rule result. Test it with `Action::should_notify()` (`ruma-common-0.20.2/src/push/action.rs:73`) and
`Action::is_highlight()` (`action.rs:68`).

How the handler is fed (`matrix-sdk-0.19.1/src/sync.rs:277-297`):
- The sync processing evaluates push rules (`matrix-sdk-base-0.19.1/src/response_processors/timeline.rs:141`,
  `state_events.rs:351`) and collects only the events whose actions satisfy `Action::should_notify`.
- After the room event handlers, every handler is called for every collected notification with `(notification, room, client)`.
  If the room is not found, a warning is logged and nothing is called.
- Futures are awaited one by one inside the sync task: a slow handler delays the next sync. Spawn work and return.

So W7.4 gets "a message that should notify" from the handler alone, with no extra request. The `event` is the raw event as
processed by sync; whether it is already decrypted at that point is not verified here. For a reliable body and sender,
including encrypted rooms, use section 3.

## 3. NotificationClient (W7.4, body and decryption)

### NotificationClient::new — W7.4
```rust
pub async fn new(parent_client: Client, process_setup: NotificationProcessSetup) -> Result<Self, Error>
```
`matrix-sdk-ui-0.19.1/src/notification_client.rs:203`. `Error` = `matrix_sdk_ui::notification_client::Error` (`:1280`).
It builds a second client with an in-memory state store (`matrix-sdk-0.19.1/src/client/mod.rs:3583`).

### NotificationProcessSetup — W7.4
```rust
pub enum NotificationProcessSetup {
    MultipleProcesses,
    SingleProcess { sync_service: Arc<SyncService> },
}
```
`notification_client.rs:63`. Derives `Clone` only. Desktop, one process: `SingleProcess` (needs the app's `Arc<SyncService>`). `MultipleProcesses` = separate process, cross-process lock.

### NotificationClient::get_notification — W7.4
```rust
pub async fn get_notification(&self, room_id: &RoomId, event_id: &EventId) -> Result<NotificationStatus, Error>
```
`notification_client.rs:253`. Fetches the event, decrypts it if needed, and applies push rules. `Err` means the
notification could not be resolved: a generic notification may be shown instead. The room id is not stored in the result,
so keep it from the request.

### NotificationClient::get_notifications — W7.4 (batch)
```rust
pub async fn get_notifications(&self, requests: &[NotificationItemsRequest]) -> Result<BatchNotificationFetchingResult, Error>
```
`notification_client.rs:282`. `BatchNotificationFetchingResult` is a private alias for
`BTreeMap<OwnedEventId, Result<NotificationStatus, Error>>` (`:1052`).
```rust
pub struct NotificationItemsRequest { pub room_id: OwnedRoomId, pub event_ids: Vec<OwnedEventId> } // :1047, Debug + Clone
```

### NotificationStatus — W7.4
```rust
pub enum NotificationStatus {
    Event(Box<NotificationItem>),
    EventNotFound,
    EventFilteredOut,
    EventRedacted,
}
```
`notification_client.rs:1033`. `EventFilteredOut` = push rules or an ignored sender: do not show it. `get_notification`
falls back to a context fetch when the first lookup gives `EventNotFound` (`:253-265`); the result can still be `EventNotFound`.

### NotificationItem — W7.4
```rust
pub struct NotificationItem {
    pub event: NotificationEvent,                 // sender: event.sender() -> &UserId (:1078)
    pub raw_event: RawNotificationEvent,
    pub sender_display_name: Option<String>, pub sender_avatar_url: Option<String>,
    pub is_sender_name_ambiguous: bool,
    pub room_computed_display_name: String, pub room_avatar_url: Option<String>,
    pub room_canonical_alias: Option<String>, pub room_topic: Option<String>,
    pub room_join_rule: Option<JoinRule>, pub is_room_encrypted: Option<bool>,
    pub is_direct_message_room: bool, pub room_is_dm: bool, pub is_space: bool,
    pub joined_members_count: u64, pub active_service_members_count: u64,
    pub service_members: Vec<String>,
    pub is_noisy: Option<bool>, pub has_mention: Option<bool>,
    pub thread_id: Option<OwnedEventId>, pub actions: Option<Vec<Action>>,
}
```
`notification_client.rs:1107`, `Debug` only. Gotchas: no `room_id` and no `body` field. The body must be read from
`NotificationEvent::Timeline(..)` by matching the parsed ruma event (no body helper was found in 0.19.1). `Invite(..)` has
no body. Titles: `room_computed_display_name` (room) and `sender_display_name` (sender).

```rust
pub enum NotificationEvent { Timeline(Box<AnySyncTimelineEvent>), Invite(Box<StrippedRoomMemberEvent>) }   // notification_client.rs:1070
pub enum RawNotificationEvent { Timeline(Raw<AnySyncTimelineEvent>), Invite(Raw<StrippedRoomMemberEvent>) } // notification_client.rs:1059
```
Use `NotificationEvent::sender(&self) -> &UserId` (`:1078`) for the sender; do not parse the raw JSON.

### NOT FOUND in the plan list
`NotificationSettings::get_keywords` → `enabled_keywords`; `Client::get_notifications` → `NotificationClient::get_notifications`.

## 4. Unread counters

### Room::unread_notification_counts — W7.4 (badges), 2.17
```rust
pub fn unread_notification_counts(&self) -> UnreadNotificationsCount
```
`matrix-sdk-base-0.19.1/src/room/mod.rs:181` (on `matrix_sdk::Room`). Server counts, which the doc comment (`:175-180`) says can be wrong in encrypted rooms: use `num_unread_messages()` / `num_unread_notifications()` / `num_unread_mentions()` (same file) there.

### Sliding sync sends zero server counts; the client count only covers loaded events

Synapse's simplified sliding sync hardcodes `notification_count`/`highlight_count` to 0, so in
sliding sync the badge is the SDK's client-side count (`RoomInfo.read_receipts`, exposed by
`Room::read_receipts()` in `matrix-sdk-base-0.19.1/src/room/mod.rs:211`). That count is computed
in `matrix-sdk-0.19.1/src/event_cache/caches/read_receipts.rs` (`compute_unread_counts`)
over the events in memory: events after the best receipt found in the linked chunk, or every
loaded event when no receipt matches. After a first sync only the timeline slice is loaded
(one event in sliding sync), so the count under-reports until history is paginated.

- Receipt known but not loaded: `ReadReceipts.pending` holds unmatched receipt targets, and
  `latest_active` may name an event that is not in the chunk (a dormant receipt reloaded from
  the state store by `try_find_stored_receipts`). `ReadReceipts` is in
  `matrix-sdk-base-0.19.1/src/read_receipts.rs:40`.
- Back-paginating from the network (`RoomEventCache::pagination().run_backwards_once`,
  `matrix-sdk-0.19.1/src/event_cache/caches/room/pagination.rs:140`) ends in
  `post_process_upserted_events`, which recomputes the counts and, when they change, saves the
  room info with a `READ_RECEIPT` notable update — that update is what re-renders the room
  list row. Loading a previous chunk **from disk** (`conclude_backwards_pagination_from_disk`)
  does not recompute: the counts catch up at the next sync-driven recomputation.
- The SDK has its own automatic version (a `BackPaginationQueue` fed from
  `compute_unread_counts`, batch 30, up to 20 batches), but it only exists when the client is
  built with `ClientBuilder::with_enable_automatic_back_pagination(true)` (off by default,
  not set by Lattice) and its queue API is `pub(crate)`.

Lattice instead back-paginates manually after the first sync (`crates/core/src/rooms/
unread_backfill.rs`, started by the sync lifecycle): joined rooms whose pending/active receipt
target (or a receipt reloaded from the state store) is not among the loaded events,
`run_backwards_once` in batches of 10 up to 50 events per room, 3 rooms at a time, stopping as
soon as a batch contains a target — once per (room, target) per session.

## Pitfalls

- A notify action does not give a readable body: use section 3.
- Do not block in the notification handler: it is awaited inside the sync loop (section 2).
- `set_default_room_notification_mode(..., Mute)` does not mute a room (no actions). For a real mute, use
  `set_room_notification_mode(.., Mute)`.
- `set_room_notification_mode` and `unmute_room` read the cached rules first and return early when nothing changes.
  Call them after the first sync has delivered the push rules.
- The cache changes after the server call succeeds (`rules.apply`), but `subscribe_to_changes` fires only on a
  `PushRulesEvent` from sync: a UI must not wait for the subscription to redraw after its own change.
- Keywords: `add_keyword` may re-enable a disabled rule; `remove_keyword` removes every rule for the keyword.

## Test support

- `matrix-sdk-0.19.1/src/test_utils/mocks/mod.rs`, methods of `MatrixMockServer` (type at `:160`):
  - `mock_enable_push_rule(&self, kind: RuleKind, rule_id: impl AsRef<str>)` (`:1632`): `PUT /pushrules/global/{kind}/{rule_id}/enabled`.
  - `mock_set_push_rules_actions(&self, kind: RuleKind, rule_id: PushRuleIdSpec<'_>)` (`:1645`): `PUT .../actions`.
  - `mock_set_push_rules(&self, kind: RuleKind, rule_id: PushRuleIdSpec<'_>)` (`:1658`): `PUT .../{rule_id}`.
  - `mock_delete_push_rules(&self, kind: RuleKind, rule_id: PushRuleIdSpec<'_>)` (`:1670`): `DELETE .../{rule_id}`.
  - `PushRuleIdSpec` (`:1770`): `Some(&str)` exact id, or `Any`.
- No `GET /pushrules` mock exists in `mocks/mod.rs`. Feed rules through sync with
  `matrix-sdk-test-0.19.1/src/event_factory.rs:1530` `push_rules(&self, rules: Ruleset) -> EventBuilder<PushRulesEventContent>`.
- Ruleset fixtures: `matrix-sdk-test-0.19.1/src/notification_settings/` (`build_ruleset`, `get_server_default_ruleset`,
  `server_default_ruleset_with_legacy_mentions`, as imported by `rules.rs` tests).

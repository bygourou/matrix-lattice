# matrix-sdk 0.19.1 — used by W7 (7.2)

**Contents** (line ranges in this file):
- 8-12 intro  ·  13-109 Symbols
- 111-119 Recipe: read-merge-write of `im.vector.web.settings`  ·  121-131 Pitfalls
- 133-139 Test support

Settings store (D7): settings live in account data `im.vector.web.settings`, read-merge-write, unknown keys kept.
Sources: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`. Paths below are relative to it.
Versions in `Cargo.lock`: matrix-sdk 0.19.1, ruma-events 0.35.2, ruma-common 0.20.2.
Imports: `matrix_sdk::ruma::events::...`, `matrix_sdk::ruma::serde::Raw`, `matrix_sdk::event_handler::EventHandlerHandle`.

## Symbols

Entry point. `matrix-sdk-0.19.1/src/client/mod.rs:917`
```rust
pub fn account(&self) -> Account
```
Returns the `Account` helper for the logged-in user (global account data).

Read global data from the local store (no network). `src/account.rs:988`
```rust
pub async fn account_data_raw(&self, event_type: GlobalAccountDataEventType) -> Result<Option<Raw<AnyGlobalAccountDataEventContent>>>
```
Returns the event CONTENT (the `content` field is already unwrapped), or `None` if absent. Use this for `im.vector.web.settings`.

Typed read from the store. `src/account.rs:980`
```rust
pub async fn account_data<C>(&self) -> Result<Option<Raw<C>>> where C: GlobalAccountDataEventContent + StaticEventContent<IsPrefix = ruma::events::False>
```
Typed variant; needs a Rust type with a static `TYPE`. Not usable for a runtime string key. Avoid.

Read from the server. `src/account.rs:1018`
```rust
pub async fn fetch_account_data(&self, event_type: GlobalAccountDataEventType) -> Result<Option<Raw<AnyGlobalAccountDataEventContent>>>
```
GET on the homeserver; 404 maps to `None`. The result is NOT written to the store (doc comment at account.rs:997).

Typed write. `src/account.rs:1072`
```rust
pub async fn set_account_data<T>(&self, content: T) -> Result<set_global_account_data::v3::Response> where T: GlobalAccountDataEventContent
```
Typed PUT. Avoid for a string key (needs a type implementing the trait).

Raw write (PUT). `src/account.rs:1087`
```rust
pub async fn set_account_data_raw(&self, event_type: GlobalAccountDataEventType, content: Raw<AnyGlobalAccountDataEventContent>) -> Result<set_global_account_data::v3::Response>
```
Sends the PUT and does NOT update the local store (body at account.rs:1087-1097). The `content` is the content object itself, without `type` or `content` wrapper.

Room-level read (store). `src/room/mod.rs:1549`
```rust
pub async fn account_data(&self, data_type: RoomAccountDataEventType) -> Result<Option<Raw<AnyRoomAccountDataEvent>>>
```
Returns the whole EVENT (with `content` inside), unlike the global read. Read `content` yourself.

Room-level write (PUT). `src/room/mod.rs:1665`
```rust
pub async fn set_account_data_raw(&self, event_type: RoomAccountDataEventType, content: Raw<AnyRoomAccountDataEventContent>) -> Result<set_room_account_data::v3::Response>
```
Same as the global raw write: no local store update.

Typed room write. `src/room/mod.rs:1623`
```rust
pub async fn set_account_data<T>(&self, content: T) -> Result<set_room_account_data::v3::Response> where T: RoomAccountDataEventContent
```
Typed alternative. Avoid for string keys.

Handler registration. `src/client/mod.rs:1073`
```rust
pub fn add_event_handler<Ev, Ctx, H>(&self, handler: H) -> EventHandlerHandle where Ev: SyncEvent + DeserializeOwned + SendOutsideWasm + 'static, H: EventHandler<Ev, Ctx>
```
Registers a handler for sync events. Returns a handle used to unregister.

Handler removal. `src/client/mod.rs:1316`
```rust
pub fn remove_event_handler(&self, handle: EventHandlerHandle)
```
Unregisters a handler from `add_event_handler`.

Observable form (stream). `src/client/mod.rs:1177`
```rust
pub fn observe_events<Ev, Ctx>(&self) -> ObservableEventHandler<(Ev, Ctx)> where Ev: SyncEvent + DeserializeOwned + SendOutsideWasm + SyncOutsideWasm + 'static, Ctx: EventHandlerContext + SendOutsideWasm + SyncOutsideWasm + 'static
```
Method on `Client`. Used as `client.observe_events::<Ev, ()>().subscribe()`; each item is a tuple whose `.0` is the event (see `src/account.rs:1311`). Use `Ctx = ()`.

Store access. `src/client/mod.rs:897`
```rust
pub fn state_store(&self) -> &DynStateStore
```
Lower-level store, used by the `Account` reads above.

Event type key. `ruma-events-0.35.2/src/content.rs` (trait), conversion used in `src/account.rs:1043` (`C::TYPE.into()`, from `&'static str`) and `src/encryption/secret_storage/secret_store.rs:152` (`GlobalAccountDataEventType::from(String)`).
```rust
GlobalAccountDataEventType::from(s: &str)   // via .into() from &'static str (account.rs:1043)
GlobalAccountDataEventType::from(s: String) // secret_store.rs:152
```
Use `GlobalAccountDataEventType::from("im.vector.web.settings".to_owned())`.

Raw JSON helpers. `ruma-common-0.20.2/src/serde/raw.rs:61,77,200`
```rust
pub fn from_json(json: Box<RawJsonValue>) -> Self
pub fn json(&self) -> &RawJsonValue
pub fn deserialize_as_unchecked<'a, U>(&'a self) -> serde_json::Result<U>
```
`RawJsonValue` is `serde_json::value::RawValue`. `deserialize_as_unchecked` is the one `account.rs:1517` uses.

Sync event types. `ruma-events-0.35.2/src/kinds.rs:26` (`GlobalAccountDataEvent<C>`), `matrix-sdk-0.19.1/src/event_handler/static_events.rs:163,211`
`AnyGlobalAccountDataEvent` (import from `matrix_sdk::ruma::events`) implements `SyncEvent` with `TYPE = None` (`static_events.rs:163`). A handler on it, or on `Raw<AnyGlobalAccountDataEvent>` (`static_events.rs:211`, `TYPE = T::TYPE`), gets EVERY global account data event. Filter on the `type` field yourself.

## Recipe: read-merge-write of `im.vector.web.settings`

1. Get `let acc = client.account();`. Read the current content with `acc.account_data_raw(GlobalAccountDataEventType::from("im.vector.web.settings".to_owned()))`. If `None`, start from an empty JSON object.
2. Turn the content into a JSON object with `deserialize_as_unchecked` into a `serde_json::Map<String, serde_json::Value>`. Keep the map as the base, so keys you do not know stay as they are, with their original values.
3. Change only the key(s) you own. The shape is a FLAT object: key = setting name, value = setting value (element-web writes `content[settingName] = value` in `apps/web/src/settings/handlers/AccountSettingsHandler.ts`, lines ~151-180 and ~233). Do not add wrapper keys.
4. Serialize the map with `serde_json::value::to_raw_value` into `Box<RawJsonValue>`, wrap it with `Raw::from_json`, and call `acc.set_account_data_raw(type, raw)`. Use the same event type key as in step 1.
5. Do not update your in-memory copy from the write. Wait for the sync echo (see handler below) or keep the value you wrote as the pending state.

Never write a typed partial struct: it drops unknown keys written by Element or other clients.

## Pitfalls

- Stale reads: `account_data_raw` reads the local store, which is updated by sync. Right after `set_account_data_raw` the store still has the OLD value. A read-merge-write done twice in a row will lose the first write. Serialize writes with one owner (a mutex or a single task), and keep the last written map in memory until the echo arrives.
- No precondition: `set_account_data_raw` has no revision or If-Match argument. Two writers (two devices, two tasks) can overwrite each other. Accept last-writer-wins, or re-read after the write and merge again.
- `fetch_account_data` is the only way to read the server now, and it does not update the store. Use it at startup if the local store may be empty, not for every read.
- Raw vs typed: the global reads return the content (`content` already unwrapped). The room read returns the event (`content` inside). Do not mix them up.
- Raw vs typed: `account_data::<C>()`, `set_account_data::<T>()` and `Room::set_account_data::<T>()` need a Rust type. For a runtime key use the `_raw` functions with `GlobalAccountDataEventType` / `RoomAccountDataEventType`.
- Room account data: `Room::account_data` and `Room::set_account_data_raw` use `RoomAccountDataEventType`, a different type from the global one. Its `From<String>` / `From<&str>` impl was NOT verified for 0.19.1. Check `ruma-events-0.35.2/src/` before using it. Room level settings are per room: do not read them from the global data.
- Handlers run after the store is updated (`src/sync.rs:172-178`: "persisted in the store" before the handlers are called). Read from the store inside the handler, not from the event alone, if you need the merged state.
- Every global account data event of any type reaches an `AnyGlobalAccountDataEvent` handler. Filter by type before reacting. Remove handlers you no longer need with `remove_event_handler`.
- Unknown events and content: `Raw` keeps the JSON exactly as received. Do not re-serialize a typed struct; you lose keys.

## Test support

- `matrix-sdk-0.19.1/src/test_utils/mocks/mod.rs` is compiled only with the `testing` feature (or in the sdk's own tests) (`src/lib.rs:108`).
- Public mocks for global account data: `mock_get_recent_emojis` (line ~1265), `mock_add_recent_emojis` (~1302), `mock_get_default_secret_storage_key` (~1339), `mock_get_secret_storage_key` (~1392). None is generic for a string key.
- Room account data: `MatrixMockServer::mock_set_room_account_data(data_type)` (line 1450), a regex on `account_data/{data_type}`.
- Generic global mocks are private (`global_account_data_mock_builder`, line 4162). For `im.vector.web.settings`, mount your own mock on `MatrixMockServer::server()` (line ~218, returns the wiremock `MockServer`) with path `^/_matrix/client/v3/user/.*/account_data/im.vector.web.settings$`.
- The `MatrixMockServer` struct is at line 160 of the same file.

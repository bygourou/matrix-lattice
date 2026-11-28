# W14 — multi-account (D33)

One `Core` per account; the app holds N `CoreHandle`s and tags their events; `core::api` stays single-account.
Format: `plan/FORMAT.md`. Branch `ws/w14-accounts`, worktree `~/Desktop/lattice-w14`.

## Target UX
- User menu (`ui/src/screens/shell/view.rs:164` `user_menu`, `:231` `user_menu_items`): "Accounts" group above the
  settings items: one row per account (avatar 24 px, name, user id, unread/highlight dot), active one checked; then
  "Add account". The trigger avatar gets a dot when a background account has unread.
- Add account: `Screen::Auth` in "add" mode (Cancel back to the shell); nobody is signed out. Login to an account
  already open is refused ("already signed in"); its store is never touched.
- Switch: pick an account row. Disabled (tooltip) while the active account is in a call or a live location share.
- Notifications: every account notifies; the notification names the account (user id hidden in streamer mode).
  Click opens the room in that account (switching first).
- Badge/tray: sum of all accounts' unread; highlight if any (`app/files.rs:5`).
- Sign out signs out the active account only; then switch to the next one, or auth when none is left.
  Presence follows user activity on every account.

## Architecture
Core
- `CoreConfig` (`ports.rs:127`) gains `account: AccountSlot` = `Saved(String)` | `Fresh` | `FirstSaved` (default,
  for tests and gallery) and `shared: SharedStores` (`Arc`, built once by `app`).
- `restore.rs:280` `first_saved` → `slot_saved(ctx)`: `Saved(id)` loads only that index entry and its 2 keyring keys
  (new `store::load_one`); `Fresh` → `None` (restore answers `LoginRequired` without keyring). Callers: `restore.rs:57`,
  `:144` (reauth), `oidc.rs:273`.
- `SharedStores` (new `core/src/shared.rs`): async mutex around every read-modify-write of `accounts.json` and the
  pending-erase marker (`store.rs:153` `write_index`, `remove_from_index`, `:310` `erase_pending`); one shared
  `SettingsStore` (`ctx.rs:217` stops opening one per core); `claim(user_id) -> Option<AccountClaim>` (set of open
  accounts in this process, released on drop).
- Login (`login.rs:96` `store_session`, shared by password/SSO/OIDC/QR/register): claim BEFORE `store::erase`
  (`:103`); if already open, revoke the new device, return `SessionError::AccountOpen` → `ErrorKind::Other("account
  already open")`. Restore claims too; logout drops the claim.
- Logout without a client (`login.rs:208` `erase_saved_accounts`): `Saved(id)` erases only that account; `Fresh`
  nothing; `FirstSaved` keeps today's behaviour.
- `pub fn session::saved_accounts(data_dir) -> Vec<String>`: index only, no keyring (for `app`).
- Camera/screen sources: one `OnceLock` per handle (`api/handle.rs:99,105`); `app` sets them on each handle.

UI: `Accounts` in new `ui/src/app/accounts.rs`
- `AccountKey(u64)` local slot id (a `Fresh` core has no user id yet); `by_user: HashMap<UserId, AccountKey>`;
  `Accounts { active: Option<AccountKey>, slots: BTreeMap<AccountKey, Slot> }`.
- `Slot` (moved out of `App`): `core` (`app.rs:431`), `early_events` (:432), `core_stopped` (:433), `user` (:511),
  `device` (:513), `name` (:516), `avatar` (:518), `rooms: Vec<RoomSummary>`, `unread: (u32, bool)`,
  `state: Restoring|Ready|SoftLogout|Adding`.
- Global (stays in `App`): host, host_events, window_*, last_unread (now the sum), next_toast_id, screen, overlay,
  extensions, server_info, auth, ghost_applied, *_generation, recording_pending, spell_check_*, appearance,
  incoming (rings tagged with their key), system_variant, presence, resume, update_*.
- Active-view state (cleared on every switch by new `App::clear_account_view`): pending_open/alias/link,
  autocorrect_revisions, text_rules_revision, saves, lightbox, video, recording, playback, voice_fetch, voice_room,
  avatars, indexing_*, display_*, invite_checks, call_screens, call_room, pending_declines, pending_lobby,
  live_shares, every `screens::*::State`. `clear_account_view` = the LoggedOut block `app.rs:903-929` + `on_event
  (LoggedOut)` to each screen except auth + `shell.reset_session()` (`shell/mod.rs:438`).
- Switch: `clear_account_view` → `active = key` → `SessionCmd::RestoreSession` to that core; it answers `Restored`
  at once (`restore.rs:49`), which runs the existing post-login path (`app.rs:932-944`, `app/session.rs:6`).
- Messages: `Message::Core(AccountKey, Event)`, `CoreStopped(AccountKey)`, `RoomListDiff(AccountKey, ..)`.
  `App::send` (`app.rs:785`) → active slot; new `send_to(key, cmd)`. Presence to every Ready slot.
- Background events (key ≠ active): only `RoomsEvt::Notification` (`navigation.rs:274`, with account label, not
  suppressed by focus), Session `OwnProfile`/`LoggedOut`/`SoftLogout`, incoming rings (toast "on <account>"; Answer
  switches first). Everything else dropped.
- Subscriptions (`app/view.rs:324`, `app/subscriptions.rs`): `CoreSource`/`RoomListSource` hash
  `("lattice-core", key)`, one pair per slot. Timeline, members, spaces, threads, frames: active slot only, key in
  their hash so a switch restarts them.
- Host (`host.rs:272`): `accounts: AccountsPort { start: Fn(AccountSlotReq) -> CoreHandle, stop: Fn(CoreHandle) }`;
  `HostNotification` (:159) gains `account: String` (label) and `account_id: String`; `HostEvent::OpenRoom(String)`
  (:152) → `OpenRoom { account: Option<String>, room: String }`. `ui::run(core, host)` (`app.rs:1467`) →
  `run(cores: Vec<CoreHandle>, host)`.

App
- `main.rs:147-158`: `SharedStores::new(&data_dir)`; `saved_accounts` → one core per id (`Saved(id)`), or one
  `Fresh` core when none. Sources set on every handle by `glue::start_core`. Restores staggered: first at boot, the
  UI restores the rest after it answers (one keyring prompt at a time).
- `glue.rs`: `CoreRegistry` (`Mutex<Vec<(CoreHandle, CoreShutdown)>>`); `stop` drains one in the background after
  its sign-out; exit drains all (`join_all`, 3 s each, `main.rs:224`). `notification_reporter` (`glue.rs:158`)
  passes the label and account.

## Phases (one commit each; `tools/check -p <crate>`, `--ship` for core/ui)
- [x] 1a Core: `AccountSlot`; restore/reauth/oidc read their slot; logout without client erases only its own
  account; `saved_accounts`. Done: `app/src/main.rs:147` CoreConfig literal still needs `account`. Files: `ports.rs`, `session/{restore,oidc,login,store,mod}.rs`, `lib.rs`,
  `test_util.rs`. Tests: restore_saved_slot_opens_that_account_not_the_first, fresh_slot_answers_login_required_
  without_keyring (counting SecretStore fake), logout_without_client_erases_only_own_account, reauth_uses_slot_account.
- [x] 1b Core: `SharedStores` (index/marker lock, shared settings, claim); login and restore claim before erasing
  or opening. Done: the account-files lock is keyed by data dir (`shared.rs`), so `erase_pending(data_dir)` keeps its signature. Files: `shared.rs` (new), `ports.rs`, `ctx.rs`, `session/{login,restore,store,error}.rs`, `lib.rs`,
  `test_util.rs`. Tests: login_of_open_account_is_refused_and_store_untouched, two_cores_saving_concurrently_keep_
  both_index_entries, settings_written_by_one_core_read_by_another, claim_released_on_logout (two Cores, mock server).
- [x] 2a UI plumbing, no behaviour change with N=1: `Accounts`/`Slot`/`AccountKey`, tagged messages, keyed
  subscriptions, `AccountsPort`, host shapes, `run(Vec<CoreHandle>)`. Done: a headless app keeps one slot with
  `core: None` (session state kept, as before); `App::with_host` wraps `App::with_cores`; `Host.accounts` is
  `Option<AccountsPort>` (`None` until phase 4); `HostNotification.account` = `account_id` = user id until 2b
  labels it; `by_user` deferred to 2b (no reader yet). Files: `app.rs`, `app/accounts.rs` (new), `app/{subscriptions,
  view,navigation,calls,dialogs,intents}.rs`, `host.rs`, `app/tests/*` (via `core_event`/`room_list_diff`),
  `tests/smoke.rs`, `benches/perf.rs`, `app/src/{main,glue}.rs`, `gallery/src/pages/screens/app.rs`. Tests: none
  added; ui 3576 (`--ship` 3579), app 13, gallery 864 green.
- [x] 2b UI behaviour: clear_account_view, switch, background filter, summed badge, labelled notifications, add
  (Fresh slot; active on LoggedIn; Cancel stops it), sign out one, staggered restore, call/live-share guard. Files:
  `app.rs`, `app/{accounts,navigation,calls}.rs`, `app/tests/{accounts,mod}.rs`. Tests: switch_clears_view_and_
  restores_target, background_notification_shown_with_label_even_when_focused, badge_is_sum, background_timeline_
  event_dropped, sign_out_active_switches_to_next, last_sign_out_shows_auth, add_then_cancel_stops_fresh_core,
  switch_blocked_during_call, notification_click_switches_then_opens, switch_leaves_no_field_of_previous_account.
  Done: `accounts.rs` holds the logic; `auth::State::restore()` (`screens/auth/mod.rs`) is the one addition outside the
  list (switch and add both ask the core through it). Ring label is `Room (account)` as literal text: `w14.ftl` is not
  loaded (`i18n/langs.rs` is outside w14's globs). Presence to every slot is not done. Background `Restored`/
  `LoginRequired` answers are kept for the staggered restore. Tests: ui 3586 (`--ship` 3589), app 13, gallery 864 green.
- [x] 3 UI menu and auth: `menu::Item::Account` (`widgets/menu.rs:69`), Accounts group, Add account, trigger dot,
  auth add mode with Cancel. Files: `widgets/menu.rs`, `screens/shell/{mod,view}.rs`, `screens/auth/mod.rs`,
  `i18n/en/w14.ftl`, `app.rs`. Tests: menu lists accounts (active checked), streamer mode hides ids, add item asks
  auth add mode, add mode cancel returns to shell.
- [x] 4 App wiring: SharedStores, one core per saved account, CoreRegistry, AccountsPort, drain all, notification
  account. Files: `app/src/{main,glue}.rs`. Tests: registry_drains_all_cores, stop_drains_one_and_forgets_it, click payload
  mapping (notification_click_round_trips_the_account). Host shape unchanged. Measure RSS/idle CPU with 1/3/5 accounts →
  `plan/sdk-notes/session.md`. RSS measurement pending (manual).
- [x] 5 Platform (`0dae797`; phase 4 must decode clicks with `parse_click_payload` in glue.rs): `Notification` (`platform/src/notifications/mod.rs:206`) gains `account_label` (Linux summary
  suffix, macOS subtitle, Windows attribution); click returns `(account, room)`. Can run alongside 1a-2b.
- [x] 6 Gallery: shell `user_menu_accounts` (3 accounts, unread, highlight), auth `add_account` fixtures.
Order: 1a → 1b → 2a → 2b → {3, 4} → 6; 5 in parallel.

## Risks
- Memory/CPU per account (full Client: sliding sync, SQLite, crypto, event cache, search index): unmeasured;
  background slots subscribe to the room list only; measure in phase 4.
- SDK store locks: two clients on one store dir corrupt olm state; the 1b claim (before `store::erase`,
  `login.rs:103`) is the only guard.
- Shared files (`accounts.json`, erase marker, `settings.json`) serialised by SharedStores; media cache checked in 1b:
  writes go through temp + rename (`media/cache.rs:83` `store`, called by `media/fetch.rs:200`), so two cores are safe.
- Keyring: 2N items at startup, macOS may prompt per item: restores staggered; Fresh and saved_accounts never touch it.
- `--profile` stays the isolation unit; keyring keys are not profile-scoped (`platform/src/secrets/mod.rs:28`):
  same user in two profiles shares entries (already true); documented, not fixed in W14.
- Switch leaks: any `App` field not cleared shows A's data under B: 2b test over the field list.
- `RequestId::next()` must stay process-global unique across cores.

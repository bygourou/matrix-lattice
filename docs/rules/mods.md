# Rules — a Settings › Features mod

Start with `tools/new-mod <key>` (`--entry` for a menu entry): it creates the files of a mod that
works, with one example setting, and prints the lines to paste. **Worked example:** `text_replace`
in each folder below (its ids keep the older `w10-` prefix).

| Part | File | Registered in |
|---|---|---|
| Stored key, default, names | row of `core-api/src/extras/features.rs` | the row is enough |
| Commands, events, settings type | `core-api/src/extras/mods/<mod>.rs` | `mods.rs` beside |
| Logic, store, hooks | `core/src/extras/mods/<mod>.rs` | `mods.rs` beside |
| State, settings page, dialog (`UiMod`) | `ui-extras/src/extras/mods/<mod>.rs` | `mods.rs` beside |
| Menu entries, composer buttons, tiles | `ui/src/extensions/mods/<mod>.rs` (if any) | `mods.rs` beside |
| Gallery page on `FakeExtrasCore` | `gallery/src/pages/extras/<mod>.rs` | `mod.rs` beside |
| Strings | `i18n/en/mod-<key>.ftl`, `i18n/_manual/fr/mod-<key>.ftl` | found by `tools/import_element_i18n.py`: run it |

Registration lists hold one line per mod and merge by themselves (`merge=union` in
`.gitattributes`). Keep each row on one line, don't reorder them. `langs.rs` is generated: run the
import again after a merge.

## Checklist

- **Off by default.** `off` in the feature row. Off means no request, no task, no entry shown.
- **Stored names are final.** The feature key, the `ModSettings` key and, once it has a migration,
  the module name are in users' stores.
- **Schema.** Own tables only, named `mod_<module>_…`, in `ModHooks::MIGRATIONS`; append, never edit
  one that shipped. Don't add numbered migrations to the shared store. Settings: `ModSettings<T>`,
  with `Default` and `#[serde(default)]`.
- **Logout reset.** `ModHooks::logout` pushes the empty state and drops what is in memory. In the
  UI, `UiMod::reset` restores the default; override it only for what isn't the account's. Test it:
  log in, change, log out, log in (the scaffold has this test).
- **Late answers.** Core: `status::for_account` answers only for the account that asked. UI: apply
  only the answer of the request awaited. Every `RequestId` gets exactly one answer.
- **Login is quick.** `ModHooks::login` runs mod after mod: no network there, start a task.
- **Privacy.** The description says what leaves the device and to whom. Message text goes to a third
  party only on an explicit action, or a setting that says so. Never log message text, typed text,
  keys or URLs: commands and events are logged, so such a field gets a type whose `Debug` hides it
  (`Secret`, `RuleText`).
- **Third-party servers.** Only through `core/src/extras/http.rs`: `ClientSlot` (device proxy),
  `fetch` (size cap), `Hosts` (allow-list, redirects included) or `user_server_client` for a server
  the user typed, `store_key` for API keys (keyring, never the store). Check
  `features::feature_owner` before each request. Tests: `http::mock::MockApi`.
- **Streamer mode.** Names, avatars and message text the mod shows outside the timeline are hidden
  when `widgets::avatar::streamer_mode()` is on; the avatar widget does it by itself.
- **French.** Every English string has a French one; `import_element_i18n.py --check` fails
  without it, and on a `TODO` left by the scaffold.
- **Gallery.** Fixtures for loading, empty, error, long content, and the dialog if there is one.
- **Entries.** An entry reads `extras::State::is_enabled` and sends its message with `ext(..)`.
  A mod asks for its dialog, its closing or a toast
  through `Intent`: `OpenModDialog`, `CloseOverlay`, `Toast`.

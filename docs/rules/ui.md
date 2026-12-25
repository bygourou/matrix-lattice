# Rules — crates/ui and crates/gallery

## Structure

**Reference slice (copy it):** `ui/src/screens/server_info/` and its gallery page
(`gallery/src/pages/reference/`), built in W5.1 on top of the core slice of W0.9.

- One folder per screen in `ui/src/screens/<screen>/`: `mod.rs` (state + `Message` +
  `update` + `view`), sub-views in sibling files. `update` returns `Task<Message>`;
  `view` is pure (no I/O, no locking, no allocation-heavy work per frame).
- Talk to core only by sending `core_api::Command` and handling `core_api::Event`.
- Split screen crates: `crates/ui-extras` holds `screens/extras` (native mods: Extensions tab, mod UIs); `crates/ui-screens-misc` holds `screens/{auth, call, dialogs, misc, search, server_info}`; `ui` re-exports them under `ui::screens::*`.
- Split screen crates: `crates/ui-screens-settings` holds `screens/{user_settings,room_settings,verification}`; `ui` re-exports them as `ui::screens::{user_settings,room_settings,verification}`.
- `crates/ui-screens-room` holds `screens/{room,composer,message_dialogs,thread}`; `ui` re-exports them under `ui::screens::*`.
- `crates/ui-screens-nav` holds `screens/{spaces,room_list,right_panel,shell}`; `ui` re-exports them under `ui::screens::*`.
- Use widgets from `ui::widgets` only. A missing widget is a W5 task, not a local copy.
- Shared chrome lives in `crates/ui-kit` (theme, i18n and `t!`, widgets, host, keymap,
  permalink, message_ref, display_prefs); `ui` re-exports it under the old paths
  (`ui::widgets`, `ui::theme::Tokens`, `crate::widgets` …), so keep importing them unchanged.
  A change to a widget, token or translation belongs in `ui-kit`.
- Menus, settings tabs, composer buttons, space-bar slots and tile overlays must also
  render the entries of the extension registries (`ui/src/extensions/mod.rs`); a
  workstream adds entries only in its own `ui/src/extensions/<ws>.rs`, a mod in
  `ui/src/extensions/mods/<mod>.rs` (`docs/rules/mods.md`).
- Gallery pages and fixtures go in your workstream's folder
  (`gallery/src/{pages,fixtures}/<widgets|screens|call|extras>/`; `pages/reference/` holds
the reference slice), registered in that
  folder's `mod.rs`.

## Look and text

- Colours, spacing, radii and fonts come from the active `ui::theme::Tokens` value. **No colour literals**
  (the `tools/check` colour grep scans `crates/ui*/src` and `crates/gallery/src`, skipping
  `crates/ui-kit/src/theme/`):
  themes (W10.13) override tokens, so a literal breaks theming.
- Every user-visible string through `t!("key")`, keys added to your workstream's
  `i18n/en/<ws>.ftl`; reuse element-web key names
  (`apps/web/src/i18n/strings/en_EN.json`) when the string exists there. After adding or
  changing English keys: add the French line to `i18n/_manual/fr/<ws>.ftl` (unless Element
  already translates it), then run `python3 tools/import_element_i18n.py` to regenerate
  `i18n/<lang>/`; CI fails when they are stale (`--check`).
- Every interactive widget is reachable by keyboard and has an accessible label.

## Gallery (mandatory)

- Every screen and widget has a gallery page with fixtures in `gallery/src/fixtures/`
  (light + dark), including empty, loading, error and long-content states.
- A screen is built against fixtures first, then wired to core.
- Verify with `tools/ui-dump <page>` (text, cheap). Use `tools/shot <page>` only when
  the task is about looks, and look at the PNG once.

## Performance

- Lists use the virtualised list widget (W5.4) and apply `ListDiff` incrementally.
- Images are decoded off the UI thread and cached; animations pause off-screen.

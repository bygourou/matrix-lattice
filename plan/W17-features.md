# W17 — Lattice 1.1.0 mods (Settings › Features)

Integration branch ws/1.1. Designs: docs/design/w17-mods.md. New mods are default-off, per account, local-only
unless the line says otherwise. Decisions (lead, 2026-12-24, PO asked to apply recommendations): see the design doc § Decisions.

Merge order: wave 1 → foundation → sounds before the reminders platform step, split/commands before the image
editor, app lock before tabs. Wave-1 lanes may each append "migration 16": the lead renumbers at merge.

## Wave 1 — small, local (started before the foundation, old shape)
- [x] 17.1 Split long messages — lane 11-composer
- [x] 17.2 Custom /commands — lane 11-composer, after 17.1
- [x] 17.3 User notes — lane 11-people
- [x] 17.7 Code link previews — lane 11-people, after 17.3
- [x] 17.4 Playback speed (pitch kept, WSOLA) — lane 11-audio
- [x] 17.9 Custom notification sounds — lane 11-audio, after 17.4

## Wave 0 — foundation (one lane, after wave 1 merges; makes the next mods cheap and conflict-free)
- [x] 17.0.1 Declarative feature table: one `features!{}` macro generates FeatureId, ALL, key(), default_enabled(), i18n key names; settings.rs uses tr(). S
- [x] 17.0.2 Per-mod sub-enums `ExtrasCmd::<Mod>(<Mod>Cmd)` / `ExtrasEvt::<Mod>(<Mod>Evt)` in core-api/src/extras/<mod>.rs, one dispatch arm each. S
- [x] 17.0.3 `ModHooks` login/logout slice in extras/mods.rs (no more forgotten logout resets); migrate text_replace, choices, gif as proof. M
- [x] 17.0.4 Per-mod schema (`mod_schema` table, per-mod MIGRATIONS) + `ModSettings<T>` JSON helper over the settings table. M
- [x] 17.0.5 Per-mod i18n files i18n/en/mod-<key>.ftl + _manual/fr; en⇒fr parity in import_element_i18n.py --check; fix 2 missing gif fr keys. S
- [x] 17.0.6 UI mod shape: ui-extras/src/extras/mods.rs aggregator (state, Message, update, event, reset, settings page); ui/src/extensions/mods/<key>.rs. M
- [x] 17.0.7 Shared external-HTTP helper extras/http.rs (client slot, proxy, caps, allow-list, keyring secret) + wiremock test helper; gif + autocorrect migrated. M
- [x] 17.0.8 Test helpers: core `extras_test::logged_in()`, gallery `FakeExtrasCore`. S
- [x] 17.0.9 tools/new-mod <key> scaffold + docs/rules/mods.md checklist (privacy, default-off, streamer mode, logout reset, fr strings, gallery states). S

## Wave 2 — after the foundation, parallel lanes
- [ ] 17.5 Message reminders (+ notification click carries an event id) — lane D. M
- [x] 17.6 Translate messages (explicit click only; LibreTranslate, DeepL, OpenAI-compatible) — lane E. M/L
- [ ] 17.8 Search filters, local index only (spike first) — lane F. M
- [x] 17.14 Back/forward history (navigation funnel) — lane J. S/M

## Wave 3 — structural
- [ ] 17.15 Theme editor for everyone (Em, 2026-12-26; before 17.10) — next free lane. L
- [ ] 17.10 Room folders & labels (local) — lane H. L
- [ ] 17.11 Image editor before send — lane I. L
- [ ] 17.12 App lock (all accounts, Settings › Security) — lane J, after 17.14. L
- [ ] 17.13 Room tabs — lane J, after 17.12. L

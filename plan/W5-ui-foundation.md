# W5 — UI foundation (iced)

Owns `crates/ui/src/{theme,widgets,i18n}/`, `crates/ui/assets/{fonts,emoji,icons}/`,
gallery core + widget pages, `i18n/en/w5.ftl` (exact globs: `plan/ownership.txt`).
Reference: Compound tokens and icons in `reference/compound-tokens/package/`;
`apps/web/res/css/_common.pcss`, `apps/web/res/themes/` in `reference/element-web/`.

Every widget gets a gallery page with light + dark variants, verified with
`tools/ui-dump` / `tools/shot` (built in 5.1, see `docs/testing.md`).

- [x] **5.0 iced spike — go/no-go** (M1, before anything else in W5/W6) — on the pinned
  iced, prove: selectable + copyable rich text across a timeline item, IME input
  (CJK, dead keys) in a text editor with inline decorations (underlines), animated
  GIF/WebP, headless render to PNG, AccessKit status, 10k-row list scrolling. Write the
  result here; if a must-have fails, stop and decide the toolkit (e.g. Slint, egui)
  before W5/W6 start.
  **Result (2026-11-04): GO for iced 0.14.0** (latest release; pin `=0.14.0`, `iced_test`
  `=0.14.0`). Spike: `~/Desktop/lattice-spike` (throwaway, `cargo test --release`,
  PNGs in `target/spike-shots/`). Proven headless only; on-screen checks noted below.
  - Selectable rich text: **GO, custom widget**. Stock `text`/`rich_text` have no
    selection. ~250-line widget on `Paragraph` (one per hard line, since `hit_test`
    drops the line index); drag across sender/body/quote, Ctrl+C + primary selection,
    bold/link/CJK/emoji. Fixes for 5.5: the highlight starts ~1 glyph early at span
    edges, and there's no double-click word select yet.
  - IME + dead keys + decorations: **GO**. Stock `text_editor` handles IME
    preedit/commit (`日本`) and reports the candidate-window rect on redraw. Dead key →
    `é` works. Underlines: the highlighter `Format` has no underline, so a wrapper keeps
    a shadow `text::Editor` and draws dotted underlines from range rects (exact
    alignment). The shadow editor breaks if the editor scrolls internally, so 5.6c
    forks `text_editor`. Still to check by hand: real fcitx5/IBus.
  - Animated GIF/WebP: **GO, own player**. No built-in animation. Decode with `image`
    `AnimationDecoder` (<1 ms for 4 frames), one `Handle` per frame made once, swap on
    an `iced::time::every` tick. **`image` must be a direct `ui` dep** (W0.1).
  - Headless render to PNG: **GO**. tiny-skia and wgpu both render offscreen
    (`Renderer::new(.., backend)` + `screenshot`). Gotchas for 5.1: `iced_test::Simulator`
    hard-wires `clipboard::Null` and builds its UI once, so `ui-dump` needs its own
    loop (`UserInterface` + cache + memory clipboard).
  - AccessKit: **NO-GO in iced, accepted gap** (status item, not a blocker per the
    overview risks). There's no a11y code in 0.14.0. Upstream issue iced-rs/iced#552 is
    open, and only forks (e.g. `toddy-iced`) wire AccessKit. W5 tracks this and keeps
    the `accesskit_winit` fallback plan.
  - 10k-row list: **GO, windowed only**. Naive `scrollable(column)` of 10k rows costs
    ~16–18 ms/frame layout plus ~22 ms draw (misses 60 fps, 0.4–0.9 s cold build).
    Windowed (visible ±5 rows + spacers) costs 0.1 ms/frame layout and 4–7 ms draw incl.
    readback, flat at 100k rows. 5.4 must virtualise.
- [x] **5.1 Gallery + agent UI tools** (M1) — page registry with fixtures; scripts
  `tools/ui-dump <page> [--state <fixture>] [--script <file>]` (headless via `iced_test`:
  prints an indented text tree of widgets with labels, values, enabled/focus state;
  `--script` replays clicks/keys and dumps after each step) and
  `tools/shot <page> [--fixture <name>] [--dark]` (800 px PNG to `target/shots/`). Output contract in
  `docs/testing.md`: short, stable, diffable. First page: the server-info screen of the
  W0.9 reference slice (screen + fixtures + a test asserting its `ui-dump`), which
  becomes the UI reference slice named in `docs/rules/ui.md`.
  Done in 5.1a harness / 5.1b slice / 5.1c review fixes. Deviations: flag is `--fixture` (not `--state`); `ui-dump` can't show buttons (iced `Operation` doesn't report them: they appear as containers, `click "<label>"` hits the label) nor their disabled state; `t!` takes no arguments yet ("and N more" is assembled in Rust, fix in 5.11a); PNGs are uncompressed (~5 MB for tall pages, height capped at 2400 px; `png` isn't a declared gallery dep); screens can't read `Tokens` yet (5.2d).
- [x] **5.2 Theme & tokens** (M1) — done as 5.2a tokens, 5.2c cascade + generator, 5.2b fonts/system theme/scaling. In `ui/src/theme/{mod.rs,tokens/,fonts/}`: runtime `Tokens` struct (colour, type scale,
  spacing, radii) generated from the Compound CSS files, with light/dark/high-contrast
  defaults as consts; widgets read the active `Tokens` value, never consts, so themes
  (W10.13) can override any token. System theme follow (`dark-light`), font size
  scaling, bundled Inter + emoji font (Twemoji/Noto Color Emoji) in `ui/assets/fonts/`.
  - 5.2a/c: Compound has no radius tokens, so `Radius` is ours (0/4/8/12/16/full), accepted; gradients, border widths, font families not generated. Overriding a primitive cascades to semantics (5.2c); regenerate with `python3 -I tools/gen_tokens.py` (`--check` in CI).
  - 5.2b: fonts per D23 from official releases (`ui/assets/fonts/SOURCES.md`); colour emoji proven (gallery `emoji` page + test; fallback reaches Twemoji, system Noto not needed). Open: flag sequences (🇫🇷) render as boxed letters, not joined; `system_theme_changes` untested live; Help & About must show `w5-emoji-attribution` (W6).
  - 5.2d done: `theme::active()`/`set_active()` (process-wide, cached iced Theme), gallery `--theme light|dark|light-hc|dark-hc` (`--dark` = alias, no longer needs `--shot`), `server_info` migrated to tokens.
  - 5.1d/e done: shots use the `png` crate; harness sends a redraw before drawing so controls show their real state.
- [x] **5.3a Base widgets: display** (M1) — avatar (image/initials, presence dot),
  badge/counter, button variants, icon set (Compound icons as SVG), separator, spinner.
  Deviations: 52 Compound icons (names in `ui/assets/icons/SOURCES.md`); licence: Compound icons are AGPL-3.0-or-later, settled by D25 (Lattice is AGPL-3.0-or-later); icons carry no accessible name yet (5.13); buttons have no focus ring (iced 0.14); `close-circle` has no Compound equivalent; avatar initials grapheme handling is approximate (no unicode-segmentation dep).
- [x] **5.3b Base widgets: inputs** (M1) — text field, toggle, checkbox, radio, dropdown.
  Deviations: only `text_field` is keyboard reachable: iced 0.14 checkbox/toggler/radio/pick_list have no focus/key handling (known gap, 5.13); radio and dropdown cannot be disabled; a disabled text field still takes focus on click; labels are not linked to inputs (5.13). Toggle/radio/dropdown labels are not clickable by `ui-dump` scripts.
- [x] **5.3c Base widgets: overlays** (M1) — tooltip, menu/context menu, modal dialog,
  toast, tabs.
  Deviations: keyboard gap (D24): tooltip is pointer-only, menus cannot be opened from Tab/Enter and have no arrow navigation (Escape and press-outside close), modal has no Escape/focus trap (the screen maps Escape via a key subscription); all closed by 5.13. `context_menu` takes `on_open`/`on_close` messages; `menu_button` takes `enabled`. Right-click opening is tested at state level only (harness cannot right-click). Toasts: max 4 visible, errors sticky, so 4 sticky errors block timed toasts; queued timers start when visible (intended). No `i18n` keys (gallery text is plain English like the inputs page).
- [x] **5.4a Virtualised list: core** (M1) — variable-height rows, measured lazily,
  `ListDiff` applied without full relayout, scroll-to-item.
  Deviation: structural diffs rebuild the Fenwick height trees (O(n), no relayout); on-screen scrolling/measuring not verified (no `ui-dump` yet, gallery page is static).
- [x] **5.4b Virtualised list: timeline mode** (M1) — bottom-anchored, load-more
  callbacks at both edges, keeps scroll position on prepend.
  Verified by unit tests and gallery dump only, not on screen: the screen must run the first `scroll_to_end()` task and forward `apply_diff_task()`'s task (gallery has no runtime); edge requests are data (`take_edge_request`/`finish_edge`), not callbacks. Open for 5.4c: structural diffs rebuild the height trees (O(n)).
- [x] **5.4c Virtualised list: benchmark** (M1) — 10k mixed-height items: scroll at
  60 fps, prepend 50 items without jump; criterion bench + numbers in this file.
  Criterion bench (`crates/ui/benches/virtual_list.rs`, `tools/cargo bench -p ui --bench virtual_list`; public API only, so no real viewport): State::new 10k 36.7 µs; 50 PushFront on 10k timeline 1.73 ms; 100 measured reports 15.8 µs; visible_range after scroll 2.3 µs. Also kept: interim `#[ignore]` timing tests (`widgets/virtual_list/perf.rs`, gallery `virtual_list_perf.rs`), run with `tools/cargo test --release -p ui virtual_list::perf -- --include-ignored --nocapture`.
  Numbers (release, Ryzen 7 7735HS, tiny-skia CPU raster at 800x600, so a GPU window differs): plain scroll frame n=500 mean 4.9 / p95 6.4 / max 12.0 ms (layout 1.7, raster+readback 3.2); timeline at bottom n=300 mean 7.4 / p95 8.7 / max 10.7 ms (raster 7.3); 50 PushFront on 10k: 3.3 ms mean (O(n) tree rebuild per diff, as known); measured burst of 100 rows 0.03 ms; prepend jump max 0.002 px (asserted <= 1 px, height model not real layouts). 16 ms target met.
- [x] **5.5a Rich text: structure** (M1) — sanitised HTML subset → iced rich text spans:
  bold/italic/strike/code/links, lists, blockquote, headings, pre.
  Deviations: `widgets/rich_text/{model,parse,view}.rs`: own html5ever TreeSink into a `Doc`/`Block`/`Inline` model (limits: 256 KiB, 5000 nodes, depth 32; hrefs only http/https/mailto/matrix), view from Tokens. Text is NOT selectable (stock iced `rich_text`; the spike's custom selectable widget is the new task 5.5c). Links and code blocks are pointer-only (D24, 5.13); monospace uses `Font::MONOSPACE` (no mono token, W10.13). Code `language` is parsed but not drawn (5.5b highlighting). `ui-dump` cannot see rich text content (iced `Rich` is not reported to `Operation`): the gallery page prints a "Plain text:" line for tests. Spoilers, pills and custom emoji are 5.5b (hooks marked in `parse.rs`).
- [x] **5.5c Rich text: selection** (M1) — custom selectable text widget from the 5.0 spike
  (Paragraph per hard line, drag across blocks, Ctrl+C + primary selection, double-click word
  select, fix the highlight starting ~1 glyph early at span edges), used by the `rich_text` view.
  Deviations: `rich_text/{doc_widget,flow,select}.rs`: ONE widget lays out the whole `Doc` (replaces the iced column; `rich_text(doc, revealed, on_click)` unchanged, `Target` now `Hash`), selection state is widget-internal. Drag across blocks, double-click word, triple-click block, Shift+click, Ctrl+C (Standard) and Primary clipboard on Linux, Ctrl+A only for the focused/last-clicked doc, a drag over a link does not click it (4 px threshold). Copied text keeps list markers, code verbatim, pills/links by label, custom emoji as `:shortcode:`; hidden spoilers copy as `[spoiler]` and draw no glyphs even when selected. `ui-dump` now sees rich text via `Operation::text`. Selection colour is `bg_accent_selected` (no dedicated token yet). Limits: mixed LTR/RTL selections highlight per logical run (pinned by a test); `flatten` runs per view call (cost noted in `view.rs`); inline custom-emoji images still not possible (iced paragraphs cannot embed images; needs per-glyph drawing, future task); `tools/shot --script` added but the script resolves a label to the centre of its row, so the scripted shot does not show a selection on the text yet. Harness script steps `double`, `drag`, `copy`.
- [x] **5.5b Rich text: extras** (M1) — syntect highlighting in pre/code, spoilers,
  pills (user/room mentions), custom emoji images, emoji-only big render.
  Deviations: custom emoji are drawn as their `:shortcode:` (iced rich text spans cannot embed images; inline images move to 5.5c, `Doc::emoji_mxc_uris()` lets the screen prefetch). Syntect highlighting maps scopes to Tokens colours (not syntect themes, which carry RGB literals), runs at parse time (callers parse off the UI thread and cache the `Doc`; `highlight::prewarm()` loads the syntax set), bounded to 20 000 bytes / 500 lines, only for an explicit language. View signature: `rich_text(doc, revealed, on_click)` with `Target::{Href, Spoiler}`; notifications must use `Doc::plain_text_hiding_spoilers`. Spoiler reason is not stored; hidden spoilers keep their width as a solid block. Pills have no "mentions me" highlight (screen concern). Big emoji: 3x body, capped at 48 px (constants, no token).
- [x] **5.5d Shared helpers for W6** (M1, requested by W9) — `t!("key", name = value)` with Fluent arguments (`i18n::tr_args`), and `ui::widgets::time` (local-zone clock, room-list label, date separator, full timestamp, 12h/24h; names via `w5-time-*` keys). W6's `room_list/time.rs` (UTC only) should switch to it. Deviation: extra `ClockFormat` parameter and `fixed_zone` helper (gallery has no chrono dep).
- [x] **5.6a Composer: editing** (M1) — multi-line editor with IME, selection,
  undo/redo, Enter sends / Shift+Enter newline, Up in empty composer = edit last.
  Deviations: `widgets/composer/{mod,history,keys,view}.rs` on stock iced `text_editor`; API `State::{new,text,is_empty,set_text,clear,set_enabled,take_outbox,update}`, `Message::{Edit,Undo,Redo,Submit,EditLast}`, `Out::{Submit(String),EditLast,TextChanged}`, `view(&State, Arc<Tokens>)`. Enter during an IME preedit still submits (stock editor keeps preedit private; fix by forking `text_editor` in 5.6c); real fcitx5/IBus untested. Only plain Enter submits (Ctrl/Alt/Cmd+Enter = newline). Submit keeps the text: the app calls `clear()` after a successful send. 64 KiB cap (paste is cut, typing refused). Undo/redo/`set_text` reset the scroll position; `set_text` puts the caret at the end. No accessible label (5.13). The gallery harness cannot focus the editor, so key tests use the iced_test Simulator.
- [x] **5.6b Composer: paste & markdown** (M1) — paste text and images (image → upload
  event), markdown mode as the default.
  Deviations: ui cannot read clipboard images (arboard is platform-only): Ctrl/Cmd+V, Ctrl+Shift+V and Shift+Insert paste text through iced and emit `Out::PasteRequested`; the app answers with `Message::AttachmentAdded(Attachment)` or `State::add_attachment(..) -> Result<Task<Message>, AttachError>` (thumbnail decoded in `spawn_blocking`, answered by `Message::ThumbnailReady`; header check 40 MP + 64 MiB alloc, so the effective bound is ~16 MP). `update` now returns `Task<Message>`. `Out::Submit { text, format: TextFormat, attachments }`; `Out::AttachmentRejected(AttachError)` with `user_message()`. Limits: 100 MiB per file, 200 MiB total, 10 files. Markdown default with a toggle; one-shot `/plain ` and `/markdown ` prefixes (case-sensitive; a dangling prefix sends nothing, or an empty body with attachments); other slash commands (`/me`) are the screen's. Drag-and-drop file reading is the app's job. Error wording is ours (no Element key found). No real clipboard or file-drop test.
- [x] **5.6c Composer: decorations** (M1) — decoration API: providers return ranges +
  style (underline colour) + click callback, popover anchored on the range (used by
  spellcheck 7.11 and autocorrect 10.12).
  Deviations: data-driven, no provider trait: the owning workstream calls `State::set_decorations(source, Vec<Decoration>)` (byte ranges on char boundaries, max 500 per source, `clear_decorations(source)`), decorations are remapped through edits (exact change from the caret offset; `change_between` fallback for undo/redo/set_text), a click emits `Out::DecorationClicked { source, id, anchor: Rectangle }` (window coordinates) and the screen opens `menu` at the anchor; `State::replace_range(range, &str)` is one history step. The composer now uses a FORK of iced's `text_editor` (`composer/editor.rs`, MIT credit) so underlines (Tokens colours, solid or squiggly, <= 64 quads per segment) follow the internal scroll; it also fixes the IME gap of 5.6a (Enter during an open preedit does not submit). Decoration tooltips are stored, not drawn. Undo does not restore decorations that were replaced, capped or deleted. Real IME (fcitx5/IBus) and macOS/Windows unverified.
- [x] **5.5e W6 widget requests** (M1) — Toast takes up to two actions (`.action()` appends, third ignored; all in link style); `icon::icon_trigger(..) -> Button` usable as `menu_button` trigger (`icon_button` wraps it); `tools/ui-dump --max-lines N` (default 400, 0 = all).
- [ ] **5.7 Rich text composer** (M2) — WYSIWYG mode backed by `wysiwyg` crate model:
  formatting toolbar, links, lists, code blocks, inline pills.
- [x] **5.8 Autocomplete popup** (M2, done early for W6 6.5b) — generic provider API (users, rooms, emoji,
  commands) with keyboard navigation.
  Deviations: `widgets/autocomplete/{mod,trigger,view}.rs`. Pure `detect(text, caret_byte)` (`@`/`#` at start or after whitespace/`(`; `:` needs 2+ chars, not after a digit, a complete `:x:` is None; `/` only as the first char). Data-only providers: workstreams answer `Out::Query` with `State::set_suggestions(Suggestions{kind, query, items: Vec<Item>})` (stale answers ignored), built-in `provider::emoji`. Accept via `autocomplete::apply(&mut composer::State, &Trigger, &Item)` (replaces trigger..token end, adds a space, one undo step; returns false if the text changed). Composer integration without touching `composer::Out`: `set_autocomplete_open(bool)`, `caret_byte()`, `take_autocomplete_keys() -> Vec<Key>` (Up/Down/Tab/Shift+Tab/Enter/Esc; `Routing {Closed, EscapeOnly, Navigation}`; nothing routed during an IME preedit; queue capped at 16). The app calls `on_text(text, caret)` after each edit. The panel is drawn in the flow (the screen places it above the composer), not as an overlay Popover. Rows are pointer-clickable, no screen-reader labels (5.13). The screen wiring is W6 6.5b.
- [x] **5.5f Icons and content button (W6 request)** — 16 more Compound icons (Shield, Emoji, SendSolid, LockSolid, Sticker, Block, LeftPanelClose, ErrorSolid, CheckCircleSolid, InfoSolid, Help, Explore, Public, VideoCallSolid, VoiceCall, Unpin; no `warning-solid`/`shield-solid` in the package), `button::content(content, on_press)`: transparent clickable-content button (reply quotes, rows, tiles).
- [x] **5.9 Emoji picker** (M2, done early for W6 6.5b) — categories, search, skin tones, recent, data from
  `emojibase` JSON bundled at build time.
  Deviations: data is `emojibase-data@16.0.3` (en `data.json` + GitHub shortcodes, MIT; provenance in `ui/assets/emoji/SOURCES.md`) embedded with `include_str!` and parsed once; emoji newer than Emoji 14 are dropped (the bundled Twemoji font stops there). API `emoji_picker::{State::new(&[String]), update, take_outbox -> Out::{Picked(String), Closed}, view(&State), WIDTH/HEIGHT, focus_task(), subscription() (Escape), prewarm(), recent(), tone()}`, `data::{search, by_shortcode, lookup, Emoji, Group}` (aliases and FE0F-insensitive), `recent::{load, push, CAP=36}` (the app persists recents and tone). English only until 5.11a. Cells, tabs and swatches are pointer-only (D24/5.13). Per-emoji tone choice is not offered (one default tone). Open: after a search or category change the footer may name a cell that is no longer shown.
- [x] **5.10a Media widgets: M1** — image (incl. animated GIF/WebP, paused when
  off-screen) with blurhash placeholder, file tile, video tile ("open externally" fallback).
  Deviations: `widgets/media/{image,animation,blurhash,file_tile,video_tile}.rs`; API `ImageView::new(declared, max, placeholder)`, `start(Arc<Vec<u8>>) -> Task<Message>` (decode in `spawn_blocking`; 40 MP header check, 512 MiB alloc cap (peak ~280 MB for 40 MP RGB), animations capped at 200 frames / 64 MiB, a first frame over the cap stays a still; WebP has no decoder limits in image 0.25, bounded by the header check and frame budget), `tick(Duration)`, `set_visible`, `set_reduce_motion`, `wants_ticks()`, `view(on_press)`; `file_tile(&FileInfo, progress, on_download)`; `video_tile(&ImageView, Option<Duration>, on_play)`. The screen reserves the declared size so rows do not jump, runs `iced::time::every` while `wants_ticks()` and sets visibility from the virtual list. Gallery decodes synchronously (no runtime) and advances animation with a button. Clickable image and play button have no accessible name (5.13). Known same-size bug elsewhere: composer `size_label` shows "1024 KB" at 1 MiB-1.
- [x] **5.10b Media widgets: M2** — lightbox (zoom/pan), in-app video player behind the
  `video` feature (gstreamer), audio/voice player with waveform.
  Gap (wave 9 audit): none of the three exists yet (`widgets/media` notes them as M2). W9 scope for
  wave 9: the lightbox (zoom/pan); video and audio stay out (no gstreamer/libasound here).
- [x] **5.11a i18n: languages** (M2, done early for W6 6.12a) — Fluent loader for all languages behind the W0.4
  `t!()` macro, language switch at runtime, RTL layout flag.
  Deviations: `ui/src/i18n/{mod,langs,negotiate}.rs`. Process-wide switchable catalog (thread-safe Fluent bundle in an `RwLock<Arc<Catalog>>`), fallback chain selected -> English -> key, missing keys/format errors logged once each (capped at 1024). API: `languages()` (user-facing list: tag, endonym, rtl), `languages_with_qa()`, `language_name`, `current_language`, `set_language(tag) -> Result`, `initial_language(saved)`, `is_rtl`/`direction`, `revision()` (change counter), `negotiate(requested, available)`, `system_languages()` (GNU LC_ALL/LC_MESSAGES/LANG/LANGUAGE rules; Windows/macOS preferences are the platform's to feed into `negotiate`). Only English ships today: adding a language = a `langs.rs` table entry + `i18n/<tag>/*.ftl` (5.11b will generate the table). QA pseudo-locale `en-XA` transforms formatted output (string args untouched) to spot hard-coded strings. RTL is a flag only (iced has no mirroring; `set_use_isolating(false)` must be revisited when an RTL language ships). Tests that switch language use the `#[doc(hidden)] i18n::isolate_for_tests()` thread-local guard (public by necessity, test-only by convention); the global write path of `set_language` is not exercised by a test (it would race the other English-asserting tests). Negotiation has no CLDR aliases (zh-TW vs zh-Hant, no vs nb).
- [x] **5.11b i18n: import** (M2) — `tools/import_element_i18n.py`: element-web
  `apps/web/src/i18n/strings/*.json` → `i18n/<lang>/*.ftl` for the keys we use.
- [x] **5.12 Keyboard shortcuts** (M2) — central keymap mirroring element-web
  `KeyBindingsDefaults.ts` (Ctrl/Cmd+K, Alt+↑/↓, Esc, Ctrl+Shift+U…), help dialog data.
  Done in W11 F55 (`ui::keymap`, generated keyboard tab). Gap: many Element actions are marked
  unsupported (see F55).
- [ ] **5.13 Accessibility** (M3) — AccessKit integration status, focus order, focus
  rings, screen reader labels on every widget; document gaps.
- [ ] **5.14 Themes extra** (M3) — high contrast, custom theme JSON import (element
  format), layouts: modern / IRC / bubble, compact mode, font override.
  High contrast: done by W5 (Compound `light_hc`/`dark_hc` tokens, Appearance switch
  `high_contrast`). Element theme JSON import: W11 F63.

## Open and known items (end of M1/M2-early, W5 paused)

Held until W9 asks: 5.7 WYSIWYG composer, 5.10b (lightbox, in-app video, audio/voice), 5.11b (Element i18n import), 5.12 (keymap). M3: 5.13, 5.14.

Cross-cutting gaps (all land in 5.13 unless noted):
- Keyboard and screen readers (D24): tooltip, menus (no Tab/Enter open, no arrow nav), modal (no Escape/focus trap: the screen maps Escape), tabs, emoji picker cells/tabs, autocomplete rows (keys go through the composer), links and code blocks in rich text, clickable image/play buttons, composer editor: no accessible labels, no focus rings (iced 0.14 has no AccessKit).
- Real IME (fcitx5/IBus) and macOS/Windows behaviour of the composer, decorations and selection are unverified.
- RTL is a flag only (`i18n::is_rtl`): no layout mirroring; revisit `set_use_isolating(false)` with the first RTL language.
- Rich text: inline custom-emoji images are impossible with iced paragraphs (drawn as `:shortcode:`); mixed LTR/RTL selections highlight per logical run; `flatten` runs per view call; `ui-dump` cannot show buttons; the `tools/shot --script` label click aims at the row centre, not the glyphs.
- Composer: undo/redo/`set_text` reset scroll; decorations are not restored by undo; decoration tooltips are stored, not drawn; `size_label` in `composer/attachments.rs` shows "1024 KB" at 1 MiB-1 (fixed in `media`).
- Emoji picker: footer can name a stale cell after a search/category change; one default skin tone; English data only until 5.11b.
- i18n: only English ships; `set_language` global write path has no test (would race English-asserting tests); no CLDR aliases in negotiation.
- Media: lightbox, in-app video and audio are 5.10b; WebP decoding has no allocation limit in image 0.25.
- Theme: no selection-colour or monospace-font token (rich text selection uses `bg_accent_selected`, code uses `Font::MONOSPACE`); no text-selection token for W10.13.
- List: structural diffs rebuild the height trees (O(n) per diff; 50 prepends on 10k = 1.7 ms).

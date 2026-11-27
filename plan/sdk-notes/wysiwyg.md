# wysiwyg 2.37.9 (matrix-rich-text-editor), for F66 rich composer

**Contents** (line ranges in this file):
- 10-12 intro  ·  13-21 Build and targets
- 23-28 Construction and content  ·  30-35 Editing (each edit pushes undo, except `select`)
- 37-43 Formatting (all `-> ComposerUpdate<S>`, toggles)  ·  45-51 Mentions
- 53-56 Output  ·  58-64 Updates and menu state
- 66-68 Caveats

Source: `~/.cargo/git/checkouts/matrix-rich-text-editor-82eda36eb83c0f60/c6ff119/crates/wysiwyg/src/`
(rev c6ff119 = Cargo.lock = tag 2.37.9). Paths below are relative to `src/`. Read in source, not compiled.

## Build and targets
- Root `Cargo.toml:54` `wysiwyg = { git, tag = "2.37.9" }`, no features: `default = ["sys"]` (html5ever 0.27 parser, `dom/parser/parse.rs:23-37`).
- Feature `js` (wasm-bindgen, web-sys) is only used under `target_arch = "wasm32"` (`dom/parser/parse.rs:30,1139`, `dom/dom_struct.rs:200`). Not enabled by us.
- No `unsafe`, no fs/env/process calls, no OS `cfg` in `src/`. Expected to build on Linux, Windows, macOS: NOT VERIFIED (no build run).
- Deps are pure Rust: pulldown-cmark 0.11, regex, url, email_address, unicode-segmentation, widestring, html-escape, once_cell, strum; plus `matrix_mentions` (ruma-common 0.13).
- Lock has three html5ever versions (0.27 here, 0.39, 0.40.1 for us): compile cost, not a conflict.
- MSRV: crate `rust-version` 1.76; our toolchain 1.99 (`rust-toolchain.toml`).
- Generic `S: UnicodeString` (`dom/unicode_string.rs:26`; impls String :77, Utf16String :116, Utf32String :155). `Location` (`location.rs:18`) counts `S` code units. Choice of S is open (Utf16String matches JS offsets).
- No Rc/RefCell/raw pointers in `src/`: model should be Send (inferred, not checked).

## Construction and content
- `ComposerModel::new()` `composer_model/base.rs:54`. `from_state(ComposerState<S>)` :66. `ComposerState{dom,start,end,toggled_format_types}` is pub (`composer_state.rs`).
- `from_html(html: &str, start: usize, end: usize)` :78 PANICS on bad HTML (`expect`, :88).
- `set_content_from_html(&mut self, html: &S) -> Result<ComposerUpdate<S>, DomCreationError>` :103: clears undo and redo, caret to end.
- `set_content_from_markdown(&mut self, md: &S)` :124: pulldown-cmark to HTML, then the line above.
- `clear()` :240 (sets empty HTML, `expect`).

## Editing (each edit pushes undo, except `select`)
- `replace_text(new: S)` `composer_model/replace_text.rs:32`; `replace_text_in(new, start, end)` :38.
- `enter()` `new_lines.rs:13` (new paragraph, list-item aware). `add_line_break()` :65 is `#[deprecated(since 0.20.0)]`: do not use.
- `backspace()` `delete_text.rs:47`; `delete()` :147 (one grapheme forward); `delete_in(start,end)` :90; `backspace_word()` :181, `delete_word()` :176.
- `select(start: Location, end: Location)` `selection.rs:23` (clears toggled formats; caret = end). `get_selection() -> (Location, Location)` base.rs:208.
- `undo()` `undo_redo.rs:21`, `redo()` :31. History is an unbounded Vec (`push_state_to_history` :41-46).

## Formatting (all `-> ComposerUpdate<S>`, toggles)
- `bold` `format.rs:36`, `italic` :41, `strike_through` :46, `underline` :51, `inline_code` :56.
- `quote` `quotes.rs:25`; `code_block` `code_block.rs:24`.
- `ordered_list` `lists.rs:27`, `unordered_list` :32, `indent` :37, `unindent` :54, `can_indent`/`can_unindent` :69/:87.
- `set_link(url: S, attributes: Vec<(S,S)>)` `hyperlinks.rs:111`; adds `https://` or `mailto:` when no scheme (`add_http_scheme` :226).
- `set_link_with_text(url, text, attributes)` :97: replaces the selection with `text` (undo pushed), then links it.
- `remove_links()` :307; `get_link_action() -> LinkAction<S>` :33 (`CreateWithText | Create | Edit(S) | Disabled`, `link_action.rs:24`).

## Mentions
- `insert_mention(url, text, attributes)` `composer_model/mentions.rs:92`; `insert_mention_at_suggestion(url, text, SuggestionPattern, attrs)` :64. Invalid matrix URI: `DomNode::new_mention` (`dom/nodes/dom_node.rs:144`) errs, returns `keep()`.
- `insert_at_room_mention(attrs)` :135; `insert_at_room_mention_at_suggestion(pattern, attrs)` :115.
- All four return `keep()` inside a link or code (`range_contains_link_or_code_leaves`, :182).
- `get_mentions_state() -> MentionsState` :29: `user_ids`, `room_ids`, `room_aliases` (HashSet<String>), `has_at_room_mention`. Can feed `m.mentions`.
- `matrix_mentions`: `is_mention(&str)` (lib.rs:19); `Mention::from_uri` / `from_uri_with_display_text` (mention.rs:85, :103).
- Pills in message HTML: `<a href=uri>` only, room pill text = mx_id, at-room = `@room` (`dom/nodes/mention_node.rs:155-200`).

## Output
- `get_content_as_html()` base.rs:212 (literal, with data-* attrs); `get_content_as_message_html()` :216 (send this as `formatted_body`).
- `get_content_as_markdown()` :220 and `get_content_as_message_markdown()` :224: both `.unwrap()` (panic on `MarkdownError::InvalidListItem`, `dom/to_markdown.rs:19-24`).
- `get_content_as_plain_text()` :228 (`dom/dom_struct.rs:650`).

## Updates and menu state
- `ComposerUpdate<S> { text_update, menu_state, menu_action, link_action }` `composer_update.rs`.
- `TextUpdate::{Keep, ReplaceAll(ReplaceAll{replacement_html, start, end}), Select(Selection{start,end})}` `text_update.rs:18-40`. ReplaceAll carries the WHOLE literal `dom.to_html()` (`composer_model/base.rs:178-183`): a full replace each edit, not a diff.
- `MenuState::{Keep, Update(MenuStateUpdate{action_states})}` `menu_state.rs:20-28`; `MenuAction::{Keep, None, Suggestion(SuggestionPattern)}` `menu_action.rs:18`.
- `action_states() -> &HashMap<ComposerAction, ActionState>` base.rs:142. `ComposerAction` (14 variants: Bold..Quote, Link, Undo, Redo, lists, Indent, Unindent, CodeBlock, Quote) `composer_action.rs:18-32`.
- `ActionState::{Enabled, Reversed, Disabled}` `action_state.rs:18`. Reversed = caret/selection is inside that format (`composer_model/menu_state.rs:162-185`). Disabled: Undo/Redo with empty stacks (:188-195); Indent/Unindent/Link; inside inline code (Bold, Italic, Underline, Strike, Link off); inside a code block (InlineCode, lists, Quote, Link off) (:205-250).
- Mentions and suggestions also travel in `MenuAction::Suggestion`.

## Caveats
- `from_html`, `clear`, and both markdown getters can panic: wrap or avoid.
- Undo history unbounded; every full `ReplaceAll` re-renders HTML on each edit.

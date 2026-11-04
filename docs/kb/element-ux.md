# Element UI vocabulary

The words the plan and briefs use, and the Element behaviours users expect. Element Web
is the reference for anything not listed here (`docs/reference-map.md`).

## Layout (left to right)
- **Space bar**: narrow vertical strip: Home, spaces (nested, drag-reorder), then W10
  slots (pinned rooms, saved messages, subscriptions), settings gear at the bottom (opens
  Settings directly, no quick-settings menu).
- **Room list**: header (filters as chips, sort menu, compose "+" menu), search/quick
  switcher entry, rows (avatar, name, last message preview, time, badges).
- **Room view**: header (avatar, name, topic, shield, call buttons, info) → timeline →
  composer.
- **Right panel**: room info, people, member info, files, pinned, threads, search,
  verification. Collapsible, resizable.

## Timeline
- **Event tile**: one message (avatar + sender on the first of a run, then grouped).
  **Hover action bar**: react, reply, thread, options. **Context menu**: right-click.
- Grouped membership changes collapse into one summary line ("A, B and 3 others joined").
- **Read marker**: line at the user's `m.fully_read`; "Jump to first unread" bar on top.
- Read receipt avatars at the right of the last read event (max ~3 + count).
- Date separators between days. UTD tiles say why when known.

## Composer
- Enter sends, Shift+Enter newline, Up in empty composer edits your last message, Esc
  cancels reply/edit. Markdown by default; WYSIWYG toggle (M2).
- Reply/edit banner above the input. Attach menu: file, poll, location, voice.
- Autocomplete: `@` users, `#` rooms, `:` emoji, `/` commands.

## Feedback surfaces
- **Banner**: top of the app, persistent state (offline, verify this session, set up
  recovery). **Toast**: bottom-right stack, actionable (incoming verification, call).
  **Dialog**: modal, blocks. Never use a dialog for something a toast can do.

## Keyboard (most used)
- Ctrl/Cmd+K quick switcher · Alt+↑/↓ previous/next room · Alt+Shift+↑/↓ next unread ·
  Esc mark read/close · Ctrl/Cmd+, settings (see `KeyBindingsDefaults.ts`).

# Icon sources

The 69 SVG files in this directory are copied unchanged from the Compound design tokens
package, `reference/compound-tokens/package/icons/`:

- Package: `@vector-im/compound-design-tokens`, version 11.3.1 (`package.json` of the
  checkout in `reference/compound-tokens/`).
- Licence: the package is dual licensed by Element Creations Ltd. (see its `README.md`,
  "Copyright and License"): either the GNU Affero General Public License v3 or later, or a
  paid Element Commercial License. The `LICENSE` file of the package is the AGPL-3.0 text.
  The package's `package.json` says "SEE LICENSE IN README.md".
  Lattice is AGPL-3.0-or-later (D25, `docs/decisions.md`), so the icons are used under the
  AGPL option.
- Each file is a 24x24 SVG with `fill="currentColor"`, so `ui::widgets::icon` tints it.

Files taken (file name without `.svg`; the Icon variant is in `crates/ui-kit/src/widgets/icon.rs`):

attachment, chat, check, check-circle, chevron-down, chevron-left, chevron-right,
chevron-up, close, copy, delete, devices, document, download, edit, error, favourite,
history, home, image, info, key, leave, link, lock, lock-off, mention, mic-on, minus,
notifications, notifications-off, overflow-horizontal, pause, pin, play, plus,
reaction-add, reply, room, search, send, settings, share, sign-out, space, threads, time, user,
user-add, video-call, visibility-off, visibility-on, warning

Added for the message tiles, the composer and the room list (W6 requests, same licence):

block, check-circle-solid, error-solid, explore, help, info-solid, left-panel-close, lock-solid,
public, reaction, send-solid, shield, sticker, unpin, video-call-solid, voice-call

Added for the user settings tabs (same licence): computer (Icon::Computer, the Desktop tab),
keyboard (Icon::Keyboard, the Keyboard tab). Added for the lightbox: rotate-left and rotate-right
(Icon::RotateLeft, Icon::RotateRight).

`reaction` is the Icon::Emoji variant (the emoji button glyph); `reaction-add` stays
Icon::Reaction. The package has no `warning-solid` and no `shield-solid` (`shield` is the only
shield); `reaction-solid` is not needed yet, so not taken.

Not taken: the other icons of the package (about 180 more), which no screen uses yet. To add
one, copy it from the package and add a line to the `icons!` list in `icon.rs`.

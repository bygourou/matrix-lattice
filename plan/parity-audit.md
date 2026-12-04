# Parity audit (9.7)

Lattice vs Element Desktop, read from `reference/element-web` (commit `2bde9ff`, D14) and the
Lattice tree at the time of writing. Paths are under `crates/ui/src/` unless they start with
`crates/`. `features.md` lines are the line numbers in `plan/features.md`; `open-points` cites
`plan/open-points.md` by section.

Counts (last section) are as of 2026-11-27. The `reference/element-web` checkout is not in this clone, so reference-side claims were not re-read.

Status: **done** = a screen exists and features.md lists it; **partial** = exists but a known
gap, feature-gated or off by default; **missing** = no screen or code found. A trailing **?**
means the status was not confirmed by reading the code (grep hits only, or no code read).

## 1. Auth and onboarding

| Element feature | Status | Where | Note |
|---|---|---|---|
| Password login | done | `screens/auth/mod.rs`, `view.rs` | |
| Registration form | done | `screens/auth/register.rs` | features.md L28-32 |
| Forgot password | done | `screens/auth/forgot.rs` | features.md L28-32 |
| QR login (show and scan) | done | `screens/auth/qr.rs` | features.md L28-32 |
| SSO and OIDC login | done? | `core/src/session/oidc.rs`, `screens/auth/view.rs` | grep hits only |
| Interactive auth (UIA) on register/deactivate | done? | `screens/auth/register.rs` | grep hits only |
| Soft logout | done? | `screens/auth/view.rs`, `core/src/session/oidc.rs` | grep hits only |
| Session lock (other tab took over) | missing? | none found | |
| Server picker, server info | done | `screens/server_info/` | |
| Welcome / onboarding tour | missing? | none found | Element shows a welcome page; not checked further |

## 2. Room list and spaces

| Element feature | Status | Where | Note |
|---|---|---|---|
| Room list with sections and filters | done | `screens/room_list/`, `extras/sections.rs` | features.md L25-27, L11 |
| Filter chips | done | `screens/room_list/mod.rs` | features.md L27 "room list chips" |
| Sort A-Z | done | features.md L26 | |
| Unread badges, mark as unread, mark all as read | done | `screens/room_list/row.rs`, features.md L10, L18-22 | per-room 30 s timeout untested (open-points) |
| Room context menu: notifications, mute for a time, hide, pin | done | `screens/room_list/context_menu.rs` | mute-for-a-time entries missing from gallery |
| Room context menu: move/pin to space | partial | `screens/room_list/context_menu.rs` | open-points "Next dispatch" #2 |
| Quick switcher (Ctrl+K) | done | `screens/dialogs/quick_switcher.rs` | |
| Space bar (sidebar tree) | done | `screens/spaces/bar.rs`, `drag.rs` | features.md L26 |
| Space hierarchy and explore | done | `screens/spaces/explore.rs` | features.md L25 |
| Add or remove space children | done | `screens/spaces/manage.rs` | features.md L25 |
| Create space | done? | `screens/spaces/` | not confirmed |
| Space settings | done? | `screens/room_settings/mod.rs` (Visibility tab) | |
| Threads activity centre (spaces) | missing? | none found | |

## 3. Timeline

| Element feature | Status | Where | Note |
|---|---|---|---|
| Event tiles: text, images, video, audio, files | done | `screens/room/tiles/` | features.md L13 |
| Voice messages | done | features.md L13 | `audio` feature on by default (D28) |
| Video and audio player | done | features.md L13 | `video` feature on by default (D28) |
| Replies, reactions, edits, redactions with reason | done | `screens/room/tiles/`, `screens/message_dialogs/` | features.md L33 |
| Read receipts | done | `screens/room/tiles/decorations.rs` | |
| Typing indicator | done | `screens/room/events.rs` | |
| Read marker, jump to unread, jump to date | done | `screens/room/jump.rs` | features.md L27 |
| Date separators | done | `screens/room/tiles/` | |
| Threads (list, view, actions) | done | `screens/thread/`, `right_panel/threads.rs` | features.md L33 |
| Pinned messages | done | `screens/right_panel/pinned.rs` | |
| Polls: create, vote, end | done | `screens/message_dialogs/create_poll.rs`, `end_poll.rs` | features.md L34 |
| Poll history | partial? | `screens/right_panel/polls.rs` | Element has a room-settings tab for it |
| Static location share | done | `screens/message_dialogs/share_location.rs` | features.md L13 |
| Live location | partial | `screens/room/live_share.rs` | not tested against a real server (open-points, Lattice gaps) |
| Edit history | done | `screens/message_dialogs/edit_history.rs` | |
| View source | done | `screens/message_dialogs/source.rs` | |
| Forward message | done | `screens/message_dialogs/forward.rs` | |
| Report message / room | done? | `screens/message_dialogs/report.rs`, `room_list/mod.rs` | 13 hits, not read |
| Message layouts: group, IRC, bubble | done | features.md L12-13 | IRC and bubble not visually reviewed (open-points) |
| Link previews | done | features.md L13 | timeout/retry gap (open-points) |
| Custom emoji: read and send | partial | features.md L34 | chat effects send plain emoji (open-points) |
| Upload confirm dialog with progress | missing | open-points "Carried over" | |
| Export chat | missing | open-points "Decisions needed" | scope undecided |
| Scheduled send | missing | open-points "Decisions needed" | undecided |

## 4. Composer

| Element feature | Status | Where | Note |
|---|---|---|---|
| Plain composer with markdown | done | `screens/composer/` | |
| Rich text toolbar (bold, italic, strike, code, quote, link) | done | features.md L33 | |
| Rich text: lists, code blocks, pills in toolbar | partial | open-points "Carried over" (5.7) | not confirmed |
| Autocomplete: users, rooms, emoji, commands | done | `screens/composer/suggest.rs`, `popups.rs` | |
| Slash commands and /help | done | `screens/composer/commands.rs` | features.md L34 |
| Emoji picker with recents | done? | `screens/composer/` | not read |
| Drafts | done | features.md L34 | |
| Spellcheck | done? | `screens/composer/tests/spelling.rs` | spellbook (D12) |
| Autocorrect | done | `screens/extras/autocorrect.rs` | LanguageTool, mod |
| Media upload (drag and drop, paste) | done | features.md L34 | upload progress missing |

## 5. Right panel

| Element feature | Status | Where | Note |
|---|---|---|---|
| Room summary (topic, info) | done | `screens/right_panel/summary.rs` | |
| Member list and member info | done | `screens/right_panel/roster.rs`, `member.rs`, `people.rs` | |
| Files | done | `screens/right_panel/files.rs` | |
| Pinned messages | done | `screens/right_panel/pinned.rs` | |
| Threads | done | `screens/right_panel/threads.rs` | |
| Notifications panel | done | `screens/right_panel/notifications.rs` | |
| Polls card | done? | `screens/right_panel/polls.rs` | |

## 6. Dialogs

| Element feature | Status | Where | Note |
|---|---|---|---|
| Create room | done | `screens/dialogs/create_room.rs` | features.md L25 |
| Start DM | done | `screens/dialogs/start_dm/` | |
| Invite users and unknown IDs | done | `screens/room/invite.rs`, `dialogs/invite_unknown.rs` | |
| Explore public rooms | done | `screens/dialogs/explore_rooms.rs` | |
| Share room | done | `screens/dialogs/share_room.rs` | |
| Room preview (before joining) | done | `screens/dialogs/room_preview.rs` | |
| Sign out | done | `screens/dialogs/sign_out.rs` | |
| Leave room or space | done? | `screens/message_dialogs/` | not confirmed |
| Feedback and rageshake | done | `screens/dialogs/feedback.rs`, `rageshake.rs` | |
| Keyboard shortcuts help | done | `screens/message_dialogs/help.rs` | |
| Devtools | done | `screens/dialogs/devtools.rs` | |

## 7. Settings: user tabs

Element tabs from `settings/tabs/user/` and `dialogs/UserTab.ts`. Lattice sections from
`screens/user_settings/mod.rs`.

| Element feature | Status | Where | Note |
|---|---|---|---|
| Account: profile, emails, password, deactivate | done | `user_settings/account.rs` | features.md L28 |
| Sessions (device list, rename, sign out) | partial | `user_settings/sessions.rs` | Verify on another device opens account-wide flow (open-points "Small follow-ups") |
| Appearance: theme, font scale, layout | partial | `user_settings/appearance.rs` | compact layout mode and font family override missing (open-points, Themes extra) |
| Notifications | done | `user_settings/notifications.rs` | |
| Preferences: timeline, composer, room list, time, language | done | `user_settings/preferences.rs` | features.md L28 |
| Media preview settings | partial? | `user_settings/preferences.rs` | Lattice has blur media, not Element's media-preview options |
| Invite rules (who can invite me) | missing? | none found | Element `InviteRulesAccountSettings` |
| Sidebar: Home, orphans, video rooms metaspaces | done? | `user_settings/mod.rs` Sidebar | video-rooms metaspace not found |
| Security and privacy: ignored users, message search | done | `user_settings/security.rs` | analytics not present (D4, PostHog) |
| Encryption: recovery, reset identity, key export/import | done | `user_settings/encryption.rs`, `screens/verification/` | features.md L28-32 |
| Voice: mic, speaker, camera | partial | `user_settings/voice.rs` | NS, AEC and AGC always on, no toggle (open-points, calls) |
| Keyboard | done | `user_settings/keyboard.rs` | central keymap, features.md L28-32 |
| Labs | partial | `user_settings/labs.rs` | developer switches only (open-points) |
| Mjolnir ban lists (labs) | missing? | none | labs-gated in Element; not in decisions.md |
| Help and about (version, credits, bug report) | done | `user_settings/help.rs` | |

## 8. Settings: room tabs

Element tabs from `settings/tabs/room/`, `RoomSettingsDialog.tsx`. Lattice sections from
`screens/room_settings/mod.rs`.

| Element feature | Status | Where | Note |
|---|---|---|---|
| General: name, topic, avatar, aliases, publish | done | `room_settings/general.rs` | |
| Security and privacy: encryption, history, guest access | done | `room_settings/security.rs` | |
| Visibility (space access) | done | `room_settings/mod.rs` | |
| Roles and permissions: power levels, banned, muted | done | `room_settings/roles.rs` | |
| Notifications: room mode | done | `room_settings/notifications.rs` | custom notification sound missing? |
| Bridges | done | `room_settings/bridges.rs` | |
| Advanced: room version, upgrade, room ID | done | `room_settings/advanced.rs` | features.md L25 |
| People: knock approve and deny | partial? | `room/invite.rs`, `room_list/` | no People tab in room settings |
| Voice and video (Element Call type) | missing? | none | depends on calls feature |
| Poll history | partial? | `right_panel/polls.rs` | no room-settings tab |

## 9. Calls

Calls are behind the `calls` cargo feature, off by default (`crates/app/Cargo.toml`, D12, D28).

| Element feature | Status | Where | Note |
|---|---|---|---|
| Call lobby: devices, toggles | partial | `screens/call/lobby.rs` | feature-gated, off by default |
| Incoming call toast, ringtone | partial | `screens/call/incoming.rs` | a muted room still rings (open-points) |
| In-call UI: grid, controls, speaking | partial | `screens/call/view.rs`, `tiles.rs` | feature-gated; participant change detection untested |
| Picture-in-picture while browsing | partial | `screens/call/pip.rs` | feature-gated |
| Camera | partial | `screens/call/` | 8.2b WIP unreviewed on `ws/w8-calls` (open-points #1) |
| Screen share | partial? | `screens/call/mod.rs` | feature-gated |

## 10. Search

| Element feature | Status | Where | Note |
|---|---|---|---|
| Server-side message search | done | `screens/search/mod.rs`, `results.rs` | |
| Encrypted (local) message search | partial | `core/src/search/`, `search-index` feature | off by default (D21, `matrix-sdk-search`) |

## 11. Notifications

| Element feature | Status | Where | Note |
|---|---|---|---|
| Global notification modes and keywords | done | `user_settings/notifications.rs` | |
| Room notification modes | done | `room_settings/notifications.rs` | |
| Desktop notifications | done? | `crates/platform/` | not read |
| Tray icon and badge | done | features.md L36 | `tray` feature, on by default |

## 12. Encryption, verification and backup

| Element feature | Status | Where | Note |
|---|---|---|---|
| Device verification (SAS emoji) | done | `screens/verification/device.rs` | |
| Account recovery key | done | `screens/verification/recovery.rs` | |
| Key backup and restore | done | `user_settings/encryption.rs` | |
| Reset identity | done | features.md L28-32 | |
| Incoming verification requests | done | `screens/verification/mod.rs` | |

## Gaps worth doing before release

Ranked by user impact. One line each.

1. Calls are off by default and the camera work is unreviewed: decide whether calls ship in the release (`plan/open-points.md`, Next dispatch #1).
2. Multi-account (N sessions side by side): missing, cross-layer (open-points, Carried over).
3. Export chat: missing, scope undecided (open-points, Decisions needed).
4. Encrypted local search is off by default (`search-index` feature): decide whether it ships.
5. (fixed `6c453f8`) Sessions "Verify" targets the chosen device.
6. (done by design, D31) Upload confirm: composer chips + progress row.
7. Invite rules (who may invite me): not found; check the SDK support first (`?`).
8. Room settings People tab (knock approve and deny): partial, no room-settings tab (`?`).
9. Rich text composer: lists, code blocks and pills in the toolbar not confirmed (open-points, 5.7).
10. Room list context menu: move or pin a room to a space (open-points, Next dispatch #2).
11. Live location: not tested against a real server (open-points, 3.11).
12. Media preview settings: Element's options not mirrored (`?`).
13. Appearance: compact layout mode and font family override missing (open-points, 5.14).
14. "What's new" dialog: missing (open-points, 6.15).
15. Voice: no noise suppression, echo cancellation or AGC toggle (open-points, Known gaps).

## Deliberately out of scope

From `docs/decisions.md`:

- D4: widgets, integration managers, Jitsi, stickers sending, PostHog (analytics). Element's analytics toggle likely falls under PostHog (unverified).
- D21: encrypted search uses `matrix-sdk-search`, not seshat. Element's event-index panel has no equivalent.
- D3: legacy `/sync` is not supported. Only simplified sliding sync.
- D24 and D27: keyboard focus and screen readers are limited by iced 0.14 (no accesskit). Accepted for M1.

Not decided in `decisions.md` (open in `open-points.md` or unchecked): Mjolnir ban lists (`?`), scheduled send, chat export scope.

## Counts

117 rows: 89 done (12 with `?`), 19 partial (5 with `?`), 9 missing (6 with `?`). 23 rows are uncertain.

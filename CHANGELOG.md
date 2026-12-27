# Changelog

All notable changes to Lattice are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [1.1.0] - Unreleased

New features you turn on one by one in Settings › Features, an app lock, and fixes for missed notifications and missing
group call buttons.

### Added

- App lock: a passcode for the whole app, with all its accounts. It locks with a shortcut, from the tray or when you are
  away. Notifications hide their text while it is locked, and a call goes on with its sound only.
- Room tabs: keep up to 10 rooms open above the conversation, each with its place and its draft.
- Room folders and labels, kept on this device.
- Image editor: crop, rotate, draw, and hide what is private before you send a picture.
- Theme editor for everyone, with a live preview: choose a few colours, and the text stays readable.
- Search filters: `from:`, `in:`, `has:`, `before:` and `after:`, in the search index of this device.
- Message reminders, at a time you choose.
- Translate messages and drafts with a service you set up (LibreTranslate, DeepL or an OpenAI-compatible one). Text is
  sent only when you click Translate.
- Back and forward through the rooms you visited.
- Split long messages, and custom slash commands.
- Private notes on people.
- Previews of code links to GitHub and GitLab.
- Playback speed for voice messages and audio files, and custom notification sounds.

### Changed

- A link opened from another app says so when Lattice can't open it.
- A message, an edit or a file that can't be sent is always reported, also after you switch accounts. The text goes back
  to the composer or to the draft of its room.

### Fixed

- Group calls were not offered: 1.0.1 no longer recognised the call service of most servers.
- When several messages came at once, some of them, mentions included, gave no notification.
- The timeline jumped to the oldest loaded messages when the connection dropped or when you closed the search, and a long
  scroll up could load the whole history of a room.
- The first room opened after a start could show older messages instead of the newest ones.
- A draft typed just before an account switch could be lost, or go to the other account.
- Starting an edit erased a half-written message.
- Still pictures showed a "GIF" badge when their sender says they are not animated.
- Streamer mode left names in a few lines of the timeline and in some tooltips.
- Plain buttons could not be read on the OLED, Tokyo Night and Vibrant Glass themes.

## [1.0.1] - 2026-12-25

The first release with Windows and macOS installers next to the Linux packages.

### Added

- Windows and macOS builds. They have been tested much less than the Linux build: please report what breaks.
- Quick switcher: finds rooms hidden by the room list, shows recent rooms and searches, and has search shortcuts.
- Copy or save an image from the message menu.
- GIF picker: sources that need no API key (urGIF, Imgflip, Wikimedia Commons), including meme templates.
- Preload a room when you hover it, with light, balanced and aggressive levels.
- Animated WebP and APNG images play on hover, like GIFs.
- Thread summaries are cards with a media preview.
- Linux: an app menu entry when you run the AppImage or the plain binary.

### Changed

- Smaller Windows and macOS installers: only the media plugins Lattice uses are bundled.
- The Linux tray icon no longer needs GTK.
- Banners and toasts stack at the top right, below the header.
- Messages line up with the composer, in rooms and in threads.
- Updated the Matrix SDK to 0.20.1, with its security fixes.

### Fixed

- Rooms could stay unread after you had read them.
- Lattice could keep running after its window was closed.
- The window had no icon on Linux, and the tray icon could show "…" instead.
- Menus and popovers were see-through with a glass theme.
- Plain text messages could not be selected.
- The timeline jumped when you scrolled away from an older message or changed the message layout.
- After verifying a device, Lattice asks for the recovery key when private keys are still missing.
- Search finds the previous text again after an edit is deleted.
- Direct messages without a picture show the other person's avatar.

## [1.0.0] - 2026-12-22

The first release of Lattice, a native Matrix client for Linux. Windows and macOS builds come in 1.0.1. It has no
Electron and no web view.

### Messaging

- Send, edit, reply to, react to, redact and forward messages, with read receipts and typing indicators.
- Threads, and a threads centre that lists unread threads across all your rooms.
- Scheduled messages, sent at a time you choose.
- Rich-text composer: bold, italics, strikethrough, inline code, quotes, links, lists, code blocks and mention pills.
- Slash commands, drafts, polls, static location sharing and link previews.
- Voice messages, and an in-app player for video and audio.
- Image lightbox with rotation, and edit history for edited messages.
- Media upload as composer chips (thumbnail, caption, remove), with progress and cancel while sending.
- GIF picker with search.
- Message layouts: group, IRC and bubble, with a compact option.
- Mark as unread, mark all as read, and mute a room for a set time.
- Save a message, message logger, and blur media until you choose to show it.
- Anonymise uploads by removing their metadata (EXIF) before sending.
- Text replace and autocorrect while you type.
- Export a chat to HTML, plain text or JSON, with a date range and its attachments.

### Rooms & spaces

- Browse spaces as a hierarchy; add and remove rooms in a space; explore and join public rooms.
- Create rooms and start direct chats.
- Room list with sections, favourites, hidden rooms, A–Z sorting and chips for filters.
- Move a room into a space from its context menu.
- Jump to an event or to a date in the timeline.
- Room settings for roles, bans and invites, room upgrade, and sharing a room.
- Invite rules (Settings › Security): choose who may invite you.

### End-to-end encryption

- Encrypted rooms with device verification.
- Key backup, recovery key, key export and import, and reset of your identity.
- Dehydrated devices, so a new session can receive keys.
- Local search over your encrypted messages.
- Local data is stored encrypted; keys are kept in the system keyring where one is available.

### Calls

- Voice and video calls in rooms, compatible with Element Call.
- Calls are end-to-end encrypted, with per-participant keys.
- Camera and screen share (a monitor or a window).
- Call lobby to choose microphone, speaker and camera before joining.
- Call banner in the room with Join, and an incoming-call toast with Join and Decline.
- Ringtone for a direct-message call; a muted room does not ring.
- 1:1 voice and video calls with clients that use the classic Matrix call events.
- Spotlight layout with pinning, and a picture-in-picture card while you browse other rooms.

### Customisation and mods

- Theme engine: an ordered stack of colour overrides, themes built from an image, and import of
  colour variables from a CSS theme.
- High-contrast theme; layout and density options under Appearance.
- Settings use the same keys as Element and sync through your account.
- Native extras, each switched on in the Features tab and off by default:
  hide room, pin rooms, room list sections, status control, streamer mode (masks names and topics),
  mute for a time, text replace, clean URLs, blur media, and a bug report (rageshake).
- Proxy and certificate settings.

### Multi-account

- Sign in to several accounts at once and switch between them from the user menu.
- Add an account without signing out the others.
- One unread badge for all accounts, and notifications that name their account.

### Platform

- Installers for Linux (AppImage, `.deb`, pacman). Windows and macOS builds come in 1.0.1.
- Desktop notifications, and links that open in Lattice (`matrix:` and `lattice:`).
- A system tray icon on Linux.
- Interface in English and French.
- Automatic updates for the AppImage build: Lattice checks the latest
  release in the background, tells you when a new version is available and installs it only when you
  choose Restart to update (also under Settings › Help & About › Check for update). Updates are signed
  and checked before they are installed.

### Notes for v1

- Servers without simplified sliding sync use classic `/sync` instead, chosen automatically
  and never shown in the UI. Limits there: rooms without a latest event (often invites) sort
  by name after the active rooms, the first sync is slower on large accounts, and there is no
  thread-subscription catch-up. OIDC/MAS/QR sign-in, delayed events, authenticated media and
  MatrixRTC group calls also depend on the server (classic 1:1 calls still work).
- Not included, by design: widgets and integration managers, Jitsi, the sticker picker and analytics.
- Automatic updates for the AppImage build (see Platform). The `.deb` and pacman builds are updated by their package manager.
- Screen readers do not read the interface yet; the toolkit has no accessibility support.
- Some controls cannot be reached with the Tab key yet.
- Screen sharing on Wayland can list screens but often no windows: the capture library does not fully support Wayland window capture yet. Share a whole screen instead.

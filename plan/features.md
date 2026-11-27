# Features (W10 mods + W11 feature lane, collapsed)

Replaces `W10-mods.md` and `W11-features.md` (git history has the per-task detail and the
known gaps noted at each task). Work is feature per feature, not in waves: one feature =
one vertical slice (`core::api`, core handler, UI, gallery fixtures, tests, en/fr strings),
one commit `F<n>: <title>` or `<mod name>`, see `docs/roles/orchestrator.md`. Open work and
gaps live in `plan/open-points.md`; calls in `plan/W8-calls.md`.

## Done: native mods (formerly W10)
Extras store and feature registry, Features settings tab, hide room, pin rooms, room list
sections, status control, message logger, save message, message subscriptions (engine, UI),
GIF picker (search, send), autocorrect (LanguageTool), theme engine (model, settings tab),
theme from image, voice messages, in-app video/audio player, rageshake, proxy, location,
auto-update, packaging, mark as unread, message layouts (group, IRC, bubble), ghost mode,
clean URLs, anonymise uploads, blur media, streamer mode, mute for a time, mark all as read,
text replace, message link previews.

## Hardening lane (privacy and hygiene, branch claude/w11-lane-privacy-76e5ff)
- [x] Streamer mode 6.7b: right panel topic, spaces explore, forward dialog, roles banned rows and bridges masked (composer pills still open, see open-points).
- [ ] Text replace off the UI thread (core/extras).
- [ ] Anonymise uploads (EXIF strip) off the UI thread.
- [ ] Mute for a time: room-menu entries in gallery fixtures.

## Done: feature lane (formerly W11)
- **Rooms and spaces:** space hierarchy, add/remove children, room-state writes in order,
  create room / start chat / explore rooms, room upgrade, moderation extras, share room,
  jump to event / date, A-Z sort, space bar on the virtual list, room list chips.
- **Account and settings:** profile, emails, password, deactivate, ignored users, sessions,
  encryption (recovery, reset identity, key export/import), preferences, sidebar, security
  and privacy, desktop, voice and video tabs, high-contrast theme, QR login, dehydrated
  devices, registration and forgot password, central keymap, translations, proxy and
  certificates.
- **Timeline and composer:** threads, thread actions, message actions, edit history, image
  lightbox, polls, static location, link previews and pills, custom emoji (read, send),
  drafts, slash commands, /devtools, rich text composer, media upload, GIF animation flag.
- **Platform glue:** idle and power, user-menu hook, internal event taps, tray fix.
- **Quality:** accessible labels, design pass (D0-D6), QA pass, UX passes 2 and 3 (11 items,
  audit 3a, chat effects, preference wiring).

## Calls (W8)
- 8.2b camera: local preview, camera publish, remote video frames.
- 8.4a in-call UI: call-in-progress banner with Join, participant grid with video, speaking and mute,
  mic/camera/leave controls.
- 8.3 call E2EE: per-member keys over to-device, LiveKit frame encryption, rotation on leave.
- 8.4a header call buttons: voice/video in a room header open the call lobby.
- 8.4b call lobby: camera preview, mic/speaker/camera choice, toggles, Join or Cancel.
- 8.4c incoming call: toast with Join/Decline, ringtone for a DM ring.
- 8.5 screen share (core + UI; platform capture pending a build check): share a monitor or window in a call.
- 8.4d call layouts: spotlight with pinning, picture-in-picture card when browsing other rooms during a call.

## Still open
- 10.7 User status (MSC4426): blocked on the SDK feature, see open-points.
- UX audit 3b and the Notifications panel decision: see `plan/open-points.md`.

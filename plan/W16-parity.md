# W16 — parity gaps before release (D34)

Format: `plan/FORMAT.md`. One brief per item (explorer outline → haiku implementer → reviewer). Element reference:
`docs/reference-map.md`. Run after W15.1 so each item can also be checked with `tools/drive`.

- [x] 16.1 Scheduled send (composer menu, list/cancel pending, MSC4140 delayed events if the server supports it) — gap: the MSC4140 path is mock-tested only (no live Synapse run); rich mode and `/` commands are not scheduled, mentions go as their labels
- [x] 16.2 Invite rules (Settings › Security: who can invite me; account data `m.invite_permission_config`) — gap: no client-side hiding of blocked invites and no per-user/server lists; Element has neither (server enforces the block, UI is one switch)
- [x] 16.3 Threads activity centre (space bar entry, unread threads across rooms). Done: `ListKey::UnreadThreads` (core `rooms/thread_unread.rs`, scans via `timeline::room_lists::scan_threads`), Threads button + popup in `ui/src/screens/spaces/threads_centre.rs`, gallery `threads_*`. Thread highlight/notify levels only from sync seen this session; see report.
- [x] 16.4 Room list: pin (favourite order) and move to space (context menu). Done: pin is the existing Favourite toggle (Element's room menu has no reorder); Add/Move to space dialog (`room_list/space_picker.rs`, `RoomsCmd::SpaceTargets` / `MoveToSpace`).
- [x] 16.5 Rich-text toolbar: lists, code blocks, mention pills (finish 5.7). Done: Enter/Tab list keys, Ctrl+E code, link dialog, pills in rich mode, gallery `rich_lists`/`rich_link`; plain body still tag-stripped, see contract request w16-1.
- [x] 16.6 Compact layout (Appearance › layout; timeline density). Done: device toggle `useCompactLayout` (Modern only), Modern tiles honour it; font family override still missing.
- [x] 16.7 Custom emoji in chat effects. Done: an effect keeps its plain trigger emoji (other clients start the effect from it) and sends the custom emoji of its text as images; a reaction whose custom emoji is not loaded shows the pack's `:shortcode:` (the room's packs are asked on open).
- [x] 16.8 Live location against the local Synapse (fix what breaks): `ws/rel-location` (2026-11-29), checked live
- [x] 16.9 Legacy 1:1 VoIP (8.6), live interop pending (steps a–e done; f needs Element Web via tools/drive): use LiveKit's `libwebrtc` (already in the `calls` tree via `livekit::webrtc`),
  drop `dep:webrtc` from `voip-legacy` (W9 Cargo change). Steps, one brief each: a) `calls/legacy/` event model
  (ruma `call::*`, replace the unsupported arm `timeline/item.rs:255`); b) signalling state machine (call_id,
  party_id, version, glare, lifetime, hangup reasons), pure + tests; c) media: PeerConnectionFactory, offer/answer,
  batched candidates, tracks from `publish_camera`/`publish_mic`; d) TURN `/voip/turnServer`; e) api + UI reusing
  `incoming.rs` and the call screen; f) live check with Element Web (`testing/`) via tools/drive.
- Follow-ups: threads centre ignores muted rooms (Element filters them) and seeds with one `list_threads` per room.

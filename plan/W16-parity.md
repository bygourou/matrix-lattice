# W16 — parity gaps before release (D34)

Format: `plan/FORMAT.md`. One brief per item (explorer outline → haiku implementer → reviewer). Element reference:
`docs/reference-map.md`. Run after W15.1 so each item can also be checked with `tools/drive`.

- [x] 16.1 Scheduled send (composer menu, list/cancel pending, MSC4140 delayed events if the server supports it) — gap: the MSC4140 path is mock-tested only (no live Synapse run); rich mode and `/` commands are not scheduled, mentions go as their labels
- [ ] 16.2 Invite rules (Settings › Security: who can invite me; account data `m.invite_permission_config`)
- [ ] 16.3 Threads activity centre (space bar entry, unread threads across rooms)
- [ ] 16.4 Room list: pin (favourite order) and move to space (context menu)
- [ ] 16.5 Rich-text toolbar: lists, code blocks, mention pills (finish 5.7)
- [ ] 16.6 Compact layout (Appearance › layout; timeline density)
- [ ] 16.7 Custom emoji in chat effects
- [ ] 16.8 Live location against the local Synapse (fix what breaks)
- [ ] 16.9 Legacy 1:1 VoIP (8.6)

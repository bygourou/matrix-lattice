# Matrix in one page (what an implementer gets wrong)

Read the section you need. Specs: spec.matrix.org (client-server API). The SDK does the
protocol; this is the vocabulary and the traps.

## IDs and links
- `@user:server` user, `!opaque:server` room ID (stable), `#alias:server` alias (can
  move), `$event` event ID, `mxc://server/media` media URI. Device ID: opaque string.
- Room IDs are the key for everything we store; names and aliases change.
- Permalinks: `https://matrix.to/#/<id or alias>[/<event>]?via=<server>` and `matrix:`
  URIs (`matrix:r/alias`, `matrix:roomid/…/e/…`, `matrix:u/user`). Keep `via` servers.

## Events
- **State event**: has `state_key`; the latest per (`type`, `state_key`) is the room
  state (`m.room.name`, `.topic`, `.avatar`, `.member` with state_key = user, `.power_levels`,
  `.join_rules`, `.history_visibility`, `.encryption`, `.pinned_events`, `.tombstone`).
- **Timeline event**: messages (`m.room.message` with `msgtype` m.text / m.emote /
  m.notice / m.image / m.file / m.audio / m.video / m.location), `m.reaction`, `m.room.redaction`,
  `m.sticker`, polls (`m.poll.start/response/end`), call events.
- `body` is plain text; `format: org.matrix.custom.html` + `formatted_body` is HTML that
  must be sanitised (element-web allow-list in `HtmlUtils.tsx`).
- **Relations** (`m.relates_to`): `m.replace` = edit (render the latest `m.new_content`),
  `m.annotation` = reaction (key = emoji), `m.thread` = thread (root event ID),
  `m.in_reply_to` = reply. matrix-sdk-ui's Timeline already aggregates all of them.
- **Redaction** strips content but keeps the event; the UI shows "Message deleted".
- `m.mentions` (`user_ids`, `room`) = intentional mentions; set it on send.

## Rooms and membership
- Membership: `invite`, `join`, `leave`, `ban`, `knock`. Invites show before joining.
- DMs are normal rooms listed in account data `m.direct` (user → room IDs).
- Tags (room account data `m.tag`): `m.favourite`, `m.lowpriority`; `u.*` custom.
- Spaces: rooms with `type: m.space`; children via `m.space.child` state in the space,
  `m.space.parent` in the child. Restricted join rule = "members of space X can join".
- Power levels: integer per user (100 admin, 50 moderator, 0 default) and minimum level
  per action/event type. Check before showing an action.
- Upgrades: `m.room.tombstone` points to the replacement room; `predecessor` back.

## Account data, settings, presence
- Global account data (per user, synced): `m.direct`, `m.push_rules`,
  `m.ignored_user_list`, `im.vector.web.settings` (Element settings, D7),
  `m.secret_storage.*`. Room account data: `m.tag`, `m.fully_read`.
- Presence: `online` / `unavailable` / `offline` + `status_msg`. Servers may disable it.

## Read state and notifications
- Receipts: `m.read` (public) / `m.read.private`, optionally per thread. `m.fully_read`
  = the read marker line. Unread/highlight counts come from the server (push rules) and
  matrix-sdk-ui; don't recompute them.
- Push rules decide notify/highlight/sound per event; edited via `NotificationSettings`.
- Typing: `m.typing` ephemeral, send with a timeout, stop on send.

## Sync
- Two backends behind core's `SyncBackend` seam, chosen at every start from `/versions`
  (D3): simplified sliding sync (MSC4186, `SyncService`) when advertised, otherwise the
  classic `/sync` loop (`Client::sync_once`). The mode is never shown in the UI.
- Room list: the shared `RoomFeed` over `client.rooms_stream()` plus room-info notable
  updates (not `RoomListService`, which lives only inside the sliding backend). Its
  `VectorDiff`s map 1:1 to `ListDiff`.

## Encryption (E2EE)
- Megolm sessions encrypt room messages; Olm (to-device) shares those keys per device.
  A missing key = **UTD** (unable to decrypt); it may arrive later (backup, key share).
- Devices belong to users. **Cross-signing**: master key (identity) signs the
  self-signing key (signs own devices) and user-signing key (signs other users).
  "Verify this device" = sign it with the self-signing key (SAS emoji or QR).
- **Secret storage (4S)** holds the cross-signing private keys and the backup key,
  encrypted with the **recovery key** (or passphrase). **Key backup** stores Megolm keys
  server-side. "Recovery set up" = 4S + backup + key cached.
- Shields: per event (unverified device, unsigned, authenticity unknown) and per user
  (identity changed → warn until acknowledged/pinned).
- Encrypted media: the file is AES-CTR encrypted; the event carries `file`
  (`EncryptedFile` with key, iv, hashes) instead of `url`. The SDK decrypts.

## Media
- Download through authenticated media (`/_matrix/client/v1/media/...`) with the access
  token; the SDK handles it. Thumbnails: request size + method (crop/scale).
- Upload limit: `/media/config` `m.upload.size`.

## MSCs used in this project
- MSC4186 simplified sliding sync · MSC3401/MSC4143 MatrixRTC calls · MSC4195 LiveKit
  focus · MSC3245 voice messages · MSC3381 polls · MSC3488/3489 location/live location ·
  MSC2545 image packs · MSC4108 QR login · MSC3026 busy presence · MSC4426/4429 user
  status · MSC2965/2966/2967 OIDC (next-gen auth).

# W4 — Encryption, verification, search (core)

Owns `crates/core/src/crypto/`, `crates/core/src/search/`, `api/crypto.rs`,
`api/search.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/components/views/settings/encryption/`,
`apps/web/src/components/views/dialogs/security/`, `apps/web/src/verification.ts`, 
`apps/desktop/src/seshat.ts`.

- [ ] **4.1 Crypto state** (M1) — own identity status: cross-signing set up?, this
  device verified?, backup enabled?, recovery set up? → `CryptoStatus` evt (drives the
  "verify this device" / "set up recovery" banners).
- [ ] **4.2 Recovery setup** (M1) — enable recovery, show recovery key once, change key,
  reset identity (with UIA/OIDC browser step), disable.
- [ ] **4.3 Recovery restore** (M1) — enter recovery key/passphrase to unlock secret
  storage, import cross-signing + backup keys.
- [ ] **4.4 SAS verification** (M1) — incoming/outgoing requests (self + other users),
  emoji/decimal compare, confirm/mismatch/cancel; in-room verification for users.
- [ ] **4.5 QR verification** (M2) — generate QR bytes for display, scan via platform
  camera if available, else image file decode (`rqrr`).
- [ ] **4.6 Key backup** (M1) — automatic backup upload, download keys on UTD, backup
  progress evt.
- [ ] **4.7 Trust & shields** (M1) — per-event shield (unverified device, unsigned,
  authenticity unknown), user identity changed warning + "withdraw verification" / pin,
  per-room "never send to unverified" setting, global exclude-insecure-devices setting.
- [ ] **4.8 UTD handling** (M1) — classify unable-to-decrypt reasons for UI copy, retry
  on new keys.
- [ ] **4.9 Key export/import** (M2) — encrypted key file export/import with passphrase.
- [ ] **4.10 User verification flow** (M2) — verify another user from their profile,
  identity status per member.
- [ ] **4.11a Search index: store & crawler** (M2) — `matrix-sdk-search` encrypted index
  (core feature `search-index` = matrix-sdk `experimental-search`) in data dir
  (password from keyring); list its gaps vs seshat here first, crawler for joined encrypted rooms, live indexing of new
  events.
- [ ] **4.11b Search index: query & manage** (M2) — search query → results with
  context, index stats & delete.
- [ ] **4.12 Server-side search** (M2) — `/search` for unencrypted rooms, merge with
  local index results, current room / all rooms scope.
- [ ] **4.13 Dehydrated devices** (M3) — if supported by server, behind a setting.

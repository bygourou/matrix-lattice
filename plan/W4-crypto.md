# W4 — Encryption, verification, search (core)

Owns `crates/core/src/crypto/`, `crates/core/src/search/`, `api/crypto.rs`,
`api/search.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/components/views/settings/encryption/`,
`apps/web/src/components/views/dialogs/security/`, `apps/web/src/verification.ts`, 
`apps/desktop/src/seshat.ts`.

- [x] **4.1 Crypto state** (M1) — own identity status: cross-signing set up?, this
  device verified?, backup enabled?, recovery set up? → `CryptoStatus` evt (drives the
  "verify this device" / "set up recovery" banners).
  Deviation: `BackupStatus::Disabled` is never emitted (the SDK has no disabled state; Unknown also follows a disable). Cross-signing re-read every 30 s (no SDK stream).
- [x] **4.2a Recovery setup** (M1) — enable recovery, show recovery key once, change key,
  disable.
- [x] **4.2b Identity reset** (M1) — reset identity (with UIA/OIDC browser step, cancel).
  Note: a pending password step keeps the SDK handle (and client) until answered or cancelled; no hook on client replacement.
- [x] **4.3 Recovery restore** (M1) — enter recovery key/passphrase to unlock secret
  storage, import cross-signing + backup keys.
  Success and wrong-key tests use `crypto/test_support.rs` (in-memory account data replayed from the enable flow).
- [x] **4.4 SAS verification** (M1) — incoming/outgoing requests (self + other users),
  emoji/decimal compare, confirm/mismatch/cancel; in-room verification for users.
  Deviation: contract gained `VerificationPhase::Mismatched` (append-only). Success paths of request/SAS flows are not covered end to end (no SDK mock for the exchange).
- [x] **4.5 QR verification** (M2) — generate QR bytes for display, scan via platform
  camera if available, else image file decode (`rqrr`).
  Note: the platform decodes camera frames and sends `ScanQrBytes`; `ScanQrImage` decodes a file here (8192 px / 128 MiB cap). Only `MismatchedSas` maps to `Mismatched`; the QR `KeyMismatch` code arrives as `Cancelled`. No end-to-end test (W9 e2e suite 9.3).
- [x] **4.6 Key backup** (M1) — automatic backup upload, download keys on UTD, backup
  progress evt.
  Deviation: W1 must call `crypto::encryption_settings()` on the client builder (contract request w4-2). Download tested for the no-backup path only.
- [x] **4.7 Trust & shields** (M1) — **4.7a** (identity trust/pin/withdraw, `shield_to_vm`, w4-3) and **4.7b** (`crypto::sharing_settings`, W1 wires it via w4-4) done: — per-event shield (unverified device, unsigned,
  authenticity unknown), user identity changed warning + "withdraw verification" / pin,
  per-room "never send to unverified" setting, global exclude-insecure-devices setting.
  Non-parity (decided by W9): the per-room setting is dropped. The SDK stores it but never
  applies it when sharing keys, so a toggle would mislead users.
  Gaps: "pin violation" (an unverified user's identity changed) is not reported: the SDK has no public per-user accessor, and the room identity-status stream sends nothing when the state is empty. `WithdrawVerification` only clears the "was verified" latch: a still-valid verification stays `Verified`. The sharing setting only applies at the next client build.
- [x] **4.8 UTD handling** (M1) — classify unable-to-decrypt reasons for UI copy, retry
  on new keys.
  Deviation: retry on new keys is done by the SDK timeline itself (W3); W4 gives the classification and `UtdHook` (contract request w4-1).
- [x] **4.9 Key export/import** (M2) — encrypted key file export/import with passphrase.
  Note: export overwrites an existing file (the UI confirms first); key transfer is not covered by a mock test (W9 e2e suite 9.3).
- [x] **4.10 User verification flow** (M2) — verify another user from their profile,
  identity status per member.
  Note: verifying a user is `RequestVerification{user: Some(..)}` (4.4); `GetRoomIdentities` reads the local store only.
  Note: commit f7f9007 alone does not compile (it uses `trust::trust_of_identity`, made `pub(super)` in f4309c0); the branch tip does.
- [x] **4.11a Search index: store & crawler** (M2) — `matrix-sdk-search` encrypted index
  (core feature `search-index` = matrix-sdk `experimental-search`) in data dir
  (password from keyring); list its gaps vs seshat here first, crawler for joined encrypted rooms, live indexing of new
  events.
  Gaps vs seshat (details in `plan/sdk-notes/search.md`): no public stats or deletion (stats = measure the directory, delete = marker file honoured by `index_store` before the next client build); no way to change the index password; events decrypted later by redecryption are probably not indexed; crawl is capped at 2000 events per room and 30 s per batch. W1 must call `search::index_store` (w4-5, in `spawn_blocking`). Old-message indexing through back-pagination is read from source, not run against a real server (W9 e2e).
- [x] **4.11b Search index: query & manage** (M2) — search query → results with
  context, index stats & delete.
  Note: user input is quoted word by word (`+"word"`), so operators are not supported. Edits show the original text; poll starts are not shown; `AllRooms` does not filter hits of rooms left after indexing; hits and their context load one by one. No end-to-end indexed-hit test (no deterministic await on the SDK indexing task).
- [x] **4.12 Server-side search** (M2) — `/search` for unencrypted rooms, merge with
  local index results, current room / all rooms scope.
  Note: merged pages are ordered by timestamp (scores of the two sources are not comparable) and deduplicated within a page only; when one source fails the other's hits are returned and the failed source is not retried on later pages (no "partial" flag in the contract). The server query is the raw user text.
- [ ] **4.13 Dehydrated devices** (M3) — if supported by server, behind a setting.

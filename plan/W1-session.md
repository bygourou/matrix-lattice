# W1 — Session & account (core)

Owns `crates/core/src/session/`, `crates/core/src/api/session.rs`.
Reference (in `reference/element-web/`, see `docs/reference-map.md`): `apps/web/src/components/structures/auth/`, `apps/web/src/Lifecycle.ts`,
`apps/web/src/settings/` (account tab), `apps/desktop/src/protocol.ts` (OIDC redirect).

- [x] **1.1 Homeserver discovery** (M1) — extend the W0.9 `ServerInfo` slice with
  `.well-known` resolution and login-flow detection (password, SSO providers, OIDC/MAS).
  Deviation: OIDC/MAS is reported as `ServerInfo.oidc_issuer`, not as a `LoginFlow` variant (MAS is not a `/login` flow).
- [x] **1.2 Password login + logout** (M1) — store session (keyring for tokens, sqlite
  store in data dir per account), logout clears both. Test with mock server.
  Deviations: `LoginPassword.password` is a `Password` newtype (redacted `Debug`); contract request w1-1 (`cancel_all` closes the list registry for good, so re-login cannot spawn lists).
- [x] **1.2b Erase on logout, robust on Windows** (M1) — drop every client clone
  (sync, room list, timelines) before deleting the store dir, retry with a short backoff;
  if it still fails write a `pending_erase` marker that `Core::start` honours before
  opening any store. Test the marker-then-erase logic with a temp dir (Windows CI covers
  the real case). Decided with Em.
  Deviations: `erase_pending` runs lazily before the first store open (password login, restore) rather than in `Core::start` (W9 may also call it there). Known gap: sync tasks of W2 may still hold a client clone when the erase starts; the retry and the marker cover it.
- [x] **1.2c Client builder settings** (M1) — one `build_client` for login, restore and
  OIDC calls `.with_encryption_settings(crate::crypto::encryption_settings())` (w4-2,
  urgent: SDK defaults disable automatic key backup). Until W4 is on main, a local stub
  with the same signature. w4-4 (`with_room_key_recipient_strategy` /
  `with_decryption_settings` from the "exclude insecure devices" setting) follows once W4
  decides 4.7b and provides `crypto::sharing_settings`.
- [x] **1.3 Session restore** (M1) — on start, restore from keyring, emit `Restored` or
  `LoginRequired`; handle soft logout (token invalidated → re-auth keeps store).
  Deviations: restore checks for a live client before `erase_pending` (never erases a live store); hard-invalid token erases only the saved account; OAuth sessions are refused until 1.5; SSO/OIDC re-auth after a soft logout is not covered (only `ReauthPassword`); a missing store dir with a saved token means `LoginRequired` (old token without its E2EE keys is not reused). New contract: `RestoreSession`, `ReauthPassword`, `SoftLogout`, `LoginRequired`, `Restored`.
- [x] **1.4 SSO login** (M1) — SDK `login_sso` loopback redirect, browser opened by core
  through the `UrlOpener` port (no `OpenUrl` event). Events: `SsoWaitingForBrowser` (UI
  shows a waiting screen with Cancel), and when `open()` fails an event carrying the URL
  (UI shows "copy this link"). Cancellable, with a timeout.
  Deviation: the plan said `Event::Session(OpenUrl)`; decided with Em: the port (W0.3) is the right design.
  Known gaps: a cancel or timeout landing during the final token POST can leave an unrevoked device; the JoinError (panic) path is untested; the SSO redirect query parameter is `redirectUrl` (SDK).
- [x] **1.5a OIDC: login** (M1) — MAS: dynamic client registration, PKCE, loopback
  redirect on `tokio::net::TcpListener` bound to `127.0.0.1:0`, with timeout and cancellation (needs the tokio `net`/`io-util` features, added by W9: merge first) (RFC 8252, works without OS registration); the own-scheme redirect (D17) is
  added once 7.6 lands.
  Deviations: redirect is `http://127.0.0.1:<port>/callback`; dynamic registration sends `client_uri` = `brand::APP_URL` (contract request w1-2, done; no policy/tos URLs yet; MAS acceptance untested against a real MAS, left to W9's e2e 9.3); `state` is checked, `access_denied` maps to an auth error.
- [x] **1.5b OIDC: tokens** (M1) — token refresh, persisted in the keyring, refresh
  failure → soft logout (1.3).
  Deviations: an OAuth `UnknownToken`/whoami 401 is always a soft logout (MAS has no reliable `soft_logout` flag); new contract `ReauthOidc{request}` re-authenticates in the browser on the existing store; `ReauthPassword` on an OAuth account is refused. Gap: SSO re-auth after a soft logout is not covered.
- [x] **1.6 Registration** (M2) — UIA flows: dummy, terms, email, reCAPTCHA (open in
  browser fallback), OIDC registration via MAS.
  Done in W11 (`session/register.rs`, `auth/register.rs`; MAS sign-up `prompt=create`, F41a).
  Gap: never run against a real server without MAS (the testing stack always runs MAS).
- [x] **1.7 Forgot password** (M2) — email token flow, sign out other devices option.
  Done in W11 (`session/reset.rs`, `auth/forgot.rs`). Same real-server gap as 1.6.
- [x] **1.8 Profile** (M2) — get/set display name, avatar upload, own user profile evt.
- [x] **1.9 3PIDs** (M3) — list/add/remove emails & phones (with UIA), password change.
- [x] **1.10 Sessions manager** (M3) — list devices (name, last seen IP/time, verified),
  rename, sign out one/many (UIA), current-session details.
  Done in W11: 1.8, 1.9 (emails; no phone numbers), 1.11 in F2; 1.10 in F7.
- [x] **1.11 Deactivate account** (M3) — UIA, erase option.
- [ ] **1.12 QR login (MSC4108)** (M3) — show/scan QR to sign in a new device via
  `matrix-sdk` qr-login feature.
- [ ] **1.13 Multi-account** (M3) — N sessions side-by-side, `AccountId` in every
  Command/Event (coordinate contract change with W9 before starting).
- [x] **1.14 Ignored users & presence** (M2) — ignore/unignore list, set own presence,
  presence updates evt. A forced presence mode (W10.6) wraps this; keep `set_presence`
  a plain command.
  Done by W11 F47: ignore/unignore were already `RoomsCmd`; `SessionCmd::SetPresence`
  (state + status message), `GetPresence`, `WatchPresence { users }` → `SessionEvt::Presence`.
  Sliding sync delivers no presence events, so others' presence is polled (60 s) from
  `/presence/{user}/status`; our own goes out with each sync request.

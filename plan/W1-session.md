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
- [ ] **1.3 Session restore** (M1) — on start, restore from keyring, emit `Restored` or
  `LoginRequired`; handle soft logout (token invalidated → re-auth keeps store).
- [ ] **1.4 SSO login** (M1) — local loopback redirect server, open browser via
  `platform` command (`Event::Session(OpenUrl)`), finish login.
- [ ] **1.5a OIDC: login** (M1) — MAS: dynamic client registration, PKCE, loopback
  redirect (RFC 8252, works without OS registration); the own-scheme redirect (D17) is
  added once 7.6 lands.
- [ ] **1.5b OIDC: tokens** (M1) — token refresh, persisted in the keyring, refresh
  failure → soft logout (1.3).
- [ ] **1.6 Registration** (M2) — UIA flows: dummy, terms, email, reCAPTCHA (open in
  browser fallback), OIDC registration via MAS.
- [ ] **1.7 Forgot password** (M2) — email token flow, sign out other devices option.
- [ ] **1.8 Profile** (M2) — get/set display name, avatar upload, own user profile evt.
- [ ] **1.9 3PIDs** (M3) — list/add/remove emails & phones (with UIA), password change.
- [ ] **1.10 Sessions manager** (M3) — list devices (name, last seen IP/time, verified),
  rename, sign out one/many (UIA), current-session details.
- [ ] **1.11 Deactivate account** (M3) — UIA, erase option.
- [ ] **1.12 QR login (MSC4108)** (M3) — show/scan QR to sign in a new device via
  `matrix-sdk` qr-login feature.
- [ ] **1.13 Multi-account** (M3) — N sessions side-by-side, `AccountId` in every
  Command/Event (coordinate contract change with W9 before starting).
- [ ] **1.14 Ignored users & presence** (M2) — ignore/unignore list, set own presence,
  presence updates evt. A forced presence mode (W10.6) wraps this; keep `set_presence`
  a plain command.

# matrix-sdk 0.19.1 / matrix-sdk-ui 0.19.1 — used by W1

**Contents** (line ranges in this file):
- 9-13 intro  ·  14-96 Client construction and stores
- 98-174 Password, SSO and registration (native Matrix auth)  ·  176-231 OAuth 2.0 / OIDC (MAS)
- 233-281 Profile, account, devices  ·  283-292 Presence (task 1.14, F47)
- 294-305 Pitfalls  ·  307-317 Test support (`src/test_utils/mocks/mod.rs`, feature `testing`, `lib.rs:108`)

Sources: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/matrix-sdk-0.19.1/` (locations below are `src/...` relative to it). Ruma: `ruma-client-api-0.25.2`, `ruma-common-0.20.2`.

Feature flags that matter (`Cargo.toml`): `e2e-encryption` (gates `login_with_qr_code`, `with_encryption_settings`), `sqlite` (gates `sqlite_store`), `sso-login` (gates `login_sso`), `qrcode` (implies `e2e-encryption`), `testing` (gates `test_utils`, `lib.rs:108`). OAuth is always compiled in 0.19.

Conventions: multi-line signatures are joined on one line, parameters unchanged. `Result<T>` alone is `matrix_sdk::Result<T, E = Error>` (`error.rs:54`); `HttpResult<T>` is `Result<T, HttpError>` (`error.rs:57`).
## Client construction and stores

```rust
#[derive(Clone)] pub struct matrix_sdk::Client   // client/mod.rs:205
```
Entry point, cheap to clone. Create it with `Client::builder()`.

```rust
#[must_use] #[derive(Clone, Debug)] pub struct matrix_sdk::ClientBuilder   // client/builder/mod.rs:119
```
Re-exported at `client/mod.rs:136`. Setters consume `self`; the last homeserver setter wins.

```rust
pub fn homeserver_url(mut self, url: impl AsRef<str>) -> Self   // builder/mod.rs:221
```
Tasks 1.1, 1.3 when the URL is known. Never does `.well-known` lookup.

```rust
pub fn server_name_or_homeserver_url(mut self, server_name_or_url: impl AsRef<str>) -> Self   // builder/mod.rs:283
```
Task 1.1 when the user types a server name. Does `.well-known` discovery, falls back to URL. With `disable_well_known_lookup` (`builder/mod.rs:416`), a delegated name fails with `ClientBuildError::InvalidServerName`.

```rust
#[cfg(feature = "sqlite")] pub fn sqlite_store(mut self, path: impl AsRef<Path>, passphrase: Option<&str>) -> Self   // builder/mod.rs:301
```
Tasks 1.2, 1.3: one store per account (path = our per-account data dir). Opened by `build()`. Doc does not say whether `path` is a directory; check source at `builder/mod.rs:301`. Restore needs the same path and passphrase.

```rust
pub fn handle_refresh_tokens(mut self) -> Self   // builder/mod.rs:534
```
Task 1.5b: client refreshes tokens itself; `UnknownToken` then means re-login. Its doc names `session_tokens_stream()`, which is NOT in 0.19.1 (grep: no match). Use `subscribe_to_session_changes` instead.

```rust
#[cfg(feature = "e2e-encryption")] pub fn with_encryption_settings(mut self, settings: EncryptionSettings) -> Self   // builder/mod.rs:549
```
Only if W4 needs non-default crypto settings.

```rust
pub async fn build(self) -> Result<Client, ClientBuildError>   // builder/mod.rs:656
```
Tasks 1.1–1.3. Fails on missing or invalid homeserver URL. May send discovery and `/versions` requests.

```rust
pub fn homeserver(&self) -> Url   // client/mod.rs:711
pub async fn server_versions(&self) -> HttpResult<BTreeSet<MatrixVersion>>   // client/mod.rs:2555
```
Task 1.1. `server_versions` is cached after first fetch; `MatrixVersion` is `ruma::api::MatrixVersion`.

```rust
pub fn user_id(&self) -> Option<&UserId>   // client/mod.rs:818
pub fn device_id(&self) -> Option<&DeviceId>   // client/mod.rs:823
```
Tasks 1.2, 1.3, 1.13. Both `None` until logged in or restored.

```rust
pub fn session(&self) -> Option<AuthSession>   // client/mod.rs:889
```
Task 1.2: persist after login. `None` if not logged in. `session_tokens()` (`client/mod.rs:869`) returns only the tokens.

```rust
pub async fn restore_session(&self, session: impl Into<AuthSession>) -> Result<()>   // client/mod.rs:1591
```
Task 1.3, with `RoomLoadSettings::default()`. `restore_session_with(session, RoomLoadSettings)` is at `client/mod.rs:1606`. Gotcha: panics if a session was already restored or logged in. Call on a fresh client before any login or sync.

```rust
pub enum matrix_sdk::client::SessionChange { UnknownToken(UnknownTokenErrorData), TokensRefreshed }   // client/mod.rs:167
```
Tasks 1.3, 1.5b. Emitted from failed requests (`client/mod.rs:2143-2159`). `UnknownTokenErrorData` has `soft_logout: bool` (`ruma-common-0.20.2/src/api/error/kind.rs:640`).

```rust
pub fn subscribe_to_session_changes(&self) -> broadcast::Receiver<SessionChange>   // client/mod.rs:3542
```
Tasks 1.3, 1.5b: on `TokensRefreshed` persist `client.session()`; on `UnknownToken` run soft or hard logout. Subscribe before login or refresh so no event is missed. Check the `broadcast` import at top of `client/mod.rs`.

```rust
pub async fn logout(&self) -> Result<(), Error>   // client/mod.rs:1652
```
Task 1.2. Dispatches to the Matrix or OAuth API. Returns `Error::AuthenticationRequired` if not logged in. Wiping the local store and keyring is our job.

```rust
pub async fn whoami(&self) -> HttpResult<whoami::v3::Response>   // client/mod.rs:3536
```
Task 1.3: validate a restored token. Ruma `ruma::api::client::account::whoami`. An `UnknownToken` here means re-auth.

## Password, SSO and registration (native Matrix auth)

```rust
pub fn matrix_auth(&self) -> MatrixAuth   // client/mod.rs:912
pub async fn get_login_types(&self) -> HttpResult<get_login_types::v3::Response>   // authentication/matrix/mod.rs:82
```
Task 1.1 (login-flow detection). Ruma `ruma::api::client::session::get_login_types::v3::Response`, field `flows: Vec<LoginType>`.

```rust
pub async fn get_sso_login_url(&self, redirect_url: &str, idp_id: Option<&str>) -> Result<String>   // authentication/matrix/mod.rs:103
```
Task 1.4 if we run our own loopback server: open the URL, read `loginToken` from the redirect, call `login_token`.

```rust
pub fn login_username(&self, id: impl AsRef<str>, password: &str) -> LoginBuilder   // authentication/matrix/mod.rs:175
```
Task 1.2. Not async: `.send().await` or `.await` (`IntoFuture`, `login_builder.rs:201`). `id` is a user ID or localpart. Without `device_id` a new device is created; re-login after logout passes the old `device_id`.

```rust
pub struct matrix_sdk::authentication::matrix::LoginBuilder   // authentication/matrix/login_builder.rs:83
impl LoginBuilder {
    pub fn device_id(mut self, value: &str) -> Self;                    // :125
    pub fn initial_device_display_name(mut self, value: &str) -> Self;  // :135
    pub fn request_refresh_token(mut self) -> Self;                     // :155
    pub async fn send(self) -> Result<login::v3::Response>;             // :174
}
```
Tasks 1.2, 1.3. Output `ruma::api::client::session::login::v3::Response` (`user_id`, `device_id`, `access_token`, `refresh_token`). Call `request_refresh_token()` if 1.5b needs refresh.

```rust
#[cfg(feature = "sso-login")] pub fn login_sso<F, Fut>(&self, use_sso_login_url: F) -> SsoLoginBuilder<F>
    where F: FnOnce(String) -> Fut + Send, Fut: Future<Output = Result<()>> + Send   // authentication/matrix/mod.rs:406
```
Task 1.4 (simplest path). Callback gets the SSO URL, opens it, returns `Ok(())`; an `Err` is forwarded. The SDK runs its own local HTTP server; the doc warns that root users can read the token.

```rust
pub struct matrix_sdk::authentication::matrix::SsoLoginBuilder<F>   // authentication/matrix/login_builder.rs:216 (cfg sso-login)
impl<F> SsoLoginBuilder<F> {
    pub fn device_id(mut self, value: &str) -> Self;                    // :250
    pub fn initial_device_display_name(mut self, value: &str) -> Self;  // :260
    pub fn request_refresh_token(mut self) -> Self;                     // :297
    pub async fn send(self) -> Result<login::v3::Response>;             // :311
}
```
Task 1.4. Awaiting the builder (`IntoFuture`, `login_builder.rs:353`) runs the flow.

```rust
pub fn login_token(&self, token: &str) -> LoginBuilder   // authentication/matrix/mod.rs:287
```
Task 1.4: takes the `loginToken` from the redirect. Not an access token.

```rust
pub async fn register(&self, request: register::v3::Request) -> Result<register::v3::Response>   // authentication/matrix/mod.rs:604
```
Task 1.6 (UIA loop). Ruma `ruma::api::client::account::register::v3`; UIA types in `ruma::api::client::uiaa`. On success the client is logged in.

```rust
pub async fn refresh_access_token(&self) -> Result<(), RefreshTokenError>   // authentication/matrix/mod.rs:510
```
Task 1.5b when `handle_refresh_tokens` is off. Doc example `Ok(Some(response))` is stale; 0.19.1 returns `Result<(), RefreshTokenError>`. Persist `client.session()` afterwards.

```rust
pub fn session(&self) -> Option<MatrixSession>   // authentication/matrix/mod.rs:643
pub async fn restore_session(&self, session: MatrixSession, room_load_settings: RoomLoadSettings) -> Result<()>   // authentication/matrix/mod.rs:722 (extra)
```
Tasks 1.2, 1.3. Prefer `Client::restore_session`.

```rust
#[derive(Clone, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct matrix_sdk::authentication::matrix::MatrixSession { #[serde(flatten)] pub meta: SessionMeta, #[serde(flatten)] pub tokens: SessionTokens }   // authentication/matrix/mod.rs:844
```
The persisted shape. `SessionMeta` (`matrix_sdk_base`, imported at `authentication/mod.rs:19`): `user_id`, `device_id`. `SessionTokens` (`authentication/mod.rs:35`): `access_token`, `refresh_token`. `Debug` hides tokens. MatrixAuthSession: NOT in 0.19.1; use this.

```rust
#[non_exhaustive] pub enum matrix_sdk::AuthSession { Matrix(matrix::MatrixSession), OAuth(Box<oauth::OAuthSession>) }   // authentication/mod.rs:193
```
Returned by `Client::session()`. `#[non_exhaustive]`: match needs a `_` arm. `meta()` / `into_meta()` at `authentication/mod.rs:203, 211`.

## OAuth 2.0 / OIDC (MAS)

```rust
pub fn oauth(&self) -> OAuth   // client/mod.rs:938
pub async fn server_metadata(&self) -> Result<AuthorizationServerMetadata, OAuthDiscoveryError>   // authentication/oauth/mod.rs:511
```
Tasks 1.1 (detect MAS via `error.is_not_supported()`), 1.5a. Always a request; `cached_server_metadata()` at `oauth/mod.rs:476`.

```rust
pub async fn register_client(&self, client_metadata: &Raw<ClientMetadata>) -> Result<ClientRegistrationResponse, OAuthError>   // authentication/oauth/mod.rs:657
```
Task 1.5a (dynamic registration). Public clients only. Panics if auth data is set. Persist `response.client_id` per homeserver.

```rust
pub fn login(&self, redirect_uri: Url, device_id: Option<OwnedDeviceId>, registration_data: Option<ClientRegistrationData>, additional_scopes: Option<Vec<Scope>>) -> OAuthAuthCodeUrlBuilder   // authentication/oauth/mod.rs:923
pub async fn build(self) -> Result<OAuthAuthorizationData, OAuthError>   // authentication/oauth/auth_code_builder.rs:118
```
Task 1.5a (PKCE, loopback redirect). `redirect_uri` must be in the registered metadata. `build().await` gives `OAuthAuthorizationData { pub url: Url, pub state: CsrfToken }` (`auth_code_builder.rs:169`); open `url`, then `finish_login`. Errors if the client was not registered or restored.

```rust
pub async fn finish_login(&self, url_or_query: UrlOrQuery) -> Result<()>   // authentication/oauth/mod.rs:958
pub async fn abort_login(&self, state: &CsrfToken)   // authentication/oauth/mod.rs:1095
```
Task 1.5a. `UrlOrQuery` (`utils/mod.rs:249`): `Url(Url)` or `Query(String)`. `finish_login` errors if already logged in with another session. Call `abort_login` on cancel.

```rust
pub fn restore_registered_client(&self, client_id: ClientId)   // authentication/oauth/mod.rs:702
```
Task 1.5a on later logins; reuses the persisted client ID. Panics if auth data is set. `ClientId` is `matrix_sdk::authentication::oauth::ClientId` (`oauth/mod.rs:185`).

```rust
pub async fn refresh_access_token(&self) -> Result<(), RefreshTokenError>   // authentication/oauth/mod.rs:1231
pub async fn logout(&self) -> Result<(), OAuthError>   // authentication/oauth/mod.rs:1358
```
Tasks 1.5b, 1.2. `refresh_access_token` is not needed if `handle_refresh_tokens` is set. `logout` revokes the access token; `Client::logout` dispatches here.

```rust
pub async fn restore_session(&self, session: OAuthSession, room_load_settings: RoomLoadSettings) -> Result<()>   // authentication/oauth/mod.rs:727 (extra)
pub fn full_session(&self) -> Option<OAuthSession>   // authentication/oauth/mod.rs:596 (extra)
pub struct OAuthSession { pub client_id: ClientId, pub user: UserSession }   // authentication/oauth/mod.rs:1763
pub struct UserSession { #[serde(flatten)] pub meta: SessionMeta, #[serde(flatten)] pub tokens: SessionTokens }   // authentication/oauth/mod.rs:1773
```
Tasks 1.2, 1.3, 1.5b. `OAuthSession` is not serde: persist `client_id`, `meta`, `tokens` yourself. `restore_session` panics if auth data is set.

`OAuth::account_management_url`: NOT in 0.19.1. Closest: `AuthorizationServerMetadata::account_management_url_with_action()` (ruma, `ruma-client-api-0.25.2/src/discovery/get_authorization_server_metadata.rs:282`), reached from `OAuth::server_metadata()`. Used by tasks 1.8, 1.10 (manage-account link).

```rust
#[cfg(feature = "e2e-encryption")] pub fn login_with_qr_code<'a>(&'a self, registration_data: Option<&'a ClientRegistrationData>) -> LoginWithQrCodeBuilder<'a>   // authentication/oauth/mod.rs:409
```
Task 1.12. Builder methods: `scan(self, data: &'a QrCodeData) -> LoginWithQrCode<'a>` (`oauth/mod.rs:1481`) to read a QR, `generate(self) -> GrantLoginWithGeneratedQrCode<'a>` (`oauth/mod.rs:1757`) to show one. Both are futures (`oauth/qrcode/login.rs:290, 371`). `QrCodeData`: `oauth/qrcode/mod.rs:28`.

```rust
pub struct ClientRegistrationData { pub metadata: Raw<ClientMetadata>, pub static_registrations: Option<HashMap<Url, ClientId>> }   // authentication/oauth/mod.rs:1864
impl ClientRegistrationData { pub fn new(metadata: Raw<ClientMetadata>) -> Self; }   // oauth/mod.rs:1880
```
Task 1.5a. `static_registrations` is for servers without dynamic registration. The metadata must carry the loopback redirect.

## Profile, account, devices

```rust
pub fn account(&self) -> Account   // client/mod.rs:917
pub async fn get_display_name(&self) -> Result<Option<String>>   // account.rs:118
pub async fn set_display_name(&self, name: Option<&str>) -> Result<()>   // account.rs:139
```
Task 1.8. `matrix_sdk::Account` (`lib.rs:70`). Both always hit the server for the get.

```rust
pub async fn get_avatar_url(&self) -> Result<Option<OwnedMxcUri>>   // account.rs:194
pub async fn upload_avatar(&self, content_type: &Mime, data: Vec<u8>) -> Result<OwnedMxcUri>   // account.rs:330
```
Task 1.8. `Mime` is `mime::Mime`. Gotcha: `upload_avatar` takes the whole file as `Vec<u8>`; read it off the UI thread.

```rust
pub async fn get_3pids(&self) -> Result<get_3pids::v3::Response>   // account.rs:702
pub async fn delete_3pid(&self, address: &str, medium: Medium, id_server: Option<&str>) -> Result<delete_3pid::v3::Response>   // account.rs:946
```
Task 1.9. Ruma `ruma::api::client::account::{get_3pids, delete_3pid}`; `Medium` is `ruma::thirdparty::Medium`. `get_3pids` field `threepids` (`address`, `medium`). `delete_3pid` result `id_server_unbind_result`.

```rust
pub async fn change_password(&self, new_password: &str, auth_data: Option<AuthData>) -> Result<change_password::v3::Response>   // account.rs:612
pub async fn deactivate(&self, id_server: Option<&str>, auth_data: Option<AuthData>, erase_data: bool) -> Result<deactivate::v3::Response>   // account.rs:663
```
Tasks 1.9, 1.11. UIA: first call with `None` returns a UIAA response; repeat with `auth_data` (`ruma::api::client::uiaa::AuthData`). `change_password` may return `ErrorKind::WeakPassword`. `deactivate` is irreversible; `erase_data` asks for content erasure.

```rust
pub async fn ignore_user(&self, user_id: &UserId) -> Result<()>   // account.rs:1154
pub async fn unignore_user(&self, user_id: &UserId) -> Result<()>   // account.rs:1174
pub async fn set_presence(&self, presence: PresenceState, status_msg: Option<String>, immediate: bool) -> Result<()>   // client/mod.rs:841
```
Task 1.14. `PresenceState` is `ruma::presence::PresenceState`. Stored as the default for future sync requests; `immediate: true` also calls the endpoint (`status_msg` is only sent then). `SyncSettings::set_presence` (`config/sync.rs:208`) is the sync-side setter.

```rust
pub async fn devices(&self) -> HttpResult<get_devices::v3::Response>   // client/mod.rs:2972
pub async fn delete_devices(&self, devices: &[OwnedDeviceId], auth_data: Option<uiaa::AuthData>) -> HttpResult<delete_devices::v3::Response>   // client/mod.rs:3030
pub async fn rename_device(&self, device_id: &DeviceId, display_name: &str) -> HttpResult<update_device::v3::Response>   // client/mod.rs:3050
```
Task 1.10. `devices` returns `Vec<Device>` (`device_id`, `display_name`, `last_seen_ip`, `last_seen_ts`; `ruma-client-api-0.25.2/src/device.rs:15-27`); no "verified" flag, that is W4. `delete_devices` is UIA: first call with `None` fails, retry with `session` copied from the UIAA info (doc example, `client/mod.rs:3016`).

```rust
pub fn homeserver_capabilities(&self) -> HomeserverCapabilities   // client/mod.rs:633
pub async fn can_change_password(&self) -> crate::Result<bool>   // client/homeserver_capabilities.rs:45
pub async fn can_change_displayname(&self) -> crate::Result<bool>   // client/homeserver_capabilities.rs:56
pub async fn can_change_avatar(&self) -> crate::Result<bool>   // client/homeserver_capabilities.rs:72
pub async fn can_change_thirdparty_ids(&self) -> crate::Result<bool>   // client/homeserver_capabilities.rs:86
```
`Client::get_capabilities`: NOT in 0.19.1. Closest is `homeserver_capabilities()` above. Use it in tasks 1.8, 1.9 to hide what the server forbids. Cached; `refresh()` (`homeserver_capabilities.rs:39`) forces a fetch.

## Presence (task 1.14, F47)

Own presence: `Client::set_presence` (above, `client/mod.rs:841`) with `immediate: true` sends `PUT /presence/{userId}/status` at once; the SDK also keeps the state as the default of the sync requests, which sends it on each sliding-sync request. Sync delivers NO presence events, so other users are read with the endpoint below.

```rust
pub async fn send<Request>(&self, request: Request) -> HttpResult<Request::Response>   // client/mod.rs:2094 (returns a SendRequest future)
```
`ruma::api::client::presence::get_presence::v3::{Request, Response}` (`ruma-client-api-0.25.2/src/presence/get_presence.rs`): `Request::new(user_id)`; `Response` fields `presence: PresenceState`, `status_msg: Option<String>`, `last_active_ago: Option<Duration>`, `currently_active: Option<bool>`. `ruma::presence::PresenceState` (`ruma-common-0.20.2/src/presence.rs`) is `#[non_exhaustive]` with a hidden `_Custom` variant: any unknown state string deserializes into it, so match with a `_` arm (the contract maps it to `Offline`). `as_str()` exists.

Gotcha: `api::UserId` is a plain string; `ruma::UserId::parse` can fail. The core answers an invalid ID with `ErrorKind::Other` and skips it in a watch.

## Pitfalls
- `server_versions()`: legacy `r0.*` → `V1_0` (`as_str()` is `None`, no `Display`); see `session/server_info.rs`.

- `restore_session` / `restore_session_with` panic if a session was already restored or logged in (`client/mod.rs:1591, 1606`). Build a fresh client and restore before any login or sync.
- The store is per account: restore must use the same sqlite path and passphrase as the login (`builder/mod.rs:301`). A login without `device_id` creates a new device; re-login after a soft logout passes the previous `device_id` (`authentication/matrix/mod.rs:175` doc).
- The SDK does not persist tokens. Persist `client.session()` after login and on `SessionChange::TokensRefreshed`.
- Refresh is `handle_refresh_tokens()` (`builder/mod.rs:534`) or a manual `refresh_access_token()`. The doc example `Ok(Some(response))` (`authentication/matrix/mod.rs:510`) is stale.
- Soft logout: `SessionChange::UnknownToken(data)` with `data.soft_logout == true` means keep the store and re-authenticate on the same `device_id` (Matrix spec meaning). Only failed requests emit it (`client/mod.rs:2143-2159`).
- `ClientBuilder` homeserver setters are mutually exclusive, last one wins. `homeserver_url` never does `.well-known`; `server_name_or_homeserver_url` does.
- OAuth: `register_client`, `restore_registered_client`, `restore_session` and `login` panic if auth data is already set. Register public clients only. Call `finish_login` after the redirect and `abort_login` on cancel.
- UIA (`register`, `change_password`, `deactivate`, `delete_devices`): first call with `None` returns a UIAA response; repeat with the same session and chosen `AuthData`.
- Login builders (`login_username`, `login_token`, `login_sso`) are not futures: finish with `.send().await` or `.await`. `AuthSession` is `#[non_exhaustive]`: always add a `_` arm.

## Test support (`src/test_utils/mocks/mod.rs`, feature `testing`, `lib.rs:108`)

```rust
pub async fn MatrixMockServer::new() -> Self   // mocks/mod.rs:187
pub fn MatrixMockServer::mock_login(&self) -> MockEndpoint<'_, LoginEndpoint>   // mocks/mod.rs:1477
pub fn MatrixMockServer::mock_versions(&self) -> MockEndpoint<'_, VersionsEndpoint>   // mocks/mod.rs:1091
pub fn MatrixMockServer::mock_who_am_i(&self) -> MockEndpoint<'_, WhoAmIEndpoint>   // mocks/mod.rs:1116
```
- `mock_login().ok(self) -> MatrixMock<'a>` (`mocks/mod.rs:4448`): successful login.
- `mock_versions().ok(self) -> MatrixMock<'a>` (`:3653`), `with_feature(self, &'static str, bool)` (`:3664`); `mock_who_am_i().ok(self)` (`:3735`), `ok_with_device_id(self, &DeviceId)` (`:3740`). `MatrixMock::mount(self)` (async, `mocks/mod.rs:1926`) registers the mock.
- Helpers: `mock_session_meta()` (`test_utils/client.rs:226`), `mock_session_tokens()` (`:235`), `mock_session_tokens_with_refresh()` (`:241`).

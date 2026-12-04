//! TURN credentials of the homeserver (`GET /_matrix/client/v3/voip/turnServer`) for a legacy 1:1
//! call. They are cached until half their time-to-live has passed, then fetched again. When the
//! homeserver has none (or the request fails), the call gets no ICE servers: host candidates only.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use livekit::webrtc::peer_connection_factory::IceServer;
use matrix_sdk::ruma::api::client::voip::get_turn_server_info::v3::{Request, Response};
use matrix_sdk::ruma::api::error::FromHttpResponseError;
use matrix_sdk::{Client, HttpError};
use tracing::{info, warn};

/// The ICE servers of the homeserver's TURN, with the moment they must be fetched again.
#[derive(Debug, Default)]
pub struct TurnCache {
    entry: Option<(Vec<IceServer>, Instant)>,
}

impl TurnCache {
    /// The servers, while they are fresh at `now` (before the refresh moment).
    pub fn fresh(&self, now: Instant) -> Option<Vec<IceServer>> {
        match &self.entry {
            Some((servers, refresh_at)) if now < *refresh_at => Some(servers.clone()),
            _ => None,
        }
    }

    /// Caches the credentials of `response`, fetched at `now`: they are refreshed at half their
    /// time-to-live. A response without URIs caches nothing.
    pub fn store(&mut self, now: Instant, response: &Response) {
        let servers = ice_servers(response);
        if servers.is_empty() {
            self.entry = None;
            return;
        }
        let refresh_at = now + response.ttl / 2;
        self.entry = Some((servers, refresh_at));
    }
}

/// The ICE server of a TURN response: one server with all its URIs and the credentials. Empty when
/// the response has no URI.
pub fn ice_servers(response: &Response) -> Vec<IceServer> {
    if response.uris.is_empty() {
        return Vec::new();
    }
    vec![IceServer {
        urls: response.uris.clone(),
        username: response.username.clone(),
        password: response.password.clone(),
    }]
}

/// The ICE servers for a call now: the cached ones while fresh, else a fresh fetch. A failed fetch
/// or a homeserver without TURN gives no servers (logged), and is not cached: the next call asks
/// again. A homeserver without TURN is no failure: it is logged at info, a failed fetch warns.
pub async fn current_ice_servers(client: &Client, cache: &Mutex<TurnCache>) -> Vec<IceServer> {
    let now = Instant::now();
    let fresh = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fresh(now);
    if let Some(servers) = fresh {
        return servers;
    }
    match client.send(Request::new()).await {
        Ok(response) if response.uris.is_empty() => {
            info!("the homeserver has no TURN server: host candidates only");
            Vec::new()
        }
        Err(err) if is_unconfigured(&err) => {
            info!("the homeserver has no TURN server configured: host candidates only");
            Vec::new()
        }
        Ok(response) => {
            cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .store(now, &response);
            ice_servers(&response)
        }
        Err(err) => {
            warn!("cannot fetch the TURN credentials, host candidates only: {err}");
            Vec::new()
        }
    }
}

/// Whether `err` is the answer of a homeserver without TURN: a success whose body holds no TURN
/// credentials (Synapse answers `{}`), which cannot be read as a TURN response. An error status or a
/// network failure is not.
fn is_unconfigured(err: &HttpError) -> bool {
    matches!(
        err,
        HttpError::Api(api) if matches!(api.as_ref(), FromHttpResponseError::Deserialization(_))
    )
}

/// The time until the cached credentials are due again: the refresh moment minus `now`.
/// `None` when nothing is cached.
pub fn refresh_in(cache: &TurnCache, now: Instant) -> Option<Duration> {
    cache
        .entry
        .as_ref()
        .map(|(_, refresh_at)| refresh_at.saturating_duration_since(now))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use std::sync::Mutex;

    use matrix_sdk::Client;
    use matrix_sdk::ruma::api::client::voip::get_turn_server_info::v3::{Request, Response};
    use matrix_sdk::ruma::{device_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::{TurnCache, current_ice_servers, ice_servers, is_unconfigured, refresh_in};

    /// A logged-in client whose homeserver answers the TURN request with `status` and `body`.
    async fn turn_server(status: u16, body: serde_json::Value) -> (MatrixMockServer, Client) {
        let server = MatrixMockServer::new().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/voip/turnServer"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server.server())
            .await;
        let client = server
            .client_builder()
            .logged_in_with_token(
                "1234".to_owned(),
                user_id!("@alice:localhost").to_owned(),
                device_id!("DEVICEID").to_owned(),
            )
            .build()
            .await;
        (server, client)
    }

    #[tokio::test]
    async fn empty_turn_response_means_no_turn_configured() {
        let (_server, client) = turn_server(200, serde_json::json!({})).await;
        let err = client
            .send(Request::new())
            .await
            .expect_err("{} is no TURN response");
        assert!(is_unconfigured(&err));

        let cache = Mutex::new(TurnCache::default());
        assert!(current_ice_servers(&client, &cache).await.is_empty());
        let cached = cache.lock().map(|c| c.fresh(Instant::now()).is_some());
        assert_eq!(cached.ok(), Some(false));
    }

    #[tokio::test]
    async fn failed_turn_request_is_not_unconfigured() {
        let body = serde_json::json!({"errcode": "M_FORBIDDEN", "error": "no"});
        let (_server, client) = turn_server(403, body).await;
        let err = client.send(Request::new()).await.expect_err("forbidden");
        assert!(!is_unconfigured(&err));
    }

    fn response(uris: &[&str], ttl_secs: u64) -> Response {
        Response::new(
            "user".to_owned(),
            "secret".to_owned(),
            uris.iter().map(|uri| (*uri).to_owned()).collect(),
            Duration::from_secs(ttl_secs),
        )
    }

    #[test]
    fn empty_cache_has_no_servers() {
        assert!(TurnCache::default().fresh(Instant::now()).is_none());
    }

    #[test]
    fn credentials_stay_fresh_until_half_their_ttl() {
        let mut cache = TurnCache::default();
        let t0 = Instant::now();
        cache.store(t0, &response(&["turn:turn.example:3478"], 600));
        assert!(cache.fresh(t0 + Duration::from_secs(299)).is_some());
        assert!(cache.fresh(t0 + Duration::from_secs(300)).is_none());
    }

    #[test]
    fn zero_ttl_is_never_fresh() {
        let mut cache = TurnCache::default();
        let t0 = Instant::now();
        cache.store(t0, &response(&["turn:turn.example:3478"], 0));
        assert!(cache.fresh(t0).is_none());
    }

    #[test]
    fn response_without_uris_caches_nothing() {
        let mut cache = TurnCache::default();
        let t0 = Instant::now();
        cache.store(t0, &response(&["turn:turn.example:3478"], 600));
        cache.store(t0, &response(&[], 600));
        assert!(cache.fresh(t0).is_none());
        assert!(refresh_in(&cache, t0).is_none());
    }

    #[test]
    fn refresh_in_counts_down_to_the_refresh_moment() {
        let mut cache = TurnCache::default();
        let t0 = Instant::now();
        cache.store(t0, &response(&["turn:turn.example:3478"], 600));
        assert_eq!(
            refresh_in(&cache, t0 + Duration::from_secs(100)),
            Some(Duration::from_secs(200))
        );
    }

    #[test]
    fn one_server_carries_all_uris_and_the_credentials() {
        let servers = ice_servers(&response(
            &["turn:a.example:3478", "turns:a.example:5349"],
            600,
        ));
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].urls.len(), 2);
        assert_eq!(servers[0].username, "user");
        assert_eq!(servers[0].password, "secret");
    }

    #[test]
    fn no_uri_means_no_ice_server() {
        assert!(ice_servers(&response(&[], 600)).is_empty());
    }
}

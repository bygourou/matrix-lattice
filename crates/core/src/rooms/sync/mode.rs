//! Which sync transport to run, decided at every start (login, restore, wake,
//! client change): simplified sliding sync when the homeserver advertises it,
//! classic `/sync` otherwise. Nothing about the mode is shown in the UI; it is
//! an internal choice (Em's decision 4 in `plan/legacy-sync.md`).

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::FeatureFlag;

use super::backend::SyncMode;

/// Test override read in core: `LATTICE_SYNC_MODE=sliding|classic` wins over detection.
pub(super) const ENV_VAR: &str = "LATTICE_SYNC_MODE";
/// State-store custom key holding the last detected mode (`sliding` / `classic`).
const SAVED_KEY: &[u8] = b"lattice.sync_mode";
/// The `unstable_features` key for simplified sliding sync. Ruma calls this flag
/// `FeatureFlag::Msc4186` (MSC4186 defines the simplified endpoint of MSC3575);
/// its wire name is `org.matrix.simplified_msc3575`, which is what servers send.
const SLIDING_SYNC_FEATURE: &str = "org.matrix.simplified_msc3575";
/// How long a fresh `/versions` may take before detection falls back: the start
/// must not stall on a dead server, the supervisor reports the outage itself.
const DETECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The outcome of [`detect`]: the transport to run, and whether a classic start
/// must go out without a sync token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Detected {
    /// The transport the lifecycle should build.
    pub(super) mode: SyncMode,
    /// A switch to classic (the saved mode was not classic): the first request
    /// carries no token. The classic token saved in the state store belongs to
    /// an older classic period and may be expired by now (sliding sync never
    /// updates it), so reuse would risk an initial request the server rejects;
    /// a no-token request also gets the long first-sync timeout. A classic
    /// restart from a classic saved mode reuses the token as usual.
    pub(super) start_without_token: bool,
}

/// Decides the sync transport for `client`: env override, then a fresh
/// `/versions`, then the SDK's cached copy of one, then the saved mode, then
/// sliding sync. The result is saved as the last mode (best effort).
pub(super) async fn detect(client: &Client) -> Detected {
    detect_with(client, env_override()).await
}

/// [`detect`] with the env override already parsed, so tests need no env mutation.
async fn detect_with(client: &Client, env: Option<SyncMode>) -> Detected {
    let saved = saved_mode(client).await;
    let mode = match env {
        Some(mode) => mode,
        None => match fresh_mode(client).await {
            Some(mode) => mode,
            None => cached_mode(client)
                .await
                .or(saved)
                .unwrap_or(SyncMode::Sliding),
        },
    };
    if saved != Some(mode) {
        save_mode(client, mode).await;
    }
    Detected {
        mode,
        start_without_token: mode == SyncMode::Classic && saved != Some(SyncMode::Classic),
    }
}

/// The env override, if `LATTICE_SYNC_MODE` holds a known value.
fn env_override() -> Option<SyncMode> {
    std::env::var(ENV_VAR).ok().and_then(|value| {
        let mode = parse_mode(&value);
        if mode.is_none() {
            tracing::warn!(
                value = %value,
                "sync mode: ignoring invalid {ENV_VAR} (expected sliding|classic)"
            );
        }
        mode
    })
}

/// Parses a mode name (`sliding` / `classic`, case-insensitive); anything else is `None`.
fn parse_mode(value: &str) -> Option<SyncMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "sliding" => Some(SyncMode::Sliding),
        "classic" => Some(SyncMode::Classic),
        _ => None,
    }
}

/// The mode name as saved in the state store and read from the env var.
fn mode_name(mode: SyncMode) -> &'static str {
    match mode {
        SyncMode::Sliding => "sliding",
        SyncMode::Classic => "classic",
    }
}

/// A fresh `/versions` fetch (no cache), bounded and without retries: sliding
/// iff the MSC4186 flag is advertised as enabled. `None` when unreadable.
async fn fresh_mode(client: &Client) -> Option<SyncMode> {
    let config = RequestConfig::new().disable_retry().timeout(DETECT_TIMEOUT);
    match client.fetch_server_versions(Some(config)).await {
        Ok(response) => Some(
            if response
                .unstable_features
                .get(SLIDING_SYNC_FEATURE)
                .copied()
                .unwrap_or(false)
            {
                SyncMode::Sliding
            } else {
                SyncMode::Classic
            },
        ),
        Err(err) => {
            tracing::debug!(error = %err, "sync mode: fresh /versions failed");
            None
        }
    }
}

/// The mode from the SDK's cached `/versions` copy (in memory or persisted in
/// the state store), without a network request of our own. `None` when the SDK
/// has no copy or it cannot be read.
async fn cached_mode(client: &Client) -> Option<SyncMode> {
    match client.supported_versions_cached().await {
        Ok(Some(supported)) => Some(
            if supported
                .features
                .contains(&FeatureFlag::from(SLIDING_SYNC_FEATURE))
            {
                SyncMode::Sliding
            } else {
                SyncMode::Classic
            },
        ),
        Ok(None) => None,
        Err(err) => {
            tracing::debug!(error = %err, "sync mode: cached /versions unreadable");
            None
        }
    }
}

/// The last mode saved in the state store, if it parses.
async fn saved_mode(client: &Client) -> Option<SyncMode> {
    match client.state_store().get_custom_value(SAVED_KEY).await {
        Ok(Some(value)) => std::str::from_utf8(&value).ok().and_then(parse_mode),
        Ok(None) => None,
        Err(err) => {
            tracing::warn!(error = %err, "sync mode: saved mode unreadable");
            None
        }
    }
}

/// Saves `mode` as the last mode. Best effort: a failure only loses the
/// fallback (and the switch detection) at the next start.
async fn save_mode(client: &Client, mode: SyncMode) {
    let value = mode_name(mode).as_bytes().to_vec();
    if let Err(err) = client
        .state_store()
        .set_custom_value(SAVED_KEY, value)
        .await
    {
        tracing::warn!(error = %err, "sync mode: could not save the mode");
    }
}

#[cfg(test)]
mod tests;

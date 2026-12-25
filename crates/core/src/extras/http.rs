//! HTTP requests of the mods to servers other than the homeserver.
//!
//! What a mod gets from here: a client kept for the process ([`ClientSlot`]) that uses the device
//! proxy, answers read up to a size ([`fetch`]), an allow-list of hosts ([`Hosts`]), errors that
//! never show the URL (it can hold a key), and an API key kept in the keyring ([`store_key`]).
//! Tests answer the requests with `mock::MockApi`, whatever the host.
//!
//! What stays with the mod: checking that its feature is on before each request
//! (`features::feature_owner`), and never logging what it sends.

use std::sync::OnceLock;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use url::Url;

use crate::api::extras::Secret;
use crate::api::settings::{ProxyError, check_proxy_url};
use crate::ports::SecretStore;

use super::error::ExtrasError;
use super::store::keyring_error;

/// The number of redirects [`Hosts::redirects`] follows.
const MAX_REDIRECTS: usize = 5;

/// An HTTP client, built on first use by `build`, with the device proxy of that first call. The
/// proxy is fixed for the process (`CoreConfig::proxy`, a change needs a restart), so every later
/// call gets the same one. A build error is kept, so that every request fails the same way.
pub(super) struct ClientSlot {
    cell: OnceLock<Result<reqwest::Client, String>>,
    build: fn(Option<&str>) -> Result<reqwest::Client, String>,
}

impl ClientSlot {
    pub(super) const fn new(build: fn(Option<&str>) -> Result<reqwest::Client, String>) -> Self {
        Self {
            cell: OnceLock::new(),
            build,
        }
    }

    /// The client, built with `proxy` if it is the first call, or the error that building it gave.
    pub(super) fn get(
        &'static self,
        proxy: Option<&str>,
    ) -> Result<&'static reqwest::Client, ExtrasError> {
        self.cell
            .get_or_init(|| (self.build)(proxy))
            .as_ref()
            .map_err(|err| ExtrasError::Network(err.clone()))
    }
}

/// Builds a client for hosts fixed in the code: the total `timeout`, an optional read timeout, the
/// `redirect` rule, and the device `proxy` (see [`with_proxy`]).
pub(super) fn client(
    redirect: reqwest::redirect::Policy,
    timeout: Duration,
    read_timeout: Option<Duration>,
    proxy: Option<&str>,
) -> Result<reqwest::Client, String> {
    let user_agent = format!(
        "{}/{} ({})",
        brand::APP_NAME,
        env!("CARGO_PKG_VERSION"),
        brand::APP_URL
    );
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .redirect(redirect);
    if let Some(read_timeout) = read_timeout {
        builder = builder.read_timeout(read_timeout);
    }
    with_proxy(builder, proxy)
        .build()
        .map_err(|err| err.without_url().to_string())
}

/// Gives `builder` the device proxy, the same rule as the session clients. `None` or a blank value
/// keeps reqwest's defaults (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY` from the environment). A value
/// that is not an `http` or `https` URL, or that reqwest does not parse, is logged and ignored.
/// The warning never shows the URL: it may hold a password.
pub(super) fn with_proxy(
    builder: reqwest::ClientBuilder,
    proxy: Option<&str>,
) -> reqwest::ClientBuilder {
    match proxy.map(str::trim).filter(|url| !url.is_empty()) {
        None => builder,
        Some(url) => match check_proxy(url) {
            Ok(proxy) => builder.proxy(proxy),
            Err(err) => {
                tracing::warn!(error = %err, "proxy setting ignored, connecting directly");
                builder
            }
        },
    }
}

/// Parses a proxy setting: the pure rule of [`check_proxy_url`], then the parser reqwest uses for
/// the proxy itself. The errors never carry the URL.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| ProxyError::Invalid)
}

/// Builds a client for a server the user chose: the total `timeout`, and no redirect, so that the
/// body and the key never go to another host. The user agent does not tell the version. A `local`
/// server is reached without any proxy (the text and the key may go in clear over http, and must
/// not be handed to one); a remote one through the device `proxy`.
pub(super) fn user_server_client(
    timeout: Duration,
    local: bool,
    proxy: Option<&str>,
) -> Result<reqwest::Client, String> {
    let user_agent = format!("{} ({})", brand::APP_NAME, brand::APP_URL);
    let builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none());
    let builder = if local {
        builder.no_proxy()
    } else {
        with_proxy(builder, proxy)
    };
    builder.build().map_err(|err| err.without_url().to_string())
}

/// The domains a mod may reach, themselves and their subdomains, over `https://` only.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hosts(pub(super) &'static [&'static str]);

impl Hosts {
    /// Whether `url` is `https://` on one of the domains.
    pub(super) fn allows(self, url: &Url) -> bool {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| self.0.iter().any(|domain| is_under(host, domain)))
    }

    /// The rule that follows a redirect to an allowed URL only, at most [`MAX_REDIRECTS`] times.
    pub(super) fn redirects(self) -> reqwest::redirect::Policy {
        reqwest::redirect::Policy::custom(move |attempt| {
            if self.allows(attempt.url()) && attempt.previous().len() < MAX_REDIRECTS {
                attempt.follow()
            } else {
                attempt.error("redirect refused: not an allowed host or too many redirects")
            }
        })
    }
}

/// Whether `host` is `domain` or a subdomain of it. `evilgiphy.com` is not under `giphy.com`.
fn is_under(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Whether the host of `url` is this machine: `localhost`, a loopback address, or an IPv4-mapped
/// loopback address (`[::ffff:127.0.0.1]`). A name that only starts with them is not.
pub(super) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|mapped| mapped.is_loopback())
        }
        None => false,
    }
}

/// Sends a request and reads its answer, at most `cap` bytes. An error status is `Http`, a bigger
/// answer is `TooLarge`.
pub(super) async fn fetch(
    request: reqwest::RequestBuilder,
    cap: usize,
) -> Result<Vec<u8>, ExtrasError> {
    let response = send(request).await?;
    check_status(response.status())?;
    read_capped(response, cap).await
}

/// Sends a request, for a mod that reads the status or the headers itself.
pub(super) async fn send(
    request: reqwest::RequestBuilder,
) -> Result<reqwest::Response, ExtrasError> {
    let (client, request) = request.build_split();
    let request = request.map_err(network)?;
    #[cfg(test)]
    let request = mock::rerouted(request);
    client.execute(request).await.map_err(network)
}

/// A transport failure, without the URL (a search URL carries the key).
pub(super) fn network(err: reqwest::Error) -> ExtrasError {
    ExtrasError::Network(err.without_url().to_string())
}

/// `Http` for an error status.
pub(super) fn check_status(status: StatusCode) -> Result<(), ExtrasError> {
    if status.is_success() {
        Ok(())
    } else {
        Err(ExtrasError::Http(status.as_u16()))
    }
}

/// The body of `response`, at most `cap` bytes. Fails with `TooLarge` when it is bigger: judged by
/// the announced length first, then by the bytes received.
pub(super) async fn read_capped(
    response: reqwest::Response,
    cap: usize,
) -> Result<Vec<u8>, ExtrasError> {
    if response
        .content_length()
        .is_some_and(|len| len > cap as u64)
    {
        return Err(ExtrasError::TooLarge);
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(network)?;
        if bytes.len() + chunk.len() > cap {
            return Err(ExtrasError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The key kept in the keyring under `<user>/<name>`. `None` when none is stored or it is empty.
pub(super) fn stored_key(
    secrets: &dyn SecretStore,
    user_id: &str,
    name: &str,
) -> Result<Option<String>, ExtrasError> {
    let key = secrets
        .get(&format!("{user_id}/{name}"))
        .map_err(keyring_error)?;
    Ok(key.filter(|key| !key.is_empty()))
}

/// Stores the trimmed `key` in the keyring under `<user>/<name>`, or deletes the stored one when
/// the key is missing or blank.
pub(super) fn store_key(
    secrets: &dyn SecretStore,
    user_id: &str,
    name: &str,
    key: Option<Secret>,
) -> Result<(), ExtrasError> {
    let entry = format!("{user_id}/{name}");
    match key.as_ref().map(|key| key.0.trim()) {
        None | Some("") => secrets.delete(&entry).map_err(keyring_error),
        Some(key) => secrets.set(&entry, key).map_err(keyring_error),
    }
}

#[cfg(test)]
pub(super) mod mock;
#[cfg(test)]
mod tests;

//! Code link previews (W10): cards for GitHub and GitLab repositories, issues, pull/merge requests
//! and commits, fetched from the public APIs without credentials unless the user stored a token
//! for the host. Results are cached in memory with a TTL, and a host that answers 403 or 429 is
//! left alone for a while (never retry-stormed). The handler in `mod.rs` only dispatches here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use reqwest::header::{AUTHORIZATION, HeaderMap};
use reqwest::{Client, StatusCode};
use serde_json::Value;
use url::Url;

use crate::api::extras::{
    CodeHost, CodePlatform, CodePreview, CodeState, CommitPreview, FeatureId, IssuePreview,
    RepoPreview, Secret,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::{self, StoreState};
use super::http::{self, ClientSlot};
use super::store::{ExtrasStore, keyring_error};

/// The built-in code hosts, in settings order.
const BUILTIN_HOSTS: [(&str, CodePlatform); 2] = [
    ("github.com", CodePlatform::GitHub),
    ("gitlab.com", CodePlatform::GitLab),
];
/// The timeout of one API request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The largest API answer read.
const MAX_JSON_BYTES: usize = 1024 * 1024;
/// How long a successful preview is kept in memory.
const PREVIEW_TTL: Duration = Duration::from_secs(10 * 60);
/// How long a missing or failed preview is kept in memory.
const MISS_TTL: Duration = Duration::from_secs(2 * 60);
/// How long a host that answered 403 or 429 is left alone when it gave no reset time.
const DEFAULT_COOLDOWN: Duration = Duration::from_secs(5 * 60);
/// Most previews kept in memory; the cache is cleared when it is full.
const MAX_CACHED: usize = 300;
/// The number of requests to one host that may run at the same time.
const MAX_FETCHES_PER_HOST: usize = 2;

/// The HTTP client of the API requests, built on first use with the device proxy.
static CLIENT: ClientSlot = ClientSlot::new(code_client);

/// Builds the API client: user agent, timeout, no redirects (a token must not leave the host), and
/// the device proxy.
fn code_client(proxy: Option<&str>) -> Result<Client, String> {
    let user_agent = format!("{} ({})", brand::APP_NAME, brand::APP_URL);
    let builder = Client::builder()
        .user_agent(user_agent)
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    http::with_proxy(builder, proxy)
        .build()
        .map_err(|err| err.without_url().to_string())
}

/// What a link from a message points to on a code host.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    platform: CodePlatform,
    host: String,
    /// The link as it was in the message.
    url: String,
    /// The repository path (`owner/repo` on GitHub, `group/project` on GitLab).
    repo: String,
    kind: TargetKind,
}

/// The code link kind.
#[derive(Clone, Debug, PartialEq, Eq)]
enum TargetKind {
    Repo,
    Issue(u64),
    PullRequest(u64),
    Commit(String),
}

/// Why an API request did not give a preview.
#[derive(Debug)]
enum FetchFailure {
    /// The host refused the request or rate-limited it; leave the host alone for `retry_after`.
    RateLimited { retry_after: Option<Duration> },
    /// A non-success HTTP status.
    Status(u16),
    /// No usable answer (network, body too large, invalid JSON).
    Network(String),
}

/// One cached preview with its expiry.
#[derive(Debug, Clone)]
struct CacheEntry {
    preview: Option<CodePreview>,
    expires_at: Instant,
}

/// The in-memory preview cache and the per-host cooldowns.
#[derive(Debug, Default)]
pub(super) struct Cache {
    inner: Mutex<CacheInner>,
    /// One async lock per URL: concurrent requests for the same link coalesce on the first
    /// fetch's result.
    url_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// A small per-host concurrency limiter.
    host_limits: Mutex<HashMap<String, Arc<tokio::sync::Semaphore>>>,
}

#[derive(Debug, Default)]
struct CacheInner {
    entries: HashMap<String, CacheEntry>,
    cooldowns: HashMap<String, Instant>,
}

impl Cache {
    fn lock(&self) -> MutexGuard<'_, CacheInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The cached preview for `url` when it is still fresh.
    fn get(&self, url: &str, now: Instant) -> Option<Option<CodePreview>> {
        let inner = self.lock();
        inner
            .entries
            .get(url)
            .filter(|entry| entry.expires_at > now)
            .map(|entry| entry.preview.clone())
    }

    /// Stores `preview` for `url` for `ttl`.
    fn store(&self, url: &str, preview: Option<CodePreview>, ttl: Duration, now: Instant) {
        let mut inner = self.lock();
        if inner.entries.len() >= MAX_CACHED {
            inner.entries.clear();
        }
        inner.entries.insert(
            url.to_owned(),
            CacheEntry {
                preview,
                expires_at: now + ttl,
            },
        );
    }

    /// Whether `host` is cooling down after a 403 or 429.
    fn cooling(&self, host: &str, now: Instant) -> bool {
        self.lock()
            .cooldowns
            .get(host)
            .is_some_and(|until| *until > now)
    }

    /// Leaves `host` alone for `duration`.
    fn cool_down(&self, host: &str, duration: Duration, now: Instant) {
        self.lock()
            .cooldowns
            .insert(host.to_owned(), now + duration);
    }

    /// The async lock that serialises fetches of the same URL.
    fn url_lock(&self, url: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .url_locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(lock) = locks.get(url) {
            return Arc::clone(lock);
        }
        if locks.len() >= MAX_CACHED {
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(url.to_owned(), Arc::clone(&lock));
        lock
    }

    /// The per-host semaphore, created with [`MAX_FETCHES_PER_HOST`] permits.
    fn host_limit(&self, host: &str) -> Arc<tokio::sync::Semaphore> {
        let mut limits = self
            .host_limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(limit) = limits.get(host) {
            return Arc::clone(limit);
        }
        let limit = Arc::new(tokio::sync::Semaphore::new(MAX_FETCHES_PER_HOST));
        limits.insert(host.to_owned(), Arc::clone(&limit));
        limit
    }
}

/// Handles `ExtrasCmd::GetCodePreview`: answers with the preview of `url`, or `None` when the link
/// is not a code link, the feature is off, or nothing could be shown.
pub(super) async fn get(
    state: &Arc<StoreState>,
    cache: &Cache,
    request: RequestId,
    url: String,
    ctx: &CoreCtx,
) {
    match preview_of(state, cache, &url, ctx).await {
        Ok(preview) => ctx.emit(Event::Extras(ExtrasEvt::CodePreview {
            request,
            url,
            preview,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Computes or reads the preview of `url`.
async fn preview_of(
    state: &Arc<StoreState>,
    cache: &Cache,
    url: &str,
    ctx: &CoreCtx,
) -> Result<Option<CodePreview>, ExtrasError> {
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let owner_for_store = owner.clone();
    let (enabled, custom_hosts) = features::blocking(move || {
        let enabled = store
            .enabled_features()
            .map(|features| features.contains(&FeatureId::CodeLinkPreviews))?;
        let hosts = store.code_preview_hosts()?;
        Ok((enabled, hosts))
    })
    .await?;
    if !enabled {
        return Ok(None);
    }
    let Some(target) = parse_target(url, &custom_hosts) else {
        return Ok(None);
    };
    let now = Instant::now();
    if let Some(cached) = cache.get(url, now) {
        return Ok(cached);
    }
    if cache.cooling(&target.host, now) {
        return Ok(None);
    }
    // Coalesce in-flight fetches of the same URL: the first one fetches, the others wait on the
    // per-URL lock and then find the cached result.
    let url_lock = cache.url_lock(url);
    let _url_guard = url_lock.lock().await;
    let now = Instant::now();
    if let Some(cached) = cache.get(url, now) {
        return Ok(cached);
    }
    if cache.cooling(&target.host, now) {
        return Ok(None);
    }
    let token = read_token(ctx, &owner_for_store, &target.host).await?;
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    let Some(client) = api_client(ctx) else {
        return Ok(None);
    };
    let host_limit = cache.host_limit(&target.host);
    let _permit = host_limit
        .acquire_owned()
        .await
        .map_err(|_| ExtrasError::Network("host limit closed".to_owned()))?;
    let now = Instant::now();
    if let Some(cached) = cache.get(url, now) {
        return Ok(cached);
    }
    if cache.cooling(&target.host, now) {
        return Ok(None);
    }
    let api_base = api_base(&target);
    match fetch_with(client, &api_base, &target, token.as_deref()).await {
        Ok(preview) => {
            let ttl = if preview.is_some() {
                PREVIEW_TTL
            } else {
                MISS_TTL
            };
            cache.store(url, preview.clone(), ttl, now);
            Ok(preview)
        }
        Err(FetchFailure::RateLimited { retry_after }) => {
            let cooldown = retry_after.unwrap_or(DEFAULT_COOLDOWN);
            cache.cool_down(&target.host, cooldown, now);
            cache.store(url, None, MISS_TTL.max(cooldown), now);
            tracing::debug!(host = %target.host, "code preview rate limited");
            Ok(None)
        }
        Err(FetchFailure::Status(status)) => {
            cache.store(url, None, MISS_TTL, now);
            tracing::debug!(status, host = %target.host, "code preview request failed");
            Ok(None)
        }
        Err(FetchFailure::Network(err)) => {
            cache.store(url, None, MISS_TTL, now);
            tracing::warn!(error = %err, "code preview request failed");
            Ok(None)
        }
    }
}

/// The HTTP client of the API requests, with the device proxy.
fn api_client(ctx: &CoreCtx) -> Option<&'static Client> {
    CLIENT
        .get(ctx.config().proxy.as_deref())
        .map_err(|err| {
            tracing::warn!(error = %err, "code preview client unavailable");
        })
        .ok()
}

/// The token stored for `host` of `user_id`, if any.
async fn read_token(
    ctx: &CoreCtx,
    user_id: &str,
    host: &str,
) -> Result<Option<String>, ExtrasError> {
    let secrets = std::sync::Arc::clone(ctx.secrets());
    let user_id = user_id.to_owned();
    let host = host.to_owned();
    features::blocking(move || {
        let key = token_key(&user_id, &host);
        match secrets.get(&key) {
            Ok(token) => Ok(token.filter(|token| !token.is_empty())),
            Err(err) => {
                tracing::warn!(error = %err, "code preview token unreadable");
                Ok(None)
            }
        }
    })
    .await
}

/// The keyring entries of the tokens `user_id` may have stored: those of the built-in hosts, and
/// of the hosts of `store` when it could be opened.
pub(super) fn token_keys(store: Option<&ExtrasStore>, user_id: &str) -> Vec<String> {
    let added = store
        .and_then(|store| store.code_preview_hosts().ok())
        .unwrap_or_default();
    BUILTIN_HOSTS
        .iter()
        .map(|(host, _)| token_key(user_id, host))
        .chain(added.iter().map(|host| token_key(user_id, host)))
        .collect()
}

/// The keyring entry of the token of `host` for `user_id`.
fn token_key(user_id: &str, host: &str) -> String {
    format!("{user_id}/code-preview-token-{}", host.replace(':', "_"))
}

/// The API base URL of a target: GitHub's public API, or the host's GitLab API v4.
fn api_base(target: &Target) -> String {
    match target.platform {
        CodePlatform::GitHub => "https://api.github.com".to_owned(),
        CodePlatform::GitLab => format!("https://{}/api/v4", target.host),
    }
}

/// Parses a message link into a code target. `custom_hosts` are the user-added GitLab hosts.
fn parse_target(raw: &str, custom_hosts: &[String]) -> Option<Target> {
    let parsed = Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host_name = parsed.host_str()?.to_ascii_lowercase();
    let host = match parsed.port() {
        Some(port) => format!("{host_name}:{port}"),
        None => host_name.clone(),
    };
    let host = if host_name == "www.github.com" {
        "github.com".to_owned()
    } else if host_name == "www.gitlab.com" {
        "gitlab.com".to_owned()
    } else {
        host
    };
    let platform = if host == "github.com" {
        CodePlatform::GitHub
    } else if host == "gitlab.com" || custom_hosts.iter().any(|custom| custom == &host) {
        CodePlatform::GitLab
    } else {
        return None;
    };
    let segments: Vec<&str> = parsed
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.len() < 2 {
        return None;
    }
    if platform == CodePlatform::GitHub {
        let owner = segments[0];
        let repo = segments[1].strip_suffix(".git").unwrap_or(segments[1]);
        let repo = format!("{owner}/{repo}");
        let kind = match segments.get(2).copied() {
            None => TargetKind::Repo,
            Some("issues") => TargetKind::Issue(segments.get(3)?.parse().ok()?),
            Some("pull") => TargetKind::PullRequest(segments.get(3)?.parse().ok()?),
            Some("commit") => TargetKind::Commit((*segments.get(3)?).to_owned()),
            Some(_) => return None,
        };
        return Some(Target {
            platform,
            host,
            url: raw.to_owned(),
            repo,
            kind,
        });
    }
    let dash = segments.iter().position(|segment| *segment == "-");
    if let Some(dash) = dash {
        if dash < 2 {
            return None;
        }
        let repo = segments[..dash].join("/");
        let kind = match *segments.get(dash + 1)? {
            "issues" => TargetKind::Issue(segments.get(dash + 2)?.parse().ok()?),
            "merge_requests" => TargetKind::PullRequest(segments.get(dash + 2)?.parse().ok()?),
            "commit" => TargetKind::Commit((*segments.get(dash + 2)?).to_owned()),
            _ => return None,
        };
        return Some(Target {
            platform,
            host,
            url: raw.to_owned(),
            repo,
            kind,
        });
    }
    let repo = segments.join("/");
    Some(Target {
        platform,
        host,
        url: raw.to_owned(),
        repo,
        kind: TargetKind::Repo,
    })
}

/// Percent-encodes one path segment (unreserved characters stay).
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The API path of `target` under the base URL (without the base).
fn api_path(target: &Target) -> String {
    let repo_segments: Vec<String> = target.repo.split('/').map(encode_segment).collect();
    match target.platform {
        CodePlatform::GitHub => {
            let repo = repo_segments.join("/");
            match &target.kind {
                TargetKind::Repo => format!("/repos/{repo}"),
                TargetKind::Issue(number) => format!("/repos/{repo}/issues/{number}"),
                TargetKind::PullRequest(number) => format!("/repos/{repo}/pulls/{number}"),
                TargetKind::Commit(sha) => format!("/repos/{repo}/commits/{}", encode_segment(sha)),
            }
        }
        CodePlatform::GitLab => {
            let project = repo_segments.join("%2F");
            match &target.kind {
                TargetKind::Repo => format!("/projects/{project}"),
                TargetKind::Issue(number) => format!("/projects/{project}/issues/{number}"),
                TargetKind::PullRequest(number) => {
                    format!("/projects/{project}/merge_requests/{number}")
                }
                TargetKind::Commit(sha) => {
                    format!(
                        "/projects/{project}/repository/commits/{}",
                        encode_segment(sha)
                    )
                }
            }
        }
    }
}

/// Fetches the preview of `target` from `api_base` with `client`.
async fn fetch_with(
    client: &Client,
    api_base: &str,
    target: &Target,
    token: Option<&str>,
) -> Result<Option<CodePreview>, FetchFailure> {
    let url = format!("{api_base}{}", api_path(target));
    let url = Url::parse(&url).map_err(|err| FetchFailure::Network(err.to_string()))?;
    let mut request = client.get(url);
    if target.platform == CodePlatform::GitHub {
        request = request
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
    }
    if let Some(token) = token {
        request = match target.platform {
            CodePlatform::GitHub => request.header(AUTHORIZATION, format!("Bearer {token}")),
            CodePlatform::GitLab => request.header("PRIVATE-TOKEN", token),
        };
    }
    let response = request
        .send()
        .await
        .map_err(|err| FetchFailure::Network(err.without_url().to_string()))?;
    let status = response.status();
    if !status.is_success() {
        if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
            return Err(FetchFailure::RateLimited {
                retry_after: retry_after(response.headers()),
            });
        }
        return Err(FetchFailure::Status(status.as_u16()));
    }
    let bytes = read_limited(response).await?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|err| FetchFailure::Network(err.to_string()))?;
    Ok(parse_preview(target, &value))
}

/// Reads at most [`MAX_JSON_BYTES`] of a response body.
async fn read_limited(response: reqwest::Response) -> Result<Vec<u8>, FetchFailure> {
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|err| FetchFailure::Network(err.without_url().to_string()))?;
        if bytes.len() + chunk.len() > MAX_JSON_BYTES {
            return Err(FetchFailure::Network("answer too large".to_owned()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The cooldown to apply from the rate-limit headers of `headers`, if any.
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    if let Some(value) = headers
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        && let Ok(seconds) = value.trim().parse::<u64>()
    {
        return Some(Duration::from_secs(seconds));
    }
    let reset = headers
        .get("x-ratelimit-reset")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(Duration::from_secs(reset.saturating_sub(now).max(1)))
}

/// Converts the API answer into a preview, `None` when the answer lacks what the card needs.
fn parse_preview(target: &Target, value: &Value) -> Option<CodePreview> {
    match target.platform {
        CodePlatform::GitHub => parse_github(target, value),
        CodePlatform::GitLab => parse_gitlab(target, value),
    }
}

fn parse_github(target: &Target, value: &Value) -> Option<CodePreview> {
    let repo = string(value, "full_name").unwrap_or_else(|| target.repo.clone());
    match &target.kind {
        TargetKind::Repo => Some(CodePreview::Repo(RepoPreview {
            platform: target.platform,
            url: target.url.clone(),
            name: repo,
            description: optional_string(value, "description"),
            stars: number(value, "stargazers_count").unwrap_or(0),
            language: optional_string(value, "language"),
        })),
        TargetKind::Issue(number) => {
            let issue = issue_preview(value, target, repo, *number, false)?;
            Some(CodePreview::Issue(issue))
        }
        TargetKind::PullRequest(number) => {
            let mut issue = issue_preview(value, target, repo, *number, false)?;
            if value.get("merged").and_then(Value::as_bool) == Some(true)
                || value.get("merged_at").is_some_and(|v| !v.is_null())
            {
                issue.state = CodeState::Merged;
            }
            Some(CodePreview::PullRequest(issue))
        }
        TargetKind::Commit(sha) => Some(CodePreview::Commit(commit_preview(
            value, target, repo, sha,
        ))),
    }
}

fn parse_gitlab(target: &Target, value: &Value) -> Option<CodePreview> {
    let repo = string(value, "path_with_namespace").unwrap_or_else(|| target.repo.clone());
    match &target.kind {
        TargetKind::Repo => Some(CodePreview::Repo(RepoPreview {
            platform: target.platform,
            url: target.url.clone(),
            name: repo,
            description: optional_string(value, "description"),
            stars: number(value, "star_count").unwrap_or(0),
            language: optional_string(value, "language"),
        })),
        TargetKind::Issue(number) => {
            let issue = issue_preview(value, target, repo, *number, true)?;
            Some(CodePreview::Issue(issue))
        }
        TargetKind::PullRequest(number) => {
            let issue = issue_preview(value, target, repo, *number, true)?;
            Some(CodePreview::PullRequest(issue))
        }
        TargetKind::Commit(sha) => Some(CodePreview::Commit(commit_preview(
            value, target, repo, sha,
        ))),
    }
}

fn issue_preview(
    value: &Value,
    target: &Target,
    repo: String,
    link_number: u64,
    gitlab: bool,
) -> Option<IssuePreview> {
    let title = string(value, "title")?;
    let state = code_state(value, gitlab);
    let author = if gitlab {
        string(value, "author_name")
            .or_else(|| value.get("author").and_then(|a| string(a, "username")))
            .unwrap_or_default()
    } else {
        value
            .get("user")
            .and_then(|user| string(user, "login"))
            .unwrap_or_default()
    };
    let labels = value
        .get("labels")
        .and_then(Value::as_array)
        .map(|labels| {
            labels
                .iter()
                .filter_map(|label| match label {
                    Value::String(name) => Some(name.clone()),
                    _ => string(label, "name"),
                })
                .collect()
        })
        .unwrap_or_default();
    let api_number = number(value, "number")
        .or_else(|| number(value, "iid"))
        .unwrap_or(link_number);
    Some(IssuePreview {
        platform: target.platform,
        url: target.url.clone(),
        repo,
        number: api_number,
        title,
        state,
        author,
        labels,
    })
}

fn code_state(value: &Value, gitlab: bool) -> CodeState {
    let state = string(value, "state").unwrap_or_default();
    if gitlab {
        match state.as_str() {
            "merged" => CodeState::Merged,
            "closed" => CodeState::Closed,
            _ => CodeState::Open,
        }
    } else if value.get("merged").and_then(Value::as_bool) == Some(true)
        || value.get("merged_at").is_some_and(|v| !v.is_null())
    {
        CodeState::Merged
    } else if state == "closed" {
        CodeState::Closed
    } else {
        CodeState::Open
    }
}

fn commit_preview(
    value: &Value,
    target: &Target,
    repo: String,
    fallback_sha: &str,
) -> CommitPreview {
    let gitlab = target.platform == CodePlatform::GitLab;
    let title = if gitlab {
        string(value, "title")
            .or_else(|| string(value, "message").and_then(|m| first_line(&m)))
            .unwrap_or_default()
    } else {
        value
            .get("commit")
            .and_then(|commit| string(commit, "message"))
            .and_then(|message| first_line(&message))
            .or_else(|| string(value, "title"))
            .unwrap_or_default()
    };
    let author = if gitlab {
        string(value, "author_name")
            .or_else(|| value.get("author").and_then(|a| string(a, "username")))
            .unwrap_or_default()
    } else {
        value
            .get("commit")
            .and_then(|commit| commit.get("author"))
            .and_then(|author| string(author, "name"))
            .or_else(|| string(value, "author_name"))
            .unwrap_or_default()
    };
    let sha = string(value, "short_id")
        .or_else(|| string(value, "sha"))
        .or_else(|| string(value, "id"))
        .unwrap_or_else(|| fallback_sha.to_owned());
    let sha: String = sha.chars().take(7).collect();
    CommitPreview {
        platform: target.platform,
        url: target.url.clone(),
        repo,
        sha,
        title,
        author,
    }
}

fn first_line(message: &str) -> Option<String> {
    message
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
}

fn string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn optional_string(value: &Value, key: &str) -> Option<String> {
    string(value, key)
}

fn number(value: &Value, key: &str) -> Option<u64> {
    value.get(key)?.as_u64()
}

/// Handles `ExtrasCmd::GetCodePreviewSettings`: answers with the hosts and whether each has a
/// token stored.
pub(super) async fn get_settings(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.code_previews_order.lock().await;
    let result = for_account(state, ctx, |store, secrets, user_id| {
        settings(store, secrets, user_id)
    })
    .await;
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::AddCodePreviewHost`: adds a custom GitLab host.
pub(super) async fn add_host(
    state: &Arc<StoreState>,
    request: RequestId,
    host: String,
    ctx: &CoreCtx,
) {
    let _order = state.code_previews_order.lock().await;
    let result = match normalize_host(&host) {
        Some(host) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                let mut hosts = store.code_preview_hosts()?;
                if BUILTIN_HOSTS.iter().any(|(built_in, _)| *built_in == host) {
                    return Err(ExtrasError::InvalidCodeHost("the host is built in"));
                }
                if hosts.contains(&host) {
                    return Err(ExtrasError::InvalidCodeHost(
                        "the host is already in the list",
                    ));
                }
                hosts.push(host);
                store.set_code_preview_hosts(&hosts)?;
                settings(store, secrets, user_id)
            })
            .await
        }
        None => Err(ExtrasError::InvalidCodeHost("the host name is not usable")),
    };
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::RemoveCodePreviewHost`: removes a custom GitLab host and its token.
pub(super) async fn remove_host(
    state: &Arc<StoreState>,
    request: RequestId,
    host: String,
    ctx: &CoreCtx,
) {
    let _order = state.code_previews_order.lock().await;
    let result = match normalize_host(&host) {
        Some(host) => {
            if BUILTIN_HOSTS.iter().any(|(built_in, _)| *built_in == host) {
                Err(ExtrasError::InvalidCodeHost(
                    "a built-in host cannot be removed",
                ))
            } else {
                for_account(state, ctx, move |store, secrets, user_id| {
                    let mut hosts = store.code_preview_hosts()?;
                    let before = hosts.len();
                    hosts.retain(|existing| *existing != host);
                    if hosts.len() == before {
                        return Err(ExtrasError::CodeHostNotFound);
                    }
                    store.set_code_preview_hosts(&hosts)?;
                    let _ = secrets.delete(&token_key(user_id, &host));
                    settings(store, secrets, user_id)
                })
                .await
            }
        }
        None => Err(ExtrasError::InvalidCodeHost("the host name is not usable")),
    };
    answer_settings(request, result, ctx);
}

/// Handles `ExtrasCmd::SetCodePreviewToken`: stores or deletes the token of a host.
pub(super) async fn set_token(
    state: &Arc<StoreState>,
    request: RequestId,
    host: String,
    token: Option<Secret>,
    ctx: &CoreCtx,
) {
    let _order = state.code_previews_order.lock().await;
    let token = token
        .map(|token| token.0.trim().to_owned())
        .filter(|token| !token.is_empty());
    let result = match normalize_host(&host) {
        Some(host) => {
            for_account(state, ctx, move |store, secrets, user_id| {
                let hosts = store.code_preview_hosts()?;
                let known = BUILTIN_HOSTS.iter().any(|(built_in, _)| *built_in == host)
                    || hosts.contains(&host);
                if !known {
                    return Err(ExtrasError::CodeHostNotFound);
                }
                let key = token_key(user_id, &host);
                match &token {
                    Some(token) => secrets.set(&key, token).map_err(keyring_error)?,
                    None => secrets.delete(&key).map_err(keyring_error)?,
                }
                settings(store, secrets, user_id)
            })
            .await
        }
        None => Err(ExtrasError::InvalidCodeHost("the host name is not usable")),
    };
    answer_settings(request, result, ctx);
}

/// Runs `f` on a blocking thread with the store and keyring of the logged-in account.
async fn for_account<T, F>(state: &Arc<StoreState>, ctx: &CoreCtx, f: F) -> Result<T, ExtrasError>
where
    F: FnOnce(&ExtrasStore, &dyn crate::ports::SecretStore, &str) -> Result<T, ExtrasError>
        + Send
        + 'static,
    T: Send + 'static,
{
    let owner = features::logged_in_user(ctx).ok_or(ExtrasError::NoAccount)?;
    let store = features::open_for(state, owner.clone(), ctx).await?;
    let secrets = std::sync::Arc::clone(ctx.secrets());
    let user_id = owner.clone();
    let value = features::blocking(move || f(&store, secrets.as_ref(), &user_id)).await?;
    if features::logged_in_user(ctx).as_deref() != Some(owner.as_str()) {
        return Err(ExtrasError::NoAccount);
    }
    Ok(value)
}

/// The settings of the account: built-in hosts then the user-added ones, each with whether a
/// token is stored.
fn settings(
    store: &ExtrasStore,
    secrets: &dyn crate::ports::SecretStore,
    user_id: &str,
) -> Result<Vec<CodeHost>, ExtrasError> {
    let mut hosts: Vec<CodeHost> = BUILTIN_HOSTS
        .iter()
        .map(|(host, _)| CodeHost {
            host: (*host).to_owned(),
            built_in: true,
            has_token: false,
        })
        .collect();
    for host in store.code_preview_hosts()? {
        if BUILTIN_HOSTS.iter().any(|(built_in, _)| *built_in == host)
            || hosts.iter().any(|existing| existing.host == host)
        {
            continue;
        }
        hosts.push(CodeHost {
            host,
            built_in: false,
            has_token: false,
        });
    }
    for host in &mut hosts {
        host.has_token = secrets
            .get(&token_key(user_id, &host.host))
            .map_err(keyring_error)?
            .is_some_and(|token| !token.is_empty());
    }
    Ok(hosts)
}

/// Normalizes a user-typed host: trim, drop an `https://` scheme and trailing slash, lowercase.
/// Only a host name (with optional port) is accepted.
fn normalize_host(raw: &str) -> Option<String> {
    let text = raw.trim();
    let text = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
        .unwrap_or(text);
    let text = text.trim_end_matches('/').to_ascii_lowercase();
    if text.is_empty() || text.len() > 253 {
        return None;
    }
    let (name, port) = match text.rsplit_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (text.as_str(), None),
    };
    if name.is_empty() || name.starts_with('.') || name.ends_with('.') {
        return None;
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    {
        return None;
    }
    if let Some(port) = port
        && (port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    Some(text)
}

/// Emits the answer to a settings command, or the error the UI can show.
fn answer_settings(request: RequestId, result: Result<Vec<CodeHost>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(hosts) => ctx.emit(Event::Extras(ExtrasEvt::CodePreviewSettings {
            request,
            hosts,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(raw: &str) -> Option<Target> {
        parse_target(raw, &["gitlab.example.org".to_owned()])
    }

    #[test]
    fn parses_github_links() {
        assert_eq!(
            target("https://github.com/rust-lang/rust").unwrap().kind,
            TargetKind::Repo
        );
        assert_eq!(
            target("https://github.com/rust-lang/rust/issues/42")
                .unwrap()
                .kind,
            TargetKind::Issue(42)
        );
        assert_eq!(
            target("https://github.com/rust-lang/rust/pull/7")
                .unwrap()
                .kind,
            TargetKind::PullRequest(7)
        );
        assert_eq!(
            target("https://github.com/rust-lang/rust/commit/abc1234")
                .unwrap()
                .kind,
            TargetKind::Commit("abc1234".to_owned())
        );
        assert_eq!(
            target("https://github.com/rust-lang/rust/tree/master").map(|t| t.kind),
            None
        );
    }

    #[test]
    fn parses_gitlab_and_custom_host_links() {
        let issue = target("https://gitlab.com/group/sub/project/-/issues/12").unwrap();
        assert_eq!(issue.platform, CodePlatform::GitLab);
        assert_eq!(issue.repo, "group/sub/project");
        assert_eq!(issue.kind, TargetKind::Issue(12));
        let mr = target("https://gitlab.example.org/group/project/-/merge_requests/3").unwrap();
        assert_eq!(mr.host, "gitlab.example.org");
        assert_eq!(mr.kind, TargetKind::PullRequest(3));
        assert_eq!(
            target("https://gitlab.example.org/group/project/-/commit/deadbeef")
                .unwrap()
                .kind,
            TargetKind::Commit("deadbeef".to_owned())
        );
        assert!(target("https://unknown.example.org/group/project").is_none());
    }

    #[test]
    fn rejects_lookalike_hosts() {
        for url in [
            "https://github.com.evil.example/a/b",
            "https://evilgithub.com/a/b",
            "https://gitlab.com.evil.example/a/b",
            "https://evilgitlab.com/a/b",
            "https://github.com@evil.example/a/b",
            "https://evil.example/github.com/a/b",
            "https://gitlab.example.org.evil.test/group/project",
            "https://evil.gitlab.example.org/group/project",
            "https://notgithub.com/a/b",
            "http://github.com.evil.example/a/b",
        ] {
            assert!(target(url).is_none(), "{url} was accepted as a code link");
        }
        assert!(target("https://www.github.com/rust-lang/rust").is_some());
        assert!(target("https://GitHub.com/rust-lang/rust").is_some());
    }

    #[test]
    fn cache_coalesces_url_locks_and_limits_host_concurrency() {
        let cache = Cache::default();
        let first = cache.url_lock("https://github.com/a/b");
        let same = cache.url_lock("https://github.com/a/b");
        assert!(Arc::ptr_eq(&first, &same));
        let other = cache.url_lock("https://github.com/c/d");
        assert!(!Arc::ptr_eq(&first, &other));
        let limit = cache.host_limit("github.com");
        assert_eq!(limit.available_permits(), MAX_FETCHES_PER_HOST);
        let p1 = limit.clone().try_acquire_owned().unwrap();
        let p2 = limit.clone().try_acquire_owned().unwrap();
        assert!(limit.clone().try_acquire_owned().is_err());
        drop(p1);
        assert!(limit.clone().try_acquire_owned().is_ok());
        drop(p2);
    }

    #[tokio::test]
    async fn concurrent_host_add_and_remove_are_serialized() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use tokio::sync::broadcast;

        use crate::api::extras::ExtrasCmd;
        use crate::ctx::AreaHandler;
        use crate::extras::ExtrasHandler;
        use crate::test_util::{self, await_event};

        let server = MatrixMockServer::new().await;
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(server.client_builder().build().await));
        let handler = ExtrasHandler::default();
        let first = RequestId::next();
        let second = RequestId::next();
        tokio::join!(
            handler.handle(
                ExtrasCmd::AddCodePreviewHost {
                    request: first,
                    host: "one.example.org".to_owned(),
                },
                &ctx,
            ),
            handler.handle(
                ExtrasCmd::AddCodePreviewHost {
                    request: second,
                    host: "two.example.org".to_owned(),
                },
                &ctx,
            ),
        );
        let remove = RequestId::next();
        let third = RequestId::next();
        tokio::join!(
            handler.handle(
                ExtrasCmd::RemoveCodePreviewHost {
                    request: remove,
                    host: "one.example.org".to_owned(),
                },
                &ctx,
            ),
            handler.handle(
                ExtrasCmd::AddCodePreviewHost {
                    request: third,
                    host: "three.example.org".to_owned(),
                },
                &ctx,
            ),
        );
        let get = RequestId::next();
        handler
            .handle(ExtrasCmd::GetCodePreviewSettings { request: get }, &ctx)
            .await;
        let answer = await_event(&mut rx, Duration::from_secs(5), move |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::CodePreviewSettings { request, .. }) if *request == get
            )
        })
        .await;
        let Some(Event::Extras(ExtrasEvt::CodePreviewSettings { hosts, .. })) = answer else {
            panic!("no settings answer: {answer:?}");
        };
        let custom: Vec<&str> = hosts
            .iter()
            .filter(|host| !host.built_in)
            .map(|host| host.host.as_str())
            .collect();
        assert_eq!(custom, ["two.example.org", "three.example.org"]);
    }

    #[test]
    fn api_paths_encode_gitlab_projects() {
        let issue = target("https://gitlab.com/group/sub/project/-/issues/12").unwrap();
        assert_eq!(
            api_path(&issue),
            "/projects/group%2Fsub%2Fproject/issues/12"
        );
        let repo = target("https://github.com/rust-lang/rust").unwrap();
        assert_eq!(api_path(&repo), "/repos/rust-lang/rust");
    }

    #[test]
    fn parses_github_previews() {
        let issue = target("https://github.com/rust-lang/rust/issues/42").unwrap();
        let value = serde_json::json!({
            "number": 42,
            "title": "A bug",
            "state": "open",
            "user": {"login": "alice"},
            "labels": [{"name": "bug"}]
        });
        let Some(CodePreview::Issue(preview)) = parse_github(&issue, &value) else {
            panic!("expected an issue preview");
        };
        assert_eq!(preview.title, "A bug");
        assert_eq!(preview.state, CodeState::Open);
        assert_eq!(preview.author, "alice");
        assert_eq!(preview.labels, vec!["bug"]);
        let repo = target("https://github.com/rust-lang/rust").unwrap();
        let value = serde_json::json!({
            "full_name": "rust-lang/rust",
            "description": "A compiler",
            "stargazers_count": 100000,
            "language": "Rust"
        });
        let Some(CodePreview::Repo(preview)) = parse_github(&repo, &value) else {
            panic!("expected a repo preview");
        };
        assert_eq!(preview.stars, 100000);
        assert_eq!(preview.language.as_deref(), Some("Rust"));
    }

    #[test]
    fn parses_gitlab_previews() {
        let mr = target("https://gitlab.com/group/sub/project/-/merge_requests/3").unwrap();
        let value = serde_json::json!({
            "iid": 3,
            "title": "Improve it",
            "state": "merged",
            "author": {"username": "bob"},
            "labels": ["enhancement"]
        });
        let Some(CodePreview::PullRequest(preview)) = parse_gitlab(&mr, &value) else {
            panic!("expected an MR preview");
        };
        assert_eq!(preview.number, 3);
        assert_eq!(preview.state, CodeState::Merged);
        assert_eq!(preview.author, "bob");
        let commit = target("https://gitlab.com/group/project/-/commit/abc").unwrap();
        let value = serde_json::json!({
            "title": "Fix the thing",
            "author_name": "Bob",
            "short_id": "abc1234"
        });
        let Some(CodePreview::Commit(preview)) = parse_gitlab(&commit, &value) else {
            panic!("expected a commit preview");
        };
        assert_eq!(preview.title, "Fix the thing");
        assert_eq!(preview.author, "Bob");
        assert_eq!(preview.sha, "abc1234");
    }

    #[test]
    fn host_normalization() {
        assert_eq!(
            normalize_host(" https://GitLab.Example.org/ ").as_deref(),
            Some("gitlab.example.org")
        );
        assert_eq!(
            normalize_host("gitlab.example.org:8443").as_deref(),
            Some("gitlab.example.org:8443")
        );
        assert_eq!(normalize_host("bad host"), None);
        assert_eq!(normalize_host("https://example.org/path"), None);
    }

    #[tokio::test]
    async fn github_api_fetches_a_repository_card() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/repos/rust-lang/rust"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "full_name": "rust-lang/rust",
                    "description": "A compiler",
                    "stargazers_count": 100000,
                    "language": "Rust"
                })),
            )
            .mount(&server)
            .await;
        let target = target("https://github.com/rust-lang/rust").unwrap();
        let client = reqwest::Client::new();
        let preview = fetch_with(&client, &server.uri(), &target, None)
            .await
            .unwrap();
        let Some(CodePreview::Repo(repo)) = preview else {
            panic!("expected a repo preview");
        };
        assert_eq!(repo.name, "rust-lang/rust");
        assert_eq!(repo.stars, 100000);
        assert_eq!(repo.url, "https://github.com/rust-lang/rust");
    }

    #[tokio::test]
    async fn rate_limit_answers_rate_limited_with_retry_after() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(wiremock::ResponseTemplate::new(429).insert_header("Retry-After", "120"))
            .mount(&server)
            .await;
        let target = target("https://github.com/rust-lang/rust/issues/42").unwrap();
        let client = reqwest::Client::new();
        let result = fetch_with(&client, &server.uri(), &target, None).await;
        assert!(matches!(
            result,
            Err(FetchFailure::RateLimited {
                retry_after: Some(duration)
            }) if duration == Duration::from_secs(120)
        ));
    }

    #[test]
    fn cache_keeps_until_expiry_and_cools_down_hosts() {
        let cache = Cache::default();
        let now = Instant::now();
        cache.store("u", None, Duration::from_secs(10), now);
        assert_eq!(cache.get("u", now), Some(None));
        assert_eq!(cache.get("u", now + Duration::from_secs(11)), None);
        assert!(!cache.cooling("h", now));
        cache.cool_down("h", Duration::from_secs(30), now);
        assert!(cache.cooling("h", now + Duration::from_secs(1)));
        assert!(!cache.cooling("h", now + Duration::from_secs(31)));
    }
}

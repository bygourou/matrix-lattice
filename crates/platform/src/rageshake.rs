//! Bug reports: the recent log files and a description, uploaded to a rageshake server in the
//! format Element uses (`POST /api/submit`, multipart). There is no default server: the endpoint
//! comes from the user's settings. Nothing here logs the description, the logs, the endpoint or
//! the user ids.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use lattice_core::api::settings::check_proxy_url;

/// Total log bytes sent in one report. The newest lines are kept when the logs are larger.
pub const MAX_LOG_BYTES: u64 = 20 * 1024 * 1024;

/// Whole-request timeout for an upload.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// One log file as sent to the server. Its name is the sent name (`logs-0000.log`), never the path.
pub struct LogFile {
    /// The name sent to the server.
    pub name: String,
    /// The bytes sent: the whole file, or its tail when the budget was spent on it.
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for LogFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogFile")
            .field("name", &self.name)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// What the user wrote about the problem, with the metadata sent along.
pub struct Report {
    /// The user's description of the problem. Never printed by `Debug`.
    pub description: String,
    /// The Matrix user id, when signed in.
    pub user_id: Option<String>,
    /// The Matrix device id, when signed in.
    pub device_id: Option<String>,
    /// Labels for the server side (one form field each).
    pub labels: Vec<String>,
    /// Whether the log files are attached.
    pub send_logs: bool,
}

impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Report")
            .field(
                "description",
                &format_args!("{} bytes", self.description.len()),
            )
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("labels", &self.labels)
            .field("send_logs", &self.send_logs)
            .finish()
    }
}

/// Errors of a bug report. The messages never carry the endpoint, the description or the logs.
#[derive(Debug, thiserror::Error)]
pub enum RageshakeError {
    /// The endpoint is not a URL, or is plain `http` to a host that is not loopback.
    #[error("the bug report server must be an https URL (http only for localhost)")]
    InvalidEndpoint,
    /// The log files could not be read.
    #[error("cannot read the log files: {0}")]
    Io(#[from] std::io::Error),
    /// The request failed before an answer (connection, timeout, bad proxy…).
    #[error("the bug report could not be sent: {0}")]
    Http(String),
    /// The server answered with a non-2xx status.
    #[error("the bug report server answered {0}")]
    Status(u16),
}

/// Checks the endpoint: `https`, or `http` only when the host is `localhost` or a loopback IP.
pub fn check_endpoint(url: &str) -> Result<url::Url, RageshakeError> {
    let parsed = url::Url::parse(url).map_err(|_| RageshakeError::InvalidEndpoint)?;
    match parsed.scheme() {
        "https" => Ok(parsed),
        "http" if is_loopback(&parsed) => Ok(parsed),
        _ => Err(RageshakeError::InvalidEndpoint),
    }
}

/// True when the host is `localhost` or a loopback IP address.
fn is_loopback(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Collects the newest Lattice log files of `log_dir`, newest first, within `max_bytes` in total.
/// Only regular files named `<APP_ID>.*.log` are read (no symlinks, no directories). The file that
/// crosses the budget keeps only its last bytes, the newest lines, and nothing older is read after
/// it. A missing directory gives an empty list.
pub fn collect_logs(log_dir: &Path, max_bytes: u64) -> Result<Vec<LogFile>, RageshakeError> {
    let entries = match fs::read_dir(log_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let prefix = format!("{}.", brand::APP_ID);
    let mut found: Vec<(String, PathBuf, u64)> = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !(name.starts_with(&prefix) && name.ends_with(".log")) {
            continue;
        }
        let path = entry.path();
        // `symlink_metadata` does not follow links: a link to a log is skipped.
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_file() {
            found.push((name, path, metadata.len()));
        }
    }
    // The date is in the name, so the descending name order is the newest first.
    found.sort_by(|a, b| b.0.cmp(&a.0));

    let mut logs = Vec::new();
    let mut remaining = max_bytes;
    for (_, path, len) in found {
        if remaining == 0 {
            break;
        }
        let take = len.min(remaining);
        let bytes = read_tail(&path, len, take)?;
        remaining = remaining.saturating_sub(bytes.len() as u64);
        logs.push(LogFile {
            name: format!("logs-{:04}.log", logs.len()),
            bytes,
        });
    }
    Ok(logs)
}

/// The last `take` bytes of a file of `len` bytes (the whole file when `take == len`).
fn read_tail(path: &Path, len: u64, take: u64) -> Result<Vec<u8>, std::io::Error> {
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(len.saturating_sub(take)))?;
    let mut bytes = Vec::new();
    file.take(take).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The user agent sent with the report, also the `user_agent` field.
fn user_agent() -> String {
    format!(
        "{}/{} ({}; {})",
        brand::APP_NAME,
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// The HTTP client for a report: [`TIMEOUT`], no redirects (the report must not be forwarded to
/// another place), and the device proxy. `None` or a blank value keeps reqwest's defaults. A
/// proxy that is not `http` or `https` is logged and ignored: the warning never shows the URL.
pub fn client(proxy: Option<&str>) -> Result<reqwest::Client, RageshakeError> {
    let builder = reqwest::Client::builder()
        .user_agent(user_agent())
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    with_proxy(builder, proxy)
        .build()
        .map_err(|err| RageshakeError::Http(err.without_url().to_string()))
}

/// Gives `builder` the device proxy, the same rule as the other HTTP clients of Lattice.
fn with_proxy(builder: reqwest::ClientBuilder, proxy: Option<&str>) -> reqwest::ClientBuilder {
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

/// Parses a proxy setting: the shared rule, then the parser reqwest uses. The errors never carry
/// the URL.
fn check_proxy(url: &str) -> Result<reqwest::Proxy, lattice_core::api::settings::ProxyError> {
    check_proxy_url(url)?;
    reqwest::Proxy::all(url).map_err(|_| lattice_core::api::settings::ProxyError::Invalid)
}

/// The text fields of the report, in the order the server expects.
pub fn form_fields(report: &Report) -> Vec<(&'static str, String)> {
    let mut fields = vec![
        ("text", report.description.clone()),
        ("app", brand::APP_NAME.to_lowercase()),
        ("version", env!("CARGO_PKG_VERSION").to_owned()),
        ("user_agent", user_agent()),
        ("os", std::env::consts::OS.to_owned()),
        ("arch", std::env::consts::ARCH.to_owned()),
    ];
    if let Some(user_id) = &report.user_id {
        fields.push(("user_id", user_id.clone()));
    }
    if let Some(device_id) = &report.device_id {
        fields.push(("device_id", device_id.clone()));
    }
    fields.extend(report.labels.iter().map(|label| ("label", label.clone())));
    fields
}

/// Uploads the report to `endpoint` as multipart. The logs are attached only when
/// `report.send_logs` is set. Returns the `report_url` of the answer when the server gives one.
pub async fn submit(
    client: &reqwest::Client,
    endpoint: &url::Url,
    report: &Report,
    logs: Vec<LogFile>,
) -> Result<Option<String>, RageshakeError> {
    let mut form = reqwest::multipart::Form::new();
    for (name, value) in form_fields(report) {
        form = form.text(name, value);
    }
    if report.send_logs {
        for log in logs {
            let part = reqwest::multipart::Part::bytes(log.bytes)
                .file_name(log.name)
                .mime_str("text/plain")
                .map_err(|err| RageshakeError::Http(err.without_url().to_string()))?;
            form = form.part("log", part);
        }
    }
    let response = client
        .post(endpoint.clone())
        .multipart(form)
        .send()
        .await
        .map_err(|err| {
            tracing::warn!(timeout = err.is_timeout(), "bug report upload failed");
            RageshakeError::Http(err.without_url().to_string())
        })?;
    let status = response.status();
    if !status.is_success() {
        tracing::warn!(status = status.as_u16(), "bug report refused by the server");
        return Err(RageshakeError::Status(status.as_u16()));
    }
    // The report is already received: an unreadable answer must not look like a failed upload.
    let answer = response.json::<serde_json::Value>().await.ok();
    Ok(answer
        .as_ref()
        .and_then(|value| value.get("report_url"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    fn dated_log(date: &str) -> String {
        format!("{}.{date}.log", brand::APP_ID)
    }

    #[test]
    fn check_endpoint_accepts_https() {
        let url = check_endpoint("https://bugs.example.org/api/submit").unwrap();
        assert_eq!(url.host_str(), Some("bugs.example.org"));
    }

    #[test]
    fn check_endpoint_accepts_loopback_http() {
        assert!(check_endpoint("http://127.0.0.1:8080/api/submit").is_ok());
        assert!(check_endpoint("http://localhost:8080/api/submit").is_ok());
        assert!(check_endpoint("http://[::1]:8080/api/submit").is_ok());
    }

    #[test]
    fn check_endpoint_rejects_remote_http() {
        assert!(matches!(
            check_endpoint("http://bugs.example.org/api/submit"),
            Err(RageshakeError::InvalidEndpoint)
        ));
        assert!(matches!(
            check_endpoint("http://10.0.0.5/api/submit"),
            Err(RageshakeError::InvalidEndpoint)
        ));
    }

    #[test]
    fn check_endpoint_rejects_garbage() {
        assert!(matches!(
            check_endpoint(""),
            Err(RageshakeError::InvalidEndpoint)
        ));
        assert!(matches!(
            check_endpoint("not a url"),
            Err(RageshakeError::InvalidEndpoint)
        ));
        assert!(matches!(
            check_endpoint("ftp://bugs.example.org/"),
            Err(RageshakeError::InvalidEndpoint)
        ));
    }

    #[test]
    fn collect_logs_newest_first_and_renamed() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(dated_log("2026-11-15")), b"old").unwrap();
        fs::write(dir.path().join(dated_log("2026-11-16")), b"middle").unwrap();
        fs::write(dir.path().join(dated_log("2026-11-17")), b"new").unwrap();
        fs::write(dir.path().join("unrelated.log"), b"other").unwrap();
        fs::write(dir.path().join(format!("{}.txt", brand::APP_ID)), b"other").unwrap();
        fs::create_dir(dir.path().join(dated_log("2026-11-14"))).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            dir.path().join(dated_log("2026-11-15")),
            dir.path().join(dated_log("2026-11-20")),
        )
        .unwrap();

        let logs = collect_logs(dir.path(), MAX_LOG_BYTES).unwrap();
        let names: Vec<&str> = logs.iter().map(|log| log.name.as_str()).collect();
        let bodies: Vec<&[u8]> = logs.iter().map(|log| log.bytes.as_slice()).collect();
        assert_eq!(names, ["logs-0000.log", "logs-0001.log", "logs-0002.log"]);
        assert_eq!(bodies, [&b"new"[..], &b"middle"[..], &b"old"[..]]);
    }

    #[test]
    fn collect_logs_keeps_tail_within_budget() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(dated_log("2026-11-16")), b"0123456789").unwrap();
        fs::write(dir.path().join(dated_log("2026-11-17")), b"abcdefghij").unwrap();

        // The budget is smaller than both files together: the older one keeps its last bytes.
        let logs = collect_logs(dir.path(), 15).unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0].bytes, b"abcdefghij");
        assert_eq!(logs[1].bytes, b"56789");
        let total: u64 = logs.iter().map(|log| log.bytes.len() as u64).sum();
        assert_eq!(total, 15);
    }

    #[test]
    fn collect_logs_missing_dir_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let logs = collect_logs(&dir.path().join("missing"), MAX_LOG_BYTES).unwrap();
        assert!(logs.is_empty());
    }

    #[test]
    fn form_fields_order_and_optional_ids() {
        let report = Report {
            description: "it broke".to_owned(),
            user_id: Some("@alice:example.org".to_owned()),
            device_id: None,
            labels: vec!["a".to_owned(), "b".to_owned()],
            send_logs: true,
        };
        let fields = form_fields(&report);
        let keys: Vec<&str> = fields.iter().map(|(key, _)| *key).collect();
        assert_eq!(
            keys,
            [
                "text",
                "app",
                "version",
                "user_agent",
                "os",
                "arch",
                "user_id",
                "label",
                "label"
            ]
        );
        assert_eq!(fields[0].1, "it broke");
        assert_eq!(fields[1].1, "lattice");
        assert_eq!(fields[6].1, "@alice:example.org");
        assert_eq!(fields[7].1, "a");
        assert_eq!(fields[8].1, "b");

        let bare = Report {
            description: String::new(),
            user_id: None,
            device_id: None,
            labels: Vec::new(),
            send_logs: false,
        };
        assert_eq!(form_fields(&bare).len(), 6);
    }

    #[test]
    fn report_debug_redacts_description() {
        let report = Report {
            description: "my secret password is hunter2".to_owned(),
            user_id: None,
            device_id: None,
            labels: Vec::new(),
            send_logs: false,
        };
        let debug = format!("{report:?}");
        assert!(!debug.contains("hunter2"), "debug was: {debug}");
        assert!(!debug.contains("secret password"), "debug was: {debug}");
    }

    /// A client for the loopback server: no proxy, even one set in the environment, so the test
    /// never goes through it. The production [`client`] is left as it is.
    fn loopback_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
    }

    /// Reads one HTTP request (headers, then the body length from Content-Length).
    async fn read_request(stream: &mut TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() >= head_end + 4 + len {
                    return buf;
                }
            }
            let read = stream.read(&mut chunk).await.unwrap();
            if read == 0 {
                return buf;
            }
            buf.extend_from_slice(&chunk[..read]);
        }
    }

    /// A one-shot server answering `status` with `body`; it returns the request it read.
    async fn serve_once(
        status: &'static str,
        body: &'static str,
    ) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = read_request(&mut stream).await;
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
            request
        });
        (port, handle)
    }

    #[tokio::test]
    async fn submit_posts_multipart_and_reads_report_url() {
        let (port, server) =
            serve_once("200 OK", r#"{"report_url":"https://example.org/1"}"#).await;
        let endpoint = check_endpoint(&format!("http://127.0.0.1:{port}/api/submit")).unwrap();
        let client = loopback_client();
        let report = Report {
            description: "the timeline froze".to_owned(),
            user_id: None,
            device_id: None,
            labels: Vec::new(),
            send_logs: true,
        };
        let logs = vec![LogFile {
            name: "logs-0000.log".to_owned(),
            bytes: b"line one\nline two\n".to_vec(),
        }];

        let url = submit(&client, &endpoint, &report, logs).await.unwrap();
        assert_eq!(url.as_deref(), Some("https://example.org/1"));

        let request = String::from_utf8_lossy(&server.await.unwrap()).into_owned();
        assert!(
            request.starts_with("POST /api/submit"),
            "request was: {request}"
        );
        assert!(request.contains(r#"name="text""#), "request was: {request}");
        assert!(
            request.contains("the timeline froze"),
            "request was: {request}"
        );
        assert!(request.contains(r#"name="log""#), "request was: {request}");
        assert!(
            request.contains(r#"filename="logs-0000.log""#),
            "request was: {request}"
        );
        assert!(request.contains("line two"), "request was: {request}");
    }

    #[tokio::test]
    async fn submit_maps_error_status() {
        let (port, _server) = serve_once("500 Internal Server Error", "boom").await;
        let endpoint = check_endpoint(&format!("http://127.0.0.1:{port}/api/submit")).unwrap();
        let client = loopback_client();
        let report = Report {
            description: "x".to_owned(),
            user_id: None,
            device_id: None,
            labels: Vec::new(),
            send_logs: false,
        };

        let result = submit(&client, &endpoint, &report, Vec::new()).await;
        assert!(
            matches!(result, Err(RageshakeError::Status(500))),
            "got {result:?}"
        );
    }
}

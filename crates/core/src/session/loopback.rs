//! The loopback listener that receives the OIDC redirect (RFC 8252): a server on `127.0.0.1` on a
//! port the OS picks, which answers the browser and hands over the query of the redirect.

use std::io;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use url::Url;

/// Path of the redirect URI. Any other path gets a 404 and the server keeps waiting.
const CALLBACK_PATH: &str = "/callback";
/// Largest request head read from a browser. Bigger ones are refused.
const MAX_HEAD_BYTES: usize = 8 * 1024;

/// A bound loopback listener, waiting for the redirect.
#[derive(Debug)]
pub(super) struct LoopbackServer {
    listener: TcpListener,
}

impl LoopbackServer {
    /// Binds `127.0.0.1` on a free port.
    pub(super) async fn bind() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        Ok(Self { listener })
    }

    /// The redirect URI to register: the port is only known once bound.
    pub(super) fn redirect_uri(&self) -> io::Result<Url> {
        let port = self.listener.local_addr()?.port();
        Url::parse(&format!("http://127.0.0.1:{port}{CALLBACK_PATH}"))
            .map_err(|err| io::Error::other(err.to_string()))
    }

    /// Serves connections until a request arrives on the redirect path, and returns its query
    /// string (empty when there is none). Other requests get an error answer and the wait goes on.
    /// Dropping the future closes the listener and every connection still open.
    pub(super) async fn wait_for_redirect(self) -> io::Result<String> {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                Some(query) = rx.recv() => return Ok(query),
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted?;
                    let tx = tx.clone();
                    connections.spawn(async move {
                        if let Err(err) = serve(stream, &tx).await {
                            tracing::debug!(error = %err, "loopback connection failed");
                        }
                    });
                }
            }
        }
    }
}

/// Answers one connection. A redirect hands its query to the waiter.
async fn serve(
    mut stream: TcpStream,
    tx: &tokio::sync::mpsc::UnboundedSender<String>,
) -> io::Result<()> {
    let head = match read_head(&mut stream).await? {
        Some(head) => head,
        None => return respond(&mut stream, "413 Payload Too Large").await,
    };
    let Some(target) = request_target(&head) else {
        return respond(&mut stream, "400 Bad Request").await;
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != CALLBACK_PATH {
        return respond(&mut stream, "404 Not Found").await;
    }
    respond_page(&mut stream).await?;
    // The waiter may be gone already (cancelled or timed out): then nobody needs the query.
    let _ = tx.send(query.to_owned());
    Ok(())
}

/// Reads the request head (up to the blank line). `None` when it is larger than the limit.
async fn read_head(stream: &mut TcpStream) -> io::Result<Option<String>> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if head.len() > MAX_HEAD_BYTES {
            return Ok(None);
        }
    }
    Ok(Some(String::from_utf8_lossy(&head).into_owned()))
}

/// The target of a `GET` request line, `None` for any other request line.
fn request_target(head: &str) -> Option<&str> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    match (parts.next(), parts.next(), parts.next()) {
        (Some("GET"), Some(target), Some(version)) if version.starts_with("HTTP/") => Some(target),
        _ => None,
    }
}

/// Answers with a status line and no body.
async fn respond(stream: &mut TcpStream, status: &str) -> io::Result<()> {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

/// Answers the redirect with a short page asking the user to go back to the app.
async fn respond_page(stream: &mut TcpStream) -> io::Result<()> {
    let body =
        "<!doctype html><title>Lattice</title><p>Login complete. You can close this window.</p>";
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// Sends `raw` to the server and returns the whole answer (empty if the server sent none).
    async fn send_raw(port: u16, raw: &[u8]) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // The server may close before the whole request is read: a failed write is not the point.
        let _ = stream.write_all(raw).await;
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer).await;
        String::from_utf8_lossy(&answer).into_owned()
    }

    fn port_of(server: &LoopbackServer) -> u16 {
        server.listener.local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn loopback_ignores_favicon_and_serves_redirect_query() {
        let server = LoopbackServer::bind().await.unwrap();
        let port = port_of(&server);
        let waiting = tokio::spawn(server.wait_for_redirect());

        let favicon = send_raw(port, b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(favicon.starts_with("HTTP/1.1 404"), "{favicon}");

        let redirect = send_raw(
            port,
            b"GET /callback?code=abc&state=xyz HTTP/1.1\r\nHost: x\r\n\r\n",
        )
        .await;
        assert!(redirect.starts_with("HTTP/1.1 200"), "{redirect}");

        let query = tokio::time::timeout(TIMEOUT, waiting)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(query, "code=abc&state=xyz");
    }

    #[tokio::test]
    async fn loopback_rejects_oversized_or_malformed_request_and_keeps_waiting() {
        let server = LoopbackServer::bind().await.unwrap();
        let port = port_of(&server);
        let waiting = tokio::spawn(server.wait_for_redirect());

        let mut oversized = b"GET /callback?x=".to_vec();
        oversized.extend(std::iter::repeat_n(b'a', MAX_HEAD_BYTES + 1));
        let answer = send_raw(port, &oversized).await;
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");

        let answer = send_raw(port, b"this is not HTTP\r\n\r\n").await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");

        // Still waiting: a valid redirect after the bad requests is served.
        send_raw(port, b"GET /callback?code=abc HTTP/1.1\r\nHost: x\r\n\r\n").await;
        let query = tokio::time::timeout(TIMEOUT, waiting)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(query, "code=abc");
    }

    #[tokio::test]
    async fn loopback_redirect_uri_names_the_bound_port() {
        let server = LoopbackServer::bind().await.unwrap();
        let port = port_of(&server);

        let uri = server.redirect_uri().unwrap();

        assert_eq!(uri.as_str(), format!("http://127.0.0.1:{port}/callback"));
    }
}

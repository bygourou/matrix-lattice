//! `SessionCmd::OpenUrl` (w6-4): links in messages, opened through the `UrlOpener` port.

use crate::api::{Area, ErrorKind};
use crate::ctx::CoreCtx;

/// Schemes a message link may open. Anything else (`file:`, `javascript:`, custom app
/// schemes) is refused: message bodies come from other users.
const ALLOWED_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// Opens `url` in the system browser, or reports why not as an `Event::Error`.
pub(super) fn open_url(url: &str, ctx: &CoreCtx) {
    let parsed = match url::Url::parse(url) {
        Ok(parsed) if ALLOWED_SCHEMES.contains(&parsed.scheme()) => parsed,
        Ok(parsed) => {
            tracing::warn!(scheme = parsed.scheme(), "refused to open a link");
            ctx.error(
                Area::Session,
                None,
                ErrorKind::Other(format!("links with {}: are not opened", parsed.scheme())),
            );
            return;
        }
        Err(err) => {
            tracing::warn!(%err, "invalid link");
            ctx.error(
                Area::Session,
                None,
                ErrorKind::Other("invalid link".to_owned()),
            );
            return;
        }
    };
    if let Err(err) = ctx.url_opener().open(&parsed) {
        tracing::warn!(%err, "could not open a link");
        ctx.error(Area::Session, None, ErrorKind::Other(err.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::broadcast;

    use super::*;
    use crate::api::Event;
    use crate::test_util::{self, RecordingOpener};

    fn ctx(dir: &std::path::Path) -> (CoreCtx, Arc<RecordingOpener>, broadcast::Receiver<Event>) {
        let opener = Arc::new(RecordingOpener::default());
        let mut config = test_util::test_config(dir);
        config.url_opener = opener.clone();
        let (events, rx) = broadcast::channel(8);
        (CoreCtx::new(config, events), opener, rx)
    }

    #[tokio::test]
    async fn opens_http_https_and_mailto() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, opener, _rx) = ctx(dir.path());
        for url in [
            "https://example.org/a",
            "http://example.org",
            "mailto:a@example.org",
        ] {
            open_url(url, &ctx);
        }
        let opened: Vec<String> = opener.opened().iter().map(ToString::to_string).collect();
        assert_eq!(
            opened,
            [
                "https://example.org/a",
                "http://example.org/",
                "mailto:a@example.org"
            ]
        );
    }

    #[tokio::test]
    async fn refuses_other_schemes_and_invalid_urls_with_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, opener, mut rx) = ctx(dir.path());
        for url in ["file:///etc/passwd", "javascript:alert(1)", "not a url"] {
            open_url(url, &ctx);
            let event = test_util::await_event(&mut rx, Duration::from_secs(1), |event| {
                matches!(
                    event,
                    Event::Error {
                        area: Area::Session,
                        ..
                    }
                )
            })
            .await;
            assert!(event.is_some(), "no error for {url}");
        }
        assert!(opener.opened().is_empty());
    }
}

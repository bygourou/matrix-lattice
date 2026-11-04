//! Opens URLs in the system browser. Implements the `core` [`UrlOpener`] port.

use lattice_core::ports::{PortError, UrlOpener};
use url::Url;

/// Opens URLs with the OS default handler, without waiting for it to exit.
///
/// Only web and mail links are passed to the OS. URLs can come from message content,
/// so `file:` and custom schemes are refused.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemOpener;

impl UrlOpener for SystemOpener {
    fn open(&self, url: &Url) -> Result<(), PortError> {
        if !allowed(url) {
            return Err(PortError::Failed(format!(
                "refused scheme {}",
                url.scheme()
            )));
        }
        open::that_detached(url.as_str()).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                PortError::Unavailable(format!("no handler for {}: {err}", url.scheme()))
            } else {
                PortError::Failed(format!("cannot open {url}: {err}"))
            }
        })
    }
}

/// Returns `true` for the schemes that may be handed to the OS: `http`, `https`
/// and `mailto`.
pub fn allowed(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "mailto")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Url {
        Url::parse(s).unwrap_or_else(|err| panic!("bad test url {s}: {err}"))
    }

    #[test]
    fn allows_web_and_mailto() {
        assert!(allowed(&parse("https://matrix.org/")));
        assert!(allowed(&parse("http://localhost:8008/")));
        assert!(allowed(&parse("mailto:someone@example.org")));
    }

    #[test]
    fn refuses_file_and_custom_schemes() {
        assert!(!allowed(&parse("file:///etc/passwd")));
        assert!(!allowed(&parse("javascript:alert(1)")));
        assert!(!allowed(&parse("io.github.bygourou.lattice:/callback")));
        assert!(!allowed(&parse("ssh://host")));
    }
}

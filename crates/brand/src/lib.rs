//! Product identity (D17). Use these constants, never literals, so a rename is a
//! one-file change.

/// Human-readable application name.
pub const APP_NAME: &str = "Lattice";

/// Reverse-DNS application ID (desktop files, AUMID, bundle ID, keyring service).
pub const APP_ID: &str = "io.github.bygourou.lattice";

/// URL scheme for deep links and the OIDC redirect (`<APP_ID>:/callback`).
pub const APP_SCHEME: &str = "lattice";

/// OIDC redirect URI registered with the homeserver's auth service.
pub const OIDC_REDIRECT_URI: &str = "io.github.bygourou.lattice:/callback";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oidc_redirect_uses_app_id() {
        assert_eq!(OIDC_REDIRECT_URI, format!("{APP_ID}:/callback"));
    }
}

//! Linux badge: the Unity launcher entry. Launchers that follow the Unity convention
//! (GNOME with an extension, KDE, Plasma task manager) listen for the
//! `com.canonical.Unity.LauncherEntry.Update` signal on the session bus and show its
//! count on the icon of the application named in the signal.
//!
//! The signal is emitted on each change. Nothing is sent when the session bus is not
//! reachable: the error is returned, and the next call connects again.
//!
//! Best effort, unverified on a real dock: docks match on the app URI in the signal body.
//! The object path hash follows libunity's convention as far as known and is not verified.
//! Only the pure parts (URI, object path, body signature and properties) are unit-tested.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::PoisonError;

use lattice_core::ports::PortError;
use zbus::blocking::Connection;
use zbus::zvariant::Value;

use super::Badge;
use super::UnreadBadge;

const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";
const SIGNAL: &str = "Update";
const OBJECT_PATH_PREFIX: &str = "/com/canonical/unity/launcherentry/";

/// Launcher entry badge of the application whose desktop file is `<desktop_id>.desktop`.
#[derive(Debug)]
pub struct LauncherBadge {
    app_uri: String,
    object_path: String,
    connection: Mutex<Option<Connection>>,
}

impl LauncherBadge {
    /// Badge for the application whose desktop file id is `desktop_id`, without the
    /// `.desktop` suffix.
    pub fn new(desktop_id: &str) -> Self {
        let app_uri = app_uri(desktop_id);
        let object_path = object_path(&app_uri);
        Self {
            app_uri,
            object_path,
            connection: Mutex::new(None),
        }
    }
}

impl UnreadBadge for LauncherBadge {
    /// Connects to the session bus on first use, then emits the signal. Both steps block,
    /// so call this off the UI thread (for example through `spawn_blocking` in the wiring).
    fn set(&self, badge: Badge) -> Result<(), PortError> {
        // The lock is held across the emit so two concurrent sets cannot interleave.
        let mut slot = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let connection = match slot.as_ref() {
            Some(connection) => connection.clone(),
            None => {
                let connection = Connection::session()
                    .map_err(|err| PortError::Unavailable(format!("no session bus: {err}")))?;
                *slot = Some(connection.clone());
                connection
            }
        };

        let body = update_body(&self.app_uri, badge);
        let result = connection.emit_signal(
            None::<()>,
            self.object_path.as_str(),
            INTERFACE,
            SIGNAL,
            &body,
        );
        result.map_err(|err| {
            // Drop the connection so the next call connects again.
            *slot = None;
            PortError::Failed(format!("LauncherEntry update failed: {err}"))
        })
    }
}

/// The application URI used by the Unity launcher: `application://<desktop_id>.desktop`.
fn app_uri(desktop_id: &str) -> String {
    format!("application://{desktop_id}.desktop")
}

/// The object path of the launcher entry for `app_uri`: `/com/canonical/unity/launcherentry/<hash
/// in decimal>`. The hash follows libunity's convention as far as known, unverified. Docks match
/// on the app URI in the body, so the path is best effort.
fn object_path(app_uri: &str) -> String {
    format!("{OBJECT_PATH_PREFIX}{}", fnv1a(app_uri))
}

/// The signal body `(s, a{sv})`: the app URI and the properties.
fn update_body(app_uri: &str, badge: Badge) -> (&str, HashMap<&'static str, Value<'static>>) {
    (app_uri, update_properties(badge))
}

/// FNV-1a, 32 bits: the hash used in the object path (see `object_path`).
fn fnv1a(text: &str) -> u32 {
    const OFFSET_BASIS: u32 = 0x811c_9dc5;
    const PRIME: u32 = 0x0100_0193;
    text.bytes().fold(OFFSET_BASIS, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(PRIME)
    })
}

/// The `a{sv}` dictionary of the signal: the count, whether it is visible, and whether
/// the application is urgent (highlight).
fn update_properties(badge: Badge) -> HashMap<&'static str, Value<'static>> {
    HashMap::from([
        ("count", Value::from(i64::from(badge.count))),
        ("count-visible", Value::from(badge.count > 0)),
        ("urgent", Value::from(badge.highlight)),
    ])
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::DynamicType;

    use super::*;

    fn badge(count: u32, highlight: bool) -> Badge {
        Badge { count, highlight }
    }

    #[test]
    fn fnv1a_matches_reference_vectors() {
        assert_eq!(fnv1a(""), 0x811c_9dc5);
        assert_eq!(fnv1a("a"), 0xe40c_292c);
        assert_eq!(fnv1a("foobar"), 0xbf9c_f968);
    }

    #[test]
    fn app_uri_has_desktop_suffix() {
        assert_eq!(
            app_uri("chat.lattice.Lattice"),
            "application://chat.lattice.Lattice.desktop"
        );
    }

    #[test]
    fn object_path_uses_decimal_hash_suffix() {
        let uri = app_uri("chat.lattice.Lattice");
        let path = object_path(&uri);
        let suffix = path.strip_prefix(OBJECT_PATH_PREFIX);
        assert_eq!(suffix, Some(fnv1a(&uri).to_string().as_str()));
    }

    #[test]
    fn update_body_signature_is_sa_sv() {
        let uri = app_uri("chat.lattice.Lattice");
        let body = update_body(&uri, badge(3, false));
        assert_eq!(body.0, uri);
        assert_eq!(body.signature().to_string(), "(sa{sv})");
    }

    #[test]
    fn update_properties_hide_count_at_zero() {
        let props = update_properties(badge(0, false));
        assert_eq!(props.get("count"), Some(&Value::from(0_i64)));
        assert_eq!(props.get("count-visible"), Some(&Value::from(false)));
        assert_eq!(props.get("urgent"), Some(&Value::from(false)));
    }

    #[test]
    fn update_properties_carry_count_and_highlight() {
        let props = update_properties(badge(7, true));
        assert_eq!(props.get("count"), Some(&Value::from(7_i64)));
        assert_eq!(props.get("count-visible"), Some(&Value::from(true)));
        assert_eq!(props.get("urgent"), Some(&Value::from(true)));
    }
}

//! Linux position: GeoClue2 on the system bus (`org.freedesktop.GeoClue2`). A client asks for
//! the exact accuracy level, is started, is polled until the first fix, then is stopped again on
//! every path once it was started. GeoClue applies the desktop's location policy, so the first
//! call may make the desktop ask the user.
//!
//! The protocol runs on a [`Bus`]: [`ZbusGeoClue`] is the real system bus, the tests give a fake
//! one and never touch a bus.

use std::time::Duration;

use zbus::DBusError;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

use super::{GeoError, Position, checked};

const SERVICE: &str = "org.freedesktop.GeoClue2";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const MANAGER_IFACE: &str = "org.freedesktop.GeoClue2.Manager";
const CLIENT_IFACE: &str = "org.freedesktop.GeoClue2.Client";
const LOCATION_IFACE: &str = "org.freedesktop.GeoClue2.Location";
/// GeoClue2 accuracy level of the exact position (street level, GPS when there is one).
const ACCURACY_EXACT: u32 = 8;
/// How often the `Location` property is read while waiting for the first fix.
const POLL: Duration = Duration::from_millis(250);
/// The `Location` value while GeoClue has no fix yet.
const NO_LOCATION: &str = "/";
const UNAVAILABLE: &str = "location service not available";

/// The D-Bus calls a position needs. [`ZbusGeoClue`] makes them on the system bus; the tests use
/// a fake.
trait Bus {
    /// Creates a client and returns its object path.
    fn get_client(&mut self) -> Result<String, BusError>;
    /// Sets the `DesktopId` property of the client: the desktop file id of the app.
    fn set_desktop_id(&mut self, id: &str) -> Result<(), BusError>;
    /// Sets the `RequestedAccuracyLevel` property of the client.
    fn set_accuracy(&mut self, level: u32) -> Result<(), BusError>;
    /// Calls `Start` on the client.
    fn start(&mut self) -> Result<(), BusError>;
    /// Reads the `Location` property of the client: `/` while there is no fix yet.
    fn location_path(&mut self) -> Result<String, BusError>;
    /// Reads the latitude, longitude and accuracy of the location object at `path`.
    fn read_location(&mut self, path: &str) -> Result<(f64, f64, f64), BusError>;
    /// Calls `Stop` on the client. A failure is logged, not returned.
    fn stop(&mut self);
}

/// A failed D-Bus call: the error name (such as `org.freedesktop.DBus.Error.AccessDenied`) when
/// the bus gave one, `None` when the bus could not be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BusError {
    name: Option<String>,
    message: String,
}

/// Asks the bus for one position. The client is started, the `Location` property is polled every
/// `poll` for at most `timeout`, then the client is stopped (once started, on every path). `sleep`
/// waits one poll step. The timeout counts poll steps, not the clock, so tests need no real time.
fn locate(
    bus: &mut impl Bus,
    timeout: Duration,
    poll: Duration,
    mut sleep: impl FnMut(Duration),
) -> Result<Position, GeoError> {
    bus.get_client().map_err(map_error)?;
    bus.set_desktop_id(brand::APP_ID).map_err(map_error)?;
    bus.set_accuracy(ACCURACY_EXACT).map_err(map_error)?;
    bus.start().map_err(map_error)?;
    let answer = read_fix(bus, timeout, poll, &mut sleep);
    bus.stop();
    answer
}

/// Polls `Location` until GeoClue has a fix, then reads it and checks the values.
fn read_fix(
    bus: &mut impl Bus,
    timeout: Duration,
    poll: Duration,
    sleep: &mut impl FnMut(Duration),
) -> Result<Position, GeoError> {
    let max_sleeps = timeout.as_millis() / poll.as_millis().max(1);
    let mut sleeps = 0_u128;
    let path = loop {
        let path = bus.location_path().map_err(map_error)?;
        if path != NO_LOCATION {
            break path;
        }
        if sleeps >= max_sleeps {
            return Err(GeoError::Timeout);
        }
        sleep(poll);
        sleeps += 1;
    };
    let (latitude, longitude, accuracy) = bus.read_location(&path).map_err(map_error)?;
    checked(latitude, longitude, Some(accuracy))
}

/// The position error of a bus error. Access refused gives [`GeoError::Denied`]; a missing service
/// or no bus gives [`GeoError::Unavailable`]. Other errors keep the last part of the D-Bus name as
/// the reason. The full message is only logged at debug level.
fn map_error(err: BusError) -> GeoError {
    tracing::debug!(name = ?err.name, message = %err.message, "location bus call failed");
    match err.name.as_deref() {
        None => GeoError::Unavailable(UNAVAILABLE.to_owned()),
        Some(name) if name.contains("AccessDenied") => GeoError::Denied,
        Some(name) if name.ends_with("ServiceUnknown") || name.ends_with("NameHasNoOwner") => {
            GeoError::Unavailable(UNAVAILABLE.to_owned())
        }
        Some(name) => {
            let short = name.rsplit('.').next().unwrap_or(name);
            GeoError::Unavailable(format!("location service error: {short}"))
        }
    }
}

/// The system bus through zbus. Keeps the client path that `get_client` made.
struct ZbusGeoClue {
    connection: Connection,
    client: Option<String>,
}

impl ZbusGeoClue {
    /// Connects to the system bus. Blocking.
    fn connect() -> Result<Self, BusError> {
        let connection = Connection::system().map_err(bus_error)?;
        Ok(Self {
            connection,
            client: None,
        })
    }

    /// A proxy of the client made by `get_client`.
    fn client(&self) -> Result<Proxy<'_>, BusError> {
        let path = self.client.as_deref().ok_or_else(|| BusError {
            name: None,
            message: "no location client".to_owned(),
        })?;
        Proxy::new(&self.connection, SERVICE, path, CLIENT_IFACE).map_err(bus_error)
    }
}

impl Bus for ZbusGeoClue {
    fn get_client(&mut self) -> Result<String, BusError> {
        let manager = Proxy::new(&self.connection, SERVICE, MANAGER_PATH, MANAGER_IFACE)
            .map_err(bus_error)?;
        let path: OwnedObjectPath = manager.call("GetClient", &()).map_err(bus_error)?;
        let path = path.to_string();
        self.client = Some(path.clone());
        Ok(path)
    }

    fn set_desktop_id(&mut self, id: &str) -> Result<(), BusError> {
        self.client()?
            .set_property("DesktopId", id)
            .map_err(fdo_error)
    }

    fn set_accuracy(&mut self, level: u32) -> Result<(), BusError> {
        self.client()?
            .set_property("RequestedAccuracyLevel", level)
            .map_err(fdo_error)
    }

    fn start(&mut self) -> Result<(), BusError> {
        self.client()?
            .call::<_, _, ()>("Start", &())
            .map_err(bus_error)
    }

    fn location_path(&mut self) -> Result<String, BusError> {
        let path: OwnedObjectPath = self.client()?.get_property("Location").map_err(bus_error)?;
        Ok(path.to_string())
    }

    fn read_location(&mut self, path: &str) -> Result<(f64, f64, f64), BusError> {
        let location =
            Proxy::new(&self.connection, SERVICE, path, LOCATION_IFACE).map_err(bus_error)?;
        let latitude: f64 = location.get_property("Latitude").map_err(bus_error)?;
        let longitude: f64 = location.get_property("Longitude").map_err(bus_error)?;
        let accuracy: f64 = location.get_property("Accuracy").map_err(bus_error)?;
        Ok((latitude, longitude, accuracy))
    }

    fn stop(&mut self) {
        let stopped = self
            .client()
            .and_then(|client| client.call::<_, _, ()>("Stop", &()).map_err(bus_error));
        if let Err(err) = stopped {
            tracing::debug!(name = ?err.name, "cannot stop the location client");
        }
    }
}

/// A zbus error as a [`BusError`], keeping the D-Bus error name.
fn bus_error(err: zbus::Error) -> BusError {
    match err {
        zbus::Error::MethodError(name, detail, _) => BusError {
            name: Some(name.to_string()),
            message: detail.unwrap_or_default(),
        },
        zbus::Error::FDO(err) => fdo_error(*err),
        other => BusError {
            name: None,
            message: other.to_string(),
        },
    }
}

/// A property call error (`org.freedesktop.DBus.Properties`) as a [`BusError`], keeping the name.
fn fdo_error(err: zbus::fdo::Error) -> BusError {
    match err {
        zbus::fdo::Error::ZBus(err) => bus_error(err),
        other => BusError {
            name: Some(other.name().to_string()),
            message: other.description().unwrap_or_default().to_owned(),
        },
    }
}

/// The device position from GeoClue2, waiting at most `timeout`. Blocking: call it on
/// `spawn_blocking`.
pub(super) fn current_position(timeout: Duration) -> Result<Position, GeoError> {
    let mut bus = ZbusGeoClue::connect().map_err(map_error)?;
    locate(&mut bus, timeout, POLL, std::thread::sleep)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_TIMEOUT: Duration = Duration::from_secs(1);
    const FIX_PATH: &str = "/org/freedesktop/GeoClue2/Location/7";
    const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
    const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";

    fn error(name: &str) -> BusError {
        BusError {
            name: Some(name.to_owned()),
            message: String::new(),
        }
    }

    /// A bus that answers from fixed values and records what it was asked. `location_path` answers
    /// the queued paths in order, then `/` (no fix).
    struct FakeBus {
        get_client: Result<String, BusError>,
        start: Result<(), BusError>,
        paths: Vec<Result<String, BusError>>,
        location: Result<(f64, f64, f64), BusError>,
        desktop_id: Option<String>,
        accuracy: Option<u32>,
        start_calls: u32,
        polls: u32,
        stopped: bool,
    }

    impl FakeBus {
        fn new() -> Self {
            Self {
                get_client: Ok("/org/freedesktop/GeoClue2/Client/1".to_owned()),
                start: Ok(()),
                paths: Vec::new(),
                location: Ok((48.85, 2.35, 12.5)),
                desktop_id: None,
                accuracy: None,
                start_calls: 0,
                polls: 0,
                stopped: false,
            }
        }
    }

    impl Bus for FakeBus {
        fn get_client(&mut self) -> Result<String, BusError> {
            self.get_client.clone()
        }

        fn set_desktop_id(&mut self, id: &str) -> Result<(), BusError> {
            self.desktop_id = Some(id.to_owned());
            Ok(())
        }

        fn set_accuracy(&mut self, level: u32) -> Result<(), BusError> {
            self.accuracy = Some(level);
            Ok(())
        }

        fn start(&mut self) -> Result<(), BusError> {
            self.start_calls += 1;
            self.start.clone()
        }

        fn location_path(&mut self) -> Result<String, BusError> {
            self.polls += 1;
            if self.paths.is_empty() {
                return Ok(NO_LOCATION.to_owned());
            }
            self.paths.remove(0)
        }

        fn read_location(&mut self, _path: &str) -> Result<(f64, f64, f64), BusError> {
            self.location.clone()
        }

        fn stop(&mut self) {
            self.stopped = true;
        }
    }

    fn position_of(result: Result<Position, GeoError>) -> Position {
        match result {
            Ok(position) => position,
            Err(err) => panic!("expected a position, got {err:?}"),
        }
    }

    #[test]
    fn locate_returns_position() {
        let mut bus = FakeBus::new();
        bus.paths.push(Ok(NO_LOCATION.to_owned()));
        bus.paths.push(Ok(FIX_PATH.to_owned()));
        let mut sleeps = 0;
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |_| sleeps += 1);
        let position = position_of(result);
        assert_eq!(position.latitude, 48.85);
        assert_eq!(position.longitude, 2.35);
        assert_eq!(position.accuracy_m, Some(12.5));
        assert_eq!(bus.polls, 2);
        assert_eq!(sleeps, 1);
        assert!(bus.stopped);
    }

    #[test]
    fn locate_sets_desktop_id_and_accuracy() {
        let mut bus = FakeBus::new();
        bus.paths.push(Ok(FIX_PATH.to_owned()));
        let _ = locate(&mut bus, TEST_TIMEOUT, POLL, |_| {});
        assert_eq!(bus.desktop_id.as_deref(), Some(brand::APP_ID));
        assert_eq!(bus.accuracy, Some(ACCURACY_EXACT));
        assert_eq!(ACCURACY_EXACT, 8);
        assert_eq!(bus.start_calls, 1);
    }

    #[test]
    fn locate_times_out_and_stops() {
        let mut bus = FakeBus::new();
        let mut sleeps = Vec::new();
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |step| sleeps.push(step));
        assert!(matches!(result, Err(GeoError::Timeout)), "{result:?}");
        // One second of 250 ms steps: four waits, five reads of the location.
        assert_eq!(sleeps, vec![POLL; 4]);
        assert_eq!(bus.polls, 5);
        assert!(bus.stopped);
    }

    #[test]
    fn locate_denied_on_start() {
        let mut bus = FakeBus::new();
        bus.start = Err(error(ACCESS_DENIED));
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |_| {});
        assert!(matches!(result, Err(GeoError::Denied)), "{result:?}");
        // The client never started, so there is nothing to stop.
        assert!(!bus.stopped);
    }

    #[test]
    fn locate_service_missing() {
        let mut bus = FakeBus::new();
        bus.get_client = Err(error(SERVICE_UNKNOWN));
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |_| {});
        assert!(
            matches!(result, Err(GeoError::Unavailable(_))),
            "{result:?}"
        );
        assert_eq!(bus.start_calls, 0);
    }

    #[test]
    fn locate_invalid_coordinates_stops() {
        let mut bus = FakeBus::new();
        bus.paths.push(Ok(FIX_PATH.to_owned()));
        bus.location = Ok((91.0, 2.35, 5.0));
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |_| {});
        assert!(matches!(result, Err(GeoError::Invalid)), "{result:?}");
        assert!(bus.stopped);
    }

    #[test]
    fn locate_stops_after_read_error() {
        let mut bus = FakeBus::new();
        bus.paths.push(Ok(FIX_PATH.to_owned()));
        bus.location = Err(error("org.freedesktop.DBus.Error.UnknownObject"));
        let result = locate(&mut bus, TEST_TIMEOUT, POLL, |_| {});
        assert!(
            matches!(result, Err(GeoError::Unavailable(_))),
            "{result:?}"
        );
        assert!(bus.stopped);
    }

    #[test]
    fn map_error_keeps_the_reason_without_the_message() {
        let no_bus = BusError {
            name: None,
            message: "connection refused".to_owned(),
        };
        assert!(matches!(map_error(no_bus), GeoError::Unavailable(_)));
        assert!(matches!(map_error(error(ACCESS_DENIED)), GeoError::Denied));
        let other = map_error(error("org.freedesktop.DBus.Error.UnknownMethod"));
        assert!(
            matches!(other, GeoError::Unavailable(ref text) if text.ends_with("UnknownMethod"))
        );
    }
}

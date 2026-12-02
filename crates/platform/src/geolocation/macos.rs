//! macOS position: CoreLocation (`CLLocationManager`). A manager is made on the calling thread
//! with a delegate that keeps the first answer; access is asked when the user has not decided
//! yet (`requestWhenInUseAuthorization`, the system prompt), then one fix is asked
//! (`requestLocation`). CoreLocation calls the delegate through the run loop of the thread that
//! made the manager, so this blocking thread runs its own run loop in short steps until an
//! answer comes or the timeout passes.
//!
//! The bundle needs `NSLocationUsageDescription` in its Info.plist and the location entitlement
//! (packaging), else macOS refuses without asking.
//!
//! This file cannot be compiled on Linux. It was type-checked with clippy for the macOS target
//! on its own (the whole crate needs the macOS SDK for its C dependencies) and has not run on
//! macOS.

use std::cell::Cell;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_location::{
    CLAuthorizationStatus, CLError, CLLocation, CLLocationManager, CLLocationManagerDelegate,
    kCLLocationAccuracyBest,
};
use objc2_foundation::{
    NSArray, NSDate, NSDefaultRunLoopMode, NSError, NSObject, NSObjectProtocol, NSPort, NSRunLoop,
};

use super::{GeoError, Position, checked};

/// Length of one run loop step while waiting for the answer.
const STEP: Duration = Duration::from_millis(250);

/// What the delegate heard. `Copy`, so it fits in a [`Cell`].
#[derive(Clone, Copy, Debug)]
enum Answer {
    Fix {
        latitude: f64,
        longitude: f64,
        accuracy_m: f64,
    },
    Denied,
    Failed(isize),
}

/// The delegate state: the first answer, read by the waiting loop on the same thread.
#[derive(Debug, Default)]
struct Ivars {
    answer: Cell<Option<Answer>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and `LocationDelegate` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "LatticeLocationDelegate"]
    #[ivars = Ivars]
    struct LocationDelegate;

    unsafe impl NSObjectProtocol for LocationDelegate {}

    unsafe impl CLLocationManagerDelegate for LocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn did_update_locations(
            &self,
            _manager: &CLLocationManager,
            locations: &NSArray<CLLocation>,
        ) {
            let Some(location) = locations.lastObject() else {
                return;
            };
            // SAFETY: plain property reads on a CLLocation CoreLocation handed to us.
            let (coordinate, accuracy_m) =
                unsafe { (location.coordinate(), location.horizontalAccuracy()) };
            self.ivars().answer.set(Some(Answer::Fix {
                latitude: coordinate.latitude,
                longitude: coordinate.longitude,
                accuracy_m,
            }));
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn did_fail(&self, _manager: &CLLocationManager, error: &NSError) {
            let code = error.code();
            if code == CLError::LocationUnknown.0 {
                // Transient: CoreLocation keeps trying until the timeout.
                return;
            }
            let answer = if code == CLError::Denied.0 {
                Answer::Denied
            } else {
                Answer::Failed(code)
            };
            self.ivars().answer.set(Some(answer));
        }
    }
);

impl LocationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars::default());
        // SAFETY: NSObject's `init` on a freshly allocated object with its ivars set.
        unsafe { msg_send![super(this), init] }
    }
}

/// Asks CoreLocation once for the device position and waits at most `timeout`.
pub(super) fn current_position(timeout: Duration) -> Result<Position, GeoError> {
    // SAFETY: class method without arguments.
    if !unsafe { CLLocationManager::locationServicesEnabled_class() } {
        return Err(GeoError::Unavailable(
            "location services are turned off".to_owned(),
        ));
    }
    // SAFETY: `new` makes a manager owned by this thread; it lives until the end of this call.
    let manager = unsafe { CLLocationManager::new() };
    let delegate = LocationDelegate::new();
    // SAFETY: the delegate is a weak property; `delegate` outlives every use of `manager` here
    // and is unset before both are dropped. The accuracy constant is a plain extern double.
    unsafe {
        manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        manager.setDesiredAccuracy(kCLLocationAccuracyBest);
    }
    let answer = wait_for_answer(&manager, &delegate, Instant::now() + timeout);
    // SAFETY: stops the one-shot request if it is still running and drops the weak delegate.
    unsafe {
        manager.stopUpdatingLocation();
        manager.setDelegate(None);
    }
    match answer? {
        Answer::Fix {
            latitude,
            longitude,
            accuracy_m,
        } => checked(latitude, longitude, Some(accuracy_m)),
        Answer::Denied => Err(GeoError::Denied),
        Answer::Failed(code) => Err(GeoError::Unavailable(format!("CoreLocation error {code}"))),
    }
}

/// Runs this thread's run loop in [`STEP`]s until the delegate has an answer. Asks for access
/// when the user has not decided yet, and for the fix once access is granted. A run loop
/// without input returns at once, so a port is added for the wait and removed after.
fn wait_for_answer(
    manager: &CLLocationManager,
    delegate: &LocationDelegate,
    deadline: Instant,
) -> Result<Answer, GeoError> {
    let run_loop = NSRunLoop::currentRunLoop();
    let port = NSPort::port();
    // SAFETY: `NSDefaultRunLoopMode` is an immutable extern constant.
    let mode = unsafe { NSDefaultRunLoopMode };
    // SAFETY: the port is removed again below, on this thread, before it is dropped.
    unsafe { run_loop.addPort_forMode(&port, mode) };
    let mut asked_access = false;
    let mut asked_fix = false;
    let result = loop {
        if let Some(answer) = delegate.ivars().answer.get() {
            break Ok(answer);
        }
        // SAFETY: plain property read (macOS 11+, the app needs 13).
        let status = unsafe { manager.authorizationStatus() };
        if status == CLAuthorizationStatus::Denied || status == CLAuthorizationStatus::Restricted {
            break Err(GeoError::Denied);
        }
        if status == CLAuthorizationStatus::NotDetermined {
            if !asked_access {
                // SAFETY: shows the system prompt; the answer comes through the run loop.
                unsafe { manager.requestWhenInUseAuthorization() };
                asked_access = true;
            }
        } else if !asked_fix {
            // SAFETY: the delegate implements both methods `requestLocation` needs.
            unsafe { manager.requestLocation() };
            asked_fix = true;
        }
        if Instant::now() >= deadline {
            break Err(GeoError::Timeout);
        }
        let until = NSDate::dateWithTimeIntervalSinceNow(STEP.as_secs_f64());
        run_loop.runMode_beforeDate(mode, &until);
    };
    // SAFETY: the port added above, on the same thread.
    unsafe { run_loop.removePort_forMode(&port, mode) };
    result
}

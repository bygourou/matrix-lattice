//! Our own presence, as element-web's `Presence.ts`: Unavailable after [`AWAY_AFTER`] without user
//! input, Online on the next input. Also notices a resume after the machine slept, so the app can
//! restart its sync. Pure logic: the clock is passed in, and the states returned are the ones to
//! send to the core.

use std::time::{Duration, Instant, SystemTime};

use lattice_core::api::session::PresenceState;

/// Idle time after which we show ourselves as unavailable.
pub const AWAY_AFTER: Duration = Duration::from_secs(180);

/// Extra wall-clock time a tick may take beyond its period before the machine counts as asleep.
const RESUME_SLACK: Duration = Duration::from_secs(30);

/// Decides which presence to send: the automatic one, from the user's activity, or a forced one.
#[derive(Clone, Debug)]
pub struct PresenceController {
    /// The last time the user did something in the app.
    last_activity: Instant,
    /// The state last returned to be sent, `None` before the first one.
    sent: Option<PresenceState>,
    /// The state forced by the user (W10 10.6), `None` for the automatic presence.
    forced: Option<PresenceState>,
}

impl PresenceController {
    /// A controller for a session that starts at `now`, with nothing sent yet.
    pub fn new(now: Instant) -> Self {
        Self {
            last_activity: now,
            sent: None,
            forced: None,
        }
    }

    /// The user did something at `now`. Returns the state to send: Online, when it is not the
    /// last one sent. Nothing while a forced state is set.
    pub fn on_activity(&mut self, now: Instant) -> Option<PresenceState> {
        self.last_activity = now;
        self.tick(now)
    }

    /// A periodic check at `now`. Returns the automatic state when it is not the last one sent:
    /// Unavailable once idle for [`AWAY_AFTER`], Online before. Nothing while a forced state is set.
    pub fn tick(&mut self, now: Instant) -> Option<PresenceState> {
        if self.forced.is_some() {
            return None;
        }
        let target = self.target(now);
        self.change_to(target)
    }

    /// W10 10.6 forced mode: forces `state` at `now`, or returns to the automatic presence with
    /// `None`. Returns the state to send when it is not the last one sent. While forced, activity
    /// and ticks send nothing; un-forcing returns the automatic state for `now`.
    pub fn force(&mut self, now: Instant, state: Option<PresenceState>) -> Option<PresenceState> {
        self.forced = state;
        let target = self.target(now);
        self.change_to(target)
    }

    /// Logout: forgets what was sent, so the next state is sent again. Idle time counts from `now`.
    pub fn reset(&mut self, now: Instant) {
        self.last_activity = now;
        self.sent = None;
    }

    /// The state that should be shown at `now`: the forced one, else the automatic one.
    fn target(&self, now: Instant) -> PresenceState {
        if let Some(forced) = self.forced {
            return forced;
        }
        if now.saturating_duration_since(self.last_activity) >= AWAY_AFTER {
            PresenceState::Unavailable
        } else {
            PresenceState::Online
        }
    }

    /// Records `target` as sent and returns it, unless it is the last one sent already.
    fn change_to(&mut self, target: PresenceState) -> Option<PresenceState> {
        if self.sent == Some(target) {
            return None;
        }
        self.sent = Some(target);
        Some(target)
    }
}

/// Notices that the machine slept: the wall clock moved far more than the timer period between
/// two ticks, since a timer cannot fire while the machine sleeps.
#[derive(Clone, Debug)]
pub struct ResumeDetector {
    /// The wall clock at the last tick.
    last_wall: SystemTime,
}

impl ResumeDetector {
    /// A detector whose last tick is `now`.
    pub fn new(now: SystemTime) -> Self {
        Self { last_wall: now }
    }

    /// Records a tick at `now` of a timer with this `period`. True when the clock moved more than
    /// `period` plus [`RESUME_SLACK`] since the last tick. A clock that went backwards is not a
    /// resume.
    pub fn tick(&mut self, now: SystemTime, period: Duration) -> bool {
        let elapsed = now.duration_since(self.last_wall);
        self.last_wall = now;
        elapsed.is_ok_and(|elapsed| elapsed > period + RESUME_SLACK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: Duration = Duration::from_secs(30);

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn first_tick_sends_online() {
        let start = Instant::now();
        let mut controller = PresenceController::new(start);

        assert_eq!(controller.tick(at(start, 30)), Some(PresenceState::Online));
        assert_eq!(controller.tick(at(start, 60)), None);
    }

    #[test]
    fn idle_three_minutes_sends_unavailable_once() {
        let start = Instant::now();
        let mut controller = PresenceController::new(start);

        assert_eq!(controller.tick(at(start, 30)), Some(PresenceState::Online));
        assert_eq!(controller.tick(at(start, 150)), None);
        assert_eq!(
            controller.tick(at(start, 180)),
            Some(PresenceState::Unavailable)
        );
        assert_eq!(controller.tick(at(start, 210)), None);
        assert_eq!(controller.tick(at(start, 600)), None);
    }

    #[test]
    fn activity_after_idle_sends_online() {
        let start = Instant::now();
        let mut controller = PresenceController::new(start);
        let _ = controller.tick(at(start, 180));

        assert_eq!(
            controller.on_activity(at(start, 200)),
            Some(PresenceState::Online)
        );
        assert_eq!(controller.on_activity(at(start, 201)), None);
        assert_eq!(controller.tick(at(start, 210)), None);
    }

    #[test]
    fn forced_mode_ignores_activity_and_ticks() {
        let start = Instant::now();
        let mut controller = PresenceController::new(start);

        assert_eq!(
            controller.force(start, Some(PresenceState::Offline)),
            Some(PresenceState::Offline)
        );
        assert_eq!(controller.on_activity(at(start, 10)), None);
        assert_eq!(controller.tick(at(start, 300)), None);
        assert_eq!(controller.on_activity(at(start, 310)), None);
    }

    #[test]
    fn unforcing_returns_automatic_state() {
        let start = Instant::now();
        let mut controller = PresenceController::new(start);
        let _ = controller.force(start, Some(PresenceState::Offline));
        let _ = controller.on_activity(at(start, 250));

        // Forced until now: 10 s since the activity, so the automatic state is Online.
        assert_eq!(
            controller.force(at(start, 260), None),
            Some(PresenceState::Online)
        );
        // 250 s after the activity: the automatic state is Unavailable.
        assert_eq!(
            controller.tick(at(start, 500)),
            Some(PresenceState::Unavailable)
        );
    }

    #[test]
    fn resume_detected_after_a_long_wall_gap() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut detector = ResumeDetector::new(start);

        assert!(detector.tick(start + Duration::from_secs(90), PERIOD));
        assert!(!detector.tick(start + Duration::from_secs(120), PERIOD));
    }

    #[test]
    fn no_resume_on_normal_ticks_or_clock_going_back() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut detector = ResumeDetector::new(start);

        assert!(!detector.tick(start + Duration::from_secs(30), PERIOD));
        assert!(!detector.tick(start + Duration::from_secs(60), PERIOD));
        // Exactly period + slack is not a resume.
        assert!(!detector.tick(start + Duration::from_secs(120), PERIOD));
        // The clock went back: not a resume, and the next tick counts from there.
        assert!(!detector.tick(start + Duration::from_secs(10), PERIOD));
        assert!(!detector.tick(start + Duration::from_secs(40), PERIOD));
    }
}

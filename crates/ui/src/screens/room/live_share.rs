//! Live location shares the user runs (W10, M5d-ui). Once the core confirms a live share, the app
//! sends the device position as a beacon every [`BEACON_INTERVAL`] until the share ends: at its
//! duration, when the user stops it, when the user leaves the room, or at logout.
//!
//! The device position is asked of the host once per tick, for all the shares together:
//! [`LiveShares::tick`] gives the number of the ask, the app asks the position and hands the
//! answer back to [`LiveShares::on_position`] with that number. An answer to an ask that is not
//! the awaited one is ignored. The core's answer to a beacon comes back through
//! [`LiveShares::on_answer`]. Beacons that fail [`ERROR_AFTER`] times in a row mark the share in
//! error, and the next one that works clears it. A `NotLive` answer means the share is over on
//! the server, so it is dropped.

use std::fmt;
use std::time::{Duration, Instant};

use lattice_core::api::timeline::{LiveLocationError, TimelineCmd, TimelineEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use crate::host::{GeoPosition, PositionError};
use crate::screens::message_dialogs::share_location::LiveStart;

/// How often a position beacon is sent while a live share runs.
pub const BEACON_INTERVAL: Duration = Duration::from_secs(30);

/// How many beacons fail in a row before the share shows an error.
const ERROR_AFTER: u32 = 3;

/// A live share the user runs in one room.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    /// The room the share is in.
    pub room: RoomId,
    /// When the share ends, by the local clock.
    ends: Instant,
    /// Beacons that failed in a row, by the position or by the answer. A beacon that works resets it.
    failures: u32,
}

impl Share {
    /// Whether the share shows an error: its last beacons failed.
    fn error(&self) -> bool {
        self.failures >= ERROR_AFTER
    }
}

/// What the room view shows of the live share of its room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banner {
    /// Whether the last beacons failed: the bar shows the error instead of the sharing line.
    pub error: bool,
}

/// The live shares the user runs, and the beacons they send.
#[derive(Default)]
pub struct LiveShares {
    /// One share per room.
    shares: Vec<Share>,
    /// The beacons sent and not answered yet: their request, and the room they are for.
    beacons: Vec<(RequestId, RoomId)>,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The number of the position ask the app awaits, `None` when none is awaited.
    ask: Option<u64>,
    /// The number the next ask gets.
    next_ask: u64,
}

impl fmt::Debug for LiveShares {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveShares")
            .field("shares", &self.shares.len())
            .field("beacons", &self.beacons.len())
            .field("outbox", &self.outbox.len())
            .field("asked", &self.ask.is_some())
            .finish()
    }
}

impl LiveShares {
    /// Starts the beacons of a live share the core confirmed. It replaces a share of the same
    /// room, and drops the position ask awaited: its answer belongs to the run before. The
    /// position the share starts from is the first beacon, sent now.
    pub fn start(&mut self, start: LiveStart, now: Instant) {
        let LiveStart {
            room,
            duration_ms,
            first,
            ..
        } = start;
        let ends = now + Duration::from_millis(duration_ms);
        self.shares.retain(|share| share.room != room);
        self.shares.push(Share {
            room: room.clone(),
            ends,
            failures: 0,
        });
        self.ask = None;
        self.send_beacon(&room, &first);
    }

    /// Whether any live share runs: the app ticks only then.
    pub fn is_active(&self) -> bool {
        !self.shares.is_empty()
    }

    /// Whether a live share runs in `room`.
    pub fn sharing(&self, room: &RoomId) -> bool {
        self.shares.iter().any(|share| &share.room == room)
    }

    /// The rooms a live share runs in.
    pub fn rooms(&self) -> Vec<RoomId> {
        self.shares.iter().map(|share| share.room.clone()).collect()
    }

    /// Drops the shares that ended. When shares remain and no position ask is awaited, asks for
    /// the position for the beacons due, and returns the number of that ask.
    pub fn tick(&mut self, now: Instant) -> Option<u64> {
        self.drop_ended(now);
        if self.ask.is_some() || !self.is_active() {
            return None;
        }
        let ask = self.next_ask;
        self.next_ask += 1;
        self.ask = Some(ask);
        Some(ask)
    }

    /// Applies the position the host gave for the ask `ask`: sends one beacon per share, or
    /// counts a failure for each share when the position is not there. An answer to another ask
    /// is ignored. The shares that ended by `now` get nothing.
    pub fn on_position(
        &mut self,
        ask: u64,
        result: Result<GeoPosition, PositionError>,
        now: Instant,
    ) {
        if self.ask != Some(ask) {
            return;
        }
        self.ask = None;
        self.drop_ended(now);
        match result {
            Ok(position) => {
                for room in self.rooms() {
                    self.send_beacon(&room, &position);
                }
            }
            Err(_) => {
                for share in &mut self.shares {
                    share.failures = share.failures.saturating_add(1);
                }
            }
        }
    }

    /// Takes the core's answer to a beacon of a share. Answers to other requests (the start and
    /// the stop of a share) are left to the dialogs, and are ignored here.
    pub fn on_answer(&mut self, event: &Event) {
        let Event::Timeline(TimelineEvt::LiveLocationAnswer { request, result }) = event else {
            return;
        };
        let Some(index) = self.beacons.iter().position(|(sent, _)| sent == request) else {
            return;
        };
        let (_, room) = self.beacons.remove(index);
        match result {
            Ok(()) => self.record(&room, true),
            Err(LiveLocationError::NotLive) => {
                self.shares.retain(|share| share.room != room);
                self.forget_ask_if_idle();
            }
            Err(_) => self.record(&room, false),
        }
    }

    /// Stops the share of `room`, if one runs: the core is asked to end it. Returns whether a
    /// share was running.
    pub fn stop(&mut self, room: &RoomId) -> bool {
        let before = self.shares.len();
        self.shares.retain(|share| &share.room != room);
        if self.shares.len() == before {
            return false;
        }
        self.forget_ask_if_idle();
        self.outbox
            .push(Command::Timeline(TimelineCmd::StopLiveLocation {
                request: RequestId::next(),
                room: room.clone(),
            }));
        true
    }

    /// Asks the core to end the user's live share in `room`, whether or not this run started it
    /// (the Stop of a tile: a share from before a restart is still live on the server). The core
    /// answers `Ok` when nothing is shared.
    pub fn stop_any(&mut self, room: &RoomId) {
        self.shares.retain(|share| &share.room != room);
        self.forget_ask_if_idle();
        self.outbox
            .push(Command::Timeline(TimelineCmd::StopLiveLocation {
                request: RequestId::next(),
                room: room.clone(),
            }));
    }

    /// Forgets the share of `room` once the user is no longer in it (left, kicked or banned
    /// elsewhere): nothing is sent, as the room is no longer joined.
    pub fn leave(&mut self, room: &RoomId) {
        self.shares.retain(|share| &share.room != room);
        self.forget_ask_if_idle();
    }

    /// Forgets every share and beacon, without sending anything: the session is gone.
    pub fn clear(&mut self) {
        self.shares.clear();
        self.beacons.clear();
        self.outbox.clear();
        self.ask = None;
    }

    /// Takes the commands the app sends to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// What the room view shows for `room` (the open room): `None` when no share runs there.
    pub fn banner(&self, room: Option<&RoomId>) -> Option<Banner> {
        let room = room?;
        self.shares
            .iter()
            .find(|share| &share.room == room)
            .map(|share| Banner {
                error: share.error(),
            })
    }

    /// Queues a beacon of `position` for `room`, and keeps its request until the answer.
    fn send_beacon(&mut self, room: &RoomId, position: &GeoPosition) {
        let request = RequestId::next();
        self.beacons.push((request, room.clone()));
        self.outbox.push(Command::Timeline(TimelineCmd::SendBeacon {
            request,
            room: room.clone(),
            latitude: position.latitude,
            longitude: position.longitude,
            accuracy_m: position.accuracy_m,
        }));
    }

    /// Drops the shares that ended by `now`, and the ask when no share remains. Each ended share
    /// is stopped on the server too: a new `beacon_info` with `live: false`.
    fn drop_ended(&mut self, now: Instant) {
        let (kept, ended): (Vec<Share>, Vec<Share>) = std::mem::take(&mut self.shares)
            .into_iter()
            .partition(|share| now < share.ends);
        self.shares = kept;
        for share in ended {
            self.outbox
                .push(Command::Timeline(TimelineCmd::StopLiveLocation {
                    request: RequestId::next(),
                    room: share.room,
                }));
        }
        self.forget_ask_if_idle();
    }

    /// Drops the awaited ask when no share runs: its position is not wanted any more.
    fn forget_ask_if_idle(&mut self) {
        if self.shares.is_empty() {
            self.ask = None;
        }
    }

    /// Counts a beacon of `room` as worked (`ok`) or failed.
    fn record(&mut self, room: &RoomId, ok: bool) {
        if let Some(share) = self.shares.iter_mut().find(|share| &share.room == room) {
            share.failures = if ok {
                0
            } else {
                share.failures.saturating_add(1)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str) -> RoomId {
        RoomId::from(id)
    }

    fn position() -> GeoPosition {
        GeoPosition {
            latitude: 48.8566,
            longitude: 2.3522,
            accuracy_m: Some(12.0),
        }
    }

    fn start(id: &str, duration_ms: u64) -> LiveStart {
        LiveStart {
            request: RequestId::next(),
            room: room(id),
            duration_ms,
            first: position(),
        }
    }

    fn beacon_request(outbox: &[Command]) -> Option<RequestId> {
        outbox.iter().find_map(|cmd| match cmd {
            Command::Timeline(TimelineCmd::SendBeacon { request, .. }) => Some(*request),
            _ => None,
        })
    }

    fn beacons(outbox: &[Command]) -> usize {
        outbox
            .iter()
            .filter(|cmd| matches!(cmd, Command::Timeline(TimelineCmd::SendBeacon { .. })))
            .count()
    }

    fn answer(request: RequestId, result: Result<(), LiveLocationError>) -> Event {
        Event::Timeline(TimelineEvt::LiveLocationAnswer { request, result })
    }

    #[test]
    fn start_then_tick_keeps_the_share_until_its_duration() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        assert!(shares.is_active());
        assert!(shares.sharing(&room("!a:x")));
        assert!(shares.tick(now + Duration::from_secs(59)).is_some());
        assert!(shares.tick(now + Duration::from_secs(60)).is_none());
        assert!(!shares.is_active());
    }

    fn stops(outbox: &[Command]) -> Vec<String> {
        outbox
            .iter()
            .filter_map(|cmd| match cmd {
                Command::Timeline(TimelineCmd::StopLiveLocation { room, .. }) => {
                    Some(room.as_str().to_owned())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn expiry_stops_the_share_on_the_server_once() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.start(start("!b:x", 120_000), now);
        shares.take_outbox();
        let first = shares.tick(now + Duration::from_secs(59)).expect("an ask");
        assert!(stops(&shares.take_outbox()).is_empty());
        shares.on_position(first, Ok(position()), now + Duration::from_secs(59));
        shares.take_outbox();
        let ask = shares.tick(now + Duration::from_secs(60)).expect("b runs");
        assert_eq!(stops(&shares.take_outbox()), vec!["!a:x".to_owned()]);
        shares.on_position(ask, Ok(position()), now + Duration::from_secs(61));
        assert_eq!(beacons(&shares.take_outbox()), 1);
        assert!(shares.tick(now + Duration::from_secs(120)).is_none());
        assert_eq!(stops(&shares.take_outbox()), vec!["!b:x".to_owned()]);
        assert!(shares.tick(now + Duration::from_secs(121)).is_none());
        assert!(stops(&shares.take_outbox()).is_empty());
    }

    #[test]
    fn stop_any_sends_a_stop_for_a_share_this_run_did_not_start() {
        let mut shares = LiveShares::default();
        assert!(!shares.stop(&room("!a:x")));
        shares.stop_any(&room("!a:x"));
        assert_eq!(stops(&shares.take_outbox()), vec!["!a:x".to_owned()]);
    }

    #[test]
    fn beacon_tick_only_while_sharing() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        assert!(shares.tick(now).is_none());
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        assert!(shares.tick(now + BEACON_INTERVAL).is_some());
    }

    #[test]
    fn start_sends_the_first_beacon_with_its_position() {
        let mut shares = LiveShares::default();
        shares.start(start("!a:x", 60_000), Instant::now());
        let outbox = shares.take_outbox();
        let Some(Command::Timeline(TimelineCmd::SendBeacon {
            room,
            latitude,
            longitude,
            accuracy_m,
            ..
        })) = outbox.first()
        else {
            panic!("a SendBeacon first, got {outbox:?}");
        };
        assert_eq!(room.as_str(), "!a:x");
        assert_eq!(*latitude, 48.8566);
        assert_eq!(*longitude, 2.3522);
        assert_eq!(*accuracy_m, Some(12.0));
    }

    #[test]
    fn position_sends_a_beacon_and_answer_keeps_the_count() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask, Ok(position()), now);
        let request = beacon_request(&shares.take_outbox()).expect("a SendBeacon");
        shares.on_answer(&answer(
            request,
            Err(LiveLocationError::Failed("x".to_owned())),
        ));
        assert_eq!(
            shares.banner(Some(&room("!a:x"))),
            Some(Banner { error: false })
        );
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask, Ok(position()), now);
        let request = beacon_request(&shares.take_outbox()).expect("a SendBeacon");
        shares.on_answer(&answer(request, Ok(())));
        assert_eq!(
            shares.banner(Some(&room("!a:x"))),
            Some(Banner { error: false })
        );
    }

    #[test]
    fn errors_after_three_failures() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        for failure in 1..=ERROR_AFTER {
            let ask = shares.tick(now).expect("an ask");
            shares.on_position(ask, Err(PositionError::Timeout), now);
            assert_eq!(
                shares.banner(Some(&room("!a:x"))),
                Some(Banner {
                    error: failure >= ERROR_AFTER
                })
            );
        }
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask, Ok(position()), now);
        let request = beacon_request(&shares.take_outbox()).expect("a SendBeacon");
        shares.on_answer(&answer(request, Ok(())));
        assert_eq!(
            shares.banner(Some(&room("!a:x"))),
            Some(Banner { error: false })
        );
    }

    #[test]
    fn not_live_answer_ends_the_share() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask, Ok(position()), now);
        let request = beacon_request(&shares.take_outbox()).expect("a SendBeacon");
        shares.on_answer(&answer(request, Err(LiveLocationError::NotLive)));
        assert!(!shares.sharing(&room("!a:x")));
        assert!(shares.banner(Some(&room("!a:x"))).is_none());
    }

    #[test]
    fn stop_sends_stop_only_when_sharing() {
        let mut shares = LiveShares::default();
        assert!(!shares.stop(&room("!a:x")));
        assert!(shares.take_outbox().is_empty());
        shares.start(start("!a:x", 60_000), Instant::now());
        shares.take_outbox();
        assert!(shares.stop(&room("!a:x")));
        let outbox = shares.take_outbox();
        assert!(matches!(
            outbox.as_slice(),
            [Command::Timeline(TimelineCmd::StopLiveLocation { room, .. })] if room.as_str() == "!a:x"
        ));
        assert!(!shares.is_active());
    }

    #[test]
    fn leave_forgets_the_share_of_the_room_without_sending() {
        let mut shares = LiveShares::default();
        shares.start(start("!a:x", 60_000), Instant::now());
        shares.start(start("!b:x", 60_000), Instant::now());
        shares.take_outbox();
        shares.leave(&room("!a:x"));
        assert!(!shares.sharing(&room("!a:x")));
        assert!(shares.sharing(&room("!b:x")));
        assert!(shares.take_outbox().is_empty());
    }

    #[test]
    fn position_after_expiry_sends_nothing() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now + Duration::from_secs(59)).expect("an ask");
        shares.on_position(ask, Ok(position()), now + Duration::from_secs(60));
        assert_eq!(beacons(&shares.take_outbox()), 0);
        assert!(!shares.is_active());
    }

    #[test]
    fn stale_seq_ignored() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask + 1, Ok(position()), now);
        assert!(shares.take_outbox().is_empty());
        shares.on_position(ask, Ok(position()), now);
        assert_eq!(beacons(&shares.take_outbox()), 1);
    }

    #[test]
    fn overlapping_ticks_ask_once() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 600_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        assert!(shares.tick(now + BEACON_INTERVAL).is_none());
        assert!(shares.tick(now + 2 * BEACON_INTERVAL).is_none());
        shares.on_position(ask, Ok(position()), now);
        assert!(shares.tick(now + 3 * BEACON_INTERVAL).is_some());
    }

    #[test]
    fn restart_ignores_old_position() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        shares.on_position(ask, Ok(position()), now);
        assert!(shares.take_outbox().is_empty());
    }

    #[test]
    fn one_beacon_per_share() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.start(start("!b:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.on_position(ask, Ok(position()), now);
        assert_eq!(beacons(&shares.take_outbox()), 2);
    }

    #[test]
    fn stop_of_the_last_share_drops_the_awaited_ask() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        assert!(shares.stop(&room("!a:x")));
        shares.take_outbox();
        shares.on_position(ask, Ok(position()), now);
        assert!(shares.take_outbox().is_empty());
    }

    #[test]
    fn clear_forgets_everything_without_sending() {
        let mut shares = LiveShares::default();
        let now = Instant::now();
        shares.start(start("!a:x", 60_000), now);
        shares.take_outbox();
        let ask = shares.tick(now).expect("an ask");
        shares.clear();
        assert!(!shares.is_active());
        assert!(shares.tick(now).is_none());
        shares.on_position(ask, Ok(position()), now);
        assert!(shares.take_outbox().is_empty());
    }

    #[test]
    fn banner_is_only_for_the_open_room() {
        let mut shares = LiveShares::default();
        shares.start(start("!a:x", 60_000), Instant::now());
        assert_eq!(
            shares.banner(Some(&room("!a:x"))),
            Some(Banner { error: false })
        );
        assert!(shares.banner(Some(&room("!b:x"))).is_none());
        assert!(shares.banner(None).is_none());
    }
}

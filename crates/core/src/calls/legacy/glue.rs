//! The glue between the signalling [`Machine`] and the media of a legacy 1:1 call: the machine's
//! effects are run against a [`Peer`] (the libwebrtc connection, see `media`) and an [`Outbox`]
//! (the room). The traits keep the glue testable with a fake peer, without a network.
//!
//! Remote candidates that arrive before the remote description is set wait in [`Runner`] and are
//! added right after it, in order. The machine's timers are returned to the caller, and [`drive`]
//! feeds them back as ticks.

use std::future::Future;
use std::time::{Duration, Instant};

use matrix_sdk::Room;
use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId};
use thiserror::Error;
use tokio::sync::{mpsc, watch};
use tracing::warn;

use super::event::{CallEvent, Candidate, Sdp, StreamMute, to_wire};
use super::machine::{Effect, Input, Machine, State, Timer};

/// What the glue can fail with. Any of them ends the media of the call.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum LegacyError {
    /// The peer connection failed (SDP, candidate or track).
    #[error("media: {0}")]
    Media(String),
    /// A call event could not be sent to the room.
    #[error("cannot send the call event: {0}")]
    Send(String),
}

/// A timer the machine asked for: the deadline in ms, and what it is for.
pub type Schedule = (u64, Timer);

/// The media side of a call: one peer connection. Each method is one step of the signalling.
pub trait Peer: Send {
    /// Creates the local offer (audio and video are received).
    fn create_offer(&mut self) -> impl Future<Output = Result<Sdp, LegacyError>> + Send;
    /// Creates the local answer to the remote offer.
    fn create_answer(&mut self) -> impl Future<Output = Result<Sdp, LegacyError>> + Send;
    /// Sets the local description (the offer or the answer we made).
    fn set_local(&mut self, sdp: Sdp) -> impl Future<Output = Result<(), LegacyError>> + Send;
    /// Sets the remote description (the peer's offer or answer).
    fn set_remote(&mut self, sdp: Sdp) -> impl Future<Output = Result<(), LegacyError>> + Send;
    /// Adds remote candidates. Only called once the remote description is set.
    fn add_candidates(
        &mut self,
        candidates: Vec<Candidate>,
    ) -> impl Future<Output = Result<(), LegacyError>> + Send;
    /// Enables or disables the microphone track (a muted microphone sends silence).
    fn set_microphone(&mut self, _enabled: bool) {}
    /// Enables or disables the camera track (a disabled camera sends black). No-op without a camera.
    fn set_camera(&mut self, _enabled: bool) {}
    /// Shows or hides the frames of the peer's camera: its video is muted (`true`) or not. A muted
    /// track decodes to black frames, so nothing is shown for it.
    fn set_remote_video_muted(&mut self, _muted: bool) {}
    /// Closes the connection and its tracks. Nothing is called after it.
    fn close(&mut self);
}

/// What the driver of a call is told: a machine input, the local answer to the ringing call (the
/// answer is created on the peer first, so it is not a plain [`Input`]), or a microphone or camera
/// change.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// Feed this input to the machine.
    Input(Input),
    /// Answer the ringing call: the local answer is created, set, and sent.
    Answer,
    /// Mute (`true`) or unmute (`false`) the microphone of the call.
    SetMicMuted(bool),
    /// Enable or disable the camera track of the call.
    SetCamera(bool),
    /// Tell the peer our mute state (`m.call.sdp_stream_metadata_changed`).
    SendStreamMetadata {
        /// Whether the microphone is muted.
        audio_muted: bool,
        /// Whether the camera is off.
        video_muted: bool,
    },
}

/// Where the call events and the call state go.
pub trait Outbox: Send {
    /// Sends `event` to the room.
    fn send(&mut self, event: CallEvent) -> impl Future<Output = Result<(), LegacyError>> + Send;
    /// The call state changed to `state`.
    fn state(&mut self, state: &State);
    /// Our mute state is now `mute`: the invite or answer sent from now on says it.
    fn set_stream_mute(&mut self, _mute: StreamMute) {}
}

/// Runs one call: the machine, its peer and its outbox. One runner per call.
pub struct Runner<P, O> {
    machine: Machine,
    peer: P,
    outbox: O,
    /// Whether the remote description is set: candidates may be added from then on.
    remote_set: bool,
    /// Remote candidates received before the remote description, in arrival order.
    waiting: Vec<Candidate>,
}

impl<P: Peer, O: Outbox> Runner<P, O> {
    /// A runner for `machine` over `peer` and `outbox`.
    pub fn new(machine: Machine, peer: P, outbox: O) -> Self {
        Self {
            machine,
            peer,
            outbox,
            remote_set: false,
            waiting: Vec::new(),
        }
    }

    /// The state of the call.
    pub fn state(&self) -> &State {
        self.machine.state()
    }

    /// Starts an outgoing call: the offer is created and set locally, then the machine sends the
    /// invite. Does nothing when a call is already running.
    pub async fn place(
        &mut self,
        now: u64,
        call_id: OwnedVoipId,
        invitee: Option<OwnedUserId>,
        lifetime_ms: Option<u64>,
    ) -> Result<Vec<Schedule>, LegacyError> {
        if *self.machine.state() != State::Idle {
            return Ok(Vec::new());
        }
        let offer = self.peer.create_offer().await?;
        self.peer.set_local(offer.clone()).await?;
        self.input(
            now,
            Input::Place {
                call_id,
                offer,
                invitee,
                lifetime_ms,
            },
        )
        .await
    }

    /// Answers the ringing call: the answer is created and set locally, then the machine sends
    /// it. Does nothing when no call is ringing.
    pub async fn answer(&mut self, now: u64) -> Result<Vec<Schedule>, LegacyError> {
        if !matches!(self.machine.state(), State::Ringing(_)) {
            return Ok(Vec::new());
        }
        let answer = self.peer.create_answer().await?;
        self.peer.set_local(answer.clone()).await?;
        self.input(now, Input::Answer { answer }).await
    }

    /// Feeds one input to the machine and runs its effects. Returns the timers to schedule.
    pub async fn input(&mut self, now: u64, input: Input) -> Result<Vec<Schedule>, LegacyError> {
        let effects = self.machine.handle(now, input);
        self.execute(effects).await
    }

    /// Tells the peer our mute state. Nothing is sent before the call is answered, nor to a
    /// version 0 peer (it has no such event); the answer still to come carries the state then.
    pub async fn send_stream_metadata(
        &mut self,
        audio_muted: bool,
        video_muted: bool,
    ) -> Result<(), LegacyError> {
        self.outbox.set_stream_mute(StreamMute {
            audio_muted,
            video_muted,
        });
        match self.machine.stream_metadata(audio_muted, video_muted) {
            Some(event) => self.outbox.send(event).await,
            None => Ok(()),
        }
    }

    /// Closes the peer connection (the call ended).
    pub fn close(&mut self) {
        self.peer.close();
    }

    /// Runs the effects in order. The first failure stops the run and is returned.
    async fn execute(&mut self, effects: Vec<Effect>) -> Result<Vec<Schedule>, LegacyError> {
        let mut schedules = Vec::new();
        for effect in effects {
            match effect {
                Effect::Send(event) => self.outbox.send(event).await?,
                Effect::SetRemote(sdp) => {
                    self.peer.set_remote(sdp).await?;
                    self.remote_set = true;
                    let waiting = std::mem::take(&mut self.waiting);
                    if !waiting.is_empty() {
                        self.peer.add_candidates(waiting).await?;
                    }
                }
                Effect::AddRemoteCandidates(candidates) => {
                    if self.remote_set {
                        self.peer.add_candidates(candidates).await?;
                    } else {
                        self.waiting.extend(candidates);
                    }
                }
                Effect::Renegotiate(sdp) => self.renegotiate(sdp).await?,
                Effect::PeerVideoMuted(muted) => self.peer.set_remote_video_muted(muted),
                Effect::Schedule { at_ms, timer } => schedules.push((at_ms, timer)),
                Effect::State(state) => self.outbox.state(&state),
            }
        }
        Ok(schedules)
    }

    /// A renegotiation from the peer. Only its answers are applied: answering a peer's offer needs
    /// a `m.call.negotiate` built by the machine, which is not there yet.
    async fn renegotiate(&mut self, sdp: Sdp) -> Result<(), LegacyError> {
        if sdp.session_type == "offer" {
            warn!("a renegotiation offer from the peer is not answered yet");
            return Ok(());
        }
        self.peer.set_remote(sdp).await
    }
}

/// Runs `commands` through the runner until the call ends or the commands close. `timers` are the
/// deadlines the runner already asked for (from [`Runner::place`]). A timer fires as [`Input::Tick`]
/// at its deadline. A failing media step is fed back as [`Input::MediaFailed`], which ends the call.
/// `started` is the clock origin of the machine.
pub async fn drive<P: Peer, O: Outbox>(
    mut runner: Runner<P, O>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    started: Instant,
    mut timers: Vec<Schedule>,
) {
    loop {
        let now = elapsed_ms(started);
        let next = timers.iter().map(|(at, _)| *at).min();
        let wait = tokio::time::sleep(Duration::from_millis(
            next.map_or(0, |at| at.saturating_sub(now)),
        ));
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                let now = elapsed_ms(started);
                timers.extend(step(&mut runner, now, command).await);
            }
            () = wait, if next.is_some() => {
                let now = elapsed_ms(started);
                timers.retain(|(at, _)| *at > now);
                timers.extend(step(&mut runner, now, Command::Input(Input::Tick)).await);
            }
        }
        if matches!(runner.state(), State::Ended(_)) {
            break;
        }
    }
    runner.close();
}

/// One command through the runner. A failing media step ends the call through the machine.
async fn step<P: Peer, O: Outbox>(
    runner: &mut Runner<P, O>,
    now: u64,
    command: Command,
) -> Vec<Schedule> {
    let result = match command {
        Command::Input(input) => runner.input(now, input).await,
        Command::Answer => runner.answer(now).await,
        Command::SetMicMuted(muted) => {
            runner.peer.set_microphone(!muted);
            Ok(Vec::new())
        }
        Command::SetCamera(enabled) => {
            runner.peer.set_camera(enabled);
            Ok(Vec::new())
        }
        Command::SendStreamMetadata {
            audio_muted,
            video_muted,
        } => runner
            .send_stream_metadata(audio_muted, video_muted)
            .await
            .map(|()| Vec::new()),
    };
    match result {
        Ok(schedules) => schedules,
        Err(err) => {
            warn!("legacy call media failed: {err}");
            runner
                .input(now, Input::MediaFailed)
                .await
                .unwrap_or_default()
        }
    }
}

/// Milliseconds since `started`, saturating.
pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The room as the outbox of a call: events are sent as room events, and the state is published on
/// `states` (the call screen reads it).
pub struct RoomOutbox {
    room: Room,
    states: watch::Sender<State>,
    /// Our mute state, for the stream metadata of the invite or the answer.
    mute: StreamMute,
}

impl RoomOutbox {
    /// An outbox that sends to `room` and publishes the state on `states`. The call starts muted as
    /// `mute` says.
    pub fn new(room: Room, states: watch::Sender<State>, mute: StreamMute) -> Self {
        Self { room, states, mute }
    }
}

impl Outbox for RoomOutbox {
    async fn send(&mut self, event: CallEvent) -> Result<(), LegacyError> {
        let content =
            to_wire(&event, self.mute).map_err(|err| LegacyError::Send(err.to_string()))?;
        self.room
            .send_raw(event_type(&event), content)
            .await
            .map_err(|err| LegacyError::Send(err.to_string()))?;
        Ok(())
    }

    fn state(&mut self, state: &State) {
        self.states.send_replace(state.clone());
    }

    fn set_stream_mute(&mut self, mute: StreamMute) {
        self.mute = mute;
    }
}

/// The room event type of a call event.
fn event_type(event: &CallEvent) -> &'static str {
    match event {
        CallEvent::Invite { .. } => "m.call.invite",
        CallEvent::Answer { .. } => "m.call.answer",
        CallEvent::Candidates { .. } => "m.call.candidates",
        CallEvent::Hangup { .. } => "m.call.hangup",
        CallEvent::Reject { .. } => "m.call.reject",
        CallEvent::SelectAnswer { .. } => "m.call.select_answer",
        CallEvent::Negotiate { .. } => "m.call.negotiate",
        CallEvent::SdpStreamMetadataChanged { .. } => "m.call.sdp_stream_metadata_changed",
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, PoisonError};

    use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, UInt};

    use super::super::event::{
        CallEvent as Event, Candidate, HangupReason, Sdp, StreamMute, Version,
    };
    use super::super::machine::{Input, Machine, State};
    use super::{Command, LegacyError, Outbox, Peer, Runner, event_type, step};

    /// What the fakes did, in order.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn push(&self, entry: impl Into<String>) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(entry.into());
        }

        fn entries(&self) -> Vec<String> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    /// A peer that records the steps and returns the SDP it was given, or fails `set_remote`.
    struct FakePeer {
        log: Log,
        fail_remote: bool,
    }

    impl Peer for FakePeer {
        async fn create_offer(&mut self) -> Result<Sdp, LegacyError> {
            self.log.push("create_offer");
            Ok(sdp("offer", "local-offer"))
        }

        async fn create_answer(&mut self) -> Result<Sdp, LegacyError> {
            self.log.push("create_answer");
            Ok(sdp("answer", "local-answer"))
        }

        async fn set_local(&mut self, sdp: Sdp) -> Result<(), LegacyError> {
            self.log.push(format!("set_local {}", sdp.session_type));
            Ok(())
        }

        async fn set_remote(&mut self, sdp: Sdp) -> Result<(), LegacyError> {
            if self.fail_remote {
                return Err(LegacyError::Media("no remote".to_owned()));
            }
            self.log.push(format!("set_remote {}", sdp.session_type));
            Ok(())
        }

        async fn add_candidates(&mut self, candidates: Vec<Candidate>) -> Result<(), LegacyError> {
            let texts: Vec<String> = candidates.into_iter().map(|c| c.candidate).collect();
            self.log.push(format!("add {}", texts.join(",")));
            Ok(())
        }

        fn set_remote_video_muted(&mut self, muted: bool) {
            self.log.push(format!("remote_video_muted {muted}"));
        }

        fn set_microphone(&mut self, enabled: bool) {
            self.log.push(format!("microphone enabled {enabled}"));
        }

        fn close(&mut self) {
            self.log.push("close");
        }
    }

    /// An outbox that records the events by room type and the states by name, and keeps the mute
    /// state the runner gave it.
    struct FakeOutbox {
        log: Log,
        mute: StreamMute,
    }

    impl Outbox for FakeOutbox {
        async fn send(&mut self, event: Event) -> Result<(), LegacyError> {
            self.log.push(format!("send {}", event_type(&event)));
            Ok(())
        }

        fn state(&mut self, state: &State) {
            let name = match state {
                State::Idle => "idle",
                State::Ringing(_) => "ringing",
                State::Inviting(_) => "inviting",
                State::Connecting(_) => "connecting",
                State::Connected(_) => "connected",
                State::Ended(_) => "ended",
            };
            self.log.push(format!("state {name}"));
        }

        fn set_stream_mute(&mut self, mute: StreamMute) {
            self.mute = mute;
        }
    }

    fn runner(fail_remote: bool) -> (Runner<FakePeer, FakeOutbox>, Log) {
        let log = Log::default();
        let machine = Machine::new(user("@me:example.org"), OwnedVoipId::from("ME"));
        let peer = FakePeer {
            log: log.clone(),
            fail_remote,
        };
        let outbox = FakeOutbox {
            log: log.clone(),
            mute: StreamMute::default(),
        };
        (Runner::new(machine, peer, outbox), log)
    }

    fn user(id: &str) -> OwnedUserId {
        OwnedUserId::try_from(id).expect("user id")
    }

    fn sdp(kind: &str, text: &str) -> Sdp {
        Sdp {
            session_type: kind.to_owned(),
            sdp: text.to_owned(),
        }
    }

    fn cand(text: &str) -> Candidate {
        Candidate {
            candidate: text.to_owned(),
            sdp_mid: Some("0".to_owned()),
            sdp_m_line_index: Some(UInt::new_saturating(0)),
        }
    }

    fn invite(call_id: &str, party: &str, offer: &str) -> Event {
        Event::Invite {
            call_id: OwnedVoipId::from(call_id),
            party_id: Some(OwnedVoipId::from(party)),
            version: Version::V1,
            lifetime: UInt::new_saturating(60_000),
            offer: sdp("offer", offer),
            invitee: None,
        }
    }

    fn candidates(call_id: &str, party: &str, texts: &[&str]) -> Event {
        Event::Candidates {
            call_id: OwnedVoipId::from(call_id),
            party_id: Some(OwnedVoipId::from(party)),
            version: Version::V1,
            candidates: texts.iter().map(|t| cand(t)).collect(),
        }
    }

    #[tokio::test]
    async fn remote_candidates_wait_for_the_remote_description() {
        let (mut runner, log) = runner(false);
        runner
            .execute(vec![
                super::Effect::AddRemoteCandidates(vec![cand("c1")]),
                super::Effect::SetRemote(sdp("offer", "remote")),
                super::Effect::AddRemoteCandidates(vec![cand("c2")]),
            ])
            .await
            .expect("execute");
        assert_eq!(log.entries(), ["set_remote offer", "add c1", "add c2"]);
    }

    #[tokio::test]
    async fn waiting_candidates_keep_their_arrival_order() {
        let (mut runner, log) = runner(false);
        runner
            .execute(vec![
                super::Effect::AddRemoteCandidates(vec![cand("c1"), cand("c2")]),
                super::Effect::AddRemoteCandidates(vec![cand("c3")]),
                super::Effect::SetRemote(sdp("answer", "remote")),
            ])
            .await
            .expect("execute");
        assert_eq!(log.entries(), ["set_remote answer", "add c1,c2,c3"]);
    }

    #[tokio::test]
    async fn failed_remote_description_adds_no_candidate() {
        let (mut runner, log) = runner(true);
        let result = runner
            .execute(vec![
                super::Effect::AddRemoteCandidates(vec![cand("c1")]),
                super::Effect::SetRemote(sdp("offer", "remote")),
            ])
            .await;
        assert_eq!(result, Err(LegacyError::Media("no remote".to_owned())));
        assert!(log.entries().is_empty());
    }

    #[tokio::test]
    async fn incoming_call_is_answered_with_its_buffered_candidates() {
        let (mut runner, log) = runner(false);
        runner
            .input(0, Input::Remote(invite("c-1", "PEER", "remote-offer")))
            .await
            .expect("invite");
        runner
            .input(10, Input::Remote(candidates("c-1", "PEER", &["r1", "r2"])))
            .await
            .expect("candidates");
        assert_eq!(log.entries(), ["set_remote offer", "state ringing"]);

        log.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
        runner.answer(20).await.expect("answer");
        assert_eq!(
            log.entries(),
            [
                "create_answer",
                "set_local answer",
                "send m.call.answer",
                "state connecting",
                "add r1,r2",
            ]
        );
    }

    #[tokio::test]
    async fn outgoing_call_sends_the_invite_after_the_offer_is_local() {
        let (mut runner, log) = runner(false);
        let schedules = runner
            .place(0, OwnedVoipId::from("c-2"), None, None)
            .await
            .expect("place");
        assert_eq!(
            log.entries(),
            [
                "create_offer",
                "set_local offer",
                "send m.call.invite",
                "state inviting",
            ]
        );
        assert_eq!(schedules.len(), 1);
    }

    #[tokio::test]
    async fn placing_while_busy_creates_no_offer() {
        let (mut runner, log) = runner(false);
        runner
            .place(0, OwnedVoipId::from("c-2"), None, None)
            .await
            .expect("first");
        log.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
        runner
            .place(5, OwnedVoipId::from("c-3"), None, None)
            .await
            .expect("second");
        assert!(log.entries().is_empty());
    }

    #[tokio::test]
    async fn peer_video_mute_effect_reaches_the_peer() {
        let (mut runner, log) = runner(false);
        runner
            .execute(vec![
                super::Effect::PeerVideoMuted(true),
                super::Effect::PeerVideoMuted(false),
            ])
            .await
            .expect("execute");
        assert_eq!(
            log.entries(),
            ["remote_video_muted true", "remote_video_muted false"]
        );
    }

    #[tokio::test]
    async fn stream_metadata_is_sent_once_the_call_is_answered() {
        let (mut runner, log) = runner(false);
        runner
            .send_stream_metadata(false, true)
            .await
            .expect("not answered");
        assert!(log.entries().is_empty());

        runner
            .input(0, Input::Remote(invite("c-1", "PEER", "remote-offer")))
            .await
            .expect("invite");
        runner.answer(20).await.expect("answer");
        log.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
        runner
            .send_stream_metadata(false, true)
            .await
            .expect("answered");
        assert_eq!(log.entries(), ["send m.call.sdp_stream_metadata_changed"]);
    }

    #[tokio::test]
    async fn mute_state_set_while_ringing_reaches_the_answer() {
        let (mut runner, log) = runner(false);
        runner
            .input(0, Input::Remote(invite("c-1", "PEER", "remote-offer")))
            .await
            .expect("invite");
        step(
            &mut runner,
            5,
            Command::SendStreamMetadata {
                audio_muted: true,
                video_muted: true,
            },
        )
        .await;
        assert_eq!(
            runner.outbox.mute,
            StreamMute {
                audio_muted: true,
                video_muted: true,
            }
        );
        log.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
        runner.answer(10).await.expect("answer");
        assert!(log.entries().contains(&"send m.call.answer".to_owned()));
        assert!(
            !log.entries()
                .contains(&"send m.call.sdp_stream_metadata_changed".to_owned())
        );
    }

    #[tokio::test]
    async fn muting_disables_the_microphone_and_unmuting_enables_it() {
        let (mut runner, log) = runner(false);
        step(&mut runner, 0, Command::SetMicMuted(true)).await;
        step(&mut runner, 0, Command::SetMicMuted(false)).await;
        assert_eq!(
            log.entries(),
            ["microphone enabled false", "microphone enabled true"]
        );
    }

    #[tokio::test]
    async fn answering_without_a_ringing_call_does_nothing() {
        let (mut runner, log) = runner(false);
        runner.answer(0).await.expect("answer");
        assert!(log.entries().is_empty());
    }

    #[tokio::test]
    async fn hangup_from_the_peer_ends_the_call_and_closes_the_peer() {
        let (mut runner, log) = runner(false);
        runner
            .input(0, Input::Remote(invite("c-1", "PEER", "remote-offer")))
            .await
            .expect("invite");
        runner
            .input(
                5,
                Input::Remote(Event::Hangup {
                    call_id: OwnedVoipId::from("c-1"),
                    party_id: Some(OwnedVoipId::from("PEER")),
                    version: Version::V1,
                    reason: HangupReason::UserHangup,
                }),
            )
            .await
            .expect("hangup");
        assert!(matches!(runner.state(), State::Ended(_)));
        runner.close();
        assert_eq!(log.entries().last().map(String::as_str), Some("close"));
    }
}

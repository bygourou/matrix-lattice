//! The legacy 1:1 call signalling as a pure state machine (MSC2746): no WebRTC, no IO.
//!
//! One [`Machine`] runs one call on this device. [`Machine::handle`] takes the time and one
//! [`Input`] (a local action, a media event, a remote event or a tick) and returns the
//! [`Effect`]s: events to send, SDP and candidates for the media, state changes and timers.
//! The caller runs the effects, and feeds [`Input::Tick`] back when a timer is due.

use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, UInt};

use super::event::{CallEvent, Candidate, HangupReason, STREAM_ID, Sdp, Version};

/// How long an invite is valid when the caller does not say: 60 s.
pub const DEFAULT_LIFETIME_MS: u64 = 60_000;
/// The shortest gap between two batches of local candidates: 200 ms.
pub const CANDIDATE_BATCH_MS: u64 = 200;

/// How long a connected call waits after ICE reports `disconnected` before it ends: a peer that
/// went away does not come back, and `failed` alone comes much later.
pub const ICE_DISCONNECT_GRACE_MS: u64 = 5_000;

/// The session of the other side. Unknown until its first answer (outgoing calls); locked
/// from the invite (incoming calls). `Locked(None)` is a version 0 peer, which has no party.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Peer {
    Unknown,
    Locked(Option<OwnedVoipId>),
}

/// Whether an event from `party` comes from the peer of `call`.
fn is_peer(call: &Call, party: Option<&OwnedVoipId>) -> bool {
    match &call.peer {
        Peer::Unknown => true,
        Peer::Locked(locked) => locked.as_ref() == party,
    }
}

/// The call of a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The call ID, shared by both sides.
    pub call_id: OwnedVoipId,
    /// The version we speak with the peer: ours until the peer says otherwise.
    pub version: Version,
    peer: Peer,
    /// When an invite still waiting for an answer expires (same clock as `handle`'s `now`).
    pub expires_at: Option<u64>,
}

/// Where the call is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// No call.
    Idle,
    /// An invite from the other side, not answered yet.
    Ringing(Call),
    /// Our invite is out, no answer yet.
    Inviting(Call),
    /// Answered on both sides, media is being negotiated.
    Connecting(Call),
    /// Media flows.
    Connected(Call),
    /// Over. Terminal: the machine ignores everything after it.
    Ended(EndReason),
}

/// Why a call ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// Hung up with this reason: by us, by the peer, or our invite timed out.
    Hangup(HangupReason),
    /// The callee declined.
    Rejected,
    /// Another session of the callee answered first.
    AnsweredElsewhere,
    /// Our side of the invite expired unanswered (nothing was sent).
    Expired,
}

/// The timers the machine asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    /// The invite expires: call [`Machine::handle`] with [`Input::Tick`] at the deadline.
    Expiry,
    /// The candidate batch is due.
    CandidateBatch,
    /// The ICE disconnection grace is over: the call ends if ICE is still disconnected.
    IceGrace,
}

/// What happens next, for the caller to run.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Send this event to the room. Version and party ID are filled in.
    Send(CallEvent),
    /// Set this remote description: the offer of an incoming call, or the answer of an outgoing one.
    SetRemote(Sdp),
    /// Add these remote candidates to the media. Never the end-of-candidates marker.
    AddRemoteCandidates(Vec<Candidate>),
    /// The peer renegotiates: answer the offer, or apply the answer.
    Renegotiate(Sdp),
    /// Call [`Machine::handle`] with [`Input::Tick`] at this time (ms, same clock as `now`).
    Schedule {
        /// The deadline.
        at_ms: u64,
        /// What it is for.
        timer: Timer,
    },
    /// The peer muted (`true`) or unmuted its video: its frames are not shown while it is muted.
    PeerVideoMuted(bool),
    /// The state changed to this.
    State(State),
}

/// What the caller feeds in.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Start an outgoing call with this SDP offer. `lifetime_ms` defaults to 60 s.
    Place {
        /// The new call.
        call_id: OwnedVoipId,
        /// The local offer.
        offer: Sdp,
        /// Only this user should answer; `None` for the room.
        invitee: Option<OwnedUserId>,
        /// How long the invite is valid, in ms.
        lifetime_ms: Option<u64>,
    },
    /// Answer the ringing call with this local SDP answer.
    Answer {
        /// The local answer.
        answer: Sdp,
    },
    /// Decline the ringing call.
    Reject,
    /// End the call with this reason.
    Hangup(HangupReason),
    /// A local ICE candidate (media is ready).
    LocalCandidate(Candidate),
    /// Local candidate gathering is complete.
    LocalCandidatesDone,
    /// ICE connected: media flows.
    Connected,
    /// ICE failed: `ice_failed` before media flowed, `ice_timeout` after.
    IceFailed,
    /// ICE reports `disconnected`: the call ends unless it connects again within the grace.
    IceDisconnected,
    /// Local media could not start.
    MediaFailed,
    /// A legacy call event from the room, sent by the peer.
    Remote(CallEvent),
    /// A legacy call event from another session of our own user (W16.9e). Our own session's echo is
    /// ignored; while ringing, another session's answer or decline ends the ring.
    Own(CallEvent),
    /// A timer is due (see [`Timer`]).
    Tick,
}

/// The signalling of one call on this device.
#[derive(Debug)]
pub struct Machine {
    /// Our user: the invitee check.
    me: OwnedUserId,
    /// Our session for this call.
    party: OwnedVoipId,
    state: State,
    /// Local candidates not sent yet.
    pending: Vec<Candidate>,
    /// When the last candidate batch went out.
    last_batch_at: Option<u64>,
    /// Whether a candidate-batch timer is already scheduled.
    batch_scheduled: bool,
    /// Remote candidates that cannot be applied yet, with the session they came from.
    buffered: Vec<(Option<OwnedVoipId>, Candidate)>,
    /// When ICE reported `disconnected` on a connected call, until it connects again.
    disconnected_since: Option<u64>,
}

impl Machine {
    /// A machine for `me`, speaking as `party` in its calls. Idle.
    pub fn new(me: OwnedUserId, party: OwnedVoipId) -> Self {
        Self {
            me,
            party,
            state: State::Idle,
            pending: Vec::new(),
            last_batch_at: None,
            batch_scheduled: false,
            buffered: Vec::new(),
            disconnected_since: None,
        }
    }

    /// The current state.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The `m.call.sdp_stream_metadata_changed` that tells the peer our mute state, once the call is
    /// answered. `None` before that, and for a version 0 peer, which has no such event.
    pub fn stream_metadata(&self, audio_muted: bool, video_muted: bool) -> Option<CallEvent> {
        let (State::Connecting(call) | State::Connected(call)) = &self.state else {
            return None;
        };
        if call.version != Version::V1 {
            return None;
        }
        Some(CallEvent::SdpStreamMetadataChanged {
            call_id: call.call_id.clone(),
            party_id: self.party.clone(),
            version: call.version,
            stream_id: STREAM_ID.to_owned(),
            audio_muted,
            video_muted,
        })
    }

    /// Takes one input at time `now` (ms) and returns what to do next.
    pub fn handle(&mut self, now: u64, input: Input) -> Vec<Effect> {
        let mut out = Vec::new();
        if matches!(self.state, State::Ended(_)) {
            return out;
        }
        match input {
            Input::Place {
                call_id,
                offer,
                invitee,
                lifetime_ms,
            } => {
                self.place(now, call_id, offer, invitee, lifetime_ms, &mut out);
            }
            Input::Answer { answer } => self.answer(now, answer, &mut out),
            Input::Reject => self.reject(&mut out),
            Input::Hangup(reason) => self.hang_up(reason, &mut out),
            Input::LocalCandidate(candidate) => {
                self.pending.push(candidate);
                self.flush(now, &mut out);
            }
            Input::LocalCandidatesDone => {
                self.pending.push(Candidate::end_of_candidates());
                self.flush(now, &mut out);
            }
            Input::Connected => self.connected(&mut out),
            Input::IceFailed => {
                let reason = if matches!(self.state, State::Connected(_)) {
                    HangupReason::IceTimeout
                } else {
                    HangupReason::IceFailed
                };
                self.hang_up(reason, &mut out);
            }
            Input::IceDisconnected => self.ice_disconnected(now, &mut out),
            Input::MediaFailed => self.hang_up(HangupReason::UserMediaFailed, &mut out),
            Input::Remote(event) => self.remote(now, event, &mut out),
            Input::Own(event) => self.own(event, &mut out),
            Input::Tick => self.tick(now, &mut out),
        }
        out
    }

    fn place(
        &mut self,
        now: u64,
        call_id: OwnedVoipId,
        offer: Sdp,
        invitee: Option<OwnedUserId>,
        lifetime_ms: Option<u64>,
        out: &mut Vec<Effect>,
    ) {
        if self.state != State::Idle {
            return;
        }
        let lifetime = lifetime_ms.unwrap_or(DEFAULT_LIFETIME_MS);
        let expires_at = now.saturating_add(lifetime);
        self.reset_call();
        out.push(Effect::Send(CallEvent::Invite {
            call_id: call_id.clone(),
            party_id: Some(self.party.clone()),
            version: Version::V1,
            lifetime: UInt::new_saturating(lifetime),
            offer,
            invitee,
        }));
        out.push(Effect::Schedule {
            at_ms: expires_at,
            timer: Timer::Expiry,
        });
        let call = Call {
            call_id,
            version: Version::V1,
            peer: Peer::Unknown,
            expires_at: Some(expires_at),
        };
        self.set(State::Inviting(call), out);
    }

    fn answer(&mut self, now: u64, answer: Sdp, out: &mut Vec<Effect>) {
        let State::Ringing(call) = self.state.clone() else {
            return;
        };
        out.push(Effect::Send(CallEvent::Answer {
            call_id: call.call_id.clone(),
            party_id: self.party_for(call.version),
            version: call.version,
            answer,
        }));
        self.set(
            State::Connecting(Call {
                expires_at: None,
                ..call
            }),
            out,
        );
        self.apply_buffered(out);
        self.flush(now, out);
    }

    fn reject(&mut self, out: &mut Vec<Effect>) {
        let State::Ringing(call) = self.state.clone() else {
            return;
        };
        let event = match call.version {
            Version::V1 => CallEvent::Reject {
                call_id: call.call_id,
                party_id: self.party.clone(),
                version: Version::V1,
            },
            // Version 0 has no reject: a busy hangup is how it declines.
            Version::V0 => CallEvent::Hangup {
                call_id: call.call_id,
                party_id: None,
                version: Version::V0,
                reason: HangupReason::UserBusy,
            },
        };
        out.push(Effect::Send(event));
        self.set(State::Ended(EndReason::Rejected), out);
    }

    fn hang_up(&mut self, reason: HangupReason, out: &mut Vec<Effect>) {
        let Some(call) = self.current() else {
            return;
        };
        out.push(Effect::Send(CallEvent::Hangup {
            call_id: call.call_id.clone(),
            party_id: self.party_for(call.version),
            version: call.version,
            reason: reason.clone(),
        }));
        self.set(State::Ended(EndReason::Hangup(reason)), out);
    }

    fn connected(&mut self, out: &mut Vec<Effect>) {
        self.disconnected_since = None;
        if let State::Connecting(call) = self.state.clone() {
            self.set(State::Connected(call), out);
        }
    }

    /// ICE lost its connection: a connected call gets the grace before it ends (see
    /// [`ICE_DISCONNECT_GRACE_MS`]). Other states are not affected.
    fn ice_disconnected(&mut self, now: u64, out: &mut Vec<Effect>) {
        if !matches!(self.state, State::Connected(_)) || self.disconnected_since.is_some() {
            return;
        }
        self.disconnected_since = Some(now);
        out.push(Effect::Schedule {
            at_ms: now.saturating_add(ICE_DISCONNECT_GRACE_MS),
            timer: Timer::IceGrace,
        });
    }

    fn tick(&mut self, now: u64, out: &mut Vec<Effect>) {
        let grace_over = self
            .disconnected_since
            .is_some_and(|since| now >= since.saturating_add(ICE_DISCONNECT_GRACE_MS));
        if grace_over && matches!(self.state, State::Connected(_)) {
            self.disconnected_since = None;
            self.hang_up(HangupReason::IceTimeout, out);
            return;
        }
        match self.state.clone() {
            State::Inviting(call) if call.expires_at.is_some_and(|at| at <= now) => {
                out.push(Effect::Send(CallEvent::Hangup {
                    call_id: call.call_id.clone(),
                    party_id: self.party_for(call.version),
                    version: call.version,
                    reason: HangupReason::InviteTimeout,
                }));
                self.set(
                    State::Ended(EndReason::Hangup(HangupReason::InviteTimeout)),
                    out,
                );
            }
            State::Ringing(call) if call.expires_at.is_some_and(|at| at <= now) => {
                self.set(State::Ended(EndReason::Expired), out);
            }
            _ => {}
        }
        self.flush(now, out);
    }

    /// Sends the pending local candidates as one batch, if the batch gap has passed. Otherwise
    /// schedules the batch timer (once).
    fn flush(&mut self, now: u64, out: &mut Vec<Effect>) {
        if self.pending.is_empty() {
            self.batch_scheduled = false;
            return;
        }
        let Some(call) = self.sendable() else {
            return;
        };
        let due = self
            .last_batch_at
            .map_or(now, |at| at.saturating_add(CANDIDATE_BATCH_MS));
        if now < due {
            if !self.batch_scheduled {
                self.batch_scheduled = true;
                out.push(Effect::Schedule {
                    at_ms: due,
                    timer: Timer::CandidateBatch,
                });
            }
            return;
        }
        let candidates = std::mem::take(&mut self.pending);
        self.last_batch_at = Some(now);
        self.batch_scheduled = false;
        out.push(Effect::Send(CallEvent::Candidates {
            call_id: call.call_id.clone(),
            party_id: self.party_for(call.version),
            version: call.version,
            candidates,
        }));
    }

    fn remote(&mut self, now: u64, event: CallEvent, out: &mut Vec<Effect>) {
        if let CallEvent::Invite { .. } = event {
            self.incoming_invite(now, event, out);
            return;
        }
        let Some(call) = self.current() else {
            return;
        };
        if call.call_id != *event.call_id() || !is_peer(&call, event.party_id()) {
            return;
        }
        match (self.state.clone(), event) {
            (
                State::Inviting(call),
                CallEvent::Answer {
                    party_id,
                    version,
                    answer,
                    ..
                },
            ) => self.answered(now, call, party_id, version, answer, out),
            (
                State::Inviting(_) | State::Ringing(_),
                CallEvent::Candidates {
                    party_id,
                    candidates,
                    ..
                },
            ) => {
                self.buffered
                    .extend(candidates.into_iter().map(|c| (party_id.clone(), c)));
            }
            (
                State::Connecting(_) | State::Connected(_),
                CallEvent::Candidates { candidates, .. },
            ) => {
                let ready: Vec<Candidate> =
                    candidates.into_iter().filter(|c| !c.is_end()).collect();
                if !ready.is_empty() {
                    out.push(Effect::AddRemoteCandidates(ready));
                }
            }
            (_, CallEvent::Hangup { reason, .. }) => {
                self.set(State::Ended(EndReason::Hangup(reason)), out);
            }
            (State::Inviting(_), CallEvent::Reject { .. }) => {
                self.set(State::Ended(EndReason::Rejected), out);
            }
            (
                State::Ringing(_) | State::Connecting(_),
                CallEvent::SelectAnswer {
                    selected_party_id, ..
                },
            ) => {
                if selected_party_id != self.party {
                    self.set(State::Ended(EndReason::AnsweredElsewhere), out);
                }
            }
            (
                State::Connecting(_) | State::Connected(_),
                CallEvent::Negotiate { description, .. },
            ) => {
                out.push(Effect::Renegotiate(description));
            }
            (
                State::Connecting(_) | State::Connected(_),
                CallEvent::SdpStreamMetadataChanged { video_muted, .. },
            ) => {
                out.push(Effect::PeerVideoMuted(video_muted));
            }
            _ => {}
        }
    }

    /// An event of another session of our user. Only a ring is affected: another session that
    /// answers ends it as answered elsewhere; a decline from another session ends it as rejected.
    fn own(&mut self, event: CallEvent, out: &mut Vec<Effect>) {
        let State::Ringing(call) = &self.state else {
            return;
        };
        if call.call_id != *event.call_id() || event.party_id() == Some(&self.party) {
            return;
        }
        let reason = match event {
            CallEvent::Answer { .. } | CallEvent::SelectAnswer { .. } => {
                EndReason::AnsweredElsewhere
            }
            CallEvent::Reject { .. } | CallEvent::Hangup { .. } => EndReason::Rejected,
            CallEvent::Invite { .. }
            | CallEvent::Candidates { .. }
            | CallEvent::Negotiate { .. }
            | CallEvent::SdpStreamMetadataChanged { .. } => return,
        };
        self.set(State::Ended(reason), out);
    }

    /// The peer answered our invite: its session is locked, the answer goes to the media, the
    /// answer is selected (version 1), and the candidates that waited for it are applied.
    fn answered(
        &mut self,
        now: u64,
        call: Call,
        party_id: Option<OwnedVoipId>,
        version: Version,
        answer: Sdp,
        out: &mut Vec<Effect>,
    ) {
        if let (Version::V1, Some(selected)) = (version, party_id.clone()) {
            out.push(Effect::Send(CallEvent::SelectAnswer {
                call_id: call.call_id.clone(),
                party_id: self.party.clone(),
                selected_party_id: selected,
                version: Version::V1,
            }));
        }
        out.push(Effect::SetRemote(answer));
        let next = Call {
            peer: Peer::Locked(party_id),
            version,
            expires_at: None,
            ..call
        };
        self.set(State::Connecting(next), out);
        self.apply_buffered(out);
        self.flush(now, out);
    }

    /// An invite from the other side. An idle machine rings. While our own invite is out, two
    /// invites for different calls are a glare: the lower call ID wins, the other side yields.
    /// Any other call while busy gets a busy hangup.
    fn incoming_invite(&mut self, now: u64, event: CallEvent, out: &mut Vec<Effect>) {
        let CallEvent::Invite {
            call_id,
            party_id,
            version,
            lifetime,
            offer,
            invitee,
        } = event
        else {
            return;
        };
        if invitee.as_ref().is_some_and(|who| *who != self.me) {
            return;
        }
        let invite = Call {
            call_id: call_id.clone(),
            version,
            peer: Peer::Locked(party_id.clone()),
            expires_at: None,
        };
        match self.state.clone() {
            State::Idle => self.ring(now, invite, offer, lifetime, out),
            State::Inviting(ours) if ours.call_id != call_id => {
                if call_id.as_str() < ours.call_id.as_str() {
                    self.ring(now, invite, offer, lifetime, out);
                }
            }
            State::Ringing(call) | State::Connecting(call) | State::Connected(call)
                if call.call_id != call_id =>
            {
                out.push(Effect::Send(CallEvent::Hangup {
                    call_id,
                    party_id: self.party_for(version),
                    version,
                    reason: HangupReason::UserBusy,
                }));
            }
            // The same invite again, or a call that already ended: nothing to do.
            _ => {}
        }
    }

    /// Starts ringing for `invite`, which expires after its lifetime.
    fn ring(&mut self, now: u64, invite: Call, offer: Sdp, lifetime: UInt, out: &mut Vec<Effect>) {
        let expires_at = now.saturating_add(u64::from(lifetime));
        self.reset_call();
        out.push(Effect::SetRemote(offer));
        out.push(Effect::Schedule {
            at_ms: expires_at,
            timer: Timer::Expiry,
        });
        self.set(
            State::Ringing(Call {
                expires_at: Some(expires_at),
                ..invite
            }),
            out,
        );
    }

    /// The call of an active state (ringing, inviting, connecting, connected).
    fn current(&self) -> Option<Call> {
        match &self.state {
            State::Ringing(call)
            | State::Inviting(call)
            | State::Connecting(call)
            | State::Connected(call) => Some(call.clone()),
            State::Idle | State::Ended(_) => None,
        }
    }

    /// The call, if its state may send local candidates (the invite is out, or it is answered).
    fn sendable(&self) -> Option<Call> {
        match &self.state {
            State::Inviting(call) | State::Connecting(call) | State::Connected(call) => {
                Some(call.clone())
            }
            State::Idle | State::Ringing(_) | State::Ended(_) => None,
        }
    }

    /// Our party ID for an event of `version`: version 0 events carry none.
    fn party_for(&self, version: Version) -> Option<OwnedVoipId> {
        match version {
            Version::V0 => None,
            Version::V1 => Some(self.party.clone()),
        }
    }

    /// Applies the buffered remote candidates of the peer we now talk to.
    fn apply_buffered(&mut self, out: &mut Vec<Effect>) {
        let Some(call) = self.current() else {
            return;
        };
        let buffered = std::mem::take(&mut self.buffered);
        let ready: Vec<Candidate> = buffered
            .into_iter()
            .filter(|(party, c)| !c.is_end() && is_peer(&call, party.as_ref()))
            .map(|(_, c)| c)
            .collect();
        if !ready.is_empty() {
            out.push(Effect::AddRemoteCandidates(ready));
        }
    }

    /// Forgets the candidates of the previous call.
    fn reset_call(&mut self) {
        self.pending.clear();
        self.buffered.clear();
        self.last_batch_at = None;
        self.batch_scheduled = false;
    }

    /// Changes the state and reports it. Ending the call forgets its candidates.
    fn set(&mut self, next: State, out: &mut Vec<Effect>) {
        if matches!(next, State::Ended(_)) {
            self.reset_call();
        }
        self.state = next.clone();
        out.push(Effect::State(next));
    }
}

#[cfg(test)]
mod tests;

use matrix_sdk::ruma::{OwnedUserId, OwnedVoipId, UInt};

use super::*;
use crate::calls::legacy::event::{CallEvent, Candidate, HangupReason, Sdp, Version};

const ME: &str = "@me:localhost";
const OTHER: &str = "@other:localhost";

fn me() -> OwnedUserId {
    OwnedUserId::try_from(ME).expect("user id")
}

fn vid(s: &str) -> OwnedVoipId {
    OwnedVoipId::from(s)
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
        sdp_mid: None,
        sdp_m_line_index: None,
    }
}

fn lifetime() -> UInt {
    UInt::new_saturating(DEFAULT_LIFETIME_MS)
}

/// A machine of ours: user `@me`, session `ours`.
fn machine() -> Machine {
    Machine::new(me(), vid("ours"))
}

/// An invite from the other side, for `@me` unless `invitee` says otherwise.
fn invite(call: &str, party: Option<&str>, version: Version, invitee: Option<&str>) -> CallEvent {
    CallEvent::Invite {
        call_id: vid(call),
        party_id: party.map(vid),
        version,
        lifetime: lifetime(),
        offer: sdp("offer", "remote-offer"),
        invitee: invitee.map(|u| OwnedUserId::try_from(u).expect("user id")),
    }
}

fn answer(call: &str, party: Option<&str>, version: Version) -> CallEvent {
    CallEvent::Answer {
        call_id: vid(call),
        party_id: party.map(vid),
        version,
        answer: sdp("answer", "remote-answer"),
    }
}

fn candidates(call: &str, party: Option<&str>, list: Vec<Candidate>) -> CallEvent {
    CallEvent::Candidates {
        call_id: vid(call),
        party_id: party.map(vid),
        version: Version::V1,
        candidates: list,
    }
}

fn hangup(call: &str, party: Option<&str>, reason: HangupReason) -> CallEvent {
    CallEvent::Hangup {
        call_id: vid(call),
        party_id: party.map(vid),
        version: Version::V1,
        reason,
    }
}

fn place(m: &mut Machine, now: u64, call: &str) -> Vec<Effect> {
    m.handle(
        now,
        Input::Place {
            call_id: vid(call),
            offer: sdp("offer", "local-offer"),
            invitee: None,
            lifetime_ms: None,
        },
    )
}

/// An outgoing call of ours, invited at t=0, not answered yet.
fn inviting() -> Machine {
    let mut m = machine();
    place(&mut m, 0, "call-a");
    m
}

/// An outgoing call answered by `party` (version 1): connecting.
fn connecting() -> Machine {
    let mut m = inviting();
    m.handle(
        0,
        Input::Remote(answer("call-a", Some("peer"), Version::V1)),
    );
    m
}

/// A connecting call that has media: connected.
fn connected() -> Machine {
    let mut m = connecting();
    m.handle(0, Input::Connected);
    m
}

/// An incoming call from `@other`'s session `peer`, ringing at t=0.
fn ringing() -> Machine {
    let mut m = machine();
    m.handle(
        0,
        Input::Remote(invite("call-b", Some("peer"), Version::V1, None)),
    );
    m
}

fn kind(state: &State) -> &'static str {
    match state {
        State::Idle => "idle",
        State::Ringing(_) => "ringing",
        State::Inviting(_) => "inviting",
        State::Connecting(_) => "connecting",
        State::Connected(_) => "connected",
        State::Ended(_) => "ended",
    }
}

fn sent(effects: &[Effect]) -> Vec<&CallEvent> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Send(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn added(effects: &[Effect]) -> Vec<Vec<Candidate>> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::AddRemoteCandidates(list) => Some(list.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn state_transitions_table() {
    type Setup = fn() -> Machine;
    let rows: Vec<(&str, Setup, u64, Input, &str)> = vec![
        (
            "hangup_while_idle_is_ignored",
            machine,
            0,
            Input::Hangup(HangupReason::UserHangup),
            "idle",
        ),
        (
            "place_from_idle_invites",
            machine,
            0,
            place_input("call-a"),
            "inviting",
        ),
        (
            "place_while_inviting_is_ignored",
            inviting,
            1,
            place_input("call-z"),
            "inviting",
        ),
        (
            "invite_while_idle_rings",
            machine,
            0,
            Input::Remote(invite("call-b", Some("peer"), Version::V1, None)),
            "ringing",
        ),
        (
            "invite_v0_while_idle_rings",
            machine,
            0,
            Input::Remote(invite("call-b", None, Version::V0, None)),
            "ringing",
        ),
        (
            "invite_for_other_user_is_ignored",
            machine,
            0,
            Input::Remote(invite("call-b", Some("peer"), Version::V1, Some(OTHER))),
            "idle",
        ),
        (
            "invite_for_me_rings",
            machine,
            0,
            Input::Remote(invite("call-b", Some("peer"), Version::V1, Some(ME))),
            "ringing",
        ),
        (
            "answer_while_inviting_connects",
            inviting,
            0,
            Input::Remote(answer("call-a", Some("peer"), Version::V1)),
            "connecting",
        ),
        (
            "answer_from_second_party_is_ignored",
            connecting,
            0,
            Input::Remote(answer("call-a", Some("other-fork"), Version::V1)),
            "connecting",
        ),
        (
            "answer_for_other_call_is_ignored",
            inviting,
            0,
            Input::Remote(answer("call-x", Some("peer"), Version::V1)),
            "inviting",
        ),
        (
            "answer_while_ringing_is_ignored",
            ringing,
            0,
            Input::Remote(answer("call-b", Some("peer"), Version::V1)),
            "ringing",
        ),
        (
            "local_answer_connects",
            ringing,
            0,
            Input::Answer {
                answer: sdp("answer", "local"),
            },
            "connecting",
        ),
        (
            "media_connected_connects",
            connecting,
            0,
            Input::Connected,
            "connected",
        ),
        (
            "ice_failed_before_media_ends",
            connecting,
            0,
            Input::IceFailed,
            "ended",
        ),
        (
            "ice_failed_after_media_ends",
            connected,
            0,
            Input::IceFailed,
            "ended",
        ),
        (
            "media_failed_while_inviting_ends",
            inviting,
            0,
            Input::MediaFailed,
            "ended",
        ),
        (
            "hangup_from_peer_ends_connected",
            connected,
            0,
            Input::Remote(hangup("call-a", Some("peer"), HangupReason::UserHangup)),
            "ended",
        ),
        (
            "hangup_from_stranger_is_ignored",
            connecting,
            0,
            Input::Remote(hangup("call-a", Some("stranger"), HangupReason::UserHangup)),
            "connecting",
        ),
        (
            "hangup_for_other_call_is_ignored",
            connected,
            0,
            Input::Remote(hangup("call-x", Some("peer"), HangupReason::UserHangup)),
            "connected",
        ),
        (
            "hangup_while_ringing_ends",
            ringing,
            0,
            Input::Remote(hangup("call-b", Some("peer"), HangupReason::UserHangup)),
            "ended",
        ),
        (
            "reject_from_callee_ends_inviting",
            inviting,
            0,
            Input::Remote(CallEvent::Reject {
                call_id: vid("call-a"),
                party_id: vid("peer"),
                version: Version::V1,
            }),
            "ended",
        ),
        (
            "reject_locally_ends_ringing",
            ringing,
            0,
            Input::Reject,
            "ended",
        ),
        (
            "select_answer_to_other_ends_ringing",
            ringing,
            0,
            Input::Remote(select_answer("call-b", "peer", "someone-else")),
            "ended",
        ),
        (
            "select_answer_to_us_keeps_ringing_answer",
            connecting_callee,
            0,
            Input::Remote(select_answer("call-b", "peer", "ours")),
            "connecting",
        ),
        (
            "ringing_expires",
            ringing,
            DEFAULT_LIFETIME_MS,
            Input::Tick,
            "ended",
        ),
        (
            "invite_expires_while_inviting",
            inviting,
            DEFAULT_LIFETIME_MS,
            Input::Tick,
            "ended",
        ),
        (
            "invite_not_expired_yet",
            inviting,
            DEFAULT_LIFETIME_MS - 1,
            Input::Tick,
            "inviting",
        ),
        (
            "glare_lower_call_id_yields",
            inviting_b,
            0,
            Input::Remote(invite("call-a", Some("peer"), Version::V1, None)),
            "ringing",
        ),
        (
            "glare_higher_call_id_keeps_call",
            inviting,
            0,
            Input::Remote(invite("call-b", Some("peer"), Version::V1, None)),
            "inviting",
        ),
        (
            "busy_invite_while_ringing_is_declined",
            ringing,
            0,
            Input::Remote(invite("call-c", Some("peer-c"), Version::V1, None)),
            "ringing",
        ),
        (
            "busy_invite_while_connected_is_declined",
            connected,
            0,
            Input::Remote(invite("call-c", Some("peer-c"), Version::V1, None)),
            "connected",
        ),
        (
            "duplicate_invite_is_ignored",
            ringing,
            0,
            Input::Remote(invite("call-b", Some("peer"), Version::V1, None)),
            "ringing",
        ),
        (
            "events_for_other_call_ignored_while_ringing",
            ringing,
            0,
            Input::Remote(candidates("call-x", Some("peer"), vec![cand("c")])),
            "ringing",
        ),
        (
            "ended_is_terminal_for_place",
            ended,
            0,
            place_input("call-z"),
            "ended",
        ),
        (
            "ended_is_terminal_for_invite",
            ended,
            0,
            Input::Remote(invite("call-q", Some("peer"), Version::V1, None)),
            "ended",
        ),
        (
            "negotiate_keeps_connected",
            connected,
            0,
            Input::Remote(negotiate("call-a", "peer")),
            "connected",
        ),
    ];
    for (name, setup, now, input, expected) in rows {
        let mut m = setup();
        m.handle(now, input);
        assert_eq!(kind(m.state()), expected, "{name}");
    }
}

fn place_input(call: &str) -> Input {
    Input::Place {
        call_id: vid(call),
        offer: sdp("offer", "local-offer"),
        invitee: None,
        lifetime_ms: None,
    }
}

fn select_answer(call: &str, party: &str, selected: &str) -> CallEvent {
    CallEvent::SelectAnswer {
        call_id: vid(call),
        party_id: vid(party),
        selected_party_id: vid(selected),
        version: Version::V1,
    }
}

fn negotiate(call: &str, party: &str) -> CallEvent {
    CallEvent::Negotiate {
        call_id: vid(call),
        party_id: vid(party),
        version: Version::V1,
        lifetime: lifetime(),
        description: sdp("offer", "renegotiation"),
    }
}

/// A callee answered locally: connecting, with `peer` as the caller.
fn connecting_callee() -> Machine {
    let mut m = ringing();
    m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    m
}

/// An outgoing call of ours with the lower-than-ours call ID `call-b`, so glare resolves in
/// favour of the other side's `call-a`.
fn inviting_b() -> Machine {
    let mut m = machine();
    place(&mut m, 0, "call-b");
    m
}

fn ended() -> Machine {
    let mut m = inviting();
    m.handle(0, Input::Hangup(HangupReason::UserHangup));
    m
}

#[test]
fn place_sends_invite_with_party_lifetime_and_expiry() {
    let mut m = machine();
    let effects = place(&mut m, 1_000, "call-a");
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Invite {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            lifetime: lifetime(),
            offer: sdp("offer", "local-offer"),
            invitee: None,
        }]
    );
    assert!(effects.contains(&Effect::Schedule {
        at_ms: 1_000 + DEFAULT_LIFETIME_MS,
        timer: Timer::Expiry
    }));
    assert!(matches!(
        effects.last(),
        Some(Effect::State(State::Inviting(_)))
    ));
}

#[test]
fn place_with_lifetime_expires_after_it() {
    let mut m = machine();
    let effects = m.handle(
        10,
        Input::Place {
            call_id: vid("call-a"),
            offer: sdp("offer", "o"),
            invitee: None,
            lifetime_ms: Some(5_000),
        },
    );
    assert!(effects.contains(&Effect::Schedule {
        at_ms: 5_010,
        timer: Timer::Expiry
    }));
    m.handle(5_009, Input::Tick);
    assert_eq!(kind(m.state()), "inviting");
    m.handle(5_010, Input::Tick);
    assert_eq!(kind(m.state()), "ended");
}

#[test]
fn invite_timeout_sends_invite_timeout_hangup() {
    let mut m = inviting();
    let effects = m.handle(DEFAULT_LIFETIME_MS, Input::Tick);
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Hangup {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            reason: HangupReason::InviteTimeout,
        }]
    );
    assert_eq!(
        m.state(),
        &State::Ended(EndReason::Hangup(HangupReason::InviteTimeout))
    );
}

#[test]
fn ringing_expiry_sends_nothing() {
    let mut m = ringing();
    let effects = m.handle(DEFAULT_LIFETIME_MS, Input::Tick);
    assert!(sent(&effects).is_empty());
    assert_eq!(m.state(), &State::Ended(EndReason::Expired));
}

#[test]
fn answer_locks_peer_and_selects_it() {
    let mut m = inviting();
    let effects = m.handle(
        5,
        Input::Remote(answer("call-a", Some("peer"), Version::V1)),
    );
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::SelectAnswer {
            call_id: vid("call-a"),
            party_id: vid("ours"),
            selected_party_id: vid("peer"),
            version: Version::V1,
        }]
    );
    assert!(effects.contains(&Effect::SetRemote(sdp("answer", "remote-answer"))));
    assert_eq!(kind(m.state()), "connecting");
}

#[test]
fn answer_from_v0_peer_sends_no_select_answer() {
    let mut m = inviting();
    let effects = m.handle(5, Input::Remote(answer("call-a", None, Version::V0)));
    assert!(sent(&effects).is_empty());
    assert!(effects.contains(&Effect::SetRemote(sdp("answer", "remote-answer"))));
    // The peer is version 0 now: our next events carry no party.
    let hung = m.handle(6, Input::Hangup(HangupReason::UserHangup));
    assert_eq!(
        sent(&hung),
        vec![&CallEvent::Hangup {
            call_id: vid("call-a"),
            party_id: None,
            version: Version::V0,
            reason: HangupReason::UserHangup,
        }]
    );
}

#[test]
fn local_answer_carries_our_party_to_v1_peer() {
    let mut m = ringing();
    let effects = m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Answer {
            call_id: vid("call-b"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            answer: sdp("answer", "local"),
        }]
    );
}

#[test]
fn local_answer_to_v0_invite_has_no_party() {
    let mut m = machine();
    m.handle(0, Input::Remote(invite("call-b", None, Version::V0, None)));
    let effects = m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Answer {
            call_id: vid("call-b"),
            party_id: None,
            version: Version::V0,
            answer: sdp("answer", "local"),
        }]
    );
}

#[test]
fn reject_of_v1_invite_sends_reject() {
    let mut m = ringing();
    let effects = m.handle(0, Input::Reject);
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Reject {
            call_id: vid("call-b"),
            party_id: vid("ours"),
            version: Version::V1,
        }]
    );
    assert_eq!(m.state(), &State::Ended(EndReason::Rejected));
}

#[test]
fn reject_of_v0_invite_sends_busy_hangup_without_party() {
    let mut m = machine();
    m.handle(0, Input::Remote(invite("call-b", None, Version::V0, None)));
    let effects = m.handle(0, Input::Reject);
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Hangup {
            call_id: vid("call-b"),
            party_id: None,
            version: Version::V0,
            reason: HangupReason::UserBusy,
        }]
    );
}

#[test]
fn local_hangup_carries_reason_and_ends() {
    let mut m = connected();
    let effects = m.handle(0, Input::Hangup(HangupReason::UserBusy));
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Hangup {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            reason: HangupReason::UserBusy,
        }]
    );
    assert_eq!(
        m.state(),
        &State::Ended(EndReason::Hangup(HangupReason::UserBusy))
    );
}

#[test]
fn ice_failure_reason_depends_on_media() {
    let mut before = connecting();
    let sent_before = before.handle(0, Input::IceFailed);
    assert!(sent(&sent_before).contains(&&CallEvent::Hangup {
        call_id: vid("call-a"),
        party_id: Some(vid("ours")),
        version: Version::V1,
        reason: HangupReason::IceFailed,
    }));
    let mut after = connected();
    let sent_after = after.handle(0, Input::IceFailed);
    assert!(sent(&sent_after).contains(&&CallEvent::Hangup {
        call_id: vid("call-a"),
        party_id: Some(vid("ours")),
        version: Version::V1,
        reason: HangupReason::IceTimeout,
    }));
}

#[test]
fn ended_machine_ignores_everything() {
    let mut m = ended();
    assert!(
        m.handle(
            1,
            Input::Remote(answer("call-a", Some("peer"), Version::V1))
        )
        .is_empty()
    );
    assert!(m.handle(1, Input::LocalCandidate(cand("c"))).is_empty());
    assert!(m.handle(DEFAULT_LIFETIME_MS * 2, Input::Tick).is_empty());
}

#[test]
fn state_changes_are_reported() {
    let mut m = machine();
    let effects = place(&mut m, 0, "call-a");
    assert!(effects.contains(&Effect::State(m.state().clone())));
    let effects = m.handle(
        1,
        Input::Remote(answer("call-a", Some("peer"), Version::V1)),
    );
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::State(State::Connecting(_))))
    );
}

#[test]
fn local_candidates_are_batched_every_200_ms() {
    let mut m = inviting();
    let first = m.handle(0, Input::LocalCandidate(cand("c1")));
    assert_eq!(
        sent(&first),
        vec![&CallEvent::Candidates {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            candidates: vec![cand("c1")],
        }]
    );

    let second = m.handle(10, Input::LocalCandidate(cand("c2")));
    assert!(sent(&second).is_empty());
    assert!(second.contains(&Effect::Schedule {
        at_ms: CANDIDATE_BATCH_MS,
        timer: Timer::CandidateBatch
    }));

    // A third one in the same window does not schedule the timer again.
    let third = m.handle(50, Input::LocalCandidate(cand("c3")));
    assert!(sent(&third).is_empty());
    assert!(third.iter().all(|e| !matches!(e, Effect::Schedule { .. })));

    let due = m.handle(CANDIDATE_BATCH_MS, Input::Tick);
    assert_eq!(
        sent(&due),
        vec![&CallEvent::Candidates {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            candidates: vec![cand("c2"), cand("c3")],
        }]
    );
}

#[test]
fn end_of_candidates_marker_goes_in_the_batch() {
    let mut m = connecting();
    m.handle(0, Input::LocalCandidate(cand("c1")));
    let effects = m.handle(10, Input::LocalCandidatesDone);
    assert!(sent(&effects).is_empty());
    let due = m.handle(CANDIDATE_BATCH_MS, Input::Tick);
    assert_eq!(
        sent(&due),
        vec![&CallEvent::Candidates {
            call_id: vid("call-a"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            candidates: vec![Candidate::end_of_candidates()],
        }]
    );
}

#[test]
fn local_candidates_wait_for_the_answer() {
    let mut m = ringing();
    assert!(sent(&m.handle(0, Input::LocalCandidate(cand("c1")))).is_empty());
    let effects = m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    let events = sent(&effects);
    assert_eq!(events.len(), 2, "the answer, then the waiting candidates");
    assert!(matches!(events[0], CallEvent::Answer { .. }));
    assert_eq!(
        events[1],
        &CallEvent::Candidates {
            call_id: vid("call-b"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            candidates: vec![cand("c1")],
        }
    );
}

#[test]
fn remote_candidates_before_answer_are_buffered() {
    let mut m = ringing();
    let early = m.handle(
        0,
        Input::Remote(candidates(
            "call-b",
            Some("peer"),
            vec![cand("r1"), cand("r2")],
        )),
    );
    assert!(added(&early).is_empty());
    let effects = m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    assert_eq!(added(&effects), vec![vec![cand("r1"), cand("r2")]]);
}

#[test]
fn remote_candidates_of_other_sessions_are_dropped_at_the_answer() {
    let mut m = inviting();
    m.handle(
        0,
        Input::Remote(candidates("call-a", Some("fork"), vec![cand("x")])),
    );
    m.handle(
        0,
        Input::Remote(candidates("call-a", Some("peer"), vec![cand("p")])),
    );
    let effects = m.handle(
        1,
        Input::Remote(answer("call-a", Some("peer"), Version::V1)),
    );
    assert_eq!(added(&effects), vec![vec![cand("p")]]);
}

#[test]
fn remote_candidates_after_answer_are_applied_at_once() {
    let mut m = connected();
    let effects = m.handle(
        0,
        Input::Remote(candidates(
            "call-a",
            Some("peer"),
            vec![cand("late"), Candidate::end_of_candidates()],
        )),
    );
    assert_eq!(added(&effects), vec![vec![cand("late")]]);
}

#[test]
fn remote_candidates_from_stranger_after_answer_are_ignored() {
    let mut m = connected();
    let effects = m.handle(
        0,
        Input::Remote(candidates("call-a", Some("stranger"), vec![cand("x")])),
    );
    assert!(added(&effects).is_empty());
}

#[test]
fn remote_renegotiation_is_passed_to_the_media() {
    let mut m = connected();
    let effects = m.handle(0, Input::Remote(negotiate("call-a", "peer")));
    assert_eq!(
        effects,
        vec![Effect::Renegotiate(sdp("offer", "renegotiation"))]
    );
}

fn stream_metadata(call: &str, party: &str, video_muted: bool) -> CallEvent {
    CallEvent::SdpStreamMetadataChanged {
        call_id: vid(call),
        party_id: vid(party),
        version: Version::V1,
        stream_id: "stream".to_owned(),
        audio_muted: false,
        video_muted,
    }
}

#[test]
fn remote_video_mute_is_passed_to_the_media() {
    let mut m = connected();
    let muted = m.handle(0, Input::Remote(stream_metadata("call-a", "peer", true)));
    assert_eq!(muted, vec![Effect::PeerVideoMuted(true)]);
    let unmuted = m.handle(0, Input::Remote(stream_metadata("call-a", "peer", false)));
    assert_eq!(unmuted, vec![Effect::PeerVideoMuted(false)]);
}

#[test]
fn remote_video_mute_from_a_stranger_is_ignored() {
    let mut m = connected();
    let effects = m.handle(
        0,
        Input::Remote(stream_metadata("call-a", "stranger", true)),
    );
    assert!(effects.is_empty());
}

#[test]
fn remote_video_mute_before_the_answer_is_ignored() {
    let mut m = inviting();
    let effects = m.handle(0, Input::Remote(stream_metadata("call-a", "peer", true)));
    assert!(effects.is_empty());
}

#[test]
fn stream_metadata_carries_our_party_and_mute_state_when_answered() {
    let m = connected();
    assert_eq!(
        m.stream_metadata(true, true),
        Some(CallEvent::SdpStreamMetadataChanged {
            call_id: vid("call-a"),
            party_id: m.party.clone(),
            version: Version::V1,
            stream_id: "lattice".to_owned(),
            audio_muted: true,
            video_muted: true,
        })
    );
}

#[test]
fn stream_metadata_is_not_sent_before_the_answer() {
    assert_eq!(inviting().stream_metadata(false, true), None);
    assert_eq!(ringing().stream_metadata(false, true), None);
}

#[test]
fn stream_metadata_is_not_sent_to_a_version_zero_peer() {
    let mut m = inviting();
    m.handle(0, Input::Remote(answer("call-a", None, Version::V0)));
    assert_eq!(m.stream_metadata(false, true), None);
}

#[test]
fn glare_lower_call_id_yields_and_rings() {
    let mut m = inviting_b();
    let effects = m.handle(
        0,
        Input::Remote(invite("call-a", Some("peer"), Version::V1, None)),
    );
    assert!(
        sent(&effects).is_empty(),
        "the loser sends nothing for its own call"
    );
    assert!(effects.contains(&Effect::SetRemote(sdp("offer", "remote-offer"))));
    assert!(effects.contains(&Effect::Schedule {
        at_ms: DEFAULT_LIFETIME_MS,
        timer: Timer::Expiry
    }));
    assert_eq!(kind(m.state()), "ringing");
}

#[test]
fn glare_higher_call_id_keeps_its_call_and_ignores_the_other() {
    let mut m = inviting();
    let effects = m.handle(
        0,
        Input::Remote(invite("call-b", Some("peer"), Version::V1, None)),
    );
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "inviting");
}

#[test]
fn busy_machine_declines_another_call_with_user_busy() {
    let mut m = connected();
    let effects = m.handle(
        0,
        Input::Remote(invite("call-c", Some("peer-c"), Version::V1, None)),
    );
    assert_eq!(
        sent(&effects),
        vec![&CallEvent::Hangup {
            call_id: vid("call-c"),
            party_id: Some(vid("ours")),
            version: Version::V1,
            reason: HangupReason::UserBusy,
        }]
    );
    assert_eq!(kind(m.state()), "connected");
}

#[test]
fn invite_for_another_user_sends_nothing() {
    let mut m = machine();
    let effects = m.handle(
        0,
        Input::Remote(invite("call-b", Some("peer"), Version::V1, Some(OTHER))),
    );
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "idle");
}

#[test]
fn hangup_from_wrong_session_after_lock_is_ignored() {
    let mut m = connected();
    let effects = m.handle(
        0,
        Input::Remote(hangup("call-a", Some("fork"), HangupReason::UserHangup)),
    );
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "connected");
}

#[test]
fn select_answer_to_other_session_reports_answered_elsewhere() {
    let mut m = ringing();
    m.handle(
        0,
        Input::Remote(select_answer("call-b", "peer", "someone-else")),
    );
    assert_eq!(m.state(), &State::Ended(EndReason::AnsweredElsewhere));
}

#[test]
fn duplicate_answer_from_same_session_is_ignored() {
    let mut m = connecting();
    let effects = m.handle(
        0,
        Input::Remote(answer("call-a", Some("peer"), Version::V1)),
    );
    assert!(effects.is_empty());
}

#[test]
fn version_zero_invite_is_answered_without_party() {
    let mut m = machine();
    m.handle(0, Input::Remote(invite("call-b", None, Version::V0, None)));
    // Remote candidates from a version 0 caller carry no party either: they are applied.
    m.handle(
        0,
        Input::Answer {
            answer: sdp("answer", "local"),
        },
    );
    let effects = m.handle(
        0,
        Input::Remote(candidates("call-b", None, vec![cand("v0")])),
    );
    assert_eq!(added(&effects), vec![vec![cand("v0")]]);
}

#[test]
fn own_echo_of_our_session_does_not_end_the_ring() {
    let mut m = ringing();
    let effects = m.handle(0, Input::Own(answer("call-b", Some("ours"), Version::V1)));
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "ringing");
}

#[test]
fn answer_from_another_own_session_ends_the_ring_as_answered_elsewhere() {
    let mut m = ringing();
    let effects = m.handle(0, Input::Own(answer("call-b", Some("laptop"), Version::V1)));
    assert_eq!(m.state(), &State::Ended(EndReason::AnsweredElsewhere));
    assert_eq!(effects, vec![Effect::State(m.state().clone())]);
}

#[test]
fn select_answer_from_another_own_session_ends_the_ring() {
    let mut m = ringing();
    m.handle(0, Input::Own(select_answer("call-b", "laptop", "phone")));
    assert_eq!(m.state(), &State::Ended(EndReason::AnsweredElsewhere));
}

#[test]
fn decline_from_another_own_session_ends_the_ring_as_rejected() {
    let mut m = ringing();
    m.handle(
        0,
        Input::Own(CallEvent::Reject {
            call_id: vid("call-b"),
            party_id: vid("laptop"),
            version: Version::V1,
        }),
    );
    assert_eq!(m.state(), &State::Ended(EndReason::Rejected));
}

#[test]
fn own_event_of_another_call_does_not_end_the_ring() {
    let mut m = ringing();
    m.handle(0, Input::Own(answer("call-z", Some("laptop"), Version::V1)));
    assert_eq!(kind(m.state()), "ringing");
}

#[test]
fn own_events_are_ignored_outside_a_ring() {
    let mut m = connecting();
    let effects = m.handle(0, Input::Own(answer("call-a", Some("laptop"), Version::V1)));
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "connecting");
}

#[test]
fn own_invite_never_rings_or_ends_a_ring() {
    let mut m = ringing();
    m.handle(
        0,
        Input::Own(invite("call-b", Some("laptop"), Version::V1, None)),
    );
    assert_eq!(kind(m.state()), "ringing");
}

#[test]
fn ice_disconnect_ends_the_connected_call_after_the_grace() {
    let mut m = connected();
    let effects = m.handle(1_000, Input::IceDisconnected);
    assert!(effects.contains(&Effect::Schedule {
        at_ms: 1_000 + ICE_DISCONNECT_GRACE_MS,
        timer: Timer::IceGrace,
    }));
    m.handle(1_000 + ICE_DISCONNECT_GRACE_MS - 1, Input::Tick);
    assert_eq!(kind(m.state()), "connected", "the grace is not over");
    m.handle(1_000 + ICE_DISCONNECT_GRACE_MS, Input::Tick);
    assert_eq!(
        m.state(),
        &State::Ended(EndReason::Hangup(HangupReason::IceTimeout))
    );
}

#[test]
fn ice_reconnect_within_the_grace_keeps_the_call() {
    let mut m = connected();
    m.handle(1_000, Input::IceDisconnected);
    m.handle(2_000, Input::Connected);
    m.handle(1_000 + ICE_DISCONNECT_GRACE_MS, Input::Tick);
    assert_eq!(kind(m.state()), "connected");
}

#[test]
fn ice_disconnect_before_connected_is_ignored() {
    let mut m = connecting();
    let effects = m.handle(0, Input::IceDisconnected);
    assert!(effects.is_empty());
    assert_eq!(kind(m.state()), "connecting");
}

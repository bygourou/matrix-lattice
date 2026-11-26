mod invite;
mod lookup;
mod search;

use super::*;
use lattice_core::api::{Area, ErrorKind};

/// The profile lookups queued since the last call: their requests and people.
fn lookups(state: &mut State) -> Vec<(RequestId, UserId)> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::GetUserProfile { request, user }) => Some((request, user)),
            _ => None,
        })
        .collect()
}

/// Answers a profile lookup: the person is found.
fn found(state: &mut State, request: RequestId, user: &UserId) {
    state.on_event(&Event::Rooms(RoomsEvt::UserProfile {
        request,
        user: user.clone(),
    }));
}

/// Answers a profile lookup: the person is not found.
fn not_found(state: &mut State, request: RequestId) {
    state.on_event(&Event::Error {
        area: Area::Rooms,
        request: Some(request),
        kind: ErrorKind::NotFound,
    });
}

/// A member of the room, with its membership.
fn member(id: &str, state: MemberState) -> Member {
    Member {
        id: UserId::from(id),
        display_name: None,
        avatar: None,
        power_level: 0,
        state,
    }
}

/// An invite dialog for `!design:lattice.test`, with `members` in the room, where `query`
/// was typed and its search answered with `users`.
fn invite_answered(members: &[Member], query: &str, users: Vec<UserHit>) -> State {
    let mut state = State::default();
    state.open_invite(
        RoomId::from("!design:lattice.test"),
        "Design review".to_owned(),
        members,
    );
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    let (request, _) = searches(&mut state).remove(0);
    state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
        request,
        users,
    }));
    state
}

/// The invites queued since the last call: their requests, rooms and people.
fn invites(state: &mut State) -> Vec<(RequestId, RoomId, UserId)> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::InviteUser {
                request,
                room,
                user,
                reason: None,
            }) => Some((request, room, user)),
            _ => None,
        })
        .collect()
}

/// The people picked to invite, in pick order.
fn picked_users(state: &State) -> Vec<UserId> {
    state.picks.iter().map(|pick| pick.id.clone()).collect()
}

/// The people whose invite the latest batch refused, in invite mode.
fn refused_of(state: &State) -> Vec<UserId> {
    match &state.mode {
        Mode::Invite(invite) => invite.refused.clone(),
        Mode::Direct => Vec::new(),
    }
}

fn ann_and_bob() -> Vec<UserHit> {
    vec![
        hit("@ann:lattice.test", Some("Ann")),
        hit("@bob:lattice.test", Some("Bob")),
    ]
}

/// An open dialog where `query` was typed and its search is asked, not answered yet.
fn asked(query: &str) -> State {
    let mut state = State::default();
    state.open();
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    state
}

/// A person found, with an optional display name.
fn hit(id: &str, name: Option<&str>) -> UserHit {
    UserHit {
        id: UserId::from(id),
        display_name: name.map(str::to_owned),
        avatar: None,
    }
}

/// The searches queued since the last call: their requests and terms.
fn searches(state: &mut State) -> Vec<(RequestId, String)> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::SearchUsers { request, term, .. }) => Some((request, term)),
            _ => None,
        })
        .collect()
}

/// The direct messages queued since the last call: their requests and people.
fn dms(state: &mut State) -> Vec<(RequestId, UserId)> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::CreateDm { request, user }) => Some((request, user)),
            _ => None,
        })
        .collect()
}

/// An open dialog where `query` was typed, its pause ran out, and the search was answered
/// with `users`.
fn answered(query: &str, users: Vec<UserHit>) -> State {
    let mut state = State::default();
    state.open();
    let _ = state.update(Message::QueryChanged(query.to_owned()));
    let generation = state.generation();
    let _ = state.update(Message::SearchDue(generation));
    let (request, _) = searches(&mut state).remove(0);
    state.on_event(&Event::Rooms(RoomsEvt::UserSearchResults {
        request,
        users,
    }));
    state
}

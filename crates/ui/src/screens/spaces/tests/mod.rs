use lattice_core::api::{Area, ErrorKind};

use super::*;

mod add;
mod create;
mod explore_page;
mod order;
mod scope;

use explore_page::*;
use order::*;

fn space(id: &str, parents: &[&str]) -> SpaceSummary {
    SpaceSummary {
        id: RoomId::from(id),
        name: id.to_owned(),
        avatar: None,
        topic: None,
        parents: parents.iter().map(|parent| RoomId::from(*parent)).collect(),
        children_count: 0,
        unread_count: 0,
        highlight_count: 0,
        order: None,
        invited: false,
    }
}

fn child(id: &str, is_space: bool) -> SpaceChild {
    SpaceChild {
        room: RoomId::from(id),
        name: Some(id.to_owned()),
        topic: None,
        alias: None,
        avatar: None,
        is_space,
        member_count: 0,
        membership: None,
        suggested: false,
        children_count: 0,
    }
}

/// The scopes of the `SetSpaceScope` commands in `commands`.
fn scopes(commands: Vec<Command>) -> Vec<SpaceScope> {
    commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rooms(RoomsCmd::SetSpaceScope { scope }) => Some(scope),
            _ => None,
        })
        .collect()
}

/// A state with the spaces `A` and `B` joined.
fn joined_state() -> State {
    let mut state = State::default();
    state.on_spaces(ListDiff::Reset(vec![
        space("!a:x", &[]),
        space("!b:x", &[]),
    ]));
    state
}

fn join_request(commands: &[Command]) -> Option<RequestId> {
    commands.iter().find_map(|command| match command {
        Command::Rooms(RoomsCmd::JoinRoom { request, .. }) => Some(*request),
        _ => None,
    })
}

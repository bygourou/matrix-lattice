//! The text of a room's computed name. The SDK computes the name by the spec (the name, else the
//! alias, else the members' names: "Alice and Bob"), and its `Display` for the empty room says
//! "Empty Room". Element writes "Empty room", and "Empty room (was X)" for a room that had a
//! name of members X before it emptied.

use matrix_sdk::RoomDisplayName;

/// The name a user reads for `name`: the computed name as is, or Element's wording for an empty
/// room (alone, no name, no members to name).
pub(crate) fn name_text(name: &RoomDisplayName) -> String {
    match name {
        RoomDisplayName::Named(text)
        | RoomDisplayName::Aliased(text)
        | RoomDisplayName::Calculated(text) => text.clone(),
        RoomDisplayName::EmptyWas(was) => format!("Empty room (was {was})"),
        RoomDisplayName::Empty => "Empty room".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_room_reads_as_element_writes_it() {
        assert_eq!(name_text(&RoomDisplayName::Empty), "Empty room");
    }

    #[test]
    fn empty_room_that_had_members_names_them() {
        let name = RoomDisplayName::EmptyWas("Alice and Bob".to_owned());
        assert_eq!(name_text(&name), "Empty room (was Alice and Bob)");
    }

    #[test]
    fn computed_names_read_as_they_are() {
        let alice_bob = RoomDisplayName::Calculated("Alice and Bob".to_owned());
        assert_eq!(name_text(&alice_bob), "Alice and Bob");
        let named = RoomDisplayName::Named("Team".to_owned());
        assert_eq!(name_text(&named), "Team");
        let aliased = RoomDisplayName::Aliased("#team:localhost".to_owned());
        assert_eq!(name_text(&aliased), "#team:localhost");
    }
}

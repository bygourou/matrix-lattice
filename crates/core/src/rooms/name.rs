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

/// The name a room row shows. The computed name when the SDK has one. Without it (a room we
/// were removed from keeps no computed name) the name the room last had, then its alias, and
/// the room ID only when the room never had a name.
pub(crate) fn summary_name(
    computed: Option<&RoomDisplayName>,
    stored: Option<String>,
    alias: Option<String>,
    room_id: &str,
) -> String {
    if let Some(name) = computed {
        return name_text(name);
    }
    stored
        .filter(|name| !name.is_empty())
        .or(alias)
        .unwrap_or_else(|| room_id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computed_name_wins_over_the_stored_one() {
        let computed = RoomDisplayName::Calculated("Alice and Bob".to_owned());
        let name = summary_name(Some(&computed), Some("Old".to_owned()), None, "!r:x");
        assert_eq!(name, "Alice and Bob");
    }

    #[test]
    fn removed_room_keeps_its_last_name() {
        let name = summary_name(None, Some("rs-qa".to_owned()), None, "!r:x");
        assert_eq!(name, "rs-qa");
    }

    #[test]
    fn room_without_any_name_falls_back_to_alias_then_id() {
        let alias = Some("#rs-qa:localhost".to_owned());
        assert_eq!(summary_name(None, None, alias, "!r:x"), "#rs-qa:localhost");
        assert_eq!(
            summary_name(None, Some(String::new()), None, "!r:x"),
            "!r:x"
        );
    }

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

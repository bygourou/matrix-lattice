use super::*;

/// The room of the reaction picker tests.
pub(super) const PICKER_ROOM: &str = "!design:lattice.test";

pub(super) fn zorb() -> Emoticon {
    Emoticon {
        shortcode: "zorb".to_owned(),
        mxc: MxcUri::from("mxc://h/zorb"),
        body: None,
    }
}

pub(super) fn zorb_pack() -> ImagePack {
    ImagePack {
        id: "room/zorbs".to_owned(),
        name: "Zorbs".to_owned(),
        avatar: None,
        emoticons: vec![zorb()],
    }
}

/// The request of the image packs listing in `outbox`, if any.
pub(super) fn packs_listing(outbox: &[Command]) -> Option<RequestId> {
    outbox.iter().find_map(|command| match command {
        Command::Timeline(TimelineCmd::GetImagePacks { request, .. }) => Some(*request),
        _ => None,
    })
}

/// A room open, with the reaction picker opened on the message `$message`. Returns the
/// request of its packs listing.
pub(super) fn open_picker(state: &mut State) -> RequestId {
    state.open(joined(PICKER_ROOM));
    let _ = state.take_outbox();
    let _ = state.update(Message::Action(actions::Message::ReactMore(target(
        "$message",
    ))));
    packs_listing(&state.take_outbox()).expect("a packs listing")
}

/// The toggles of a reaction in `outbox`: the reaction keys, in order.
pub(super) fn toggled(outbox: &[Command]) -> Vec<String> {
    outbox
        .iter()
        .filter_map(|command| match command {
            Command::Timeline(TimelineCmd::ToggleReaction {
                room,
                key,
                reaction,
                ..
            }) if room.as_str() == PICKER_ROOM
                && key == &EventKey::Remote(EventId::from("$message")) =>
            {
                Some(reaction.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn react_more_opens_picker_and_requests_packs() {
    let mut state = State::default();
    state.open(joined(PICKER_ROOM));
    let _ = state.take_outbox();
    let _ = state.update(Message::Action(actions::Message::ReactMore(target(
        "$message",
    ))));
    assert!(state.reaction_picker.is_some());
    let outbox = state.take_outbox();
    assert!(packs_listing(&outbox).is_some(), "{outbox:?}");
    assert!(toggled(&outbox).is_empty());
}

#[test]
fn picking_glyph_toggles_reaction_and_closes() {
    let mut state = State::default();
    let _ = open_picker(&mut state);
    let (emoji, glyph) = emoji_picker::data::lookup("👍").expect("the thumbs up");
    let cell = emoji_picker::Cell { emoji, glyph };
    let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Pick(cell)));
    assert_eq!(toggled(&state.take_outbox()), [glyph.to_owned()]);
    assert!(state.reaction_picker.is_none());
}

#[test]
fn picking_custom_toggles_mxc_reaction() {
    let mut state = State::default();
    let request = open_picker(&mut state);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
        request,
        room: Some(RoomId::from(PICKER_ROOM)),
        packs: vec![zorb_pack()],
    }));
    let _ = state.take_outbox();
    let _ = state.update(Message::ReactionPicker(emoji_picker::Message::PickCustom(
        zorb(),
    )));
    assert_eq!(toggled(&state.take_outbox()), ["mxc://h/zorb".to_owned()]);
    assert!(state.reaction_picker.is_none());
}

#[test]
fn picker_ignores_other_pack_answers() {
    let mut state = State::default();
    let request = open_picker(&mut state);
    let other = RequestId::next();
    assert_ne!(other, request);
    let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
        request: other,
        room: Some(RoomId::from(PICKER_ROOM)),
        packs: vec![zorb_pack()],
    }));
    let packs = state
        .reaction_picker
        .as_ref()
        .map(|(_, picker)| picker.packs().len());
    assert_eq!(packs, Some(0));
    assert_eq!(state.packs_request, Some(request));
}

#[test]
fn opening_a_joined_room_asks_its_packs_for_the_reaction_shortcodes() {
    // A reaction whose custom emoji is not loaded shows the shortcode of the room's pack, so the
    // packs are asked on open; their answer is applied once, and only that answer.
    let mut state = State::default();
    state.open(joined(PICKER_ROOM));
    let request = packs_listing(&state.take_outbox()).expect("a packs listing");
    assert_eq!(state.names_request, Some(request));
    let _ = state.on_event(&Event::Timeline(TimelineEvt::ImagePacks {
        request,
        room: Some(RoomId::from(PICKER_ROOM)),
        packs: vec![zorb_pack()],
    }));
    assert_eq!(state.names_request, None);
}

#[test]
fn escape_closes_picker_without_reaction() {
    let mut state = State::default();
    let _ = open_picker(&mut state);
    let _ = state.update(Message::ReactionPicker(emoji_picker::Message::Escape));
    assert!(state.take_outbox().iter().all(|command| !matches!(
        command,
        Command::Timeline(TimelineCmd::ToggleReaction { .. })
    )));
    assert!(state.reaction_picker.is_none());
}

#[test]
fn react_more_again_closes_picker_of_the_same_event() {
    let mut state = State::default();
    let _ = open_picker(&mut state);
    let _ = state.update(Message::Action(actions::Message::ReactMore(target(
        "$message",
    ))));
    assert!(state.reaction_picker.is_none());
    assert!(toggled(&state.take_outbox()).is_empty());
}

#[test]
fn react_more_on_another_event_moves_picker() {
    let mut state = State::default();
    let _ = open_picker(&mut state);
    let _ = state.update(Message::Action(actions::Message::ReactMore(target(
        "$other",
    ))));
    let open = state.reaction_picker.as_ref().map(|(open, _)| open.clone());
    assert_eq!(open, Some(target("$other")));
}

use core_api::Area;
use core_api::rooms::{MemberState, RoomsCmd};
use core_api::timeline::MessageContent;
use core_api::{MediaCmd, UserId};
use iced::widget::text_editor::{Action, Edit, Motion};

use super::*;

mod attach;
mod commands;
mod custom_commands;
mod drafts;
mod edits;
mod emoticons;
mod mentions;
mod park;
mod plain_format;
mod rich;
mod schedule;
mod send;
mod spelling;
mod split;
mod typing;

use attach::*;
use drafts::*;
use mentions::*;

fn room() -> RoomId {
    RoomId::from("!room:example.org")
}

/// A composer open on the room.
fn open() -> State {
    let mut state = State::default();
    state.set_room(Some(room()));
    // The load of the room's draft is not what the tests below look at.
    let _ = state.take_outbox();
    state
}

/// A text message `id` from `sender`, editable and replyable when `own`.
fn event(id: &str, sender: &str, body: &str, own: bool) -> EventItem {
    EventItem {
        key: EventKey::Remote(EventId::from(id)),
        sender: UserId::from(sender),
        sender_name: Some(sender.trim_start_matches('@').to_owned()),
        sender_avatar: None,
        timestamp_ms: 0,
        is_own: own,
        content: TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: body.to_owned(),
            formatted_html: None,
            kind: MessageKind::Text,
        }),
        reactions: Vec::new(),
        read_by: Vec::new(),
        send_state: None,
        edited: false,
        in_reply_to: None,
        thread_root: None,
        thread_summary: None,
        shield: None,
        can_edit: own,
        can_reply: true,
        redaction_pending: false,
        redaction: None,
    }
}

/// An own message with a formatted body, as the timeline gives it.
fn formatted(id: &str, body: &str, html: &str) -> EventItem {
    let mut item = event(id, "@em:example.org", body, true);
    if let TimelineContent::Message(content) = &mut item.content {
        content.formatted_html = Some(html.to_owned());
    }
    item
}

/// Types `text` one character at a time, as the keyboard does.
fn type_text(state: &mut State, text: &str) {
    for c in text.chars() {
        let _ = state.update(Message::Editor(editor::Message::Edit(Action::Edit(
            Edit::Insert(c),
        ))));
    }
}

fn send(state: &mut State) {
    let _ = state.update(Message::Send);
}

/// The intents taken, without the [`Intent::Sent`] of a send (the scroll to bottom on send
/// is on by default): the tests below look at the other intents.
fn other_intents(state: &mut State) -> Vec<Intent> {
    state
        .take_intents()
        .into_iter()
        .filter(|intent| !matches!(intent, Intent::Sent))
        .collect()
}

/// The timeline commands in the outbox, typing notices included.
fn timeline(state: &mut State) -> Vec<TimelineCmd> {
    state
        .take_outbox()
        .into_iter()
        .filter_map(|cmd| match cmd {
            Command::Timeline(cmd) => Some(cmd),
            _ => None,
        })
        .collect()
}

/// The timeline commands in the outbox, without the typing notices, the drafts and the
/// listings of the image packs.
fn messages(state: &mut State) -> Vec<TimelineCmd> {
    timeline(state)
        .into_iter()
        .filter(|cmd| {
            !matches!(
                cmd,
                TimelineCmd::SetTyping { .. }
                    | TimelineCmd::SaveDraft { .. }
                    | TimelineCmd::LoadDraft { .. }
                    | TimelineCmd::GetImagePacks { .. }
            )
        })
        .collect()
}

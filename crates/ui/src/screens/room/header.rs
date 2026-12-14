//! Header of the room view, as Element's RoomHeader (`_RoomHeader.pcss`): 64 px high with a
//! bottom rule, the avatar, the name and the topic, and on the right the voice and video call
//! buttons of a joined room, the bell, the search and the room info buttons. Colours and sizes
//! come from the active tokens ([`theme::active`]).

use iced::alignment::Vertical;
use iced::widget::{column, container, responsive, row, space};
use iced::{Background, Element, Length, Padding};
use lattice_core::api::rooms::{Membership, RoomSummary};

use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::Avatar;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::icon::{self, Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::tooltip::{self, Position};

/// Height of the header, in logical pixels, its bottom rule included (Element's
/// `.mx_RoomHeader { height: 64px; box-sizing: border-box }`).
const HEADER_HEIGHT: f32 = 64.0;

/// Thickness of the bottom rule, in logical pixels.
const RULE_THICKNESS: f32 = 1.0;

/// Side of the avatar in the header, in logical pixels.
const AVATAR_SIZE: f32 = 32.0;

/// Side of the header's icons, in logical pixels.
const ICON_SIZE: f32 = 20.0;

/// Longest topic shown in the header, in characters (the last one is the ellipsis).
const TOPIC_MAX_CHARS: usize = 120;

/// Narrowest header that keeps the two call buttons, in logical pixels. The name keeps 160 px
/// beside them: the five buttons take 192 px, the avatar, the spacing and the paddings 82 px.
/// Below this width the call buttons hide, so the room name keeps its space instead of shrinking
/// to an initial and an ellipsis.
pub const CALLS_MIN_WIDTH: f32 = 440.0;

/// Whether the header offers the call buttons for `room`: only in a room we have joined (an
/// invite, a knock or a left room has no call to offer).
pub fn shows_calls(room: &RoomSummary) -> bool {
    room.membership == Membership::Joined
}

/// Whether `room` is a direct message of two joined members: its call is the legacy 1:1
/// call, which needs no LiveKit focus.
fn is_pair(room: &RoomSummary) -> bool {
    room.is_dm && room.member_count == 2
}

/// Whether the header of `room`, `width` pixels wide, shows the call buttons: the room must be
/// joined ([`shows_calls`]) and the header wide enough to keep the room name ([`CALLS_MIN_WIDTH`]).
/// Without a LiveKit focus (`group_calls` false) only the legacy call of a pair direct
/// message is offered; the group call buttons hide.
pub fn shows_call_buttons(room: &RoomSummary, width: f32, group_calls: bool) -> bool {
    shows_calls(room) && width >= CALLS_MIN_WIDTH && (group_calls || is_pair(room))
}

/// Renders the header of `room`: the name, and the topic under it when there is one.
/// `on_voice` and `on_video` are sent by the call buttons, `on_notifications` by the bell,
/// `on_search` by the search button, `on_info` by the room info button. The call buttons depend
/// on the width the header is given ([`shows_call_buttons`]), so the view is built from the size
/// ([`responsive`]).
#[allow(clippy::too_many_arguments)]
pub fn view<'a, M: Clone + 'a>(
    room: &'a RoomSummary,
    group_calls: bool,
    on_voice: M,
    on_video: M,
    on_notifications: M,
    on_search: M,
    on_info: M,
) -> Element<'a, M> {
    // `responsive` fills both axes by default: pin the height, or the header takes half of the
    // room pane next to the (Fill) timeline and the timeline is squeezed into the lower half.
    responsive(move |size| {
        bar(
            room,
            size.width,
            group_calls,
            on_voice.clone(),
            on_video.clone(),
            on_notifications.clone(),
            on_search.clone(),
            on_info.clone(),
        )
    })
    .width(Length::Fill)
    .height(Length::Fixed(HEADER_HEIGHT))
    .into()
}

/// The header bar and its rule, `width` pixels wide.
#[allow(clippy::too_many_arguments)]
fn bar<'a, M: Clone + 'a>(
    room: &'a RoomSummary,
    width: f32,
    group_calls: bool,
    on_voice: M,
    on_video: M,
    on_notifications: M,
    on_search: M,
    on_info: M,
) -> Element<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, M> = Avatar::new(room.id.as_str(), Some(&room.name))
        .mxc(room.avatar.as_ref())
        .size(AVATAR_SIZE)
        .view();
    // The name and the lock form one run, the lock right after the name. The name is as wide as
    // its shown text (an ellipsis where it does not fit); the container around the run takes the
    // free width and clips at its edge, so a long name stops before the buttons.
    let name = ellipsis(streamer::name(&room.name).into_owned())
        .emoji()
        .size(tokens.font.size_body_lg)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary)
        .width(Length::Shrink);
    let mut run = row![name]
        .spacing(tokens.space.x1_5)
        .align_y(Vertical::Center);
    if room.is_encrypted {
        let lock = icon::icon::<M>(Icon::Lock, ICON_SIZE, colors.icon_secondary);
        run = run.push(tooltip::tooltip(
            container(lock),
            &t!("w6-room-encrypted"),
            Position::Bottom,
        ));
    }
    let title = container(run).width(Length::Fill).clip(true);
    let mut heading = column![title].width(Length::Fill);
    let topic = topic_line(room.topic.as_deref().unwrap_or_default());
    if !topic.is_empty() {
        let topic = ellipsis(topic)
            .emoji()
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary);
        heading = heading.push(topic);
    }
    let heading = container(heading).width(Length::Fill).clip(true);
    let identity = row![avatar, heading]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center)
        .width(Length::Fill);

    let voice = round_icon_button_labelled(
        Icon::MicOn,
        IconButtonSize::Medium,
        Some(on_voice),
        &t!("w11-a11y-voice-call"),
        Position::Bottom,
    );
    let video = round_icon_button_labelled(
        Icon::VideoCall,
        IconButtonSize::Medium,
        Some(on_video),
        &t!("w11-a11y-video-call"),
        Position::Bottom,
    );
    let notifications = round_icon_button_labelled(
        Icon::Notifications,
        IconButtonSize::Medium,
        Some(on_notifications),
        &t!("w11-notif-title"),
        Position::Bottom,
    );
    let search = round_icon_button_labelled(
        Icon::Search,
        IconButtonSize::Medium,
        Some(on_search),
        &t!("w11-search-open"),
        Position::Bottom,
    );
    let info = round_icon_button_labelled(
        Icon::Info,
        IconButtonSize::Medium,
        Some(on_info),
        &t!("w6-room-info"),
        Position::Bottom,
    );

    let mut actions = row![].spacing(tokens.space.x2).align_y(Vertical::Center);
    // Calls exist only in a room we have joined: an invite offers none. The voice button starts an
    // audio call of the room, the video button a video call. The voice call uses the microphone
    // glyph until the set has a voice call icon. In a header narrower than CALLS_MIN_WIDTH they
    // hide.
    if shows_call_buttons(room, width, group_calls) {
        actions = actions.push(voice).push(video);
    }
    let actions = actions.push(notifications).push(search).push(info);

    let bar = container(
        row![identity, actions]
            .spacing(tokens.space.x2)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .height(Length::Fixed(HEADER_HEIGHT - RULE_THICKNESS))
    .padding(Padding {
        top: 0.0,
        right: tokens.space.x3,
        bottom: 0.0,
        left: tokens.space.x3 + tokens.space.x1_5,
    })
    .align_y(Vertical::Center);
    let rule_colour = colors.separator_primary;
    let rule = container(
        space()
            .width(Length::Fill)
            .height(Length::Fixed(RULE_THICKNESS)),
    )
    .width(Length::Fill)
    .style(move |_: &iced::Theme| iced::widget::container::Style {
        background: Some(Background::Color(rule_colour)),
        ..iced::widget::container::Style::default()
    });

    column![bar, rule].width(Length::Fill).into()
}

/// The topic as one line: its whitespace (line breaks included) collapsed to single spaces,
/// cut to [`TOPIC_MAX_CHARS`] characters with an ellipsis. Empty for a blank topic.
pub fn topic_line(topic: &str) -> String {
    let line = topic.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TOPIC_MAX_CHARS {
        return line;
    }
    let mut cut: String = line.chars().take(TOPIC_MAX_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use lattice_core::api::RoomId;
    use lattice_core::api::rooms::{Membership, RoomSummary};

    use super::{CALLS_MIN_WIDTH, TOPIC_MAX_CHARS, shows_call_buttons, shows_calls, topic_line};

    fn room(membership: Membership) -> RoomSummary {
        RoomSummary {
            id: RoomId::from("!room:lattice.test"),
            name: "Team".to_owned(),
            avatar: None,
            last_message: None,
            timestamp_ms: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            topic: None,
            is_dm: false,
            is_encrypted: false,
            is_favourite: false,
            is_low_priority: false,
            is_space: false,
            member_count: 2,
            membership,
        }
    }

    #[test]
    fn calls_are_offered_only_in_a_joined_room() {
        assert!(shows_calls(&room(Membership::Joined)));
        assert!(!shows_calls(&room(Membership::Invited)));
        assert!(!shows_calls(&room(Membership::Knocked)));
        assert!(!shows_calls(&room(Membership::Left)));
        assert!(!shows_calls(&room(Membership::Banned)));
    }

    #[test]
    fn call_buttons_hide_in_a_narrow_header() {
        // 1024x700 with the right panel open: the room column is 308 px wide, and the name
        // shrank to "D…" beside the five buttons.
        let joined = room(Membership::Joined);
        assert!(!shows_call_buttons(&joined, 308.0, true));
        assert!(!shows_call_buttons(&joined, CALLS_MIN_WIDTH - 1.0, true));
        assert!(shows_call_buttons(&joined, CALLS_MIN_WIDTH, true));
        assert!(shows_call_buttons(&joined, 1024.0, true));
        // Not joined: no call button at any width.
        assert!(!shows_call_buttons(
            &room(Membership::Invited),
            1024.0,
            true
        ));
    }

    #[test]
    fn call_buttons_hide_group_calls_without_a_livekit_focus() {
        // A group room without a LiveKit focus: no call button at any width.
        let mut group = room(Membership::Joined);
        group.member_count = 3;
        assert!(!shows_call_buttons(&group, 1024.0, false));
        // A pair direct message keeps its buttons: it places the legacy 1:1 call.
        let mut pair = room(Membership::Joined);
        pair.is_dm = true;
        pair.member_count = 2;
        assert!(shows_call_buttons(&pair, 1024.0, false));
        // A direct message of more than two is a group call again.
        pair.member_count = 3;
        assert!(!shows_call_buttons(&pair, 1024.0, false));
    }

    #[test]
    fn header_topic_is_one_line_and_truncated() {
        assert_eq!(topic_line(""), "");
        assert_eq!(topic_line("  \n\t "), "");
        assert_eq!(topic_line("Weekly\nsync\n\n  team"), "Weekly sync team");

        let short = "x".repeat(TOPIC_MAX_CHARS);
        assert_eq!(topic_line(&short), short);

        let long = "word ".repeat(60);
        let line = topic_line(&long);
        assert!(!line.contains('\n'));
        assert_eq!(line.chars().count(), TOPIC_MAX_CHARS);
        assert!(line.ends_with('…'));
        assert!(!line.contains("  "));
    }
}

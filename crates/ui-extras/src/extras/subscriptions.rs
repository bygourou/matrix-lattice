//! The message subscriptions of W10.10b: the Subscriptions settings page, with a row per
//! subscription and its Remove button, and the space bar buttons, one per subscription, with the
//! count of its new matches on the corner. Shown only while the MessageSubscriptions feature is
//! on. Colours, spacing and fonts come from the active tokens.

use crate::theme::fonts::text;
use core_api::FeatureId;
use core_api::extras::Subscription;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::button::{self, Status};
use iced::widget::{button as button_widget, column, container, row, stack};
use iced::{Alignment, Background, Border, Element, Length};

use super::{Message, State, streamer};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::badge::{self, Kind};
use crate::widgets::button as action;
use crate::widgets::scroll;
use crate::widgets::tooltip::{self, Position};

/// Renders the Subscriptions page: the intro and the hint, the failure lines, then one row per
/// subscription, or the empty line when there is none.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-subs-settings-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
        text(t!("w10-subs-hint"))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .into(),
    ];
    if state.subscription_error {
        lines.push(
            text(t!("w10-subs-settings-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    if state.remove_error {
        lines.push(
            text(t!("w10-subs-remove-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    if state.subscriptions.is_empty() {
        lines.push(
            text(t!("w10-subs-settings-empty"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    } else {
        lines.extend(
            state
                .subscriptions
                .iter()
                .map(|subscription| row_view(tokens, subscription)),
        );
    }
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One subscription: the word, the room, the look-back and the total on one line, then Open and
/// Remove. The spoken labels of Open and Remove name the word and the room.
fn row_view<'a>(tokens: &Tokens, subscription: &Subscription) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let look_back = if subscription.days == 0 {
        t!("w10-subs-no-limit")
    } else {
        t!("w10-subs-look-back", count = subscription.days)
    };
    let total = t!("w10-subs-total", count = subscription.total);
    let details = text(t!(
        "w10-subs-row",
        word = subscription.word.0.as_str(),
        room = streamer::name(&subscription.room_name).into_owned(),
        look_back = look_back.as_str(),
        total = total.as_str()
    ))
    .size(tokens.font.size_body_md)
    .color(colours.text_primary)
    .width(Length::Fill);
    let open_named = t!(
        "w10-subs-open-named",
        word = subscription.word.0.as_str(),
        room = streamer::name(&subscription.room_name).into_owned()
    );
    let open = action::labelled(
        action::secondary(
            &t!("w10-subs-open"),
            Some(Message::OpenSubscription(subscription.id)),
        ),
        &open_named,
    );
    let remove_named = t!(
        "w10-subs-remove-named",
        word = subscription.word.0.as_str(),
        room = streamer::name(&subscription.room_name).into_owned()
    );
    let remove = action::labelled(
        action::secondary(
            &t!("w10-subs-remove"),
            Some(Message::RemoveSubscription(subscription.id)),
        ),
        &remove_named,
    );
    row![details, open, remove]
        .spacing(tokens.space.x4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// The most subscription buttons the space bar shows. The others are counted on a "+N" button.
const SPACE_BAR_MAX: usize = 8;

/// The subscriptions the space bar shows, and how many it leaves out: the ones with new matches
/// first, then in creation order, the first [`SPACE_BAR_MAX`] of them.
fn space_bar_shown(subscriptions: &[Subscription]) -> (Vec<&Subscription>, u32) {
    let mut ranked: Vec<&Subscription> = subscriptions.iter().collect();
    ranked.sort_by_key(|subscription| (subscription.new == 0, subscription.id));
    let hidden = ranked.len().saturating_sub(SPACE_BAR_MAX);
    ranked.truncate(SPACE_BAR_MAX);
    (ranked, u32::try_from(hidden).unwrap_or(u32::MAX))
}

/// The subscription buttons of the space bar: one round button per shown subscription under the
/// saved messages button, then a "+N" button for the others. `None` when the MessageSubscriptions
/// feature is off or there is no subscription.
pub fn space_bar(state: &State) -> Option<Element<'_, Message>> {
    if !state.is_enabled(FeatureId::MessageSubscriptions) || state.subscriptions.is_empty() {
        return None;
    }
    let tokens = theme::active();
    let (shown, hidden) = space_bar_shown(&state.subscriptions);
    let mut buttons: Vec<Element<'_, Message>> =
        shown.into_iter().map(subscription_button).collect();
    if hidden > 0 {
        buttons.push(more_button(hidden));
    }
    Some(
        column(buttons)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .align_x(Horizontal::Center)
            .into(),
    )
}

/// The "+N" button of the space bar: the subscriptions it leaves out. It opens the Subscriptions
/// settings page, where all of them are listed.
fn more_button<'a>(hidden: u32) -> Element<'a, Message> {
    let tokens = theme::active();
    let label = t!("w10-subs-more", count = hidden);
    let title = t!("w10-subs-more-title", count = hidden);
    let button = button_widget(
        text(label)
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary),
    )
    .padding(tokens.space.x1)
    .on_press(Message::OpenSubscriptionSettings);
    let button = action::labelled(button, &title);
    tooltip::tooltip(button, &title, Position::Right)
}

/// The name of a subscription button: its word and its room.
fn button_title(subscription: &Subscription) -> String {
    let room = streamer::name(&subscription.room_name);
    t!(
        "w10-subs-title",
        word = subscription.word.0.as_str(),
        room = room.as_ref()
    )
}

/// One subscription button: its round avatar, the word's initial, with the count of new matches
/// on the corner. It opens the subscription's matches. Its title, "word in room", is the tooltip
/// and the accessible name.
fn subscription_button(subscription: &Subscription) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let radius = tokens.radius.md;
    let id = subscription.id.to_string();
    let avatar: Element<'_, Message> = Avatar::new(&id, Some(&subscription.word.0))
        .size(avatar::MD)
        .view();
    let content: Element<'_, Message> = if subscription.new > 0 {
        let corner = container(badge::badge(subscription.new, Kind::Highlight))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Right)
            .align_y(Vertical::Top);
        stack([avatar, corner.into()]).into()
    } else {
        avatar
    };
    let button = button_widget(content)
        .padding(tokens.space.x1)
        .on_press(Message::OpenSubscription(subscription.id))
        .style(move |_: &iced::Theme, status: Status| {
            let background = match status {
                Status::Pressed => Some(pressed_background),
                Status::Hovered => Some(hovered_background),
                Status::Active | Status::Disabled => None,
            };
            button::Style {
                background: background.map(Background::Color),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    let title = button_title(subscription);
    let button = action::labelled(button, &title);
    tooltip::tooltip(button, &title, Position::Right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::avatar::set_streamer_mode;
    use core_api::extras::SubscriptionWord;
    use core_api::{Event, ExtrasEvt, RoomId};

    #[test]
    fn the_tooltip_of_a_button_hides_the_room_in_streamer_mode() {
        let subscription = Subscription {
            id: 1,
            room: RoomId::from("!a:example.org"),
            room_name: "Design".to_owned(),
            word: SubscriptionWord("rust".to_owned()),
            days: 7,
            total: 0,
            new: 0,
        };
        assert!(button_title(&subscription).contains("Design"));
        set_streamer_mode(true);
        let title = button_title(&subscription);
        set_streamer_mode(false);
        assert!(!title.contains("Design") && title.contains(streamer::MASK));
    }

    #[test]
    fn the_page_shows_nothing_on_the_space_bar_while_the_feature_is_off() {
        let state = State::default();
        assert!(space_bar(&state).is_none());
    }

    #[test]
    fn a_button_per_subscription_with_its_new_count_when_the_feature_is_on() {
        let mut state = State::default();
        state.on_event(&Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled: vec![FeatureId::MessageSubscriptions],
        }));
        state.on_event(&Event::Extras(ExtrasEvt::Subscriptions {
            request: None,
            subscriptions: vec![
                Subscription {
                    id: 1,
                    room: RoomId::from("!a:example.org"),
                    room_name: "Room".to_owned(),
                    word: SubscriptionWord("rust".to_owned()),
                    days: 7,
                    total: 120,
                    new: 120,
                },
                Subscription {
                    id: 2,
                    room: RoomId::from("!b:example.org"),
                    room_name: "Other".to_owned(),
                    word: SubscriptionWord("go".to_owned()),
                    days: 0,
                    total: 0,
                    new: 0,
                },
            ],
        }));
        assert!(space_bar(&state).is_some());
    }

    fn subscription(id: u64, new: u32) -> Subscription {
        Subscription {
            id,
            room: RoomId::from("!a:example.org"),
            room_name: "Room".to_owned(),
            word: SubscriptionWord(format!("word{id}")),
            days: 7,
            total: new,
            new,
        }
    }

    #[test]
    fn the_space_bar_ranks_the_new_first_then_by_creation_and_counts_the_rest() {
        let subscriptions = vec![
            subscription(1, 0),
            subscription(2, 3),
            subscription(3, 0),
            subscription(4, 1),
        ];
        let (shown, hidden) = space_bar_shown(&subscriptions);
        let ids: Vec<u64> = shown.iter().map(|subscription| subscription.id).collect();
        assert_eq!(ids, vec![2, 4, 1, 3]);
        assert_eq!(hidden, 0);
    }

    #[test]
    fn the_space_bar_shows_eight_at_most_and_counts_the_others() {
        // Ten subscriptions, the last two with new matches: they come first.
        let mut subscriptions: Vec<Subscription> = (1..=8).map(|id| subscription(id, 0)).collect();
        subscriptions.push(subscription(9, 2));
        subscriptions.push(subscription(10, 5));
        let (shown, hidden) = space_bar_shown(&subscriptions);
        let ids: Vec<u64> = shown.iter().map(|subscription| subscription.id).collect();
        assert_eq!(ids, vec![9, 10, 1, 2, 3, 4, 5, 6]);
        assert_eq!(hidden, 2);
    }
}

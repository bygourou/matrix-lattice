//! The explore page of a space (6.9a): the rooms and spaces of its hierarchy, the space itself
//! left out. A row has its avatar, its name, its topic and its tags (Space, Suggested, members),
//! and a View button for a joined room, or a Join button (Joining while the request runs, and a
//! line saying so when the join failed). Load more asks the core for the next page of the
//! hierarchy. Colours and sizes come from the active tokens ([`theme::active`]).

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, Space, column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::rooms::SpaceChild;

use super::{Message, State, bar};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button::{self, Kind, Size};

/// The explore page of the explored space, or an empty element when no page is open.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let Some(explored) = state.explored.as_ref() else {
        return Space::new().into();
    };
    let name = state
        .spaces()
        .iter()
        .find(|space| space.id == explored.space)
        .map_or_else(
            || explored.space.as_str().to_owned(),
            |space| space.name.clone(),
        );
    let title = column![
        text(t!("w6-spaces-explore-rooms"))
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        text(name)
            .size(tokens.font.size_heading_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1);
    let header = row![
        title,
        Space::new().width(Length::Fill),
        button::tertiary(&t!("w6-spaces-close"), Some(Message::CloseExplore)),
    ]
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center);

    let mut list = Column::new().spacing(tokens.space.x2);
    if !explored.loaded {
        list = list.push(notice(t!("w6-spaces-loading")));
    } else {
        let visible = state.visible_children();
        if visible.is_empty() {
            list = list.push(notice(t!("w6-spaces-empty")));
        }
        for child in visible {
            list = list.push(entry(state, child));
        }
    }
    if !explored.children.is_empty() {
        list = list.push(button::secondary(
            &t!("w6-spaces-load-more"),
            Some(Message::LoadMore),
        ));
    }

    let mut body = column![header]
        .spacing(tokens.space.x4)
        .height(Length::Fill);
    if let Some(status) = bar::status(state) {
        body = body.push(status);
    }
    body = body.push(scrollable(list).height(Length::Fill));
    container(body)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// A line of secondary text that stands for the state of the list (loading, empty).
fn notice<'a>(label: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .into()
}

/// One row of the hierarchy: the child, its tags, and its action.
fn entry<'a>(state: &State, child: &'a SpaceChild) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = child
        .name
        .clone()
        .or_else(|| child.alias.clone())
        .unwrap_or_else(|| child.room.as_str().to_owned());
    let avatar: Element<'a, Message> = Avatar::new(child.room.as_str(), Some(name.as_str()))
        .size(avatar::MD)
        .square()
        .view();

    let mut details = Column::new().spacing(tokens.space.x1).push(
        text(name)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary)
            .wrapping(Wrapping::None),
    );
    if let Some(topic) = child.topic.as_deref() {
        details = details.push(
            text(topic)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .wrapping(Wrapping::None),
        );
    }
    let tags = tags(child);
    if !tags.is_empty() {
        details = details.push(
            text(tags)
                .size(tokens.font.size_body_xs)
                .color(colors.text_secondary),
        );
    }
    if state.join_failed(&child.room) {
        details = details.push(
            text(t!("w6-spaces-join-failed"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_critical_primary),
        );
    }

    let action: Element<'a, Message> = if State::joined(child) {
        button::sized(
            Kind::Secondary,
            &t!("w6-spaces-view"),
            Some(Message::View(child.room.clone())),
            Size::Small,
        )
        .into()
    } else if state.joining(&child.room) {
        button::sized(Kind::Secondary, &t!("w6-spaces-joining"), None, Size::Small).into()
    } else {
        button::sized(
            Kind::Primary,
            &t!("w6-spaces-join"),
            Some(Message::Join(child.room.clone())),
            Size::Small,
        )
        .into()
    };

    let content = row![avatar, container(details).width(Length::Fill), action]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);
    container(content)
        .padding([tokens.space.x2, tokens.space.x4])
        .width(Length::Fill)
        .into()
}

/// The tags of a child, joined with a middle dot: Space, Suggested, and the member count of a
/// room. Empty when there is none.
fn tags(child: &SpaceChild) -> String {
    let mut tags = Vec::new();
    if child.is_space {
        tags.push(t!("w6-spaces-space-tag"));
    } else {
        let members = usize::try_from(child.member_count).unwrap_or(usize::MAX);
        tags.push(t!("w6-spaces-members", count = members));
    }
    if child.suggested {
        tags.push(t!("w6-spaces-suggested"));
    }
    tags.join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use lattice_core::api::RoomId;

    use super::*;

    fn child(is_space: bool, suggested: bool, members: u64) -> SpaceChild {
        SpaceChild {
            room: RoomId::from("!r:x"),
            name: Some("Room".to_owned()),
            topic: None,
            alias: None,
            avatar: None,
            is_space,
            member_count: members,
            membership: None,
            suggested,
            children_count: 0,
        }
    }

    #[test]
    fn tags_name_the_kind_and_the_suggestion() {
        assert_eq!(tags(&child(true, false, 0)), "Space");
        assert_eq!(tags(&child(true, true, 0)), "Space \u{b7} Suggested");
        assert_eq!(tags(&child(false, false, 1)), "1 member");
        assert_eq!(tags(&child(false, true, 3)), "3 members \u{b7} Suggested");
    }
}

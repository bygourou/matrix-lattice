//! The explore page of a space (6.9a): the rooms and spaces of its hierarchy, the space itself
//! left out. A row has its avatar, its name, its topic and its tags (Space, Suggested, members),
//! and a View button for a joined room, or a Join button (Joining while the request runs, and a
//! line saying so when the join failed). A Remove button takes the child out of the space (a line
//! says so when it failed). The foot of the list follows the pagination of the hierarchy: Load
//! more, Loading, nothing at the end, or the failure with Retry. The header button opens the
//! picker, which replaces the list: a filter, the joined rooms to tick, and Add and Cancel.
//! The create form (a space's sibling page in the main pane) is a form: name, description,
//! access, and Create and Cancel. Colours and sizes come from the active tokens
//! ([`theme::active`]).

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, Space, column, container, row, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomAccess, SpaceChild};

use super::{AddExisting, Candidate, CreateSpace, Footer, Message, State, bar};
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::checkbox::checkbox;
use crate::widgets::radio::radio_group;
use crate::widgets::text_field::text_field;

/// The page of the main pane: the create form while it is open, else the explore page of the
/// explored space (an empty element when no page is open).
pub fn view(state: &State) -> Element<'_, Message> {
    if let Some(create) = state.create.as_ref() {
        return create_form(create, state.creating.is_some());
    }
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
    let mut header = row![title, Space::new().width(Length::Fill)]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    if state.adding.is_none() && state.can_manage() {
        header = header.push(button::secondary(
            &t!("w11-spaces-add-existing"),
            Some(Message::AddExisting),
        ));
    }
    header = header.push(button::tertiary(
        &t!("w6-spaces-close"),
        Some(Message::CloseExplore),
    ));

    let mut body = column![header]
        .spacing(tokens.space.x4)
        .height(Length::Fill);
    if let Some(status) = bar::status(state) {
        body = body.push(status);
    }
    body = match state.adding.as_ref() {
        Some(adding) => body.push(picker(adding)),
        None => body.push(scrollable(list(state)).height(Length::Fill)),
    };
    container(body)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The list of the hierarchy, with its foot. A failed page replaces the loading and the empty
/// notices: the failure line of the foot stands for them.
fn list(state: &State) -> Column<'_, Message> {
    let tokens = theme::active();
    let mut list = Column::new().spacing(tokens.space.x2);
    let Some(explored) = state.explored.as_ref() else {
        return list;
    };
    let footer = state.footer();
    let failed = footer == Footer::Failed;
    if !explored.loaded && !failed {
        list = list.push(notice(t!("w6-spaces-loading")));
    } else {
        let visible = state.visible_children();
        if visible.is_empty() && !failed {
            list = list.push(notice(t!("w6-spaces-empty")));
        }
        for child in visible {
            list = list.push(entry(state, child));
        }
    }
    if let Some(foot) = footer_element(footer) {
        list = list.push(foot);
    }
    list
}

/// The foot of the list for `footer`: nothing, a Load more button, a disabled Loading button,
/// or the failure line with a Retry button.
fn footer_element<'a>(footer: Footer) -> Option<Element<'a, Message>> {
    let tokens = theme::active();
    match footer {
        Footer::Nothing => None,
        Footer::LoadMore => {
            Some(button::secondary(&t!("w6-spaces-load-more"), Some(Message::LoadMore)).into())
        }
        Footer::Loading => Some(button::secondary(&t!("w11-spaces-loading-more"), None).into()),
        Footer::Failed => Some(
            column![
                text(t!("w11-spaces-page-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary),
                button::secondary(&t!("w11-spaces-retry"), Some(Message::LoadMore)),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ),
    }
}

/// The picker of the rooms to add to the space: the filter, one checkbox per matching room (a
/// space says so), the failure line, and Add and Cancel. Ticks are locked while adds wait.
fn picker(adding: &AddExisting) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let sending = !adding.sending.is_empty();
    let filter_label = t!("w11-spaces-add-filter");
    let filter = text_field(
        Some(filter_label.as_str()),
        &adding.filter,
        "",
        Message::AddFilter,
    );

    let mut rows = Column::new().spacing(tokens.space.x2);
    if adding.shown.is_empty() {
        rows = rows.push(notice(t!("w11-spaces-add-none")));
    }
    for candidate in adding.matching() {
        rows = rows.push(candidate_row(adding, candidate, sending));
    }

    let mut content = Column::new()
        .spacing(tokens.space.x3)
        .height(Length::Fill)
        .push(filter)
        .push(scrollable(rows).height(Length::Fill));
    if adding.failed {
        content = content.push(
            text(t!("w11-spaces-add-failed"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_critical_primary),
        );
    }
    let can_add = !sending && !adding.selected.is_empty();
    let answers = row![
        button::primary(
            &t!("w11-spaces-add"),
            can_add.then_some(Message::AddConfirm)
        ),
        button::secondary(
            &t!("w6-spaces-cancel"),
            (!sending).then_some(Message::AddCancel)
        ),
    ]
    .spacing(tokens.space.x2);
    content.push(answers).into()
}

/// The form to create a space, in the main pane. The name is required: Create stays disabled
/// without one. While the creation waits, the fields and the buttons are locked (the radio
/// cannot be disabled: its choice is ignored instead) and the failure line shows after an error.
fn create_form(create: &CreateSpace, sending: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w11-spaces-create-title"))
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let name_label = t!("w11-spaces-create-name");
    let name = text_field(
        Some(name_label.as_str()),
        &create.name,
        "",
        Message::CreateName,
    );
    let name = if sending { name.disabled() } else { name };
    let topic_label = t!("w11-spaces-create-topic");
    let topic = text_field(
        Some(topic_label.as_str()),
        &create.topic,
        "",
        Message::CreateTopic,
    );
    let topic = if sending { topic.disabled() } else { topic };
    let public = t!("w11-spaces-create-public");
    let private = t!("w11-spaces-create-private");
    let access = radio_group(
        &[
            (RoomAccess::Public, public.as_str()),
            (RoomAccess::Private, private.as_str()),
        ],
        Some(create.access),
        Message::CreateAccess,
    );

    let mut content = Column::new()
        .spacing(tokens.space.x3)
        .push(title)
        .push(name)
        .push(topic)
        .push(access);
    if create.failed {
        content = content.push(
            text(t!("w11-spaces-create-failed"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_critical_primary),
        );
    }
    let can_create = !sending && !create.name.trim().is_empty();
    let confirm_label = if sending {
        t!("w11-spaces-create-creating")
    } else {
        t!("w11-spaces-create-confirm")
    };
    let answers = row![
        button::primary(&confirm_label, can_create.then_some(Message::CreateConfirm)),
        button::secondary(
            &t!("w6-spaces-cancel"),
            (!sending).then_some(Message::CreateCancel)
        ),
    ]
    .spacing(tokens.space.x2);
    content = content.push(answers);
    container(content)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// One checkbox of the picker, ticked when the room is selected. A space is marked as one.
fn candidate_row<'a>(
    adding: &AddExisting,
    candidate: &Candidate,
    sending: bool,
) -> Element<'a, Message> {
    let toggle = if sending {
        None
    } else {
        let room = candidate.id.clone();
        Some(move |_: bool| Message::AddToggle(room.clone()))
    };
    checkbox(
        candidate.label.clone(),
        adding.selected.contains(&candidate.id),
        toggle,
    )
}

/// A line of secondary text that stands for the state of the list (loading, empty).
fn notice<'a>(label: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .into()
}

/// One row of the hierarchy: the child, its tags, and its actions.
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
    if state.remove_failed.contains(&child.room) {
        details = details.push(
            text(t!("w11-spaces-remove-failed"))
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
    let actions = if !state.can_manage() {
        row![action]
    } else if state.removing(&child.room) {
        let removing: Element<'a, Message> = button::sized(
            Kind::Tertiary,
            &t!("w11-spaces-removing"),
            None,
            Size::Small,
        )
        .into();
        row![action, removing]
    } else {
        let remove: Element<'a, Message> = button::sized(
            Kind::Tertiary,
            &t!("w11-spaces-remove"),
            Some(Message::RemoveChild(child.room.clone())),
            Size::Small,
        )
        .into();
        row![action, remove]
    }
    .spacing(tokens.space.x2)
    .align_y(Vertical::Center);

    let content = row![avatar, container(details).width(Length::Fill), actions]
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

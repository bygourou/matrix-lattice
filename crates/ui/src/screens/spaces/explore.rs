//! The explore page of a space (6.9a): the rooms and spaces of its hierarchy, the space itself
//! left out. A row has its avatar, its name, its topic and its tags (Space, Suggested, members),
//! and a View button for a joined room, or a Join button (Joining while the request runs, and a
//! line saying so when the join failed). A Remove button takes the child out of the space (a line
//! says so when it failed). The foot of the list follows the pagination of the hierarchy: Load
//! more, Loading, nothing at the end, or the failure with Retry. The header button opens the
//! picker, which replaces the list: a filter, the joined rooms to tick, and Add and Cancel.
//! The create form (a space's sibling page in the main pane) is a three-step wizard: access,
//! details (name, address, description), first rooms, with Back, Cancel, Next and Create. Colours
//! and sizes come from the active tokens ([`theme::active`]).

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, Row, Space, column, container, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomAccess, SpaceChild};

use super::{AddExisting, Candidate, CreateSpace, Explored, Footer, Message, State, Step, bar};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, fonts};
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::checkbox::checkbox;
use crate::widgets::ellipsis::ellipsis;
use crate::widgets::error_text::error_text;
use crate::widgets::radio::radio_group;
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;
use crate::widgets::virtual_list;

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
    // While the picker is open, its title is "Add existing rooms", not "Explore rooms".
    let kicker = if state.adding.is_some() {
        t!("w11-spaces-add-title")
    } else {
        t!("w6-spaces-explore-rooms")
    };
    let title = column![
        text(kicker)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        ellipsis(shown_name(&name))
            .size(tokens.font.size_heading_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary),
    ]
    .spacing(tokens.space.x1)
    .width(Length::Fill);
    let mut header = row![title]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    if state.adding.is_none() && state.can_invite() {
        header = header.push(button::secondary(
            &t!("w16-spaces-invite"),
            Some(Message::Invite(explored.space.clone())),
        ));
    }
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
        .width(Length::Fill)
        .height(Length::Fill);
    if let Some(status) = bar::status(state) {
        body = body.push(status);
    }
    body = match state.adding.as_ref() {
        Some(adding) => body.push(picker(adding)),
        None => body.push(list(state, explored)),
    };
    container(body)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The list of the hierarchy: the notice of its state, the rows in a virtual list that scrolls
/// (the space itself is an empty row, so the rows keep the core's indices), and the foot. A
/// failed page replaces the loading and the empty notices: the failure line of the foot stands
/// for them.
fn list<'a>(state: &'a State, explored: &'a Explored) -> Element<'a, Message> {
    let tokens = theme::active();
    let footer = state.footer();
    let failed = footer == Footer::Failed;
    let mut list = Column::new()
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .height(Length::Fill);
    if !explored.loaded && !failed {
        list = list.push(notice(t!("w6-spaces-loading")));
    } else if state.visible_children().is_empty() && !failed {
        list = list.push(notice(t!("w6-spaces-empty")));
        if state.can_manage() && state.adding.is_none() {
            list = list.push(
                row![
                    button::secondary(&t!("w11-spaces-add-existing"), Some(Message::AddExisting),),
                    button::secondary(
                        &t!("w16-spaces-create-room"),
                        Some(Message::NewRoom(explored.space.clone())),
                    ),
                ]
                .spacing(tokens.space.x2),
            );
        }
    }
    let rows = virtual_list::virtual_list(
        &explored.list,
        move |child: &'a SpaceChild| -> Element<'a, Message> {
            if child.room == explored.space {
                Space::new()
                    .width(Length::Fill)
                    .height(Length::Fixed(0.0))
                    .into()
            } else {
                entry(state, child)
            }
        },
        Message::List,
    );
    list = list.push(container(rows).width(Length::Fill).height(Length::Fill));
    if let Some(foot) = footer_element(footer) {
        list = list.push(foot);
    }
    list.into()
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
                error_text(t!("w11-spaces-page-failed")),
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
    // Rooms first, then the direct messages under their own heading (the order of the list is
    // kept within each group).
    for candidate in adding.matching().filter(|candidate| !candidate.is_dm) {
        rows = rows.push(candidate_row(adding, candidate, sending));
    }
    let mut dms = adding
        .matching()
        .filter(|candidate| candidate.is_dm)
        .peekable();
    if dms.peek().is_some() {
        rows = rows.push(section_heading(t!("w11-spaces-add-dms")));
        for candidate in dms {
            rows = rows.push(candidate_row(adding, candidate, sending));
        }
    }

    let mut content = Column::new()
        .spacing(tokens.space.x3)
        .height(Length::Fill)
        .push(filter)
        .push(scroll::vertical(rows).height(Length::Fill));
    if adding.failed {
        content = content.push(error_text(t!("w11-spaces-add-failed")));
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

/// The form to create a space, in the main pane, one step at a time: the access, then the
/// details (the name, the address of a public space, the description), then the first rooms.
/// Next waits for a complete step (the name, and the address of a public space), Back goes to
/// the previous step, and Create sends the form from the last one. While the creation waits, the
/// fields and the buttons are locked (the radio cannot be disabled: its choice is ignored
/// instead) and the failure line shows after an error.
fn create_form(create: &CreateSpace, sending: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let title = text(t!("w11-spaces-create-title"))
        .size(tokens.font.size_heading_md)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(colors.text_primary);
    let body = match create.step {
        Step::Access => access_step(create),
        Step::Details => details_step(create, sending),
        Step::Rooms => rooms_step(create, sending),
    };
    let mut content = Column::new()
        .spacing(tokens.space.x3)
        .push(title)
        .push(body);
    if create.failed {
        content = content.push(error_text(t!("w11-spaces-create-failed")));
    }
    content = content.push(create_buttons(create, sending));
    container(content)
        .padding(tokens.space.x4)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The first step: public or private.
fn access_step(create: &CreateSpace) -> Element<'_, Message> {
    let public = t!("w11-spaces-create-public");
    let private = t!("w11-spaces-create-private");
    radio_group(
        &[
            (RoomAccess::Public, public.as_str()),
            (RoomAccess::Private, private.as_str()),
        ],
        Some(create.access),
        Message::CreateAccess,
    )
}

/// The second step: the name, the address (a public space only) and the description.
fn details_step(create: &CreateSpace, sending: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let name_label = t!("w11-spaces-create-name");
    let mut name = text_field(
        Some(name_label.as_str()),
        &create.name,
        "",
        Message::CreateName,
    );
    if create.name_missing {
        name = name.error(&t!("w11-spaces-create-name-required"));
    }
    let name: Element<'_, Message> = if sending {
        name.disabled().into()
    } else {
        name.into()
    };
    let mut column = Column::new().spacing(tokens.space.x3).push(name);
    if create.access == RoomAccess::Public {
        let alias_label = t!("w11-spaces-create-alias");
        let alias_placeholder = t!("w11-spaces-create-alias-placeholder");
        column = column.push(field(
            Some(alias_label.as_str()),
            &create.alias,
            alias_placeholder.as_str(),
            Message::CreateAlias,
            sending,
        ));
    }
    let topic_label = t!("w11-spaces-create-topic");
    column
        .push(field(
            Some(topic_label.as_str()),
            &create.topic,
            "",
            Message::CreateTopic,
            sending,
        ))
        .into()
}

/// The last step: the first rooms, prefilled with General and Random, as Element does.
fn rooms_step(create: &CreateSpace, sending: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let name = create.name.trim();
    let heading = if create.access == RoomAccess::Public {
        t!("w11-spaces-create-rooms-public", space = name)
    } else {
        t!("w11-spaces-create-rooms-private")
    };
    let placeholders = [
        t!("w11-spaces-create-room-general"),
        t!("w11-spaces-create-room-random"),
        t!("w11-spaces-create-room-support"),
    ];
    let mut column = Column::new().spacing(tokens.space.x3).push(
        text(heading)
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary),
    );
    for (index, (room, placeholder)) in create.rooms.iter().zip(&placeholders).enumerate() {
        column = column.push(field(
            None,
            room,
            placeholder,
            move |room| Message::CreateRoom(index, room),
            sending,
        ));
    }
    column
        .push(
            text(t!("w11-spaces-create-rooms-description"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        )
        .into()
}

/// A field of the form, locked while the creation waits.
fn field<'a>(
    label: Option<&str>,
    value: &str,
    placeholder: &str,
    on_input: impl Fn(String) -> Message + 'a,
    sending: bool,
) -> Element<'a, Message> {
    let field = text_field(label, value, placeholder, on_input);
    if sending {
        field.disabled().into()
    } else {
        field.into()
    }
}

/// The buttons of the form: Back (not on the first step), Cancel, and the step's forward action:
/// Next, or Create on the last step. Next waits for a complete step, Create too.
fn create_buttons(create: &CreateSpace, sending: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let mut answers = Row::new().spacing(tokens.space.x2);
    if create.step != Step::Access {
        answers = answers.push(button::secondary(
            &t!("w11-spaces-create-back"),
            (!sending).then_some(Message::CreateBack),
        ));
    }
    answers = answers.push(button::secondary(
        &t!("w6-spaces-cancel"),
        (!sending).then_some(Message::CreateCancel),
    ));
    let complete = !sending && create.details_valid();
    // Next on the details stays on while only the name is missing: the press shows why (see
    // `CreateSpace::name_missing`). An address still missing keeps it off.
    let next_details = !sending && (create.name.trim().is_empty() || create.details_valid());
    let forward = match create.step {
        Step::Access => button::primary(
            &t!("w11-spaces-create-next"),
            (!sending).then_some(Message::CreateNext),
        ),
        Step::Details => button::primary(
            &t!("w11-spaces-create-next"),
            next_details.then_some(Message::CreateNext),
        ),
        Step::Rooms => {
            let label = if sending {
                t!("w11-spaces-create-creating")
            } else {
                t!("w11-spaces-create-confirm")
            };
            button::primary(&label, complete.then_some(Message::CreateConfirm))
        }
    };
    answers.push(forward).into()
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
        shown_name(&candidate.label),
        adding.selected.contains(&candidate.id),
        toggle,
    )
}

/// A room or space name, or its topic, as the rows show it: masked in the streamer mode (the
/// name of a room, a space or a topic can name people or projects).
fn shown_name(name: &str) -> String {
    streamer::name(name).into_owned()
}

/// The heading of a group of rows in the picker.
fn section_heading<'a>(label: String) -> Element<'a, Message> {
    let tokens = theme::active();
    text(label)
        .size(tokens.font.size_body_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_secondary)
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
        .mxc(child.avatar.as_ref())
        .size(avatar::MD)
        .square()
        .view();

    let mut details = Column::new().spacing(tokens.space.x1).push(
        text(shown_name(&name))
            .size(tokens.font.size_body_md)
            .font(fonts::weight(tokens.font.weight_semibold))
            .color(colors.text_primary)
            .wrapping(Wrapping::None),
    );
    if let Some(topic) = child.topic.as_deref() {
        details = details.push(
            text(shown_name(topic))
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
        details = details.push(error_text(t!("w6-spaces-join-failed")));
    }
    if state.remove_failed.contains(&child.room) {
        details = details.push(error_text(t!("w11-spaces-remove-failed")));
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

    #[test]
    fn names_and_topics_are_masked_in_streamer_mode() {
        avatar::set_streamer_mode(false);
        assert_eq!(shown_name("Design"), "Design");
        avatar::set_streamer_mode(true);
        assert_eq!(shown_name("Design"), streamer::MASK);
        assert_eq!(shown_name("Office topics"), streamer::MASK);
        avatar::set_streamer_mode(false);
    }
}

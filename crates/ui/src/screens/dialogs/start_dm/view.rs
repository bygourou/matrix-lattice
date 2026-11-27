use iced::widget::column;

use super::*;

/// One result row: avatar, name and user ID, and the status of a person already in the room
/// or invited. It is a button sending `on_press` (none while a direct message opens, or for a
/// person already there), highlighted when it is picked.
pub(super) fn row_view<'a>(
    entry: &Entry,
    selected: bool,
    presence: Option<Presence>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;

    let avatar: Element<'a, Message> = Avatar::new(entry.id.as_str(), Some(entry.name.as_str()))
        .mxc(entry.avatar.as_ref())
        .size(avatar::MD)
        .view();
    let name = text(streamer::name(&entry.name).into_owned())
        .size(tokens.font.size_body_md)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let name = container(name).width(Length::Fill).clip(true);
    // A row without a detail is one line: an empty detail would still take a line of height and
    // push the name above the avatar's centre.
    let body: Element<'a, Message> = if entry.detail.is_empty() {
        name.into()
    } else {
        let detail = text(entry.detail.clone())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary)
            .wrapping(Wrapping::None);
        let detail = container(detail).width(Length::Fill).clip(true);
        column![name, detail]
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    };
    let mut content = row![avatar, body]
        .spacing(tokens.space.x3)
        .align_y(Vertical::Center);
    if let Some(presence) = presence {
        content = content.push(
            text(presence.label())
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary)
                .wrapping(Wrapping::None),
        );
    }

    let selected_background = selected.then_some(colors.bg_subtle_secondary);
    let hovered_background = colors.bg_action_tertiary_hovered;
    let pressed_background = colors.bg_subtle_primary;
    let text_color = colors.text_primary;
    button_widget(
        container(content)
            .padding([tokens.space.x2, tokens.space.x4])
            .width(Length::Fill),
    )
    .on_press_maybe(on_press)
    .padding(0)
    .width(Length::Fill)
    .style(move |_, status: Status| {
        let background = match status {
            Status::Pressed => Some(pressed_background),
            Status::Hovered => Some(hovered_background),
            Status::Active | Status::Disabled => selected_background,
        };
        button::Style {
            background: background.map(iced::Background::Color),
            text_color,
            ..button::Style::default()
        }
    })
    .into()
}

/// A pick of the invite: a chip with a small avatar, the name (the user ID when there is none)
/// and a × sending `on_remove` (none while the invites are sent).
pub(super) fn chip_view<'a>(entry: &Entry, on_remove: Option<Message>) -> Element<'a, Message> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let radius = tokens.radius.md;
    let background = colors.bg_subtle_secondary;

    let avatar: Element<'a, Message> = Avatar::new(entry.id.as_str(), Some(entry.name.as_str()))
        .mxc(entry.avatar.as_ref())
        .size(CHIP_AVATAR_SIZE)
        .view();
    let shown = streamer::name(&entry.name).into_owned();
    let name = text(shown.clone())
        .size(tokens.font.size_body_sm)
        .color(colors.text_primary)
        .wrapping(Wrapping::None);
    let label = t!("w11-invite-unpick", name = shown);
    let remove = icon_button_labelled(Icon::Close, CHIP_ICON_SIZE, on_remove, label.as_str());
    let content = row![avatar, name, remove]
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center);
    container(content)
        .padding([tokens.space.x1, tokens.space.x2])
        .style(move |_| iced::widget::container::Style {
            background: Some(iced::Background::Color(background)),
            border: iced::Border {
                radius: radius.into(),
                ..iced::Border::default()
            },
            ..iced::widget::container::Style::default()
        })
        .into()
}

/// The search field, locked while the direct message opens.
pub(super) fn field_view(field: TextField<'_, Message>, busy: bool) -> Element<'_, Message> {
    if busy {
        field.disabled().into()
    } else {
        field.into()
    }
}

/// The stable ID of the search field.
pub(super) fn field_id() -> widget::Id {
    widget::Id::new(FIELD_ID)
}

impl State {
    /// The warning about the people whose profile was not found: their IDs, and Invite anyway or
    /// Cancel (which keeps the people picked, and sends nothing).
    fn unknown_view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let users: Vec<&str> = self.unknown.iter().map(UserId::as_str).collect();
        let warning = text(t!("w11-invite-unknown", users = users.join(", ")))
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_warning_primary);
        let cancel = t!("w11-start-dm-cancel");
        let anyway = t!("w11-invite-anyway");
        let buttons = Row::new()
            .spacing(tokens.space.x2)
            .push(ui_button::secondary(&cancel, Some(Message::DismissUnknown)))
            .push(ui_button::primary(&anyway, Some(Message::InviteAnyway)));
        Column::new()
            .spacing(tokens.space.x2)
            .push(warning)
            .push(buttons)
            .into()
    }
}

impl State {
    /// The chips of the picks (invite mode), wrapping over the lines of the dialog. Their × is
    /// off while the invites are sent.
    fn chips_view(&self, busy: bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut chips = Row::new().spacing(tokens.space.x2);
        for pick in &self.picks {
            let on_remove = (!busy).then(|| Message::Unpick(pick.id.clone()));
            chips = chips.push(chip_view(pick, on_remove));
        }
        chips.wrap().vertical_spacing(tokens.space.x2).into()
    }
}

impl State {
    /// Whether the dialog says "No results": a term long enough to be searched was answered
    /// with no people, and no typed Matrix ID is shown.
    pub(super) fn shows_no_results(&self) -> bool {
        self.rows.is_empty()
            && !self.search_failed
            && self.term().chars().count() >= MIN_SEARCH_CHARS
            && matches!(self.search, Search::Answered(_))
    }

    /// The search field, the rows, the spinner and the error line.
    pub(super) fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let busy = self.busy();
        let search_label = t!("w11-start-dm-search");
        let placeholder = t!("w11-start-dm-placeholder");

        // In invite mode the label, the chips and the field form one group, so the label is
        // drawn here, above the chips, rather than by the field.
        let invite = matches!(self.mode, Mode::Invite(_));
        let mut field = text_field(
            (!invite).then_some(search_label.as_str()),
            &self.query,
            placeholder.as_str(),
            Message::QueryChanged,
        );
        if let Some(hint) = self.hint() {
            field = field.help(&hint);
        }
        let field = field.id(field_id()).on_submit(Message::Go);
        let search: Element<'_, Message> = if invite {
            let mut group = Column::new().spacing(tokens.space.x1).push(
                text(search_label.clone())
                    .size(tokens.font.size_root)
                    .color(tokens.colors.text_primary),
            );
            if !self.picks.is_empty() {
                group = group.push(self.chips_view(busy));
            }
            group.push(field_view(field, busy)).into()
        } else {
            field_view(field, busy)
        };

        let mut list = Column::new().spacing(tokens.space.x1);
        for entry in &self.rows {
            let selected = self.is_picked(&entry.id);
            let presence = self.presence(&entry.id);
            let on_press = (!busy && presence.is_none()).then(|| Message::Pick(entry.id.clone()));
            list = list.push(row_view(entry, selected, presence, on_press));
        }

        let mut column = Column::new()
            .spacing(tokens.space.x3)
            .push(search)
            .push(list);

        if self.search_failed {
            column = column.push(error_text(t!("w11-start-dm-search-failed")));
        } else if self.shows_no_results() {
            column = column.push(
                text(t!("w11-start-dm-no-results"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            );
        }
        if let Some(opening) = self.opening.as_ref() {
            let phase = spinner::phase_at(opening.started, opening.now);
            column = column.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .align_y(Vertical::Center)
                    .push(spinner::spinner(SPINNER_SIZE, phase))
                    .push(text(t!("w11-start-dm-opening")).size(tokens.font.size_body_sm)),
            );
        }
        if let Some(lookups) = self.checking.as_ref() {
            let phase = spinner::phase_at(lookups.started, lookups.now);
            column = column.push(
                Row::new()
                    .spacing(tokens.space.x2)
                    .align_y(Vertical::Center)
                    .push(spinner::spinner(SPINNER_SIZE, phase))
                    .push(text(t!("w11-invite-checking")).size(tokens.font.size_body_sm)),
            );
        }
        if !self.unknown.is_empty() {
            column = column.push(self.unknown_view());
        }
        if self.failed {
            column = column.push(error_text(t!("w11-start-dm-failed")));
        }
        if self.check_failed {
            column = column.push(error_text(t!("w11-start-dm-check-failed")));
        }
        if let Mode::Invite(invite) = &self.mode {
            if self.inviting() {
                column = column.push(
                    text(t!("w11-invite-inviting"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_secondary),
                );
            }
            if !invite.refused.is_empty() && !busy {
                let users: Vec<&str> = invite.refused.iter().map(UserId::as_str).collect();
                column = column.push(error_text(t!(
                    "w11-invite-failed",
                    users = users.join(", ")
                )));
            }
        }
        column.into()
    }
}

use super::*;

/// Maps the window events of the room view to messages: a file dropped on the window.
pub(super) fn file_dropped(
    event: iced::Event,
    _status: event::Status,
    _window: window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        _ => None,
    }
}

/// The notice of a jump whose focus the core refused: the event is missing or out of reach when
/// the core says so, the generic failure for any other error.
pub(super) fn jump_failure(kind: &ErrorKind) -> jump::Notice {
    match kind {
        ErrorKind::NotFound | ErrorKind::Forbidden => jump::Notice::EventUnavailable,
        _ => jump::Notice::Failed,
    }
}

/// Whether the core refused a focus because a newer one came first: the newer one is the answer
/// the user gets, so the refusal is silent.
pub(super) fn is_superseded(kind: &ErrorKind) -> bool {
    matches!(kind, ErrorKind::Other(message) if message.contains("superseded"))
}

/// Whether `item` is the event the last jump landed on.
pub(super) fn is_highlighted(item: &TimelineItem, highlighted: Option<&EventId>) -> bool {
    match (&item.kind, highlighted) {
        (TimelineItemKind::Event(event), Some(id)) => {
            matches!(&event.key, EventKey::Remote(key) if key == id)
        }
        _ => false,
    }
}

/// The tile of the event a jump landed on, on the selected background (the room list's
/// selected row uses the same token).
pub(super) fn highlight<'a>(
    tile: Element<'a, app::Message>,
    surface: iced::Color,
) -> Element<'a, app::Message> {
    container(tile)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(surface.into()),
            ..container::Style::default()
        })
        .into()
}

/// The typing line for `names`: "Alice is typing…", "Alice and Bob are typing…", or
/// "Alice and 2 others are typing…" (the others than the first). `None` when nobody types.
pub(super) fn typing_text(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [name] => Some(t!("w6-room-typing-one", name = name.as_str())),
        [first, second] => Some(t!(
            "w6-room-typing-two",
            first = first.as_str(),
            second = second.as_str()
        )),
        [first, rest @ ..] => Some(t!(
            "w6-room-typing-many",
            first = first.as_str(),
            count = rest.len()
        )),
    }
}

/// Whether a diff of the timeline puts a tombstone event (the room was replaced) in the list.
/// The chat effect a diff starts. Only a message appended live (a `PushBack`: not the backfill, nor
/// a reset of the timeline) that is not in a thread starts one, and only when the Preferences show
/// the effects and reduced motion is off.
pub(super) fn live_effect(
    diff: &ListDiff<TimelineItem>,
    show: bool,
    reduced: bool,
) -> Option<effects::Kind> {
    if !show || reduced {
        return None;
    }
    let ListDiff::PushBack(item) = diff else {
        return None;
    };
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    if event.thread_root.is_some() {
        return None;
    }
    match &event.content {
        TimelineContent::Message(message) => effects::detect_message(&message.kind, &message.body),
        _ => None,
    }
}

pub(super) fn carries_tombstone(diff: &ListDiff<TimelineItem>) -> bool {
    carries_state(diff, |change| {
        matches!(change, StateChange::Tombstone { .. })
    })
}

/// Whether a diff of the timeline puts a state event matching `wanted` in the list.
pub(super) fn carries_state(
    diff: &ListDiff<TimelineItem>,
    wanted: impl Fn(&StateChange) -> bool,
) -> bool {
    let is_wanted = |item: &TimelineItem| {
        matches!(
            &item.kind,
            TimelineItemKind::Event(event)
                if matches!(&event.content, TimelineContent::State(change) if wanted(change))
        )
    };
    match diff {
        ListDiff::Append(items) | ListDiff::Reset(items) => items.iter().any(is_wanted),
        ListDiff::PushFront(item)
        | ListDiff::PushBack(item)
        | ListDiff::Insert { value: item, .. }
        | ListDiff::Set { value: item, .. } => is_wanted(item),
        ListDiff::Clear
        | ListDiff::PopFront
        | ListDiff::PopBack
        | ListDiff::Remove { .. }
        | ListDiff::Truncate { .. } => false,
    }
}

/// The bar of the live share the user runs in the open room: its line, and a button to stop it.
pub(super) fn live_share_bar<'a>(banner: live_share::Banner) -> Element<'a, app::Message> {
    let tokens = theme::active();
    let background = tokens.colors.bg_subtle_primary;
    let line = if banner.error {
        t!("w10-live-error")
    } else {
        t!("w10-live-sharing")
    };
    container(
        row![
            text(line)
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::link(
                &t!("w10-live-stop"),
                Some(app::Message::Room(Message::StopLiveLocation)),
            ),
        ]
        .spacing(tokens.space.x4)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Length::Fill)
    .padding([tokens.space.x2, tokens.space.x4])
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

/// The banner of a room that an upgrade replaced: its text and the link to the new room.
pub(super) fn replaced_banner<'a>() -> Element<'a, app::Message> {
    let tokens = theme::active();
    let background = tokens.colors.bg_subtle_primary;
    container(
        row![
            text(t!("w11-room-replaced"))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_primary)
                .width(Length::Fill),
            button::link(
                &t!("w11-room-replaced-link"),
                Some(app::Message::Room(Message::OpenSuccessor)),
            ),
        ]
        .spacing(tokens.space.x4)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Length::Fill)
    .padding([tokens.space.x2, tokens.space.x4])
    .style(move |_| container::Style {
        background: Some(background.into()),
        ..container::Style::default()
    })
    .into()
}

impl State {
    /// The timeline with its tiles, and the jump pills over it.
    pub(super) fn timeline_view<'a>(
        &'a self,
        room: &'a RoomSummary,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        composer_popup: bool,
    ) -> Element<'a, app::Message> {
        let tokens = theme::active();
        let ctx = *ctx;
        // A popup over the timeline: the composer's, or the GIF picker of this room's composer.
        let popup_open = composer_popup
            || ctx
                .get::<extras::State>()
                .is_some_and(|extras| extras.gif_picker_open_for(&room.id, None));
        let tile_state = &self.tiles;
        let tile_actions = &self.actions;
        let highlighted = self.highlighted.as_ref();
        let surface = tokens.colors.bg_subtle_secondary;
        let reaction_picker = self.reaction_picker.as_ref();
        let picker_images = &self.picker_emoji;
        let divider = self.divider.clone();
        let row = move |item: &'a TimelineItem| -> Element<'a, app::Message> {
            // The SDK's read marker is not drawn: the divider is the one of the first unread
            // message, and a second one would sit at the bottom of the list.
            if matches!(
                item.kind,
                TimelineItemKind::Virtual(VirtualItem::ReadMarker)
            ) {
                return iced::widget::space().into();
            }
            let tile = tile_state.view(item, &room.id, ext, &ctx);
            let tile = if is_highlighted(item, highlighted) {
                highlight(tile, surface)
            } else {
                tile
            };
            let element = match &item.kind {
                TimelineItemKind::Event(event) => {
                    // The picker is drawn on the event it is open for, from its React button.
                    let picker = reaction_picker
                        .filter(|(target, _)| target.room == room.id && target.key == event.key)
                        .map(|(_, picker)| {
                            let images = |mxc: &str| picker_images.image(mxc);
                            emoji_picker::view(picker, &images)
                                .map(|message| app::Message::Room(Message::ReactionPicker(message)))
                        });
                    if bar_covered(popup_open, picker.is_some()) {
                        tile_actions.decorate_menu_only(&room.id, event, tile, ext, &ctx)
                    } else {
                        tile_actions.decorate_with_picker(&room.id, event, tile, ext, &ctx, picker)
                    }
                }
                TimelineItemKind::Virtual(_) => tile,
            };
            if divider.as_ref() == Some(&item.id) {
                Column::new()
                    .push(tiles::read_marker_divider(&theme::active()))
                    .push(element)
                    .into()
            } else {
                element
            }
        };
        let list = virtual_list::virtual_list(&self.list, row, |message| {
            app::Message::Room(Message::Timeline(message))
        });
        let mut layers: Vec<Element<'a, app::Message>> = vec![list];
        if let Some(trigger) = self.chat_effect {
            layers.push(effects::overlay(trigger));
        }
        let mut body = Column::new()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(stack(layers));
        // The pills sit under the list, not over it: the list ends above them, so no message is
        // covered whatever the layout (bubbles, compact, modern).
        if let Some(pills) = self.jump_pills() {
            body = body.push(
                container(pills)
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .padding(tokens.space.x2),
            );
        }
        if let Some(line) = self.typing_line() {
            body = body.push(line);
        }
        body.into()
    }

    /// Whether the first unread message is above the view. When the room was opened with unread
    /// messages, that is the read marker of that moment (see `first_unread`) scrolled past, or not
    /// loaded yet. Else, with the marker loaded, that is the marker scrolled past. Without it, the
    /// marker is above the loaded rows, so the room has unread messages and the list has rows.
    pub(super) fn unread_above_view(&self) -> bool {
        if !self.room.as_ref().is_some_and(|room| room.unread_count > 0) {
            return false;
        }
        if self.first_unread.is_some() {
            return match self.first_unread_index {
                Some(index) => self.list.visible_range().start > index,
                None => !self.list.items().is_empty(),
            };
        }
        match self.read_marker {
            Some(index) => self.list.visible_range().start > index,
            None => !self.list.items().is_empty(),
        }
    }

    /// Whether the focused timeline already contains the live end: its newest remote event is
    /// the live tip and the room has no newer event.
    pub(super) fn focused_at_live_end(&self) -> bool {
        let Some((tip, _)) = self.live_tip.as_ref() else {
            return false;
        };
        let Some((newest, newest_ms)) = self.newest_remote_event() else {
            return false;
        };
        if &newest != tip {
            return false;
        }
        !self
            .room
            .as_ref()
            .and_then(|room| room.timestamp_ms)
            .is_some_and(|timestamp_ms| timestamp_ms > newest_ms)
    }

    /// The jump pills: to the first unread message while it is above the view, and
    /// to the newest message once the user scrolled away from the bottom. While the timeline
    /// is focused on a jumped-to event, the newest message is "Jump to present" instead: it
    /// also returns the core timeline to the live end, which "Jump to latest" does not.
    /// `None` when no pill is due: nothing above, and the newest message is in view.
    pub(super) fn jump_pills<'a>(&'a self) -> Option<Element<'a, app::Message>> {
        let tokens = theme::active();
        let unread = self.unread_above_view();
        let latest = !self.focused && self.list.anchor() == Anchor::Free && !self.list.at_bottom();
        // At the live bottom of a focused timeline that already contains the live end, there
        // is nothing to return to; the core only needs to re-subscribe on the next message.
        let present = self.focused && !(self.list.at_bottom() && self.focused_at_live_end());
        if !unread && !present && !latest {
            return None;
        }
        let mut pills = Column::new()
            .spacing(tokens.space.x2)
            .align_x(iced::alignment::Horizontal::Center);
        if unread {
            pills = pills.push(button::secondary(
                &t!("w6-room-jump-unread"),
                Some(app::Message::Room(Message::JumpToUnread)),
            ));
        }
        if present {
            pills = pills.push(button::secondary(
                &t!("w11-jump-present"),
                Some(app::Message::Room(Message::JumpToPresent)),
            ));
        } else if latest {
            pills = pills.push(button::secondary(
                &t!("w6-room-jump-bottom"),
                Some(app::Message::Room(Message::JumpToBottom)),
            ));
        }
        Some(pills.into())
    }

    /// The typing line, when someone is typing.
    pub(super) fn typing_line<'a>(&self) -> Option<Element<'a, app::Message>> {
        let line = self.typing_line_text()?;
        let tokens = theme::active();
        Some(
            container(
                text(line)
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            )
            .padding([tokens.space.x1, tokens.space.x4])
            .width(Length::Fill)
            .into(),
        )
    }

    /// The typing line: none when the typing notifications are off, else the names masked by
    /// the streamer mode as they are now (the flag can change between two typing events).
    pub(super) fn typing_line_text(&self) -> Option<String> {
        if !self.prefs.show_typing_notifications {
            return None;
        }
        let names: Vec<String> = self
            .typing_names
            .iter()
            .map(|name| streamer::name(name).into_owned())
            .collect();
        typing_text(&names)
    }

    /// The name of `user` as the timeline shows it: the sender name of its latest event, or
    /// the user ID when the timeline has none.
    pub(super) fn display_name(&self, user: &UserId) -> String {
        self.list
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.kind {
                TimelineItemKind::Event(event) if &event.sender == user => {
                    event.sender_name.clone()
                }
                _ => None,
            })
            .unwrap_or_else(|| user.as_str().to_owned())
    }
}

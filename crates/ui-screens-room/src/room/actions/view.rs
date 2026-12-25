use super::*;

/// The hover action bar at its own size; `overhang` hangs it over the tile's top right corner.
/// `extra` is the extension entries of the options menu (see [`bar_button`]). `picker` is the
/// reaction picker, shown from the React button.
pub(super) fn bar_content<'a>(
    target: &Target,
    event: &EventItem,
    actions: &Actions,
    options_open: bool,
    extra: &[MenuItem],
    mut picker: Option<Element<'a, room::Message>>,
) -> Element<'a, room::Message> {
    let tokens = theme::active();
    let padding = tokens.space.x1;
    let radius = tokens.radius.md;
    let background = tokens.opaque_canvas();
    let text_color = tokens.colors.text_primary;
    let border_color = tokens.colors.border_disabled;
    let buttons: Vec<Element<'a, room::Message>> = actions
        .bar
        .iter()
        .map(|action| {
            // Only the React button has a picker: it is taken there, once.
            let picker = match action {
                BarAction::ReactMore => picker.take(),
                _ => None,
            };
            bar_button(
                target,
                event,
                *action,
                &actions.menu,
                options_open,
                extra,
                picker,
            )
        })
        .collect();
    container(row(buttons).spacing(tokens.space.x0_5))
        .padding(padding)
        .style(move |_| container::Style {
            background: Some(background.into()),
            text_color: Some(text_color),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// One button of the bar. `menu` is the entry list of the options menu, built only while
/// that menu is open; `extra` are the extension entries appended to it. `picker` is the
/// reaction picker, used by the React button only: it opens from that button while set.
pub(super) fn bar_button<'a>(
    target: &Target,
    event: &EventItem,
    action: BarAction,
    menu: &[MenuEntry],
    options_open: bool,
    extra: &[MenuItem],
    picker: Option<Element<'a, room::Message>>,
) -> Element<'a, room::Message> {
    match action {
        BarAction::React { emoji, label } => {
            let message = Message::React {
                target: target.clone(),
                reaction: emoji.to_owned(),
            };
            // The emoji font, in a square the size of the icons, so the quick reactions line up
            // with the icon buttons of the bar.
            let glyph = container(
                text(emoji)
                    .font(fonts::EMOJI)
                    .shaping(Shaping::Advanced)
                    .size(ICON_SIZE)
                    .line_height(LineHeight::Absolute(ICON_SIZE.into())),
            )
            .center_x(ICON_SIZE)
            .center_y(ICON_SIZE);
            let colour = theme::active().colors.icon_primary;
            tooltip::tooltip(
                accessible::labelled(
                    icon::trigger_around(glyph, colour, Some(wrap(message))),
                    &tr(label),
                ),
                &tr(label),
                Position::Top,
            )
        }
        BarAction::ReactMore => {
            // The picker opens as a popover beside this button: its trigger is the button, and
            // the press toggles the picker (a second press closes it).
            let label = t!("w11-actions-react");
            let trigger = accessible::labelled(
                icon::icon_trigger(
                    Icon::Reaction,
                    ICON_SIZE,
                    Some(wrap(Message::ReactMore(target.clone()))),
                ),
                &label,
            );
            let open = picker.is_some();
            let content = picker.unwrap_or_else(|| Space::new().into());
            tooltip::tooltip(
                menu::popover(
                    trigger,
                    content,
                    open,
                    crate::screens::room::Message::CloseReactionPicker,
                ),
                &label,
                Position::Top,
            )
        }
        BarAction::Reply => icon::icon_button_labelled_at(
            Icon::Reply,
            ICON_SIZE,
            Some(wrap(Message::Reply(target.clone()))),
            &t!("w6-actions-reply"),
            Position::Top,
        ),
        BarAction::ThreadReply => icon::icon_button_labelled_at(
            Icon::Threads,
            ICON_SIZE,
            Some(wrap(Message::ReplyInThread(target.clone()))),
            &t!("w6-action-thread"),
            Position::Top,
        ),
        BarAction::Edit => icon::icon_button_labelled_at(
            Icon::Edit,
            ICON_SIZE,
            Some(wrap(Message::Edit(target.clone()))),
            &t!("w6-actions-edit"),
            Position::Top,
        ),
        BarAction::Options => {
            let opened = target.clone();
            let items = if options_open {
                message_menu(with_extensions(
                    menu_items(target, menu, event),
                    extra.to_vec(),
                ))
            } else {
                Menu::new(Vec::new())
            };
            tooltip::tooltip(
                options_button(items, options_open, move |open| {
                    wrap(Message::Options {
                        target: opened.clone(),
                        open,
                    })
                }),
                &t!("w6-actions-options"),
                Position::Top,
            )
        }
        BarAction::Retry => button::secondary(
            &t!("w6-actions-retry"),
            Some(wrap(Message::Retry(target.clone()))),
        )
        .into(),
        BarAction::Cancel => button::tertiary(
            &t!("w6-actions-cancel"),
            Some(wrap(Message::Cancel(target.clone()))),
        )
        .into(),
    }
}

/// The options button: its menu opens anchored to the button. The trigger is an icon trigger
/// (the look of the icon buttons); it is enabled, so its press is the menu's toggle.
pub(super) fn options_button<'a>(
    items: Menu<room::Message>,
    open: bool,
    on_toggle: impl Fn(bool) -> room::Message + 'a,
) -> Element<'a, room::Message> {
    // The press is replaced by `menu_button`; it is set only for the enabled glyph colour.
    let trigger = icon::icon_trigger(Icon::OverflowHorizontal, ICON_SIZE, Some(on_toggle(!open)));
    menu::menu_button(trigger, items, open, true, on_toggle)
}

/// The menu of `entries` for `event`: the entries as items, in order.
pub(super) fn menu_items(
    target: &Target,
    entries: &[MenuEntry],
    event: &EventItem,
) -> Vec<MenuItem> {
    entries
        .iter()
        .filter_map(|entry| menu_item(target, *entry, event))
        .collect()
}

/// The entries the message menu extensions add for `target`. A local echo has none: the
/// registry is keyed by remote event.
pub(super) fn extension_items(
    ext: &Extensions,
    ctx: &ExtCtx<'_>,
    target: &Target,
    event: &EventItem,
) -> Vec<MenuItem> {
    let text = extras::mods::translate::text_of(event);
    match &target.key {
        EventKey::Remote(event) => ext
            .message_menu
            .menu_items(
                ctx,
                &MessageTarget {
                    room: target.room.clone(),
                    event: event.clone(),
                    text: text.map(|text| MessageText(text.to_owned())),
                },
            )
            .into_iter()
            .map(|item| item.map(room::Message::Ext))
            .collect(),
        EventKey::Local(_) => Vec::new(),
    }
}

/// The menu of a message: its entries, with the list allowed the window's height. The entries of
/// the extensions come last, so a list capped at `MAX_HEIGHT` would cut them off (Save message).
pub(super) fn message_menu(items: Vec<MenuItem>) -> Menu<room::Message> {
    Menu::new(items).fit_window()
}

/// The entries `own` of a menu, then `extra` after a separator when there are some.
pub(super) fn with_extensions(mut own: Vec<MenuItem>, extra: Vec<MenuItem>) -> Vec<MenuItem> {
    if !extra.is_empty() {
        own.push(Item::Separator);
        own.extend(extra);
    }
    own
}

/// One entry of the menu. `None` when the event does not carry the payload the entry copies
/// (not reachable for the entries `actions_for` gives).
pub(super) fn menu_item(
    target: &Target,
    entry: MenuEntry,
    event: &EventItem,
) -> Option<Item<room::Message>> {
    let item =
        |label: String, icon: Option<Icon>, message: Message, destructive: bool| Item::Action {
            label,
            icon,
            on_select: Some(wrap(message)),
            destructive,
        };
    Some(match entry {
        MenuEntry::Reply => item(
            t!("w6-actions-reply"),
            Some(Icon::Reply),
            Message::Reply(target.clone()),
            false,
        ),
        MenuEntry::ThreadReply => item(
            t!("w6-action-thread"),
            Some(Icon::Threads),
            Message::ReplyInThread(target.clone()),
            false,
        ),
        MenuEntry::Edit => item(
            t!("w6-actions-edit"),
            Some(Icon::Edit),
            Message::Edit(target.clone()),
            false,
        ),
        MenuEntry::CopyText => match &event.content {
            TimelineContent::Message(message) => item(
                t!("w6-actions-copy-text"),
                Some(Icon::Copy),
                Message::Copy(message.body.clone()),
                false,
            ),
            _ => return None,
        },
        MenuEntry::Quote => match &event.content {
            TimelineContent::Message(message) => item(
                t!("w11-actions-quote"),
                Some(Icon::Quote),
                Message::Quote(quote_text(&message.body)),
                false,
            ),
            _ => return None,
        },
        MenuEntry::CopyImage => match &event.content {
            TimelineContent::Message(message) => match &message.kind {
                MessageKind::Image(info) => item(
                    t!("w11-action-copy-image"),
                    Some(Icon::Copy),
                    Message::CopyImage(info.source.clone()),
                    false,
                ),
                _ => return None,
            },
            _ => return None,
        },
        MenuEntry::SaveImage => match &event.content {
            TimelineContent::Message(message) => match &message.kind {
                MessageKind::Image(info) => item(
                    t!("w11-action-save-image"),
                    Some(Icon::Download),
                    Message::SaveImage {
                        source: info.source.clone(),
                        name: message.body.clone(),
                    },
                    false,
                ),
                _ => return None,
            },
            _ => return None,
        },
        MenuEntry::CopyLink => match &event.key {
            EventKey::Remote(id) => item(
                t!("w6-actions-copy-link"),
                Some(Icon::Link),
                Message::Copy(event_link(&target.room, id)),
                false,
            ),
            EventKey::Local(_) => return None,
        },
        MenuEntry::Forward => item(
            t!("w11-action-forward"),
            Some(Icon::Share),
            Message::Forward(target.clone()),
            false,
        ),
        MenuEntry::Pin => item(
            t!("w11-action-pin"),
            Some(Icon::Pin),
            Message::Pin(target.clone()),
            false,
        ),
        MenuEntry::Unpin => item(
            t!("w11-action-unpin"),
            Some(Icon::Unpin),
            Message::Unpin(target.clone()),
            false,
        ),
        MenuEntry::ViewSource => item(
            t!("w11-action-view-source"),
            Some(Icon::Document),
            Message::ViewSource(target.clone()),
            false,
        ),
        MenuEntry::ViewEditHistory => item(
            t!("w11-action-edit-history"),
            None,
            Message::ViewEditHistory(target.clone()),
            false,
        ),
        MenuEntry::Report => item(
            t!("w11-action-report"),
            None,
            Message::Report {
                target: target.clone(),
                sender: event.sender.clone(),
            },
            false,
        ),
        MenuEntry::EditPoll => item(
            t!("w11-action-edit-poll"),
            Some(Icon::Edit),
            Message::EditPoll(target.clone()),
            false,
        ),
        MenuEntry::EndPoll => item(
            t!("w11-action-end-poll"),
            None,
            Message::EndPoll(target.clone()),
            false,
        ),
        MenuEntry::Remove => item(
            t!("w6-actions-remove"),
            Some(Icon::Delete),
            Message::AskRemove(target.clone()),
            true,
        ),
        MenuEntry::Retry => item(
            t!("w6-actions-retry"),
            None,
            Message::Retry(target.clone()),
            false,
        ),
        MenuEntry::Cancel => item(
            t!("w6-actions-cancel"),
            None,
            Message::Cancel(target.clone()),
            false,
        ),
        MenuEntry::Separator => return Some(Item::Separator),
    })
}

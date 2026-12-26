//! What the search filters draw under the field: the suggestions, the chips, the buttons that start
//! a filter, and the line about where a filtered search looks.

use std::sync::Arc;

use core_api::search::IndexState;
use iced::widget::{Column, Row as Line, button, column, container, row};
use iced::{Alignment, Border, Element, Length};

use super::Message;
use super::filters::{Chip, Filters, Menu, Problem, Row};
use super::syntax::{self, Kind};
use crate::display_prefs::DisplayPrefs;
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::fonts::text;
use crate::theme::{self, Tokens};
use crate::widgets::avatar::Avatar;
use crate::widgets::button::{Kind as Look, Size};
use crate::widgets::icon::{self, Icon};
use crate::widgets::menu::row_style;
use crate::widgets::time::local_zone;

/// Side of the cross of a chip, in logical pixels.
const CROSS: f32 = 14.0;
/// Side of the avatar of a suggestion, in logical pixels.
const AVATAR: f32 = 24.0;
/// Widest the suggestions get, in logical pixels.
const MENU_WIDTH: f32 = 420.0;

/// The suggestions, the chips and the buttons, in that order: the suggestions belong to the field.
pub fn view<'a>(filters: &'a Filters, prefs: DisplayPrefs) -> Element<'a, Message> {
    let tokens = theme::active();
    let mut lines = Column::new().spacing(tokens.space.x2);
    if let Some(menu) = filters.menu().filter(|menu| is_shown(menu)) {
        lines = lines.push(menu_view(menu, &tokens));
    }
    let wrapped = |line: Line<'a, Message>| {
        line.spacing(tokens.space.x2)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(tokens.space.x2)
    };
    if !filters.chips().is_empty() {
        let chips = filters
            .chips()
            .iter()
            .enumerate()
            .map(|(index, chip)| chip_view(index, chip, prefs, &tokens));
        lines = lines.push(wrapped(Line::with_children(chips)));
    }
    let add = text(t!("mod-search-filters-add"))
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary);
    let mut add = Line::new().push(add);
    for kind in Kind::ALL {
        let start = Some(Message::StartFilter(kind));
        let start =
            crate::widgets::button::sized(Look::Tertiary, &kind_label(kind), start, Size::Small);
        add = add.push(start.padding([0.0, tokens.space.x2]));
    }
    lines.push(wrapped(add)).into()
}

/// Suggestions without a row say something only when they are an answer.
fn is_shown(menu: &Menu) -> bool {
    !menu.rows.is_empty() || !menu.loading
}

/// The name of a filter, on its button.
fn kind_label(kind: Kind) -> String {
    match kind {
        Kind::From => t!("mod-search-filters-from"),
        Kind::In => t!("mod-search-filters-in"),
        Kind::Has => t!("mod-search-filters-has"),
        Kind::Before => t!("mod-search-filters-before"),
        Kind::After => t!("mod-search-filters-after"),
    }
}

/// What a chip says. Names are hidden in streamer mode.
pub fn chip_label(chip: &Chip, prefs: DisplayPrefs) -> String {
    let when = |when: &syntax::When| when.label(&local_zone(), super::results::clock(prefs));
    match chip {
        Chip::From { name, .. } => {
            t!(
                "mod-search-filters-chip-from",
                name = streamer::name(name).into_owned()
            )
        }
        Chip::In { name, .. } => {
            t!(
                "mod-search-filters-chip-in",
                name = streamer::name(name).into_owned()
            )
        }
        Chip::Has(kind) => t!(
            "mod-search-filters-chip-has",
            kind = syntax::has_label(*kind)
        ),
        Chip::Before(at) => t!("mod-search-filters-chip-before", date = when(at)),
        Chip::After(at) => t!("mod-search-filters-chip-after", date = when(at)),
    }
}

/// A chip: a button that takes the filter away.
fn chip_view<'a>(
    index: usize,
    chip: &Chip,
    prefs: DisplayPrefs,
    tokens: &Arc<Tokens>,
) -> Element<'a, Message> {
    let label = chip_label(chip, prefs);
    let content = row![
        text(label.clone()).size(tokens.font.size_body_sm),
        icon::icon(Icon::Close, CROSS, tokens.colors.icon_primary),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    let chip = crate::widgets::button::sized_content(
        Look::Secondary,
        content,
        Some(Message::RemoveFilter(index)),
        Size::Small,
    )
    .padding([0.0, tokens.space.x2]);
    crate::widgets::button::labelled(chip, &t!("mod-search-filters-remove", filter = label))
}

/// The suggestions, or why there are none.
fn menu_view<'a>(menu: &'a Menu, tokens: &Arc<Tokens>) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let note = |line: String| {
        container(
            text(line)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        )
        .padding([tokens.space.x1, tokens.space.x2])
    };
    let mut lines = Column::new();
    if menu.asked {
        lines = lines.push(note(match menu.kind {
            Kind::In => t!("mod-search-filters-which-room"),
            _ => t!("mod-search-filters-which-person"),
        }));
    }
    for (index, row) in menu.rows.iter().enumerate() {
        lines = lines.push(row_view(index, row, index == menu.selected, tokens));
    }
    if menu.more {
        lines = lines.push(note(t!("mod-search-filters-more")));
    }
    let date = matches!(menu.kind, Kind::Before | Kind::After);
    if date {
        lines = lines.push(note(t!("mod-search-filters-date-help")));
    } else if menu.rows.is_empty() {
        lines = lines.push(note(t!("mod-search-filters-no-match")));
    }
    let (background, border) = (tokens.opaque_canvas(), colors.border_interactive_secondary);
    let (ink, radius) = (colors.text_primary, tokens.radius.md);
    container(lines)
        .padding(tokens.space.x1)
        .max_width(MENU_WIDTH)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(background.into()),
            text_color: Some(ink),
            border: Border {
                color: border,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// One suggestion: a click picks it; the one Enter picks is filled.
fn row_view<'a>(
    index: usize,
    row: &'a Row,
    selected: bool,
    tokens: &Arc<Tokens>,
) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let mut line = Line::new()
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    let named = match &row.chip {
        Chip::From { id, name } => Some(Avatar::new(id.as_str(), Some(name))),
        Chip::In { id, name } => Some(Avatar::new(id.as_str(), Some(name)).square()),
        _ => None,
    };
    let hides = named.is_some();
    if let Some(avatar) = named {
        line = line.push(avatar.size(AVATAR).view());
    }
    let shown = |name: &str| {
        if hides {
            streamer::name(name).into_owned()
        } else {
            name.to_owned()
        }
    };
    let mut names = column![text(shown(&row.label)).size(tokens.font.size_body_md)];
    if let Some(detail) = &row.detail {
        names = names.push(
            text(shown(detail))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    let fill = colors.bg_accent_selected;
    let style_tokens = Arc::clone(tokens);
    button(line.push(names))
        .on_press(Message::PickFilter(index))
        .width(Length::Fill)
        .padding([tokens.space.x1, tokens.space.x2])
        .style(move |_, status| {
            let mut style = row_style(&style_tokens, status, false);
            if selected {
                style.background = Some(fill.into());
            }
            style
        })
        .into()
}

/// What `problem` tells the user.
pub fn problem_text(problem: &Problem) -> String {
    let shown = |name: &str| streamer::name(name).into_owned();
    match problem {
        Problem::NoValue(kind) => t!("mod-search-filters-no-value", filter = kind.typed()),
        Problem::Date(value) => t!("mod-search-filters-bad-date", value = value.as_str()),
        Problem::Has(value) => t!("mod-search-filters-bad-has", value = value.as_str()),
        Problem::Person { name, here: true } => {
            t!("mod-search-filters-unknown-person-here", name = shown(name))
        }
        Problem::Person { name, here: false } => {
            t!("mod-search-filters-unknown-person", name = shown(name))
        }
        Problem::Room(name) => t!("mod-search-filters-unknown-room", name = shown(name)),
        Problem::NoOpenRoom => t!("mod-search-filters-no-open-room"),
        Problem::EmptyRange => t!("mod-search-filters-empty-range"),
        Problem::Lookup => t!("mod-search-filters-lookup-failed"),
    }
}

/// Where a filtered search looks: this device's index, how far back it goes in the one room
/// searched (`oldest`, a day), and whether it is still filling.
pub fn coverage(oldest: Option<String>, index: Option<IndexState>) -> String {
    let mut line = match oldest {
        Some(day) => t!("mod-search-filters-covers-since", date = day),
        None => t!("mod-search-filters-covers"),
    };
    if let Some(IndexState::Crawling {
        rooms_done,
        rooms_total,
    }) = index
    {
        line.push(' ');
        line.push_str(&t!(
            "mod-search-filters-still-indexing",
            done = rooms_done.to_string(),
            total = rooms_total.to_string()
        ));
    }
    line
}

//! View of the emoji picker (W5.9): the search field, the tab strip, the grid and the footer,
//! in a panel of [`WIDTH`] by [`HEIGHT`] px. Colours, spacing and radii come from the active
//! tokens.
//!
//! - Tabs: "Frequently used" (icon) and one per group (a glyph that stands for it). The tab
//!   of the group shown is filled; a tab is hidden in the search (the hits replace the grid).
//! - Grid: [`virtual_list`] rows of [`COLUMNS`] cells. A cell is a button, and the pointer over
//!   it sets the footer. An empty grid says why: "No results" for a query, a hint for an empty
//!   tab.
//! - Footer: the shortcode of the emoji under the pointer (or a hint), and the six skin tone
//!   swatches. A swatch is a hand in that tone, with its name as a tooltip.
//! - The strings, the swatches and the footer are read from [`State`], made when it changes:
//!   nothing is looked up or translated per frame.
//! - Keyboard and assistive technology: the search field has the focus and Escape closes the
//!   panel. The tabs, the cells and the tone swatches are pointer only: buttons take no keyboard
//!   focus in iced 0.14 (D24), so keyboard and screen reader access waits for W5.13.

use std::collections::HashMap;
use std::sync::Arc;

use crate::theme::fonts::text;
use iced::widget::button::{self, Status};
use iced::widget::image::Handle;
use iced::widget::text::{Shaping, Wrapping};
use iced::widget::{
    button as button_widget, column, container, image, mouse_area, row, scrollable,
};
use iced::{Alignment, Background, Border, Element, Length, alignment};
use lattice_core::api::timeline::Emoticon;

use super::{Category, Cell, Entry, Group, Line, Message, State, Swatch, data};
use crate::theme::{self, Tokens, fonts};
use crate::widgets::icon::{Icon, icon};
use crate::widgets::text_field::text_field;
use crate::widgets::tooltip::{Position, tooltip};
use crate::widgets::virtual_list;

/// Width of the panel (px).
pub const WIDTH: f32 = 352.0;

/// Height of the panel (px).
pub const HEIGHT: f32 = 400.0;

/// Side of a grid cell (px).
const CELL: f32 = 40.0;

/// Size of the emoji drawn in a cell (px).
const CELL_GLYPH: f32 = 24.0;

/// Side of a tab (px).
const TAB: f32 = 32.0;

/// Size of the emoji drawn in a group tab (px).
const TAB_GLYPH: f32 = 18.0;

/// Size of the icon of the recent tab (px).
const TAB_ICON: f32 = 16.0;

/// Side of a skin tone swatch (px).
const SWATCH: f32 = 28.0;

/// Size of the hand drawn in a swatch (px).
const SWATCH_GLYPH: f32 = 18.0;

/// Size of the emoji shown in the footer for the one under the pointer (px).
const FOOTER_GLYPH: f32 = 18.0;

/// Size of the shortcode drawn in a custom cell whose image is not loaded (px).
const CELL_NAME: f32 = 9.0;

/// The panel: the search, the tabs, the grid and the footer, at [`WIDTH`] by [`HEIGHT`].
pub fn view<'a>(state: &'a State, images: &dyn Fn(&str) -> Option<Handle>) -> Element<'a, Message> {
    let tokens = theme::active();
    let spacing = tokens.space.x2;
    let handles = handles(state, images);
    let body = column![
        search(state),
        tabs(state, &tokens, &handles),
        container(grid(state, &tokens, handles))
            .width(Length::Fill)
            .height(Length::Fill),
        footer(state, &tokens),
    ]
    .spacing(spacing)
    .padding(spacing)
    .width(Length::Fixed(WIDTH))
    .height(Length::Fixed(HEIGHT));
    container(body)
        .width(Length::Fixed(WIDTH))
        .height(Length::Fixed(HEIGHT))
        .style(move |_| panel_style(&tokens))
        .into()
}

/// The images the view draws, looked up once and owned by the view, so the elements do not
/// keep the owner's cache borrowed: the pack avatars, and the custom emoji of the rows in view.
fn handles(state: &State, images: &dyn Fn(&str) -> Option<Handle>) -> HashMap<String, Handle> {
    let mut mxcs: Vec<&str> = state
        .packs()
        .iter()
        .filter_map(|pack| pack.avatar.as_ref())
        .map(|mxc| mxc.as_str())
        .collect();
    let items = state.list().items();
    for line in &items[state.list().visible_range()] {
        for entry in line {
            if let Entry::Custom(emoticon) = entry {
                mxcs.push(emoticon.mxc.as_str());
            }
        }
    }
    mxcs.into_iter()
        .filter_map(|mxc| images(mxc).map(|handle| (mxc.to_owned(), handle)))
        .collect()
}

/// The search field, focused by the app when the picker opens (see [`State::focus`]).
fn search(state: &State) -> Element<'_, Message> {
    text_field(
        None,
        state.query(),
        state.labels.search.as_str(),
        Message::Search,
    )
    .id(state.field_id())
    .on_submit(Message::Submit)
    .width(Length::Fill)
    .into()
}

/// The tabs: "Frequently used", one per image pack, then one per group. The strip scrolls
/// sideways when the packs make it too long.
fn tabs<'a>(
    state: &'a State,
    tokens: &Arc<Tokens>,
    handles: &HashMap<String, Handle>,
) -> Element<'a, Message> {
    let recent = tab(
        state,
        tokens,
        Category::Recent,
        state.labels.recent_tab.as_str(),
        None,
    );
    let packs = state.packs().iter().enumerate().map(|(index, pack)| {
        let avatar = pack
            .avatar
            .as_ref()
            .and_then(|mxc| handles.get(mxc.as_str()))
            .cloned();
        tab(
            state,
            tokens,
            Category::Pack(index),
            pack.name.as_str(),
            avatar,
        )
    });
    let groups = Group::ALL
        .into_iter()
        .zip(state.labels.groups.iter())
        .map(|(group, label)| tab(state, tokens, Category::Group(group), label.as_str(), None));
    let categories: Vec<Element<'a, Message>> =
        std::iter::once(recent).chain(packs).chain(groups).collect();
    let strip = row(categories).width(Length::Fill);
    if state.packs().is_empty() {
        strip.into()
    } else {
        scrollable(strip).horizontal().width(Length::Fill).into()
    }
}

/// One tab, named `label`. The tab of the shown group is filled; none is while searching. A
/// pack tab shows its `avatar` when it is loaded, else the first letter of its name.
fn tab<'a>(
    state: &'a State,
    tokens: &Arc<Tokens>,
    category: Category,
    label: &'a str,
    avatar: Option<Handle>,
) -> Element<'a, Message> {
    let selected = state.category() == category && data::is_blank(state.query());
    let content: Element<'a, Message> = match category {
        Category::Recent => {
            let ink = if selected {
                tokens.colors.icon_primary
            } else {
                tokens.colors.icon_secondary
            };
            icon(Icon::History, TAB_ICON, ink)
        }
        Category::Group(group) => text(tab_glyph(group))
            .font(fonts::EMOJI)
            .size(TAB_GLYPH)
            .shaping(Shaping::Advanced)
            .into(),
        Category::Pack(_) => match avatar {
            Some(handle) => image(handle).width(TAB_GLYPH).height(TAB_GLYPH).into(),
            None => text(initial(label)).size(TAB_GLYPH).into(),
        },
    };
    let body = container(content)
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    let style_tokens = Arc::clone(tokens);
    let button = button_widget(body)
        .width(TAB)
        .height(TAB)
        .padding(0)
        .on_press(Message::Select(category))
        .style(move |_, status| tab_style(&style_tokens, selected, is_hovered(status)));
    tooltip(button, label, Position::Top)
}

/// The first letter of a pack name, upper case: the pack tab's text when it has no avatar.
fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// The emoji that stands for a group on its tab.
fn tab_glyph(group: Group) -> &'static str {
    match group {
        Group::SmileysEmotion => "\u{1F600}",
        Group::PeopleBody => "\u{1F9D1}",
        Group::AnimalsNature => "\u{1F43B}",
        Group::FoodDrink => "\u{1F354}",
        Group::TravelPlaces => "\u{2708}\u{FE0F}",
        Group::Activities => "\u{26BD}",
        Group::Objects => "\u{1F4A1}",
        Group::Symbols => "\u{1F523}",
        Group::Flags => "\u{1F3C1}",
    }
}

/// The grid: the virtual list of rows, or the reason it is empty.
fn grid<'a>(
    state: &'a State,
    tokens: &Arc<Tokens>,
    handles: HashMap<String, Handle>,
) -> Element<'a, Message> {
    if state.list().items().is_empty() {
        let hint = if data::is_blank(state.query()) {
            state.labels.recent_empty.as_str()
        } else {
            state.labels.no_results.as_str()
        };
        let ink = tokens.colors.text_secondary;
        return container(
            text(hint)
                .size(tokens.font.size_body_sm)
                .color(ink)
                .align_x(alignment::Horizontal::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into();
    }
    let row_tokens = Arc::clone(tokens);
    virtual_list::virtual_list(
        state.list(),
        move |line: &'a Line| line_row(line, &row_tokens, &handles),
        Message::List,
    )
}

/// One row of the grid: its cells, side by side.
fn line_row<'a>(
    line: &'a Line,
    tokens: &Arc<Tokens>,
    handles: &HashMap<String, Handle>,
) -> Element<'a, Message> {
    let cells: Vec<Element<'a, Message>> = line
        .iter()
        .map(|entry| entry_button(entry, tokens, handles))
        .collect();
    row(cells).width(Length::Fill).into()
}

/// One entry of the grid, as its cell.
fn entry_button<'a>(
    entry: &'a Entry,
    tokens: &Arc<Tokens>,
    handles: &HashMap<String, Handle>,
) -> Element<'a, Message> {
    match entry {
        Entry::Standard(cell) => cell_button(*cell, tokens),
        Entry::Custom(emoticon) => custom_cell_button(emoticon, tokens, handles),
    }
}

/// One custom cell: the emoji's image when it is loaded, else its `:shortcode:`. The pointer
/// over it names it in the footer.
fn custom_cell_button<'a>(
    emoticon: &Emoticon,
    tokens: &Arc<Tokens>,
    handles: &HashMap<String, Handle>,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = match handles.get(emoticon.mxc.as_str()) {
        Some(handle) => image(handle.clone())
            .width(CELL_GLYPH)
            .height(CELL_GLYPH)
            .into(),
        None => text(format!(":{}:", emoticon.shortcode))
            .size(CELL_NAME)
            .wrapping(Wrapping::Glyph)
            .align_x(alignment::Horizontal::Center)
            .width(Length::Fill)
            .into(),
    };
    let style_tokens = Arc::clone(tokens);
    let body = button_widget(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(CELL)
    .height(CELL)
    .padding(0)
    .on_press(Message::PickCustom(emoticon.clone()))
    .style(move |_, status| cell_style(&style_tokens, is_hovered(status)));
    mouse_area(body)
        .on_enter(Message::HoverCustom(emoticon.shortcode.clone()))
        .on_exit(Message::Hover(None))
        .into()
}

/// One cell: the emoji as a button. The pointer over it names it in the footer.
fn cell_button<'a>(cell: Cell, tokens: &Arc<Tokens>) -> Element<'a, Message> {
    let glyph = text(cell.glyph)
        .font(fonts::EMOJI)
        .size(CELL_GLYPH)
        .shaping(Shaping::Advanced);
    let style_tokens = Arc::clone(tokens);
    let body = button_widget(
        container(glyph)
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(CELL)
    .height(CELL)
    .padding(0)
    .on_press(Message::Pick(cell))
    .style(move |_, status| cell_style(&style_tokens, is_hovered(status)));
    mouse_area(body)
        .on_enter(Message::Hover(Some(cell.emoji)))
        .on_exit(Message::Hover(None))
        .into()
}

/// The footer: the emoji under the pointer and its shortcode (or a hint), then the tones.
fn footer<'a>(state: &'a State, tokens: &Arc<Tokens>) -> Element<'a, Message> {
    let ink = tokens.colors.text_secondary;
    let name = row![
        text(state.footer.glyph)
            .font(fonts::EMOJI)
            .size(FOOTER_GLYPH)
            .shaping(Shaping::Advanced),
        text(state.footer.label.as_str())
            .size(tokens.font.size_body_sm)
            .color(ink)
            .width(Length::Fill),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center)
    .width(Length::Fill);
    let swatches: Vec<Element<'a, Message>> = state
        .labels
        .swatches
        .iter()
        .map(|swatch| swatch_button(tokens, swatch, state.tone() == swatch.tone))
        .collect();
    row![name, row(swatches).spacing(tokens.space.x0_5)]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center)
        .into()
}

/// One skin tone swatch: a hand in the tone (0 is the default), filled when chosen.
fn swatch_button<'a>(
    tokens: &Arc<Tokens>,
    swatch: &'a Swatch,
    selected: bool,
) -> Element<'a, Message> {
    let body = container(
        text(swatch.glyph)
            .font(fonts::EMOJI)
            .size(SWATCH_GLYPH)
            .shaping(Shaping::Advanced),
    )
    .center_x(Length::Fill)
    .center_y(Length::Fill);
    let style_tokens = Arc::clone(tokens);
    let button = button_widget(body)
        .width(SWATCH)
        .height(SWATCH)
        .padding(0)
        .on_press(Message::Tone(swatch.tone))
        .style(move |_, status| swatch_style(&style_tokens, selected, is_hovered(status)));
    tooltip(button, swatch.label.as_str(), Position::Top)
}

/// Whether the pointer is over the button.
fn is_hovered(status: Status) -> bool {
    matches!(status, Status::Hovered | Status::Pressed)
}

/// The panel: the canvas fill, a 1 px outline, small rounded corners (as the menus).
fn panel_style(tokens: &Tokens) -> iced::widget::container::Style {
    let c = &tokens.colors;
    iced::widget::container::Style {
        background: Some(Background::Color(c.bg_canvas_default)),
        border: Border {
            color: c.border_interactive_secondary,
            width: 1.0,
            radius: tokens.radius.md.into(),
        },
        ..iced::widget::container::Style::default()
    }
}

/// A tab: filled when chosen, tinted under the pointer.
fn tab_style(tokens: &Tokens, selected: bool, hovered: bool) -> button::Style {
    let c = &tokens.colors;
    let background = if selected {
        Some(c.bg_subtle_secondary)
    } else if hovered {
        Some(c.bg_action_tertiary_hovered)
    } else {
        None
    };
    button::Style {
        background: background.map(Background::Color),
        text_color: c.text_primary,
        border: Border {
            radius: tokens.radius.md.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

/// A grid cell: tinted under the pointer.
fn cell_style(tokens: &Tokens, hovered: bool) -> button::Style {
    let c = &tokens.colors;
    button::Style {
        background: hovered.then_some(Background::Color(c.bg_action_tertiary_hovered)),
        text_color: c.text_primary,
        border: Border {
            radius: tokens.radius.md.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

/// A skin tone swatch: filled when chosen, tinted under the pointer.
fn swatch_style(tokens: &Tokens, selected: bool, hovered: bool) -> button::Style {
    let c = &tokens.colors;
    let background = if selected {
        Some(c.bg_subtle_secondary)
    } else if hovered {
        Some(c.bg_action_tertiary_hovered)
    } else {
        None
    };
    button::Style {
        background: background.map(Background::Color),
        text_color: c.text_primary,
        border: Border {
            radius: tokens.radius.full.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::timeline::ImagePack;

    #[test]
    fn the_chosen_tab_is_filled_and_the_others_are_not() {
        let tokens = Tokens::default();
        let chosen = tab_style(&tokens, true, false);
        let other = tab_style(&tokens, false, false);
        assert_eq!(
            chosen.background,
            Some(Background::Color(tokens.colors.bg_subtle_secondary))
        );
        assert_eq!(other.background, None);
    }

    #[test]
    fn only_the_custom_emoji_in_view_are_looked_up() {
        let mut state = State::new(&[]);
        let codes: Vec<String> = (0..200).map(|n| format!("e{n}")).collect();
        let emoticons = codes
            .iter()
            .map(|code| Emoticon {
                shortcode: code.clone(),
                mxc: lattice_core::api::MxcUri::from(format!("mxc://h/{code}")),
                body: None,
            })
            .collect();
        state.set_packs(vec![ImagePack {
            id: "room/x".to_owned(),
            name: "X".to_owned(),
            avatar: None,
            emoticons,
        }]);
        let _ = state.update(Message::Select(Category::Pack(0)));
        let asked = std::cell::RefCell::new(Vec::new());
        let lookup = |mxc: &str| -> Option<Handle> {
            asked.borrow_mut().push(mxc.to_owned());
            None
        };
        let found = handles(&state, &lookup);
        assert!(found.is_empty());
        let asked = asked.into_inner();
        assert!(!asked.is_empty());
        assert!(asked.len() < codes.len(), "only the rows in view");
    }

    #[test]
    fn a_hovered_cell_is_tinted() {
        let tokens = Tokens::default();
        assert!(cell_style(&tokens, true).background.is_some());
        assert!(cell_style(&tokens, false).background.is_none());
    }

    #[test]
    fn the_grid_and_the_tabs_fit_the_panel() {
        let padding = Tokens::default().space.x2;
        let inner = WIDTH - 2.0 * padding;
        assert!(super::super::COLUMNS as f32 * CELL <= inner);
        let tabs = 1 + Group::ALL.len();
        assert!(tabs as f32 * TAB <= inner);
    }
}

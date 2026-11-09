//! Gallery page of the display widgets (W5.3a): icons, icon buttons, separators, spinners and
//! badges. Fixtures `light` (a short row of icons), `all_states` (the whole icon set) and
//! `long` (a long separator label, huge counts, twenty icon buttons that wrap). The same
//! fixture serves both themes (`--dark`). An enabled icon button logs its press.

use iced::widget::{column, row, text};
use iced::{Alignment, Color, Element, Length};
use ui::theme;
use ui::widgets::badge::{self, Kind};
use ui::widgets::icon::{self, Icon};
use ui::widgets::separator;
use ui::widgets::spinner;

use crate::fixtures::widgets::display_basics::{
    ALL_STATES, BADGE_KINDS, Button, LIGHT, LONG, SPINNER_PHASES, Shape, shape,
};
use crate::registry::{Page, PageMsg, PageView};

/// Icons per row of the icon grid.
const ICONS_PER_ROW: usize = 8;

/// Size of the icons in the grid, and of the icon buttons, in logical pixels.
const ICON_SIZE: f32 = 24.0;

/// Size of a spinner, in logical pixels.
const SPINNER_SIZE: f32 = 24.0;

/// The page, with fixtures `light` (default), `all_states` and `long`.
pub fn page() -> Page {
    Page {
        name: "display_basics",
        fixtures: &[LIGHT, ALL_STATES, LONG],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(DisplayPage {
        shape: shape(fixture),
        log: Vec::new(),
    })
}

/// The messages of the page: an enabled icon button was pressed.
#[derive(Debug, Clone)]
enum Msg {
    Pressed(Icon),
}

/// The page: the widgets, in a column of sections.
struct DisplayPage {
    shape: Shape,
    /// Log lines not taken yet.
    log: Vec<String>,
}

impl PageView for DisplayPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let colour = theme::active().colors.icon_primary;
        // The icon set comes last: it is the longest section, and the widget tree dump stops
        // after its first lines, so the other widgets stay visible in every fixture.
        let sections: Vec<Element<'_, PageMsg>> = vec![
            section("Badges", badges(self.shape.badge_counts)),
            section("Separators", separators(self.shape.rule_label)),
            section("Spinners", spinners()),
            section("Icon buttons", icon_buttons(self.shape.buttons)),
            section("Icons", icon_grid(self.shape.icons, colour)),
        ];
        column(sections).spacing(24).padding(16).into()
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(Msg::Pressed(icon)) = msg.downcast::<Msg>() {
            self.log.push(format!("pressed: {}", icon.name()));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// A caption over the content of a section.
fn section<'a>(caption: &'a str, content: Element<'a, PageMsg>) -> Element<'a, PageMsg> {
    column![text(caption), content].spacing(8).into()
}

/// Each kind: its counts in a row, then its dot.
fn badges<'a>(counts: &'static [u32]) -> Element<'a, PageMsg> {
    let lines: Vec<Element<'a, PageMsg>> = BADGE_KINDS
        .iter()
        .map(|&kind| badge_line(counts, kind))
        .collect();
    column(lines).spacing(8).into()
}

/// One kind: its counts, then a dot, with the kind's name in front.
fn badge_line<'a>(counts: &'static [u32], kind: Kind) -> Element<'a, PageMsg> {
    row![
        text(format!("{kind:?}")).size(12),
        row(counts.iter().map(|&count| badge::badge(count, kind))).spacing(8),
        badge::dot(kind),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .into()
}

/// A horizontal rule, a labelled rule, and a vertical rule between two words.
fn separators<'a>(label: &'static str) -> Element<'a, PageMsg> {
    column![
        text("above"),
        separator::horizontal(),
        text("below"),
        separator::with_label(label),
        row![text("left"), separator::vertical(), text("right")]
            .height(Length::Fixed(24.0))
            .spacing(8),
    ]
    .spacing(8)
    .into()
}

/// The spinner at each fixture phase, with its label under it.
fn spinners<'a>() -> Element<'a, PageMsg> {
    row(SPINNER_PHASES.iter().map(|&phase| {
        column![
            spinner::spinner(SPINNER_SIZE, phase),
            text(ui::t!("w5-spinner-label")).size(12),
        ]
        .align_x(Alignment::Center)
        .into()
    }))
    .spacing(16)
    .align_y(Alignment::Center)
    .into()
}

/// The icon buttons, wrapping onto as many rows as the width needs. Each has its icon name
/// and its state under it. The last one has an accessible label (D27), shown by `ui-dump`
/// and as its tooltip.
fn icon_buttons<'a>(buttons: &'static [Button]) -> Element<'a, PageMsg> {
    let labelled = icon::icon_button_labelled(
        Icon::OverflowHorizontal,
        ICON_SIZE,
        Some(PageMsg::new(Msg::Pressed(Icon::OverflowHorizontal))),
        "Options",
    );
    let cells = buttons
        .iter()
        .map(|&button| icon_button_cell(button))
        .chain(std::iter::once(labelled));
    row(cells).spacing(16).wrap().vertical_spacing(16).into()
}

/// One icon button with its name and its state under it.
fn icon_button_cell<'a>(button: Button) -> Element<'a, PageMsg> {
    let on_press = button
        .enabled
        .then(|| PageMsg::new(Msg::Pressed(button.icon)));
    let state = if button.enabled {
        "enabled"
    } else {
        "disabled"
    };
    column![
        icon::icon_button_labelled(button.icon, ICON_SIZE, on_press, button.icon.name()),
        text(button.icon.name()).size(12),
        text(state).size(12),
    ]
    .align_x(Alignment::Center)
    .into()
}

/// The icons, eight to a row, each with its name under it.
fn icon_grid<'a>(list: &'static [Icon], colour: Color) -> Element<'a, PageMsg> {
    let rows: Vec<Element<'a, PageMsg>> = list
        .chunks(ICONS_PER_ROW)
        .map(|chunk| {
            row(chunk.iter().map(|&icon| icon_cell(icon, colour)))
                .spacing(8)
                .into()
        })
        .collect();
    column(rows).spacing(8).into()
}

/// One icon with its name under it.
fn icon_cell<'a>(icon_kind: Icon, colour: Color) -> Element<'a, PageMsg> {
    column![
        icon::icon(icon_kind, ICON_SIZE, colour),
        text(icon_kind.name()).size(12),
    ]
    .align_x(Alignment::Center)
    .width(Length::Fixed(96.0))
    .into()
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use super::*;
    use crate::harness::{self, ACTIVE_TOKENS, transcript};
    use ui::theme::{Tokens, set_active};

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn all_states_shows_badge_texts_and_separator_label() {
        let out = dump(ALL_STATES);
        for wanted in [
            "text \"99\" [",
            "text \"999+\" [",
            "text \"Loading\" [",
            "text \"Today\" [",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn all_states_lists_the_whole_icon_set() {
        assert_eq!(shape(ALL_STATES).icons.len(), Icon::ALL.len());
        assert!(shape(ALL_STATES).icons.contains(&Icon::Mention));
        let out = dump(ALL_STATES);
        assert!(out.contains("text \"chat\" ["), "{out}");
    }

    #[test]
    fn light_lists_the_short_row_of_icons() {
        let list = shape(LIGHT).icons;
        assert_eq!(list.len(), 8);
        assert!(list.contains(&Icon::Chat));
        assert!(!list.contains(&Icon::Mention));
        let out = dump(LIGHT);
        assert!(out.contains("text \"chat\" ["), "{out}");
    }

    #[test]
    fn long_has_twenty_buttons_a_long_label_and_huge_counts() {
        let long = shape(LONG);
        assert_eq!(long.buttons.len(), 20);
        assert!(long.rule_label.len() > 200);
        assert!(long.badge_counts.contains(&u32::MAX));
        let out = dump(LONG);
        assert!(out.contains("text \"Badges\" ["), "{out}");
        assert!(out.contains("text \"999+\" ["), "{out}");
    }

    #[test]
    fn enabled_icon_button_press_is_logged_and_disabled_one_is_not() {
        let mut page = build(LIGHT);
        page.update(&PageMsg::new(Msg::Pressed(Icon::Edit)));
        assert_eq!(page.take_log(), vec!["pressed: edit".to_owned()]);
        assert!(page.take_log().is_empty());
        let disabled = shape(LIGHT).buttons.iter().find(|button| !button.enabled);
        assert_eq!(disabled.map(|button| button.icon), Some(Icon::Close));
    }

    #[test]
    fn dark_theme_changes_shot_pixels() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        let page = build(ALL_STATES);
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        // The top-left pixel is the canvas, painted from the active tokens.
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
}

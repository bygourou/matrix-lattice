//! The Room list settings page (W10.5b1): one switch per room list section, shown above the
//! room list when on. Shown only while the RoomListSections feature is on. The switches are
//! disabled until the core has answered the first read. Colours and sizes come from the active
//! tokens.

use crate::theme::fonts::text;
use iced::widget::column;
use iced::{Element, Length};
use lattice_core::api::extras::RoomListSection;

use super::{Message, State};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::accessible::labelled;
use crate::widgets::scroll;
use crate::widgets::toggle::toggle;

/// Renders the page: the intro, the loading or failure line, then one switch per section.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-room-list-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if state.hidden_sections.is_none() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if state.sections_error {
        lines.push(
            text(t!("w10-room-list-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    lines.extend(
        RoomListSection::ALL
            .into_iter()
            .map(|section| section_switch(state, section)),
    );
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One section: its switch, on while the chip is shown. The switch is named by the section, so
/// the accessible label is the same as the visible one.
fn section_switch<'a>(state: &State, section: RoomListSection) -> Element<'a, Message> {
    let loaded = state.hidden_sections.is_some();
    let on_toggle = loaded.then_some(move |visible: bool| Message::ToggleSection(section, visible));
    let label = section_label(section);
    let switch = toggle(label.as_str(), state.is_section_visible(section), on_toggle);
    labelled(switch, &label)
}

/// The name of a section, as shown on its switch.
fn section_label(section: RoomListSection) -> String {
    match section {
        RoomListSection::Unreads => t!("w10-section-unreads"),
        RoomListSection::People => t!("w10-section-people"),
        RoomListSection::Rooms => t!("w10-section-rooms"),
        RoomListSection::Mentions => t!("w10-section-mentions"),
        RoomListSection::Invites => t!("w10-section-invites"),
        RoomListSection::Latest => t!("w10-section-latest"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_has_a_label() {
        for section in RoomListSection::ALL {
            let label = section_label(section);
            assert!(!label.is_empty(), "{section:?}: empty label");
            assert!(
                !label.starts_with("w10-"),
                "{section:?}: untranslated {label}"
            );
        }
    }
}

//! User settings tab "Keyboard" (6.12a): the shortcuts of the app, as a two-column list grouped by
//! category. The rows come from the keymap (`keymap::defaults`): only the supported bindings are
//! listed. Pure view, no state.

use crate::theme::fonts::text;
use iced::widget::{column, row};
use iced::{Color, Element, Length};

use super::heading;
use crate::keymap::{self, Category};
use crate::t;
use crate::theme::{self, Tokens};

/// A group of the list: its title, then its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rows: Vec<Row>,
}

/// One shortcut of the list: the action, then its keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub action: String,
    /// What must be on for it to work, under the action.
    pub note: Option<String>,
    pub keys: String,
}

/// The groups of the list, in the order of the categories. A category with no supported
/// shortcut has no group.
pub fn sections() -> Vec<Group> {
    Category::ALL
        .into_iter()
        .filter_map(|category| {
            let rows: Vec<Row> = keymap::defaults()
                .iter()
                .filter(|binding| binding.supported && binding.action.category() == category)
                .map(|binding| Row {
                    action: keymap::label(binding.action),
                    note: keymap::note(binding.action),
                    keys: keymap::combo_text(binding.keys),
                })
                .collect();
            (!rows.is_empty()).then(|| Group {
                title: keymap::category_label(category),
                rows,
            })
        })
        .collect()
}

/// Renders the list of the shortcuts: a header, then each group with its rows.
pub fn view<'a, M: 'a>() -> Element<'a, M> {
    let tokens = theme::active();
    let mut items: Vec<Element<'a, M>> = vec![
        heading(&tokens, t!("w6-user-settings-keyboard-title")),
        entry(
            &tokens,
            t!("w6-user-settings-keyboard-action"),
            None,
            t!("w6-user-settings-keyboard-keys"),
            tokens.colors.text_secondary,
        ),
    ];
    for group in sections() {
        items.push(heading(&tokens, group.title));
        for shortcut in group.rows {
            items.push(entry(
                &tokens,
                shortcut.action,
                shortcut.note,
                shortcut.keys,
                tokens.colors.text_primary,
            ));
        }
    }
    column(items).spacing(tokens.space.x3).into()
}

/// One row of the list: the action on the left (wider), with its note under it, the keys on the
/// right.
fn entry<'a, M: 'a>(
    tokens: &Tokens,
    action: String,
    note: Option<String>,
    keys: String,
    color: Color,
) -> Element<'a, M> {
    let note = note.map(|note| {
        text(note)
            .size(tokens.font.size_body_sm)
            .color(tokens.colors.text_secondary)
    });
    row![
        column![text(action).size(tokens.font.size_root).color(color)]
            .push(note)
            .width(Length::FillPortion(2)),
        text(keys)
            .size(tokens.font.size_root)
            .color(color)
            .width(Length::FillPortion(1)),
    ]
    .spacing(tokens.space.x4)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_lists_exactly_the_supported_bindings() {
        let rows: Vec<Row> = sections()
            .into_iter()
            .flat_map(|group| group.rows)
            .collect();
        let supported: Vec<_> = keymap::defaults()
            .iter()
            .filter(|binding| binding.supported)
            .collect();
        assert_eq!(rows.len(), supported.len());
        for binding in supported {
            let row = Row {
                action: keymap::label(binding.action),
                note: keymap::note(binding.action),
                keys: keymap::combo_text(binding.keys),
            };
            assert!(rows.contains(&row), "{:?} is listed", binding.action);
        }
    }

    #[test]
    fn groups_have_a_title_and_no_empty_group_is_shown() {
        let groups = sections();
        assert!(!groups.is_empty());
        for group in groups {
            assert!(!group.title.is_empty());
            assert!(!group.rows.is_empty());
        }
    }
}

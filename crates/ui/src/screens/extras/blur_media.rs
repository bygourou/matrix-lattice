//! The Blur media settings page (W10.6): where the BlurMedia mod blurs the pictures and videos,
//! everywhere or everywhere except the direct messages. The choice is kept whether the feature
//! is on or not; the radio is disabled while the feature is off or the choice is not read yet.
//! Colours and sizes come from the active tokens.

use crate::theme::fonts::text;
use iced::widget::column;
use iced::{Element, Length};
use lattice_core::api::extras::{BLUR_SCOPE_EVERYWHERE, BLUR_SCOPE_NON_DM};

use super::{Message, State};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::scroll;

/// Where the BlurMedia mod blurs the pictures and videos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlurScope {
    /// In every room and direct message.
    #[default]
    Everywhere,
    /// In every room, but not in the direct messages.
    NonDm,
}

impl BlurScope {
    /// The scopes, in the order of the radio group.
    pub const ALL: [BlurScope; 2] = [BlurScope::Everywhere, BlurScope::NonDm];

    /// The value the core stores for this scope.
    pub fn value(self) -> &'static str {
        match self {
            BlurScope::Everywhere => BLUR_SCOPE_EVERYWHERE,
            BlurScope::NonDm => BLUR_SCOPE_NON_DM,
        }
    }

    /// The scope of a stored value, `None` for a value this version does not know.
    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.value() == value)
    }

    /// Whether the scope blurs a room: `is_dm` tells a direct message.
    pub fn blurs(self, is_dm: bool) -> bool {
        match self {
            BlurScope::Everywhere => true,
            BlurScope::NonDm => !is_dm,
        }
    }
}

/// Renders the page: the intro, the hint while the feature is off, the loading or failure
/// line, then the radio group of the scopes.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-blur-media-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if !state.blur_media_on() {
        lines.push(
            text(t!("w10-blur-media-off"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if !state.blur_scope_loaded() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if state.blur_scope_failed() {
        lines.push(
            text(t!("w10-blur-media-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let everywhere = t!("w10-blur-media-scope-everywhere");
    let non_dm = t!("w10-blur-media-scope-non-dm");
    let options = [
        (BlurScope::Everywhere, everywhere.as_str()),
        (BlurScope::NonDm, non_dm.as_str()),
    ];
    let disabled = !state.blur_media_on() || !state.blur_scope_loaded();
    lines.push(radio_group_disabled(
        &options,
        Some(state.blur_scope()),
        Message::SetBlurMediaScope,
        disabled,
    ));
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::extras::ModChoice;

    use super::*;

    #[test]
    fn every_scope_is_a_value_of_the_core_choice() {
        for scope in BlurScope::ALL {
            assert!(
                ModChoice::BlurMediaScope.values().contains(&scope.value()),
                "{scope:?}: not a value of the core choice"
            );
            assert_eq!(BlurScope::from_value(scope.value()), Some(scope));
        }
    }

    #[test]
    fn non_dm_scope_leaves_direct_messages_alone() {
        assert!(BlurScope::Everywhere.blurs(true));
        assert!(BlurScope::Everywhere.blurs(false));
        assert!(!BlurScope::NonDm.blurs(true));
        assert!(BlurScope::NonDm.blurs(false));
    }

    #[test]
    fn unknown_value_is_no_scope() {
        assert_eq!(BlurScope::from_value("nowhere"), None);
    }
}

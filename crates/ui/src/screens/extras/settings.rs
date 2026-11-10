//! The Features settings page (W10.2): the native mods, each with a switch and its
//! description. Tabs of the pages on top; the switches are disabled until the core has
//! answered the first read. Colours and sizes come from the active tokens.

use std::sync::Arc;

use iced::widget::{column, scrollable, text};
use iced::{Element, Length};
use lattice_core::api::FeatureId;

use super::{Message, SettingsPage, State};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::tabs::{self, Tab};
use crate::widgets::toggle::toggle;

/// Renders the settings: the page tabs, then the page.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens: Arc<Tokens> = theme::active();
    let labels = [(SettingsPage::Features, t!("w10-settings-features"))];
    let items: Vec<Tab<'_, SettingsPage>> = labels
        .iter()
        .map(|(page, label)| Tab::new(*page, label.as_str(), None))
        .collect();
    let bar = tabs::tabs(&items, &state.page, Message::SelectPage);

    let body = match state.page {
        SettingsPage::Features => features_page(state, &tokens),
    };
    column![bar, body]
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// The Features page: the intro, the failure or loading line, then one block per feature.
fn features_page<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-features-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if state.features.is_none() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if state.error {
        lines.push(
            text(t!("w10-features-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    for feature in FeatureId::ALL {
        lines.push(feature_block(state, tokens, feature));
    }
    scrollable(column(lines).spacing(tokens.space.x4).width(Length::Fill))
        .width(Length::Fill)
        .into()
}

/// One feature: its switch, labelled with the name, and the description below it.
fn feature_block<'a>(state: &State, tokens: &Tokens, feature: FeatureId) -> Element<'a, Message> {
    let loaded = state.features.is_some();
    let on_toggle = loaded.then_some(move |enabled: bool| Message::Toggle(feature, enabled));
    let switch = toggle(feature_name(feature), state.is_enabled(feature), on_toggle);
    let description = text(feature_description(feature))
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .width(Length::Fill);
    column![switch, description]
        .spacing(tokens.space.x1)
        .width(Length::Fill)
        .into()
}

/// The name of a feature, as shown on its switch.
fn feature_name(feature: FeatureId) -> String {
    match feature {
        FeatureId::HideRoom => t!("w10-feature-hide-room"),
        FeatureId::PinRooms => t!("w10-feature-pin-rooms"),
        FeatureId::RoomListSections => t!("w10-feature-room-list-sections"),
        FeatureId::StatusControl => t!("w10-feature-status-control"),
        FeatureId::UserStatus => t!("w10-feature-user-status"),
        FeatureId::MessageLogger => t!("w10-feature-message-logger"),
        FeatureId::SaveMessage => t!("w10-feature-save-message"),
        FeatureId::MessageSubscriptions => t!("w10-feature-message-subscriptions"),
        FeatureId::GifPicker => t!("w10-feature-gif-picker"),
        FeatureId::Autocorrect => t!("w10-feature-autocorrect"),
        FeatureId::Themes => t!("w10-feature-themes"),
    }
}

/// The description of a feature, shown under its switch.
fn feature_description(feature: FeatureId) -> String {
    match feature {
        FeatureId::HideRoom => t!("w10-feature-hide-room-description"),
        FeatureId::PinRooms => t!("w10-feature-pin-rooms-description"),
        FeatureId::RoomListSections => t!("w10-feature-room-list-sections-description"),
        FeatureId::StatusControl => t!("w10-feature-status-control-description"),
        FeatureId::UserStatus => t!("w10-feature-user-status-description"),
        FeatureId::MessageLogger => t!("w10-feature-message-logger-description"),
        FeatureId::SaveMessage => t!("w10-feature-save-message-description"),
        FeatureId::MessageSubscriptions => t!("w10-feature-message-subscriptions-description"),
        FeatureId::GifPicker => t!("w10-feature-gif-picker-description"),
        FeatureId::Autocorrect => t!("w10-feature-autocorrect-description"),
        FeatureId::Themes => t!("w10-feature-themes-description"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_feature_has_a_name_and_a_description() {
        for feature in FeatureId::ALL {
            for text in [feature_name(feature), feature_description(feature)] {
                assert!(!text.is_empty(), "{feature:?}: empty text");
                assert!(
                    !text.starts_with("w10-"),
                    "{feature:?}: untranslated {text}"
                );
            }
        }
    }
}

//! The Features settings page (W10.2): the native mods, each with a switch and its
//! description. Tabs of the pages on top; the switches are disabled until the core has
//! answered the first read. Colours and sizes come from the active tokens.

use std::sync::Arc;

use crate::theme::fonts::text;
use core_api::FeatureId;
use core_api::extras::PreloadAggressiveness;
use iced::widget::column;
use iced::widget::scrollable::{self, Scrollable};
use iced::{Element, Length};

use super::{
    Message, SettingsPage, State, blur_media, hidden_rooms, message_logger, notification_sounds,
    playback_speed, sections, subscriptions,
};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::scroll;
use crate::widgets::tabs::{self, Tab};
use crate::widgets::toggle::toggle;

/// Renders the settings: the page tabs, then the page. A page that is not available (its
/// feature is off) is shown as the Features page.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens: Arc<Tokens> = theme::active();
    let pages = state.settings_pages();
    let page = if pages.contains(&state.page) {
        state.page
    } else {
        SettingsPage::Features
    };
    let labels: Vec<(SettingsPage, String)> = pages
        .into_iter()
        .map(|page| (page, page_label(page)))
        .collect();
    let items: Vec<Tab<'_, SettingsPage>> = labels
        .iter()
        .map(|(page, label)| Tab::new(*page, label.as_str(), None))
        .collect();
    // The tab row scrolls sideways when the mods' tabs do not fit the width (small windows).
    let bar: Element<'_, Message> = Scrollable::new(tabs::tabs(&items, &page, Message::SelectPage))
        .direction(scrollable::Direction::Horizontal(scroll::bar()))
        .width(Length::Fill)
        .into();

    let body = match page {
        SettingsPage::Features => features_page(state, &tokens),
        SettingsPage::BlurMedia => blur_media::view(state, &tokens),
        SettingsPage::HiddenRooms => hidden_rooms::view(state, &tokens),
        SettingsPage::RoomListSections => sections::view(state, &tokens),
        SettingsPage::MessageLogger => message_logger::view(state, &tokens),
        SettingsPage::Subscriptions => subscriptions::view(state, &tokens),
        SettingsPage::Autocorrect => state.autocorrect.view(&tokens).map(Message::Autocorrect),
        SettingsPage::Themes => state.themes.view(&tokens).map(Message::Themes),
        SettingsPage::TextReplace => state.text_replace.view(&tokens).map(Message::TextReplace),
        SettingsPage::SplitLongMessages => state
            .split_long_messages
            .view(&tokens)
            .map(Message::SplitLongMessages),
        SettingsPage::CustomCommands => state
            .custom_commands
            .view(&tokens)
            .map(Message::CustomCommands),
        SettingsPage::PlaybackSpeed => playback_speed::view(state, &tokens),
        SettingsPage::NotificationSounds => {
            notification_sounds::view(state, &tokens).map(Message::NotificationSounds)
        }
        SettingsPage::CodePreviews => state.code_previews.view(&tokens).map(Message::CodePreviews),
    };
    column![bar, body]
        .spacing(tokens.space.x4)
        .width(Length::Fill)
        .into()
}

/// The label of a settings page, on its tab.
fn page_label(page: SettingsPage) -> String {
    match page {
        SettingsPage::Features => t!("w10-settings-features"),
        SettingsPage::BlurMedia => t!("w10-settings-blur-media"),
        SettingsPage::HiddenRooms => t!("w10-settings-hidden-rooms"),
        SettingsPage::RoomListSections => t!("w10-settings-room-list"),
        SettingsPage::MessageLogger => t!("w10-settings-message-logger"),
        SettingsPage::Subscriptions => t!("w10-settings-subscriptions"),
        SettingsPage::Autocorrect => t!("w10-settings-autocorrect"),
        SettingsPage::Themes => t!("w10-settings-themes"),
        SettingsPage::TextReplace => t!("w10-settings-text-replace"),
        SettingsPage::SplitLongMessages => t!("w11-settings-split-long-messages"),
        SettingsPage::CustomCommands => t!("w11-settings-custom-commands"),
        SettingsPage::PlaybackSpeed => t!("w10-settings-playback-speed"),
        SettingsPage::NotificationSounds => t!("w10-settings-notification-sounds"),
        SettingsPage::CodePreviews => t!("w10-settings-code-previews"),
    }
}

/// The features the Features page lists. User status is not listed for 1.0: no switch offers it,
/// so its code path stays inert.
fn listed_features() -> impl Iterator<Item = FeatureId> {
    FeatureId::ALL
        .into_iter()
        .filter(|feature| *feature != FeatureId::UserStatus)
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
    for feature in listed_features() {
        lines.push(feature_block(state, tokens, feature));
    }
    scroll::vertical(
        column(lines)
            .spacing(tokens.space.x4)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// One feature: its switch, labelled with the name, and the description below it. The
/// PreloadOnHover mod also shows its three aggressiveness levels under the description.
fn feature_block<'a>(state: &State, tokens: &Tokens, feature: FeatureId) -> Element<'a, Message> {
    let loaded = state.features.is_some();
    let on_toggle = loaded.then_some(move |enabled: bool| Message::Toggle(feature, enabled));
    let switch = toggle(feature_name(feature), state.is_enabled(feature), on_toggle);
    let description = text(feature_description(feature))
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .width(Length::Fill);
    let mut block = column![switch, description]
        .spacing(tokens.space.x1)
        .width(Length::Fill);
    if feature == FeatureId::UserNotes {
        block = block.push(
            text(t!("w10-user-notes-hint"))
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary)
                .width(Length::Fill),
        );
        let local = state.user_notes_local_only();
        let disabled = !state.user_notes_on() || !state.user_notes_local_only_loaded();
        let local_label = t!("w10-user-notes-local");
        let synced_label = t!("w10-user-notes-synced");
        let options = [(true, local_label.as_str()), (false, synced_label.as_str())];
        block = block.push(radio_group_disabled(
            &options,
            Some(local),
            Message::SetUserNotesLocalOnly,
            disabled,
        ));
        if state.user_notes_on() && !state.user_notes_local_only_loaded() {
            block = block.push(
                text(t!("w10-features-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            );
        }
        if state.user_notes_local_only_failed() {
            let line = if state.user_notes_switch_too_large() {
                t!("w10-user-notes-too-large")
            } else {
                t!("w10-user-notes-switch-failed")
            };
            block = block.push(
                text(line)
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary),
            );
        }
    }
    if feature == FeatureId::PreloadOnHover {
        let light = t!("w10-preload-level-light");
        let balanced = t!("w10-preload-level-balanced");
        let aggressive = t!("w10-preload-level-aggressive");
        let options = [
            (PreloadAggressiveness::Light, light.as_str()),
            (PreloadAggressiveness::Balanced, balanced.as_str()),
            (PreloadAggressiveness::Aggressive, aggressive.as_str()),
        ];
        let disabled = !state.preload_on_hover_on() || !state.preload_aggressiveness_loaded();
        block = block.push(
            text(t!("w10-preload-aggressiveness"))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_primary),
        );
        block = block.push(radio_group_disabled(
            &options,
            Some(state.preload_aggressiveness()),
            Message::SetPreloadAggressiveness,
            disabled,
        ));
        block = block.push(
            text(t!("w10-preload-aggressiveness-hint"))
                .size(tokens.font.size_body_xs)
                .color(tokens.colors.text_secondary)
                .width(Length::Fill),
        );
        if state.preload_on_hover_on() && !state.preload_aggressiveness_loaded() {
            block = block.push(
                text(t!("w10-features-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            );
        }
        if state.preload_aggressiveness_failed() {
            block = block.push(
                text(t!("w10-preload-aggressiveness-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_critical_primary),
            );
        }
    }
    block.into()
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
        FeatureId::CleanUrls => t!("w10-feature-clean-urls"),
        FeatureId::AnonymiseUploads => t!("w10-feature-anonymise-uploads"),
        FeatureId::BlurMedia => t!("w10-feature-blur-media"),
        FeatureId::GhostMode => t!("w10-feature-ghost-mode"),
        FeatureId::StreamerMode => t!("w10-feature-streamer-mode"),
        FeatureId::TimedMute => t!("w10-feature-timed-mute"),
        FeatureId::TextReplace => t!("w10-feature-text-replace"),
        FeatureId::MessageLinkPreviews => t!("w10-feature-message-link-previews"),
        FeatureId::PreloadOnHover => t!("w10-feature-preload-on-hover"),
        FeatureId::SplitLongMessages => t!("w11-feature-split-long-messages"),
        FeatureId::CustomCommands => t!("w11-feature-custom-commands"),
        FeatureId::PlaybackSpeed => t!("w10-feature-playback-speed"),
        FeatureId::CustomNotificationSounds => t!("w10-feature-notification-sounds"),
        FeatureId::UserNotes => t!("w10-feature-user-notes"),
        FeatureId::CodeLinkPreviews => t!("w10-feature-code-link-previews"),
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
        FeatureId::CleanUrls => t!("w10-feature-clean-urls-description"),
        FeatureId::AnonymiseUploads => t!("w10-feature-anonymise-uploads-description"),
        FeatureId::BlurMedia => t!("w10-feature-blur-media-description"),
        FeatureId::GhostMode => t!("w10-feature-ghost-mode-description"),
        FeatureId::StreamerMode => t!("w10-feature-streamer-mode-description"),
        FeatureId::TimedMute => t!("w10-feature-timed-mute-description"),
        FeatureId::TextReplace => t!("w10-feature-text-replace-description"),
        FeatureId::MessageLinkPreviews => t!("w10-feature-message-link-previews-description"),
        FeatureId::PreloadOnHover => t!("w10-feature-preload-on-hover-description"),
        FeatureId::SplitLongMessages => t!("w11-feature-split-long-messages-description"),
        FeatureId::CustomCommands => t!("w11-feature-custom-commands-description"),
        FeatureId::PlaybackSpeed => t!("w10-feature-playback-speed-description"),
        FeatureId::CustomNotificationSounds => {
            t!("w10-feature-notification-sounds-description")
        }
        FeatureId::UserNotes => t!("w10-feature-user-notes-description"),
        FeatureId::CodeLinkPreviews => t!("w10-feature-code-link-previews-description"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_status_is_not_listed_for_1_0() {
        assert!(listed_features().all(|feature| feature != FeatureId::UserStatus));
        assert!(listed_features().any(|feature| feature == FeatureId::StatusControl));
    }

    #[test]
    fn user_notes_storage_labels_explain_sync_privacy() {
        let local = t!("w10-user-notes-local");
        let synced = t!("w10-user-notes-synced");
        assert!(!local.is_empty());
        assert!(synced.contains("not end-to-end encrypted"), "{synced}");
    }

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

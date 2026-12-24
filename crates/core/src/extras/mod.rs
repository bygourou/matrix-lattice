//! Extras area (W10). The handler only dispatches; features live in sibling files.

mod autocorrect;
mod choices;
mod code_previews;
mod custom_commands;
mod error;
mod features;
mod gif;
mod hidden;
mod logger;
mod mute;
mod pinned;
mod saved;
mod sections;
mod sounds;
mod split;
mod status;
mod store;
mod subscriptions;
mod text_replace;
mod themes;
mod user_notes;

pub use error::ExtrasError;
pub use store::ExtrasStore;

use std::sync::Arc;

use crate::api::{Event, ExtrasCmd, ExtrasEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`ExtrasCmd`].
#[derive(Debug, Default)]
pub struct ExtrasHandler {
    /// The open store of the logged-in account, and the lock that serialises opening it.
    state: Arc<features::StoreState>,
    /// The in-memory cache of code link previews.
    code_previews: code_previews::Cache,
}

impl AreaHandler for ExtrasHandler {
    type Cmd = ExtrasCmd;

    async fn handle(&self, cmd: ExtrasCmd, ctx: &CoreCtx) {
        match cmd {
            ExtrasCmd::Ping { request } => ctx.emit(Event::Extras(ExtrasEvt::Pong { request })),
            ExtrasCmd::GetFeatures { request } => features::get(&self.state, request, ctx).await,
            ExtrasCmd::SetFeature {
                request,
                feature,
                enabled,
            } => features::set(&self.state, request, feature, enabled, ctx).await,
            ExtrasCmd::HideRoom {
                request,
                room,
                name,
            } => hidden::hide(&self.state, request, room, name, ctx).await,
            ExtrasCmd::UnhideRoom { request, room } => {
                hidden::unhide(&self.state, request, room, ctx).await
            }
            ExtrasCmd::GetHiddenRooms { request } => hidden::get(&self.state, request, ctx).await,
            ExtrasCmd::PinRoom { request, room } => {
                pinned::pin(&self.state, request, room, ctx).await
            }
            ExtrasCmd::UnpinRoom { request, room } => {
                pinned::unpin(&self.state, request, room, ctx).await
            }
            ExtrasCmd::GetPinnedRooms { request } => pinned::get(&self.state, request, ctx).await,
            ExtrasCmd::GetRoomListSections { request } => {
                sections::get(&self.state, request, ctx).await
            }
            ExtrasCmd::SetRoomListSection {
                request,
                section,
                visible,
            } => sections::set(&self.state, request, section, visible, ctx).await,
            ExtrasCmd::SaveMessage {
                request,
                room,
                event,
            } => saved::save(&self.state, request, room, event, ctx).await,
            ExtrasCmd::RemoveSavedMessage {
                request,
                room,
                event,
            } => saved::remove(&self.state, request, room, event, ctx).await,
            ExtrasCmd::GetSavedMessages { request } => saved::get(&self.state, request, ctx).await,
            ExtrasCmd::GetGifSettings { request } => {
                gif::get_settings(&self.state, request, ctx).await
            }
            ExtrasCmd::SetGifProvider { request, provider } => {
                gif::set_provider(&self.state, request, provider, ctx).await
            }
            ExtrasCmd::SetGifKey {
                request,
                provider,
                key,
            } => gif::set_key(&self.state, request, provider, key, ctx).await,
            ExtrasCmd::AddGifFavourite { request, gif } => {
                gif::add_favourite(&self.state, request, gif, ctx).await
            }
            ExtrasCmd::RemoveGifFavourite {
                request,
                provider,
                id,
            } => gif::remove_favourite(&self.state, request, provider, id, ctx).await,
            ExtrasCmd::SearchGifs {
                request,
                provider,
                query,
            } => gif::search(&self.state, request, provider, query, ctx).await,
            ExtrasCmd::FetchGifPreview { request, url } => {
                gif::fetch_preview(&self.state, request, url, ctx).await
            }
            ExtrasCmd::DownloadGif { request, gif } => {
                gif::download(&self.state, request, gif, ctx).await
            }
            ExtrasCmd::GetChoices { request } => choices::get(&self.state, request, ctx).await,
            ExtrasCmd::SetChoice {
                request,
                choice,
                value,
            } => choices::set(&self.state, request, choice, value, ctx).await,
            ExtrasCmd::GetStatusMode { request } => status::get(&self.state, request, ctx).await,
            ExtrasCmd::SetStatusMode { request, mode } => {
                status::set(&self.state, request, mode, ctx).await
            }
            ExtrasCmd::GetDeletedMessages { request } => {
                logger::get_deleted(&self.state, request, ctx).await
            }
            ExtrasCmd::DismissDeleted { request, event } => {
                logger::dismiss(&self.state, request, event, ctx).await
            }
            ExtrasCmd::ClearMessageLog { request } => {
                logger::clear(&self.state, request, ctx).await
            }
            ExtrasCmd::GetLoggerLimits { request } => {
                logger::get_limits(&self.state, request, ctx).await
            }
            ExtrasCmd::SetLoggerLimits {
                request,
                max_entries,
                max_body,
            } => logger::set_limits(&self.state, request, max_entries, max_body, ctx).await,
            ExtrasCmd::GetSubscriptions { request } => {
                subscriptions::get(&self.state, request, ctx).await
            }
            ExtrasCmd::AddSubscription {
                request,
                room,
                word,
                days,
            } => subscriptions::add(&self.state, request, room, word, days, ctx).await,
            ExtrasCmd::RemoveSubscription { request, id } => {
                subscriptions::remove(&self.state, request, id, ctx).await
            }
            ExtrasCmd::MarkSubscriptionSeen { request, id } => {
                subscriptions::mark_seen(&self.state, request, id, ctx).await
            }
            ExtrasCmd::GetSubscriptionMatches { request, id } => {
                subscriptions::matches(&self.state, request, id, ctx).await
            }
            ExtrasCmd::GetAutocorrectSettings { request } => {
                autocorrect::get(&self.state, request, ctx).await
            }
            ExtrasCmd::SetAutocorrectSettings {
                request,
                server_url,
                language,
                username,
                native_spellcheck_off,
            } => {
                autocorrect::set(
                    &self.state,
                    request,
                    autocorrect::SettingsInput {
                        server_url,
                        language,
                        username,
                        native_spellcheck_off,
                    },
                    ctx,
                )
                .await
            }
            ExtrasCmd::SetAutocorrectApiKey { request, key } => {
                autocorrect::set_key(&self.state, request, key, ctx).await
            }
            ExtrasCmd::CheckText { request, text } => {
                autocorrect::check(&self.state, request, text, ctx).await
            }
            ExtrasCmd::IgnoreAutocorrectMatch {
                request,
                rule,
                text,
            } => autocorrect::ignore(&self.state, request, rule, text, ctx).await,
            ExtrasCmd::EnableAutocorrectRule { request, rule } => {
                autocorrect::set_disabled(&self.state, request, rule, false, ctx).await
            }
            ExtrasCmd::DisableAutocorrectRule { request, rule } => {
                autocorrect::set_disabled(&self.state, request, rule, true, ctx).await
            }
            ExtrasCmd::ClearAutocorrectIgnored { request } => {
                autocorrect::clear_ignored(&self.state, request, ctx).await
            }
            ExtrasCmd::GetThemes { request } => themes::get(&self.state, request, ctx).await,
            ExtrasCmd::AddTheme {
                request,
                name,
                json,
            } => themes::add(&self.state, request, name, json, ctx).await,
            ExtrasCmd::SetThemeEnabled {
                request,
                id,
                enabled,
            } => themes::set_enabled(&self.state, request, id, enabled, ctx).await,
            ExtrasCmd::MoveTheme {
                request,
                id,
                position,
            } => themes::move_to(&self.state, request, id, position, ctx).await,
            ExtrasCmd::RenameTheme { request, id, name } => {
                themes::rename(&self.state, request, id, name, ctx).await
            }
            ExtrasCmd::UpdateThemeJson { request, id, json } => {
                themes::update(&self.state, request, id, json, ctx).await
            }
            ExtrasCmd::DeleteTheme { request, id } => {
                themes::delete(&self.state, request, id, ctx).await
            }
            ExtrasCmd::FetchThemeUrl { request, url } => {
                themes::fetch(&self.state, request, url, ctx).await
            }
            ExtrasCmd::SetThemeBackground { request, id, image } => {
                themes::set_background(&self.state, request, id, image, ctx).await
            }
            ExtrasCmd::MuteRoom {
                request,
                room,
                duration,
            } => mute::mute(&self.state, request, room, duration, ctx).await,
            ExtrasCmd::UnmuteRoom { request, room } => {
                mute::unmute(&self.state, request, room, ctx).await
            }
            ExtrasCmd::GetTextRules { request } => {
                text_replace::get(&self.state, request, ctx).await
            }
            ExtrasCmd::AddTextRule {
                request,
                pattern,
                replacement,
                regex,
            } => {
                text_replace::add(
                    &self.state,
                    request,
                    text_replace::RuleInput {
                        pattern,
                        replacement,
                        regex,
                    },
                    ctx,
                )
                .await
            }
            ExtrasCmd::UpdateTextRule {
                request,
                id,
                pattern,
                replacement,
                regex,
                enabled,
            } => {
                text_replace::update(
                    &self.state,
                    request,
                    id,
                    text_replace::RuleInput {
                        pattern,
                        replacement,
                        regex,
                    },
                    enabled,
                    ctx,
                )
                .await
            }
            ExtrasCmd::RemoveTextRule { request, id } => {
                text_replace::remove(&self.state, request, id, ctx).await
            }
            ExtrasCmd::MoveTextRule { request, id, up } => {
                text_replace::move_rule(&self.state, request, id, up, ctx).await
            }
            ExtrasCmd::GetUserNotes { request } => user_notes::get(&self.state, request, ctx).await,
            ExtrasCmd::SetUserNote {
                request,
                user,
                note,
            } => user_notes::set(&self.state, request, user, note, ctx).await,
            ExtrasCmd::GetCodePreview { request, url } => {
                code_previews::get(&self.state, &self.code_previews, request, url, ctx).await
            }
            ExtrasCmd::GetCodePreviewSettings { request } => {
                code_previews::get_settings(&self.state, request, ctx).await
            }
            ExtrasCmd::AddCodePreviewHost { request, host } => {
                code_previews::add_host(&self.state, request, host, ctx).await
            }
            ExtrasCmd::RemoveCodePreviewHost { request, host } => {
                code_previews::remove_host(&self.state, request, host, ctx).await
            }
            ExtrasCmd::SetCodePreviewToken {
                request,
                host,
                token,
            } => code_previews::set_token(&self.state, request, host, token, ctx).await,
            ExtrasCmd::GetSplitSettings { request } => split::get(&self.state, request, ctx).await,
            ExtrasCmd::SetSplitSettings { request, settings } => {
                split::set(&self.state, request, settings, ctx).await
            }
            ExtrasCmd::GetCustomCommands { request } => {
                custom_commands::get(&self.state, request, ctx).await
            }
            ExtrasCmd::AddCustomCommand {
                request,
                name,
                expansion,
                send_immediately,
            } => {
                custom_commands::add(
                    &self.state,
                    request,
                    custom_commands::CommandInput {
                        name,
                        expansion,
                        send_immediately,
                    },
                    ctx,
                )
                .await
            }
            ExtrasCmd::UpdateCustomCommand {
                request,
                id,
                name,
                expansion,
                send_immediately,
            } => {
                custom_commands::update(
                    &self.state,
                    request,
                    id,
                    custom_commands::CommandInput {
                        name,
                        expansion,
                        send_immediately,
                    },
                    ctx,
                )
                .await
            }
            ExtrasCmd::RemoveCustomCommand { request, id } => {
                custom_commands::remove(&self.state, request, id, ctx).await
            }
            ExtrasCmd::MoveCustomCommand { request, id, up } => {
                custom_commands::move_command(&self.state, request, id, up, ctx).await
            }
            ExtrasCmd::ImportCustomCommands { request, commands } => {
                custom_commands::import(&self.state, request, commands, ctx).await
            }
            ExtrasCmd::GetNotificationSounds { request } => {
                sounds::get(&self.state, request, ctx).await
            }
            ExtrasCmd::SetNotificationSound {
                request,
                slot,
                room,
                file,
            } => sounds::set(&self.state, request, slot, room, file, ctx).await,
            ExtrasCmd::ClearNotificationSound {
                request,
                slot,
                room,
            } => sounds::clear(&self.state, request, slot, room, ctx).await,
            ExtrasCmd::SetNotificationSoundVolume { request, volume } => {
                sounds::set_volume(&self.state, request, volume, ctx).await
            }
        }
    }

    fn start(&self, ctx: &CoreCtx) {
        features::watch(&self.state, ctx);
        pinned::watch(&self.state, ctx);
        logger::watch(&self.state, ctx);
        subscriptions::watch(&self.state, ctx);
        user_notes::watch(&self.state, ctx);
    }
}

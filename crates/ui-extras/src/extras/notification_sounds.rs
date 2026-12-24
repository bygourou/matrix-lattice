//! The Custom notification sounds settings (W11): the account's default sound, its
//! mention/keyword sound, the volume, and the room settings section's per-room sound. The files
//! are picked by the app (validated there and imported by the core); this screen only sends the
//! commands and shows the stored sounds and plain-word errors.

use core_api::extras::{
    NOTIFICATION_SOUND_VOLUME_DEFAULT, NOTIFICATION_SOUND_VOLUME_MAX, NotificationSound,
    NotificationSoundSettings, NotificationSoundSlot, SoundFile,
};
use core_api::{ExtrasCmd, FeatureId, RequestId, RoomId};
use iced::widget::{column, row};
use iced::{Alignment, Element, Length};

use crate::theme::fonts::text;
use crate::widgets::button;
use crate::widgets::radio::radio_group_disabled;
use crate::{t, theme::Tokens};

use super::{Intent, State};

/// Where a custom sound is set: the account-wide default or mention sound, or a room's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundTarget {
    /// The account-wide slot, ignored when `room` is set.
    pub slot: NotificationSoundSlot,
    /// The room whose own sound is edited, `None` for an account-wide sound.
    pub room: Option<RoomId>,
}

impl SoundTarget {
    /// The account-wide default sound.
    pub fn default_account() -> Self {
        Self {
            slot: NotificationSoundSlot::Default,
            room: None,
        }
    }

    /// The account-wide mention/keyword sound.
    pub fn mention_account() -> Self {
        Self {
            slot: NotificationSoundSlot::Mention,
            room: None,
        }
    }

    /// The sound of `room`.
    pub fn room(room: RoomId) -> Self {
        Self {
            slot: NotificationSoundSlot::Default,
            room: Some(room),
        }
    }
}

/// Why a picked sound file was not imported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickError {
    /// The file dialog was cancelled.
    Cancelled,
    /// The file could not be read.
    Read,
    /// The file is larger than about 2 MB.
    TooLarge,
    /// The sound is longer than 30 seconds.
    TooLong,
    /// The file is not an audio format the decoder supports.
    Unsupported,
    /// This build has no audio decoder.
    AudioUnavailable,
}

/// The messages of the custom notification sounds screen and room section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Choose a sound file for the target.
    Pick(SoundTarget),
    /// Play the sound configured for the target.
    PlayTest(SoundTarget),
    /// Reset the target to the default (fallback or system sound).
    Reset(SoundTarget),
    /// The picked file was checked by the app: the chosen file or why it was refused.
    FilePicked(Result<SoundFile, PickError>),
    /// The user chose a volume preset (percent).
    SetVolume(u8),
}

/// The state of the custom notification sounds of the session.
#[derive(Debug, Default)]
pub struct SoundsState {
    /// The settings as the core last answered (or changed since), `None` until the first answer.
    settings: Option<NotificationSoundSettings>,
    /// The sound command awaited, if any.
    pending: Option<RequestId>,
    /// The latest sound command sent: only its answer replaces the settings.
    latest: Option<RequestId>,
    /// Whether `pending` is the refetch queued after a failed change.
    reverting: bool,
    /// Whether the last change failed.
    error: bool,
    /// The target whose file dialog is open, while one is.
    picking: Option<SoundTarget>,
    /// Why the last picked file was refused, with the target it was for.
    note: Option<(SoundTarget, PickError)>,
}

impl State {
    /// The custom notification sound settings, when read.
    pub fn notification_sounds_settings(&self) -> Option<&NotificationSoundSettings> {
        self.sounds.settings.as_ref()
    }

    /// Whether the CustomNotificationSounds feature is on.
    pub fn notification_sounds_on(&self) -> bool {
        self.is_enabled(FeatureId::CustomNotificationSounds)
    }

    /// Whether the settings were read since the session started.
    pub fn notification_sounds_loaded(&self) -> bool {
        self.sounds.settings.is_some()
    }

    /// Whether the last change of the custom sounds failed.
    pub fn notification_sounds_failed(&self) -> bool {
        self.sounds.error
    }

    /// The custom sound configured for `target`, if any.
    pub fn notification_sound_for(&self, target: &SoundTarget) -> Option<&NotificationSound> {
        let settings = self.sounds.settings.as_ref()?;
        if let Some(room) = &target.room {
            return settings.room_sound(room);
        }
        match target.slot {
            NotificationSoundSlot::Default => settings.default.as_ref(),
            NotificationSoundSlot::Mention => settings.mention.as_ref(),
        }
    }

    /// Forgets the sounds of the previous account.
    pub(super) fn reset_notification_sounds(&mut self) {
        self.sounds = self::SoundsState::default();
    }

    /// Queues the read of the custom notification sounds when the shell is entered.
    pub(super) fn read_notification_sounds(&mut self) {
        self.reset_notification_sounds();
        let request = RequestId::next();
        self.sounds.latest = Some(request);
        self.sounds.pending = Some(request);
        self.outbox.push(core_api::Command::Extras(
            ExtrasCmd::GetNotificationSounds { request },
        ));
    }

    /// Applies the `NotificationSounds` event: only the latest request's answer (or a push while
    /// nothing is pending) replaces the settings.
    pub(super) fn notification_sounds_event(
        &mut self,
        request: Option<RequestId>,
        settings: &NotificationSoundSettings,
    ) {
        let applies = match request {
            Some(request) => self.sounds.latest == Some(request),
            None => self.sounds.pending.is_none(),
        };
        if !applies {
            return;
        }
        if request.is_some() && self.sounds.pending == request {
            self.sounds.pending = None;
            self.sounds.reverting = false;
        }
        self.sounds.settings = Some(settings.clone());
    }

    /// Whether the sound command `request` is awaited.
    pub(super) fn notification_sounds_awaits(&self, request: RequestId) -> bool {
        self.sounds.pending == Some(request)
    }

    /// Handles a failed sound command: shows the failure and reads the stored settings again to
    /// show them.
    pub(super) fn notification_sounds_error(&mut self, request: RequestId) {
        if self.sounds.pending != Some(request) {
            return;
        }
        self.sounds.error = true;
        self.sounds.pending = None;
        if self.sounds.reverting {
            self.sounds.reverting = false;
            return;
        }
        let refetch = RequestId::next();
        self.sounds.pending = Some(refetch);
        self.sounds.latest = Some(refetch);
        self.sounds.reverting = true;
        self.outbox.push(core_api::Command::Extras(
            ExtrasCmd::GetNotificationSounds { request: refetch },
        ));
    }

    /// Handles a message of the custom notification sounds screen or room section.
    pub(super) fn notification_sounds_message(&mut self, message: Message) {
        match message {
            Message::Pick(target) => self.pick_notification_sound(target),
            Message::PlayTest(target) => self.play_notification_sound_test(&target),
            Message::Reset(target) => self.reset_notification_sound(target),
            Message::FilePicked(result) => self.notification_sound_picked(result),
            Message::SetVolume(volume) => self.set_notification_sound_volume(volume),
        }
    }

    /// Queues a sound command with a new request, which becomes the latest one.
    fn queue_notification_sounds(
        &mut self,
        command: impl FnOnce(RequestId) -> ExtrasCmd,
    ) -> RequestId {
        let request = RequestId::next();
        self.sounds.pending = Some(request);
        self.sounds.latest = Some(request);
        self.sounds.error = false;
        self.sounds.reverting = false;
        self.outbox
            .push(core_api::Command::Extras(command(request)));
        request
    }

    /// Opens the sound file dialog for `target`. Ignored while the feature is off or the settings
    /// are not loaded.
    fn pick_notification_sound(&mut self, target: SoundTarget) {
        if !self.notification_sounds_on() || self.sounds.settings.is_none() {
            return;
        }
        self.sounds.picking = Some(target);
        self.sounds.note = None;
        self.intents.push(Intent::PickNotificationSound);
    }

    /// Turns the picked file into the sound of the target, or keeps the plain-word note.
    fn notification_sound_picked(&mut self, result: Result<SoundFile, PickError>) {
        let Some(target) = self.sounds.picking.take() else {
            return;
        };
        match result {
            Ok(file) => {
                self.sounds.note = None;
                self.queue_notification_sounds(|request| ExtrasCmd::SetNotificationSound {
                    request,
                    slot: target.slot,
                    room: target.room,
                    file,
                });
            }
            Err(PickError::Cancelled) => {
                self.sounds.note = None;
            }
            Err(err) => {
                self.sounds.note = Some((target, err));
            }
        }
    }

    /// Removes the target's sound so the fallback or the system sound plays again.
    fn reset_notification_sound(&mut self, target: SoundTarget) {
        if !self.notification_sounds_on() || self.sounds.settings.is_none() {
            return;
        }
        self.sounds.note = None;
        self.queue_notification_sounds(|request| ExtrasCmd::ClearNotificationSound {
            request,
            slot: target.slot,
            room: target.room,
        });
    }

    /// Plays the sound configured for `target` (the account default for a mention without its
    /// own sound), at the stored volume.
    fn play_notification_sound_test(&mut self, target: &SoundTarget) {
        let Some(settings) = self.sounds.settings.as_ref() else {
            return;
        };
        let sound = if let Some(room) = &target.room {
            settings.room_sound(room)
        } else {
            match target.slot {
                NotificationSoundSlot::Default => settings.default.as_ref(),
                NotificationSoundSlot::Mention => {
                    settings.mention.as_ref().or(settings.default.as_ref())
                }
            }
        };
        let Some(sound) = sound else {
            return;
        };
        self.intents.push(Intent::PlayNotificationSound {
            path: sound.path.clone(),
            volume: settings.volume,
        });
    }

    /// Stores the volume (clamped to the allowed range), showing it at once.
    fn set_notification_sound_volume(&mut self, volume: u8) {
        if !self.notification_sounds_on() || self.sounds.settings.is_none() {
            return;
        }
        let volume = volume.min(NOTIFICATION_SOUND_VOLUME_MAX);
        if let Some(settings) = self.sounds.settings.as_mut() {
            settings.volume = volume;
        }
        self.queue_notification_sounds(|request| ExtrasCmd::SetNotificationSoundVolume {
            request,
            volume,
        });
    }
}

/// The volumes offered, in percent; the first is the default.
const VOLUMES: [u8; 5] = [100, 75, 50, 25, 0];

/// Renders the Custom notification sounds settings page.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let enabled = state.notification_sounds_on() && state.notification_sounds_loaded();
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-notification-sounds-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if !state.notification_sounds_on() {
        lines.push(
            text(t!("w10-notification-sounds-off"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if !state.notification_sounds_loaded() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if state.notification_sounds_failed() {
        lines.push(
            text(t!("w10-notification-sounds-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let default_target = SoundTarget::default_account();
    let mention_target = SoundTarget::mention_account();
    lines.push(section_label(tokens, t!("w10-notification-sounds-default")));
    lines.push(slot_row(
        state,
        &default_target,
        t!("w10-notification-sounds-system").as_str(),
        enabled,
        tokens,
    ));
    lines.push(section_label(tokens, t!("w10-notification-sounds-mention")));
    lines.push(slot_row(
        state,
        &mention_target,
        t!("w10-notification-sounds-mention-fallback").as_str(),
        enabled,
        tokens,
    ));
    lines.push(section_label(tokens, t!("w10-notification-sounds-volume")));
    let labels: Vec<String> = VOLUMES
        .iter()
        .map(|volume| {
            t!(
                "w10-notification-sounds-volume-percent",
                percent = volume.to_string()
            )
        })
        .collect();
    let options: Vec<(u8, &str)> = VOLUMES
        .iter()
        .copied()
        .zip(labels.iter().map(String::as_str))
        .collect();
    let selected = state
        .notification_sounds_settings()
        .map(|settings| settings.volume)
        .unwrap_or(NOTIFICATION_SOUND_VOLUME_DEFAULT);
    lines.push(radio_group_disabled(
        &options,
        Some(selected),
        Message::SetVolume,
        !enabled,
    ));
    lines.push(
        text(t!("w10-notification-sounds-hint"))
            .size(tokens.font.size_body_sm)
            .color(colours.text_secondary)
            .into(),
    );
    crate::widgets::scroll::vertical(
        column(lines)
            .spacing(tokens.space.x3)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .into()
}

/// Renders the per-room sound section of the room settings Notifications tab, when the feature is
/// on.
pub fn room_view<'a>(
    state: &State,
    room: &RoomId,
    tokens: &Tokens,
) -> Option<Element<'a, Message>> {
    if !state.notification_sounds_on() {
        return None;
    }
    let target = SoundTarget::room(room.clone());
    let mut lines: Vec<Element<'a, Message>> = vec![section_label(
        tokens,
        t!("w10-notification-sounds-room-title"),
    )];
    if !state.notification_sounds_loaded() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_secondary)
                .into(),
        );
    }
    if state.notification_sounds_failed() {
        lines.push(
            text(t!("w10-notification-sounds-failed"))
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_critical_primary)
                .into(),
        );
    }
    let enabled = state.notification_sounds_loaded();
    lines.push(slot_row(
        state,
        &target,
        t!("w10-notification-sounds-room-fallback").as_str(),
        enabled,
        tokens,
    ));
    Some(
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into(),
    )
}

/// A section label.
fn section_label<'a>(tokens: &Tokens, label: String) -> Element<'a, Message> {
    text(label)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// One sound target: its name, the Choose/Change, Play test and Reset buttons, and the pick note
/// when the last picked file for it was refused.
fn slot_row<'a>(
    state: &State,
    target: &SoundTarget,
    placeholder: &str,
    enabled: bool,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let sound = state.notification_sound_for(target);
    let name = sound
        .map(|sound| sound.name.clone())
        .unwrap_or_else(|| placeholder.to_owned());
    let choose_label = if sound.is_some() {
        t!("w10-notification-sounds-change")
    } else {
        t!("w10-notification-sounds-choose")
    };
    let mut actions: Vec<Element<'a, Message>> = vec![
        button::secondary(
            &choose_label,
            enabled.then(|| Message::Pick(target.clone())),
        )
        .into(),
    ];
    if sound.is_some() {
        let play_label = t!("w10-notification-sounds-play-test");
        actions.push(
            button::secondary(
                &play_label,
                enabled.then(|| Message::PlayTest(target.clone())),
            )
            .into(),
        );
        let reset_label = t!("w10-notification-sounds-reset");
        actions.push(
            button::tertiary(
                &reset_label,
                enabled.then(|| Message::Reset(target.clone())),
            )
            .into(),
        );
    }
    let mut block: Vec<Element<'a, Message>> = vec![
        text(name)
            .size(tokens.font.size_body_md)
            .color(colours.text_primary)
            .into(),
        row(actions)
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center)
            .into(),
    ];
    if let Some((note_target, note)) = &state.sounds.note
        && note_target == target
    {
        block.push(
            text(pick_error_text(note))
                .size(tokens.font.size_body_sm)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    column(block)
        .spacing(tokens.space.x1)
        .width(Length::Fill)
        .into()
}

/// The plain-word message of a refused picked file.
fn pick_error_text(error: &PickError) -> String {
    match error {
        PickError::Cancelled => String::new(),
        PickError::Read => t!("w10-notification-sounds-error-read"),
        PickError::TooLarge => t!("w10-notification-sounds-error-too-large"),
        PickError::TooLong => t!("w10-notification-sounds-error-too-long"),
        PickError::Unsupported => t!("w10-notification-sounds-error-unsupported"),
        PickError::AudioUnavailable => t!("w10-notification-sounds-error-audio"),
    }
}

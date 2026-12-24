//! The Playback speed settings page (W11): the default speed of the voice messages and audio
//! files, and whether the last speed chosen is remembered. The choices are kept whether the
//! feature is on or not; the controls are disabled while the feature is off or the choices are
//! not read yet. Colours and sizes come from the active tokens.

use crate::theme::fonts::text;
use core_api::extras::{
    ModChoice, PLAYBACK_SPEED_DOUBLE, PLAYBACK_SPEED_FAST, PLAYBACK_SPEED_HALF,
    PLAYBACK_SPEED_NORMAL, PLAYBACK_SPEED_REMEMBER_OFF, PLAYBACK_SPEED_REMEMBER_ON,
};
use iced::widget::column;
use iced::{Element, Length};

use super::{Message, State};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::radio::radio_group_disabled;
use crate::widgets::scroll;
use crate::widgets::toggle::toggle;

/// A playback speed offered by the PlaybackSpeed mod.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackSpeed {
    /// Half speed (0.5×).
    Half,
    /// Normal speed (1×), the default.
    #[default]
    Normal,
    /// One and a half times (1.5×).
    Fast,
    /// Double speed (2×).
    Double,
}

impl PlaybackSpeed {
    /// The speeds in the order of the settings radio group.
    pub const ALL: [PlaybackSpeed; 4] = [
        PlaybackSpeed::Half,
        PlaybackSpeed::Normal,
        PlaybackSpeed::Fast,
        PlaybackSpeed::Double,
    ];

    /// The value the core stores for this speed.
    pub fn value(self) -> &'static str {
        match self {
            PlaybackSpeed::Half => PLAYBACK_SPEED_HALF,
            PlaybackSpeed::Normal => PLAYBACK_SPEED_NORMAL,
            PlaybackSpeed::Fast => PLAYBACK_SPEED_FAST,
            PlaybackSpeed::Double => PLAYBACK_SPEED_DOUBLE,
        }
    }

    /// The speed of a stored value, `None` for a value this version does not know.
    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|speed| speed.value() == value)
    }

    /// The playback speed factor.
    pub fn factor(self) -> f32 {
        match self {
            PlaybackSpeed::Half => 0.5,
            PlaybackSpeed::Normal => 1.0,
            PlaybackSpeed::Fast => 1.5,
            PlaybackSpeed::Double => 2.0,
        }
    }

    /// The next speed of the chip cycle: 1× → 1.5× → 2× → 0.5× → 1×.
    pub fn next(self) -> Self {
        match self {
            PlaybackSpeed::Normal => PlaybackSpeed::Fast,
            PlaybackSpeed::Fast => PlaybackSpeed::Double,
            PlaybackSpeed::Double => PlaybackSpeed::Half,
            PlaybackSpeed::Half => PlaybackSpeed::Normal,
        }
    }
}

impl State {
    /// Whether the PlaybackSpeed feature is on.
    pub fn playback_speed_on(&self) -> bool {
        self.is_enabled(core_api::FeatureId::PlaybackSpeed)
    }

    /// Whether the playback speed choices were read (or changed) since the session started.
    pub fn playback_speed_loaded(&self) -> bool {
        self.choice_value(ModChoice::PlaybackSpeedRemember)
            .is_some()
    }

    /// Whether the last change of a mod choice failed (the playback speed choices share it).
    pub fn playback_speed_failed(&self) -> bool {
        self.choices_error
    }

    /// The default playback speed of the account, normal until the core has answered.
    pub fn playback_speed_default(&self) -> PlaybackSpeed {
        self.choice_value(ModChoice::PlaybackSpeedDefault)
            .and_then(PlaybackSpeed::from_value)
            .unwrap_or_default()
    }

    /// Whether the PlaybackSpeed mod remembers the last speed chosen.
    pub fn playback_speed_remember(&self) -> bool {
        self.choice_value(ModChoice::PlaybackSpeedRemember) == Some(PLAYBACK_SPEED_REMEMBER_ON)
    }

    /// The last speed chosen when remembering it, normal until the core has answered.
    fn playback_speed_last(&self) -> PlaybackSpeed {
        self.choice_value(ModChoice::PlaybackSpeedLast)
            .and_then(PlaybackSpeed::from_value)
            .unwrap_or_default()
    }

    /// The speed the app starts the session with: the last one when remembering it, else the
    /// default.
    fn initial_playback_speed(&self) -> PlaybackSpeed {
        if self.playback_speed_remember() {
            self.playback_speed_last()
        } else {
            self.playback_speed_default()
        }
    }

    /// The playback speed now: the one chosen this session, else the initial one.
    fn current_playback_speed(&self) -> PlaybackSpeed {
        self.playback_speed_session
            .unwrap_or_else(|| self.initial_playback_speed())
    }

    /// The playback speed for the audio players, `None` while the feature is off.
    pub fn playback_speed(&self) -> Option<f32> {
        self.playback_speed_on()
            .then(|| self.current_playback_speed().factor())
    }

    /// Cycles the playback speed (1× → 1.5× → 2× → 0.5× → 1×). When the mod remembers the last
    /// speed, stores it for the next session. Returns the new factor, `None` while the feature is
    /// off.
    pub fn cycle_playback_speed(&mut self) -> Option<f32> {
        if !self.playback_speed_on() {
            return None;
        }
        let next = self.current_playback_speed().next();
        self.playback_speed_session = Some(next);
        if self.playback_speed_remember() {
            self.set_choice(ModChoice::PlaybackSpeedLast, next.value());
        }
        Some(next.factor())
    }

    /// Stores the default playback speed, whether the feature is on or not. Updates the session
    /// speed when the last speed is not remembered.
    pub(super) fn set_playback_speed_default(&mut self, speed: PlaybackSpeed) {
        if !self.playback_speed_on() {
            return;
        }
        self.set_choice(ModChoice::PlaybackSpeedDefault, speed.value());
        if !self.playback_speed_remember() {
            self.playback_speed_session = Some(speed);
        }
    }

    /// Turns remembering the last speed on or off. When turned on, the speed in force is kept as
    /// the last one; when turned off, the session goes back to the default speed.
    pub(super) fn set_playback_speed_remember(&mut self, on: bool) {
        if !self.playback_speed_on() {
            return;
        }
        if on {
            let current = self.current_playback_speed();
            self.playback_speed_session = Some(current);
            self.set_choice(ModChoice::PlaybackSpeedLast, current.value());
            self.set_choice(ModChoice::PlaybackSpeedRemember, PLAYBACK_SPEED_REMEMBER_ON);
        } else {
            self.set_choice(
                ModChoice::PlaybackSpeedRemember,
                PLAYBACK_SPEED_REMEMBER_OFF,
            );
            self.playback_speed_session = Some(self.playback_speed_default());
        }
    }

    /// Keeps the session speed in line with the features: initialized when the feature turns on,
    /// forgotten when it turns off.
    pub(super) fn sync_playback_speed_feature(&mut self) {
        if self.playback_speed_on() {
            if self.playback_speed_session.is_none() && self.playback_speed_loaded() {
                self.playback_speed_session = Some(self.initial_playback_speed());
            }
        } else {
            self.playback_speed_session = None;
        }
    }

    /// Keeps the session speed in line with the choices received: when the last speed is not
    /// remembered, the session always follows the stored default (so a failed save is reverted);
    /// when it is remembered, the session starts from the last speed.
    pub(super) fn sync_playback_speed_choices(&mut self) {
        if !self.playback_speed_on() {
            return;
        }
        if !self.playback_speed_remember() {
            self.playback_speed_session = Some(self.playback_speed_default());
        } else if self.playback_speed_session.is_none() {
            self.playback_speed_session = Some(self.initial_playback_speed());
        }
    }
}

/// The label of a speed: `0.5×`, `1×`, `1.5×` or `2×`.
fn speed_option_label(speed: PlaybackSpeed) -> String {
    let number = speed.value();
    t!("w10-playback-speed-value", speed = number)
}

/// Renders the page: the intro, the hint while the feature is off, the loading or failure line,
/// the default speed radio and the remember switch.
pub fn view<'a>(state: &State, tokens: &Tokens) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut lines: Vec<Element<'a, Message>> = vec![
        text(t!("w10-playback-speed-intro"))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
    ];
    if !state.playback_speed_on() {
        lines.push(
            text(t!("w10-playback-speed-off"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if !state.playback_speed_loaded() {
        lines.push(
            text(t!("w10-features-loading"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        );
    }
    if state.playback_speed_failed() {
        lines.push(
            text(t!("w10-playback-speed-failed"))
                .size(tokens.font.size_body_md)
                .color(colours.text_critical_primary)
                .into(),
        );
    }
    let disabled = !state.playback_speed_on() || !state.playback_speed_loaded();
    lines.push(
        text(t!("w10-playback-speed-default"))
            .size(tokens.font.size_body_md)
            .color(colours.text_primary)
            .into(),
    );
    let labels: Vec<String> = PlaybackSpeed::ALL
        .iter()
        .map(|speed| speed_option_label(*speed))
        .collect();
    let options: Vec<(PlaybackSpeed, &str)> = PlaybackSpeed::ALL
        .iter()
        .copied()
        .zip(labels.iter().map(String::as_str))
        .collect();
    lines.push(radio_group_disabled(
        &options,
        Some(state.playback_speed_default()),
        Message::SetPlaybackSpeedDefault,
        disabled,
    ));
    lines.push(toggle(
        t!("w10-playback-speed-remember"),
        state.playback_speed_remember(),
        (!disabled).then_some(Message::SetPlaybackSpeedRemember),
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
    use super::*;

    #[test]
    fn every_speed_is_a_value_of_the_core_choices() {
        for choice in [
            ModChoice::PlaybackSpeedDefault,
            ModChoice::PlaybackSpeedLast,
        ] {
            for speed in PlaybackSpeed::ALL {
                assert!(
                    choice.values().contains(&speed.value()),
                    "{speed:?}: not a value of {choice:?}"
                );
                assert_eq!(PlaybackSpeed::from_value(speed.value()), Some(speed));
            }
        }
        assert_eq!(PlaybackSpeed::from_value("3"), None);
    }

    #[test]
    fn the_cycle_is_normal_fast_double_half_back() {
        assert_eq!(PlaybackSpeed::Normal.next(), PlaybackSpeed::Fast);
        assert_eq!(PlaybackSpeed::Fast.next(), PlaybackSpeed::Double);
        assert_eq!(PlaybackSpeed::Double.next(), PlaybackSpeed::Half);
        assert_eq!(PlaybackSpeed::Half.next(), PlaybackSpeed::Normal);
        assert_eq!(PlaybackSpeed::default(), PlaybackSpeed::Normal);
        assert_eq!(PlaybackSpeed::Fast.factor(), 1.5);
        assert_eq!(PlaybackSpeed::Half.factor(), 0.5);
    }

    #[test]
    fn remember_defaults_to_the_core_default() {
        assert_eq!(
            ModChoice::PlaybackSpeedRemember.default_value(),
            PLAYBACK_SPEED_REMEMBER_OFF
        );
        assert!(
            ModChoice::PlaybackSpeedRemember
                .values()
                .contains(&PLAYBACK_SPEED_REMEMBER_ON)
        );
    }
}

//! The 1:1 call view (W16.9e): the other side's picture big, this device's small, the state line,
//! and the controls (microphone, camera, hang up). The tiles are the group call's; the frames come
//! from the same video subscription, keyed by the other user (the peer) and this device.

use std::time::Instant;

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{Space, column, container, row};
use iced::{Element, Length};
use lattice_core::api::calls::{LegacyCallState, LegacyCallVm};

use super::tiles;
use super::{CallMessage, CallScreen, view};
use crate::t;
use crate::theme::Tokens;

/// The width of this device's small tile, in px.
const SELF_WIDTH: f32 = 200.0;
/// The height of this device's small tile, in px (4:3).
const SELF_HEIGHT: f32 = 150.0;

/// The 1:1 call `call` of the room of `state`.
pub(super) fn view<'a>(
    state: &'a CallScreen,
    call: &'a LegacyCallVm,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let peer = call.peer.as_str();
    let remote = tiles::tile(
        tokens,
        tiles::frame_for(state, Some(peer), false),
        peer,
        peer,
        false,
        false,
    );
    let own_name = t!("w8-call-you");
    let own_id = state.own_user.as_ref().map_or("", |user| user.as_str());
    let own = tiles::tile(
        tokens,
        tiles::local_frame(state),
        own_id,
        &own_name,
        state.local.mic_muted,
        false,
    );
    let remote_big = container(remote).width(Length::Fill).height(Length::Fill);
    let own_small = container(own)
        .width(Length::Fixed(SELF_WIDTH))
        .height(Length::Fixed(SELF_HEIGHT));
    let stage = column![
        remote_big,
        row![Space::new().width(Length::Fill), own_small].align_y(Vertical::Center),
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    .height(Length::Fill);

    let [mic, camera] =
        view::media_buttons(tokens, state.local.mic_muted, state.local.camera_on, true);
    let controls = container(
        row![mic, camera, view::leave_button(tokens, true)]
            .spacing(tokens.space.x3)
            .align_y(Vertical::Center),
    )
    .width(Length::Fill)
    .center_x(Length::Fill);

    let canvas = colors.bg_canvas_default;
    container(
        column![
            view::encryption_label(state.encrypted, tokens),
            state_line(call, state.connected_since, tokens),
            stage,
            controls,
        ]
        .spacing(tokens.space.x3)
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .padding(tokens.space.x4)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(canvas.into()),
        ..container::Style::default()
    })
    .into()
}

/// The state line: Ringing, Connecting, or how long the call has connected.
fn state_line<'a>(
    call: &LegacyCallVm,
    connected_since: Option<Instant>,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let label = match call.state {
        LegacyCallState::Ringing | LegacyCallState::Inviting => t!("w16-voip-ringing"),
        LegacyCallState::Connecting => t!("w16-voip-connecting"),
        LegacyCallState::Connected => {
            let seconds = connected_since.map_or(0, |at| at.elapsed().as_secs());
            let duration = clock(seconds);
            t!("w16-voip-connected-for", duration = duration.as_str())
        }
        LegacyCallState::Ended(_) => String::new(),
    };
    text(label)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_primary)
        .into()
}

/// `seconds` as minutes and seconds, `mm:ss` (an hour or more counts minutes too).
fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn clock_counts_minutes_and_seconds() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(65), "01:05");
        assert_eq!(clock(3_601), "60:01");
    }
}

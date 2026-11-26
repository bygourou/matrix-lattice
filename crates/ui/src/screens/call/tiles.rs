//! The tiles of the in-call view: one per device in the call, this device first, in a grid of
//! `ceil(sqrt(n))` columns. A tile shows the camera image when there is one, else the avatar.

use iced::widget::image::Handle;
use iced::widget::{Space, column, container, image, row, text};
use iced::{Border, ContentFit, Element, Length};
use lattice_core::api::calls::{CallParticipantVm, VideoSource};

use super::{CallMessage, CallScreen};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::avatar::{self, Avatar};

/// The grid of the tiles: this device, then the remote participants by identity (this device is
/// never listed twice).
pub fn grid<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let mut tiles: Vec<Element<'a, CallMessage>> = vec![local_tile(state, tokens)];
    tiles.extend(
        state
            .participants
            .values()
            .filter(|participant| {
                state.own_identity.as_deref() != Some(participant.identity.as_str())
            })
            .map(|participant| participant_tile(state, participant, tokens)),
    );
    let columns = columns_for(tiles.len());
    let gap = tokens.space.x2;
    let mut rows: Vec<Element<'a, CallMessage>> = Vec::new();
    let mut tiles = tiles.into_iter();
    loop {
        let mut cells: Vec<Element<'a, CallMessage>> = tiles.by_ref().take(columns).collect();
        if cells.is_empty() {
            break;
        }
        // A short last row keeps the width of the others.
        while cells.len() < columns {
            cells.push(Space::new().width(Length::Fill).height(Length::Fill).into());
        }
        rows.push(row(cells).spacing(gap).height(Length::Fill).into());
    }
    column(rows)
        .spacing(gap)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The number of columns of a grid of `count` tiles: the square root, rounded up.
fn columns_for(count: usize) -> usize {
    ((count as f32).sqrt().ceil() as usize).max(1)
}

/// This device's tile: its own camera frame (the frame keyed by its identity), else the avatar of
/// its user, named "You". The device speaks when the speakers name its identity. Without the
/// identity (the app did not set it yet), the tile is the avatar.
fn local_tile<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let frame = local_frame(state);
    let speaking = state
        .own_identity
        .as_deref()
        .is_some_and(|identity| state.speakers.contains(identity));
    let name = t!("w8-call-you");
    let id = state
        .own_user
        .as_ref()
        .map_or(name.as_str(), |user| user.as_str());
    tile(tokens, frame, id, &name, state.local.mic_muted, speaking)
}

/// The camera frame of this device: the one keyed by its own identity. A frame of any other
/// identity is not this device's, and is drawn only on the tile of its participant.
pub(super) fn local_frame(state: &CallScreen) -> Option<&Handle> {
    let own = state.own_identity.as_deref()?;
    state
        .video
        .iter()
        .find(|(key, _)| key.source == VideoSource::Camera && key.participant.as_str() == own)
        .map(|(_, handle)| handle)
}

/// The tile of a remote participant: its camera frame, else its avatar, named by the localpart of
/// its user (or by its identity when the user is unknown).
fn participant_tile<'a>(
    state: &'a CallScreen,
    participant: &CallParticipantVm,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let frame = state
        .video
        .iter()
        .find(|(key, _)| {
            key.source == VideoSource::Camera && key.participant == participant.identity
        })
        .map(|(_, handle)| handle);
    let id = participant
        .user
        .as_ref()
        .map_or(participant.identity.as_str(), |user| user.as_str());
    let name = participant
        .user
        .as_ref()
        .and_then(|user| localpart(user.as_str()))
        .unwrap_or(participant.identity.as_str());
    let speaking = state.speakers.contains(&participant.identity);
    tile(tokens, frame, id, name, participant.mic_muted, speaking)
}

/// One tile: the picture (camera frame, or the avatar of `id` named `name`), the name, a muted
/// marker, and an accent border while the device speaks.
fn tile<'a>(
    tokens: &Tokens,
    frame: Option<&'a Handle>,
    id: &str,
    name: &str,
    muted: bool,
    speaking: bool,
) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let body: Element<'a, CallMessage> = match frame {
        Some(handle) => image(handle.clone())
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
        None => container(Avatar::new(id, Some(name)).size(avatar::LG).view())
            .width(Length::Fill)
            .height(Length::Fill)
            .center(Length::Fill)
            .into(),
    };

    let mut label = row![
        text(name.to_owned())
            .size(tokens.font.size_body_sm)
            .color(colors.text_primary)
    ]
    .spacing(tokens.space.x1);
    if muted {
        label = label.push(
            text(t!("w8-call-muted"))
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }

    let (fill, outline, width) = (
        colors.bg_subtle_primary,
        if speaking {
            colors.border_accent_primary
        } else {
            colors.border_interactive_secondary
        },
        if speaking { 2.0 } else { 1.0 },
    );
    let radius = tokens.radius.md;
    container(column![body, label].spacing(tokens.space.x1))
        .padding(tokens.space.x1)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: outline,
                width,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// The localpart of a Matrix user ID (`@user:server` gives `user`).
fn localpart(user_id: &str) -> Option<&str> {
    let local = user_id
        .strip_prefix('@')
        .unwrap_or(user_id)
        .split(':')
        .next()?;
    (!local.is_empty()).then_some(local)
}

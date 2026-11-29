//! The tiles of the in-call view: one per device in the call, this device first. The grid shows
//! them all in `ceil(sqrt(n))` columns; the spotlight shows the focused one large, the others in a
//! strip below it. A tile shows the video when there is one (the screen share of the focused device
//! in the spotlight, else its camera), else the avatar. A device that shares its screen (this one
//! included) has a second tile for the share, right after its camera tile.

use crate::theme::fonts::text;
use iced::widget::image::Handle;
use iced::widget::scrollable::{self, Scrollable};
use iced::widget::{Space, column, container, image, row};
use iced::{Border, ContentFit, Element, Length};
use lattice_core::api::calls::VideoSource;

use super::{CallMessage, CallScreen};
use crate::t;
use crate::theme::Tokens;
use crate::widgets::avatar::{self, Avatar};
use crate::widgets::button;
use crate::widgets::scroll;

/// Height of the strip of the spotlight, in px.
const STRIP_HEIGHT: f32 = 120.0;
/// Width of a tile of the strip, in px.
const STRIP_TILE_WIDTH: f32 = 160.0;

/// The grid of the tiles: every device of [`order`], in `ceil(sqrt(n))` columns.
pub fn grid<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let tiles: Vec<Element<'a, CallMessage>> = order(state)
        .into_iter()
        .map(|slot| slot_tile(state, slot, tokens))
        .collect();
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

/// The spotlight: the focused device ([`spotlight_focus`]) large, the others in a strip below it,
/// scrolled sideways when they do not fit.
pub fn spotlight<'a>(state: &'a CallScreen, tokens: &Tokens) -> Element<'a, CallMessage> {
    let focus = spotlight_focus(state);
    let gap = tokens.space.x2;
    let stage = tile_for(state, focus.as_deref(), tokens, true);
    let mut children: Vec<Element<'a, CallMessage>> = vec![
        container(stage)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    ];
    let cells: Vec<Element<'a, CallMessage>> = order(state)
        .into_iter()
        // The stage already shows the share of the focus.
        .filter(|slot| slot.identity != focus.as_deref())
        .map(|slot| {
            container(slot_tile(state, slot, tokens))
                .width(Length::Fixed(STRIP_TILE_WIDTH))
                .height(Length::Fixed(STRIP_HEIGHT))
                .into()
        })
        .collect();
    if !cells.is_empty() {
        children.push(
            Scrollable::new(row(cells).spacing(gap))
                .direction(scrollable::Direction::Horizontal(scroll::bar()))
                .width(Length::Fill)
                .height(Length::Fixed(STRIP_HEIGHT))
                .into(),
        );
    }
    column(children)
        .spacing(gap)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The device the spotlight shows, by LiveKit identity: the pinned one while it is in the call;
/// else the first remote participant that speaks; else the first remote participant that shares its
/// screen; else the first remote participant; else this device. `None` only when this device has no
/// identity yet and is alone.
pub fn spotlight_focus(state: &CallScreen) -> Option<String> {
    let own = state.own_identity.as_deref();
    let remote =
        |identity: &str| own != Some(identity) && state.participants.contains_key(identity);
    if let Some(pinned) = state.pinned.as_deref()
        && (own == Some(pinned) || state.participants.contains_key(pinned))
    {
        return Some(pinned.to_owned());
    }
    let sharing = |identity: &str| {
        state.video.keys().any(|key| {
            key.source == VideoSource::Screenshare && key.participant.as_str() == identity
        })
    };
    let speaker = state.speakers.iter().find(|id| remote(id.as_str()));
    let sharer = state
        .participants
        .keys()
        .find(|id| remote(id.as_str()) && sharing(id.as_str()));
    let first = state.participants.keys().find(|id| remote(id.as_str()));
    speaker
        .or(sharer)
        .or(first)
        .cloned()
        .or_else(|| own.map(str::to_owned))
}

/// One tile of the grid or of the strip: the camera of a device, or its screen share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot<'a> {
    /// The LiveKit identity of the device (`None`: this device, while its identity is not set).
    pub(super) identity: Option<&'a str>,
    /// Whether this is the screen share of the device rather than its camera.
    pub(super) screen: bool,
}

/// Whether the device `identity` has a screen share frame: a screen track is published (this device)
/// or subscribed (a remote one). The tile goes with the frame when the track goes.
fn has_share(state: &CallScreen, identity: Option<&str>) -> bool {
    identity.is_some_and(|identity| {
        state.video.keys().any(|key| {
            key.source == VideoSource::Screenshare && key.participant.as_str() == identity
        })
    })
}

/// The tiles of the grid and of the strip: this device first (`None` while its identity is not
/// set), then the remote participants by identity; after the camera tile of a device that shares its
/// screen comes its share tile. This device is never listed twice.
pub(super) fn order(state: &CallScreen) -> Vec<Slot<'_>> {
    let own = state.own_identity.as_deref();
    std::iter::once(own)
        .chain(
            state
                .participants
                .values()
                .map(|participant| participant.identity.as_str())
                .filter(|identity| Some(*identity) != own)
                .map(Some),
        )
        .flat_map(|identity| {
            let camera = Slot {
                identity,
                screen: false,
            };
            let share = has_share(state, identity).then_some(Slot {
                identity,
                screen: true,
            });
            std::iter::once(camera).chain(share)
        })
        .collect()
}

/// The tile of `slot`: a device's camera tile (pins it), or its share tile.
fn slot_tile<'a>(
    state: &'a CallScreen,
    slot: Slot<'a>,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    if slot.screen {
        share_tile(state, slot.identity, tokens)
    } else {
        tile_for(state, slot.identity, tokens, false)
    }
}

/// The tile of the screen share of `identity`: the shared picture, named "Your screen" for this
/// device and "<name>'s screen" for a remote one. Not muted, never speaking, no pin press.
fn share_tile<'a>(
    state: &'a CallScreen,
    identity: Option<&str>,
    tokens: &Tokens,
) -> Element<'a, CallMessage> {
    let who = person(state, identity);
    let own = identity.is_none() || identity == state.own_identity.as_deref();
    let name = if own {
        t!("w8-call-your-screen")
    } else {
        t!("w8-call-screen-tile", name = who.name.as_str())
    };
    tile(
        tokens,
        screen_frame(state, identity),
        &who.id,
        &name,
        false,
        false,
    )
}

/// The newest screen share frame of the device `key`, and nothing else (no camera fallback).
fn screen_frame<'a>(state: &'a CallScreen, key: Option<&str>) -> Option<&'a Handle> {
    let key = key?;
    state
        .video
        .iter()
        .find(|(frame, _)| {
            frame.source == VideoSource::Screenshare && frame.participant.as_str() == key
        })
        .map(|(_, handle)| handle)
}

/// The number of columns of a grid of `count` tiles: the square root, rounded up.
fn columns_for(count: usize) -> usize {
    ((count as f32).sqrt().ceil() as usize).max(1)
}

/// The tile of the device `identity` (`None`: this device, while its identity is not set). A tile
/// of a device with an identity is a button that pins it. `share` takes the screen share of the
/// device as its picture when it has one (the spotlight's focus).
pub(super) fn tile_for<'a>(
    state: &'a CallScreen,
    identity: Option<&str>,
    tokens: &Tokens,
    share: bool,
) -> Element<'a, CallMessage> {
    let who = person(state, identity);
    let body = tile_of(state, &who, tokens, share);
    match who.key {
        Some(key) => button::labelled(
            button::content(body, Some(CallMessage::Pin(Some(key))))
                .width(Length::Fill)
                .height(Length::Fill),
            &t!("w8-call-pin-tile", name = who.name.as_str()),
        ),
        None => body,
    }
}

/// The tile of `identity` without the pin press: the picture and the name. The card of the
/// picture-in-picture uses it, its own press returns to the call.
pub(super) fn plain_tile<'a>(
    state: &'a CallScreen,
    identity: Option<&str>,
    tokens: &Tokens,
    share: bool,
) -> Element<'a, CallMessage> {
    tile_of(state, &person(state, identity), tokens, share)
}

/// What a tile shows of a device.
struct Person {
    /// The LiveKit identity of the device, when it has one: the key of its frames and its pin.
    key: Option<String>,
    /// The ID its avatar is drawn from.
    id: String,
    /// The name on the tile.
    name: String,
    /// Whether its microphone is muted.
    muted: bool,
    /// Whether it speaks.
    speaking: bool,
}

/// What a tile of `identity` shows (`None` or this device's own identity: this device).
fn person(state: &CallScreen, identity: Option<&str>) -> Person {
    let own = state.own_identity.as_deref();
    match identity {
        Some(identity) if Some(identity) != own => remote_person(state, identity),
        _ => self_person(state),
    }
}

/// This device: its avatar of its user, named "You". It speaks when the speakers name its identity.
fn self_person(state: &CallScreen) -> Person {
    let own = state.own_identity.as_deref();
    let name = t!("w8-call-you");
    let id = state
        .own_user
        .as_ref()
        .map_or_else(|| name.clone(), |user| user.as_str().to_owned());
    Person {
        key: own.map(str::to_owned),
        id,
        name,
        muted: state.local.mic_muted,
        speaking: own.is_some_and(|own| state.speakers.contains(own)),
    }
}

/// A remote participant: its avatar of its user, named by the localpart of its user (or by its
/// identity when the user is unknown).
fn remote_person(state: &CallScreen, identity: &str) -> Person {
    let speaking = state.speakers.contains(identity);
    match state.participants.get(identity) {
        Some(participant) => {
            let id = participant
                .user
                .as_ref()
                .map_or(identity, |user| user.as_str());
            let name = participant
                .user
                .as_ref()
                .and_then(|user| localpart(user.as_str()))
                .unwrap_or(identity);
            Person {
                key: Some(identity.to_owned()),
                id: id.to_owned(),
                name: name.to_owned(),
                muted: participant.mic_muted,
                speaking,
            }
        }
        // The device left while the view was built: its tile keeps its identity as name.
        None => Person {
            key: Some(identity.to_owned()),
            id: identity.to_owned(),
            name: identity.to_owned(),
            muted: false,
            speaking,
        },
    }
}

/// The picture of a device, as [`tile`] draws it.
fn tile_of<'a>(
    state: &'a CallScreen,
    who: &Person,
    tokens: &Tokens,
    share: bool,
) -> Element<'a, CallMessage> {
    tile(
        tokens,
        frame_for(state, who.key.as_deref(), share),
        &who.id,
        &who.name,
        who.muted,
        who.speaking,
    )
}

/// The camera frame of this device, by its own identity (the lobby's preview, the tests).
pub(super) fn local_frame(state: &CallScreen) -> Option<&Handle> {
    frame_for(state, state.own_identity.as_deref(), false)
}

/// The newest frame of the device `key` (a LiveKit identity): its screen share when `share` is set
/// and it shares one, else its camera.
pub(super) fn frame_for<'a>(
    state: &'a CallScreen,
    key: Option<&str>,
    share: bool,
) -> Option<&'a Handle> {
    let key = key?;
    let video = &state.video;
    let find = |source: VideoSource| {
        video
            .iter()
            .find(|(frame, _)| frame.source == source && frame.participant.as_str() == key)
            .map(|(_, handle)| handle)
    };
    if share {
        find(VideoSource::Screenshare).or_else(|| find(VideoSource::Camera))
    } else {
        find(VideoSource::Camera)
    }
}

/// One tile: the picture (camera frame, or the avatar of `id` named `name`), the name, a muted
/// marker, and an accent border while the device speaks.
pub(super) fn tile<'a>(
    tokens: &Tokens,
    frame: Option<&'a Handle>,
    id: &str,
    name: &str,
    muted: bool,
    speaking: bool,
) -> Element<'a, CallMessage> {
    let colors = &tokens.colors;
    let body: Element<'a, CallMessage> = match frame {
        // Contain: an image widget ignores the clip of its container, so a frame must fit its box
        // (Cover would paint past the tile over its label and the controls).
        Some(handle) => container(
            image(handle.clone())
                .content_fit(ContentFit::Contain)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into(),
        None => {
            // The avatar's disc is dark in the dark theme, close to the tile's fill: a ring in the
            // interactive border token keeps its edge visible. The padding keeps the ring outside the
            // disc: a border is painted under its content.
            let ring = colors.border_interactive_primary;
            let radius = tokens.radius.full;
            let disc = container(Avatar::new(id, Some(name)).size(avatar::LG).view())
                .padding(1.0)
                .style(move |_| container::Style {
                    border: Border {
                        color: ring,
                        width: 1.0,
                        radius: radius.into(),
                    },
                    ..container::Style::default()
                });
            container(disc)
                .width(Length::Fill)
                .height(Length::Fill)
                .center(Length::Fill)
                .into()
        }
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

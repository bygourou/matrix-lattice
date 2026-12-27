//! The video view (M2b): a video of the timeline opened full-window over the app. It shows a
//! spinner while the app fetches the file, plays it with [`VideoPlayer`] under its controls, and
//! shows a failure when the file cannot be fetched or played. The header names the video and
//! has the lightbox's Save and Close buttons.
//!
//! The view fetches nothing: the app asks the core for the full file, and hands the cache file
//! (or the bytes) to [`VideoView::ready`]. The view keeps the player, so dropping the view stops
//! the playback.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use core_api::RequestId;
use core_api::media::MediaRef;
use iced::widget::image::Handle;
use iced::widget::{Space, button, column, container, image, opaque, row, stack};
use iced::{Background, Border, Color, ContentFit, Element, Length};

use super::{ControlMessage, VideoPlayer, VideoStatus, controls};
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::accessible;
use crate::widgets::icon::{self, Icon};
use crate::widgets::spinner;
use crate::widgets::time::{ClockFormat, full_timestamp, local_zone};
use crate::widgets::tooltip::{Position, tooltip};

/// The size of the icons of the top bar (logical px).
const ICON: f32 = 20.0;

/// Size of the spinner shown while the video loads (logical px).
const SPINNER: f32 = 32.0;

/// Opacity of the scrim behind the video: near-opaque, so the chat behind does not show.
const SCRIM_ALPHA: f32 = 0.9;

/// Opacity of a button's background when it is hovered or pressed.
const HOVER_ALPHA: f32 = 0.3;

/// How long the view keeps ticking while the video is paused, after it is ready and after a seek:
/// the first frame, and the frame after a seek, arrive a moment later.
const SETTLE: Duration = Duration::from_secs(1);

/// The video a view plays: the full file, and what the header shows.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoClip {
    /// The full file (not the poster).
    pub source: MediaRef,
    /// The name it is saved under.
    pub name: String,
    /// The sender's name, as the timeline shows it.
    pub sender: String,
    /// When it was sent, in ms since the epoch.
    pub timestamp_ms: u64,
}

/// Messages of the video view.
#[derive(Debug, Clone)]
pub enum VideoViewMessage {
    /// Close the view. The app closes its overlay.
    Close,
    /// Save the file. The app asks where to save it.
    Save,
    /// A control of the player: play or pause, seek, mute.
    Control(ControlMessage),
}

/// A player opened off the UI thread, on its way to the view. It is `Clone` so it can travel in a
/// message; the view takes the player out once, the other copies get nothing.
#[derive(Clone)]
pub struct SharedPlayer(Arc<Mutex<Option<VideoPlayer>>>);

impl SharedPlayer {
    /// Wraps a player that has just been opened.
    pub fn new(player: VideoPlayer) -> Self {
        Self(Arc::new(Mutex::new(Some(player))))
    }

    /// Takes the player out. `None` once it has been taken, or if the lock is poisoned.
    pub fn take(&self) -> Option<VideoPlayer> {
        self.0.lock().ok().and_then(|mut slot| slot.take())
    }
}

impl fmt::Debug for SharedPlayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedPlayer").finish_non_exhaustive()
    }
}

/// Where the video is.
enum Phase {
    /// Waiting for the file.
    Loading,
    /// The player is open: the status the controls show, and the last frame.
    Ready {
        player: Box<VideoPlayer>,
        status: VideoStatus,
        frame: Option<Handle>,
    },
    /// The file could not be fetched, or the player could not open or play it.
    Failed,
}

/// A video opened full-window. Its file is fetched under `request`: only the answers to that
/// request are applied.
pub struct VideoView {
    clip: VideoClip,
    request: RequestId,
    phase: Phase,
    /// The account's clock: 12-hour when set, else 24-hour.
    twelve_hour: bool,
    /// Until this instant the view ticks even while the video is paused.
    settle_until: Option<Instant>,
}

impl fmt::Debug for VideoView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phase = match self.phase {
            Phase::Loading => "loading",
            Phase::Ready { .. } => "ready",
            Phase::Failed => "failed",
        };
        f.debug_struct("VideoView")
            .field("request", &self.request)
            .field("phase", &phase)
            .finish_non_exhaustive()
    }
}

impl VideoView {
    /// A view of `clip`, waiting for the full file of request `request`.
    pub fn new(clip: VideoClip, request: RequestId) -> Self {
        Self {
            clip,
            request,
            phase: Phase::Loading,
            twelve_hour: false,
            settle_until: None,
        }
    }

    /// Shows the date in the account's clock: 12-hour when `twelve_hour`, else 24-hour.
    pub fn with_twelve_hour(mut self, twelve_hour: bool) -> Self {
        self.twelve_hour = twelve_hour;
        self
    }

    /// The request of the full file.
    pub fn request(&self) -> RequestId {
        self.request
    }

    /// The video the view shows.
    pub fn clip(&self) -> &VideoClip {
        &self.clip
    }

    /// Whether the file could not be fetched or played.
    pub fn is_failed(&self) -> bool {
        matches!(self.phase, Phase::Failed)
    }

    /// The status the controls show, `None` until the player is open.
    pub fn status(&self) -> Option<VideoStatus> {
        match &self.phase {
            Phase::Ready { status, .. } => Some(*status),
            Phase::Loading | Phase::Failed => None,
        }
    }

    /// The player is opened (off the UI thread, by the app) on the fetched file: the view shows it,
    /// paused on its first frame, or the failure. A player that could not open (this build has no
    /// video playback, or the file is not a video) is the failure.
    pub fn opened(&mut self, result: Result<VideoPlayer, String>) {
        self.phase = match result {
            Ok(player) => {
                self.settle_until = Some(Instant::now() + SETTLE);
                Phase::Ready {
                    player: Box::new(player),
                    status: VideoStatus::default(),
                    frame: None,
                }
            }
            Err(error) => {
                tracing::warn!(%error, "video could not be opened");
                Phase::Failed
            }
        };
    }

    /// The file could not be fetched: shows the failure.
    pub fn failed(&mut self) {
        self.phase = Phase::Failed;
    }

    /// Reads the player: its status, its last frame, and whether it stopped with an error (which
    /// shows the failure). Called while the video plays, and after each control.
    pub fn tick(&mut self) {
        let Phase::Ready {
            player,
            status,
            frame,
        } = &mut self.phase
        else {
            return;
        };
        *status = player.status();
        if let Some(handle) = player.frame() {
            *frame = Some(handle);
        }
        if let Some(error) = player.error().map(str::to_owned) {
            tracing::warn!(%error, "video playback stopped");
            self.phase = Phase::Failed;
        }
    }

    /// Whether the view must tick: while the video plays, and for a moment after it is ready and
    /// after a seek.
    pub fn needs_tick(&self) -> bool {
        match &self.phase {
            Phase::Ready { status, .. } => {
                status.playing
                    || self
                        .settle_until
                        .is_some_and(|until| Instant::now() < until)
            }
            Phase::Loading | Phase::Failed => false,
        }
    }

    /// Pauses the video if it plays.
    pub fn pause(&mut self) {
        if matches!(&self.phase, Phase::Ready { status, .. } if status.playing) {
            self.update(VideoViewMessage::Control(ControlMessage::TogglePlay));
        }
    }

    /// Applies a message of the view. A control goes to the player, then the status is read again.
    /// Close and Save are the app's: they change nothing here.
    pub fn update(&mut self, message: VideoViewMessage) {
        let VideoViewMessage::Control(control) = message else {
            return;
        };
        let Phase::Ready { player, .. } = &mut self.phase else {
            return;
        };
        if matches!(control, ControlMessage::Seek(_)) {
            self.settle_until = Some(Instant::now() + SETTLE);
        }
        player.apply(control);
        self.tick();
    }

    /// The video over a scrim, with the header and, once the player is open, the controls.
    pub fn view(&self) -> Element<'_, VideoViewMessage> {
        let tokens = theme::active();
        let chrome = Chrome::of(&tokens);
        let media: Element<'_, VideoViewMessage> = match &self.phase {
            Phase::Loading => centred(column![
                spinner::spinner_static(SPINNER),
                text(t!("w10-video-loading"))
                    .size(tokens.font.size_body_md)
                    .color(chrome.secondary),
            ]),
            Phase::Failed => centred(
                text(t!("w10-video-failed"))
                    .size(tokens.font.size_body_md)
                    .color(chrome.secondary),
            ),
            Phase::Ready {
                frame: Some(handle),
                ..
            } => centred(
                image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ),
            Phase::Ready { frame: None, .. } => centred(spinner::spinner_static(SPINNER)),
        };
        let mut layers: Vec<Element<'_, VideoViewMessage>> = vec![media];
        // The header floats over the video: opaque to the pointer, the rest of its layer is empty.
        let header = opaque(container(self.header(&tokens, chrome)).width(Length::Fill));
        layers.push(
            column![header, Space::new().height(Length::Fill)]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        );
        // The controls sit on a panel of the theme's background, so their colours read in both themes.
        if let Phase::Ready { status, .. } = &self.phase {
            let panel = theme_panel(&tokens);
            layers.push(
                column![
                    Space::new().height(Length::Fill),
                    opaque(panel(controls(status, VideoViewMessage::Control))),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            );
        }
        let scrim = chrome.scrim;
        opaque(
            container(stack(layers).width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(scrim)),
                    ..container::Style::default()
                }),
        )
    }

    /// The name, sender and date of the video, and the Save and Close buttons.
    fn header(&self, tokens: &Tokens, chrome: Chrome) -> Element<'_, VideoViewMessage> {
        let when = full_timestamp(self.clip.timestamp_ms, &local_zone(), self.clock());
        let who = column![
            text(self.clip.name.clone())
                .size(tokens.font.size_body_md)
                .color(chrome.foreground),
            text(self.clip.sender.clone())
                .size(tokens.font.size_body_sm)
                .color(chrome.secondary),
            text(when)
                .size(tokens.font.size_body_sm)
                .color(chrome.secondary),
        ];
        let buttons = row![
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-save"),
                VideoViewMessage::Save,
                Icon::Download,
            ),
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-close"),
                VideoViewMessage::Close,
                Icon::Close,
            ),
        ]
        .spacing(tokens.space.x2)
        .align_y(iced::Alignment::Center);
        row![who, Space::new().width(Length::Fill), buttons]
            .align_y(iced::Alignment::Center)
            .padding(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }

    /// The clock the date is written in.
    fn clock(&self) -> ClockFormat {
        if self.twelve_hour {
            ClockFormat::H12
        } else {
            ClockFormat::H24
        }
    }
}

/// The colours of the video view. It is always a dark scrim with light content, in both themes:
/// the scrim is the darkest gray of the theme (the lightest one in the dark theme, whose grays
/// are inverted), and the content is its opposite.
#[derive(Debug, Clone, Copy)]
struct Chrome {
    scrim: Color,
    foreground: Color,
    secondary: Color,
}

impl Chrome {
    fn of(tokens: &Tokens) -> Self {
        let colors = &tokens.colors;
        let bg = colors.theme_bg;
        let dark = (bg.r + bg.g + bg.b) / 3.0 < 0.5;
        let (scrim, foreground, secondary) = if dark {
            (colors.gray_100, colors.gray_1400, colors.gray_1000)
        } else {
            (colors.gray_1400, colors.gray_100, colors.gray_400)
        };
        Self {
            scrim: Color {
                a: SCRIM_ALPHA,
                ..scrim
            },
            foreground,
            secondary,
        }
    }
}

/// A button of the header, in the view's colours. Its tooltip is `label`, which is also its
/// accessible name.
fn control<'a>(
    tokens: &Tokens,
    chrome: Chrome,
    label: &str,
    message: VideoViewMessage,
    glyph: Icon,
) -> Element<'a, VideoViewMessage> {
    let colour = chrome.foreground;
    let hover = Color {
        a: HOVER_ALPHA,
        ..chrome.secondary
    };
    let radius = tokens.radius.md;
    let trigger = button(icon::icon(glyph, ICON, colour))
        .padding(tokens.space.x2)
        .on_press(message)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                button::Status::Hovered | button::Status::Pressed => Some(Background::Color(hover)),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style {
                background,
                text_color: colour,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    tooltip(
        accessible::labelled(trigger, label),
        label,
        Position::Bottom,
    )
}

/// The panel that holds the controls: the theme's background, rounded, with the padding of a
/// bar. It returns the panel around its content.
fn theme_panel<'a>(
    tokens: &Tokens,
) -> impl Fn(Element<'a, VideoViewMessage>) -> Element<'a, VideoViewMessage> {
    let background = tokens.colors.theme_bg;
    let radius = tokens.radius.md;
    let padding = tokens.space.x4;
    move |content| {
        container(content)
            .padding(padding)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(background)),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }
}

/// A layer that centres its content over the whole area.
fn centred<'a>(content: impl Into<Element<'a, VideoViewMessage>>) -> Element<'a, VideoViewMessage> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use core_api::MxcUri;

    use super::*;

    fn clip() -> VideoClip {
        VideoClip {
            source: MediaRef {
                uri: MxcUri::from("mxc://example.org/clip"),
                source_json: "{}".to_owned(),
            },
            name: "clip.webm".to_owned(),
            sender: "Ada".to_owned(),
            timestamp_ms: 1_700_000_000_000,
        }
    }

    fn request() -> RequestId {
        RequestId::next()
    }

    #[test]
    fn a_new_view_waits_for_its_file() {
        let view = VideoView::new(clip(), request());
        assert!(!view.is_failed());
        assert_eq!(view.status(), None);
        assert!(!view.needs_tick());
        assert_eq!(view.clip().name, "clip.webm");
    }

    #[test]
    fn a_fetch_failure_shows_the_failure() {
        let mut view = VideoView::new(clip(), request());
        view.failed();
        assert!(view.is_failed());
        assert!(!view.needs_tick());
    }

    #[test]
    fn a_failed_open_shows_the_failure() {
        let mut view = VideoView::new(clip(), request());
        view.opened(Err(
            "video playback is not available in this build".to_owned()
        ));
        assert!(view.is_failed());
        assert_eq!(view.status(), None);
        assert!(!view.needs_tick());
    }

    #[cfg(not(feature = "video"))]
    #[test]
    fn video_view_opened_without_feature_fails() {
        use super::super::VideoSource;
        let mut view = VideoView::new(clip(), request());
        view.opened(VideoPlayer::open(VideoSource::File(
            std::path::PathBuf::from("/clip.webm"),
        )));
        assert!(view.is_failed());
        assert_eq!(view.status(), None);
        assert!(!view.needs_tick());
    }

    #[test]
    fn the_view_renders_in_each_phase() {
        let mut view = VideoView::new(clip(), request());
        let _ = view.view();
        view.failed();
        let _ = view.view();
        let _ = VideoView::new(clip(), request())
            .with_twelve_hour(true)
            .view();
    }

    #[test]
    fn the_debug_of_a_view_hides_the_clip() {
        let view = VideoView::new(clip(), request());
        let shown = format!("{view:?}");
        assert!(shown.contains("loading"));
        assert!(!shown.contains("clip.webm"));
    }
}

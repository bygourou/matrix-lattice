//! The image lightbox (W11, F52): a picture opened full-window over the app, at its full
//! resolution, fitted to the window when it opens.
//!
//! - Zoom: the mouse wheel (about the cursor), `+` and `-`, and the buttons (about the centre).
//!   The zoom goes from the fit scale to [`MAX_SCALE`]; a picture smaller than the window is not
//!   enlarged by the fit.
//! - Pan: a drag, when the picture is larger than the window. The pan is clamped so the picture
//!   never leaves the window while it is larger than it.
//! - Double-click toggles between fit and 100%.
//! - Turn: the buttons and `r` turn the picture a quarter turn, about its centre. The zoom and
//!   the pan are kept; a new lightbox starts unturned.
//! - A click outside the picture, Escape and the close button close it (the app's overlay).
//!
//! The state is pure data plus the zoom and pan math ([`View`]); the widget only draws it and
//! turns the pointer into [`Message`]s. The screen does not fetch: the app asks the core for the
//! full file, and hands the bytes (or the cache path) to [`Lightbox::decode`] or
//! [`Lightbox::read`], which decode on the blocking pool.
//!
//! The picture is drawn with the frames of [`Player`], so a GIF or WebP plays; the app ticks it
//! only while [`Lightbox::is_animated`].

use std::f32::consts::FRAC_PI_2;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::advanced::image::Image;
use iced::keyboard::{self, Key};
use iced::widget::canvas::{self, Canvas};
use iced::widget::image::Handle;
use iced::widget::{Space, button, column, container, opaque, row, stack, text};
use iced::{
    Background, Border, Color, Element, Length, Point, Radians, Rectangle, Size, Task, Vector,
    mouse, window,
};
use image::ImageReader;
use lattice_core::api::RequestId;
use lattice_core::api::media::MediaRef;

use super::animation::{Frame, Player};
use super::blurhash;
use super::image::decode_picture;
use crate::screens::message_dialogs::MessageRef;
use crate::t;
use crate::theme::{self, Tokens};
use crate::widgets::accessible;
use crate::widgets::icon::{self, Icon};
use crate::widgets::spinner;
use crate::widgets::time::{ClockFormat, full_timestamp, local_zone};
use crate::widgets::tooltip::{Position, tooltip};

/// The zoom of one press of `+` or `-`, of a button, and of one notch of the wheel.
pub const ZOOM_STEP: f32 = 1.25;

/// The largest zoom: eight screen pixels per picture pixel.
pub const MAX_SCALE: f32 = 8.0;

/// Two presses this close in time and in distance (logical px) are a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const DOUBLE_CLICK_DISTANCE: f32 = 6.0;

/// Wheel lines per notch: a touchpad's pixel deltas are scaled to the same zoom.
const PIXELS_PER_NOTCH: f32 = 50.0;

/// Glyph size of the top bar's icons (logical px).
const ICON: f32 = 20.0;

/// Size of the spinner shown while the picture loads (logical px).
const SPINNER: f32 = 32.0;

/// Opacity of the scrim behind the picture: near-opaque, so the chat behind does not show.
const SCRIM_ALPHA: f32 = 0.9;

/// Opacity of a control's background when it is hovered or pressed.
const HOVER_ALPHA: f32 = 0.3;

/// The colours of the lightbox. It is always a dark scrim with light content, in both themes:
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

/// Where the picture is shown: `scale` is the on-screen size of a picture pixel (1.0 is 100%),
/// `pan` the offset of the picture's centre from the centre of the picture area, in px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub scale: f32,
    pub pan: Vector,
}

/// The picture a lightbox shows: the full file, and what the header shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// The full file (not the thumbnail).
    pub source: MediaRef,
    /// The name it is saved under.
    pub name: String,
    /// The sender's name, as the timeline shows it.
    pub sender: String,
    /// When it was sent, in ms since the epoch.
    pub timestamp_ms: u64,
    /// The declared size in pixels, when the event has both sides. Sizes the placeholder.
    pub declared: Option<(u32, u32)>,
    /// The blurhash of the picture, shown until it is decoded.
    pub blurhash: Option<String>,
    /// The frame the timeline shows, scaled to the picture area until the full file is decoded.
    /// Preferred to the blurhash as the placeholder.
    pub preview: Option<Handle>,
    /// The message to forward, when the picture is a remote event. The top bar offers Forward
    /// only when it is set.
    pub forward: Option<MessageRef>,
}

/// A picture decoded off the UI thread: its frames and its size in pixels.
#[derive(Clone)]
pub struct Decoded {
    player: Player,
    natural: (u32, u32),
}

impl Decoded {
    /// The decoded picture of `natural` pixels, made of `player`'s frames.
    pub fn new(player: Player, natural: (u32, u32)) -> Self {
        Self { player, natural }
    }
}

// The frames are not printed: a log line with a whole animation would be useless.
impl std::fmt::Debug for Decoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("lightbox::Decoded")
            .field("natural", &self.natural)
            .field("animated", &self.player.is_animated())
            .finish()
    }
}

/// Where the picture stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the full file, or for its decode. The placeholder is shown.
    Loading,
    /// The picture is decoded and shown.
    Ready,
    /// The file could not be fetched or decoded.
    Failed,
}

/// Messages of the lightbox.
#[derive(Clone)]
pub enum Message {
    /// Close the lightbox. The app closes its overlay.
    Close,
    /// Save the picture. The app runs the save path with its [`Picture`].
    Save,
    /// Forward the picture's message. The app closes the lightbox and opens the forward dialog.
    Forward,
    /// Turn the picture a quarter turn counter-clockwise.
    RotateLeft,
    /// Turn the picture a quarter turn clockwise.
    RotateRight,
    ZoomIn,
    ZoomOut,
    /// The whole picture in the window.
    Fit,
    /// Fit when zoomed, else 100%.
    ToggleFit,
    /// The wheel: zoom by `factor` about `at`, relative to the centre of the picture area.
    Zoom {
        at: Vector,
        factor: f32,
    },
    /// A drag: move the picture by this many px.
    Pan(Vector),
    /// The size of the picture area, in logical px.
    Viewport(Size),
    /// The decode of request `request` answered. `None` when the picture does not decode.
    Decoded {
        request: RequestId,
        decoded: Option<Decoded>,
    },
    /// The fetch of request `request` failed.
    Failed(RequestId),
    /// An animation frame, at this instant.
    Tick(Instant),
}

// The decoded frames are not printed.
impl std::fmt::Debug for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Close => write!(f, "Close"),
            Self::Save => write!(f, "Save"),
            Self::Forward => write!(f, "Forward"),
            Self::RotateLeft => write!(f, "RotateLeft"),
            Self::RotateRight => write!(f, "RotateRight"),
            Self::ZoomIn => write!(f, "ZoomIn"),
            Self::ZoomOut => write!(f, "ZoomOut"),
            Self::Fit => write!(f, "Fit"),
            Self::ToggleFit => write!(f, "ToggleFit"),
            Self::Zoom { at, factor } => f
                .debug_struct("Zoom")
                .field("at", at)
                .field("factor", factor)
                .finish(),
            Self::Pan(delta) => f.debug_tuple("Pan").field(delta).finish(),
            Self::Viewport(size) => f.debug_tuple("Viewport").field(size).finish(),
            Self::Decoded { request, decoded } => f
                .debug_struct("Decoded")
                .field("request", request)
                .field("decoded", &decoded.is_some())
                .finish(),
            Self::Failed(request) => f.debug_tuple("Failed").field(request).finish(),
            Self::Tick(now) => f.debug_tuple("Tick").field(now).finish(),
        }
    }
}

/// The lightbox of one picture: its request, its load and its zoom.
pub struct Lightbox {
    picture: Picture,
    /// The request of the full file. Only its answers are applied.
    request: RequestId,
    load: Load,
    /// Shown until the decode ends: the blurhash of the picture, when there is one.
    placeholder: Option<Handle>,
    /// The size of the picture area, once the widget has drawn (or a pointer event came).
    viewport: Option<Size>,
    /// The zoom and the pan, once the user changed them. `None` is the fit.
    view: Option<View>,
    /// The quarter turns clockwise of the picture, from 0 to 3. Kept by the zoom and the pan;
    /// a new lightbox starts unturned.
    quarter_turns: u8,
    /// The last animation frame applied.
    last_tick: Option<Instant>,
    /// The account's clock: 12-hour when set, else 24-hour.
    twelve_hour: bool,
}

enum Load {
    Loading,
    Ready(Decoded),
    Failed,
}

impl Lightbox {
    /// A lightbox of `picture`, waiting for the full file of request `request`.
    pub fn new(picture: Picture, request: RequestId) -> Self {
        let placeholder = picture
            .preview
            .clone()
            .or_else(|| picture.blurhash.as_deref().and_then(blurhash::placeholder));
        Self {
            picture,
            request,
            load: Load::Loading,
            placeholder,
            viewport: None,
            view: None,
            quarter_turns: 0,
            last_tick: None,
            twelve_hour: false,
        }
    }

    /// Shows the date in the account's clock: 12-hour when `twelve_hour`, else 24-hour.
    pub fn with_twelve_hour(mut self, twelve_hour: bool) -> Self {
        self.twelve_hour = twelve_hour;
        self
    }

    /// The clock the date is written in.
    fn clock(&self) -> ClockFormat {
        if self.twelve_hour {
            ClockFormat::H12
        } else {
            ClockFormat::H24
        }
    }

    /// The picture shown.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// The request of the full file.
    pub fn request(&self) -> RequestId {
        self.request
    }

    /// Where the picture stands.
    pub fn status(&self) -> Status {
        match self.load {
            Load::Loading => Status::Loading,
            Load::Ready(_) => Status::Ready,
            Load::Failed => Status::Failed,
        }
    }

    /// Whether the picture is an animation that moves: the app ticks it only then.
    pub fn is_animated(&self) -> bool {
        matches!(&self.load, Load::Ready(decoded) if decoded.player.is_animated())
    }

    /// The zoom and the pan as the picture is drawn in a picture area of `size`.
    pub fn shown(&self, size: Size) -> Option<View> {
        let natural = self.natural()?;
        Some(shown(self.view, natural, size))
    }

    /// Decodes the bytes of the full file of `request`, on the blocking pool.
    pub fn decode(request: RequestId, bytes: Vec<u8>) -> Task<Message> {
        Task::perform(decode_in_background(bytes), move |decoded| {
            Message::Decoded { request, decoded }
        })
    }

    /// Reads the cache file of the full file of `request`, then decodes it off the UI thread.
    pub fn read(request: RequestId, path: PathBuf) -> Task<Message> {
        Task::perform(
            async move {
                let bytes = tokio::fs::read(path).await.ok()?;
                decode_in_background(bytes).await
            },
            move |decoded| Message::Decoded { request, decoded },
        )
    }

    /// Applies a message. Close, Save and Forward are the app's: they change nothing here.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Close | Message::Save | Message::Forward => {}
            // The zoom and the pan are kept: the picture turns about its centre, in place.
            Message::RotateLeft => self.quarter_turns = (self.quarter_turns + 3) % 4,
            Message::RotateRight => self.quarter_turns = (self.quarter_turns + 1) % 4,
            Message::ZoomIn => self.zoom(ZOOM_STEP, Vector::new(0.0, 0.0)),
            Message::ZoomOut => self.zoom(1.0 / ZOOM_STEP, Vector::new(0.0, 0.0)),
            Message::Zoom { at, factor } => self.zoom(factor, at),
            Message::Fit => self.change(|_, natural, size| fit_view(natural, size)),
            Message::ToggleFit => self.change(toggled_fit),
            Message::Pan(delta) => self.change(|view, natural, size| View {
                scale: view.scale,
                pan: clamp_pan(
                    Vector::new(view.pan.x + delta.x, view.pan.y + delta.y),
                    natural,
                    view.scale,
                    size,
                ),
            }),
            Message::Viewport(size) => {
                self.viewport = Some(size);
                // A zoom kept across a resize stays inside the new window.
                if let (Some(natural), Some(view)) = (self.natural(), self.view) {
                    self.view = Some(shown(Some(view), natural, size));
                }
            }
            Message::Decoded { request, decoded } => {
                if request == self.request {
                    self.load = match decoded {
                        Some(decoded) => Load::Ready(decoded),
                        None => Load::Failed,
                    };
                }
            }
            Message::Failed(request) => {
                if request == self.request {
                    self.load = Load::Failed;
                }
            }
            Message::Tick(now) => {
                let elapsed = self
                    .last_tick
                    .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
                self.last_tick = Some(now);
                if let Load::Ready(decoded) = &mut self.load {
                    decoded.player.advance(elapsed);
                }
            }
        }
    }

    /// Sets the zoom and the pan directly, with the size of the picture area. For the gallery
    /// and the tests: the screens zoom with [`Message`]s.
    pub fn set_view(&mut self, view: View, viewport: Size) {
        self.viewport = Some(viewport);
        self.view = Some(view);
    }

    /// The picture size as it is drawn, turned: the decoded one, or the declared one while
    /// loading. Once known.
    fn natural(&self) -> Option<(u32, u32)> {
        match &self.load {
            Load::Ready(decoded) => Some(oriented(decoded.natural, self.quarter_turns)),
            Load::Loading => self
                .picture
                .declared
                .map(|declared| oriented(declared, self.quarter_turns)),
            Load::Failed => None,
        }
    }

    /// Zooms by `factor` about `at`, once the picture is decoded and the size of the area known.
    fn zoom(&mut self, factor: f32, at: Vector) {
        self.change(|view, natural, size| zoom_about(view, factor, at, natural, size));
    }

    /// Applies `change` to the view, when the picture is decoded and the area size is known.
    fn change(&mut self, change: impl FnOnce(View, (u32, u32), Size) -> View) {
        let (Load::Ready(decoded), Some(size)) = (&self.load, self.viewport) else {
            return;
        };
        let natural = oriented(decoded.natural, self.quarter_turns);
        let current = shown(self.view, natural, size);
        self.view = Some(change(current, natural, size));
    }

    /// The rectangle of the picture in a picture area of `size`, when there is one to draw.
    fn picture_area(&self, size: Size) -> Option<Rectangle> {
        let natural = self.natural()?;
        let view = match &self.load {
            Load::Ready(_) => shown(self.view, natural, size),
            Load::Loading => fit_view(natural, size),
            Load::Failed => return None,
        };
        Some(picture_rect(view, natural, size))
    }

    /// Whether the picture is zoomed past its fit: it can be dragged then.
    fn zoomed(&self, size: Size) -> bool {
        match (&self.load, self.view, self.natural()) {
            (Load::Ready(_), Some(view), Some(natural)) => {
                view.scale > fit_scale(natural, size) + FIT_EPSILON
            }
            _ => false,
        }
    }

    /// The view, the top bar and the picture area of the lightbox.
    pub fn view(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let chrome = Chrome::of(&tokens);
        let picture = Canvas::new(Surface { lightbox: self })
            .width(Length::Fill)
            .height(Length::Fill);
        let mut layers: Vec<Element<'_, Message>> = vec![picture.into()];
        match self.load {
            Load::Loading => layers.push(centred(spinner::spinner_static(SPINNER))),
            Load::Failed => layers.push(centred(
                text(t!("w11-lightbox-failed"))
                    .size(tokens.font.size_body_md)
                    .color(chrome.secondary),
            )),
            Load::Ready(_) => {}
        }
        // The picture canvas covers the whole window, so its frame clips at the window edges.
        let body: Element<'_, Message> = stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        // The bar floats over the picture, transparent: a zoomed picture shows under it. It is
        // opaque to the pointer, so a click on the bar does not reach the picture (which closes
        // the lightbox outside the picture); the rest of the layer is empty.
        let bar = opaque(container(self.top_bar(&tokens, chrome)).width(Length::Fill));
        let bar_layer: Element<'_, Message> = column![bar, Space::new().height(Length::Fill)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
        let scrim = chrome.scrim;
        opaque(
            container(stack(vec![body, bar_layer]))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(scrim)),
                    ..container::Style::default()
                }),
        )
    }

    /// The sender, the date, and the buttons: zoom out, zoom in, fit, rotate left and right,
    /// forward (when the picture has a message), save, close.
    fn top_bar(&self, tokens: &Tokens, chrome: Chrome) -> Element<'_, Message> {
        let when = full_timestamp(self.picture.timestamp_ms, &local_zone(), self.clock());
        let ready = self.status() == Status::Ready;
        let who = column![
            text(self.picture.sender.clone())
                .size(tokens.font.size_body_md)
                .color(chrome.foreground),
            text(when)
                .size(tokens.font.size_body_sm)
                .color(chrome.secondary),
        ];
        let mut buttons: Vec<Element<'_, Message>> = vec![
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-zoom-out"),
                ready.then_some(Message::ZoomOut),
                |colour| icon::icon(Icon::Minus, ICON, colour),
            ),
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-zoom-in"),
                ready.then_some(Message::ZoomIn),
                |colour| icon::icon(Icon::Plus, ICON, colour),
            ),
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-fit"),
                ready.then_some(Message::Fit),
                |colour| {
                    text(t!("w11-lightbox-fit"))
                        .size(tokens.font.size_body_md)
                        .color(colour)
                        .into()
                },
            ),
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-rotate-left"),
                ready.then_some(Message::RotateLeft),
                |colour| {
                    text(t!("w11-lightbox-rotate-left"))
                        .size(tokens.font.size_body_md)
                        .color(colour)
                        .into()
                },
            ),
            control(
                tokens,
                chrome,
                &t!("w11-lightbox-rotate-right"),
                ready.then_some(Message::RotateRight),
                |colour| {
                    text(t!("w11-lightbox-rotate-right"))
                        .size(tokens.font.size_body_md)
                        .color(colour)
                        .into()
                },
            ),
        ];
        if self.picture.forward.is_some() {
            buttons.push(control(
                tokens,
                chrome,
                &t!("w11-action-forward"),
                Some(Message::Forward),
                |colour| icon::icon(Icon::Share, ICON, colour),
            ));
        }
        buttons.push(control(
            tokens,
            chrome,
            &t!("w11-lightbox-save"),
            Some(Message::Save),
            |colour| icon::icon(Icon::Download, ICON, colour),
        ));
        buttons.push(control(
            tokens,
            chrome,
            &t!("w11-lightbox-close"),
            Some(Message::Close),
            |colour| icon::icon(Icon::Close, ICON, colour),
        ));
        let controls = row(buttons)
            .spacing(tokens.space.x2)
            .align_y(iced::Alignment::Center);
        row![who, Space::new().width(Length::Fill), controls]
            .align_y(iced::Alignment::Center)
            .padding(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }
}

/// A control of the top bar, in the lightbox's colours: `content` gets the glyph colour (the
/// foreground when enabled, the secondary colour when disabled). Its tooltip is `label`, which is
/// also its accessible name.
fn control<'a>(
    tokens: &Tokens,
    chrome: Chrome,
    label: &str,
    on_press: Option<Message>,
    content: impl FnOnce(Color) -> Element<'a, Message>,
) -> Element<'a, Message> {
    let glyph = if on_press.is_some() {
        chrome.foreground
    } else {
        chrome.secondary
    };
    let hover = Color {
        a: HOVER_ALPHA,
        ..chrome.secondary
    };
    let radius = tokens.radius.md;
    let trigger = button(content(glyph))
        .padding(tokens.space.x2)
        .on_press_maybe(on_press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                button::Status::Hovered | button::Status::Pressed => Some(Background::Color(hover)),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style {
                background,
                text_color: glyph,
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

/// A layer that centres its content over the whole area.
fn centred<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .into()
}

/// The picture area: draws the picture and turns the pointer into messages.
struct Surface<'a> {
    lightbox: &'a Lightbox,
}

/// The pointer state of the area: the drag in progress, and the last press (for double-clicks).
#[derive(Default)]
pub struct Pointer {
    drag: Option<Point>,
    last_press: Option<(Instant, Point)>,
}

impl canvas::Program<Message> for Surface<'_> {
    type State = Pointer;

    fn update(
        &self,
        state: &mut Pointer,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let size = bounds.size();
        // Any event tells the size of the area when it changed, the first time too.
        if self.lightbox.viewport != Some(size) {
            return Some(canvas::Action::publish(Message::Viewport(size)));
        }
        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = cursor.position_in(bounds)?;
                let inside = self
                    .lightbox
                    .picture_area(size)
                    .is_some_and(|area| area.contains(point));
                if !inside {
                    return Some(canvas::Action::publish(Message::Close));
                }
                let now = Instant::now();
                let double = state.last_press.is_some_and(|(when, at)| {
                    now.saturating_duration_since(when) < DOUBLE_CLICK
                        && distance(at, point) < DOUBLE_CLICK_DISTANCE
                });
                state.drag = Some(point);
                if double {
                    state.last_press = None;
                    state.drag = None;
                    return Some(canvas::Action::publish(Message::ToggleFit));
                }
                state.last_press = Some((now, point));
                None
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag = None;
                None
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let last = state.drag?;
                state.drag = Some(*position);
                let delta = Vector::new(position.x - last.x, position.y - last.y);
                Some(canvas::Action::publish(Message::Pan(delta)))
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let point = cursor.position_in(bounds)?;
                let steps = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / PIXELS_PER_NOTCH,
                };
                if steps == 0.0 {
                    return None;
                }
                let at = relative(point, size);
                Some(canvas::Action::publish(Message::Zoom {
                    at,
                    factor: ZOOM_STEP.powf(steps),
                }))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Pointer,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let size = bounds.size();
        // The canvas is the whole window, so the picture is cut at the window edges only.
        let mut frame = canvas::Frame::with_bounds(renderer, Rectangle::with_size(size));
        if let Some(area) = self.lightbox.picture_area(size) {
            let handle = match &self.lightbox.load {
                Load::Ready(decoded) => Some(decoded.player.current().handle.clone()),
                Load::Loading => self.lightbox.placeholder.clone(),
                Load::Failed => None,
            };
            if let Some(handle) = handle {
                let turn = f32::from(self.lightbox.quarter_turns) * FRAC_PI_2;
                let image = Image::new(handle).rotation(Radians(turn));
                frame.draw_image(unturned(area, self.lightbox.quarter_turns), image);
            }
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &Pointer,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if self.lightbox.zoomed(bounds.size())
            && cursor
                .position_in(bounds)
                .zip(self.lightbox.picture_area(bounds.size()))
                .is_some_and(|(point, area)| area.contains(point))
        {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Tolerance of "at the fit scale", for float rounding (a zoom out to the fit lands on it).
const FIT_EPSILON: f32 = 1e-3;

/// The distance between two points, in px.
fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// `point` relative to the centre of a picture area of `size`.
fn relative(point: Point, size: Size) -> Vector {
    Vector::new(point.x - size.width / 2.0, point.y - size.height / 2.0)
}

/// The picture's rectangle in a picture area of `size`: its centre, offset by the pan.
pub fn picture_rect(view: View, natural: (u32, u32), size: Size) -> Rectangle {
    let (width, height) = natural_size(natural);
    let (width, height) = (width * view.scale, height * view.scale);
    Rectangle {
        x: size.width / 2.0 + view.pan.x - width / 2.0,
        y: size.height / 2.0 + view.pan.y - height / 2.0,
        width,
        height,
    }
}

/// The size of a picture of `natural` pixels turned `quarter_turns` quarter turns: an odd number
/// of turns swaps its sides.
pub fn oriented(natural: (u32, u32), quarter_turns: u8) -> (u32, u32) {
    if !quarter_turns.is_multiple_of(2) {
        (natural.1, natural.0)
    } else {
        natural
    }
}

/// The rectangle a picture is drawn in before it is turned, so that once turned it covers
/// `area`: `area` itself for an even number of quarter turns. For an odd number the sides are
/// swapped about the same centre, since the turn swaps them back.
fn unturned(area: Rectangle, quarter_turns: u8) -> Rectangle {
    if quarter_turns.is_multiple_of(2) {
        return area;
    }
    let (centre_x, centre_y) = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    Rectangle {
        x: centre_x - area.height / 2.0,
        y: centre_y - area.width / 2.0,
        width: area.height,
        height: area.width,
    }
}

/// The size of a picture in pixels, a zero side counting as one.
fn natural_size(natural: (u32, u32)) -> (f32, f32) {
    (natural.0.max(1) as f32, natural.1.max(1) as f32)
}

/// The fit scale: the whole picture in a window of `viewport`, never enlarged past 100%. An
/// empty area fits everything at 100%.
pub fn fit_scale(natural: (u32, u32), viewport: Size) -> f32 {
    if viewport.width <= 0.0 || viewport.height <= 0.0 {
        return 1.0;
    }
    let (width, height) = natural_size(natural);
    (viewport.width / width)
        .min(viewport.height / height)
        .min(1.0)
}

/// The fit view: the whole picture, centred.
pub fn fit_view(natural: (u32, u32), viewport: Size) -> View {
    View {
        scale: fit_scale(natural, viewport),
        pan: Vector::new(0.0, 0.0),
    }
}

/// The pan that keeps a picture of `scale` covering the area where it is larger than the area,
/// and centred where it is smaller.
pub fn clamp_pan(pan: Vector, natural: (u32, u32), scale: f32, viewport: Size) -> Vector {
    let (width, height) = natural_size(natural);
    let max_x = ((width * scale - viewport.width) / 2.0).max(0.0);
    let max_y = ((height * scale - viewport.height) / 2.0).max(0.0);
    Vector::new(pan.x.clamp(-max_x, max_x), pan.y.clamp(-max_y, max_y))
}

/// `view` as it is drawn: the fit when there is no view yet, else the view with its scale kept
/// within the fit and its pan clamped to the area.
pub fn shown(view: Option<View>, natural: (u32, u32), viewport: Size) -> View {
    let fit = fit_scale(natural, viewport);
    match view {
        None => fit_view(natural, viewport),
        Some(view) => {
            let scale = view.scale.clamp(fit, MAX_SCALE.max(fit));
            View {
                scale,
                pan: clamp_pan(view.pan, natural, scale, viewport),
            }
        }
    }
}

/// `view` zoomed by `factor` about `at` (relative to the centre of the area). The picture point
/// under `at` stays under it, unless the pan is clamped. The scale stays between the fit and
/// [`MAX_SCALE`].
pub fn zoom_about(
    view: View,
    factor: f32,
    at: Vector,
    natural: (u32, u32),
    viewport: Size,
) -> View {
    let fit = fit_scale(natural, viewport);
    let scale = (view.scale * factor).clamp(fit, MAX_SCALE.max(fit));
    let ratio = scale / view.scale;
    // The point under `at` is at `at - pan` from the picture's centre, in unzoomed px. After the
    // zoom it must still be at `at`: the new pan is what makes that true.
    let pan = Vector::new(
        at.x - (at.x - view.pan.x) * ratio,
        at.y - (at.y - view.pan.y) * ratio,
    );
    View {
        scale,
        pan: clamp_pan(pan, natural, scale, viewport),
    }
}

/// `view` toggled between the fit and 100%: at the fit it goes to 100%, anywhere else it goes to
/// the fit. The pan is centred both ways.
pub fn toggled_fit(view: View, natural: (u32, u32), viewport: Size) -> View {
    let fit = fit_scale(natural, viewport);
    if (view.scale - fit).abs() < FIT_EPSILON {
        View {
            scale: 1.0_f32.clamp(fit, MAX_SCALE),
            pan: Vector::new(0.0, 0.0),
        }
    } else {
        fit_view(natural, viewport)
    }
}

/// The keys of the lightbox: `+` and `=` zoom in, `-` zooms out, `r` turns the picture right.
/// Only subscribed while it is open. Ctrl, Alt and Logo combinations are left to the system.
pub fn key_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: window::Id,
) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character(character),
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match character.as_str() {
        "+" | "=" => Some(Message::ZoomIn),
        "-" => Some(Message::ZoomOut),
        "r" => Some(Message::RotateRight),
        _ => None,
    }
}

/// The decode on the blocking pool: the frames, and the size read from the header. `None` when
/// the bytes do not decode, or are over the limits.
async fn decode_in_background(bytes: Vec<u8>) -> Option<Decoded> {
    tokio::task::spawn_blocking(move || {
        let natural = ImageReader::new(Cursor::new(bytes.as_slice()))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()?;
        let player = decode_picture(&bytes)?;
        Some(Decoded { player, natural })
    })
    .await
    .ok()
    .flatten()
}

/// A decoded picture of `natural` pixels, made of one frame of `handle`. For the gallery.
pub fn still(handle: Handle, natural: (u32, u32)) -> Option<Decoded> {
    let frame = Frame {
        handle,
        delay: super::animation::DEFAULT_DELAY,
    };
    Player::new(vec![frame]).map(|player| Decoded::new(player, natural))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: f32, height: f32) -> Size {
        Size::new(width, height)
    }

    fn v(x: f32, y: f32) -> Vector {
        Vector::new(x, y)
    }

    fn picture() -> Picture {
        Picture {
            source: MediaRef {
                uri: lattice_core::api::MxcUri::from("mxc://lattice.test/cat"),
                source_json: String::new(),
            },
            name: "cat.png".to_owned(),
            sender: "Ada".to_owned(),
            timestamp_ms: 0,
            declared: Some((2000, 1000)),
            blurhash: None,
            preview: None,
            forward: None,
        }
    }

    fn solid(width: u32, height: u32) -> Decoded {
        let handle = Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        let player = Player::new(vec![Frame {
            handle,
            delay: Duration::from_millis(100),
        }]);
        Decoded::new(player.expect("one frame"), (width, height))
    }

    /// A lightbox whose picture is decoded, with a viewport of `viewport`.
    fn ready(natural: (u32, u32), viewport: Size) -> Lightbox {
        let mut lightbox = Lightbox::new(picture(), RequestId::next());
        let request = lightbox.request();
        lightbox.update(Message::Viewport(viewport));
        lightbox.update(Message::Decoded {
            request,
            decoded: Some(solid(natural.0, natural.1)),
        });
        lightbox
    }

    #[test]
    fn the_timeline_preview_is_the_placeholder_before_the_full_file() {
        let preview = Handle::from_rgba(1, 1, vec![9, 9, 9, 255]);
        let mut with_preview = picture();
        with_preview.blurhash = Some("LEHV6nWB2yk8pyo0adR*.7kCMdnj".to_owned());
        with_preview.preview = Some(preview.clone());
        let lightbox = Lightbox::new(with_preview, RequestId::next());
        assert_eq!(lightbox.status(), Status::Loading);
        assert_eq!(lightbox.placeholder, Some(preview));

        let blurred = Lightbox::new(
            Picture {
                preview: None,
                ..picture()
            },
            RequestId::next(),
        );
        assert!(blurred.placeholder.is_none(), "no blurhash, no preview");
    }

    #[test]
    fn a_wide_picture_fits_the_width_of_a_tall_window() {
        let scale = fit_scale((2000, 1000), size(400.0, 800.0));
        assert!((scale - 0.2).abs() < 1e-6);
        let rect = picture_rect(
            fit_view((2000, 1000), size(400.0, 800.0)),
            (2000, 1000),
            size(400.0, 800.0),
        );
        assert!((rect.width - 400.0).abs() < 1e-3);
        assert!((rect.height - 200.0).abs() < 1e-3);
        assert!((rect.y - 300.0).abs() < 1e-3, "centred vertically");
    }

    #[test]
    fn a_tall_picture_fits_the_height_of_a_wide_window() {
        let scale = fit_scale((1000, 4000), size(800.0, 400.0));
        assert!((scale - 0.1).abs() < 1e-6);
        let rect = picture_rect(
            fit_view((1000, 4000), size(800.0, 400.0)),
            (1000, 4000),
            size(800.0, 400.0),
        );
        assert!((rect.height - 400.0).abs() < 1e-3);
        assert!((rect.x - 350.0).abs() < 1e-3, "centred horizontally");
    }

    #[test]
    fn a_small_picture_is_not_enlarged_by_the_fit() {
        assert_eq!(fit_scale((100, 50), size(800.0, 600.0)), 1.0);
        assert_eq!(
            fit_scale((0, 0), size(800.0, 600.0)),
            1.0,
            "a zero side counts as one"
        );
    }

    #[test]
    fn an_empty_area_fits_at_full_size() {
        assert_eq!(fit_scale((2000, 1000), size(0.0, 0.0)), 1.0);
    }

    #[test]
    fn a_zoom_about_a_point_keeps_the_point_under_it() {
        let natural = (4000, 3000);
        let viewport = size(800.0, 600.0);
        let view = View {
            scale: 1.0,
            pan: v(0.0, 0.0),
        };
        let at = v(100.0, -50.0);
        let zoomed = zoom_about(view, 2.0, at, natural, viewport);
        assert_eq!(zoomed.scale, 2.0);
        assert_eq!(zoomed.pan, v(-100.0, 50.0));
        // The picture point under `at` before the zoom: (at - pan) / scale from the centre.
        let point = v(
            (at.x - view.pan.x) / view.scale,
            (at.y - view.pan.y) / view.scale,
        );
        let after = v(
            zoomed.pan.x + point.x * zoomed.scale,
            zoomed.pan.y + point.y * zoomed.scale,
        );
        assert!((after.x - at.x).abs() < 1e-3 && (after.y - at.y).abs() < 1e-3);
    }

    #[test]
    fn a_zoom_out_stops_at_the_fit_and_a_zoom_in_at_the_maximum() {
        let natural = (2000, 1000);
        let viewport = size(400.0, 800.0);
        let fit = fit_view(natural, viewport);
        let out = zoom_about(fit, 0.5, v(0.0, 0.0), natural, viewport);
        assert!((out.scale - fit.scale).abs() < 1e-6);
        let mut view = fit;
        for _ in 0..40 {
            view = zoom_about(view, ZOOM_STEP, v(0.0, 0.0), natural, viewport);
        }
        assert_eq!(view.scale, MAX_SCALE);
    }

    #[test]
    fn the_pan_is_clamped_to_the_overflow_of_the_picture() {
        // 1000 px picture at 100% in a 400 px window: 300 px either side.
        let clamped = clamp_pan(v(500.0, -10.0), (1000, 1000), 1.0, size(400.0, 400.0));
        assert_eq!(clamped, v(300.0, -10.0));
        // A picture smaller than the window cannot be panned.
        let small = clamp_pan(v(40.0, 40.0), (100, 100), 1.0, size(400.0, 400.0));
        assert_eq!(small, v(0.0, 0.0));
    }

    #[test]
    fn the_double_click_toggles_between_fit_and_full_size() {
        let natural = (2000, 1000);
        let viewport = size(400.0, 800.0);
        let fit = fit_view(natural, viewport);
        let full = toggled_fit(fit, natural, viewport);
        assert_eq!(full.scale, 1.0);
        assert_eq!(full.pan, v(0.0, 0.0));
        let back = toggled_fit(
            View {
                scale: 1.0,
                pan: v(30.0, 0.0),
            },
            natural,
            viewport,
        );
        assert!((back.scale - fit.scale).abs() < 1e-6);
        assert_eq!(back.pan, v(0.0, 0.0));
    }

    #[test]
    fn the_wheel_zooms_the_decoded_picture_about_the_cursor() {
        let mut lightbox = ready((4000, 3000), size(800.0, 600.0));
        lightbox.update(Message::Zoom {
            at: v(100.0, 0.0),
            factor: 2.0,
        });
        let shown = lightbox
            .shown(size(800.0, 600.0))
            .expect("a decoded picture");
        assert!((shown.scale - 2.0 * fit_scale((4000, 3000), size(800.0, 600.0))).abs() < 1e-4);
        assert!(shown.pan.x < 0.0, "the picture moves away from the cursor");
    }

    #[test]
    fn a_drag_pans_only_a_picture_larger_than_the_window() {
        let mut lightbox = ready((4000, 3000), size(800.0, 600.0));
        lightbox.update(Message::Pan(v(50.0, 0.0)));
        assert_eq!(
            lightbox.shown(size(800.0, 600.0)).expect("shown").pan,
            v(0.0, 0.0),
            "at the fit"
        );
        lightbox.update(Message::ZoomIn);
        lightbox.update(Message::Pan(v(50.0, 0.0)));
        assert_eq!(
            lightbox.shown(size(800.0, 600.0)).expect("shown").pan.x,
            50.0
        );
    }

    #[test]
    fn a_loading_picture_takes_no_zoom_until_it_is_decoded() {
        let mut lightbox = Lightbox::new(picture(), RequestId::next());
        lightbox.update(Message::Viewport(size(800.0, 600.0)));
        lightbox.update(Message::ZoomIn);
        assert_eq!(lightbox.status(), Status::Loading);
        assert!(lightbox.view.is_none(), "no zoom while loading");
    }

    #[test]
    fn an_answer_of_another_request_is_ignored() {
        let mut lightbox = Lightbox::new(picture(), RequestId::next());
        lightbox.update(Message::Decoded {
            request: RequestId::next(),
            decoded: Some(solid(1, 1)),
        });
        assert_eq!(lightbox.status(), Status::Loading);
        lightbox.update(Message::Failed(RequestId::next()));
        assert_eq!(lightbox.status(), Status::Loading);
    }

    #[test]
    fn a_failed_decode_or_fetch_shows_the_failure() {
        let mut lightbox = Lightbox::new(picture(), RequestId::next());
        let request = lightbox.request();
        lightbox.update(Message::Decoded {
            request,
            decoded: None,
        });
        assert_eq!(lightbox.status(), Status::Failed);
        let mut lightbox = Lightbox::new(picture(), request);
        lightbox.update(Message::Failed(request));
        assert_eq!(lightbox.status(), Status::Failed);
    }

    #[test]
    fn the_turns_cycle_through_the_four_quarters() {
        let mut lightbox = Lightbox::new(picture(), RequestId::next());
        assert_eq!(lightbox.quarter_turns, 0);
        lightbox.update(Message::RotateRight);
        assert_eq!(lightbox.quarter_turns, 1);
        lightbox.update(Message::RotateLeft);
        lightbox.update(Message::RotateLeft);
        assert_eq!(
            lightbox.quarter_turns, 3,
            "left from 0 is three quarters right"
        );
        lightbox.update(Message::RotateRight);
        assert_eq!(lightbox.quarter_turns, 0, "a full turn is back to 0");
        for _ in 0..4 {
            lightbox.update(Message::RotateRight);
        }
        assert_eq!(lightbox.quarter_turns, 0);
    }

    #[test]
    fn an_odd_turn_swaps_the_sides_of_the_picture() {
        assert_eq!(oriented((2000, 1000), 0), (2000, 1000));
        assert_eq!(oriented((2000, 1000), 1), (1000, 2000));
        assert_eq!(oriented((2000, 1000), 2), (2000, 1000));
        assert_eq!(oriented((2000, 1000), 3), (1000, 2000));
    }

    #[test]
    fn a_turned_picture_fits_its_turned_sides() {
        let window = size(800.0, 400.0);
        let mut lightbox = ready((2000, 1000), window);
        let plain = lightbox.picture_area(window).expect("decoded");
        assert!((plain.width - 800.0).abs() < 1e-3 && (plain.height - 400.0).abs() < 1e-3);
        lightbox.update(Message::RotateRight);
        let turned = lightbox.picture_area(window).expect("decoded");
        assert!((turned.width - 200.0).abs() < 1e-3, "the sides are swapped");
        assert!((turned.height - 400.0).abs() < 1e-3);
        assert!((turned.x - 300.0).abs() < 1e-3, "still centred");
    }

    #[test]
    fn the_unturned_frame_covers_the_turned_area() {
        let area = Rectangle {
            x: 100.0,
            y: 50.0,
            width: 200.0,
            height: 400.0,
        };
        assert_eq!(unturned(area, 0), area);
        assert_eq!(unturned(area, 2), area);
        let frame = unturned(area, 1);
        assert_eq!((frame.width, frame.height), (400.0, 200.0));
        assert_eq!(
            (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0),
            (200.0, 250.0),
            "the same centre"
        );
    }

    #[test]
    fn the_r_key_turns_right() {
        let press = iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("r".into()),
            modified_key: Key::Character("r".into()),
            physical_key: keyboard::key::Physical::Unidentified(
                keyboard::key::NativeCode::Unidentified,
            ),
            location: keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });
        assert!(matches!(
            key_shortcut(press, iced::event::Status::Ignored, window::Id::unique()),
            Some(Message::RotateRight)
        ));
    }

    #[test]
    fn the_date_follows_the_clock_of_the_account() {
        let lightbox = Lightbox::new(picture(), RequestId::next());
        assert_eq!(lightbox.clock(), ClockFormat::H24, "24-hour by default");
        assert_eq!(lightbox.with_twelve_hour(true).clock(), ClockFormat::H12);
    }

    #[test]
    fn the_keys_zoom_and_the_modified_keys_do_not() {
        use iced::keyboard::Modifiers;
        let press = |text: &str, modifiers: Modifiers| {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Character(text.into()),
                modified_key: Key::Character(text.into()),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            })
        };
        let status = iced::event::Status::Ignored;
        let id = window::Id::unique();
        assert!(matches!(
            key_shortcut(press("+", Modifiers::empty()), status, id),
            Some(Message::ZoomIn)
        ));
        assert!(matches!(
            key_shortcut(press("=", Modifiers::empty()), status, id),
            Some(Message::ZoomIn)
        ));
        assert!(matches!(
            key_shortcut(press("-", Modifiers::empty()), status, id),
            Some(Message::ZoomOut)
        ));
        assert!(key_shortcut(press("-", Modifiers::CTRL), status, id).is_none());
        assert!(key_shortcut(press("a", Modifiers::empty()), status, id).is_none());
    }
}

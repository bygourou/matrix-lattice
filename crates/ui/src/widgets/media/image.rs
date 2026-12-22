//! Image of a message (W5.10): a frame of fixed size that shows the picture once it is decoded.
//!
//! The frame has its size before the decode, so the timeline does not jump when the picture
//! arrives: it is the declared size of the image, fitted to the bounds (never enlarged). Until
//! the decode ends the frame shows the blurhash placeholder, or an empty surface. A picture that
//! does not decode, or is over the limits, shows a failed frame.
//!
//! The decode runs on the blocking pool ([`ImageView::start`]). The answer carries a
//! generation: an answer for an earlier request is dropped, so a picture that was replaced
//! never flashes back. An animated GIF, WebP or APNG plays through [`ImageView::tick`], only
//! while the frame is visible and motion is not reduced. The screen owns the subscription: it asks
//! [`ImageView::wants_ticks`] whether it needs one.
//!
//! Accessibility gap (W5.13): the picture is a button when the screen gives it `on_press`, and
//! that button has no accessible name yet. The screen must give the picture a label when 5.13
//! lands.

use std::fmt;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use crate::theme::fonts::text;
use iced::widget::image::Handle;
use iced::widget::{button, column, container, image as picture};
use iced::{Background, Border, ContentFit, Element, Length, Task, Theme};
use image::{ImageFormat, ImageReader, Limits};

use super::animation::{DEFAULT_DELAY, Frame, Player, decode_animation};
use crate::t;
use crate::theme;
use crate::widgets::icon::{Icon, icon};

/// Largest picture decoded, in pixels (40 megapixels). Read from the header, so a bomb is
/// refused before any pixel is decoded.
pub const MAX_PIXELS: u64 = 40_000_000;

/// Memory the decoder may allocate for a picture (512 MiB). The peak of the still path is the
/// decoded picture and its RGBA copy alive at once (`into_rgba8` takes the decoded one): for
/// [`MAX_PIXELS`] of RGB that is 120 MB + 160 MB, about 280 MB; for 16-bit RGBA it is 320 MB +
/// 160 MB, about 480 MB. The cap is above both.
pub const MAX_ALLOC: u64 = 512 * 1024 * 1024;

/// Size assumed for a picture whose size is not known before the decode: 4:3.
const UNKNOWN_SIZE: (u32, u32) = (320, 240);

/// Glyph size of the failed frame's icon (logical px).
const FAILED_ICON: f32 = 32.0;

/// What the frame shows, as the screen or a test reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the decode: the placeholder, or an empty surface.
    Loading,
    /// A picture that does not move.
    Still,
    /// An animated GIF, WebP or APNG.
    Animated,
    /// The picture does not decode, or is over the limits.
    Failed,
}

#[derive(Clone)]
enum State {
    Loading,
    Ready(Player),
    Failed,
}

/// The answer of a decode, for [`ImageView::update`]. Carries the generation of the request it
/// answers.
#[derive(Clone)]
pub struct Message {
    generation: u64,
    player: Option<Player>,
}

// The frames are not printed: a log line with a whole animation would be useless.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("image::Message")
            .field("generation", &self.generation)
            .field("decoded", &self.player.is_some())
            .finish()
    }
}

/// The state of one image of the timeline: its request, its frames and its size.
pub struct ImageView {
    /// Counts the requests. Only the answer of the last one is applied.
    generation: u64,
    state: State,
    /// The frame's size in logical pixels, the same before and after the decode.
    width: f32,
    height: f32,
    /// Shown until the decode ends: the 32 px blur of the picture, when there is one.
    placeholder: Option<Handle>,
    /// The blurhash of the picture, kept to decode [`ImageView::sized`] later.
    blurhash: Option<String>,
    /// The blur drawn at the frame's size, while loading and on screen (see
    /// [`ImageView::ensure_sized`]). Dropped when the decode ends.
    sized: Option<Handle>,
    /// Shows the first frame of an animation, and does not move it.
    reduce_motion: bool,
    /// Whether the frame is on screen. An animation only moves while it is.
    visible: bool,
    /// Set when the frame comes back on screen: the next tick only starts the clock, so the
    /// time spent hidden is not played.
    resume: bool,
}

impl ImageView {
    /// A view of a picture of `declared` pixels (`None` when unknown), in a frame that fits in
    /// `max` logical pixels. `placeholder` is shown until the decode ends. The frame starts
    /// hidden, so an animation does not move until [`ImageView::set_visible`] is called.
    pub fn new(declared: Option<(u32, u32)>, max: (f32, f32), placeholder: Option<Handle>) -> Self {
        let (width, height) = fit(declared.unwrap_or(UNKNOWN_SIZE), max);
        Self {
            generation: 0,
            state: State::Loading,
            width,
            height,
            placeholder,
            blurhash: None,
            sized: None,
            reduce_motion: false,
            visible: false,
            resume: false,
        }
    }

    /// Shows the blur of `hash` until the decode ends. The 32 px blur is decoded here; the blur
    /// at the size of the frame waits for [`ImageView::ensure_sized`]. A bad hash keeps the
    /// placeholder as it is.
    pub fn with_blurhash(mut self, hash: &str) -> Self {
        if let Some(handle) = super::blurhash::placeholder(hash) {
            self.placeholder = Some(handle);
            self.blurhash = Some(hash.to_owned());
        }
        self
    }

    /// Decodes the blur at the size of the frame, so that a loading frame on screen is drawn
    /// without the offset of a small image stretched (see [`blurhash::placeholder_sized`]). The
    /// screen calls it for the frames on screen, not at construction: a frame off screen keeps
    /// the small blur. Does nothing once decoded, when not loading, or without a hash.
    pub fn ensure_sized(&mut self) {
        if self.sized.is_some() || !matches!(self.state, State::Loading) {
            return;
        }
        if let Some(hash) = &self.blurhash {
            self.sized = super::blurhash::placeholder_sized(hash, self.width, self.height);
        }
    }

    /// The frame's size, in logical pixels.
    pub fn frame_size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    /// What the frame shows now.
    pub fn status(&self) -> Status {
        match &self.state {
            State::Loading => Status::Loading,
            State::Ready(player) if player.is_animated() => Status::Animated,
            State::Ready(_) => Status::Still,
            State::Failed => Status::Failed,
        }
    }

    /// Whether an animation moves: it is on screen and motion is not reduced.
    fn moving(&self) -> bool {
        self.visible && !self.reduce_motion
    }

    /// The index of the frame shown now: 0 for a still, a loading or a failed view, and for an
    /// animation that does not move (hidden, or under reduced motion): it shows its first frame.
    pub fn frame_index(&self) -> usize {
        match &self.state {
            State::Ready(player) if self.moving() => player.index(),
            State::Ready(_) | State::Loading | State::Failed => 0,
        }
    }

    /// The memory of the decoded picture, in bytes: 0 while it loads, and when it failed.
    pub fn decoded_bytes(&self) -> usize {
        match &self.state {
            State::Ready(player) => player.bytes(),
            State::Loading | State::Failed => 0,
        }
    }

    /// Drops the decoded picture to free its memory: the frame shows its placeholder again, until
    /// [`ImageView::start`] decodes the file once more. An answer of an earlier decode still in
    /// flight is ignored. Returns whether there was a picture to drop.
    pub fn evict(&mut self) -> bool {
        if !matches!(self.state, State::Ready(_)) {
            return false;
        }
        self.generation += 1;
        self.state = State::Loading;
        true
    }

    /// Whether the frame is on screen.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// Puts an animation back at its first frame, so that a view which starts playing begins at
    /// the start. Does nothing to a picture that is not decoded.
    pub fn restart(&mut self) {
        if let State::Ready(player) = &mut self.state {
            player.rewind();
        }
    }

    /// The picture as the frame shows it, for the lightbox to show until the full file is
    /// decoded: the first frame once decoded, the placeholder while loading, `None` when failed.
    pub fn preview(&self) -> Option<Handle> {
        match &self.state {
            State::Ready(player) => Some(player.first().handle.clone()),
            State::Loading => self.sized.clone().or_else(|| self.placeholder.clone()),
            State::Failed => None,
        }
    }

    /// Tells the view whether the frame is on screen. Coming back on screen drops the time of the
    /// first tick after it (see [`ImageView::tick`]).
    pub fn set_visible(&mut self, visible: bool) {
        if visible && !self.visible {
            self.resume = true;
        }
        self.visible = visible;
    }

    /// Turns reduced motion on or off. On: an animation shows its first frame and never moves.
    pub fn set_reduce_motion(&mut self, reduce_motion: bool) {
        self.reduce_motion = reduce_motion;
    }

    /// Whether the screen needs to call [`ImageView::tick`]: an animation is on screen and
    /// moves.
    pub fn wants_ticks(&self) -> bool {
        self.visible && !self.reduce_motion && self.status() == Status::Animated
    }

    /// Moves an animation on by `elapsed`. Does nothing while the frame is hidden or motion is
    /// reduced. The first tick after the frame comes back on screen is dropped: the time it
    /// carries was spent hidden, so the loop does not jump. Returns whether the frame changed.
    pub fn tick(&mut self, elapsed: Duration) -> bool {
        if !self.visible || self.reduce_motion {
            return false;
        }
        if std::mem::take(&mut self.resume) {
            return false;
        }
        match &mut self.state {
            State::Ready(player) => player.advance(elapsed),
            State::Loading | State::Failed => false,
        }
    }

    /// Starts decoding `data` on the blocking pool. The frame keeps the picture it shows until
    /// the answer, which the screen gives to [`ImageView::update`]; without a picture it shows
    /// the placeholder.
    pub fn start(&mut self, data: Arc<Vec<u8>>) -> Task<Message> {
        self.generation += 1;
        if !matches!(self.state, State::Ready(_)) {
            self.state = State::Loading;
        }
        let generation = self.generation;
        Task::perform(decode_in_background(data), move |player| Message {
            generation,
            player,
        })
    }

    /// Applies the answer of a decode. An answer for an earlier request is dropped.
    pub fn update(&mut self, message: Message) {
        if message.generation != self.generation {
            return;
        }
        self.state = match message.player {
            Some(player) => State::Ready(player),
            None => State::Failed,
        };
        self.sized = None;
    }

    /// Decodes `bytes` now, on this thread. Hidden from the docs: the gallery uses it, because it
    /// has no runtime to run [`ImageView::start`] on. The screens must not use it, as it blocks.
    #[doc(hidden)]
    pub fn load(&mut self, bytes: &[u8]) {
        self.generation += 1;
        self.update(Message {
            generation: self.generation,
            player: decode_picture(bytes),
        });
    }

    /// The frame, with the picture or the placeholder, and `on_press` when the image is
    /// clicked (it opens the picture, say). Without `on_press` it is not a button.
    pub fn view<'a, M: Clone + 'a>(&'a self, on_press: Option<M>) -> Element<'a, M> {
        self.view_with_size(self.frame_size(), on_press)
    }

    /// [`ImageView::view`] with the frame drawn at `size` (logical pixels) instead of the size
    /// computed at construction: a masonry grid fits the picture to the width of its column.
    pub fn view_with_size<'a, M: Clone + 'a>(
        &'a self,
        size: (f32, f32),
        on_press: Option<M>,
    ) -> Element<'a, M> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let surface = colors.bg_subtle_primary;
        let secondary = colors.text_secondary;
        let icon_colour = colors.icon_secondary;
        let radius = tokens.radius.md;
        let body_size = tokens.font.size_body_sm;
        let space = tokens.space.x2;

        let body: Element<'a, M> = match &self.state {
            State::Ready(player) => {
                let frame = if self.moving() {
                    player.current()
                } else {
                    player.first()
                };
                picture(frame.handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Contain)
                    .into()
            }
            State::Loading => match self.sized.as_ref().or(self.placeholder.as_ref()) {
                Some(handle) => picture(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(ContentFit::Fill)
                    .into(),
                None => container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            },
            State::Failed => container(
                column![
                    icon::<M>(Icon::Image, FAILED_ICON, icon_colour),
                    text(t!("w5-media-image-failed"))
                        .size(body_size)
                        .color(secondary),
                ]
                .spacing(space)
                .align_x(iced::alignment::Horizontal::Center),
            )
            .center(Length::Fill)
            .into(),
        };

        let framed = container(body)
            .width(Length::Fixed(size.0))
            .height(Length::Fixed(size.1))
            .clip(true)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(surface)),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            });

        match on_press {
            Some(message) => button(framed)
                .on_press(message)
                .padding(0)
                .style(|_: &Theme, _| button::Style::default())
                .into(),
            None => framed.into(),
        }
    }
}

/// Whether a picture of `width` by `height` pixels is decoded: at most [`MAX_PIXELS`] in all.
pub fn within_pixel_limit(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= MAX_PIXELS
}

/// `natural` (pixels) shown in `max` (logical pixels): scaled down to fit, never up. A zero
/// side counts as one pixel.
pub fn fit(natural: (u32, u32), max: (f32, f32)) -> (f32, f32) {
    let width = natural.0.max(1) as f32;
    let height = natural.1.max(1) as f32;
    let scale = (max.0 / width).min(max.1 / height).clamp(0.0, 1.0);
    (width * scale, height * scale)
}

/// The decode on the blocking pool. A failed or cancelled decode gives `None`.
async fn decode_in_background(data: Arc<Vec<u8>>) -> Option<Player> {
    tokio::task::spawn_blocking(move || decode_picture(&data))
        .await
        .ok()
        .flatten()
}

/// The frames of the picture in `bytes`: one frame for a still, all of them for an animation.
/// `None` when it does not decode, or when its header is over [`MAX_PIXELS`] (checked before
/// any pixel is decoded).
pub(super) fn decode_picture(bytes: &[u8]) -> Option<Player> {
    let format = reader(bytes)?.format()?;
    let (width, height) = reader(bytes)?.into_dimensions().ok()?;
    if !within_pixel_limit(width, height) {
        return None;
    }
    if matches!(
        format,
        ImageFormat::Gif | ImageFormat::WebP | ImageFormat::Png
    ) && let Some(frames) = decode_animation(format, bytes)
    {
        return Player::new(frames);
    }
    let rgba = reader(bytes)?.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    let frame = Frame {
        handle: Handle::from_rgba(width, height, rgba.into_raw()),
        delay: DEFAULT_DELAY,
    };
    Player::new(vec![frame])
}

/// The first frame of the picture in `bytes`, for a custom emoji: an animation shows its first
/// frame only. `None` when it does not decode, or when its header is over [`MAX_PIXELS`].
pub fn decode_first_frame(bytes: &[u8]) -> Option<Handle> {
    let (width, height) = reader(bytes)?.into_dimensions().ok()?;
    if !within_pixel_limit(width, height) {
        return None;
    }
    let rgba = reader(bytes)?.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Handle::from_rgba(width, height, rgba.into_raw()))
}

/// A reader of `bytes` with the format guessed from the content and the allocation capped at
/// [`MAX_ALLOC`]. The GIF and APNG decoders of the animation path get the same cap; the WebP
/// decoder has no limits in image 0.25 (see `animation::decode_animation`).
fn reader(bytes: &[u8]) -> Option<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    Some(reader)
}

#[cfg(test)]
mod tests {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame as ImageFrame, ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, Rgba([200, 60, 20, 255]));
        let mut buffer = Cursor::new(Vec::new());
        image
            .write_to(&mut buffer, ImageFormat::Png)
            .expect("a PNG of a generated image");
        buffer.into_inner()
    }

    /// A GIF of `count` solid frames of `width` by `height`, 100 ms each.
    fn solid_gif(width: u32, height: u32, count: usize) -> Vec<u8> {
        let frames = (0..count).map(|index| {
            let shade = (index % 250) as u8;
            let pixels = RgbaImage::from_pixel(width, height, Rgba([shade, 0, 255, 255]));
            ImageFrame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1))
        });
        let mut out = Vec::new();
        GifEncoder::new(&mut out)
            .encode_frames(frames)
            .expect("a GIF of generated frames");
        out
    }

    /// An APNG of two solid 2 x 2 frames of 100 ms each, made from a still PNG's chunks.
    fn apng() -> Vec<u8> {
        let still = png(2, 2);
        let (mut ihdr, mut idat) = (Vec::new(), Vec::new());
        let mut at = 8usize;
        while at + 12 <= still.len() {
            let len = u32::from_be_bytes(still[at..at + 4].try_into().expect("a length")) as usize;
            let kind = &still[at + 4..at + 8];
            let data = &still[at + 8..at + 8 + len];
            match kind {
                b"IHDR" => ihdr = data.to_vec(),
                b"IDAT" => idat.extend_from_slice(data),
                _ => {}
            }
            at += 12 + len;
        }
        let frame_control = |sequence: u32| {
            let mut out = Vec::new();
            out.extend(sequence.to_be_bytes());
            out.extend(2u32.to_be_bytes());
            out.extend(2u32.to_be_bytes());
            out.extend(0u32.to_be_bytes());
            out.extend(0u32.to_be_bytes());
            out.extend(100u16.to_be_bytes());
            out.extend(1_000u16.to_be_bytes());
            out.extend([0, 0]);
            out
        };
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        out.extend(chunk(b"IHDR", &ihdr));
        let mut animation_control = Vec::new();
        animation_control.extend(2u32.to_be_bytes());
        animation_control.extend(0u32.to_be_bytes());
        out.extend(chunk(b"acTL", &animation_control));
        out.extend(chunk(b"fcTL", &frame_control(0)));
        out.extend(chunk(b"IDAT", &idat));
        out.extend(chunk(b"fcTL", &frame_control(1)));
        let mut frame_data = Vec::new();
        frame_data.extend(2u32.to_be_bytes());
        frame_data.extend(&idat);
        out.extend(chunk(b"fdAT", &frame_data));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    /// A GIF of `count` one-pixel frames, 100 ms each.
    fn gif(count: usize) -> Vec<u8> {
        let frames = (0..count).map(|index| {
            let shade = (index % 250) as u8;
            let pixels = RgbaImage::from_pixel(1, 1, Rgba([shade, 0, 255, 255]));
            ImageFrame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1))
        });
        let mut out = Vec::new();
        GifEncoder::new(&mut out)
            .encode_frames(frames)
            .expect("a GIF of generated frames");
        out
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(data);
        let mut covered = kind.to_vec();
        covered.extend(data);
        out.extend(crc32(&covered).to_be_bytes());
        out
    }

    /// A PNG that declares `width` by `height` pixels and carries no pixels: only the header
    /// reads. Tests only.
    fn png_declaring(width: u32, height: u32) -> Vec<u8> {
        let mut ihdr = Vec::new();
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        let idat = [0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01];
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        out.extend(chunk(b"IHDR", &ihdr));
        out.extend(chunk(b"IDAT", &idat));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    fn view_of(bytes: &[u8]) -> ImageView {
        let mut view = ImageView::new(Some((4, 3)), (320.0, 240.0), None);
        view.load(bytes);
        view
    }

    #[test]
    fn fit_scales_down_and_never_up() {
        assert_eq!(fit((640, 480), (320.0, 240.0)), (320.0, 240.0));
        assert_eq!(fit((100, 50), (320.0, 240.0)), (100.0, 50.0));
        assert_eq!(fit((1000, 500), (320.0, 240.0)), (320.0, 160.0));
        assert_eq!(fit((0, 0), (320.0, 240.0)), (1.0, 1.0));
    }

    #[test]
    fn the_frame_has_the_declared_size_before_the_decode() {
        let view = ImageView::new(Some((1000, 500)), (320.0, 240.0), None);
        assert_eq!(view.frame_size(), (320.0, 160.0));
        assert_eq!(view.status(), Status::Loading);
        let unknown = ImageView::new(None, (320.0, 240.0), None);
        assert_eq!(unknown.frame_size(), (320.0, 240.0));
    }

    #[test]
    fn a_still_png_is_a_still() {
        let view = view_of(&png(4, 3));
        assert_eq!(view.status(), Status::Still);
    }

    #[test]
    fn an_animated_png_plays_like_a_gif() {
        let mut view = view_of(&apng());
        assert_eq!(view.status(), Status::Animated);
        assert!(!view.wants_ticks(), "hidden: no tick is wanted");
        view.set_visible(true);
        assert!(view.wants_ticks());
        assert!(
            !view.tick(ms(100)),
            "the first tick after showing starts the clock"
        );
        assert!(view.tick(ms(100)));
    }

    #[test]
    fn an_animated_gif_plays_while_visible() {
        let mut view = view_of(&gif(3));
        assert_eq!(view.status(), Status::Animated);
        assert!(!view.wants_ticks(), "hidden: no tick is wanted");
        view.set_visible(true);
        assert!(view.wants_ticks());
        assert!(
            !view.tick(ms(100)),
            "the first tick after showing starts the clock"
        );
        assert!(view.tick(ms(100)));
    }

    #[test]
    fn a_hidden_gap_does_not_jump_the_loop() {
        // Three frames of 100 ms.
        let mut view = view_of(&gif(3));
        view.set_visible(true);
        assert!(!view.tick(ms(100)));
        assert!(view.tick(ms(100)));
        assert_eq!(view.frame_index(), 1);
        view.set_visible(false);
        assert!(!view.tick(ms(5_000)));
        view.set_visible(true);
        assert!(!view.tick(ms(5_000)), "the time spent hidden is not played");
        assert_eq!(view.frame_index(), 1);
        assert!(view.tick(ms(100)));
        assert_eq!(view.frame_index(), 2);
    }

    #[test]
    fn a_new_request_keeps_the_picture_until_its_answer() {
        let mut view = view_of(&png(4, 3));
        assert_eq!(view.status(), Status::Still);
        let _ = view.start(Arc::new(png(2, 2)));
        assert_eq!(
            view.status(),
            Status::Still,
            "the picture flashed back to loading"
        );
    }

    #[test]
    fn a_first_frame_over_the_byte_cap_is_a_still() {
        // Two solid frames of 4096 x 4096 RGBA: each is exactly MAX_BYTES, so the second one
        // goes over the budget and only the first is kept, as a still.
        let view = view_of(&solid_gif(4096, 4096, 2));
        assert_eq!(view.status(), Status::Still);
    }

    #[test]
    fn a_hidden_animation_does_not_move() {
        let mut view = view_of(&gif(3));
        assert!(!view.tick(ms(500)));
        view.set_visible(true);
        view.set_visible(false);
        assert!(!view.tick(ms(500)));
    }

    #[test]
    fn a_paused_animation_shows_its_first_frame() {
        let mut view = view_of(&gif(3));
        view.set_visible(true);
        assert!(!view.tick(ms(100)));
        assert!(view.tick(ms(100)));
        assert_eq!(view.frame_index(), 1);
        view.set_visible(false);
        assert_eq!(view.frame_index(), 0, "paused: the first frame");
    }

    #[test]
    fn restart_begins_the_loop_again() {
        let mut view = view_of(&gif(3));
        view.set_visible(true);
        assert!(!view.tick(ms(100)));
        assert!(view.tick(ms(100)));
        view.restart();
        assert_eq!(view.frame_index(), 0);
        assert!(view.is_visible(), "restarting keeps the frame on screen");
    }

    #[test]
    fn reduced_motion_keeps_an_animation_still() {
        let mut view = view_of(&gif(3));
        view.set_visible(true);
        view.set_reduce_motion(true);
        assert!(!view.wants_ticks());
        assert!(!view.tick(ms(500)));
        assert_eq!(view.status(), Status::Animated);
    }

    #[test]
    fn a_stale_answer_is_ignored() {
        let mut view = ImageView::new(None, (320.0, 240.0), None);
        view.load(&png(4, 3));
        let _ = view.start(Arc::new(png(2, 2)));
        let stale = Message {
            generation: 1,
            player: None,
        };
        view.update(stale);
        assert_eq!(view.status(), Status::Still, "the old answer was applied");
    }

    #[test]
    fn the_answer_of_the_last_request_is_applied() {
        let mut view = ImageView::new(None, (320.0, 240.0), None);
        let _ = view.start(Arc::new(png(4, 3)));
        let current = Message {
            generation: view.generation,
            player: decode_picture(&png(4, 3)),
        };
        view.update(current);
        assert_eq!(view.status(), Status::Still);
    }

    #[test]
    fn corrupt_bytes_fail() {
        let view = view_of(b"not an image at all");
        assert_eq!(view.status(), Status::Failed);
    }

    #[test]
    fn the_pixel_limit_is_inclusive() {
        assert!(within_pixel_limit(8_000, 5_000), "exactly MAX_PIXELS");
        assert!(!within_pixel_limit(8_001, 5_000));
        assert!(!within_pixel_limit(u32::MAX, u32::MAX), "no overflow");
    }

    #[test]
    fn a_header_declaring_too_many_pixels_gives_no_picture() {
        // 9000 x 9000 is 81 megapixels. The header is all there is: the picture is refused by
        // the pixel check or by the decoder, and either way it is not decoded (the boundary
        // itself is in `the_pixel_limit_is_inclusive`).
        let view = view_of(&png_declaring(9_000, 9_000));
        assert_eq!(view.status(), Status::Failed);
    }

    #[test]
    fn too_many_frames_show_the_first_frame_only() {
        let view = view_of(&gif(super::super::animation::MAX_FRAMES + 1));
        assert_eq!(view.status(), Status::Still);
    }

    #[test]
    fn the_preview_is_the_picture_once_decoded() {
        let placeholder = Handle::from_rgba(1, 1, vec![0, 0, 0, 255]);
        let mut view = ImageView::new(Some((4, 3)), (320.0, 240.0), Some(placeholder.clone()));
        assert_eq!(
            view.preview(),
            Some(placeholder),
            "loading: the placeholder"
        );
        view.load(&png(4, 3));
        assert!(view.preview().is_some(), "decoded: the first frame");
        let mut failed = ImageView::new(Some((4, 3)), (320.0, 240.0), None);
        failed.load(b"broken");
        assert_eq!(failed.preview(), None, "failed: nothing to show");
    }

    /// The sample hash of the blurhash format, 4 by 3 components.
    const HASH: &str = "LEHV6nWB2yk8pyo0adR*.7kCMdnj";

    /// A 640 by 480 picture shown in a 320 by 240 frame, with its blurhash.
    fn hashed() -> ImageView {
        ImageView::new(Some((640, 480)), (320.0, 240.0), None).with_blurhash(HASH)
    }

    fn sized_side(view: &ImageView) -> Option<(u32, u32)> {
        match view.sized.as_ref()? {
            Handle::Rgba { width, height, .. } => Some((*width, *height)),
            _ => None,
        }
    }

    #[test]
    fn the_sized_placeholder_is_not_decoded_at_construction() {
        let view = hashed();
        assert!(view.placeholder.is_some(), "the small blur is there");
        assert!(view.sized.is_none(), "no frame-sized decode off screen");
    }

    #[test]
    fn the_sized_placeholder_is_decoded_on_screen_and_kept_while_loading() {
        let mut view = hashed();
        view.ensure_sized();
        assert_eq!(sized_side(&view), Some((320, 240)), "the frame's size");
        let _ = view.start(Arc::new(png(4, 3)));
        assert!(view.sized.is_some(), "a request keeps it while loading");
        assert_eq!(
            view.preview().and_then(|h| match h {
                Handle::Rgba { width, .. } => Some(width),
                _ => None,
            }),
            Some(320),
            "the preview is the sized blur"
        );
    }

    #[test]
    fn the_sized_placeholder_is_dropped_by_the_decode_answer() {
        let mut view = hashed();
        view.ensure_sized();
        view.load(&png(4, 3));
        assert_eq!(view.status(), Status::Still);
        assert!(view.sized.is_none());
        assert!(view.placeholder.is_some(), "the small blur stays");
    }

    #[test]
    fn evict_keeps_the_small_placeholder_and_does_not_decode_the_sized_one() {
        let mut view = hashed();
        view.ensure_sized();
        view.load(&png(4, 3));
        assert!(view.evict());
        assert_eq!(view.status(), Status::Loading);
        assert!(view.sized.is_none(), "evict does not decode it");
        assert!(view.placeholder.is_some(), "the small blur is still there");
        assert!(view.preview().is_some());
    }

    #[test]
    fn a_failed_decode_drops_the_sized_placeholder() {
        let mut view = hashed();
        view.ensure_sized();
        view.load(b"broken");
        assert_eq!(view.status(), Status::Failed);
        assert!(view.sized.is_none());
        view.ensure_sized();
        assert!(view.sized.is_none(), "not loading: nothing to draw");
    }

    #[test]
    fn the_view_builds_in_every_status() {
        let mut view = ImageView::new(Some((4, 3)), (320.0, 240.0), None);
        let _ = view.view::<()>(None);
        view.load(b"broken");
        let _ = view.view(Some(()));
        view.load(&gif(2));
        let _ = view.view::<()>(None);
    }
}

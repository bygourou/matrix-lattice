//! Animated GIF, WebP and APNG (W5.10): the frames, and the player that picks the one to show.
//!
//! [`Player`] is plain state: the frames, where each one starts in the loop, and the time
//! played so far. The caller feeds it the elapsed time with [`Player::advance`]. It never reads
//! a clock, so it is tested without time. The decode runs off the UI thread, in
//! [`super::image`]; this module holds the limits and the frame list, and [`decode_animation`]
//! reads the frames of a GIF, an animated WebP or an APNG.

use std::io::Cursor;
use std::time::Duration;

use iced::widget::image::Handle;
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Frames, ImageDecoder, ImageFormat, Limits};

use super::image::MAX_ALLOC;

/// Shortest delay kept as written. A shorter one, which GIF writers use for "as fast as
/// possible", gets [`DEFAULT_DELAY`], as browsers give it.
pub const MIN_DELAY: Duration = Duration::from_millis(20);

/// Delay of a frame that asks for less than [`MIN_DELAY`].
pub const DEFAULT_DELAY: Duration = Duration::from_millis(100);

/// Most frames of an animation kept. A longer one shows its first frame only.
pub const MAX_FRAMES: usize = 200;

/// Most RGBA bytes of an animation kept (64 MiB). A bigger one shows its first frame only.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;

/// One frame: its pixels, and how long it stays on screen.
#[derive(Clone, Debug)]
pub struct Frame {
    pub handle: Handle,
    pub delay: Duration,
}

/// The frames of an animation and the time played through the loop.
#[derive(Clone, Debug)]
pub struct Player {
    frames: Vec<Frame>,
    /// Where each frame starts in the loop. The first one starts at zero.
    starts: Vec<Duration>,
    /// The length of one loop. Never zero: every delay is at least [`MIN_DELAY`].
    total: Duration,
    /// The time into the loop.
    position: Duration,
    /// The index of the frame at `position`.
    index: usize,
}

impl Player {
    /// A player over `frames`, starting at the first one. Delays under [`MIN_DELAY`] become
    /// [`DEFAULT_DELAY`]. `None` when there is no frame.
    pub fn new(mut frames: Vec<Frame>) -> Option<Self> {
        if frames.is_empty() {
            return None;
        }
        let mut starts = Vec::with_capacity(frames.len());
        let mut total = Duration::ZERO;
        for frame in &mut frames {
            if frame.delay < MIN_DELAY {
                frame.delay = DEFAULT_DELAY;
            }
            starts.push(total);
            total = total.saturating_add(frame.delay);
        }
        Some(Self {
            frames,
            starts,
            total,
            position: Duration::ZERO,
            index: 0,
        })
    }

    /// The memory the decoded frames take, in bytes (RGBA).
    pub fn bytes(&self) -> usize {
        self.frames
            .iter()
            .map(|frame| match &frame.handle {
                Handle::Rgba { width, height, .. } => (*width as usize)
                    .saturating_mul(*height as usize)
                    .saturating_mul(4),
                _ => 0,
            })
            .sum()
    }

    /// Whether there is more than one frame, so that the image moves.
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// The index of the frame shown now.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The frame shown now.
    pub fn current(&self) -> &Frame {
        &self.frames[self.index]
    }

    /// The first frame: what a still or a reduced-motion view shows.
    pub fn first(&self) -> &Frame {
        &self.frames[0]
    }

    /// The index of the frame shown `at` into the loop. Times past one loop wrap around.
    pub fn frame_index_at(&self, at: Duration) -> usize {
        let at = wrap(at, self.total);
        self.starts
            .partition_point(|start| *start <= at)
            .saturating_sub(1)
    }

    /// Puts the loop back at its first frame.
    pub fn rewind(&mut self) {
        self.position = Duration::ZERO;
        self.index = 0;
    }

    /// Moves the time on by `elapsed` and picks the frame at the new time. Returns whether the
    /// frame shown changed, so that the caller redraws only then.
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        if !self.is_animated() {
            return false;
        }
        self.position = wrap(self.position.saturating_add(elapsed), self.total);
        let next = self.frame_index_at(self.position);
        let changed = next != self.index;
        self.index = next;
        changed
    }
}

/// `at` within one loop of length `total` (`total` is never zero).
fn wrap(at: Duration, total: Duration) -> Duration {
    let rest = at.as_nanos() % total.as_nanos();
    // `rest` is below `total`, so the seconds fit in a u64 for any loop of a GIF.
    Duration::new((rest / 1_000_000_000) as u64, (rest % 1_000_000_000) as u32)
}

/// Whether an animation of `frames` frames and `bytes` RGBA bytes is kept whole.
pub fn within_limits(frames: usize, bytes: usize) -> bool {
    frames <= MAX_FRAMES && bytes <= MAX_BYTES
}

/// The frames of the GIF, animated WebP or APNG in `bytes`. `None` when it does not decode, or
/// when it is not an animation (a still image takes the still path). Over [`MAX_FRAMES`] or
/// [`MAX_BYTES`], only the first frame is kept, so the image shows as a still.
pub(super) fn decode_animation(format: ImageFormat, bytes: &[u8]) -> Option<Vec<Frame>> {
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
            // The same allocation cap as the still path. The frame budget is checked in `collect`.
            let mut limits = Limits::default();
            limits.max_alloc = Some(MAX_ALLOC);
            decoder.set_limits(limits).ok()?;
            collect(decoder.into_frames())
        }
        ImageFormat::WebP => {
            // image 0.25 gives the WebP decoder no limits: its canvas is bounded by the header
            // pixel check of the caller, and its frames by the budget in `collect`.
            let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            collect(decoder.into_frames())
        }
        ImageFormat::Png => {
            let mut decoder = PngDecoder::new(Cursor::new(bytes)).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            let mut limits = Limits::default();
            limits.max_alloc = Some(MAX_ALLOC);
            decoder.set_limits(limits).ok()?;
            collect(decoder.apng().ok()?.into_frames())
        }
        _ => None,
    }
}

/// Decodes the frames of `frames` until the end, a broken frame, or the first frame that goes
/// over the limits. A broken frame after the first ends the animation there, so the frames read
/// so far stay on screen. Over the limits, only the first frame is kept: alone, even over the
/// byte cap, it is the still, so the picture is not decoded a second time.
fn collect(frames: Frames<'_>) -> Option<Vec<Frame>> {
    let mut kept: Vec<Frame> = Vec::new();
    let mut bytes = 0usize;
    for frame in frames {
        let Ok(frame) = frame else { break };
        let delay = Duration::from(frame.delay());
        let buffer = frame.into_buffer();
        let (width, height) = buffer.dimensions();
        bytes = bytes.saturating_add(buffer.as_raw().len());
        let over = !within_limits(kept.len() + 1, bytes);
        if over && !kept.is_empty() {
            kept.truncate(1);
            break;
        }
        kept.push(Frame {
            handle: Handle::from_rgba(width, height, buffer.into_raw()),
            delay,
        });
        if over {
            break;
        }
    }
    if kept.is_empty() {
        return None;
    }
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(delay_ms: u64) -> Frame {
        Frame {
            handle: Handle::from_rgba(1, 1, vec![0, 0, 0, 255]),
            delay: Duration::from_millis(delay_ms),
        }
    }

    fn three() -> Player {
        // Starts at 0, 100 and 300 ms; one loop is 600 ms.
        Player::new(vec![frame(100), frame(200), frame(300)]).expect("three frames")
    }

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn no_frame_is_no_player() {
        assert!(Player::new(Vec::new()).is_none());
    }

    #[test]
    fn frame_is_picked_by_its_start_time() {
        let player = three();
        assert_eq!(player.frame_index_at(ms(0)), 0);
        assert_eq!(player.frame_index_at(ms(99)), 0);
        assert_eq!(player.frame_index_at(ms(100)), 1);
        assert_eq!(player.frame_index_at(ms(299)), 1);
        assert_eq!(player.frame_index_at(ms(300)), 2);
        assert_eq!(player.frame_index_at(ms(599)), 2);
    }

    #[test]
    fn the_loop_wraps_around() {
        let player = three();
        assert_eq!(player.frame_index_at(ms(600)), 0);
        assert_eq!(player.frame_index_at(ms(1_150)), 2);
        assert_eq!(player.frame_index_at(ms(1_300)), 1);
    }

    #[test]
    fn advance_reports_only_a_change_of_frame() {
        let mut player = three();
        assert!(!player.advance(ms(50)));
        assert_eq!(player.index(), 0);
        assert!(player.advance(ms(60)));
        assert_eq!(player.index(), 1);
        assert!(!player.advance(ms(10)));
    }

    #[test]
    fn advance_loops_back_to_the_first_frame() {
        let mut player = three();
        player.advance(ms(350));
        assert_eq!(player.index(), 2);
        assert!(player.advance(ms(250)));
        assert_eq!(player.index(), 0);
    }

    #[test]
    fn short_delays_get_the_default_delay() {
        let player = Player::new(vec![frame(0), frame(5), frame(40)]).expect("frames");
        assert_eq!(player.starts, vec![ms(0), ms(100), ms(200)]);
        assert_eq!(player.total, ms(240));
    }

    #[test]
    fn rewind_puts_the_loop_back_at_the_first_frame() {
        let mut player = three();
        player.advance(ms(350));
        assert_eq!(player.index(), 2);
        player.rewind();
        assert_eq!(player.index(), 0);
        assert!(player.advance(ms(100)));
        assert_eq!(player.index(), 1);
    }

    #[test]
    fn a_still_never_moves() {
        let mut player = Player::new(vec![frame(100)]).expect("one frame");
        assert!(!player.is_animated());
        assert!(!player.advance(ms(10_000)));
        assert_eq!(player.index(), 0);
    }

    #[test]
    fn a_huge_elapsed_time_does_not_overflow() {
        let mut player = three();
        player.advance(Duration::MAX);
        assert!(player.index() < 3);
        player.advance(Duration::MAX);
        assert!(player.index() < 3);
    }

    #[test]
    fn limits_are_inclusive() {
        assert!(within_limits(MAX_FRAMES, MAX_BYTES));
        assert!(!within_limits(MAX_FRAMES + 1, 0));
        assert!(!within_limits(1, MAX_BYTES + 1));
    }
}

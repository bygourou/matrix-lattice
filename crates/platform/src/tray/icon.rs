//! Procedural tray icon: a placeholder drawn in code, so no image asset or image crate is
//! needed. The OS tray implementations turn the [`IconRgba`] buffer into their own icon.
//!
//! The colours are placeholders pending the real logo. They are not UI theme colours.

use super::TrayState;

/// Placeholder body colour (blue), as RGBA.
const BODY_RGBA: [u8; 4] = [0x1F, 0x6F, 0xEB, 0xFF];
/// Placeholder dot colour for unread messages (green), as RGBA.
const UNREAD_RGBA: [u8; 4] = [0x2E, 0xA0, 0x43, 0xFF];
/// Placeholder dot colour for a highlight or mention (red), as RGBA.
const HIGHLIGHT_RGBA: [u8; 4] = [0xE5, 0x48, 0x4D, 0xFF];

/// Radius of the body circle, as a fraction of the icon side (covers 80% of the square).
const BODY_RADIUS: f32 = 0.4;
/// Centre of the dot, as a fraction of the icon side (bottom-right).
const DOT_CENTRE: f32 = 0.78;
/// Radius of the dot, as a fraction of the icon side.
const DOT_RADIUS: f32 = 0.2;

/// Largest side rendered, in pixels. Bigger requests are clamped to this, so the buffer
/// stays at most `512 * 512 * 4` bytes.
pub const MAX_SIZE: u32 = 512;

/// Smallest side rendered, in pixels, for a non-zero request. Below 2 the dot could not
/// be drawn, so a request of 1 gives 2.
const MIN_SIZE: u32 = 2;

/// A square RGBA8 image, rows top to bottom, four bytes per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRgba {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Renders the icon for `state` as a square. The side is `size`, clamped to
/// [`MAX_SIZE`]; `size` 0 gives a 1x1 transparent image, and `size` 1 is drawn at 2x2
/// (the smallest icon that can hold the dot). The output is deterministic.
pub fn render(state: TrayState, size: u32) -> IconRgba {
    if size == 0 {
        return IconRgba {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
    }

    let side_px = size.clamp(MIN_SIZE, MAX_SIZE);
    let side_len = side_px as usize;
    let side = side_px as f32;
    let body_centre = side / 2.0;
    let body_radius = side * BODY_RADIUS;
    let dot_centre = side * DOT_CENTRE;
    let dot_radius = side * DOT_RADIUS;
    let dot = match state {
        TrayState::Idle => None,
        TrayState::Unread => Some(UNREAD_RGBA),
        TrayState::Highlight => Some(HIGHLIGHT_RGBA),
    };

    let mut rgba = Vec::with_capacity(side_len * side_len * 4);
    for y in 0..side_len {
        for x in 0..side_len {
            // Sample at the pixel centre.
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let pixel = match dot {
                Some(colour) if inside(px, py, dot_centre, dot_centre, dot_radius) => colour,
                _ if inside(px, py, body_centre, body_centre, body_radius) => BODY_RGBA,
                _ => [0, 0, 0, 0],
            };
            rgba.extend_from_slice(&pixel);
        }
    }

    IconRgba {
        width: side_px,
        height: side_px,
        rgba,
    }
}

/// Returns `true` when `(px, py)` lies in the circle of `radius` around `(cx, cy)`.
fn inside(px: f32, py: f32, cx: f32, cy: f32, radius: f32) -> bool {
    let (dx, dy) = (px - cx, py - cy);
    dx * dx + dy * dy <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the RGBA bytes of pixel `(x, y)`.
    fn pixel(icon: &IconRgba, x: usize, y: usize) -> &[u8] {
        let width = icon.width as usize;
        let idx = (y * width + x) * 4;
        &icon.rgba[idx..idx + 4]
    }

    #[test]
    fn icon_buffer_length_matches_size() {
        for size in [
            0,
            1,
            2,
            16,
            22,
            32,
            64,
            MAX_SIZE,
            MAX_SIZE + 1,
            1 << 20,
            u32::MAX,
        ] {
            for state in [TrayState::Idle, TrayState::Unread, TrayState::Highlight] {
                let icon = render(state, size);
                assert_eq!(icon.width, icon.height);
                let side = icon.width as usize;
                assert_eq!(icon.rgba.len(), side * side * 4);
            }
        }
    }

    #[test]
    fn icon_size_is_clamped_to_max() {
        for size in [MAX_SIZE + 1, 1 << 20, u32::MAX] {
            let icon = render(TrayState::Unread, size);
            assert_eq!(icon.width, MAX_SIZE);
            assert_eq!(icon.height, MAX_SIZE);
            assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        }
    }

    #[test]
    fn icon_corner_is_transparent_and_centre_opaque() {
        let icon = render(TrayState::Idle, 32);
        assert_eq!(pixel(&icon, 0, 0)[3], 0);
        assert_eq!(pixel(&icon, 31, 0)[3], 0);
        assert_eq!(pixel(&icon, 0, 31)[3], 0);
        assert_eq!(pixel(&icon, 31, 31)[3], 0);
        assert_eq!(pixel(&icon, 16, 16), BODY_RGBA);
    }

    #[test]
    fn icon_states_differ_in_dot_pixel() {
        for size in [2, 3, 16, 22, 32] {
            // Pixel at the dot centre, inside the dot in every state that shows one.
            let dot = (size as f32 * DOT_CENTRE) as usize;

            let idle = render(TrayState::Idle, size);
            let unread = render(TrayState::Unread, size);
            let highlight = render(TrayState::Highlight, size);

            assert_eq!(pixel(&unread, dot, dot), UNREAD_RGBA, "size {size}");
            assert_eq!(pixel(&highlight, dot, dot), HIGHLIGHT_RGBA, "size {size}");
            assert_ne!(pixel(&idle, dot, dot), UNREAD_RGBA, "size {size}");
            assert_ne!(pixel(&idle, dot, dot), HIGHLIGHT_RGBA, "size {size}");
        }
        assert_ne!(UNREAD_RGBA, HIGHLIGHT_RGBA);
    }

    #[test]
    fn icon_size_zero_is_one_pixel() {
        let icon = render(TrayState::Highlight, 0);
        assert_eq!(icon.width, 1);
        assert_eq!(icon.height, 1);
        assert_eq!(icon.rgba, vec![0, 0, 0, 0]);
    }

    #[test]
    fn icon_size_one_is_two_by_two_with_dot() {
        let icon = render(TrayState::Unread, 1);
        assert_eq!(icon.width, 2);
        assert_eq!(icon.height, 2);
        assert_eq!(pixel(&icon, 1, 1), UNREAD_RGBA);
    }
}

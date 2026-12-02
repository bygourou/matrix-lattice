//! Windows badge: an overlay icon on the taskbar button (`ITaskbarList3::SetOverlayIcon`).
//!
//! The overlay is a 16x16 disc with the label drawn in a 3x5 pixel font: the count, or
//! `99+`. The disc is red when a highlight is unread, blue otherwise. The icon is
//! rendered in memory, so no resource file is needed.
//!
//! COM is initialised on the calling thread for each `set`, and the taskbar object is
//! created and dropped there too. The COM interface is not `Send`, so it is not stored.
//!
//! This file cannot be compiled on Linux. Its pure render functions have unit tests, but
//! those run only on Windows (CI), and nothing has been run on a real taskbar.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicIsize, Ordering};

use lattice_core::ports::PortError;
use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId,
    HICON, ICONINFO, IsWindowVisible,
};
use windows::core::{BOOL, IUnknown, PCWSTR};

use super::Badge;
use super::UnreadBadge;
use super::label;

const SIZE: usize = 16;
const NORMAL_RGB: [u8; 3] = [0x1e, 0x66, 0xf5];
const HIGHLIGHT_RGB: [u8; 3] = [0xd9, 0x2d, 0x20];
const TEXT_RGB: [u8; 3] = [0xff, 0xff, 0xff];

const GLYPH_WIDTH: usize = 3;
const GLYPH_HEIGHT: usize = 5;
const GLYPH_GAP: usize = 1;

/// Taskbar overlay badge of one window.
#[derive(Debug)]
pub struct TaskbarBadge {
    /// The raw `HWND` of the window; 0 until the main window is found.
    hwnd: AtomicIsize,
    /// The overlay icon currently shown, as a raw `HICON`. Stored as an integer so the
    /// struct stays `Send` and `Sync`.
    current: Mutex<Option<isize>>,
}

impl TaskbarBadge {
    /// Badge for the window `hwnd` (the raw `HWND` value of the main window).
    pub fn new(hwnd: isize) -> Self {
        Self {
            hwnd: AtomicIsize::new(hwnd),
            current: Mutex::new(None),
        }
    }

    /// Badge for the app's main window, found on the first [`UnreadBadge::set`] that sees it:
    /// the first visible top-level window of this process without an owner. Until the window
    /// is shown, `set` fails with [`PortError::Unavailable`] (the caller retries on the next
    /// change).
    pub fn for_main_window() -> Self {
        Self::new(0)
    }

    /// The window handle, looking up the main window when it is not known yet.
    fn window(&self) -> Result<HWND, PortError> {
        let known = self.hwnd.load(Ordering::SeqCst);
        if known != 0 {
            return Ok(HWND(known as *mut c_void));
        }
        let found = find_main_window()
            .ok_or_else(|| PortError::Unavailable("the main window is not shown yet".to_owned()))?;
        self.hwnd.store(found.0 as isize, Ordering::SeqCst);
        Ok(found)
    }
}

/// The first visible, unowned top-level window of this process.
fn find_main_window() -> Option<HWND> {
    let mut found: isize = 0;
    // SAFETY: the callback runs synchronously during the call and writes only to `found`, which
    // outlives it. A stop from the callback makes the call return an error, which is expected.
    let _ = unsafe { EnumWindows(Some(pick_main_window), LPARAM(&raw mut found as isize)) };
    (found != 0).then_some(HWND(found as *mut c_void))
}

/// `EnumWindows` callback: stores the first window of this process that is visible and has no
/// owner into the `isize` that `data` points to, then stops.
unsafe extern "system" fn pick_main_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let mut pid = 0u32;
    // SAFETY: `hwnd` comes from EnumWindows; `pid` is a local the call writes to.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    // SAFETY: read-only queries on a window handle from EnumWindows.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    // SAFETY: as above; an error means "no owner".
    let owned = unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok();
    if pid == std::process::id() && visible && !owned {
        // SAFETY: `data` is the address of the `isize` in `find_main_window`, alive during the
        // enumeration.
        unsafe { *(data.0 as *mut isize) = hwnd.0 as isize };
        return BOOL(0);
    }
    BOOL(1)
}

impl UnreadBadge for TaskbarBadge {
    fn set(&self, badge: Badge) -> Result<(), PortError> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let _com = ComScope::enter()?;
        let hwnd = self.window()?;
        let taskbar = create_taskbar()?;

        let icon = match label(badge.count) {
            Some(text) => Some(create_icon(&text, badge.highlight)?),
            None => None,
        };
        let hicon = icon.unwrap_or(HICON(std::ptr::null_mut()));
        // SAFETY: `taskbar` is a live ITaskbarList3 created on this thread, and `hwnd` is
        // the window handle given to `new` or found by `window`. A null icon removes the overlay.
        let result = unsafe { taskbar.SetOverlayIcon(hwnd, hicon, PCWSTR::null()) };
        if let Err(err) = result {
            destroy_icon(hicon);
            return Err(PortError::Failed(format!("SetOverlayIcon failed: {err}")));
        }

        // The taskbar no longer shows the previous icon, so it can be destroyed.
        let previous = std::mem::replace(&mut *current, icon.map(|icon| icon.0 as isize));
        if let Some(previous) = previous {
            destroy_icon(HICON(previous as *mut c_void));
        }
        Ok(())
    }
}

/// Balances one `CoInitializeEx` on the current thread. When the thread was already
/// initialised with another model, COM is left as it is and nothing is undone.
struct ComScope {
    owned: bool,
}

impl ComScope {
    fn enter() -> Result<Self, PortError> {
        // SAFETY: called on the current thread with no reserved argument. A successful
        // call is paired with CoUninitialize in `Drop`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { owned: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { owned: false })
        } else {
            Err(PortError::Failed(format!("CoInitializeEx failed: {hr:?}")))
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: paired with the successful CoInitializeEx of `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Creates the taskbar object for this thread and initialises it.
fn create_taskbar() -> Result<ITaskbarList3, PortError> {
    // SAFETY: TaskbarList is the class id of the taskbar object, which implements
    // ITaskbarList3. COM is initialised on this thread by `ComScope::enter`.
    let taskbar: ITaskbarList3 =
        unsafe { CoCreateInstance(&TaskbarList, None::<&IUnknown>, CLSCTX_INPROC_SERVER) }
            .map_err(|err| PortError::Failed(format!("no taskbar object: {err}")))?;
    // SAFETY: HrInit is called once, on the new object, before any other method.
    unsafe { taskbar.HrInit() }
        .map_err(|err| PortError::Failed(format!("ITaskbarList::HrInit failed: {err}")))?;
    Ok(taskbar)
}

/// Renders `text` on a disc and returns the icon handle.
fn create_icon(text: &str, highlight: bool) -> Result<HICON, PortError> {
    let color_bits = render_bgra(text, highlight);
    let mask_bits = render_mask();
    let size = SIZE as i32;
    // SAFETY: both buffers outlive the calls, and their layouts match the declared
    // 32 bpp colour and 1 bpp mask bitmaps (rows padded to 16 bits).
    let color = unsafe { CreateBitmap(size, size, 1, 32, Some(color_bits.as_ptr().cast())) };
    let mask = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast())) };
    if color.0.is_null() || mask.0.is_null() {
        delete_bitmap(color);
        delete_bitmap(mask);
        return Err(PortError::Failed("CreateBitmap failed".to_owned()));
    }

    let info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    // SAFETY: `info` is a valid ICONINFO that lives across the call. The system copies
    // the bitmaps, so the local ones are deleted afterwards.
    let icon = unsafe { CreateIconIndirect(&info) };
    delete_bitmap(color);
    delete_bitmap(mask);
    icon.map_err(|err| PortError::Failed(format!("CreateIconIndirect failed: {err}")))
}

fn delete_bitmap(bitmap: HBITMAP) {
    if bitmap.0.is_null() {
        return;
    }
    // SAFETY: the bitmap was created by CreateBitmap and is deleted once, here.
    let _ = unsafe { DeleteObject(bitmap.into()) };
}

fn destroy_icon(icon: HICON) {
    if icon.0.is_null() {
        return;
    }
    // SAFETY: the icon was created by `create_icon` and is destroyed once, after the
    // taskbar stopped showing it.
    if let Err(err) = unsafe { DestroyIcon(icon) } {
        tracing::warn!(%err, "DestroyIcon failed for the taskbar overlay");
    }
}

/// Whether the pixel `(x, y)` lies inside the disc. Works on doubled coordinates so the
/// pixel centres and the radius stay integers.
fn in_disc(x: usize, y: usize) -> bool {
    let size = SIZE as i64;
    let dx = 2 * x as i64 + 1 - size;
    let dy = 2 * y as i64 + 1 - size;
    dx * dx + dy * dy <= size * size
}

/// 3x5 glyphs, one row per entry, the top three bits of each row (left to right).
fn glyph(c: char) -> Option<[u8; GLYPH_HEIGHT]> {
    Some(match c {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        _ => return None,
    })
}

/// Which pixels of the canvas are text, centred. Characters with no glyph are skipped.
fn text_pixels(text: &str) -> [[bool; SIZE]; SIZE] {
    let mut pixels = [[false; SIZE]; SIZE];
    let glyphs: Vec<[u8; GLYPH_HEIGHT]> = text.chars().filter_map(glyph).collect();
    if glyphs.is_empty() {
        return pixels;
    }
    let width = glyphs.len() * GLYPH_WIDTH + (glyphs.len() - 1) * GLYPH_GAP;
    let left = SIZE.saturating_sub(width) / 2;
    let top = (SIZE - GLYPH_HEIGHT) / 2;
    for (index, rows) in glyphs.iter().enumerate() {
        let origin = left + index * (GLYPH_WIDTH + GLYPH_GAP);
        for (dy, &row) in rows.iter().enumerate() {
            for dx in 0..GLYPH_WIDTH {
                let lit = (row >> (GLYPH_WIDTH - 1 - dx)) & 1 == 1;
                let (x, y) = (origin + dx, top + dy);
                if lit && x < SIZE && y < SIZE {
                    pixels[y][x] = true;
                }
            }
        }
    }
    pixels
}

/// The colour bitmap as BGRA bytes, row by row. Outside the disc the pixel is fully
/// transparent.
fn render_bgra(text: &str, highlight: bool) -> Vec<u8> {
    let disc = if highlight { HIGHLIGHT_RGB } else { NORMAL_RGB };
    let text = text_pixels(text);
    let mut bgra = Vec::with_capacity(SIZE * SIZE * 4);
    for (y, row) in text.iter().enumerate() {
        for (x, &is_text) in row.iter().enumerate() {
            if !in_disc(x, y) {
                bgra.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let [r, g, b] = if is_text { TEXT_RGB } else { disc };
            bgra.extend_from_slice(&[b, g, r, 0xff]);
        }
    }
    bgra
}

/// The 1 bpp AND mask: a set bit makes the pixel transparent. Each row is two bytes.
fn render_mask() -> Vec<u8> {
    const ROW_BYTES: usize = SIZE / 8;
    let mut mask = vec![0u8; ROW_BYTES * SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            if !in_disc(x, y) {
                mask[y * ROW_BYTES + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(bgra: &[u8], x: usize, y: usize) -> &[u8] {
        let start = (y * SIZE + x) * 4;
        &bgra[start..start + 4]
    }

    #[test]
    fn disc_covers_centre_not_corners() {
        assert!(in_disc(8, 8));
        assert!(in_disc(0, 8));
        assert!(!in_disc(0, 0));
        assert!(!in_disc(15, 15));
    }

    #[test]
    fn empty_text_has_no_text_pixels() {
        assert!(text_pixels("").iter().flatten().all(|&lit| !lit));
        assert!(text_pixels("x").iter().flatten().all(|&lit| !lit));
    }

    #[test]
    fn text_pixels_are_drawn() {
        let lit = text_pixels("1")
            .iter()
            .flatten()
            .filter(|&&lit| lit)
            .count();
        assert!(lit > 0);
    }

    #[test]
    fn label_99_plus_stays_inside_the_disc_width() {
        let pixels = text_pixels("99+");
        for row in &pixels {
            assert!(!row[0] && !row[1] && !row[13] && !row[14] && !row[15]);
        }
        assert!(pixels.iter().flatten().any(|&lit| lit));
    }

    #[test]
    fn bgra_is_transparent_outside_the_disc() {
        let bgra = render_bgra("1", false);
        assert_eq!(bgra.len(), SIZE * SIZE * 4);
        assert_eq!(pixel(&bgra, 0, 0), &[0, 0, 0, 0]);
    }

    #[test]
    fn bgra_centre_uses_the_highlight_colour() {
        let [r, g, b] = HIGHLIGHT_RGB;
        let bgra = render_bgra("", true);
        assert_eq!(pixel(&bgra, 8, 8), &[b, g, r, 0xff]);
    }

    #[test]
    fn mask_marks_corners_transparent() {
        let mask = render_mask();
        assert_eq!(mask.len(), 2 * SIZE);
        assert_ne!(mask[0] & 0x80, 0);
        // Centre pixel (8, 8) is opaque: byte 8 * 2 + 1, bit 0x80 clear.
        assert_eq!(mask[8 * 2 + 1] & 0x80, 0);
    }
}

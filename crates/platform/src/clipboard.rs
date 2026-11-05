//! Clipboard access (text and RGBA images). Behind the [`Clipboard`] trait so no
//! other crate depends on `arboard`.

use std::borrow::Cow;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lattice_core::ports::PortError;

/// An RGBA8 image: `rgba.len()` must equal `width * height * 4`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Text and image access to the clipboard.
///
/// Every method blocks on the OS (X11, Wayland and Windows round-trips). Call them off
/// the UI thread, for example with `spawn_blocking` from `core` or `app`.
pub trait Clipboard: Send + Sync + 'static {
    /// Returns the clipboard text, or `None` when it holds no text.
    fn get_text(&self) -> Result<Option<String>, PortError>;
    fn set_text(&self, text: &str) -> Result<(), PortError>;
    /// Returns the clipboard image, or `None` when it holds no image.
    fn get_image(&self) -> Result<Option<ClipboardImage>, PortError>;
    /// Fails with `PortError::Failed` when the buffer length does not match the size.
    fn set_image(&self, image: &ClipboardImage) -> Result<(), PortError>;
}

/// Checks that an image buffer has exactly `width * height * 4` bytes.
///
/// A zero-sized image (width or height 0) with an empty buffer is accepted.
pub fn validate_image(image: &ClipboardImage) -> Result<(), PortError> {
    let expected = image
        .width
        .checked_mul(image.height)
        .and_then(|pixels| pixels.checked_mul(4));
    if expected == Some(image.rgba.len()) {
        Ok(())
    } else {
        Err(PortError::Failed(format!(
            "image is {}x{} but its buffer has {} bytes",
            image.width,
            image.height,
            image.rgba.len()
        )))
    }
}

/// The OS clipboard. One `arboard::Clipboard` is created on first use and kept, because
/// on X11 and Wayland the content lives in the process that set it. If creating it
/// fails, the error is returned and creation is retried on the next call.
#[derive(Default)]
pub struct SystemClipboard {
    inner: Mutex<Option<arboard::Clipboard>>,
}

impl std::fmt::Debug for SystemClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SystemClipboard")
    }
}

impl SystemClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `op` on the kept clipboard, creating it first when needed.
    fn with<T>(
        &self,
        op: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, arboard::Error> {
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let clipboard = match &mut *guard {
            Some(clipboard) => clipboard,
            slot => slot.insert(arboard::Clipboard::new()?),
        };
        op(clipboard)
    }
}

impl Clipboard for SystemClipboard {
    fn get_text(&self) -> Result<Option<String>, PortError> {
        match self.with(|clipboard| clipboard.get_text()) {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(map_error(err)),
        }
    }

    fn set_text(&self, text: &str) -> Result<(), PortError> {
        self.with(|clipboard| clipboard.set_text(text))
            .map_err(map_error)
    }

    fn get_image(&self) -> Result<Option<ClipboardImage>, PortError> {
        match self.with(|clipboard| clipboard.get_image()) {
            Ok(image) => Ok(Some(ClipboardImage {
                width: image.width,
                height: image.height,
                rgba: image.bytes.into_owned(),
            })),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(map_error(err)),
        }
    }

    fn set_image(&self, image: &ClipboardImage) -> Result<(), PortError> {
        validate_image(image)?;
        let data = arboard::ImageData {
            width: image.width,
            height: image.height,
            bytes: Cow::Borrowed(&image.rgba),
        };
        self.with(|clipboard| clipboard.set_image(data))
            .map_err(map_error)
    }
}

/// Missing clipboard support is `Unavailable`; everything else is `Failed`.
fn map_error(err: arboard::Error) -> PortError {
    match err {
        arboard::Error::ClipboardNotSupported => PortError::Unavailable(err.to_string()),
        other => PortError::Failed(other.to_string()),
    }
}

/// In-memory clipboard for tests. Like the OS clipboard it holds one item at a
/// time: setting text replaces an image and the reverse.
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    content: Mutex<Content>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Content {
    #[default]
    Empty,
    Text(String),
    Image(ClipboardImage),
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Content> {
        self.content.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clipboard for MemoryClipboard {
    fn get_text(&self) -> Result<Option<String>, PortError> {
        Ok(match &*self.lock() {
            Content::Text(text) => Some(text.clone()),
            _ => None,
        })
    }

    fn set_text(&self, text: &str) -> Result<(), PortError> {
        *self.lock() = Content::Text(text.to_owned());
        Ok(())
    }

    fn get_image(&self) -> Result<Option<ClipboardImage>, PortError> {
        Ok(match &*self.lock() {
            Content::Image(image) => Some(image.clone()),
            _ => None,
        })
    }

    fn set_image(&self, image: &ClipboardImage) -> Result<(), PortError> {
        validate_image(image)?;
        *self.lock() = Content::Image(image.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: usize, height: usize) -> ClipboardImage {
        ClipboardImage {
            width,
            height,
            rgba: vec![7; width * height * 4],
        }
    }

    #[test]
    fn memory_clipboard_roundtrips_text() {
        let clipboard = MemoryClipboard::new();
        assert_eq!(clipboard.get_text(), Ok(None));
        assert!(clipboard.set_text("hello").is_ok());
        assert_eq!(clipboard.get_text(), Ok(Some("hello".to_owned())));
        assert_eq!(clipboard.get_image(), Ok(None));
    }

    #[test]
    fn memory_clipboard_roundtrips_image() {
        let clipboard = MemoryClipboard::new();
        let sent = image(2, 3);
        assert!(clipboard.set_image(&sent).is_ok());
        assert_eq!(clipboard.get_image(), Ok(Some(sent)));
        assert_eq!(clipboard.get_text(), Ok(None));
    }

    #[test]
    fn set_image_rejects_wrong_buffer_length() {
        let mut bad = image(2, 2);
        bad.rgba.pop();
        assert!(matches!(validate_image(&bad), Err(PortError::Failed(_))));

        let clipboard = MemoryClipboard::new();
        assert!(matches!(
            clipboard.set_image(&bad),
            Err(PortError::Failed(_))
        ));
        assert_eq!(clipboard.get_image(), Ok(None));
    }

    #[test]
    fn memory_clipboard_text_replaces_image() {
        let clipboard = MemoryClipboard::new();
        assert!(clipboard.set_image(&image(1, 1)).is_ok());
        assert!(clipboard.set_text("after").is_ok());
        assert_eq!(clipboard.get_image(), Ok(None));
        assert_eq!(clipboard.get_text(), Ok(Some("after".to_owned())));
    }

    #[test]
    fn memory_clipboard_image_replaces_text() {
        let clipboard = MemoryClipboard::new();
        assert!(clipboard.set_text("before").is_ok());
        let sent = image(1, 2);
        assert!(clipboard.set_image(&sent).is_ok());
        assert_eq!(clipboard.get_text(), Ok(None));
        assert_eq!(clipboard.get_image(), Ok(Some(sent)));
    }

    #[test]
    fn map_error_maps_missing_support_to_unavailable() {
        let mapped = map_error(arboard::Error::ClipboardNotSupported);
        assert!(matches!(mapped, PortError::Unavailable(_)));
    }

    #[test]
    fn map_error_maps_other_errors_to_failed() {
        let mapped = map_error(arboard::Error::Unknown {
            description: "boom".into(),
        });
        assert!(matches!(&mapped, PortError::Failed(msg) if msg.contains("boom")));
    }

    #[test]
    fn validate_image_rejects_overflowing_size() {
        let huge = ClipboardImage {
            width: usize::MAX,
            height: 2,
            rgba: Vec::new(),
        };
        assert!(matches!(validate_image(&huge), Err(PortError::Failed(_))));
    }
}

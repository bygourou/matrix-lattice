//! Media widgets (W5.10, M1): the image of a message, the animated GIF and WebP, the blurhash
//! placeholder, the file tile, the video thumbnail tile and the voice message tile.
//!
//! The widgets never fetch. The screen hands them the bytes (decoded off the UI thread) or the
//! metadata. The lightbox, the in-app video player and the audio player are M2, not here.
//!
//! Accessibility gap (W5.13): the clickable picture, the play button of a video and the download
//! button have no accessible name yet. Each screen must label them when 5.13 lands.

pub mod animation;
pub mod blurhash;
pub mod file_tile;
pub mod image;
pub mod lightbox;
pub mod video_tile;
pub mod voice_tile;

//! Media widgets (W5.10, M1, M2c): the image of a message, the animated GIF and WebP, the blurhash
//! placeholder, the file tile, the video thumbnail tile, the voice message tile and the audio
//! file tile. The in-app video player (M2a) plays a video with GStreamer behind the `video`
//! feature and draws its controls.
//!
//! The widgets never fetch. The screen hands them the bytes (decoded off the UI thread) or the
//! metadata. The lightbox is M2, not here.
//!
//! Accessibility gap (W5.13): the clickable picture, the play button of a video and the download
//! button have no accessible name yet. Each screen must label them when 5.13 lands.

pub mod animation;
pub mod audio_tile;
pub mod blurhash;
pub mod file_tile;
pub mod image;
pub mod lightbox;
pub mod video_player;
pub mod video_tile;
pub mod voice_tile;

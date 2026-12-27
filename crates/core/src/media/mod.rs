//! Media area (W3). The handler only dispatches; features live in sibling files.

mod blurhash;
mod cache;
mod error;
mod fetch;
mod map_tile;
#[cfg(test)]
mod plain;
mod save;
#[cfg(test)]
mod test_support;
mod url_preview;

pub(crate) use cache::dir as cache_dir;
pub use error::MediaError;
pub(crate) use fetch::{fetch_bytes, fetch_bytes_uncached};

use crate::api::{Event, MediaCmd, MediaEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`MediaCmd`].
#[derive(Debug, Default)]
pub struct MediaHandler {
    /// Link previews answered so far (in memory only).
    previews: url_preview::PreviewCache,
    /// Map tiles fetched so far, the most recent kept (in memory only).
    map_tiles: map_tile::TileCache,
}

impl AreaHandler for MediaHandler {
    type Cmd = MediaCmd;

    async fn handle(&self, cmd: MediaCmd, ctx: &CoreCtx) {
        match cmd {
            MediaCmd::Ping { request } => ctx.emit(Event::Media(MediaEvt::Pong { request })),
            MediaCmd::Fetch {
                request,
                source,
                thumbnail,
            } => fetch::handle(request, source, thumbnail, ctx).await,
            MediaCmd::SaveTo {
                request,
                source,
                destination,
            } => save::handle(request, source, destination, ctx).await,
            MediaCmd::DecodeBlurhash {
                request,
                hash,
                width,
                height,
            } => blurhash::handle(request, hash, width, height, ctx).await,
            MediaCmd::UrlPreview { request, url } => {
                url_preview::handle(&self.previews, request, url, ctx).await;
            }
            MediaCmd::MapTile { request, url } => {
                map_tile::handle(&self.map_tiles, request, url, ctx).await;
            }
        }
    }
}

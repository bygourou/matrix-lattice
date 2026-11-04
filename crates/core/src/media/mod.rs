//! Media area (W3). The handler only dispatches; features live in sibling files.

mod blurhash;
mod cache;
mod error;
mod fetch;

pub use error::MediaError;

use crate::api::{Event, MediaCmd, MediaEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Handles [`MediaCmd`].
#[derive(Debug, Default)]
pub struct MediaHandler;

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
            MediaCmd::DecodeBlurhash {
                request,
                hash,
                width,
                height,
            } => blurhash::handle(request, hash, width, height, ctx).await,
        }
    }
}

//! Timeline area (W3). The handler only dispatches; features live in sibling files.

mod compose;
mod error;
mod item;
mod registry;
mod send;
mod state;

use crate::api::{Event, ListSubscription, TimelineCmd, TimelineEvt};
use crate::ctx::{AreaHandler, CoreCtx};

pub use error::TimelineError;

/// Handles [`TimelineCmd`].
#[derive(Debug, Default)]
pub struct TimelineHandler {
    registry: registry::Registry,
}

impl AreaHandler for TimelineHandler {
    type Cmd = TimelineCmd;

    async fn handle(&self, cmd: TimelineCmd, ctx: &CoreCtx) {
        match cmd {
            TimelineCmd::Ping { request } => {
                ctx.emit(Event::Timeline(TimelineEvt::Pong { request }))
            }
            TimelineCmd::Close { room } => registry::close(&self.registry, ctx, &room),
            TimelineCmd::PaginateBackwards {
                request,
                room,
                num_events,
            } => registry::paginate(&self.registry, request, room, num_events, ctx).await,
            TimelineCmd::Focus {
                request,
                room,
                event,
            } => registry::focus(&self.registry, request, room, event, ctx).await,
            TimelineCmd::SendText {
                request,
                room,
                body,
                format,
                kind,
            } => send::handle(&self.registry, request, room, body, format, kind, ctx).await,
        }
    }

    async fn subscribe_list(&self, sub: ListSubscription, ctx: &CoreCtx) {
        registry::subscribe(&self.registry, sub, ctx).await;
    }
}

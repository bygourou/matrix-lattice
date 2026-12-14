//! The sliding-sync backend: wraps the SDK's `SyncService` behind the `SyncBackend`
//! seam. Its phase mapping, its sync-response beats (from the room list service state)
//! and the timeline-room subscriptions live here and nowhere else.

use std::pin::Pin;
use std::sync::Arc;

use futures_util::{Stream, StreamExt};
use matrix_sdk::Client;
use matrix_sdk::ruma::{OwnedRoomId, RoomId as SdkRoomId};
use matrix_sdk_ui::room_list_service::{RoomListService, State as RoomListState};
use matrix_sdk_ui::sync_service::{Error, State, SyncService};

use super::super::RoomsState;
use super::backend::Phase;
use crate::api::RoomId;
use crate::ctx::CoreCtx;

/// The sliding-sync backend: the SDK's `SyncService`, plus the `RoomListService` it
/// hands out (cached here, the same `Arc` the service returns, so the temporary
/// accessor can lend a reference to it).
pub(in crate::rooms) struct SlidingBackend {
    service: Arc<SyncService>,
    room_list: Arc<RoomListService>,
}

impl SlidingBackend {
    /// Builds the `SyncService` for `client`. Does not start it (see [`Self::start`]).
    pub(super) async fn new(client: Client) -> Result<Self, Error> {
        let service = Arc::new(SyncService::builder(client).build().await?);
        let room_list = service.room_list_service();
        Ok(Self { service, room_list })
    }

    /// Starts (or restarts) the sync service. Idempotent, as the SDK's `start` is.
    pub(super) async fn start(&self) {
        self.service.start().await;
    }

    /// Stops the sync service.
    pub(super) async fn stop(&self) {
        self.service.stop().await;
    }

    /// The service states, reduced to backend-neutral [`Phase`]s.
    pub(super) fn phases(&self) -> Pin<Box<dyn Stream<Item = Phase> + Send>> {
        Box::pin(self.service.state().map(phase))
    }

    /// One item per successful sync response. The room list service sets its state after
    /// every response (also an empty one, also when the state stays `Running`), and its
    /// subscriber wakes on each set. The failure states are no response, and `Init` is
    /// the state before the first.
    pub(super) fn responses(&self) -> Pin<Box<dyn Stream<Item = ()> + Send>> {
        let states = self.room_list.state();
        Box::pin(states.filter_map(|state| {
            std::future::ready(
                matches!(
                    state,
                    RoomListState::SettingUp | RoomListState::Recovering | RoomListState::Running
                )
                .then_some(()),
            )
        }))
    }

    /// Subscribes the room list service to `rooms` (the rooms with an open timeline):
    /// the server sends the receipts of a subscribed room only. IDs that do not parse
    /// as room IDs are dropped, as the timeline watcher always dropped them.
    pub(super) async fn set_focus_rooms(&self, rooms: &[RoomId]) {
        let wanted: Vec<OwnedRoomId> = rooms
            .iter()
            .filter_map(|room| OwnedRoomId::try_from(room.as_str()).ok())
            .collect();
        let refs: Vec<&SdkRoomId> = wanted.iter().map(AsRef::as_ref).collect();
        self.room_list.set_room_subscriptions(&refs).await;
    }

    /// The SDK room list service. TEMPORARY, for R2b (see `SyncBackend::room_list_service`).
    pub(super) fn room_list_service(&self) -> &RoomListService {
        &self.room_list
    }
}

/// `Terminated` is not `Idle`: the SDK sets `Idle` when our own `stop` ends the service
/// (`sync_service.rs`, supervisor origin), and `Terminated` when one of its sync loops ended on
/// its own without an error. Nobody asked for that: it is a failure like `Error`, so the service
/// restarts and the failure shows as a degraded status, which makes the session watch ask the
/// server whether it still accepts the token. As `Idle` it was published as a quiet stop, and the
/// sync stayed dead without any screen telling why.
pub(super) fn phase(state: State) -> Phase {
    match state {
        State::Idle => Phase::Idle,
        State::Terminated => Phase::Error("the sync service ended unexpectedly".to_owned()),
        State::Running => Phase::Running,
        State::Offline => Phase::Offline,
        State::Error(err) => Phase::Error(err.to_string()),
    }
}

/// Key of the task that subscribes the rooms on screen, in the core's task registry.
pub(in crate::rooms) const SUBSCRIBE_TASK: &str = "rooms.subscriptions";

/// Keeps the installed backend's focus rooms equal to the rooms whose timeline runs
/// (`CoreCtx::timeline_rooms`), on each running backend. The server sends the receipts of a
/// room only while it is subscribed (the receipts extension is `AllSubscribed`), so without this
/// the read receipts of the open room never arrive. Backend-neutral: the sliding backend
/// applies them to its room subscriptions, the classic one ignores them.
pub(in crate::rooms) async fn follow_timeline_rooms(state: &RoomsState, ctx: &CoreCtx) {
    let mut rooms = ctx.timeline_rooms();
    let mut backends = state.sync.subscribe();
    loop {
        let backend = backends.borrow_and_update().clone();
        let wanted: Vec<RoomId> = rooms.borrow_and_update().iter().cloned().collect();
        if let Some(backend) = backend {
            backend.set_focus_rooms(&wanted).await;
        }
        let changed = tokio::select! {
            result = rooms.changed() => result,
            result = backends.changed() => result,
        };
        if changed.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;

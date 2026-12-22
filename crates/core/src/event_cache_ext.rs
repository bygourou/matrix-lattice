//! `Room::event_cache` as it was before matrix-sdk 0.20, which removed it: the room's view over
//! the client's event cache. Lattice never disables the event cache, so a missing one is reported
//! as the room's cache not being found.

use std::sync::Arc;

use matrix_sdk::Room;
use matrix_sdk::event_cache::{self, EventCacheDropHandles, EventCacheError, RoomEventCache};

pub(crate) trait RoomEventCacheExt {
    /// The room's event cache and the handles that keep it alive.
    async fn event_cache(
        &self,
    ) -> event_cache::Result<(RoomEventCache, Arc<EventCacheDropHandles>)>;
}

impl RoomEventCacheExt for Room {
    async fn event_cache(
        &self,
    ) -> event_cache::Result<(RoomEventCache, Arc<EventCacheDropHandles>)> {
        let client = self.client();
        let Some(cache) = client.event_cache() else {
            return Err(EventCacheError::RoomNotFound {
                room_id: self.room_id().to_owned(),
            });
        };
        cache.room(self.room_id()).await
    }
}

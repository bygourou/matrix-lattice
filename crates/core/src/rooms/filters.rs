//! 2.3 Filters & sorting (W2.3 fills it).

use matrix_sdk_ui::room_list_service::filters::{BoxedFilterFn, new_filter_non_left};

use crate::api::rooms::RoomListQuery;

/// The SDK filter for `query` (category AND text). Called by the room list producer on
/// every query change, then passed to `RoomListDynamicEntriesController::set_filter`.
#[allow(dead_code)] // used by the room list producer (2.2)
pub(super) fn build_filter(_query: &RoomListQuery) -> BoxedFilterFn {
    Box::new(new_filter_non_left())
}

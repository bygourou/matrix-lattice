//! SDK timeline item → `api::timeline::TimelineItem` (W3.1, messages and media; reactions,
//! receipts and send state included). State events come from `state.rs` (W3.9).
//! Stub written by the orchestrator: task 3.1 replaces it.

use matrix_sdk_ui::timeline::TimelineItemContent;

use crate::api::timeline::TimelineContent;

use super::state;

/// Content of an event item.
pub(super) fn content_to_vm(content: &TimelineItemContent) -> TimelineContent {
    state::state_content(content).unwrap_or(TimelineContent::Unsupported {
        description: "not converted yet".to_owned(),
    })
}

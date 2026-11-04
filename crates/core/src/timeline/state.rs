//! State-event content → view-model (W3.9). Stub written by the orchestrator: task 3.9
//! replaces the body, keeping the signature.

use matrix_sdk_ui::timeline::TimelineItemContent;

use crate::api::timeline::TimelineContent;

/// Converts membership changes, profile changes and other state events; `None` for any
/// other content (the caller handles those).
pub(super) fn state_content(content: &TimelineItemContent) -> Option<TimelineContent> {
    let _ = content;
    None
}

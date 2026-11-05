//! `api::EventKey` → the SDK's `TimelineEventItemId`, shared by the commands that act on
//! one event.

use matrix_sdk::ruma::{EventId, OwnedTransactionId};
use matrix_sdk_ui::timeline::TimelineEventItemId;

use crate::api::ErrorKind;
use crate::api::timeline::EventKey;

/// The SDK identity of the event `key` points to, or the error to report when `key`
/// holds a malformed event ID.
pub(super) fn item_id(key: &EventKey) -> Result<TimelineEventItemId, ErrorKind> {
    match key {
        EventKey::Local(txn) => Ok(TimelineEventItemId::TransactionId(
            OwnedTransactionId::from(txn.as_str()),
        )),
        EventKey::Remote(event) => <&EventId>::try_from(event.as_str())
            .map(|id| TimelineEventItemId::EventId(id.to_owned()))
            .map_err(|_| ErrorKind::Other("invalid event id".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::EventId as ApiEventId;

    #[test]
    fn local_key_becomes_transaction_id() {
        let id = item_id(&EventKey::Local("txn1".to_owned())).unwrap();
        assert!(matches!(id, TimelineEventItemId::TransactionId(t) if t == "txn1"));
    }

    #[test]
    fn remote_key_becomes_event_id() {
        let id = item_id(&EventKey::Remote(ApiEventId::from("$abc:example.org"))).unwrap();
        assert!(matches!(id, TimelineEventItemId::EventId(e) if e == "$abc:example.org"));
    }

    #[test]
    fn malformed_event_id_is_rejected() {
        let err = item_id(&EventKey::Remote(ApiEventId::from("nope"))).unwrap_err();
        assert!(matches!(err, ErrorKind::Other(_)));
    }
}

//! What an in-room verification request card shows (W6). Accept while the request is pending, and
//! its final state once it is not: done, cancelled, or superseded by a newer request from the same
//! user (or no longer followed by core, e.g. an old request after a restart). The phases come from
//! the core's verification events.

use std::collections::HashMap;

use lattice_core::api::crypto::{CryptoEvt, VerificationFlow, VerificationPhase};
use lattice_core::api::timeline::{EventItem, EventKey};

/// What a request card offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// Pending and someone else's: the Accept button of the flow.
    Accept(VerificationFlow),
    /// No longer pending: its final state.
    Ended(Ended),
    /// Running, or ours while the other side has not answered: no button, no line.
    Nothing,
}

/// The final state of a request card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Verified.
    Verified,
    /// Cancelled, or the SAS did not match.
    Cancelled,
    /// Superseded, or not followed any more.
    Closed,
}

/// The phases of the verification requests seen, and the newest request each user sent.
#[derive(Debug, Default)]
pub struct Requests {
    /// The last phase core reported for each flow, by flow ID. The ID alone finds the flow of
    /// our own request too: its user is the other party, not the sender of the event.
    phases: HashMap<String, VerificationPhase>,
    /// The flow ID of the newest request each user sent to us, by user ID.
    latest: HashMap<String, String>,
}

impl Requests {
    /// Records a crypto event that tells a request's phase or a new incoming request.
    pub fn on_crypto(&mut self, evt: &CryptoEvt) {
        match evt {
            CryptoEvt::VerificationRequested {
                flow,
                we_started: false,
                ..
            } => {
                self.latest
                    .insert(flow.user.as_str().to_owned(), flow.flow_id.clone());
            }
            CryptoEvt::VerificationState { flow, phase } => {
                self.phases.insert(flow.flow_id.clone(), phase.clone());
            }
            _ => {}
        }
    }

    /// What the card of the request `event` shows.
    pub fn card(&self, event: &EventItem) -> Card {
        let EventKey::Remote(id) = &event.key else {
            return Card::Nothing;
        };
        let flow = VerificationFlow {
            user: event.sender.clone(),
            flow_id: id.as_str().to_owned(),
        };
        let phase = self.phases.get(id.as_str());
        match phase {
            Some(VerificationPhase::Done) => Card::Ended(Ended::Verified),
            Some(VerificationPhase::Cancelled { .. } | VerificationPhase::Mismatched) => {
                Card::Ended(Ended::Cancelled)
            }
            Some(
                VerificationPhase::Ready
                | VerificationPhase::Sas
                | VerificationPhase::Qr
                | VerificationPhase::QrScanned,
            ) => Card::Nothing,
            // Ours: waiting for the other side, or no phase known yet.
            _ if event.is_own => Card::Nothing,
            Some(VerificationPhase::Requested) if self.is_latest(&flow) => Card::Accept(flow),
            // Superseded by a newer request, or an old one core does not follow.
            _ => Card::Ended(Ended::Closed),
        }
    }

    /// Whether `flow` is the newest request its user sent.
    fn is_latest(&self, flow: &VerificationFlow) -> bool {
        self.latest.get(flow.user.as_str()) == Some(&flow.flow_id)
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::UserId;
    use lattice_core::api::timeline::{EventKey, TimelineContent, TimelineItemKind};

    use super::*;
    use crate::screens::room::tiles::testing::item_with_id;

    const ALICE: &str = "@alice:x";

    /// The event of a request `id` sent by `sender`; `own` marks ours.
    fn request(id: &str, sender: &str, own: bool) -> EventItem {
        let TimelineItemKind::Event(mut event) =
            item_with_id(id, sender, None, TimelineContent::Redacted).kind
        else {
            panic!("an event");
        };
        event.is_own = own;
        *event
    }

    /// The flow of the request `id` sent by `sender`.
    fn flow(id: &str, sender: &str) -> VerificationFlow {
        VerificationFlow {
            user: UserId::from(sender),
            flow_id: format!("${id}"),
        }
    }

    /// Core reports the incoming request `id` of `sender` as pending.
    fn incoming(requests: &mut Requests, id: &str, sender: &str) {
        let flow = flow(id, sender);
        requests.on_crypto(&CryptoEvt::VerificationRequested {
            flow: flow.clone(),
            we_started: false,
            self_verification: false,
            other_device: None,
        });
        requests.on_crypto(&CryptoEvt::VerificationState {
            flow,
            phase: VerificationPhase::Requested,
        });
    }

    /// Core reports `phase` for the request `id` of `sender`.
    fn phase(requests: &mut Requests, id: &str, sender: &str, phase: VerificationPhase) {
        requests.on_crypto(&CryptoEvt::VerificationState {
            flow: flow(id, sender),
            phase,
        });
    }

    #[test]
    fn pending_request_offers_accept() {
        let mut requests = Requests::default();
        incoming(&mut requests, "req", ALICE);
        assert_eq!(
            requests.card(&request("req", ALICE, false)),
            Card::Accept(flow("req", ALICE))
        );
    }

    #[test]
    fn accepted_request_offers_nothing() {
        let mut requests = Requests::default();
        incoming(&mut requests, "req", ALICE);
        phase(&mut requests, "req", ALICE, VerificationPhase::Ready);
        assert_eq!(requests.card(&request("req", ALICE, false)), Card::Nothing);
    }

    #[test]
    fn done_request_shows_verified() {
        let mut requests = Requests::default();
        incoming(&mut requests, "req", ALICE);
        phase(&mut requests, "req", ALICE, VerificationPhase::Done);
        assert_eq!(
            requests.card(&request("req", ALICE, false)),
            Card::Ended(Ended::Verified)
        );
    }

    #[test]
    fn cancelled_request_shows_cancelled() {
        let mut requests = Requests::default();
        incoming(&mut requests, "req", ALICE);
        phase(
            &mut requests,
            "req",
            ALICE,
            VerificationPhase::Cancelled {
                reason: "user cancelled".to_owned(),
                code: "m.user".to_owned(),
                by_us: false,
            },
        );
        assert_eq!(
            requests.card(&request("req", ALICE, false)),
            Card::Ended(Ended::Cancelled)
        );
    }

    #[test]
    fn superseded_request_offers_no_accept() {
        let mut requests = Requests::default();
        incoming(&mut requests, "old", ALICE);
        incoming(&mut requests, "new", ALICE);
        assert_eq!(
            requests.card(&request("old", ALICE, false)),
            Card::Ended(Ended::Closed)
        );
        assert_eq!(
            requests.card(&request("new", ALICE, false)),
            Card::Accept(flow("new", ALICE))
        );
    }

    #[test]
    fn request_without_known_phase_offers_no_accept() {
        // An old request core does not follow (no phase was reported): no Accept.
        let requests = Requests::default();
        assert_eq!(
            requests.card(&request("old", ALICE, false)),
            Card::Ended(Ended::Closed)
        );
    }

    #[test]
    fn own_request_shows_its_end_only() {
        let mut requests = Requests::default();
        requests.on_crypto(&CryptoEvt::VerificationRequested {
            flow: flow("mine", "@bob:x"),
            we_started: true,
            self_verification: false,
            other_device: None,
        });
        phase(&mut requests, "mine", "@bob:x", VerificationPhase::Waiting);
        assert_eq!(requests.card(&request("mine", ALICE, true)), Card::Nothing);
        phase(&mut requests, "mine", "@bob:x", VerificationPhase::Done);
        assert_eq!(
            requests.card(&request("mine", ALICE, true)),
            Card::Ended(Ended::Verified)
        );
    }

    #[test]
    fn local_echo_has_no_card() {
        let requests = Requests::default();
        let mut event = request("local", ALICE, true);
        event.key = EventKey::Local("txn".to_owned());
        assert_eq!(requests.card(&event), Card::Nothing);
    }
}

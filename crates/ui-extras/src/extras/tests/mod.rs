use core_api::{FeatureId, UserId};

use super::*;

mod code_previews;
mod logger;
mod people;
mod playback;
mod presence;
mod rooms;
mod saved;
mod sounds;
mod subs;

/// A state whose features were read, all off. The limit fields show the defaults, as
/// `init` leaves them.
fn loaded() -> State {
    let mut state = State::default();
    state.set_limits(LogLimits::default());
    state.on_event(&features(&[]));
    state
}

fn features(enabled: &[FeatureId]) -> Event {
    Event::Extras(ExtrasEvt::Features {
        request: None,
        enabled: enabled.to_vec(),
    })
}

/// The request of the single queued command, which must be a SetFeature.
fn only_set(state: &mut State) -> (RequestId, FeatureId, bool) {
    match state.take_outbox().as_slice() {
        [
            Command::Extras(ExtrasCmd::SetFeature {
                request,
                feature,
                enabled,
            }),
        ] => (*request, *feature, *enabled),
        other => panic!("expected one SetFeature, got {other:?}"),
    }
}

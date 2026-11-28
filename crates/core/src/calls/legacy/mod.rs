//! Legacy 1:1 VoIP (MSC2746, `m.call.*`): the event model ([`event`]) and the signalling state
//! machine ([`machine`]). Neither touches WebRTC or the network: the caller runs the effects.

pub mod event;
pub mod machine;

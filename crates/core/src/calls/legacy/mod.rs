//! Legacy 1:1 VoIP (MSC2746, `m.call.*`): the event model ([`event`]) and the signalling state
//! machine ([`machine`]). The machine touches neither WebRTC nor the network: the glue ([`glue`])
//! runs its effects on a peer connection ([`media`]) and in the room, with TURN credentials
//! ([`turn`]).

pub(crate) mod driver;
pub mod event;
pub mod glue;
pub mod machine;
pub(crate) mod media;
pub mod turn;

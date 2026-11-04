//! Crypto contract: verification, recovery, key backup (W4). Owned by one workstream; append-only.

use serde::{Deserialize, Serialize};

use super::RequestId;

/// Commands for the crypto area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CryptoCmd {
    /// Health check: the area handler answers [`CryptoEvt::Pong`] with the same request.
    Ping {
        /// Echoed back in the answer.
        request: RequestId,
    },
}

/// Events from the crypto area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CryptoEvt {
    /// Answer to [`CryptoCmd::Ping`].
    Pong {
        /// The request being answered.
        request: RequestId,
    },
}

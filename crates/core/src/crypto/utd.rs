//! Unable-to-decrypt classification (4.8). Stub: the implementer replaces it.

use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::unable_to_decrypt_hook::{UnableToDecryptHook, UnableToDecryptInfo};

use crate::api::crypto::UtdReason;

/// Reports undecryptable events as `CryptoEvt::UnableToDecrypt`.
#[derive(Debug)]
pub struct UtdHook;

impl UnableToDecryptHook for UtdHook {
    fn on_utd(&self, info: UnableToDecryptInfo) {
        let _ = info;
    }
}

/// Maps the SDK cause to the reason the UI words.
pub fn classify(cause: &UtdCause) -> UtdReason {
    let _ = cause;
    UtdReason::Unknown
}

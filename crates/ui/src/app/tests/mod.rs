use std::time::Duration;

use crate::host::{PlaybackProgress, RecordingProgress};
use futures_util::StreamExt;
use lattice_core::api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use lattice_core::api::extras::{
    AutocorrectKind, AutocorrectMatch, AutocorrectSettings, ComposerText, Gif, GifBytes, GifImage,
    GifProvider, ServerUrl, StatusMode, StoredTheme, ThemeText, Username,
};
use lattice_core::api::rooms::{Membership, RoomPreviewInfo, RoomsCmd, RoomsEvt, UserHit};
use lattice_core::api::session::{Account, PresenceState};
use lattice_core::api::timeline::{LiveLocationError, TimelineCmd, TimelineEvt};
use lattice_core::api::{
    CryptoCmd, CryptoEvt, DeviceId, EVENT_CAPACITY, Event, EventId, ExtrasCmd, ExtrasEvt,
    FeatureId, RequestId, SessionCmd, SessionEvt, UserId,
};
use screens::shell::{Banner, Message as ShellMessage};

use super::*;

mod account;
mod composer;
mod dialogs;
mod host;
mod links;
mod media;
mod prefs;
mod rooms;
mod session;
mod shortcuts;
mod threads;
mod update;

use dialogs::*;
use host::*;
use links::*;
use media::*;
use rooms::*;
use threads::*;

const WAIT: Duration = Duration::from_secs(1);

fn crypto(device: DeviceVerification, recovery: RecoveryStatus) -> CryptoStatus {
    CryptoStatus {
        cross_signing: CrossSigningStatus::SetUp,
        device,
        backup: BackupStatus::Enabled,
        recovery,
    }
}

/// Feeds a crypto status to the app as the core would.
fn feed_crypto(app: &mut App, status: CryptoStatus) {
    let _ = app.update(Message::Core(Event::Crypto(CryptoEvt::Status(status))));
}

/// The commands the app sent to the core so far.
fn sent(endpoint: &mut lattice_core::api::CoreEndpoint) -> Vec<Command> {
    std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
}

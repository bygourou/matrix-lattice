use std::time::Duration;

use crate::host::{PlaybackProgress, RecordingProgress};
use core_api::crypto::{
    BackupStatus, CrossSigningStatus, CryptoStatus, DeviceVerification, RecoveryStatus,
};
use core_api::extras::{
    AutocorrectKind, AutocorrectMatch, AutocorrectSettings, ComposerText, Gif, GifBytes, GifImage,
    GifProvider, ServerUrl, StatusMode, StoredTheme, ThemeText, Username,
};
use core_api::rooms::{Membership, RoomPreviewInfo, RoomsCmd, RoomsEvt, UserHit};
use core_api::session::{Account, PresenceState};
use core_api::timeline::{LiveLocationError, TimelineCmd, TimelineEvt};
use core_api::{
    CryptoCmd, CryptoEvt, DeviceId, EVENT_CAPACITY, Event, EventId, ExtrasCmd, ExtrasEvt,
    FeatureId, RequestId, SessionCmd, SessionEvt, UserId,
};
use futures_util::StreamExt;
use screens::shell::{Banner, Message as ShellMessage};

use super::*;

mod account;
mod accounts;
mod composer;
mod dialogs;
mod folders;
mod history;
mod host;
mod image_editor;
mod links;
mod lock;
mod media;
mod prefs;
mod reminders;
mod rooms;
mod session;
mod shortcuts;
mod tabs;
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

/// A core event of the account the app shows: the first, and the only one until phase 4.
fn core_event(event: Event) -> Message {
    Message::Core(AccountKey::FIRST, event)
}

/// A room list diff of the account the app shows.
fn room_list_diff(diff: ListDiff<RoomSummary>) -> Message {
    Message::RoomListDiff(AccountKey::FIRST, diff)
}

/// Feeds a crypto status to the app as the core would.
fn feed_crypto(app: &mut App, status: CryptoStatus) {
    let _ = app.update(core_event(Event::Crypto(CryptoEvt::Status(status))));
}

/// The commands the app sent to the core so far.
fn sent(endpoint: &mut core_api::CoreEndpoint) -> Vec<Command> {
    std::iter::from_fn(|| endpoint.commands.try_recv().ok()).collect()
}

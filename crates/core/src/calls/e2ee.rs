//! Call end-to-end encryption (8.3b), as Element Call does it. In an encrypted room each member of a
//! call makes its own 16-byte key, sends it to every other member's device as an Olm-encrypted
//! to-device message, installs the keys the others send, and rotates its key when a member leaves.
//! Unencrypted rooms use none of this.
//!
//! The payload is the JSON Element Call reads and writes ([`KeyPayload`]). [`accept`] and
//! [`identity_parts`] are pure. The key ring, the sends and the rotation need the `calls` feature
//! (LiveKit and getrandom).

#![cfg_attr(not(feature = "calls"), allow(dead_code))]

#[cfg(feature = "calls")]
use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "calls")]
use std::future::Future;
#[cfg(feature = "calls")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "calls")]
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError, Weak};
#[cfg(feature = "calls")]
use std::time::Duration;

#[cfg(feature = "calls")]
use livekit::e2ee::E2eeOptions;
#[cfg(feature = "calls")]
use livekit::e2ee::EncryptionType;
#[cfg(feature = "calls")]
use livekit::e2ee::key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions};
#[cfg(feature = "calls")]
use livekit::e2ee::manager::E2eeManager;
#[cfg(feature = "calls")]
use livekit::id::ParticipantIdentity;
#[cfg(feature = "calls")]
use livekit::prelude::RemoteTrackPublication;
#[cfg(feature = "calls")]
use livekit::webrtc::native::frame_cryptor::EncryptionState;
#[cfg(feature = "calls")]
use matrix_sdk::Client;
#[cfg(feature = "calls")]
use matrix_sdk::event_handler::EventHandlerDropGuard;
#[cfg(feature = "calls")]
use matrix_sdk::ruma::events::{AnyToDeviceEvent, AnyToDeviceEventContent, ToDeviceEventType};
#[cfg(feature = "calls")]
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::serde::base64::{Base64, Standard};
#[cfg(feature = "calls")]
use matrix_sdk::ruma::to_device::DeviceIdOrAllDevices;
#[cfg(feature = "calls")]
use matrix_sdk::ruma::{DeviceId, OwnedRoomId};
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId, RoomId, UserId};
use serde::{Deserialize, Serialize};
use std::fmt;
#[cfg(feature = "calls")]
use tokio::task::JoinHandle;
#[cfg(feature = "calls")]
use tracing::{debug, info, warn};

#[cfg(feature = "calls")]
use super::CallsError;

/// The to-device event type of the call keys, as Element Call names it.
pub(crate) const KEY_EVENT_TYPE: &str = "io.element.call.encryption_keys";
/// The size of a call key, in bytes.
const KEY_LENGTH: usize = 16;
/// The number of key indexes: an index runs from 0 to this size minus one. Element Call keeps 256.
const KEY_RING_SIZE: i32 = 256;
/// After a rotation, the own frames switch to the new key this long after it is sent, so the others
/// have it first.
#[cfg(feature = "calls")]
const SWITCH_DELAY: Duration = Duration::from_secs(5);
/// The waits before each new attempt to send the own key to the devices that did not get it. The
/// first attempt goes at once; a device still without the key after the last one is given up.
#[cfg(feature = "calls")]
const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(10),
];

/// A device of a call member (its user and device ID).
#[cfg(feature = "calls")]
pub(crate) type MemberDevice = (OwnedUserId, OwnedDeviceId);

/// Why a device did not get the own key.
#[cfg(feature = "calls")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The device is not in its user's device list, even after a key query: nothing can be
    /// encrypted for it.
    Unknown,
    /// The device is known, but no Olm session could be made with it (no one-time key, a
    /// blacklisted device) or the `/sendToDevice` request failed.
    NotDelivered,
    /// The whole send failed before any device was served (the store or the network).
    SendError,
}

#[cfg(feature = "calls")]
impl fmt::Display for Miss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown device, not in its user's device list after a key query",
            Self::NotDelivered => {
                "known device, but no Olm session could be made or the to-device send failed"
            }
            Self::SendError => "the send failed",
        })
    }
}

/// Runs `attempt` on `pending`, then again on what it returns after each of `delays`, until
/// nothing is left. Returns what is left after the last attempt.
#[cfg(feature = "calls")]
pub(crate) async fn retry_with_backoff<T, F, Fut>(
    delays: &[Duration],
    pending: Vec<T>,
    mut attempt: F,
) -> Vec<T>
where
    F: FnMut(Vec<T>) -> Fut,
    Fut: Future<Output = Vec<T>>,
{
    let mut pending = attempt(pending).await;
    for delay in delays {
        if pending.is_empty() {
            break;
        }
        tokio::time::sleep(*delay).await;
        pending = attempt(pending).await;
    }
    pending
}

/// One key of a call: its index in the key ring, and the key in base64.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeyEntry {
    /// The index of the key in the key ring.
    pub(crate) index: i32,
    /// The key, base64 (16 bytes).
    pub(crate) key: String,
}

impl fmt::Debug for KeyEntry {
    /// The key is secret: it is never printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyEntry")
            .field("index", &self.index)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// The device a key belongs to, as Element Call writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct MemberRef {
    /// The device ID the member claims.
    pub(crate) claimed_device_id: String,
    /// The LiveKit identity of the device (`@user:server:DEVICE`).
    pub(crate) id: String,
}

/// The content of an `io.element.call.encryption_keys` to-device event. `keys` is the key, and
/// `media_key` the same key under the name newer readers use. A payload may carry only one of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct KeyPayload {
    /// The key, under the name Element Call reads first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) keys: Option<KeyEntry>,
    /// The key, under the name newer readers use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) media_key: Option<KeyEntry>,
    /// The device the key belongs to.
    pub(crate) member: MemberRef,
    /// The LiveKit identity of the device, the same as `member.id`.
    pub(crate) member_id: String,
    /// The room of the call.
    pub(crate) room_id: String,
}

/// The payload that carries `key` at `index` for the device `identity` (`device` is its device ID)
/// of the call in `room_id`. Both key names carry the key, as Element Call sends them.
pub(crate) fn payload(
    identity: &str,
    device: &str,
    room_id: &str,
    index: i32,
    key: &[u8],
) -> KeyPayload {
    let entry = KeyEntry {
        index,
        key: Base64::<Standard>::new(key.to_vec()).encode(),
    };
    KeyPayload {
        keys: Some(entry.clone()),
        media_key: Some(entry),
        member: MemberRef {
            claimed_device_id: device.to_owned(),
            id: identity.to_owned(),
        },
        member_id: identity.to_owned(),
        room_id: room_id.to_owned(),
    }
}

/// Splits a LiveKit identity (`@user:server:DEVICE`) at its last colon, into the user and the device.
/// `None` when the user is not a valid user ID or the device is empty.
pub(crate) fn identity_parts(identity: &str) -> Option<(OwnedUserId, OwnedDeviceId)> {
    let (user, device) = identity.rsplit_once(':')?;
    if device.is_empty() {
        return None;
    }
    let user = OwnedUserId::try_from(user).ok()?;
    Some((user, OwnedDeviceId::from(device)))
}

/// Reads a received key payload from `sender` for the call in `room`. It is accepted only when it
/// names `room`, when the device it names belongs to `sender`, when its key is 16 bytes, and when its
/// index is in the key ring. Returns the identity the key is for, its index, and the key.
pub(crate) fn accept(
    payload: &KeyPayload,
    sender: &UserId,
    room: &RoomId,
) -> Option<(String, i32, Vec<u8>)> {
    if payload.room_id != room.as_str() {
        return None;
    }
    if payload.member.id != payload.member_id {
        return None;
    }
    let (member_user, _) = identity_parts(&payload.member_id)?;
    if member_user.as_str() != sender.as_str() {
        return None;
    }
    let entry = payload.keys.as_ref().or(payload.media_key.as_ref())?;
    if !(0..KEY_RING_SIZE).contains(&entry.index) {
        return None;
    }
    let key = Base64::<Standard>::parse(&entry.key).ok()?.into_inner();
    if key.len() != KEY_LENGTH {
        return None;
    }
    Some((payload.member_id.clone(), entry.index, key))
}

/// The key index after `index`, wrapping at the size of the key ring.
pub(crate) fn next_index(index: i32) -> i32 {
    (index + 1) % KEY_RING_SIZE
}

/// A new random call key.
#[cfg(feature = "calls")]
pub(crate) fn new_key() -> Result<[u8; KEY_LENGTH], CallsError> {
    let mut key = [0u8; KEY_LENGTH];
    getrandom::fill(&mut key).map_err(|err| CallsError::Encryption(err.to_string()))?;
    Ok(key)
}

/// The keys of one call that is encrypted: the own key, the devices it is sent to, and the key
/// provider the LiveKit room encrypts with. Shared by the join, the to-device handler and the
/// disconnect watch. Dropping it, or [`CallKeys::stop`], ends the delayed key switch.
#[cfg(feature = "calls")]
pub(crate) struct CallKeys {
    client: Client,
    room_id: OwnedRoomId,
    /// The LiveKit identity of this device (`@user:server:DEVICE`).
    identity: String,
    /// The device ID of this device, as the payload names it.
    device: OwnedDeviceId,
    provider: KeyProvider,
    /// The index and the key this device sends and encrypts with.
    own: StdMutex<(i32, [u8; KEY_LENGTH])>,
    /// The devices the own key is sent to.
    recipients: StdMutex<BTreeSet<(OwnedUserId, OwnedDeviceId)>>,
    /// The delayed key switch of the last rotation.
    switch: StdMutex<Option<JoinHandle<()>>>,
    /// Set when the call ends: the pending key sends stop retrying.
    stopped: AtomicBool,
}

/// The frame-key settings of Element Call's key provider (`MatrixKeyProvider`: keys imported as
/// HKDF material, `ratchetWindowSize: 10`, `keyringSize: 256`). Every client of a call must derive
/// the frame keys the same way, or the others cannot decrypt our media nor we theirs: LiveKit's
/// default (PBKDF2, 16 keys) does not interoperate with Element Call.
#[cfg(feature = "calls")]
fn provider_options() -> KeyProviderOptions {
    KeyProviderOptions {
        ratchet_window_size: 10,
        key_ring_size: KEY_RING_SIZE,
        key_derivation_algorithm: KeyDerivationAlgorithm::HKDF,
        ..KeyProviderOptions::default()
    }
}

#[cfg(feature = "calls")]
impl CallKeys {
    /// The keys of a call in `room_id`, joined as `identity`. The own key is made and installed at
    /// index 0. Fails when `identity` has no device or the key cannot be made or installed.
    pub(crate) fn new(
        client: Client,
        room_id: OwnedRoomId,
        identity: String,
    ) -> Result<Self, CallsError> {
        let (_, device) =
            identity_parts(&identity).ok_or_else(|| CallsError::InvalidId(identity.clone()))?;
        let key = new_key()?;
        let provider = KeyProvider::new(provider_options());
        if !provider.set_key(
            &ParticipantIdentity::from(identity.as_str()),
            0,
            key.to_vec(),
        ) {
            return Err(CallsError::Encryption(
                "the key provider refused the own key".to_owned(),
            ));
        }
        Ok(Self {
            client,
            room_id,
            identity,
            device,
            provider,
            own: StdMutex::new((0, key)),
            recipients: StdMutex::new(BTreeSet::new()),
            switch: StdMutex::new(None),
            stopped: AtomicBool::new(false),
        })
    }

    /// The encryption options of the LiveKit room of the call.
    pub(crate) fn options(&self) -> E2eeOptions {
        E2eeOptions {
            encryption_type: EncryptionType::Gcm,
            key_provider: self.provider.clone(),
        }
    }

    /// The index of the own key.
    pub(crate) fn own_index(&self) -> i32 {
        lock(&self.own).0
    }

    /// Installs `key` at `index` for the LiveKit identity `identity` (a member's device).
    pub(crate) fn install(&self, identity: &str, index: i32, key: &[u8]) -> bool {
        self.provider
            .set_key(&ParticipantIdentity::from(identity), index, key.to_vec())
    }

    /// Adds the device (`user`, `device`) to the devices the own key is sent to.
    pub(crate) fn add_recipient(&self, user: OwnedUserId, device: OwnedDeviceId) {
        lock(&self.recipients).insert((user, device));
    }

    /// Removes the device (`user`, `device`) from the devices the own key is sent to.
    pub(crate) fn remove_recipient(&self, user: &UserId, device: &DeviceId) {
        lock(&self.recipients).remove(&(user.to_owned(), device.to_owned()));
    }

    /// The devices the own key is sent to.
    pub(crate) fn recipients(&self) -> Vec<(OwnedUserId, OwnedDeviceId)> {
        lock(&self.recipients).iter().cloned().collect()
    }

    /// Makes a new own key at the next index, installs it, and returns the index. The old key stays
    /// installed for the frames still in flight until the frame cryptors switch.
    pub(crate) fn rotate(&self) -> Result<i32, CallsError> {
        let key = new_key()?;
        let mut own = lock(&self.own);
        let index = next_index(own.0);
        if !self.provider.set_key(
            &ParticipantIdentity::from(self.identity.as_str()),
            index,
            key.to_vec(),
        ) {
            return Err(CallsError::Encryption(
                "the key provider refused the new own key".to_owned(),
            ));
        }
        *own = (index, key);
        Ok(index)
    }

    /// Sends the own key, at its current index, to `recipients` as an Olm-encrypted to-device
    /// message. The device lists of the recipients' users are queried first when one of their
    /// devices is not known yet (the SDK only encrypts for devices in its store). Returns the
    /// devices that did not get the key, each with the reason, also logged at warn.
    pub(crate) async fn send_own_to(
        &self,
        recipients: &[MemberDevice],
    ) -> Vec<(MemberDevice, Miss)> {
        if recipients.is_empty() {
            return Vec::new();
        }
        let content = match self.payload_content() {
            Ok(content) => content,
            Err(err) => {
                // Building the payload fails the same way every time: no retry.
                warn!("cannot build the call key: {err}");
                return Vec::new();
            }
        };
        self.refresh_devices(recipients).await;
        let mut devices: BTreeMap<OwnedUserId, Vec<DeviceIdOrAllDevices>> = BTreeMap::new();
        for (user, device) in recipients {
            devices
                .entry(user.clone())
                .or_default()
                .push(DeviceIdOrAllDevices::DeviceId(device.clone()));
        }
        let event_type = ToDeviceEventType::from(KEY_EVENT_TYPE);
        let failed = match self
            .client
            .send_encrypted_to_device(&event_type, devices, content)
            .await
        {
            Ok(failed) => failed,
            Err(err) => {
                warn!(
                    devices = recipients.len(),
                    "cannot send the call key: {err}"
                );
                return recipients
                    .iter()
                    .map(|device| (device.clone(), Miss::SendError))
                    .collect();
            }
        };
        let mut missed = Vec::new();
        for (user, device_ids) in failed {
            for device in device_ids {
                let reason = self.miss_reason(&user, &device).await;
                warn!(%user, %device, %reason, "a device did not get the call key");
                missed.push(((user.clone(), device), reason));
            }
        }
        missed
    }

    /// Makes sure the devices of `recipients` are in the crypto store: for each user with a device
    /// the store does not know, the user's device list is queried from the homeserver now. A user
    /// that is tracked gets its list refreshed by the sync too, but only after the sync loop runs
    /// its key query; a user that is not tracked never gets it.
    async fn refresh_devices(&self, recipients: &[MemberDevice]) {
        let encryption = self.client.encryption();
        let mut users: BTreeSet<&OwnedUserId> = BTreeSet::new();
        for (user, device) in recipients {
            if users.contains(user) {
                continue;
            }
            match encryption.get_device(user, device).await {
                Ok(Some(_)) => {}
                Ok(None) => {
                    users.insert(user);
                }
                Err(err) => {
                    debug!(%user, %device, "cannot read the device from the store: {err}");
                    users.insert(user);
                }
            }
        }
        if users.is_empty() {
            return;
        }
        let tracked = encryption.tracked_users().await.unwrap_or_default();
        for user in users {
            info!(
                %user,
                tracked = tracked.contains(user),
                "a call key recipient has an unknown device: querying its device list"
            );
            if let Err(err) = encryption.request_user_identity(user).await {
                warn!(%user, "cannot query the device list: {err}");
            }
        }
    }

    /// Why `device` of `user` did not get the own key: unknown to the store, or known.
    async fn miss_reason(&self, user: &UserId, device: &DeviceId) -> Miss {
        match self.client.encryption().get_device(user, device).await {
            Ok(Some(_)) => Miss::NotDelivered,
            Ok(None) | Err(_) => Miss::Unknown,
        }
    }

    /// The devices of `devices` that still get the own key: none once the call ended, and only
    /// the current recipients (a device that left is dropped).
    pub(crate) fn still_wanted(&self, devices: Vec<MemberDevice>) -> Vec<MemberDevice> {
        if self.stopped.load(Ordering::Acquire) {
            return Vec::new();
        }
        let recipients = lock(&self.recipients);
        devices
            .into_iter()
            .filter(|device| recipients.contains(device))
            .collect()
    }

    /// Sends the own key to `recipients` in a task of its own, so the caller does not wait for the
    /// network. The devices that did not get it are tried again after each of [`RETRY_DELAYS`],
    /// while the call is on and they are still recipients; each attempt sends the key current
    /// then. The task holds the keys weakly.
    pub(crate) fn send_in_background(self: &Arc<Self>, recipients: Vec<MemberDevice>) {
        let keys = Arc::downgrade(self);
        tokio::spawn(async move {
            let left = retry_with_backoff(&RETRY_DELAYS, recipients, |devices| {
                let keys = Weak::clone(&keys);
                async move {
                    let Some(keys) = Weak::upgrade(&keys) else {
                        return Vec::new();
                    };
                    let devices = keys.still_wanted(devices);
                    keys.send_own_to(&devices)
                        .await
                        .into_iter()
                        .map(|(device, _)| device)
                        .collect()
                }
            })
            .await;
            for (user, device) in left {
                warn!(%user, %device, "gave up sending the call key to a device");
            }
        });
    }

    /// The content of the own key: the payload at the current own index.
    fn payload_content(&self) -> Result<Raw<AnyToDeviceEventContent>, CallsError> {
        let (index, key) = *lock(&self.own);
        let payload = payload(
            &self.identity,
            self.device.as_str(),
            self.room_id.as_str(),
            index,
            &key,
        );
        Ok(Raw::from_json(serde_json::value::to_raw_value(&payload)?))
    }

    /// Handles a decrypted to-device event: a call key of this call is installed for its device.
    /// Other events, and keys that [`accept`] rejects, are ignored.
    pub(crate) fn on_to_device(&self, raw: &Raw<AnyToDeviceEvent>) {
        if !matches!(raw.get_field::<String>("type"), Ok(Some(kind)) if kind == KEY_EVENT_TYPE) {
            return;
        }
        let Ok(event) = raw.deserialize_as_unchecked::<KeyEvent>() else {
            warn!("cannot read a call key event");
            return;
        };
        let Some((identity, index, key)) = accept(&event.content, &event.sender, &self.room_id)
        else {
            warn!(sender = %event.sender, "ignored a call key event");
            return;
        };
        if self.install(&identity, index, &key) {
            info!(%identity, index, "installed a call key");
        } else {
            warn!(%identity, index, "the key provider refused a call key");
        }
    }

    /// Switches the own frames to the own key at `index` after [`SWITCH_DELAY`], unless the key has
    /// rotated again by then. The task holds the keys weakly, and a newer switch replaces it.
    pub(crate) fn schedule_switch(self: &Arc<Self>, index: i32, manager: E2eeManager) {
        let keys = Arc::downgrade(self);
        let task = tokio::spawn(async move {
            tokio::time::sleep(SWITCH_DELAY).await;
            let Some(keys) = Weak::upgrade(&keys) else {
                return;
            };
            if keys.own_index() != index {
                return;
            }
            for ((participant, _track), cryptor) in manager.frame_cryptors() {
                if participant.to_string() == keys.identity {
                    cryptor.set_key_index(index);
                }
            }
        });
        let previous = lock(&self.switch).replace(task);
        if let Some(previous) = previous {
            previous.abort();
        }
    }

    /// Ends the delayed key switch, if one is pending, and the retries of the key sends.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let task = lock(&self.switch).take();
        if let Some(task) = task {
            task.abort();
        }
    }
}

#[cfg(feature = "calls")]
impl Drop for CallKeys {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The parts of a to-device event the key handler reads.
#[cfg(feature = "calls")]
#[derive(Deserialize)]
struct KeyEvent {
    sender: OwnedUserId,
    content: KeyPayload,
}

/// Registers the client's to-device handler that installs the call keys of `keys`. The handler lives
/// as long as the returned guard.
#[cfg(feature = "calls")]
pub(crate) fn install_key_handler(client: &Client, keys: &Arc<CallKeys>) -> EventHandlerDropGuard {
    let keys = Arc::clone(keys);
    let handle = client.add_event_handler(move |raw: Raw<AnyToDeviceEvent>| {
        let keys = Arc::clone(&keys);
        async move { keys.on_to_device(&raw) }
    });
    client.event_handler_drop_guard(handle)
}

/// A device joined the LiveKit room: it becomes a recipient, and it gets the own key.
#[cfg(feature = "calls")]
pub(crate) fn member_joined(keys: &Arc<CallKeys>, identity: &str) {
    let Some((user, device)) = identity_parts(identity) else {
        return;
    };
    keys.add_recipient(user.clone(), device.clone());
    keys.send_in_background(vec![(user, device)]);
}

/// A device left the LiveKit room: it stops being a recipient, the own key rotates, the new key goes
/// to the others, and the own frames switch to it after [`SWITCH_DELAY`].
#[cfg(feature = "calls")]
pub(crate) fn member_left(keys: &Arc<CallKeys>, manager: &E2eeManager, identity: &str) {
    let Some((user, device)) = identity_parts(identity) else {
        return;
    };
    keys.remove_recipient(&user, &device);
    match keys.rotate() {
        Ok(index) => {
            keys.send_in_background(keys.recipients());
            keys.schedule_switch(index, manager.clone());
        }
        Err(err) => warn!("cannot rotate the call key: {err}"),
    }
}

/// Logs a remote track that was subscribed in an encrypted call: its encryption type as the
/// sender published it, and whether LiveKit made a frame cryptor for it. A track published without
/// encryption gets no cryptor, so its encrypted frames reach the decoder as they are.
#[cfg(feature = "calls")]
pub(crate) fn log_subscribed(
    manager: &E2eeManager,
    identity: &str,
    publication: &RemoteTrackPublication,
) {
    let sid = publication.sid();
    let cryptor = manager
        .frame_cryptors()
        .into_iter()
        .find(|((participant, track), _)| participant.as_str() == identity && *track == sid)
        .map(|(_, cryptor)| cryptor);
    info!(
        identity,
        track = %sid,
        source = ?publication.source(),
        mime = %publication.mime_type(),
        encryption = ?publication.encryption_type(),
        cryptor = cryptor.is_some(),
        cryptor_enabled = cryptor.as_ref().is_some_and(|cryptor| cryptor.enabled()),
        key_index = cryptor.as_ref().map(|cryptor| cryptor.key_index()),
        "subscribed a track of an encrypted call"
    );
}

/// Logs a change of the frame encryption state of `identity` (the own device encrypting, or a
/// remote device decrypting): `MissingKey`, `DecryptionFailed` and `InternalError` at warn, the
/// others at info.
#[cfg(feature = "calls")]
pub(crate) fn log_state(identity: &str, state: EncryptionState) {
    match state {
        EncryptionState::MissingKey
        | EncryptionState::DecryptionFailed
        | EncryptionState::EncryptionFailed
        | EncryptionState::InternalError => {
            warn!(identity, ?state, "call frame encryption state");
        }
        EncryptionState::New | EncryptionState::Ok | EncryptionState::KeyRatcheted => {
            info!(identity, ?state, "call frame encryption state");
        }
    }
}

/// Locks `mutex`, reading through a poisoned lock: the keys stay usable after a panic elsewhere.
#[cfg(feature = "calls")]
fn lock<T>(mutex: &StdMutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::OwnedRoomId;
    use serde_json::json;

    use super::*;

    const ROOM: &str = "!room:localhost";
    const BOB: &str = "@bob:localhost:DEV";
    /// Sixteen zero bytes, base64 as Element Call sends them.
    const SAMPLE_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAA==";

    fn sender() -> OwnedUserId {
        UserId::parse("@bob:localhost").unwrap()
    }

    fn room() -> OwnedRoomId {
        RoomId::parse(ROOM).unwrap()
    }

    /// A valid payload of Bob's device at index 0.
    fn valid() -> KeyPayload {
        payload(BOB, "DEV", ROOM, 0, &[1u8; KEY_LENGTH])
    }

    #[test]
    fn payload_serializes_like_element_call() {
        let key = [7u8; KEY_LENGTH];
        let value = serde_json::to_value(payload(BOB, "DEV", ROOM, 3, &key)).unwrap();
        let b64 = Base64::<Standard>::new(key.to_vec()).encode();
        assert_eq!(
            value,
            json!({
                "keys": {"index": 3, "key": b64},
                "media_key": {"index": 3, "key": b64},
                "member": {"claimed_device_id": "DEV", "id": "@bob:localhost:DEV"},
                "member_id": "@bob:localhost:DEV",
                "room_id": "!room:localhost",
            })
        );
    }

    #[test]
    fn payload_parses_element_call_sample() {
        let sample = format!(
            r#"{{"keys":{{"index":0,"key":"{SAMPLE_KEY}"}},"media_key":{{"index":0,"key":"{SAMPLE_KEY}"}},"member":{{"claimed_device_id":"DEV","id":"{BOB}"}},"member_id":"{BOB}","room_id":"{ROOM}","unknown_field":true}}"#
        );
        let parsed: KeyPayload = serde_json::from_str(&sample).unwrap();
        let (identity, index, key) = accept(&parsed, &sender(), &room()).unwrap();
        assert_eq!((identity.as_str(), index, key.len()), (BOB, 0, KEY_LENGTH));
    }

    #[test]
    fn payload_parses_media_key_only() {
        let sample = format!(
            r#"{{"media_key":{{"index":5,"key":"{SAMPLE_KEY}"}},"member":{{"claimed_device_id":"DEV","id":"{BOB}"}},"member_id":"{BOB}","room_id":"{ROOM}"}}"#
        );
        let parsed: KeyPayload = serde_json::from_str(&sample).unwrap();
        let (_, index, key) = accept(&parsed, &sender(), &room()).unwrap();
        assert_eq!((index, key.len()), (5, KEY_LENGTH));
    }

    #[test]
    fn accept_rejects_other_room() {
        let other = RoomId::parse("!other:localhost").unwrap();
        assert!(accept(&valid(), &sender(), &other).is_none());
    }

    #[test]
    fn accept_rejects_sender_mismatch() {
        let eve = UserId::parse("@eve:localhost").unwrap();
        assert!(accept(&valid(), &eve, &room()).is_none());
    }

    #[test]
    fn accept_rejects_bad_key_length() {
        let short = payload(BOB, "DEV", ROOM, 0, &[1u8; KEY_LENGTH - 1]);
        assert!(accept(&short, &sender(), &room()).is_none());
        let long = payload(BOB, "DEV", ROOM, 0, &[1u8; KEY_LENGTH + 1]);
        assert!(accept(&long, &sender(), &room()).is_none());
    }

    #[test]
    fn accept_takes_element_call_key_indexes_up_to_255() {
        let last = payload(BOB, "DEV", ROOM, 255, &[1u8; KEY_LENGTH]);
        assert!(accept(&last, &sender(), &room()).is_some());
        assert_eq!(next_index(255), 0);
    }

    #[cfg(feature = "calls")]
    #[test]
    fn frame_keys_are_derived_as_element_call_does() {
        let options = provider_options();
        assert!(matches!(
            options.key_derivation_algorithm,
            KeyDerivationAlgorithm::HKDF
        ));
        assert_eq!(options.key_ring_size, 256);
        assert_eq!(options.ratchet_window_size, 10);
        assert_eq!(options.ratchet_salt, b"LKFrameEncryptionKey".to_vec());
    }

    #[test]
    fn accept_rejects_index_out_of_ring() {
        let high = payload(BOB, "DEV", ROOM, KEY_RING_SIZE, &[1u8; KEY_LENGTH]);
        assert!(accept(&high, &sender(), &room()).is_none());
        let low = payload(BOB, "DEV", ROOM, -1, &[1u8; KEY_LENGTH]);
        assert!(accept(&low, &sender(), &room()).is_none());
    }

    #[test]
    fn identity_parts_splits_at_last_colon() {
        let (user, device) = identity_parts("@bob:localhost:DEV").unwrap();
        assert_eq!((user.as_str(), device.as_str()), ("@bob:localhost", "DEV"));
        let (user, device) = identity_parts("@bob:matrix.example:8448:DEV").unwrap();
        assert_eq!(
            (user.as_str(), device.as_str()),
            ("@bob:matrix.example:8448", "DEV")
        );
    }

    #[test]
    fn identity_parts_rejects_garbage() {
        for identity in ["", "garbage", "@bob:localhost:", "bob:localhost:DEV"] {
            assert!(identity_parts(identity).is_none(), "{identity:?}");
        }
    }

    #[test]
    fn next_index_wraps_at_ring_size() {
        assert_eq!(next_index(0), 1);
        assert_eq!(next_index(KEY_RING_SIZE - 1), 0);
    }

    #[test]
    fn payload_key_is_unpadded_base64() {
        let value = serde_json::to_value(payload(BOB, "DEV", ROOM, 0, &[0u8; KEY_LENGTH])).unwrap();
        assert_eq!(value["keys"]["key"], "AAAAAAAAAAAAAAAAAAAAAA");
        assert_eq!(value["media_key"]["key"], "AAAAAAAAAAAAAAAAAAAAAA");
    }

    #[test]
    fn accept_rejects_malformed_base64() {
        let mut bad = valid();
        bad.keys = None;
        bad.media_key.as_mut().unwrap().key = "!!not base64!!".to_owned();
        assert!(accept(&bad, &sender(), &room()).is_none());
    }

    #[test]
    fn accept_rejects_member_id_mismatch() {
        let mut mismatched = valid();
        mismatched.member.id = "@bob:localhost:OTHER".to_owned();
        assert!(accept(&mismatched, &sender(), &room()).is_none());
    }

    #[test]
    fn accept_rejects_missing_keys() {
        let mut none = valid();
        none.keys = None;
        none.media_key = None;
        assert!(accept(&none, &sender(), &room()).is_none());
    }

    /// Alice (who sends the key) and Bob, as crypto clients of one mock homeserver that serves
    /// device keys, one-time keys and key queries. Bob's device keys are uploaded; Alice does not
    /// track Bob, so his device is unknown to her store.
    #[cfg(feature = "calls")]
    async fn alice_and_unknown_bob() -> (
        matrix_sdk::test_utils::mocks::MatrixMockServer,
        Client,
        OwnedUserId,
        OwnedDeviceId,
    ) {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;

        let server = MatrixMockServer::new().await;
        server.mock_crypto_endpoints_preset().await;
        let alice_id = UserId::parse("@alice:localhost").unwrap();
        let alice = server
            .client_builder_for_crypto_end_to_end(&alice_id, &OwnedDeviceId::from("ALICEDEV"))
            .build()
            .await;
        let bob_id = UserId::parse("@bob:localhost").unwrap();
        let bob_device = OwnedDeviceId::from("BOBDEV");
        let bob = server
            .client_builder_for_crypto_end_to_end(&bob_id, &bob_device)
            .build()
            .await;
        // Bob's sync uploads his device keys and one-time keys.
        server.mock_sync().ok_and_run(&bob, |_| {}).await;
        (server, alice, bob_id, bob_device)
    }

    #[cfg(feature = "calls")]
    fn alice_keys(alice: &Client) -> CallKeys {
        CallKeys::new(
            alice.clone(),
            room(),
            "@alice:localhost:ALICEDEV".to_owned(),
        )
        .unwrap()
    }

    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn own_key_reaches_a_device_unknown_before_the_send() {
        let (server, alice, bob, bob_device) = alice_and_unknown_bob().await;
        assert!(
            alice
                .encryption()
                .get_device(&bob, &bob_device)
                .await
                .unwrap()
                .is_none(),
            "Bob's device starts unknown to Alice"
        );
        let (guard, sent) = server
            .mock_capture_put_to_device(alice.user_id().unwrap())
            .await;
        let keys = alice_keys(&alice);

        let missed = keys.send_own_to(&[(bob.clone(), bob_device.clone())]).await;

        assert_eq!(missed, Vec::new());
        let event = tokio::time::timeout(Duration::from_secs(5), sent)
            .await
            .unwrap();
        assert_eq!(
            event.get_field::<String>("type").unwrap().as_deref(),
            Some("m.room.encrypted")
        );
        drop(guard);
    }

    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn own_key_miss_names_a_device_the_server_does_not_know() {
        let (_server, alice, bob, _) = alice_and_unknown_bob().await;
        let keys = alice_keys(&alice);
        let ghost = (bob, OwnedDeviceId::from("GHOST"));

        let missed = keys.send_own_to(std::slice::from_ref(&ghost)).await;

        assert_eq!(missed, vec![(ghost, Miss::Unknown)]);
    }

    #[cfg(feature = "calls")]
    #[tokio::test]
    async fn retries_skip_devices_that_left_and_stop_with_the_call() {
        let (_server, alice, bob, bob_device) = alice_and_unknown_bob().await;
        let keys = alice_keys(&alice);
        let stays = (bob.clone(), bob_device);
        let left = (bob, OwnedDeviceId::from("LEFT"));
        keys.add_recipient(stays.0.clone(), stays.1.clone());

        assert_eq!(
            keys.still_wanted(vec![stays.clone(), left]),
            vec![stays.clone()]
        );
        keys.stop();
        assert_eq!(keys.still_wanted(vec![stays]), Vec::new());
    }

    #[cfg(feature = "calls")]
    #[tokio::test(start_paused = true)]
    async fn retry_stops_once_every_device_is_served() {
        let start = tokio::time::Instant::now();
        let mut attempts = Vec::new();

        let left = retry_with_backoff(&RETRY_DELAYS, vec!["a", "b"], |pending| {
            attempts.push((start.elapsed(), pending.clone()));
            let left = if attempts.len() < 3 {
                vec!["b"]
            } else {
                Vec::new()
            };
            async move { left }
        })
        .await;

        assert_eq!(left, Vec::<&str>::new());
        assert_eq!(
            attempts,
            vec![
                (Duration::ZERO, vec!["a", "b"]),
                (Duration::from_secs(1), vec!["b"]),
                (Duration::from_secs(4), vec!["b"]),
            ]
        );
    }

    #[cfg(feature = "calls")]
    #[tokio::test(start_paused = true)]
    async fn retry_gives_up_after_the_last_delay() {
        let start = tokio::time::Instant::now();
        let mut times = Vec::new();

        let left = retry_with_backoff(&RETRY_DELAYS, vec!["a"], |pending| {
            times.push(start.elapsed());
            async move { pending }
        })
        .await;

        assert_eq!(left, vec!["a"]);
        let secs: Vec<u64> = times.iter().map(Duration::as_secs).collect();
        assert_eq!(secs, vec![0, 1, 4, 14]);
    }

    #[cfg(feature = "calls")]
    #[tokio::test(start_paused = true)]
    async fn retry_makes_one_attempt_when_it_succeeds() {
        let mut count = 0;
        let left = retry_with_backoff(&RETRY_DELAYS, vec![1], |_| {
            count += 1;
            async { Vec::<i32>::new() }
        })
        .await;
        assert!(left.is_empty());
        assert_eq!(count, 1);
    }

    #[cfg(feature = "calls")]
    #[test]
    fn new_key_is_16_random_bytes() {
        let first = new_key().unwrap();
        let second = new_key().unwrap();
        assert_eq!(first.len(), KEY_LENGTH);
        assert_ne!(first, second);
    }
}

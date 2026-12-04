//! Remote participants of a live call, and the watch that ends the call when LiveKit drops it.

#[cfg_attr(not(feature = "calls"), allow(unused_imports))]
use super::*;

/// The last view-model sent per remote participant, by identity: a view-model is sent only when it
/// differs from the last one.
#[cfg(feature = "calls")]
#[derive(Default)]
pub(super) struct SeenParticipants(HashMap<String, CallParticipantVm>);

#[cfg(feature = "calls")]
impl SeenParticipants {
    /// Sends `participant` to the UI when its view-model differs from the last one sent.
    fn refresh(
        &mut self,
        ctx: &CoreCtx,
        room: &RoomId,
        participant: &livekit::prelude::RemoteParticipant,
    ) {
        let identity = participant.identity().to_string();
        let vm = participant_vm(&identity, participant);
        if self.0.get(&identity) == Some(&vm) {
            return;
        }
        self.0.insert(identity, vm.clone());
        ctx.emit(Event::Calls(CallsEvt::ParticipantChanged {
            room: room.clone(),
            participant: vm,
        }));
    }

    /// Forgets the participant `identity`, which left.
    fn forget(&mut self, identity: &str) {
        self.0.remove(identity);
    }
}

/// The room event loop of a call. It tells the UI about the remote participants (`initial` are the
/// ones already in the room) and the active speakers. When the LiveKit room disconnects on its own,
/// it ends the call and tells the UI with `Left`. When a capture (the camera or the screen share)
/// ends on its own, the returned signal is notified and the capture is stopped. The task acts on the
/// call only while `slot` still holds the call of `generation`, so a call that already left, or a
/// newer one, is not ended. The task is aborted with the call that owns it.
#[cfg(feature = "calls")]
pub(super) fn spawn_disconnect_watch(
    mut events: UnboundedReceiver<livekit::RoomEvent>,
    initial: Vec<livekit::prelude::RemoteParticipant>,
    slot: Arc<Slot>,
    generation: u64,
    room_id: RoomId,
    ctx: CoreCtx,
    e2ee: Option<(Arc<CallKeys>, E2eeManager)>,
) -> (JoinHandle<()>, Arc<Notify>) {
    let capture_ended = Arc::new(Notify::new());
    let ended = Arc::clone(&capture_ended);
    let task = tokio::spawn(async move {
        let mut seen = SeenParticipants::default();
        // The decoders of the remote video tracks: their entries go when this task ends.
        #[cfg(feature = "calls")]
        let mut videos = RemoteVideos::new(room_id.clone(), ctx.video_channel());
        for participant in &initial {
            seen.refresh(&ctx, &room_id, participant);
            if let Some((keys, _)) = &e2ee {
                e2ee::member_joined(keys, &participant.identity().to_string());
            }
        }
        loop {
            let event = tokio::select! {
                event = events.recv() => match event {
                    Some(event) => event,
                    None => break,
                },
                () = ended.notified() => {
                    end_ended_captures(&slot, generation, &room_id, &ctx).await;
                    continue;
                }
            };
            match event {
                livekit::RoomEvent::ParticipantConnected(participant) => {
                    if let Some((keys, _)) = &e2ee {
                        e2ee::member_joined(keys, &participant.identity().to_string());
                    }
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::ParticipantDisconnected(participant) => {
                    let identity = participant.identity().to_string();
                    seen.forget(&identity);
                    if let Some((keys, manager)) = &e2ee {
                        e2ee::member_left(keys, manager, &identity);
                    }
                    #[cfg(feature = "calls")]
                    videos.remove_participant(&identity);
                    ctx.emit(Event::Calls(CallsEvt::ParticipantLeft {
                        room: room_id.clone(),
                        identity,
                    }));
                }
                #[cfg(feature = "calls")]
                livekit::RoomEvent::TrackSubscribed {
                    track: RemoteTrack::Video(track),
                    publication,
                    participant,
                } => {
                    let source = if matches!(publication.source(), TrackSource::Screenshare) {
                        VideoSource::Screenshare
                    } else {
                        VideoSource::Camera
                    };
                    let identity = participant.identity().to_string();
                    if let Some((_, manager)) = &e2ee {
                        e2ee::log_subscribed(manager, &identity, &publication);
                    }
                    videos.subscribe(&identity, publication.sid(), source, track);
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::TrackSubscribed {
                    publication,
                    participant,
                    ..
                } => {
                    if let Some((_, manager)) = &e2ee {
                        let identity = participant.identity().to_string();
                        e2ee::log_subscribed(manager, &identity, &publication);
                    }
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::E2eeStateChanged { participant, state } => {
                    e2ee::log_state(participant.identity().as_str(), state);
                }
                #[cfg(feature = "calls")]
                livekit::RoomEvent::TrackUnsubscribed {
                    track,
                    publication,
                    participant,
                } => {
                    if matches!(track, RemoteTrack::Video(_)) {
                        let identity = participant.identity().to_string();
                        videos.unsubscribe(&identity, publication.sid());
                    }
                    seen.refresh(&ctx, &room_id, &participant);
                }
                livekit::RoomEvent::TrackPublished { participant, .. }
                | livekit::RoomEvent::TrackUnpublished { participant, .. }
                | livekit::RoomEvent::TrackMuted {
                    participant: livekit::prelude::Participant::Remote(participant),
                    ..
                }
                | livekit::RoomEvent::TrackUnmuted {
                    participant: livekit::prelude::Participant::Remote(participant),
                    ..
                } => seen.refresh(&ctx, &room_id, &participant),
                livekit::RoomEvent::ActiveSpeakersChanged { speakers } => {
                    ctx.emit(Event::Calls(CallsEvt::Speakers {
                        room: room_id.clone(),
                        identities: speakers
                            .iter()
                            .map(|speaker| speaker.identity().to_string())
                            .collect(),
                    }));
                }
                livekit::RoomEvent::Disconnected { .. } => {
                    let call = {
                        let mut guard = slot.lock().await;
                        if guard
                            .as_ref()
                            .is_some_and(|call| call.generation == generation)
                        {
                            guard.take()
                        } else {
                            None
                        }
                    };
                    if let Some(mut call) = call {
                        // This task is the watch: it must not abort itself while it ends the call.
                        call.watch = None;
                        if let Err(err) = call.finish().await {
                            ctx.error(Area::Calls, None, err.kind());
                        }
                        ctx.emit(Event::Calls(CallsEvt::Left {
                            request: None,
                            room: room_id.clone(),
                        }));
                    }
                    break;
                }
                _ => {}
            }
        }
    });
    (task, capture_ended)
}

/// Stops the camera and the share of the call of `generation` whose captures ended on their own, and
/// tells the UI the new local media. A call that already left, or a newer one, is not touched.
#[cfg(feature = "calls")]
pub(super) async fn end_ended_captures(
    slot: &Slot,
    generation: u64,
    room_id: &RoomId,
    ctx: &CoreCtx,
) {
    let mut guard = slot.lock().await;
    let Some(call) = guard.as_mut().filter(|call| call.generation == generation) else {
        return;
    };
    if call.stop_ended_captures().await {
        ctx.emit(Event::Calls(CallsEvt::LocalMedia {
            room: room_id.clone(),
            media: call.local_media(),
        }));
    }
}

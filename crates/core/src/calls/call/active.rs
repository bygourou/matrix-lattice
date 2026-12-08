//! A call this device is in: its membership, the LiveKit room with its media, and the teardown.

use super::*;

/// A call this device is in: the generation of the join, the membership, the LiveKit room, and the
/// task that watches the LiveKit room for a disconnect. Finishing or dropping the call aborts the
/// tasks it owns.
pub(crate) struct ActiveCall {
    pub(crate) generation: u64,
    pub(super) room: Room,
    /// The room ID of the call, for the video entries.
    pub(super) room_id: RoomId,
    /// The LiveKit identity of this device (`@user:server:DEVICE`), for the video entries.
    pub(super) identity: String,
    /// The latest-frame channel of the video.
    pub(super) frames: VideoChannel,
    /// Whether a screen source was there when the call joined: the UI offers the share only then.
    pub(super) screen_available: bool,
    pub(super) presence: Presence,
    #[cfg(feature = "calls")]
    pub(super) live: livekit::Room,
    /// The platform audio: the microphone and the speaker. `None` without an audio device.
    #[cfg(feature = "calls")]
    pub(super) audio: Option<PlatformAudio>,
    /// The published microphone. `None` without an audio device, or when the publish failed.
    #[cfg(feature = "calls")]
    pub(super) mic: Option<LocalTrackPublication>,
    /// The disconnect watch. `None` once it is aborted, or when the watch itself ends the call.
    #[cfg(feature = "calls")]
    pub(super) watch: Option<JoinHandle<()>>,
    /// The published camera: its capture and its track publication. `None` when the camera is off.
    #[cfg(feature = "calls")]
    pub(super) camera: Option<(LocalCamera, LocalTrackPublication)>,
    /// The published screen share: its capture and its track publication. `None` when not sharing.
    #[cfg(feature = "calls")]
    pub(super) screen: Option<(LocalScreen, LocalTrackPublication)>,
    /// Notified when the camera or the screen capture ends on its own: the room event loop then
    /// stops it.
    #[cfg(feature = "calls")]
    pub(super) capture_ended: Arc<Notify>,
    /// The call keys of an encrypted room. `None` in an unencrypted room.
    #[cfg(feature = "calls")]
    pub(super) keys: Option<Arc<CallKeys>>,
    /// The to-device handler that installs the call keys of others. Dropped with the call.
    #[cfg(feature = "calls")]
    pub(super) key_handler: Option<EventHandlerDropGuard>,
}

impl ActiveCall {
    /// Ends the call: the membership first, then the LiveKit room. On failure the call is left
    /// running (its keep-alive is stopped, its LiveKit room still connected), so the caller can put
    /// it back and try again. The LiveKit room is closed only once the membership is ended.
    pub(crate) async fn finish(&mut self) -> Result<(), CallsError> {
        end_presence(&self.room, &self.presence).await?;
        #[cfg(feature = "calls")]
        {
            if let Some(watch) = self.watch.take() {
                watch.abort();
            }
            if let Some(keys) = &self.keys {
                keys.stop();
            }
            self.key_handler = None;
            // The LiveKit room closes first: it unpublishes its own tracks. Unpublishing each track
            // before the close queued a publisher renegotiation that the close then cut short (the
            // "failed to negotiate the publisher" error at ERROR level).
            if let Err(err) = self.live.close().await {
                debug!("cannot close the LiveKit room: {err}");
            }
            // The captures stop after the room; their tracks went with it.
            self.screen = None;
            self.camera = None;
            // The media goes after the LiveKit room: the microphone and the speaker stop with the last
            // handle of the platform audio.
            self.mic = None;
            self.audio = None;
        }
        // The remote tracks end with the watch (their entries too); this clears them now.
        self.frames.clear_room(&self.room_id);
        Ok(())
    }

    /// Publishes (`on`) or unpublishes the camera of this device in the call. Turning on needs a
    /// camera `port`; when the camera cannot start or publish, nothing changes and it fails.
    pub(crate) async fn set_camera(
        &mut self,
        on: bool,
        port: Option<&Arc<dyn CameraSource>>,
        device: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            if !on {
                self.stop_camera().await;
                return Ok(());
            }
            self.stop_ended_camera().await;
            if self.camera.is_some() {
                return Ok(());
            }
            let port = port.ok_or(CallsError::CameraUnavailable)?;
            let key = VideoKey {
                room: self.room_id.clone(),
                participant: self.identity.clone(),
                source: VideoSource::Camera,
            };
            let camera = publish_camera(
                &self.live,
                port,
                key,
                device,
                self.frames.clone(),
                Arc::clone(&self.capture_ended),
            )
            .await?;
            self.camera = Some(camera);
            Ok(())
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (on, port, device);
            if on {
                Err(CallsError::CameraUnavailable)
            } else {
                Ok(())
            }
        }
    }

    /// Starts sharing the screen `source` (an ID from the screen port) in the call, or switches the
    /// share to it (`Some`), or stops the share (`None`). Starting needs a `port`. When the new source
    /// cannot start or publish, the call fails and the share is off: a switch has already stopped the
    /// old capture and unpublished its track. Only one share runs per call: a switch stops the old
    /// capture before the new one starts, on the same track.
    pub(crate) async fn set_screen(
        &mut self,
        port: Option<&Arc<dyn ScreenSource>>,
        source: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            let Some(id) = source else {
                self.stop_screen().await;
                return Ok(());
            };
            let port = port.ok_or(CallsError::ScreenUnavailable)?;
            if let Some((screen, publication)) = self.screen.take() {
                match screen.switch(port, id, self.frames.clone()).await {
                    Ok(next) => self.screen = Some((next, publication)),
                    Err(err) => {
                        self.unpublish(&publication).await;
                        return Err(err);
                    }
                }
                return Ok(());
            }
            let key = VideoKey {
                room: self.room_id.clone(),
                participant: self.identity.clone(),
                source: VideoSource::Screenshare,
            };
            let screen = publish_screen(
                &self.live,
                port,
                key,
                id,
                self.frames.clone(),
                Arc::clone(&self.capture_ended),
            )
            .await?;
            self.screen = Some(screen);
            Ok(())
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (port, source);
            Err(CallsError::ScreenUnavailable)
        }
    }

    /// Unpublishes the screen track and stops the capture. Does nothing when not sharing.
    #[cfg(feature = "calls")]
    async fn stop_screen(&mut self) {
        if let Some((screen, publication)) = self.screen.take() {
            self.unpublish(&publication).await;
            drop(screen);
        }
    }

    /// Stops the share when its capture ended on its own. Returns whether it did.
    #[cfg(feature = "calls")]
    async fn stop_ended_screen(&mut self) -> bool {
        if self
            .screen
            .as_ref()
            .is_some_and(|(screen, _)| screen.has_ended())
        {
            self.stop_screen().await;
            true
        } else {
            false
        }
    }

    /// Unpublishes the camera track and stops the capture when the capture ended on its own.
    /// Returns whether it did.
    #[cfg(feature = "calls")]
    async fn stop_ended_camera(&mut self) -> bool {
        if self
            .camera
            .as_ref()
            .is_some_and(|(camera, _)| camera.has_ended())
        {
            self.stop_camera().await;
            true
        } else {
            false
        }
    }

    /// Stops the camera and the share whose captures ended on their own. Returns whether any did.
    #[cfg(feature = "calls")]
    pub(super) async fn stop_ended_captures(&mut self) -> bool {
        let camera = self.stop_ended_camera().await;
        let screen = self.stop_ended_screen().await;
        camera || screen
    }

    /// Moves the published camera to `device`. The old capture is stopped before the new one starts,
    /// and the new one feeds the same track. When the new capture cannot start, the camera is off:
    /// its track is unpublished and the error is returned. Does nothing when the camera is off.
    pub(crate) async fn restart_camera(
        &mut self,
        port: &Arc<dyn CameraSource>,
        device: Option<&str>,
    ) -> Result<(), CallsError> {
        #[cfg(feature = "calls")]
        {
            let Some((camera, publication)) = self.camera.take() else {
                return Ok(());
            };
            let key = camera.key().clone();
            let ended = camera.ended();
            let source = camera.detach();
            drop(camera);
            match LocalCamera::start(port, device, key, self.frames.clone(), ended).await {
                Ok(next) => {
                    if let Some(source) = source {
                        next.attach(source);
                    }
                    self.camera = Some((next, publication));
                    Ok(())
                }
                Err(err) => {
                    self.unpublish(&publication).await;
                    Err(err)
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = (port, device);
            Ok(())
        }
    }

    /// Unpublishes the camera track and stops the capture. Does nothing when the camera is off.
    #[cfg(feature = "calls")]
    async fn stop_camera(&mut self) {
        if let Some((camera, publication)) = self.camera.take() {
            self.unpublish(&publication).await;
            drop(camera);
        }
    }

    /// Unpublishes the camera track `publication` from the LiveKit room. A failure is logged.
    #[cfg(feature = "calls")]
    async fn unpublish(&self, publication: &LocalTrackPublication) {
        if let Err(err) = self
            .live
            .local_participant()
            .unpublish_track(&publication.sid())
            .await
        {
            debug!("cannot unpublish the camera: {err}");
        }
    }

    /// The local media of this device in the call.
    pub(crate) fn local_media(&self) -> LocalMediaVm {
        LocalMediaVm {
            audio_available: self.has_mic(),
            mic_muted: self.mic_muted(),
            camera_on: self.has_camera(),
            screen_sharing: self.has_screen(),
            screen_share_available: self.screen_available,
        }
    }

    /// Whether a screen share track is published.
    fn has_screen(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.screen.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether a camera track is published.
    fn has_camera(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.camera.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether a microphone track is published.
    fn has_mic(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.mic.is_some()
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Whether the published microphone is muted.
    fn mic_muted(&self) -> bool {
        #[cfg(feature = "calls")]
        {
            self.mic
                .as_ref()
                .is_some_and(LocalTrackPublication::is_muted)
        }
        #[cfg(not(feature = "calls"))]
        {
            false
        }
    }

    /// Mutes or unmutes the published microphone, on the server. Does nothing without a microphone.
    pub(crate) fn set_mic_muted(&self, muted: bool) {
        #[cfg(feature = "calls")]
        {
            if let Some(mic) = &self.mic {
                if muted {
                    mic.mute();
                } else {
                    mic.unmute();
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = muted;
        }
    }

    /// Applies `settings` to the platform audio of the call: devices and processing.
    pub(crate) async fn apply_settings(&self, settings: &AudioSettings) {
        #[cfg(feature = "calls")]
        {
            if let Some(audio) = self.audio.clone() {
                let settings = settings.clone();
                if let Err(err) =
                    tokio::task::spawn_blocking(move || apply_audio_settings(&audio, &settings))
                        .await
                {
                    debug!("cannot apply the audio settings: {err}");
                }
            }
        }
        #[cfg(not(feature = "calls"))]
        {
            let _ = settings;
        }
    }
}

impl Drop for ActiveCall {
    fn drop(&mut self) {
        #[cfg(feature = "calls")]
        {
            if let Some(watch) = self.watch.take() {
                watch.abort();
            }
        }
    }
}

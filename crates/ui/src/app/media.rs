use super::*;
use crate::host::RecordingProgress;

impl App {
    /// Opens the microphone for a voice message to the open room. The recorder opens off the
    /// update loop; the bar shows once it answers.
    pub(super) fn start_recording(&mut self) -> Task<Message> {
        if self.recording.is_some() || self.recording_pending {
            return Task::none();
        }
        let Some(room) = self.room.timeline_room().cloned() else {
            return Task::none();
        };
        self.recording_pending = true;
        let start = self.host.start_recording.clone();
        let job = tokio::task::spawn_blocking(move || start().map(Shared::new));
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| Message::RecordingStarted(room, result),
        )
    }

    /// Shows the bar once the recorder is open, when its room is still open and nothing else
    /// records. A recorder that comes too late, or behind the app lock, is cancelled.
    pub(super) fn recording_started(
        &mut self,
        room: RoomId,
        result: Result<Shared<dyn HostRecording>, String>,
    ) -> Task<Message> {
        self.recording_pending = false;
        match result {
            Ok(recorder)
                if self.recording.is_none()
                    && !self.lock.covers()
                    && self.room.timeline_room() == Some(&room) =>
            {
                self.composer
                    .set_recording(Some(screens::composer::RecordingView::default()));
                self.recording = Some(ActiveRecording {
                    recorder,
                    room,
                    live: true,
                });
            }
            Ok(recorder) => cancel_host_recorder(&recorder),
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Stops the recording and sends it as a voice message, as a reply when the composer is
    /// replying. The reply banner stays as it was.
    pub(super) fn send_recording(&mut self) -> Task<Message> {
        let Some((room, in_reply_to, recorder)) = self.take_recording() else {
            return Task::none();
        };
        let generation = self.recording_generation;
        let job = tokio::task::spawn_blocking(move || recorder.stop());
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| Message::VoiceRecorded {
                room,
                in_reply_to,
                generation,
                result,
            },
        )
    }

    /// Ends the recording for a send: the bar hides, and the room, the reply in progress and the
    /// recorder to stop come out. `None` when nothing records.
    pub(super) fn take_recording(
        &mut self,
    ) -> Option<(RoomId, Option<EventId>, Box<dyn HostRecording>)> {
        let active = self.recording.take()?;
        self.composer.set_recording(None);
        let in_reply_to = self.composer.reply_target();
        let recorder = active.recorder.take()?;
        Some((active.room, in_reply_to, recorder))
    }

    /// Sends the recording the host stopped: the timeline sends it to the room it was started in.
    /// A clip stopped before a logout or a room change is dropped.
    pub(super) fn voice_recorded(
        &mut self,
        room: RoomId,
        in_reply_to: Option<EventId>,
        generation: u64,
        result: Result<RecordedVoice, String>,
    ) -> Task<Message> {
        if generation != self.recording_generation {
            return Task::none();
        }
        match result {
            Ok(voice) => {
                self.room.on_own_send();
                self.send(Command::Timeline(TimelineCmd::SendVoice {
                    request: RequestId::next(),
                    room,
                    ogg: voice.ogg,
                    duration_ms: voice.duration_ms,
                    waveform: voice.waveform,
                    in_reply_to,
                }));
            }
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Ends the microphone of the recording in progress, for the app lock, and keeps what it
    /// recorded: [`LockMessage::Recorded`] brings it back to the bar, to be sent or dropped after
    /// the unlock. `None` when the microphone is not open.
    pub(super) fn hold_recording(&mut self) -> Option<Task<Message>> {
        // One being opened is cancelled when it answers.
        self.recording_pending = false;
        if !self.records() {
            return None;
        }
        let active = self.recording.take()?;
        self.composer.set_recording(None);
        let recorder = active.recorder.take()?;
        let (room, generation) = (active.room, self.recording_generation);
        let job = tokio::task::spawn_blocking(move || recorder.stop());
        Some(Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| {
                Message::Lock(LockMessage::Recorded {
                    room,
                    generation,
                    result,
                })
            },
        ))
    }

    /// Shows a recording the app lock ended in the bar again, when its room is still open.
    pub(super) fn show_held_recording(
        &mut self,
        room: RoomId,
        generation: u64,
        result: Result<RecordedVoice, String>,
    ) {
        let voice = match result {
            Ok(voice) => voice,
            Err(err) => {
                tracing::warn!(%err, "the recording the app lock ended is lost");
                return;
            }
        };
        if generation != self.recording_generation
            || self.recording.is_some()
            || self.room.timeline_room() != Some(&room)
        {
            return;
        }
        self.composer
            .set_recording(Some(screens::composer::RecordingView {
                duration_ms: voice.duration_ms,
                level: 0.0,
                stopped: true,
            }));
        self.recording = Some(ActiveRecording {
            recorder: Shared::new(Box::new(HeldRecording(voice))),
            room,
            live: false,
        });
    }

    /// Whether the microphone is open for a voice message.
    pub(super) fn records(&self) -> bool {
        self.recording.as_ref().is_some_and(|active| active.live)
    }

    /// Discards the recording in progress and hides the bar.
    pub(super) fn cancel_recording(&mut self) {
        self.composer.set_recording(None);
        if let Some(active) = self.recording.take() {
            cancel_host_recorder(&active.recorder);
        }
    }

    /// When the open room changes, the voice state of the old room ends: the recording and the
    /// playback stop, a recorder being opened is not waited for, and the clip being stopped is
    /// dropped when it answers.
    pub(super) fn voice_room_changed(&mut self) {
        let room = self.room.timeline_room().cloned();
        if room == self.voice_room {
            return;
        }
        self.voice_room = room;
        self.recording_pending = false;
        // A clip already being sent keeps going: it was addressed to the room it was recorded in.
        // Only a logout drops it (`stop_voice`).
        self.cancel_recording();
        self.voice_generation += 1;
        self.stop_playback();
    }

    /// Moves the bar and the playing tile: the recorder's length and level, the player's
    /// position. A recording that reached its limit is sent; a playback that ended stops.
    pub(super) fn voice_tick(&mut self) -> Task<Message> {
        let recording = self
            .recording
            .as_ref()
            .and_then(|active| active.recorder.with(|recorder| recorder.progress()));
        if let Some(progress) = recording {
            let stopped = !self.records();
            self.composer
                .set_recording(Some(screens::composer::RecordingView {
                    duration_ms: progress.duration_ms,
                    level: progress.level,
                    stopped,
                }));
            if progress.full {
                return self.send_recording();
            }
        }
        if let Some(player) = &self.sound_playback {
            let finished = player
                .with(|playback| playback.progress().finished)
                .unwrap_or(true);
            if finished {
                self.stop_sound_playback();
            }
        }
        if self.playback.is_some() {
            let progress = self.playback.as_ref().and_then(|active| {
                active
                    .player
                    .with(|playback| playback.progress())
                    .map(|progress| (active.key.clone(), progress))
            });
            match progress {
                Some((key, progress)) if !progress.finished => self.room.set_voice(Some((
                    key,
                    VoiceProgress {
                        playing: progress.playing,
                        position_ms: progress.position_ms,
                        // A length of 0 is a file the player has not read yet.
                        duration_ms: (progress.duration_ms > 0).then_some(progress.duration_ms),
                    },
                ))),
                _ => self.stop_playback(),
            }
        }
        Task::none()
    }

    /// The play button and the waveform of a voice tile. The message plays when it is the one
    /// playing; any other starts its download, and plays when the download answers.
    pub(super) fn voice_action(
        &mut self,
        key: EventKey,
        source: MediaRef,
        action: VoiceAction,
    ) -> Task<Message> {
        if action == VoiceAction::CycleSpeed {
            self.extras.cycle_playback_speed();
            self.sync_playback_speed();
            return Task::none();
        }
        let playing = self
            .playback
            .as_ref()
            .filter(|active| active.key == key)
            .map(|active| active.player.clone());
        match (playing, action) {
            (Some(player), VoiceAction::Toggle) => {
                player.with(|playback| {
                    let progress = playback.progress();
                    if progress.finished {
                        playback.seek(0);
                        playback.resume();
                    } else if progress.playing {
                        playback.pause();
                    } else {
                        playback.resume();
                    }
                });
            }
            (Some(player), VoiceAction::Seek(fraction)) => {
                player.with(|playback| {
                    let duration = playback.progress().duration_ms as f64;
                    playback.seek((f64::from(fraction.clamp(0.0, 1.0)) * duration) as u64);
                });
            }
            (None, VoiceAction::Toggle) => {
                self.stop_playback();
                return self.fetch_voice(key, source);
            }
            // Seeking needs the message playing: a click on a tile that is not playing does nothing.
            (None, VoiceAction::Seek(_)) => {}
            (_, VoiceAction::CycleSpeed) => {}
        }
        Task::none()
    }

    /// Asks the core for the audio of a voice message; its answer starts the playback.
    pub(super) fn fetch_voice(&mut self, key: EventKey, source: MediaRef) -> Task<Message> {
        let request = RequestId::next();
        // A new voice target: the answers to the previous ones are stale.
        self.voice_generation += 1;
        self.voice_fetch = Some((request, key));
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        Task::none()
    }

    /// Plays the audio the core answered for the download in progress. Encrypted media answers
    /// with bytes, plain media with a cache file. A failed download is logged, not shown.
    pub(super) fn voice_answer(&mut self, event: &Event) -> Task<Message> {
        let Some((request, key)) = self.voice_fetch.clone() else {
            return Task::none();
        };
        let generation = self.voice_generation;
        match event {
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                self.voice_fetch = None;
                let play = self.host.play_audio.clone();
                let bytes = bytes.clone();
                let job = tokio::task::spawn_blocking(move || play(bytes).map(Shared::new));
                playback_task(job, key, generation)
            }
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => {
                self.voice_fetch = None;
                let play = self.host.play_audio.clone();
                let path = path.clone();
                let job = tokio::task::spawn_blocking(move || {
                    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
                    play(bytes).map(Shared::new)
                });
                playback_task(job, key, generation)
            }
            Event::Error {
                request: Some(answer),
                kind,
                ..
            } if *answer == request => {
                self.voice_fetch = None;
                tracing::warn!(?kind, "a voice message could not be downloaded");
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Makes the player the voice message playing, from the start. The one before stops. An
    /// answer from an older voice generation is stale: its player is stopped and it is ignored.
    pub(super) fn voice_playing(
        &mut self,
        key: EventKey,
        generation: u64,
        result: Result<Shared<dyn HostPlayback>, String>,
    ) -> Task<Message> {
        if generation != self.voice_generation {
            if let Ok(player) = result {
                stop_host_player(&player);
            }
            return Task::none();
        }
        match result {
            Ok(player) => {
                self.stop_playback();
                if let Some(speed) = self.extras.playback_speed() {
                    player.with(|playback| playback.set_speed(speed));
                }
                self.room.set_voice(Some((
                    key.clone(),
                    VoiceProgress {
                        playing: true,
                        position_ms: 0,
                        duration_ms: None,
                    },
                )));
                self.playback = Some(ActivePlayback { key, player });
            }
            Err(text) => self.error_toast(text),
        }
        Task::none()
    }

    /// Stops the playback in progress and clears its tile. The player is stopped off the update
    /// loop.
    pub(super) fn stop_playback(&mut self) {
        self.room.set_voice(None);
        if let Some(active) = self.playback.take() {
            stop_host_player(&active.player);
        }
    }

    /// Stops the recording and the playback, and drops the download: the account is gone. The
    /// generations move on, so a stop or an answer still in flight is dropped.
    pub(super) fn stop_voice(&mut self) {
        self.recording_generation += 1;
        self.recording_pending = false;
        self.cancel_recording();
        self.stop_sounds();
    }

    /// Stops what plays (a voice message, a notification sound) or is about to.
    pub(super) fn stop_sounds(&mut self) {
        self.voice_generation += 1;
        self.stop_playback();
        self.stop_sound_playback();
        self.pending_sounds.clear();
        self.voice_fetch = None;
    }

    /// Plays a sound file (a custom notification sound or its Play test) off the update loop. A
    /// new playback makes an older result stale; `account` is refreshed on failure.
    pub(super) fn play_sound_file(
        &mut self,
        path: PathBuf,
        volume: u8,
        report_error: bool,
        account: Option<AccountKey>,
    ) -> Task<Message> {
        self.sound_generation = self.sound_generation.wrapping_add(1);
        let generation = self.sound_generation;
        let play = self.host.play_sound.clone();
        let job = tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path).map_err(|err| err.to_string())?;
            play(bytes, volume).map(Shared::new)
        });
        Task::perform(
            async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
            move |result| Message::SoundPlayed {
                generation,
                report_error,
                account,
                result,
            },
        )
    }

    /// Makes `result` the sound playing, stopping the previous one. A result of an older
    /// generation is stale: its player is stopped and it is ignored. A failure refreshes the
    /// account's sound settings so later notifications fall back.
    pub(super) fn sound_played(
        &mut self,
        generation: u64,
        report_error: bool,
        account: Option<AccountKey>,
        result: Result<Shared<dyn HostPlayback>, String>,
    ) -> Task<Message> {
        if generation != self.sound_generation {
            if let Ok(player) = result {
                stop_host_player(&player);
            }
            return Task::none();
        }
        match result {
            Ok(player) => {
                self.stop_sound_player();
                self.sound_playback = Some(player);
            }
            Err(text) => {
                if let Some(key) = account {
                    self.refresh_notification_sounds(key);
                }
                if report_error {
                    self.error_toast(text);
                } else {
                    tracing::warn!(%text, "custom notification sound could not play");
                }
            }
        }
        Task::none()
    }

    /// Stops the custom notification sound playing, off the update loop, and makes any in-flight
    /// result stale.
    pub(super) fn stop_sound_playback(&mut self) {
        self.sound_generation = self.sound_generation.wrapping_add(1);
        self.stop_sound_player();
    }

    /// Stops the player of the sound playing, without touching the generation.
    fn stop_sound_player(&mut self) {
        if let Some(player) = self.sound_playback.take() {
            stop_host_player(&player);
        }
    }

    /// Fetches the full file of `source` to copy it to the clipboard. The answer decodes it and
    /// hands it to the host (see [`App::copy_image_answer`]).
    pub(super) fn copy_image(&mut self, source: MediaRef) -> Task<Message> {
        let request = RequestId::next();
        if !self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        })) {
            self.error_toast(t!("w11-image-copy-failed"));
            return Task::none();
        }
        self.copy_image = Some(request);
        Task::none()
    }

    /// Applies the answer to the copy of an image to the clipboard: the full file is decoded to
    /// RGBA and written through the host's clipboard writer, off the UI thread.
    pub(super) fn copy_image_answer(&mut self, event: &Event) -> Task<Message> {
        let Some(request) = self.copy_image else {
            return Task::none();
        };
        match event {
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => {
                self.copy_image = None;
                let path = path.clone();
                let write = self.host.write_clipboard_image.clone();
                Task::perform(
                    async move {
                        let bytes = tokio::fs::read(path).await.map_err(|err| err.to_string())?;
                        tokio::task::spawn_blocking(move || {
                            let image = clipboard_image_of(&bytes)?;
                            write(image)
                        })
                        .await
                        .map_err(|err| err.to_string())?
                    },
                    Message::ImageCopied,
                )
            }
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                self.copy_image = None;
                let bytes = bytes.clone();
                let write = self.host.write_clipboard_image.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let image = clipboard_image_of(&bytes)?;
                            write(image)
                        })
                        .await
                        .map_err(|err| err.to_string())?
                    },
                    Message::ImageCopied,
                )
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                self.copy_image = None;
                Task::done(Message::ImageCopied(Err(
                    "the image could not be fetched".to_owned()
                )))
            }
            _ => Task::none(),
        }
    }

    /// Applies the end of a copy of an image to the clipboard: a confirmation or an error toast.
    pub(super) fn image_copied(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => {
                self.success_toast(t!("w11-copied"));
            }
            Err(err) => {
                tracing::warn!(error = %err, "cannot copy the image");
                self.error_toast(t!("w11-image-copy-failed"));
            }
        }
        Task::none()
    }

    /// Applies the answers to the full file of the open lightbox. The bytes or the cache file are
    /// decoded in a task, off the UI thread; a failed fetch shows the failure.
    pub(super) fn lightbox_answer(&mut self, event: &Event) -> Task<Message> {
        let Some(lightbox) = self.lightbox.as_mut() else {
            return Task::none();
        };
        let request = lightbox.request();
        match event {
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => {
                Lightbox::read(request, path.clone()).map(Message::Lightbox)
            }
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                Lightbox::decode(request, bytes.clone()).map(Message::Lightbox)
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                lightbox.update(lightbox::Message::Failed(request));
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Routes a message of the lightbox: Close closes the overlay, Save runs the save path, the
    /// rest changes the view.
    pub(super) fn lightbox_message(&mut self, message: lightbox::Message) -> Task<Message> {
        match message {
            lightbox::Message::Close => self.route(Message::CloseOverlay),
            lightbox::Message::Save => match &self.lightbox {
                Some(lightbox) => {
                    let picture = lightbox.picture();
                    self.save_media(picture.source.clone(), picture.name.clone())
                }
                None => Task::none(),
            },
            // The forward dialog does not open over another overlay: the lightbox closes first.
            lightbox::Message::Forward => {
                let forward = self
                    .lightbox
                    .as_ref()
                    .and_then(|lightbox| lightbox.picture().forward.clone());
                match forward {
                    Some(message) => {
                        let closed = self.route(Message::CloseOverlay);
                        self.forward_message(message);
                        closed
                    }
                    None => Task::none(),
                }
            }
            message => {
                if let Some(lightbox) = &mut self.lightbox {
                    lightbox.update(message);
                }
                Task::none()
            }
        }
    }

    /// Opens the video view of a video. The full file is fetched (no poster): the view shows a
    /// spinner until the file is ready. Does nothing while another overlay is open.
    pub(super) fn open_video(&mut self, clip: VideoClip) -> Task<Message> {
        if self.overlay.is_some() {
            return Task::none();
        }
        let request = RequestId::next();
        let source = clip.source.clone();
        let twelve_hour = self.display_prefs.twelve_hour_timestamps;
        self.video = Some(VideoView::new(clip, request).with_twelve_hour(twelve_hour));
        self.overlay = Some(Overlay::Video);
        self.send(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: None,
        }));
        // Drop the keyboard focus of the widgets: a focused text input would take the keys of
        // the video. The view replaces the base view, so the composer is not in the tree it walks.
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }

    /// Closes the video view, if it is the open overlay, and drops its player (which stops it).
    pub(super) fn close_video(&mut self) {
        // Dropping a playing view stops its pipeline, which may wait on GStreamer: off the UI
        // thread. A plain thread, so no runtime is needed.
        if let Some(video) = self.video.take() {
            std::thread::spawn(move || drop(video));
        }
        if self.overlay == Some(Overlay::Video) {
            self.overlay = None;
        }
    }

    /// Applies the answers to the full file of the open video. A cache file opens from its path,
    /// bytes from memory, off the UI thread; a failed fetch shows the failure.
    pub(super) fn video_answer(&mut self, event: &Event) -> Task<Message> {
        let Some(video) = self.video.as_mut() else {
            return Task::none();
        };
        let request = video.request();
        match event {
            Event::Media(MediaEvt::Fetched {
                request: answer,
                path,
            }) if *answer == request => open_video_player(request, VideoSource::File(path.clone())),
            Event::Media(MediaEvt::FetchedBytes {
                request: answer,
                bytes,
            }) if *answer == request => {
                open_video_player(request, VideoSource::Bytes(Arc::from(bytes.clone())))
            }
            Event::Error {
                request: Some(answer),
                ..
            } if *answer == request => {
                video.failed();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Applies the opened player to the open video, when it is still the one it was opened for.
    /// A player that arrives after the view moved on is dropped off the UI thread (its drop stops
    /// the pipeline, which may block).
    pub(super) fn video_opened(
        &mut self,
        request: RequestId,
        result: Result<SharedPlayer, String>,
    ) -> Task<Message> {
        let player = result.map(|shared| shared.take());
        match self
            .video
            .as_mut()
            .filter(|video| video.request() == request)
        {
            Some(video) => match player {
                Ok(Some(player)) => video.opened(Ok(player)),
                Ok(None) => video.opened(Err("the player was already taken".to_owned())),
                Err(error) => video.opened(Err(error)),
            },
            None => {
                if let Ok(Some(player)) = player {
                    // The closure ends with the player, so its drop runs off the UI thread.
                    tokio::task::spawn_blocking(move || {
                        let _player = player;
                    });
                }
            }
        }
        Task::none()
    }

    /// Routes a message of the video view: Close closes the overlay, Save runs the save path, the
    /// rest goes to the player.
    pub(super) fn video_message(&mut self, message: VideoViewMessage) -> Task<Message> {
        match message {
            VideoViewMessage::Close => self.route(Message::CloseOverlay),
            VideoViewMessage::Save => match &self.video {
                Some(video) => {
                    let clip = video.clip();
                    self.save_media(clip.source.clone(), clip.name.clone())
                }
                None => Task::none(),
            },
            message => {
                if let Some(video) = &mut self.video {
                    video.update(message);
                }
                Task::none()
            }
        }
    }
}

/// The voice recording in progress: its recorder and the room the message goes to.
pub(super) struct ActiveRecording {
    pub(super) recorder: Shared<dyn HostRecording>,
    pub(super) room: RoomId,
    /// Whether the microphone is open: not once the app lock ended it.
    pub(super) live: bool,
}

/// A recording the app lock ended, for the bar: it is sent and dropped as one in progress.
struct HeldRecording(RecordedVoice);

impl HostRecording for HeldRecording {
    fn progress(&self) -> RecordingProgress {
        RecordingProgress {
            duration_ms: self.0.duration_ms,
            level: 0.0,
            full: false,
        }
    }

    fn stop(self: Box<Self>) -> Result<RecordedVoice, String> {
        Ok(self.0)
    }

    fn cancel(self: Box<Self>) {}
}

/// The voice message playing, and its player.
pub(super) struct ActivePlayback {
    pub(super) key: EventKey,
    pub(super) player: Shared<dyn HostPlayback>,
}

/// Opens the player of a fetched video on a blocking thread: GStreamer starts and scans its plugins
/// on the first open, which takes seconds. The result comes back as `Message::VideoOpened`.
pub(super) fn open_video_player(request: RequestId, source: VideoSource) -> Task<Message> {
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || VideoPlayer::open(source)).await {
                Ok(Ok(player)) => Ok(SharedPlayer::new(player)),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(error.to_string()),
            }
        },
        move |result| Message::VideoOpened(request, result),
    )
}

/// Stops a recorder that is no longer wanted. Closing the microphone may block, so it runs off
/// the update loop, detached.
pub(super) fn cancel_host_recorder(recorder: &Shared<dyn HostRecording>) {
    if let Some(recorder) = recorder.take() {
        tokio::task::spawn_blocking(move || recorder.cancel());
    }
}

/// Stops a player that is no longer wanted, off the update loop, detached.
pub(super) fn stop_host_player(player: &Shared<dyn HostPlayback>) {
    if let Some(player) = player.take() {
        tokio::task::spawn_blocking(move || player.stop());
    }
}

/// Waits for a player opened off the update loop, then makes it the voice message of `key`, if
/// the voice generation `generation` is still the current one.
pub(super) fn playback_task(
    job: tokio::task::JoinHandle<Result<Shared<dyn HostPlayback>, String>>,
    key: EventKey,
    generation: u64,
) -> Task<Message> {
    Task::perform(
        async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
        move |result| Message::VoicePlaying(key, generation, result),
    )
}

/// Decodes an image file to the RGBA pixels the clipboard takes (the first frame of an
/// animation). `Err` carries the reason it could not be decoded.
pub(super) fn clipboard_image_of(bytes: &[u8]) -> Result<ClipboardImage, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|err| err.to_string())?
        .into_rgba8();
    let (width, height) = image.dimensions();
    Ok(ClipboardImage {
        width,
        height,
        rgba: image.into_raw(),
    })
}

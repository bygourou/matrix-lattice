use super::*;

impl State {
    /// Handles a message. The task is the decode of a picture read from the cache.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Decoration(m) => {
                if let Some(room) = &self.room
                    && let Some(command) = decorations::command(m, room)
                {
                    self.outbox.push(command);
                }
            }
            // The room view (or the thread) takes the download before it reaches the tiles.
            Message::Download(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::OpenImage(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::OpenVideo(_) => {}
            // The room view (or the thread) takes the click before it reaches the tiles.
            Message::Voice(..) => {}
            // The room view (or the thread) takes the accept before it reaches the tiles.
            Message::AcceptVerification(_) => {}
            Message::ToggleGroup(first) => {
                let Some(run) = self
                    .groups
                    .group_of(&first)
                    .filter(|run| run.first == first)
                else {
                    return Task::none();
                };
                if self.expanded.contains(&first) {
                    for id in &run.ids {
                        self.expanded.remove(id);
                    }
                } else {
                    self.expanded.extend(run.ids.iter().cloned());
                }
            }
            Message::Parsed { id, source, doc } => {
                self.outbox.extend(self.emoji.want(doc.emoji_mxc_uris()));
                self.rich.parsed(id, source, doc);
            }
            Message::RevealSpoiler(id, spoiler) => self.rich.reveal(id, spoiler),
            Message::ToggleCode(id, code) => self.rich.toggle_code(id, code),
            Message::OpenLink(url) => {
                if is_permalink(&url) {
                    // Pills and permalinks stay in the app; navigation to them comes later.
                    tracing::debug!(%url, "permalink clicked: in-app navigation not wired yet");
                } else {
                    self.outbox
                        .push(Command::Session(SessionCmd::OpenUrl { url }));
                }
            }
            // The room view routes the permalink before it reaches the tiles.
            Message::OpenPermalink(_) => {}
            Message::Image(id, message) => self.media.update(&id, message),
            Message::FileRead(id, bytes) => return self.media.decode(id, bytes.0),
            Message::Emoji(message) => return self.emoji.update(message).map(Message::Emoji),
            Message::Map(message) => self.maps.update(message),
            Message::Preview(message) => {
                return self.previews.update(message).map(Message::Preview);
            }
            // The room view or the thread opens the quoted event before it reaches the tiles.
            Message::Quote(..) => {}
            Message::Poll(poll::Message::Vote { poll, answers }) => self.vote(poll, answers),
            Message::DayMenu(open) => self.day_menu = open,
            // The room view (or the thread) takes the choice before it reaches the tiles, and
            // closes the menu.
            Message::Jump(_) => {}
            Message::Hover(id) => {
                self.hovered = Some(id);
                self.sync_motion();
            }
            Message::RevealMedia(id) => {
                self.revealed_media.insert(id);
            }
            // Leaving a row after entering the next one must not clear the next one.
            Message::Unhover(id) => {
                if self.hovered.as_ref() == Some(&id) {
                    self.hovered = None;
                    self.sync_motion();
                }
            }
            Message::Frame(now) => self.frame(now),
            Message::LiveTick => {
                let now = now_ms();
                self.live_ends.retain(|end| *end > now);
                self.calls.tick(now);
            }
            // The room view takes the stop before it reaches the tiles.
            Message::StopLiveLocation => {}
            Message::InlineOpened(id, result) => self.media.inline_opened(&id, result),
        }
        Task::none()
    }

    /// Sends the user's vote in a poll (`answers` is the new choice) and shows it until the poll
    /// shows it. Nothing is sent for a local echo, which the core cannot vote on, nor before the
    /// room of the timeline is known.
    pub fn vote(&mut self, poll: EventKey, answers: Vec<String>) {
        let EventKey::Remote(_) = &poll else {
            return;
        };
        let Some(room) = self.room.clone() else {
            return;
        };
        let request = RequestId::next();
        self.outbox.push(Command::Timeline(TimelineCmd::VotePoll {
            request,
            room,
            thread: self.thread.clone(),
            poll: poll.clone(),
            answers: answers.clone(),
        }));
        self.votes.insert(poll, poll::Pending { request, answers });
    }

    /// Names the custom emoji of the room's packs: a reaction whose emoji is not loaded shows its
    /// `:shortcode:`. Replaces the names of the room before.
    pub fn set_emoji_names(&mut self, packs: &[core_api::timeline::ImagePack]) {
        self.emoji.set_names(packs);
    }

    /// Sets whether the room's group call runs (`None` while unknown): a group call start shows
    /// as ended once it does not.
    pub fn set_group_call_live(&mut self, live: Option<bool>) {
        self.calls.set_group_live(live);
    }

    /// Updates the tiles after the timeline of `room` changed: the groups, the pictures and
    /// the rich text of the new rows, and the work they need. The room view calls it after each
    /// diff with the whole list.
    pub fn sync(&mut self, items: &[TimelineItem], room: &RoomId) -> Task<Message> {
        self.room = Some(room.clone());
        self.learn_names(items);
        self.regroup(items);
        self.prune_revealed(items);
        self.outbox.extend(self.media.sync(items));
        self.outbox.extend(self.media.sync_inline());
        self.outbox.extend(self.emoji.want(reaction_emoji(items)));
        self.outbox
            .extend(self.maps.sync(items.iter().filter_map(map::location_uri)));
        self.live_ends = live_ends(items, now_ms());
        self.calls.sync(items);
        self.mark_synced(items);
        self.rich.sync(items)
    }

    /// Like [`TileState::sync`] after rows were only added at the end of the list: `items[from..]`
    /// are the new rows, and the rows before them are those of the last sync. Only the new rows
    /// are read, so the cost does not grow with the room. Falls back to `sync` when the tiles
    /// were not synced with exactly the `from` rows before.
    pub fn sync_appended(
        &mut self,
        items: &[TimelineItem],
        room: &RoomId,
        from: usize,
    ) -> Task<Message> {
        let synced = from > 0
            && from <= items.len()
            && self.room.as_ref() == Some(room)
            && self
                .synced
                .as_ref()
                .is_some_and(|(len, last)| *len == from && *last == items[from - 1].id);
        if !synced {
            return self.sync(items, room);
        }
        let added = &items[from..];
        self.learn_names(added);
        self.regroup_appended(items, from);
        self.outbox.extend(self.media.append(added));
        self.outbox.extend(self.media.sync_inline());
        self.outbox.extend(self.emoji.want(reaction_emoji(added)));
        // The map tiles in use are those of all the rows: a new place needs the whole list.
        if added.iter().any(|item| map::location_uri(item).is_some()) {
            self.outbox
                .extend(self.maps.sync(items.iter().filter_map(map::location_uri)));
        }
        // The call lines depend on the whole list (a later answer or hangup closes an invite).
        if added.iter().any(|item| {
            matches!(&item.kind, TimelineItemKind::Event(event)
                if matches!(event.content, TimelineContent::Call { .. }))
        }) {
            self.calls.sync(items);
        }
        let now = now_ms();
        self.live_ends.retain(|end| *end > now);
        self.live_ends.extend(live_ends(added, now));
        self.mark_synced(items);
        self.rich.append(items, from)
    }

    /// Records the list the tiles were synced with.
    fn mark_synced(&mut self, items: &[TimelineItem]) {
        self.synced = items.last().map(|item| (items.len(), item.id.clone()));
    }

    /// Forgets the revealed pictures whose row is not in `items` any more.
    pub(super) fn prune_revealed(&mut self, items: &[TimelineItem]) {
        if self.revealed_media.is_empty() {
            return;
        }
        let ids: HashSet<&TimelineItemId> = items.iter().map(|item| &item.id).collect();
        self.revealed_media.retain(|id| ids.contains(id));
    }

    /// Applies a core event: the answers of the media fetches.
    pub fn on_event(&mut self, event: &Event) -> Task<Message> {
        match event {
            Event::Media(evt) => Task::batch([
                self.media.on_evt(evt),
                self.emoji.on_evt(evt).map(Message::Emoji),
                self.maps.on_evt(evt).map(Message::Map),
                self.previews.on_evt(evt).map(Message::Preview),
            ]),
            Event::Timeline(TimelineEvt::Quote { request, preview }) => {
                self.quotes.on_quote(request, preview);
                Task::none()
            }
            Event::Extras(ExtrasEvt::CodePreview {
                request, preview, ..
            }) => {
                self.previews.on_code_answer(request, preview.as_ref());
                Task::none()
            }
            Event::Error {
                request: Some(request),
                kind,
                ..
            } => {
                // A vote the core could not send is no longer shown as the user's choice.
                self.votes.retain(|_, vote| vote.request != *request);
                self.emoji.on_error(request);
                self.maps.on_error(request);
                self.quotes.on_error(request, kind);
                Task::batch([
                    self.media.on_error(request),
                    self.previews.on_error(request).map(Message::Preview),
                ])
            }
            _ => Task::none(),
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        let mut commands = std::mem::take(&mut self.outbox);
        commands.extend(self.previews.take_outbox());
        commands.extend(self.quotes.take_outbox());
        commands
    }

    /// Tells the tiles whether the quote cards are on (the MessageLinkPreviews mod). Kept by
    /// `clear`.
    pub fn set_quote_links(&mut self, on: bool) {
        self.quote_links = on;
        self.quotes.set_enabled(on);
    }

    /// Tells the tiles the room's answer on link previews: `allowed` is false when the room
    /// turns them off. Nothing is asked before this answer, nor while the previews are off.
    pub fn set_room_previews(&mut self, allowed: bool) {
        self.room_previews = Some(allowed);
        self.previews.set_enabled(self.previews_on());
        self.previews
            .set_code_enabled(self.previews_on() && self.code_previews);
    }

    /// Tells the tiles whether the room is encrypted: its previews follow the E2EE setting.
    pub fn set_encrypted(&mut self, encrypted: bool) {
        self.encrypted = encrypted;
        self.quotes.set_into_encrypted(encrypted);
        self.previews.set_enabled(self.previews_on());
        self.previews
            .set_code_enabled(self.previews_on() && self.code_previews);
    }

    /// Clears the preview caches and in-flight preview requests (account switch).
    pub fn reset_account(&mut self) {
        self.previews.clear_account();
    }

    /// Tells the tiles whether the CodeLinkPreviews feature is on.
    pub fn set_code_previews(&mut self, on: bool) {
        self.code_previews = on;
        self.previews
            .set_code_enabled(self.previews_on() && self.code_previews);
    }

    /// Tells the tiles the members of the open room: the names of who removed a message, and
    /// their avatars for read receipts and membership runs.
    pub fn set_member_names(&mut self, members: &[Member]) {
        for member in members {
            if let Some(name) = member.display_name.as_ref() {
                self.member_names
                    .insert(member.id.as_str().to_owned(), name.clone());
            }
            if let Some(avatar) = member.avatar.as_ref() {
                self.member_avatars
                    .insert(member.id.as_str().to_owned(), avatar.clone());
            }
        }
    }

    /// Learns the display names the rows carry (a sender's, a membership target's), for the users
    /// the member list does not hold any more (who left or was removed) and for a closed member
    /// panel. A name already known is kept: the member list is the newer source.
    fn learn_names(&mut self, items: &[TimelineItem]) {
        for item in items {
            let TimelineItemKind::Event(event) = &item.kind else {
                continue;
            };
            let mut learn = |user: &core_api::UserId, name: Option<&String>| {
                if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
                    self.member_names
                        .entry(user.as_str().to_owned())
                        .or_insert_with(|| name.clone());
                }
            };
            learn(&event.sender, event.sender_name.as_ref());
            if let TimelineContent::Membership(change) = &event.content {
                learn(&change.user, change.user_name.as_ref());
            }
        }
    }

    /// Records a crypto event for the verification request cards.
    pub fn on_crypto(&mut self, evt: &CryptoEvt) {
        self.requests.on_crypto(evt);
    }

    /// Whether link previews are drawn: on in the account settings, allowed by the room (the
    /// answer is known), and in an unencrypted room or with the E2EE setting on.
    pub(super) fn previews_on(&self) -> bool {
        self.prefs.url_previews
            && self.room_previews == Some(true)
            && (!self.encrypted || self.prefs.url_previews_e2ee)
    }

    /// Forgets everything of the previous room (the room view switched rooms). The thread view
    /// flag and the display settings are kept, and the link previews already fetched.
    pub fn clear(&mut self) {
        let thread_view = self.thread_view;
        let thread = self.thread.clone();
        let prefs = self.prefs;
        let blur = self.blur;
        let quote_links = self.quote_links;
        let code_previews = self.code_previews;
        let playback_speed = self.playback_speed;
        // The inline players are stopped before the pictures are dropped with the rest.
        self.media.stop_inline();
        let mut previews = std::mem::take(&mut self.previews);
        previews.clear_room();
        let mut quotes = std::mem::take(&mut self.quotes);
        quotes.clear_room();
        let mut maps = std::mem::take(&mut self.maps);
        maps.clear_room();
        *self = Self {
            thread_view,
            thread,
            prefs,
            blur,
            quote_links,
            code_previews,
            playback_speed,
            previews,
            quotes,
            maps,
            ..Self::default()
        };
    }

    /// Tells the tiles the playback speed chip of the voice and audio tiles: `None` hides it
    /// (the PlaybackSpeed feature is off). Kept by `clear`.
    pub fn set_playback_speed(&mut self, speed: Option<f32>) {
        self.playback_speed = speed;
    }

    /// Tells the tiles whether the pictures and videos are blurred until clicked. Kept by `clear`.
    pub fn set_blur(&mut self, on: bool) {
        if on && !self.blur {
            // Turning the blur on hides the pictures again, even those clicked before.
            self.revealed_media.clear();
        }
        self.blur = on;
    }

    /// Whether the picture or the video of this row is drawn blurred: the tiles blur them, and
    /// the user did not click it. Stickers and the other events are never blurred.
    pub(super) fn is_blurred(&self, item: &TimelineItem, event: &EventItem) -> bool {
        self.blur && !self.revealed_media.contains(&item.id) && is_blur_target(event)
    }

    /// Tells the tiles whether they draw the thread view, where rows get no thread summary link.
    pub fn set_thread_view(&mut self, on: bool) {
        self.thread_view = on;
    }

    /// Tells the tiles the thread root the votes are sent in (`None` for the main timeline).
    /// Kept by `clear`.
    pub fn set_thread(&mut self, root: Option<EventId>) {
        self.thread = root;
    }

    /// Closes the jump menu of the day separators. The room view calls it when a choice is run.
    pub fn close_day_menu(&mut self) {
        self.day_menu = None;
    }

    /// The timestamp of the day separator whose jump menu is open, for the tests of the screens
    /// that hold the tiles.
    #[cfg(test)]
    pub fn day_menu(&self) -> Option<u64> {
        self.day_menu
    }

    /// Sets the account display settings and recomputes the hidden rows, the groups and the
    /// runs of `items` (the whole timeline) with them.
    pub fn set_prefs(&mut self, prefs: DisplayPrefs, items: &[TimelineItem]) {
        self.prefs = prefs;
        self.media.set_autoplay(prefs.autoplay_gifs);
        self.media.set_autoplay_video(prefs.autoplay_video);
        self.outbox.extend(self.media.sync_inline());
        self.sync_motion();
        self.regroup(items);
    }

    /// Tells the pictures which messages are on screen (`items[range]`). The animated ones play
    /// there when autoplay is on. The room and the thread call it after each change of the list
    /// and each scroll. A blurred picture or video does not count: it is not drawn, so it does not
    /// play (an inline video would be fetched and decoded for nothing).
    pub fn set_on_screen(&mut self, items: &[TimelineItem], range: Range<usize>) {
        let (mut on_screen, mut blurred) = (HashSet::new(), HashSet::new());
        for item in items.get(range).unwrap_or_default() {
            match &item.kind {
                TimelineItemKind::Event(event) if self.is_blurred(item, event) => {
                    blurred.insert(item.id.clone());
                }
                _ => {
                    on_screen.insert(item.id.clone());
                }
            }
        }
        self.media.set_blurred_in_view(blurred);
        self.media.set_on_screen(on_screen);
        self.outbox.extend(self.media.reload());
        self.outbox.extend(self.media.sync_inline());
        self.sync_motion();
    }

    /// The frame clock of the animated pictures: runs while one moves, `Subscription::none()`
    /// otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        let motion = if self.media.wants_ticks() {
            iced::time::every(MOTION_TICK).map(Message::Frame)
        } else {
            Subscription::none()
        };
        // A live location that runs ends by the clock, not by an event: the tiles are drawn again.
        let live = if self.live_ends.is_empty() && !self.calls.waiting() {
            Subscription::none()
        } else {
            iced::time::every(LIVE_TICK).map(|_| Message::LiveTick)
        };
        Subscription::batch([motion, live])
    }

    /// Brings the motion of the pictures in line with the pointer and the screen (see
    /// [`Media::set_motion`]). The clock stops when no picture moves.
    pub(super) fn sync_motion(&mut self) {
        let commands = self.media.set_motion(self.hovered.as_ref());
        self.outbox.extend(commands);
        if !self.media.wants_ticks() {
            self.motion_clock = None;
        }
    }

    /// Decodes the picture of message `id` now, for the gallery (which has no runtime).
    #[doc(hidden)]
    pub fn load_picture_now(&mut self, id: &TimelineItemId, bytes: &[u8]) {
        self.media.load_now(id, bytes);
    }

    /// Moves the animated pictures on by the time since the last frame of the clock.
    pub(super) fn frame(&mut self, now: Instant) {
        let elapsed = self
            .motion_clock
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        self.motion_clock = Some(now);
        self.media.tick(elapsed);
        if !self.media.wants_ticks() {
            self.motion_clock = None;
        }
    }

    /// Recomputes the groups of consecutive membership / profile events and the runs of
    /// messages from the whole list, without the rows the display settings hide. The room view
    /// calls it after each diff. A group stays expanded when any of its rows was in an expanded
    /// group before; the expanded set is rebuilt from the groups found.
    pub fn regroup(&mut self, items: &[TimelineItem]) {
        let hidden: HashSet<TimelineItemId> = items
            .iter()
            .filter(|item| hidden_by(item, &self.prefs))
            .map(|item| item.id.clone())
            .collect();
        let shown = || items.iter().filter(|item| !hidden.contains(&item.id));
        let groups = summary::Groups::new(shown());
        let previous = std::mem::take(&mut self.expanded);
        for run in groups.runs() {
            if run.ids.iter().any(|id| previous.contains(id)) {
                self.expanded.extend(run.ids.iter().cloned());
            }
        }
        self.groups = groups;
        self.continuations = message::continuations(shown());
        self.hidden = hidden;
        self.previews.sync(items, self.previews_on());
        self.quotes.sync(items, self.quote_links);
        self.forget_ended(items);
    }

    /// The part of [`TileState::regroup`] for rows added at the end (`items[from..]`): the groups,
    /// the runs, the links and the quotes of the new rows only.
    fn regroup_appended(&mut self, items: &[TimelineItem], from: usize) {
        let added = &items[from..];
        for item in added {
            if hidden_by(item, &self.prefs) {
                self.hidden.insert(item.id.clone());
            }
        }
        let hidden = &self.hidden;
        let shown_added = || added.iter().filter(|item| !hidden.contains(&item.id));
        let before = items[..from]
            .iter()
            .rev()
            .find(|item| !hidden.contains(&item.id));
        self.groups.extend(shown_added());
        if let Some(run) = self.groups.runs().last()
            && run.ids.iter().any(|id| self.expanded.contains(id))
        {
            self.expanded.extend(run.ids.iter().cloned());
        }
        message::extend_continuations(&mut self.continuations, before, shown_added());
        self.previews.append(items, from, self.previews_on());
        self.quotes.append(items, from, self.quote_links);
        self.forget_ended(items);
    }

    /// Drops the uploads and votes that ended, from the rows of `items`.
    fn forget_ended(&mut self, items: &[TimelineItem]) {
        self.waiting = waiting_behind_failed(items);
        // An upload ends with its local echo: its progress is kept while the echo is sending.
        if !self.uploads.is_empty() {
            let sending: HashSet<&EventKey> = items
                .iter()
                .filter_map(|item| match &item.kind {
                    TimelineItemKind::Event(event)
                        if event.send_state == Some(SendState::Sending) =>
                    {
                        Some(&event.key)
                    }
                    _ => None,
                })
                .collect();
            self.uploads.retain(|key, _| sending.contains(key));
        }
        if self.votes.is_empty() {
            return;
        }
        // A vote ends once its poll shows the choice sent (as a set, in any order), or when the
        // poll is gone or has ended. A vote sent after an earlier one is kept while that earlier
        // echo shows another choice.
        self.votes.retain(|key, vote| {
            items.iter().any(|item| match &item.kind {
                TimelineItemKind::Event(event) if &event.key == key => matches!(
                    &event.content,
                    TimelineContent::Poll(poll)
                        if !poll.ended && !poll::same_choice(&poll.own_votes, &vote.answers)
                ),
                _ => false,
            })
        });
    }

    /// Records the upload progress of the attachment whose local echo is `key`: `sent` of
    /// `total` bytes uploaded. `sent` is clamped to `total`.
    pub fn set_upload(&mut self, key: EventKey, sent: u64, total: u64) {
        self.uploads.insert(key, (sent.min(total), total));
    }

    /// The upload percent of the local echo `key`, if it is uploading. See [`percent`].
    pub fn upload(&self, key: &EventKey) -> Option<u32> {
        self.uploads
            .get(key)
            .map(|&(sent, total)| percent(sent, total))
    }

    /// Tells the tiles which voice message plays and its progress (`None` when nothing plays).
    /// Only the tile of that message shows the progress. The app sends it as the playback moves,
    /// and it is reset by `clear`.
    pub fn set_voice(&mut self, voice: Option<(EventKey, VoiceProgress)>) {
        self.voice = voice;
    }

    /// Sets the tile server of the map pictures of the location messages, from config.json. Set
    /// once when the app starts: `None` draws the locations without a picture.
    pub fn set_map_tiles(&mut self, tiles: Option<crate::host::MapTiles>) {
        self.maps.set_config(tiles);
    }

    /// The progress of the voice message `key`, when it is the one that plays.
    pub(super) fn voice_progress(&self, key: &EventKey) -> Option<VoiceProgress> {
        self.voice
            .as_ref()
            .filter(|(playing, _)| playing == key)
            .map(|(_, progress)| *progress)
    }

    /// Whether the row is hidden: by the display settings, or a row of a collapsed group other
    /// than its first row.
    pub(super) fn is_hidden(&self, item: &TimelineItem) -> bool {
        if self.hidden.contains(&item.id) {
            return true;
        }
        match self.groups.group_of(&item.id) {
            Some(run) => run.first != item.id && !self.expanded.contains(&run.first),
            None => false,
        }
    }
}

/// The keys of the own echoes that are sending behind an own echo that failed, in list order. The
/// send queue keeps the order of a room: a failed message holds back every later one until it is
/// retried or cancelled.
fn waiting_behind_failed(items: &[TimelineItem]) -> HashSet<EventKey> {
    let mut failed = false;
    let mut waiting = HashSet::new();
    for item in items {
        let TimelineItemKind::Event(event) = &item.kind else {
            continue;
        };
        if !event.is_own {
            continue;
        }
        match event.send_state {
            Some(SendState::Failed { .. }) => failed = true,
            Some(SendState::Sending) if failed => {
                waiting.insert(event.key.clone());
            }
            _ => {}
        }
    }
    waiting
}

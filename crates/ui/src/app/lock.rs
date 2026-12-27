//! The app lock (17.12): when the window is covered, and what waits for the unlock.
//!
//! The lock is of the whole app, above the accounts and the screens. Covered, the view is the lock
//! screen alone (see [`crate::widgets::cover`]), the shortcuts and the other input subscriptions of
//! the shell are off, and what the desktop asks to open waits. The data goes on: the core events,
//! the list streams, the sends and the calls are handled as usual, so nothing is loaded again at
//! the unlock, and the drafts, the dialogs and the scroll positions are as they were left.
//!
//! At start, no session is restored before the lock is read ([`Phase::Starting`]): there is then
//! nothing to show, so no frame of a conversation can come before the lock screen.

use std::collections::BTreeSet;

use core_api::app_lock::{AppLock, LockError, LockLoad, LockPolicy, Passcode};

use super::*;
use crate::screens::app_lock::{self as screen, ActiveCall, Cover, Intent};
use crate::screens::user_settings::app_lock::{Info, Request};
use crate::widgets::cover::{Activity, Watch};

/// How often the app looks whether it must lock.
const LOCK_TICK: Duration = Duration::from_secs(5);

/// How long the forgotten passcode waits for the cores to sign out on their servers (each gives up
/// after 10 s) before the app restarts anyway: the local data is erased at the restart.
const ERASE_DEADLINE: Duration = Duration::from_secs(15);

/// How long the lock screen gets to be drawn before the window hides.
const HIDE_AFTER: Duration = Duration::from_millis(100);

/// How long before the lock is recorded again, when it could not be.
const MARK_AGAIN: Duration = Duration::from_secs(10);

/// The most links and notification clicks kept for the unlock.
const MAX_WAITING: usize = 8;

/// Where the lock is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    /// No passcode is set, or the host has no lock.
    #[default]
    Off,
    /// The lock is being read, before any session is restored.
    Starting,
    /// The keyring could not be read at start, and nothing says that a passcode is set. The
    /// sessions are in the same keyring, so nothing shows. If one opens after all, the lock is read
    /// again first.
    Unknown,
    /// A passcode is set, and the app is open.
    Open,
    /// The window is covered.
    Covered(Cover),
}

/// What the app keeps of its lock.
#[derive(Default)]
pub(super) struct Lock {
    phase: Phase,
    /// The settings of the lock, when a passcode is set.
    policy: Option<LockPolicy>,
    /// The lock screen.
    screen: screen::State,
    /// The last input.
    activity: Activity,
    /// Whether the window is minimised, as the OS last said (Wayland never does).
    minimised: bool,
    /// The links and the notification clicks that wait for the unlock.
    waiting: Vec<HostEvent>,
    /// Whether the lock was read (or there is none), and the sessions may be restored.
    read: bool,
    /// The user asked to lock before the lock was read.
    asked: bool,
    /// The lock ended a voice recording, and the user is not told yet.
    ended_recording: bool,
    /// What that recording holds is not known yet.
    ending_recording: bool,
    /// The accounts whose sign-out is awaited before the restart (the forgotten passcode).
    erasing: BTreeSet<AccountKey>,
}

/// A message of the lock.
#[derive(Debug, Clone)]
pub enum LockMessage {
    /// The host read the lock.
    Loaded(LockLoad),
    /// The host checked the passcode of the lock screen.
    Unlocked(Result<(), LockError>),
    /// A message of the lock screen.
    Screen(screen::Message),
    /// The shortcut: locks the app if a passcode is set.
    Now,
    /// Time passed, or input came after too long: locks the app if it must.
    Check,
    /// Whether the window is minimised, when the OS tells.
    Minimised(Option<bool>),
    /// The host did what the settings asked: the settings of the lock are now these.
    Changed(Result<Option<LockPolicy>, LockError>),
    /// The erase of every account is asked for, or could not be.
    EraseAsked(Result<(), String>),
    /// The sign-outs took too long: the app restarts anyway.
    EraseDeadline,
    /// The lock screen was drawn since the window asked to hide: it hides now.
    Hide,
    /// Whether the lock was recorded for the next start.
    Marked(bool),
    /// Records the lock again.
    Mark,
    /// The voice recording the lock ended.
    Recorded {
        /// The room it was recorded for.
        room: RoomId,
        /// The recording generation it belongs to.
        generation: u64,
        /// What was recorded, or why it is lost.
        result: Result<RecordedVoice, String>,
    },
}

/// The answer of a job on the store of the lock; `failed` when it panicked or was dropped, so that
/// the app never waits for it for ever.
pub(super) async fn lock_answer<T>(
    job: tokio::task::JoinHandle<T>,
    answer: impl FnOnce(T) -> LockMessage,
    failed: LockMessage,
) -> LockMessage {
    match job.await {
        Ok(done) => answer(done),
        Err(err) => {
            tracing::error!(%err, "a job of the app lock did not finish");
            failed
        }
    }
}

impl Lock {
    /// The lock at start: read first when the host has one.
    pub(super) fn new(host: &Host) -> Self {
        Self {
            phase: if host.app_lock.is_some() {
                Phase::Starting
            } else {
                Phase::Off
            },
            read: host.app_lock.is_none(),
            ..Self::default()
        }
    }

    /// Why the window is covered, if it is.
    pub(super) fn cover(&self) -> Option<Cover> {
        match self.phase {
            Phase::Covered(cover) => Some(cover),
            _ => None,
        }
    }

    /// Whether the window is covered.
    pub(super) fn covers(&self) -> bool {
        self.cover().is_some()
    }

    /// Moves the last input back by `by`.
    #[cfg(test)]
    pub(super) fn age(&self, by: Duration) {
        self.activity.age(by);
    }

    /// Whether every account is being erased.
    pub(super) fn erases(&self) -> bool {
        self.phase == Phase::Covered(Cover::Erasing)
    }

    /// Whether a session may be restored: not before the lock is known.
    pub(super) fn lets_restore(&self) -> bool {
        self.read && !self.erases()
    }

    /// Whether the desktop notifications say nothing of who writes and what. They do not while it
    /// is not known what the user chose.
    pub(super) fn hides_notifications(&self) -> bool {
        match self.phase {
            Phase::Off | Phase::Open => false,
            Phase::Starting | Phase::Unknown => true,
            Phase::Covered(_) => self.policy.is_none_or(|policy| policy.hide_notifications),
        }
    }
}

impl App {
    /// Reads the lock: the first thing the app does at start.
    pub(super) fn load_lock(&self) -> Task<Message> {
        // A lock that cannot be read is closed, and can be read again from its screen.
        self.on_lock(
            |lock| lock.load(),
            LockMessage::Loaded,
            LockMessage::Loaded(LockLoad::Unreadable { known: true }),
        )
    }

    /// Records that the app is locked.
    fn mark_locked(&self) -> Task<Message> {
        self.on_lock(
            |lock| lock.mark_locked().is_ok(),
            LockMessage::Marked,
            LockMessage::Marked(false),
        )
    }

    /// Runs `work` on the store of the lock, off the UI thread. `failed` answers a job that does
    /// not finish.
    fn on_lock<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn AppLock) -> T + Send + 'static,
        answer: impl FnOnce(T) -> LockMessage + Send + 'static,
        failed: LockMessage,
    ) -> Task<Message> {
        let Some(lock) = self.host.app_lock.clone() else {
            return Task::none();
        };
        let job = tokio::task::spawn_blocking(move || work(lock.as_ref()));
        Task::perform(lock_answer(job, answer, failed), Message::Lock)
    }

    /// Handles a message of the lock.
    pub(super) fn lock_message(&mut self, message: LockMessage) -> Task<Message> {
        match message {
            LockMessage::Loaded(load) => self.lock_loaded(load),
            // Only the lock screen that asked opens: not the erase, for one.
            LockMessage::Unlocked(Ok(())) if self.lock.phase == Phase::Covered(Cover::Locked) => {
                self.unlocked()
            }
            LockMessage::Unlocked(Ok(())) => Task::none(),
            // The erase of an earlier start is finished first, on the screen that says so.
            LockMessage::Unlocked(Err(LockError::Erasing)) if !self.lock.erases() => {
                self.sign_out_everywhere()
            }
            LockMessage::Unlocked(Err(err)) => {
                self.lock.screen.refused(err);
                self.focus_lock()
            }
            LockMessage::Screen(message) => {
                let task = self.lock.screen.update(message).map(lock_screen_message);
                match self.lock.screen.take_intent() {
                    Some(intent) => Task::batch([task, self.lock_intent(intent)]),
                    None => task,
                }
            }
            LockMessage::Now => self.lock_now(),
            LockMessage::Check => {
                if self.must_lock() {
                    return self.lock_now();
                }
                if self.lock.policy.is_some_and(|policy| policy.on_minimise) {
                    return ask_minimised();
                }
                Task::none()
            }
            LockMessage::Minimised(minimised) => {
                self.lock.minimised = minimised.unwrap_or(false);
                if self.must_lock() {
                    self.lock_now()
                } else {
                    Task::none()
                }
            }
            LockMessage::Changed(result) => {
                if let Ok(policy) = &result {
                    self.lock.policy = *policy;
                    self.lock.activity.touch();
                    // The app may have been locked while the host worked.
                    if !self.lock.covers() {
                        self.lock.phase = match policy {
                            Some(_) => Phase::Open,
                            None => Phase::Off,
                        };
                    }
                }
                self.sync_lock_settings();
                let removed = matches!(result, Ok(None));
                self.user_settings.app_lock_answer(result.map(|_| ()));
                // Locked while the passcode was being removed: nothing could open that lock any
                // more. The right passcode was given to remove it.
                if removed && self.lock.phase == Phase::Covered(Cover::Locked) {
                    return self.unlocked();
                }
                Task::none()
            }
            LockMessage::EraseAsked(Ok(())) => self.sign_out_everywhere(),
            LockMessage::EraseAsked(Err(err)) => {
                tracing::warn!(%err, "the erase of the accounts cannot start");
                self.lock.screen.erase_failed();
                Task::none()
            }
            LockMessage::EraseDeadline => self.finish_erase(),
            // Not when it was shown again meanwhile.
            LockMessage::Hide if self.window_visible => Task::none(),
            LockMessage::Hide => hide_now(),
            LockMessage::Marked(false) if self.lock.cover() == Some(Cover::Locked) => {
                Task::perform(tokio::time::sleep(MARK_AGAIN), |()| {
                    Message::Lock(LockMessage::Mark)
                })
            }
            LockMessage::Mark if self.lock.cover() == Some(Cover::Locked) => self.mark_locked(),
            LockMessage::Marked(_) | LockMessage::Mark => Task::none(),
            LockMessage::Recorded {
                room,
                generation,
                result,
            } => {
                self.show_held_recording(room, generation, result);
                self.lock.ending_recording = false;
                self.tell_ended_recording();
                Task::none()
            }
        }
    }

    /// Acts on what the lock screen asks.
    fn lock_intent(&mut self, intent: Intent) -> Task<Message> {
        match intent {
            Intent::Unlock(passcode) => self.on_lock(
                move |lock| lock.unlock(&passcode),
                LockMessage::Unlocked,
                LockMessage::Unlocked(Err(LockError::Keyring)),
            ),
            Intent::Reload => {
                self.lock.phase = Phase::Covered(Cover::Checking);
                self.load_lock()
            }
            Intent::Erase => {
                let erase = self.host.erase_accounts.clone();
                let job = tokio::task::spawn_blocking(move || erase());
                Task::perform(
                    async move { job.await.unwrap_or_else(|err| Err(err.to_string())) },
                    |result| Message::Lock(LockMessage::EraseAsked(result)),
                )
            }
            Intent::Silence => {
                self.silence_rings();
                Task::none()
            }
            Intent::MuteMic => {
                // The lock screen never turns the microphone on: only a call whose microphone
                // is on can be muted from here.
                let muted = self
                    .lock_call()
                    .is_some_and(|(_, screen)| screen.mic_muted());
                if muted {
                    Task::none()
                } else {
                    self.lock_call_message(CallMessage::ToggleMic)
                }
            }
            Intent::HangUp => self.lock_call_message(CallMessage::Leave),
        }
    }

    /// The call the lock screen controls: one whose microphone is on first, then any call this
    /// device is in, then one it is joining; each in room order.
    fn lock_call(&self) -> Option<(&RoomId, &CallScreen)> {
        let screens = &self.call_screens;
        let find =
            |wanted: fn(&CallScreen) -> bool| screens.iter().find(|(_, screen)| wanted(screen));
        find(|screen| screen.in_call() && !screen.mic_muted())
            .or_else(|| find(CallScreen::in_call))
            .or_else(|| find(CallScreen::connecting))
    }

    /// Sends a message of the active call's screen to the core, from the lock screen.
    fn lock_call_message(&mut self, message: CallMessage) -> Task<Message> {
        let Some(room) = self.lock_call().map(|(room, _)| room.clone()) else {
            return Task::none();
        };
        self.call_view_message(room, message)
    }

    /// The lock was read. The sessions are restored once it is known, whether it is closed or not.
    fn lock_loaded(&mut self, load: LockLoad) -> Task<Message> {
        // A second answer (Try again pressed twice) changes nothing: least of all an erase.
        if matches!(
            self.lock.phase,
            Phase::Open | Phase::Covered(Cover::Locked | Cover::Damaged | Cover::Erasing)
        ) {
            return Task::none();
        }
        // A start that was waiting for the lock: the session is restored now.
        let restore = !self.lock.read && !matches!(load, LockLoad::Unreadable { known: true });
        let was_covered = self.lock.covers();
        self.lock.policy = match &load {
            LockLoad::Set { policy, .. } => Some(*policy),
            _ => None,
        };
        let phase = match load {
            LockLoad::Off => Phase::Off,
            LockLoad::Set { locked, wait, .. } => {
                self.lock.screen.set_wait(wait);
                // Read again under a cover: it only opens with the passcode.
                if locked || was_covered {
                    Phase::Covered(Cover::Locked)
                } else {
                    Phase::Open
                }
            }
            LockLoad::Damaged => Phase::Covered(Cover::Damaged),
            // Nothing says that there is a lock, and no session is open: the app starts as usual.
            LockLoad::Unreadable { known: false } if !was_covered => Phase::Unknown,
            LockLoad::Unreadable { .. } => Phase::Covered(Cover::Keyring),
        };
        self.lock.activity.touch();
        self.lock.phase = phase;
        self.sync_lock_settings();
        if restore {
            self.lock.read = true;
            self.auth.init();
        }
        if std::mem::take(&mut self.lock.asked) && self.lock.phase == Phase::Open {
            return self.lock_now();
        }
        if self.lock.covers() {
            self.cover_window()
        } else {
            self.uncover_window()
        }
    }

    /// Covers the window if a passcode is set and it is not covered yet. Asked before the lock is
    /// read, it is done then.
    pub(super) fn lock_now(&mut self) -> Task<Message> {
        self.lock.asked |= self.lock.phase == Phase::Starting;
        if self.lock.phase != Phase::Open {
            return Task::none();
        }
        tracing::info!("the app is locked");
        // Before anything else, and not in the background: whatever ends the app from here on, the
        // next start is locked.
        if let Some(lock) = &self.host.app_lock {
            lock.note_locked();
        }
        self.lock.phase = Phase::Covered(Cover::Locked);
        // The microphone does not stay open behind the lock, and nothing is read out loud. What
        // was recorded is there after the unlock.
        let recorded = self.hold_recording();
        self.lock.ended_recording |= recorded.is_some();
        self.lock.ending_recording |= recorded.is_some();
        self.stop_sounds();
        if let Some(video) = &mut self.video {
            video.pause();
        }
        // A call goes on with its sound only: `sync_call_screens` tells the call screens, which turn
        // the camera and the screen share off.
        Task::batch([
            self.mark_locked(),
            recorded.unwrap_or_else(Task::none),
            self.cover_window(),
        ])
    }

    /// Puts the cursor in the passcode field, when the window is covered.
    pub(super) fn focus_lock(&self) -> Task<Message> {
        if self.lock.covers() {
            screen::focus_field().map(lock_screen_message)
        } else {
            Task::none()
        }
    }

    /// What every cover does, once the phase is set.
    fn cover_window(&mut self) -> Task<Message> {
        self.lock.screen.reset();
        self.hold_read_markers(true);
        self.focus_lock()
    }

    /// The passcode was right: the window shows the app again, then opens what waited.
    fn unlocked(&mut self) -> Task<Message> {
        tracing::info!("the app is unlocked");
        self.lock.phase = if self.lock.policy.is_some() {
            Phase::Open
        } else {
            Phase::Off
        };
        self.lock.minimised = false;
        self.lock.activity.touch();
        self.uncover_window()
    }

    fn uncover_window(&mut self) -> Task<Message> {
        self.lock.screen.reset();
        self.lock.screen.set_wait(Duration::ZERO);
        self.hold_read_markers(false);
        let waiting = std::mem::take(&mut self.lock.waiting);
        let opened = Task::batch(waiting.into_iter().map(|event| self.host_event(event)));
        self.tell_ended_recording();
        opened
    }

    /// Tells the user, once the app is open, what became of the voice recording the lock ended.
    fn tell_ended_recording(&mut self) {
        if !self.lock.ended_recording || self.lock.ending_recording || self.lock.covers() {
            return;
        }
        self.lock.ended_recording = false;
        // One started since is not that one.
        if self.recording.as_ref().is_some_and(|held| !held.live) {
            self.info_toast(t!("w11-lock-recording-kept"));
        } else {
            self.error_toast(t!("w11-lock-recording-lost"));
        }
    }

    /// Nothing is read while the window is covered: the open room and thread keep their messages
    /// unread, and send no read receipt. The unlock marks what is then in view.
    fn hold_read_markers(&mut self, held: bool) {
        self.room.hold_read_marker(held);
        self.thread.hold_read_marker(held);
    }

    /// Whether the app must lock by itself now. Never during a call or a voice recording.
    fn must_lock(&self) -> bool {
        let (Phase::Open, Some(policy)) = (self.lock.phase, self.lock.policy) else {
            return false;
        };
        if self.keeps_open() {
            return false;
        }
        policy
            .idle()
            .is_some_and(|limit| self.lock.activity.idle() >= limit)
            || (policy.on_hide && !self.window_visible)
            || (policy.on_minimise && self.lock.minimised)
    }

    /// Whether a call or a recording keeps the app from locking by itself.
    fn keeps_open(&self) -> bool {
        self.records()
            || self.recording_pending
            || self.call_screens.values().any(CallScreen::holds_call)
    }

    /// Hides the window, and locks the app if it must then. The lock screen is drawn first: some
    /// desktops show the last frame again when the window comes back.
    pub(super) fn hide_and_lock(&mut self) -> Task<Message> {
        if !self.must_lock() {
            return hide_now();
        }
        let hide = Task::perform(tokio::time::sleep(HIDE_AFTER), |()| {
            Message::Lock(LockMessage::Hide)
        });
        Task::batch([self.lock_now(), hide])
    }

    /// The window lost the focus or changed size: it may be minimised.
    pub(super) fn watch_minimised(&self) -> Task<Message> {
        if self.lock.phase == Phase::Open
            && self.lock.policy.is_some_and(|policy| policy.on_minimise)
        {
            ask_minimised()
        } else {
            Task::none()
        }
    }

    /// Keeps an event of the desktop for the unlock, when the window is covered and the event
    /// would open something. Gives back the ones to handle now.
    pub(super) fn wait_for_unlock(&mut self, event: HostEvent) -> Option<HostEvent> {
        let opens = matches!(event, HostEvent::DeepLinks(_) | HostEvent::OpenRoom { .. });
        // Before the lock is read, it is not known yet whether they must wait.
        if !opens || !(self.lock.covers() || self.lock.phase == Phase::Starting) {
            return Some(event);
        }
        if self.lock.waiting.len() == MAX_WAITING {
            self.lock.waiting.remove(0);
        }
        self.lock.waiting.push(event);
        None
    }

    /// The tray item: locks the app, or shows where a passcode is set.
    pub(super) fn lock_from_tray(&mut self) -> Task<Message> {
        if self.lock.phase != Phase::Off || self.screen != Screen::Shell {
            return self.lock_now();
        }
        let settings = self.route(Message::Shell(screens::shell::Message::OpenSettingsAt(
            screens::user_settings::Section::Security,
        )));
        Task::batch([self.show_window(), settings])
    }

    /// Does what the settings ask of the lock.
    pub(super) fn lock_request(&mut self, request: Request) -> Task<Message> {
        match request {
            Request::Set { current, new } => self.on_lock(
                move |lock| lock.set(&current, &new).map(Some),
                LockMessage::Changed,
                LockMessage::Changed(Err(LockError::Keyring)),
            ),
            Request::Clear { current } => self.clear_lock(current),
            Request::Policy(policy) => self.on_lock(
                move |lock| lock.set_policy(policy).map(|()| Some(policy)),
                LockMessage::Changed,
                LockMessage::Changed(Err(LockError::Keyring)),
            ),
            Request::LockNow => self.lock_now(),
        }
    }

    fn clear_lock(&self, current: Passcode) -> Task<Message> {
        self.on_lock(
            move |lock| lock.clear(&current).map(|()| None),
            LockMessage::Changed,
            LockMessage::Changed(Err(LockError::Keyring)),
        )
    }

    /// Gives the settings what they show of the lock.
    pub(super) fn sync_lock_settings(&mut self) {
        self.user_settings.set_app_lock(Info {
            supported: self.host.app_lock.is_some(),
            policy: self.lock.policy,
            tray: self.host.tray_supported,
        });
    }

    /// Looks at an event of a core before it is handled: `true` when the lock takes it.
    pub(super) fn lock_event(&mut self, key: AccountKey, event: &Event) -> (bool, Task<Message>) {
        if self.lock.erases() {
            // The accounts are going away: nothing of them is shown or switched to any more.
            let done = matches!(event, Event::Session(SessionEvt::LoggedOut { .. }));
            return (true, if done { self.erased(key) } else { Task::none() });
        }
        if self.lock.phase == Phase::Unknown
            && matches!(
                event,
                Event::Session(
                    SessionEvt::Restored { .. }
                        | SessionEvt::LoggedIn { .. }
                        | SessionEvt::SoftLogout { .. }
                )
            )
        {
            // The keyring works after all: the lock is read before the session shows.
            self.lock.phase = Phase::Covered(Cover::Checking);
            let covered = self.cover_window();
            return (false, Task::batch([covered, self.load_lock()]));
        }
        (false, Task::none())
    }

    /// The erase is asked for, whatever comes next: every account signs out on its server, as far
    /// as it answers, then the app restarts and erases what is left.
    fn sign_out_everywhere(&mut self) -> Task<Message> {
        self.lock.phase = Phase::Covered(Cover::Erasing);
        self.lock.erasing = self
            .accounts
            .slots
            .iter()
            .filter(|(_, slot)| slot.core.is_some() && !slot.core_stopped)
            .map(|(key, _)| *key)
            .collect();
        for key in self.lock.erasing.clone() {
            let request = RequestId::next();
            if !self.send_to(key, Command::Session(SessionCmd::Logout { request })) {
                self.lock.erasing.remove(&key);
            }
        }
        if self.lock.erasing.is_empty() {
            return self.finish_erase();
        }
        Task::perform(tokio::time::sleep(ERASE_DEADLINE), |()| {
            Message::Lock(LockMessage::EraseDeadline)
        })
    }

    /// Account `key` is signed out, or its core stopped, during the erase.
    pub(super) fn erased(&mut self, key: AccountKey) -> Task<Message> {
        if !self.lock.erases() || !self.lock.erasing.remove(&key) {
            return Task::none();
        }
        if self.lock.erasing.is_empty() {
            self.finish_erase()
        } else {
            Task::none()
        }
    }

    /// Restarts the app: the host erases every account before the next start opens one. The drafts
    /// are not saved.
    fn finish_erase(&mut self) -> Task<Message> {
        (self.host.restart)();
        iced::exit()
    }

    /// The subscriptions of the lock.
    pub(super) fn lock_subscription(&self) -> Subscription<Message> {
        match self.lock.phase {
            Phase::Covered(_) => self.lock.screen.subscription().map(lock_screen_message),
            Phase::Open => Subscription::batch([
                iced::event::listen_with(lock_shortcut),
                iced::time::every(LOCK_TICK).map(|_| Message::Lock(LockMessage::Check)),
            ]),
            Phase::Off | Phase::Starting | Phase::Unknown => Subscription::none(),
        }
    }

    /// The window: `content`, or the lock screen over it.
    pub(super) fn covered_view<'a>(
        &'a self,
        content: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let over = self.lock.cover().map(|cover| {
            let ringing = !self.incoming.is_empty() || self.legacy_ring.is_some();
            let call = self.lock_call().map(|(_, screen)| ActiveCall {
                mic_muted: screen.mic_muted(),
                connecting: !screen.in_call(),
            });
            self.lock
                .screen
                .view(cover, ringing, call, self.extras.theme_background())
                .map(lock_screen_message)
        });
        let watch = match self.lock.phase {
            Phase::Open => Some(Watch {
                activity: self.lock.activity.clone(),
                limit: self
                    .lock
                    .policy
                    .and_then(LockPolicy::idle)
                    .filter(|_| !self.keeps_open())
                    .unwrap_or(Duration::MAX),
                expired: Message::Lock(LockMessage::Check),
            }),
            _ => None,
        };
        crate::widgets::cover::cover(content, over, watch)
    }

    /// Records input that the window did not see (an open menu takes it first).
    pub(super) fn note_activity(&mut self) {
        if !self.must_lock() {
            self.lock.activity.touch();
        }
    }
}

/// Wraps a message of the lock screen.
fn lock_screen_message(message: screen::Message) -> Message {
    Message::Lock(LockMessage::Screen(message))
}

/// Hides the main window.
fn hide_now() -> Task<Message> {
    window::latest().and_then(|id| window::set_mode(id, window::Mode::Hidden))
}

/// Asks the OS whether the window is minimised.
fn ask_minimised() -> Task<Message> {
    window::latest()
        .and_then(window::is_minimized)
        .map(|minimised| Message::Lock(LockMessage::Minimised(minimised)))
}

/// The lock shortcut. It works over a dialog and from a text field.
fn lock_shortcut(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
            if keymap::action_for(&key, modifiers) == Some(Action::LockApp) =>
        {
            Some(Message::Lock(LockMessage::Now))
        }
        _ => None,
    }
}

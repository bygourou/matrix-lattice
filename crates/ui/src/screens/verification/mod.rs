//! Device verification and recovery dialogs (W6, 6.6): verify this device (other device or
//! recovery key), SAS emoji, incoming requests, set up / change / reset recovery, show the
//! recovery key.
//!
//! Interface stub written by the W6 orchestrator for wave 2: task 6.6 fills it in. `app.rs`
//! is wired against these signatures: keep them.

use iced::widget::Column;
use iced::{Element, Task};
use lattice_core::api::{Command, Event};

/// Where a flow starts when the app opens the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// Verify this device (shell banner "Verify this session").
    VerifyDevice,
    /// Set up recovery (shell banner "Set up recovery").
    SetUpRecovery,
    /// Enter the recovery key (shell banner "Enter recovery key").
    EnterRecoveryKey,
    /// Change the recovery key (user settings, Encryption).
    ChangeRecovery,
    /// Reset the cryptographic identity (user settings, Encryption; "forgot recovery key").
    ResetIdentity,
}

/// What the screen asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Show the dialog (an incoming request was accepted).
    Open,
    /// Hide the dialog (flow done or cancelled).
    Close,
    /// Another device or user asks to verify: show a toast whose actions send
    /// `Message::AcceptIncoming` / `Message::DeclineIncoming`. `from` is the display text.
    IncomingRequest {
        /// Who asks (user and device, as shown).
        from: String,
    },
}

/// Screen state.
#[derive(Debug, Default)]
pub struct State;

/// Screen messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The incoming request toast's "Verify" action.
    AcceptIncoming,
    /// The incoming request toast's "Ignore" action.
    DeclineIncoming,
}

impl State {
    /// Starts a flow at `entry` (the app then shows the dialog).
    pub fn start(&mut self, _entry: Entry) {}

    /// Title of the dialog for the current step.
    pub fn title(&self) -> String {
        String::new()
    }

    /// Applies a core event (crypto status, verification and recovery progress).
    pub fn on_event(&mut self, _event: &Event) {}

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        Vec::new()
    }

    /// Takes what the screen asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        Vec::new()
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AcceptIncoming | Message::DeclineIncoming => Task::none(),
        }
    }

    /// Renders the current step (the app wraps it in a modal titled [`State::title`]).
    pub fn view(&self) -> Element<'_, Message> {
        Column::new().into()
    }
}

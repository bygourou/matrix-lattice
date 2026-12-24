//! The Custom commands mod (W11): the account's own `/commands` and aliases. The settings page is
//! the list editor (name, expansion with `{args}`, `{room}`, `{me}`, `{date}`, send immediately or
//! insert in the composer), with JSON import and export. The commands are handed to the composers,
//! which expand them; built-in commands always win on a name clash.

use std::fmt;

use crate::theme::fonts::text;
use core_api::extras::{
    CUSTOM_COMMAND_EXPANSION_MAX_CHARS, CUSTOM_COMMAND_NAME_MAX_CHARS, CUSTOM_COMMANDS_MAX,
    CommandText, CustomCommand, CustomCommandInput, is_builtin_command,
};
use core_api::{Command, ErrorKind, ExtrasCmd, RequestId};
use iced::widget::{column, row};
use iced::{Element, Length};

use super::Intent;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::text_field::text_field;

/// Largest import text accepted, in bytes.
const IMPORT_MAX_BYTES: usize = 512 * 1024;

/// What the import/export area says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// The pasted text is not the JSON list of commands.
    Invalid,
    /// The pasted text is larger than [`IMPORT_MAX_BYTES`].
    TooLarge,
    /// The paste area was empty.
    Empty,
    /// The text was copied to the clipboard.
    Exported,
    /// The core refused the import.
    Failed,
}

/// Screen state of the Custom commands mod.
#[derive(Default)]
pub struct State {
    /// Whether the CustomCommands feature is on.
    feature_on: bool,
    /// The commands in list order as the core last answered. `None` until the first answer.
    commands: Option<Vec<CustomCommand>>,
    /// Whether the last read failed.
    failed: bool,
    /// The change requests awaiting an answer.
    pending: Vec<RequestId>,
    /// The last request queued: only its answer replaces the list.
    latest: Option<RequestId>,
    /// Whether the last change failed.
    error: bool,
    /// The read queued after a failed change, whose answer keeps the error.
    refetch: Option<RequestId>,
    /// The add/update awaiting its answer.
    save_request: Option<RequestId>,
    /// The import awaiting its answer.
    import_request: Option<RequestId>,
    /// The command edited, `None` when the form adds a new one.
    editing: Option<u64>,
    /// The name typed in the form.
    name: String,
    /// The expansion typed in the form.
    expansion: CommandText,
    /// Whether the expansion is sent at once.
    send_immediately: bool,
    /// The JSON pasted to import.
    import_text: String,
    /// The note under the import/export area.
    note: Option<Note>,
    /// Counts the list changes given to the composers.
    revision: u64,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// Requests of the app to act on.
    intents: Vec<Intent>,
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomCommandsState")
            .field("feature_on", &self.feature_on)
            .field("commands_len", &self.commands.as_ref().map(Vec::len))
            .field("failed", &self.failed)
            .field("pending", &self.pending)
            .field("latest", &self.latest)
            .field("error", &self.error)
            .field("editing", &self.editing)
            .field("name_len", &self.name.len())
            .field("expansion_len", &self.expansion.0.chars().count())
            .field("import_len", &self.import_text.chars().count())
            .field("revision", &self.revision)
            .finish()
    }
}

/// Messages of the Custom commands page.
#[derive(Clone, Debug)]
pub enum Message {
    /// The user typed the command name.
    NameInput(String),
    /// The user typed the expansion.
    ExpansionInput(CommandText),
    /// The user switched how the command sends.
    SendImmediately(bool),
    /// The user chose Save (Add or Update).
    Save,
    /// The user chose Edit on a command.
    Edit(u64),
    /// The user chose Cancel on the form.
    CancelEdit,
    /// The user chose Delete on a command.
    Remove(u64),
    /// The user moved a command up.
    MoveUp(u64),
    /// The user moved a command down.
    MoveDown(u64),
    /// The user typed JSON to import.
    ImportInput(String),
    /// The user chose Import.
    Import,
    /// The user chose Export: the JSON is copied to the clipboard.
    Export,
}

impl State {
    /// Forgets the session: the list, the form, the import, the requests and queued commands.
    pub fn reset(&mut self) {
        let revision = self.revision + 1;
        *self = Self {
            revision,
            ..Self::default()
        };
    }

    /// Called when the CustomCommands feature is switched on or off. On: reads the list when it is
    /// not known yet.
    pub fn feature_changed(&mut self, on: bool) {
        if self.feature_on != on {
            self.revision = self.revision.wrapping_add(1);
        }
        self.feature_on = on;
        if on && self.commands.is_none() && self.latest.is_none() {
            self.read();
        }
    }

    /// The commands the composers expand: empty while the feature is off.
    pub fn commands(&self) -> &[CustomCommand] {
        if self.feature_on {
            self.commands.as_deref().unwrap_or(&[])
        } else {
            &[]
        }
    }

    /// Changes when the commands given to the composers change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.pending.contains(&request)
            || self.latest == Some(request)
            || self.save_request == Some(request)
            || self.import_request == Some(request)
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes what the page asks the app to do.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Queues the read of the commands.
    fn read(&mut self) {
        let request = RequestId::next();
        self.latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetCustomCommands { request }));
    }

    /// Queues a change; its answer replaces the list when it is the latest request.
    fn queue_change(&mut self, make: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.pending.push(request);
        self.latest = Some(request);
        self.outbox.push(Command::Extras(make(request)));
        request
    }

    /// Answer to a read or a change. Only the latest answer replaces the list.
    pub fn on_list(&mut self, request: Option<RequestId>, commands: &[CustomCommand]) {
        if self.save_request.is_some() && self.save_request == request {
            self.save_request = None;
            self.clear_form();
        }
        if self.import_request.is_some() && self.import_request == request {
            self.import_request = None;
            self.import_text.clear();
            self.note = None;
        }
        match request {
            Some(request) => {
                self.pending.retain(|pending| *pending != request);
                if self.latest != Some(request) {
                    return;
                }
                self.latest = None;
            }
            None => {
                if !self.pending.is_empty() && !commands.is_empty() {
                    return;
                }
            }
        }
        let refetch = request.is_some() && request == self.refetch;
        if !refetch {
            self.error = false;
        }
        self.failed = false;
        if self.commands.as_deref() != Some(commands) {
            self.revision = self.revision.wrapping_add(1);
        }
        self.commands = Some(commands.to_vec());
    }

    /// A request failed. A failed change queues a read of the stored list.
    pub fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        let was_change = self.pending.contains(&request);
        let was_refetch = self.refetch == Some(request);
        self.pending.retain(|pending| *pending != request);
        if self.save_request == Some(request) {
            self.save_request = None;
            self.error = true;
            self.note = None;
        }
        if self.import_request == Some(request) {
            self.import_request = None;
            self.note = Some(Note::Failed);
        }
        if self.latest != Some(request) {
            return;
        }
        self.latest = None;
        self.error = true;
        if self.commands.is_none() {
            self.failed = true;
        } else if was_change && !was_refetch {
            self.read();
            self.refetch = self.latest;
        } else {
            self.refetch = None;
        }
    }

    /// Whether the form can be saved: the feature is on, the list is known, the name is usable and
    /// not a built-in or another command, and the expansion is not empty.
    pub fn can_save(&self) -> bool {
        let commands = self.commands.as_deref().unwrap_or(&[]);
        let name = self.name.trim().trim_start_matches('/').trim();
        let clash = is_builtin_command(name)
            || commands.iter().any(|command| {
                Some(command.id) != self.editing && command.name.eq_ignore_ascii_case(name)
            });
        let room_in_list = self.editing.is_some() || commands.len() < CUSTOM_COMMANDS_MAX as usize;
        self.feature_on
            && self.commands.is_some()
            && self.save_request.is_none()
            && self.import_request.is_none()
            && !name.is_empty()
            && name.chars().count() <= CUSTOM_COMMAND_NAME_MAX_CHARS as usize
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && !clash
            && room_in_list
            && !self.expansion.0.trim().is_empty()
            && self.expansion.0.chars().count() <= CUSTOM_COMMAND_EXPANSION_MAX_CHARS as usize
    }

    /// Whether the name typed clashes with a built-in command.
    pub fn builtin_clash(&self) -> bool {
        is_builtin_command(&self.name)
    }

    /// Whether the name typed is already used by another command.
    pub fn duplicate_clash(&self) -> bool {
        let name = self.name.trim().trim_start_matches('/').trim();
        !name.is_empty()
            && self
                .commands
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|command| {
                    Some(command.id) != self.editing && command.name.eq_ignore_ascii_case(name)
                })
    }

    fn clear_form(&mut self) {
        self.editing = None;
        self.name.clear();
        self.expansion = CommandText(String::new());
        self.send_immediately = false;
    }

    /// Handles a message of the page.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::NameInput(name) => self.name = name,
            Message::ExpansionInput(expansion) => self.expansion = expansion,
            Message::SendImmediately(on) => self.send_immediately = on,
            Message::Save => self.save(),
            Message::Edit(id) => {
                if let Some(command) = self
                    .commands
                    .as_ref()
                    .and_then(|commands| commands.iter().find(|command| command.id == id))
                {
                    self.editing = Some(id);
                    self.name = command.name.clone();
                    self.expansion = command.expansion.clone();
                    self.send_immediately = command.send_immediately;
                }
            }
            Message::CancelEdit => self.clear_form(),
            Message::Remove(id) => self.remove(id),
            Message::MoveUp(id) => self.move_command(id, true),
            Message::MoveDown(id) => self.move_command(id, false),
            Message::ImportInput(text) => {
                self.import_text = text;
                self.note = None;
            }
            Message::Import => self.import(),
            Message::Export => self.export(),
        }
    }

    /// Queues the add or update of the form.
    fn save(&mut self) {
        if !self.can_save() {
            return;
        }
        let name = self.name.trim().trim_start_matches('/').trim().to_owned();
        let expansion = self.expansion.clone();
        let send_immediately = self.send_immediately;
        let request = match self.editing {
            Some(id) => self.queue_change(|request| ExtrasCmd::UpdateCustomCommand {
                request,
                id,
                name,
                expansion,
                send_immediately,
            }),
            None => self.queue_change(|request| ExtrasCmd::AddCustomCommand {
                request,
                name,
                expansion,
                send_immediately,
            }),
        };
        self.save_request = Some(request);
    }

    /// Queues the delete of a command (always allowed while the feature is off too).
    fn remove(&mut self, id: u64) {
        if self.commands.is_some() {
            self.queue_change(|request| ExtrasCmd::RemoveCustomCommand { request, id });
            if self.editing == Some(id) {
                self.clear_form();
            }
        }
    }

    /// Queues the move of a command one place.
    fn move_command(&mut self, id: u64, up: bool) {
        if self.commands.is_some() {
            self.queue_change(|request| ExtrasCmd::MoveCustomCommand { request, id, up });
        }
    }

    /// Parses the pasted JSON and queues the import.
    fn import(&mut self) {
        if !self.feature_on {
            return;
        }
        if self.import_text.len() > IMPORT_MAX_BYTES {
            self.note = Some(Note::TooLarge);
            return;
        }
        let text = self.import_text.trim();
        if text.is_empty() {
            self.note = Some(Note::Empty);
            return;
        }
        let commands: Vec<CustomCommandInput> = match serde_json::from_str(text) {
            Ok(commands) => commands,
            Err(_) => {
                self.note = Some(Note::Invalid);
                return;
            }
        };
        let request =
            self.queue_change(|request| ExtrasCmd::ImportCustomCommands { request, commands });
        self.import_request = Some(request);
        self.note = None;
    }

    /// Exports the current commands as JSON to the clipboard.
    fn export(&mut self) {
        let commands: Vec<CustomCommandInput> = self
            .commands
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|command| CustomCommandInput {
                name: command.name.clone(),
                expansion: command.expansion.clone(),
                send_immediately: command.send_immediately,
            })
            .collect();
        match serde_json::to_string_pretty(&commands) {
            Ok(json) => {
                self.intents.push(Intent::CopyText(json));
                self.note = Some(Note::Exported);
            }
            Err(_) => self.note = Some(Note::Failed),
        }
    }

    /// Renders the settings page: the list, the form, the import/export area.
    pub fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let enabled = self.feature_on;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w11-custom-commands-intro"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        if !enabled {
            lines.push(
                text(t!("w11-custom-commands-off"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        match &self.commands {
            None if self.failed => lines.push(critical(tokens, t!("w11-custom-commands-failed"))),
            None => lines.push(
                text(t!("w11-custom-commands-loading"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(commands) if commands.is_empty() => lines.push(
                text(t!("w11-custom-commands-none"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(commands) => {
                for (index, command) in commands.iter().enumerate() {
                    lines.push(self.command_view(tokens, command, index, commands.len()));
                }
            }
        }
        if self.error {
            lines.push(critical(tokens, t!("w11-custom-commands-action-failed")));
        }
        lines.push(self.form_view(tokens));
        lines.push(self.import_view(tokens));
        column(lines)
            .spacing(tokens.space.x4)
            .width(Length::Fill)
            .into()
    }

    fn command_view<'a>(
        &self,
        tokens: &Tokens,
        command: &CustomCommand,
        index: usize,
        count: usize,
    ) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let id = command.id;
        let enabled = self.feature_on;
        let mode = if command.send_immediately {
            t!("w11-custom-commands-send-immediately")
        } else {
            t!("w11-custom-commands-insert")
        };
        let details: Vec<Element<'a, Message>> = vec![
            text(format!("/{} — {}", command.name, command.expansion.0))
                .size(tokens.font.size_body_md)
                .color(colours.text_primary)
                .into(),
            text(mode)
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        let up = t!("w11-custom-commands-up");
        let down = t!("w11-custom-commands-down");
        let edit = t!("w11-custom-commands-edit");
        let delete = t!("w11-custom-commands-delete");
        let controls = row![
            button::labelled(
                button::secondary(&up, (index > 0).then_some(Message::MoveUp(id))),
                &up,
            ),
            button::labelled(
                button::secondary(&down, (index + 1 < count).then_some(Message::MoveDown(id))),
                &down,
            ),
            button::labelled(
                button::secondary(&edit, enabled.then_some(Message::Edit(id))),
                &edit,
            ),
            button::labelled(
                button::destructive_secondary(&delete, Some(Message::Remove(id))),
                &delete,
            ),
        ]
        .spacing(tokens.space.x2);
        column![
            column(details).spacing(tokens.space.x1).width(Length::Fill),
            controls,
        ]
        .spacing(tokens.space.x2)
        .width(Length::Fill)
        .into()
    }

    fn form_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let enabled = self.feature_on && self.commands.is_some();
        let name_label = t!("w11-custom-commands-name");
        let mut name = text_field(
            Some(name_label.as_str()),
            &self.name,
            &name_label,
            Message::NameInput,
        );
        if !enabled {
            name = name.disabled();
        }
        let expansion_label = t!("w11-custom-commands-expansion");
        let mut expansion = text_field(
            Some(expansion_label.as_str()),
            &self.expansion.0,
            &expansion_label,
            |value| Message::ExpansionInput(CommandText(value)),
        );
        if !enabled {
            expansion = expansion.disabled();
        }
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w11-custom-commands-form-title"))
                .size(tokens.font.size_body_md)
                .color(colours.text_primary)
                .into(),
            name.into(),
            expansion.into(),
            text(t!("w11-custom-commands-placeholders"))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary)
                .into(),
        ];
        if self.builtin_clash() {
            lines.push(critical(tokens, t!("w11-custom-commands-builtin-clash")));
        } else if self.duplicate_clash() {
            lines.push(critical(tokens, t!("w11-custom-commands-duplicate")));
        }
        lines.push(checkbox(
            t!("w11-custom-commands-send-immediately"),
            self.send_immediately,
            enabled.then_some(Message::SendImmediately),
        ));
        let save_label = if self.editing.is_some() {
            t!("w11-custom-commands-update")
        } else {
            t!("w11-custom-commands-add")
        };
        let mut buttons = row![button::labelled(
            button::primary(
                &save_label,
                (enabled && self.can_save()).then_some(Message::Save)
            ),
            &save_label,
        )]
        .spacing(tokens.space.x2);
        if self.editing.is_some() {
            let cancel = t!("w11-custom-commands-cancel");
            buttons = buttons.push(button::labelled(
                button::secondary(&cancel, Some(Message::CancelEdit)),
                &cancel,
            ));
        }
        lines.push(buttons.into());
        lines.push(
            text(t!(
                "w11-custom-commands-limits",
                name_chars = CUSTOM_COMMAND_NAME_MAX_CHARS.to_string(),
                expansion_chars = CUSTOM_COMMAND_EXPANSION_MAX_CHARS.to_string(),
                count = CUSTOM_COMMANDS_MAX.to_string()
            ))
            .size(tokens.font.size_body_xs)
            .color(colours.text_secondary)
            .into(),
        );
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }

    fn import_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let enabled = self.feature_on;
        let import_label = t!("w11-custom-commands-import-json");
        let mut field = text_field(None, &self.import_text, &import_label, Message::ImportInput);
        if !enabled {
            field = field.disabled();
        }
        let import = t!("w11-custom-commands-import");
        let export = t!("w11-custom-commands-export");
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w11-custom-commands-import-export-title"))
                .size(tokens.font.size_body_md)
                .color(colours.text_primary)
                .into(),
            field.into(),
            row![
                button::labelled(
                    button::primary(&import, enabled.then_some(Message::Import)),
                    &import
                ),
                button::labelled(
                    button::secondary(&export, self.commands.is_some().then_some(Message::Export)),
                    &export
                ),
            ]
            .spacing(tokens.space.x2)
            .into(),
        ];
        if let Some(note) = self.note {
            let message = match note {
                Note::Invalid => t!("w11-custom-commands-import-invalid"),
                Note::TooLarge => t!("w11-custom-commands-import-too-large"),
                Note::Empty => t!("w11-custom-commands-import-empty"),
                Note::Exported => t!("w11-custom-commands-exported"),
                Note::Failed => t!("w11-custom-commands-import-failed"),
            };
            lines.push(if note == Note::Exported {
                text(message)
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into()
            } else {
                critical(tokens, message)
            });
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

/// A line in the error colour.
fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_critical_primary)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(id: u64, name: &str, expansion: &str, send_immediately: bool) -> CustomCommand {
        CustomCommand {
            id,
            name: name.to_owned(),
            expansion: CommandText(expansion.to_owned()),
            send_immediately,
        }
    }

    fn loaded(commands: &[CustomCommand]) -> State {
        let mut state = State::default();
        state.feature_changed(true);
        let request = state
            .take_outbox()
            .into_iter()
            .find_map(|command| match command {
                Command::Extras(ExtrasCmd::GetCustomCommands { request }) => Some(request),
                _ => None,
            });
        state.on_list(request, commands);
        state
    }

    fn extras(state: &mut State) -> Vec<ExtrasCmd> {
        state
            .take_outbox()
            .into_iter()
            .map(|command| match command {
                Command::Extras(cmd) => cmd,
                _ => panic!("only extras commands expected"),
            })
            .collect()
    }

    #[test]
    fn builtins_and_duplicates_warn_and_block_save() {
        let mut state = loaded(&[command(1, "hello", "Hi", false)]);
        state.update(Message::NameInput("me".to_owned()));
        state.update(Message::ExpansionInput(CommandText("x".to_owned())));
        assert!(state.builtin_clash());
        assert!(!state.can_save());
        state.update(Message::NameInput("HELLO".to_owned()));
        assert!(state.duplicate_clash());
        assert!(!state.can_save());
        state.update(Message::NameInput("other".to_owned()));
        assert!(state.can_save());
    }

    #[test]
    fn edit_loads_the_command_and_updates_it() {
        let mut state = loaded(&[command(1, "hello", "Hi", false)]);
        state.update(Message::Edit(1));
        assert_eq!(state.name, "hello");
        assert_eq!(state.expansion.0, "Hi");
        state.update(Message::ExpansionInput(CommandText(
            "Hello {args}".to_owned(),
        )));
        state.update(Message::SendImmediately(true));
        state.update(Message::Save);
        let sent = extras(&mut state);
        assert!(matches!(
            &sent[0],
            ExtrasCmd::UpdateCustomCommand {
                id: 1,
                send_immediately: true,
                ..
            }
        ));
    }

    #[test]
    fn export_puts_json_on_the_clipboard_intent() {
        let mut state = loaded(&[command(1, "hello", "Hi {args}", true)]);
        state.update(Message::Export);
        let intents = state.take_intents();
        assert!(matches!(&intents[0], Intent::CopyText(json) if json.contains("\"hello\"")));
        assert_eq!(state.note, Some(Note::Exported));
    }

    #[test]
    fn invalid_import_shows_a_note_and_sends_nothing() {
        let mut state = loaded(&[]);
        state.update(Message::ImportInput("[{\"name\": 42}]".to_owned()));
        state.update(Message::Import);
        assert_eq!(state.note, Some(Note::Invalid));
        assert!(extras(&mut state).is_empty());
    }

    #[test]
    fn oversized_import_is_refused_before_parsing() {
        let mut state = loaded(&[]);
        state.update(Message::ImportInput("x".repeat(IMPORT_MAX_BYTES + 1)));
        state.update(Message::Import);
        assert_eq!(state.note, Some(Note::TooLarge));
        assert!(extras(&mut state).is_empty());
    }

    #[test]
    fn persistent_read_errors_do_not_refetch_forever() {
        let mut state = loaded(&[command(1, "hello", "Hi", false)]);
        state.read();
        let request = state.latest.expect("read queued");
        let _ = extras(&mut state);
        state.on_error(request, &ErrorKind::Network);
        assert!(
            extras(&mut state).is_empty(),
            "a failed read must not retry"
        );
        assert!(!state.failed, "known commands stay shown with the error");

        state.update(Message::Remove(1));
        let change = extras(&mut state)
            .into_iter()
            .find_map(|cmd| match cmd {
                ExtrasCmd::RemoveCustomCommand { request, .. } => Some(request),
                _ => None,
            })
            .expect("remove sent");
        state.on_error(change, &ErrorKind::Network);
        let sent = extras(&mut state);
        assert!(
            matches!(sent.as_slice(), [ExtrasCmd::GetCustomCommands { .. }]),
            "a failed change refetches once: {sent:?}"
        );
        let refetch = match &sent[0] {
            ExtrasCmd::GetCustomCommands { request } => *request,
            _ => unreachable!(),
        };
        state.on_error(refetch, &ErrorKind::Network);
        assert!(
            extras(&mut state).is_empty(),
            "a failed refetch must not loop"
        );
    }

    #[test]
    fn feature_off_gives_no_commands_and_keeps_the_revision() {
        let mut state = loaded(&[command(1, "hello", "Hi", false)]);
        let before = state.revision();
        state.feature_changed(false);
        assert!(state.commands().is_empty());
        assert!(state.revision() > before);
    }
}

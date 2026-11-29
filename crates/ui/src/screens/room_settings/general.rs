//! Room settings tab "General" (6.11a): name, topic, avatar, URL previews and addresses.
//!
//! Changes are optimistic: the value shown changes at once and the value it replaces is kept
//! with its request. An error of that request puts it back and shows an error line; the text in
//! the field stays as typed. [`RoomsEvt::ActionDone`] forgets the change. Each setting and each
//! address is reverted on its own: a failed change leaves the other changes alone.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{column, row};
use iced::{Element, Length};
use lattice_core::api::rooms::{RoomAliases, RoomSettings, RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, MxcUri, RequestId, RoomId, UserId};

use super::{Load, heading, labelled, line};
use crate::t;
use crate::theme;
use crate::widgets::avatar::Avatar;
use crate::widgets::button;
use crate::widgets::checkbox::checkbox;
use crate::widgets::error_text::error_text;
use crate::widgets::text_field::{TextField, text_field};
use crate::widgets::toggle::toggle;

/// The settings the tab changes, as the core answered them and as they were changed since.
#[derive(Debug, Clone, PartialEq)]
struct Settings {
    /// The room name.
    name: Option<String>,
    /// The room topic.
    topic: Option<String>,
    /// Whether the room has an avatar.
    has_avatar: bool,
    /// The address of the room avatar, `None` when unset or not yet known after an upload.
    avatar: Option<MxcUri>,
    /// Whether the URL previews are on.
    url_previews: bool,
}

impl From<&RoomSettings> for Settings {
    fn from(settings: &RoomSettings) -> Self {
        Self {
            name: settings.name.clone(),
            topic: settings.topic.clone(),
            has_avatar: settings.avatar.is_some(),
            avatar: settings.avatar.clone(),
            url_previews: settings.url_previews,
        }
    }
}

/// One value a change replaces, kept for the error of its request.
#[derive(Debug)]
enum Undo {
    /// The name before a change.
    Name(Option<String>),
    /// The topic before a change.
    Topic(Option<String>),
    /// Whether the room had an avatar, and its address, before a change.
    Avatar(bool, Option<MxcUri>),
    /// Whether the URL previews were on before a change.
    UrlPreviews(bool),
    /// Whether an address was local before a change.
    Local(String, bool),
    /// Whether an address was published before a change.
    Published(String, bool),
    /// The main address before a change.
    Canonical(Option<String>),
}

impl Undo {
    /// Whether both change the same value: the same setting, or the same address and list.
    fn same_field(&self, other: &Undo) -> bool {
        match (self, other) {
            (Undo::Name(_), Undo::Name(_))
            | (Undo::Topic(_), Undo::Topic(_))
            | (Undo::Avatar(..), Undo::Avatar(..))
            | (Undo::UrlPreviews(_), Undo::UrlPreviews(_))
            | (Undo::Canonical(_), Undo::Canonical(_)) => true,
            (Undo::Local(alias, _), Undo::Local(other, _))
            | (Undo::Published(alias, _), Undo::Published(other, _)) => alias == other,
            _ => false,
        }
    }
}

/// Why the typed address cannot be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AliasError {
    /// The typed text is not an address.
    Invalid,
    /// A bare name was typed and the own user's server is unknown.
    NoServer,
}

/// Tab state, for one room.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// The own user, whose server is the server of the new addresses.
    own_user: Option<UserId>,
    /// The room is a space: the URL previews do not apply to it, so they are not offered.
    is_space: bool,
    /// The settings, once loaded.
    settings: Load<Settings>,
    /// The addresses, once loaded.
    aliases: Load<RoomAliases>,
    /// The name as typed, not saved yet.
    name_draft: String,
    /// The topic as typed, not saved yet.
    topic_draft: String,
    /// The address as typed, not added yet.
    alias_draft: String,
    /// Why the typed address was not added, until the next change of it.
    alias_error: Option<AliasError>,
    /// The value each change still waiting for the core replaces, in the order of the changes,
    /// with its request.
    undo: Vec<(RequestId, Undo)>,
    /// The avatar changes and removals of this tab, until their answer: then the settings are
    /// read again, because the core returns no new avatar address.
    avatar_requests: Vec<RequestId>,
    /// The read of the settings that refreshes the avatar address after a change.
    avatar_refresh: Option<RequestId>,
    /// The last change failed.
    failed: bool,
}

/// Tab messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The name was typed.
    Name(String),
    /// Save the typed name.
    SaveName,
    /// The topic was typed.
    Topic(String),
    /// Save the typed topic.
    SaveTopic,
    /// Choose a new avatar. Handled by the screen, which opens the file picker.
    PickAvatar,
    /// Remove the avatar.
    RemoveAvatar,
    /// Turn the URL previews on or off.
    UrlPreviews(bool),
    /// The address was typed.
    AliasDraft(String),
    /// Add the typed address to the room.
    AddAlias,
    /// Remove a local address.
    RemoveAlias(String),
    /// Publish (or unpublish) a local address in the room directory.
    Publish(String, bool),
    /// Make this address the main one, or none.
    SetMain(Option<String>),
}

impl State {
    /// A tab for `room`, nothing loaded yet. `own_user` gives the server of the new addresses.
    /// `is_space` hides the URL previews, which a space does not have.
    pub fn new(room: RoomId, own_user: Option<UserId>, is_space: bool) -> Self {
        Self {
            room,
            own_user,
            is_space,
            settings: Load::Idle,
            aliases: Load::Idle,
            name_draft: String::new(),
            topic_draft: String::new(),
            alias_draft: String::new(),
            alias_error: None,
            undo: Vec::new(),
            avatar_requests: Vec::new(),
            avatar_refresh: None,
            failed: false,
        }
    }

    /// Queues the commands that load the tab.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let settings = RequestId::next();
        let aliases = RequestId::next();
        self.settings = Load::Loading(settings);
        self.aliases = Load::Loading(aliases);
        self.undo.clear();
        self.failed = false;
        out.push(Command::Rooms(RoomsCmd::GetRoomSettings {
            request: settings,
            room: self.room.clone(),
        }));
        out.push(Command::Rooms(RoomsCmd::GetAliases {
            request: aliases,
            room: self.room.clone(),
        }));
    }

    /// Applies a core event (answers to the tab's requests).
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::RoomSettings { request, settings })
                if self.settings.is_loading(*request) =>
            {
                self.name_draft = settings.name.clone().unwrap_or_default();
                self.topic_draft = settings.topic.clone().unwrap_or_default();
                self.settings = Load::Loaded(Settings::from(settings));
            }
            Event::Rooms(RoomsEvt::Aliases { request, aliases })
                if self.aliases.is_loading(*request) =>
            {
                self.aliases = Load::Loaded(aliases.clone());
            }
            Event::Rooms(RoomsEvt::RoomSettings { request, settings })
                if self.avatar_refresh == Some(*request) =>
            {
                // Only the avatar changes: the drafts typed meanwhile are kept.
                self.avatar_refresh = None;
                if let Some(current) = self.settings.loaded_mut() {
                    current.has_avatar = settings.avatar.is_some();
                    current.avatar = settings.avatar.clone();
                }
            }
            Event::Rooms(RoomsEvt::ActionDone { request }) => {
                self.undo.retain(|(pending, _)| pending != request);
            }
            Event::Error {
                request: Some(request),
                ..
            } => self.on_error(*request),
            _ => {}
        }
    }

    /// Handles a message, queuing commands in `out`.
    pub fn update(&mut self, message: Message, out: &mut Vec<Command>) {
        match message {
            Message::Name(name) => self.name_draft = name,
            Message::Topic(topic) => self.topic_draft = topic,
            // Nothing is sent when the saved name is already the typed one.
            Message::SaveName => {
                if self.name_changed() {
                    let name = self.name_draft.trim().to_owned();
                    let sent = name.clone();
                    self.edit_settings(
                        out,
                        move |request, room| {
                            Command::Rooms(RoomsCmd::SetRoomName {
                                request,
                                room,
                                name: sent,
                            })
                        },
                        |settings| Undo::Name(settings.name.replace(name)),
                    );
                }
            }
            // Nothing is sent when the saved topic is already the typed one.
            Message::SaveTopic => {
                if self.topic_changed() {
                    let topic = self.topic_draft.trim().to_owned();
                    let sent = topic.clone();
                    self.edit_settings(
                        out,
                        move |request, room| {
                            Command::Rooms(RoomsCmd::SetRoomTopic {
                                request,
                                room,
                                topic: sent,
                            })
                        },
                        |settings| Undo::Topic(settings.topic.replace(topic)),
                    );
                }
            }
            // The screen opens the file picker and calls `set_avatar` with the picture.
            Message::PickAvatar => {}
            Message::RemoveAvatar => {
                self.edit_settings(
                    out,
                    |request, room| Command::Rooms(RoomsCmd::RemoveRoomAvatar { request, room }),
                    |settings| {
                        let had = std::mem::replace(&mut settings.has_avatar, false);
                        Undo::Avatar(had, settings.avatar.take())
                    },
                );
            }
            // Not gated by the power levels: see `general_event` in `mod.rs`.
            Message::UrlPreviews(enabled) => {
                self.edit_settings(
                    out,
                    move |request, room| {
                        Command::Rooms(RoomsCmd::SetUrlPreviews {
                            request,
                            room,
                            enabled,
                        })
                    },
                    |settings| {
                        Undo::UrlPreviews(std::mem::replace(&mut settings.url_previews, enabled))
                    },
                );
            }
            Message::AliasDraft(alias) => {
                self.alias_draft = alias;
                self.alias_error = None;
            }
            Message::AddAlias => self.add_alias(out),
            Message::RemoveAlias(alias) => {
                self.edit_aliases(out, AliasChange::Remove(alias));
            }
            Message::Publish(alias, published) => {
                self.edit_aliases(out, AliasChange::Publish(alias, published));
            }
            Message::SetMain(alias) => {
                self.edit_aliases(out, AliasChange::SetMain(alias));
            }
        }
    }

    /// Sets the room avatar to the picture the file picker chose, at once. The core returns no
    /// new avatar address, so the tab only records that the room has one.
    pub fn set_avatar(&mut self, mime: String, data: Vec<u8>, out: &mut Vec<Command>) {
        self.edit_settings(
            out,
            move |request, room| {
                Command::Rooms(RoomsCmd::SetRoomAvatar {
                    request,
                    room,
                    mime,
                    data,
                })
            },
            |settings| {
                let had = std::mem::replace(&mut settings.has_avatar, true);
                Undo::Avatar(had, settings.avatar.clone())
            },
        );
        if let Some((request, _)) = self.undo.last() {
            self.avatar_requests.push(*request);
        }
    }

    /// Reads the settings again once an avatar change of this tab is answered, so the preview
    /// shows the new picture. Queues the read in `out`; other answers are ignored.
    pub fn refresh_avatar(&mut self, done: RequestId, out: &mut Vec<Command>) {
        if !self.avatar_requests.contains(&done) {
            return;
        }
        self.avatar_requests.retain(|request| *request != done);
        let request = RequestId::next();
        self.avatar_refresh = Some(request);
        out.push(Command::Rooms(RoomsCmd::GetRoomSettings {
            request,
            room: self.room.clone(),
        }));
    }

    /// Whether the URL previews toggle is shown: not for a space.
    pub fn shows_url_previews(&self) -> bool {
        !self.is_space
    }

    /// Whether the typed name differs from the saved one. Save is offered only then, and a
    /// save sends the name trimmed, so a name that only differs by spaces is not a change.
    fn name_changed(&self) -> bool {
        self.settings.loaded().is_some_and(|settings| {
            self.name_draft.trim() != settings.name.as_deref().unwrap_or_default()
        })
    }

    /// Whether the typed topic differs from the saved one. See [`State::name_changed`].
    fn topic_changed(&self) -> bool {
        self.settings.loaded().is_some_and(|settings| {
            self.topic_draft.trim() != settings.topic.as_deref().unwrap_or_default()
        })
    }

    /// Renders the tab. `can` tells whether the own user may change a state event; the controls
    /// of a change not allowed are disabled.
    pub fn view(&self, can: impl Fn(&str) -> bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> = Vec::new();
        match &self.settings {
            Load::Idle | Load::Loading(_) => {
                return line(
                    &tokens,
                    tokens.colors.text_secondary,
                    t!("w6-room-settings-loading"),
                );
            }
            Load::Failed => {
                return error_text(t!("w6-room-settings-load-failed"));
            }
            Load::Loaded(settings) => {
                let name_may = can("m.room.name");
                let topic_may = can("m.room.topic");
                let alias_may = can("m.room.canonical_alias");

                items.push(avatar_row(settings, can("m.room.avatar"), &self.room));
                items.push(
                    editable(
                        text_field(
                            Some(&t!("w6-room-settings-name")),
                            &self.name_draft,
                            "",
                            Message::Name,
                        )
                        .on_submit(Message::SaveName),
                        name_may,
                    )
                    .into(),
                );
                items.push(
                    button::primary(
                        &t!("w6-room-settings-save"),
                        (name_may && self.name_changed()).then_some(Message::SaveName),
                    )
                    .into(),
                );
                items.push(
                    editable(
                        text_field(
                            Some(&t!("w6-room-settings-topic")),
                            &self.topic_draft,
                            "",
                            Message::Topic,
                        )
                        .on_submit(Message::SaveTopic),
                        topic_may,
                    )
                    .into(),
                );
                items.push(
                    button::primary(
                        &t!("w6-room-settings-save"),
                        (topic_may && self.topic_changed()).then_some(Message::SaveTopic),
                    )
                    .into(),
                );
                if self.shows_url_previews() {
                    items.push(toggle(
                        t!("w6-room-settings-url-previews"),
                        settings.url_previews,
                        Some(Message::UrlPreviews),
                    ));
                }
                items.push(self.addresses(alias_may));
            }
        }
        if self.failed {
            items.push(error_text(t!("w6-room-settings-error")));
        }
        column(items).spacing(tokens.space.x3).into()
    }

    /// The addresses: the local ones, with the publish and main choices, and the field to add one.
    fn addresses(&self, may: bool) -> Element<'_, Message> {
        let tokens = theme::active();
        let mut items: Vec<Element<'_, Message>> =
            vec![heading(&tokens, t!("w6-room-settings-addresses"))];
        match &self.aliases {
            Load::Loaded(aliases) => {
                for alias in &aliases.local {
                    let is_main = aliases.canonical.as_deref() == Some(alias.as_str());
                    let published = aliases.published.contains(alias);
                    let publish_alias = alias.clone();
                    let main_choice = if is_main { None } else { Some(alias.clone()) };
                    let remove_alias = alias.clone();
                    let alias_cell: Element<'_, Message> = column![
                        text(alias.clone())
                            .size(tokens.font.size_root)
                            .color(tokens.colors.text_primary)
                            .width(Length::Fill),
                        checkbox(
                            t!("w6-room-settings-published"),
                            published,
                            may.then_some(move |on: bool| {
                                Message::Publish(publish_alias.clone(), on)
                            }),
                        ),
                    ]
                    .spacing(tokens.space.x1)
                    .width(Length::Fill)
                    .into();
                    let mut cells: Vec<Element<'_, Message>> = vec![alias_cell];
                    cells.push(match main_choice {
                        Some(main) => button::secondary(
                            &t!("w6-room-settings-main"),
                            may.then(|| Message::SetMain(Some(main.clone()))),
                        )
                        .into(),
                        None => button::secondary(
                            &t!("w6-room-settings-main-none"),
                            may.then_some(Message::SetMain(None)),
                        )
                        .into(),
                    });
                    cells.push(
                        button::destructive_secondary(
                            &t!("w6-room-settings-remove"),
                            may.then(|| Message::RemoveAlias(remove_alias.clone())),
                        )
                        .into(),
                    );
                    items.push(
                        row(cells)
                            .spacing(tokens.space.x2)
                            .align_y(Vertical::Center)
                            .into(),
                    );
                }
                items.push(
                    row![
                        editable(
                            text_field(
                                None,
                                &self.alias_draft,
                                &t!("w6-room-settings-alias-placeholder"),
                                Message::AliasDraft,
                            )
                            .on_submit(Message::AddAlias),
                            may,
                        )
                        .width(Length::Fill),
                        button::secondary(
                            &t!("w6-room-settings-alias-add"),
                            may.then_some(Message::AddAlias),
                        ),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
                if let Some(error) = self.alias_error {
                    let message = match error {
                        AliasError::Invalid => t!("w6-room-settings-alias-invalid"),
                        AliasError::NoServer => t!("w6-room-settings-alias-no-server"),
                    };
                    items.push(line(&tokens, tokens.colors.text_critical_primary, message));
                }
            }
            Load::Failed => items.push(error_text(t!("w6-room-settings-load-failed"))),
            Load::Idle | Load::Loading(_) => items.push(line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-loading"),
            )),
        }
        column(items).spacing(tokens.space.x2).into()
    }

    /// The answer to a request that failed: a load fails its part of the tab, a change is
    /// reverted to the values kept for it.
    ///
    /// A later change of the same value still waiting for the core keeps the value shown: it
    /// takes over the value this change replaced, so that its own error reverts to the right one.
    fn on_error(&mut self, request: RequestId) {
        if self.settings.is_loading(request) {
            self.settings = Load::Failed;
            return;
        }
        if self.aliases.is_loading(request) {
            self.aliases = Load::Failed;
            return;
        }
        let mut reverted = false;
        while let Some(index) = self
            .undo
            .iter()
            .position(|(pending, _)| *pending == request)
        {
            let (_, undo) = self.undo.remove(index);
            reverted = true;
            match self.undo[index..]
                .iter_mut()
                .find(|(_, later)| later.same_field(&undo))
            {
                Some((_, later)) => *later = undo,
                None => self.restore(undo),
            }
        }
        if reverted {
            self.failed = true;
        }
    }

    /// Puts back the value `undo` holds.
    fn restore(&mut self, undo: Undo) {
        match undo {
            Undo::Name(name) => self.with_settings(|settings| settings.name = name),
            Undo::Topic(topic) => self.with_settings(|settings| settings.topic = topic),
            Undo::Avatar(has_avatar, avatar) => self.with_settings(|settings| {
                settings.has_avatar = has_avatar;
                settings.avatar = avatar;
            }),
            Undo::UrlPreviews(enabled) => {
                self.with_settings(|settings| settings.url_previews = enabled);
            }
            Undo::Local(alias, present) => {
                self.with_aliases(|aliases| set_member(&mut aliases.local, alias, present));
            }
            Undo::Published(alias, published) => {
                self.with_aliases(|aliases| set_member(&mut aliases.published, alias, published));
            }
            Undo::Canonical(alias) => self.with_aliases(|aliases| aliases.canonical = alias),
        }
    }

    /// Runs `change` on the settings, if they are loaded.
    fn with_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        if let Some(settings) = self.settings.loaded_mut() {
            change(settings);
        }
    }

    /// Runs `change` on the addresses, if they are loaded.
    fn with_aliases(&mut self, change: impl FnOnce(&mut RoomAliases)) {
        if let Some(aliases) = self.aliases.loaded_mut() {
            change(aliases);
        }
    }

    /// Applies `apply` to the settings at once and queues `command` with a request of its own;
    /// the value `apply` replaces is kept for the error. Returns false when nothing was queued.
    fn edit_settings(
        &mut self,
        out: &mut Vec<Command>,
        command: impl FnOnce(RequestId, RoomId) -> Command,
        apply: impl FnOnce(&mut Settings) -> Undo,
    ) -> bool {
        let Some(settings) = self.settings.loaded_mut() else {
            return false;
        };
        let undo = apply(settings);
        let request = RequestId::next();
        self.undo.push((request, undo));
        self.failed = false;
        out.push(command(request, self.room.clone()));
        true
    }

    /// Applies an address change at once and queues its command with a request of its own; the
    /// addresses it replaces are kept for the error. Returns false when nothing was queued.
    fn edit_aliases(&mut self, out: &mut Vec<Command>, change: AliasChange) -> bool {
        let Some(aliases) = self.aliases.loaded_mut() else {
            return false;
        };
        let undo = change.apply(aliases);
        let request = RequestId::next();
        self.undo
            .extend(undo.into_iter().map(|undo| (request, undo)));
        self.failed = false;
        out.push(change.command(request, self.room.clone()));
        true
    }

    /// Adds the typed address. Nothing is sent for a text that is not an address: the draft
    /// stays as typed, with the reason shown. The draft is cleared once the command is queued.
    fn add_alias(&mut self, out: &mut Vec<Command>) {
        match full_alias(&self.alias_draft, self.own_user.as_ref()) {
            Ok(alias) => {
                if self.edit_aliases(out, AliasChange::Add(alias)) {
                    self.alias_draft.clear();
                    self.alias_error = None;
                }
            }
            Err(error) => self.alias_error = Some(error),
        }
    }
}

/// A change of the addresses of the room.
#[derive(Debug, Clone)]
enum AliasChange {
    /// Add a local address.
    Add(String),
    /// Remove a local address, from the published ones and from the main one too.
    Remove(String),
    /// Publish (or unpublish) an address.
    Publish(String, bool),
    /// Make an address the main one, or none.
    SetMain(Option<String>),
}

impl AliasChange {
    /// Applies the change to the addresses shown. Returns the values it replaced, one per list
    /// or address it touched.
    fn apply(&self, aliases: &mut RoomAliases) -> Vec<Undo> {
        match self {
            AliasChange::Add(alias) => {
                let was_local = aliases.local.contains(alias);
                set_member(&mut aliases.local, alias.clone(), true);
                vec![Undo::Local(alias.clone(), was_local)]
            }
            AliasChange::Remove(alias) => {
                let mut undo = vec![
                    Undo::Local(alias.clone(), aliases.local.contains(alias)),
                    Undo::Published(alias.clone(), aliases.published.contains(alias)),
                ];
                set_member(&mut aliases.local, alias.clone(), false);
                set_member(&mut aliases.published, alias.clone(), false);
                if aliases.canonical.as_deref() == Some(alias.as_str()) {
                    undo.push(Undo::Canonical(aliases.canonical.take()));
                }
                undo
            }
            AliasChange::Publish(alias, published) => {
                let was_published = aliases.published.contains(alias);
                set_member(&mut aliases.published, alias.clone(), *published);
                vec![Undo::Published(alias.clone(), was_published)]
            }
            AliasChange::SetMain(alias) => vec![Undo::Canonical(std::mem::replace(
                &mut aliases.canonical,
                alias.clone(),
            ))],
        }
    }

    /// The command that makes the change in the core.
    fn command(&self, request: RequestId, room: RoomId) -> Command {
        Command::Rooms(match self {
            AliasChange::Add(alias) => RoomsCmd::AddLocalAlias {
                request,
                room,
                alias: alias.clone(),
            },
            AliasChange::Remove(alias) => RoomsCmd::RemoveLocalAlias {
                request,
                room,
                alias: alias.clone(),
            },
            AliasChange::Publish(alias, published) => RoomsCmd::SetAliasPublished {
                request,
                room,
                alias: alias.clone(),
                published: *published,
            },
            AliasChange::SetMain(alias) => RoomsCmd::SetCanonicalAlias {
                request,
                room,
                alias: alias.clone(),
            },
        })
    }
}

/// Puts `item` in `list` if `present`, takes it out otherwise. Nothing moves when it is already so.
fn set_member(list: &mut Vec<String>, item: String, present: bool) {
    match (present, list.contains(&item)) {
        (true, false) => list.push(item),
        (false, true) => list.retain(|listed| *listed != item),
        _ => {}
    }
}

/// The full address for a typed `typed`: `#local:server`, with the `#` and the server optional.
/// A bare name gets the server of the own user. Without a usable address, the reason is returned.
fn full_alias(typed: &str, own_user: Option<&UserId>) -> Result<String, AliasError> {
    let body = typed.trim();
    let body = body.strip_prefix('#').unwrap_or(body);
    let (local, server) = match body.split_once(':') {
        Some((local, server)) => (local, Some(server)),
        None => (body, None),
    };
    if local.is_empty() || body.chars().any(char::is_whitespace) {
        return Err(AliasError::Invalid);
    }
    let server = match server {
        Some(server) if valid_server(server) => server.to_owned(),
        Some(_) => return Err(AliasError::Invalid),
        None => own_server(own_user).ok_or(AliasError::NoServer)?.to_owned(),
    };
    Ok(format!("#{local}:{server}"))
}

/// A server name, with an optional port: `host` or `host:port`.
fn valid_server(server: &str) -> bool {
    match server.split_once(':') {
        None => !server.is_empty(),
        Some((host, port)) => {
            !host.is_empty() && !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
        }
    }
}

/// The server of the own user, if it has one.
fn own_server(own_user: Option<&UserId>) -> Option<&str> {
    own_user?
        .as_str()
        .split_once(':')
        .map(|(_, server)| server)
        .filter(|server| !server.is_empty())
}

/// A text field that takes input only when `may` is true.
fn editable<'a>(field: TextField<'a, Message>, may: bool) -> TextField<'a, Message> {
    if may { field } else { field.disabled() }
}

/// The avatar, with the buttons to change and remove it.
fn avatar_row<'a>(settings: &Settings, may: bool, room: &RoomId) -> Element<'a, Message> {
    let tokens = theme::active();
    let avatar = Avatar::new(room.as_str(), settings.name.as_deref())
        .mxc(settings.avatar.as_ref())
        .size(64.0)
        .view();
    let mut buttons: Vec<Element<'a, Message>> = vec![
        button::secondary(
            &t!("w6-room-settings-avatar-change"),
            may.then_some(Message::PickAvatar),
        )
        .into(),
    ];
    if settings.has_avatar {
        buttons.push(
            button::destructive_secondary(
                &t!("w6-room-settings-avatar-remove"),
                may.then_some(Message::RemoveAvatar),
            )
            .into(),
        );
    }
    row![
        avatar,
        labelled(
            &tokens,
            t!("w6-room-settings-avatar"),
            row(buttons).spacing(tokens.space.x2).into(),
        ),
    ]
    .spacing(tokens.space.x4)
    .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind};

    use super::*;

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    fn alice() -> UserId {
        UserId::from("@alice:lattice.test")
    }

    fn settings(name: &str) -> RoomSettings {
        RoomSettings {
            room: room(),
            name: Some(name.to_owned()),
            topic: Some("Weekly".to_owned()),
            avatar: None,
            url_previews: false,
        }
    }

    fn aliases(local: &[&str], canonical: Option<&str>) -> RoomAliases {
        RoomAliases {
            room: room(),
            canonical: canonical.map(str::to_owned),
            published: Vec::new(),
            local: local.iter().map(|alias| (*alias).to_owned()).collect(),
        }
    }

    /// A tab whose two loads are answered with `aliases`.
    fn loaded_with(own_user: Option<UserId>, aliases: RoomAliases) -> State {
        let mut state = State::new(room(), own_user, false);
        let mut out = Vec::new();
        state.load(&mut out);
        for command in out {
            let event = match command {
                Command::Rooms(RoomsCmd::GetRoomSettings { request, .. }) => {
                    RoomsEvt::RoomSettings {
                        request,
                        settings: settings("Design review"),
                    }
                }
                Command::Rooms(RoomsCmd::GetAliases { request, .. }) => RoomsEvt::Aliases {
                    request,
                    aliases: aliases.clone(),
                },
                other => panic!("unexpected {other:?}"),
            };
            state.on_event(&Event::Rooms(event));
        }
        state
    }

    /// A tab with one main address, answered for `own_user`.
    fn loaded_state(own_user: Option<UserId>) -> State {
        loaded_with(
            own_user,
            aliases(&["#design:lattice.test"], Some("#design:lattice.test")),
        )
    }

    /// The request and the command of the single command in `out`.
    fn single(out: &[Command]) -> &Command {
        match out {
            [command] => command,
            other => panic!("expected one command, got {other:?}"),
        }
    }

    #[test]
    fn avatar_preview_shows_the_new_picture_and_keeps_the_drafts() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.set_avatar("image/png".to_owned(), vec![1, 2, 3], &mut out);
        let upload = match single(&out) {
            Command::Rooms(RoomsCmd::SetRoomAvatar { request, .. }) => *request,
            other => panic!("expected SetRoomAvatar, got {other:?}"),
        };
        state.update(Message::Name("Typed meanwhile".to_owned()), &mut Vec::new());

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request: upload }));
        let mut out = Vec::new();
        state.refresh_avatar(upload, &mut out);
        let read = match single(&out) {
            Command::Rooms(RoomsCmd::GetRoomSettings { request, .. }) => *request,
            other => panic!("expected GetRoomSettings, got {other:?}"),
        };
        let mut fresh = settings("Design review");
        fresh.avatar = Some(MxcUri::from("mxc://lattice.test/avatar"));
        state.on_event(&Event::Rooms(RoomsEvt::RoomSettings {
            request: read,
            settings: fresh,
        }));

        let loaded = state.settings.loaded().expect("the settings are loaded");
        assert!(loaded.has_avatar);
        assert_eq!(
            loaded.avatar,
            Some(MxcUri::from("mxc://lattice.test/avatar"))
        );
        assert_eq!(state.name_draft, "Typed meanwhile");
    }

    /// The answer of the core to `request` when it failed.
    fn failed(request: RequestId) -> Event {
        Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        }
    }

    fn name_of(state: &State) -> Option<&str> {
        state.settings.loaded().and_then(|s| s.name.as_deref())
    }

    fn topic_of(state: &State) -> Option<&str> {
        state.settings.loaded().and_then(|s| s.topic.as_deref())
    }

    #[test]
    fn load_queues_settings_and_aliases() {
        let mut state = State::new(room(), None, false);
        let mut out = Vec::new();

        state.load(&mut out);

        assert!(matches!(
            out.as_slice(),
            [
                Command::Rooms(RoomsCmd::GetRoomSettings { .. }),
                Command::Rooms(RoomsCmd::GetAliases { .. }),
            ]
        ));
    }

    #[test]
    fn space_general_hides_url_previews() {
        assert!(!State::new(room(), None, true).shows_url_previews());
        assert!(State::new(room(), None, false).shows_url_previews());
    }

    #[test]
    fn save_name_is_optimistic_and_reverts_on_error() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::Name("Renamed".to_owned()), &mut out);
        state.update(Message::SaveName, &mut out);

        let request = match single(&out) {
            Command::Rooms(RoomsCmd::SetRoomName {
                request,
                room: target,
                name,
            }) => {
                assert_eq!(target, &room());
                assert_eq!(name, "Renamed");
                *request
            }
            other => panic!("expected SetRoomName, got {other:?}"),
        };
        assert_eq!(name_of(&state), Some("Renamed"));

        state.on_event(&failed(request));

        assert_eq!(name_of(&state), Some("Design review"));
        assert_eq!(state.name_draft, "Renamed", "the draft stays as typed");
        assert!(state.failed);
    }

    #[test]
    fn save_name_is_off_while_the_name_is_saved() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        assert!(!state.name_changed());
        state.update(Message::SaveName, &mut out);
        assert!(out.is_empty(), "an unchanged name sent {out:?}");

        state.update(Message::Name("Design review ".to_owned()), &mut out);
        assert!(!state.name_changed(), "spaces around the same name");
        state.update(Message::SaveName, &mut out);
        assert!(out.is_empty(), "a name only trimmed sent {out:?}");
    }

    #[test]
    fn save_name_is_on_once_the_name_is_edited() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        state.update(Message::Name("Renamed".to_owned()), &mut out);
        assert!(state.name_changed());
        state.update(Message::SaveName, &mut out);

        assert!(matches!(
            single(&out),
            Command::Rooms(RoomsCmd::SetRoomName { name, .. }) if name == "Renamed"
        ));
    }

    #[test]
    fn save_name_is_off_again_once_saved() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::Name("Renamed".to_owned()), &mut out);
        state.update(Message::SaveName, &mut out);

        assert!(!state.name_changed(), "the saved name is the one shown");
        state.update(Message::SaveName, &mut out);
        assert_eq!(out.len(), 1, "a second save sent {out:?}");
    }

    #[test]
    fn save_topic_follows_the_topic_only() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        state.update(Message::Name("Renamed".to_owned()), &mut out);
        assert!(state.name_changed());
        assert!(!state.topic_changed(), "the name does not change the topic");
        state.update(Message::SaveTopic, &mut out);
        assert!(out.is_empty());

        state.update(Message::Topic("Daily".to_owned()), &mut out);
        assert!(state.topic_changed());
        state.update(Message::SaveTopic, &mut out);
        assert!(matches!(
            single(&out),
            Command::Rooms(RoomsCmd::SetRoomTopic { topic, .. }) if topic == "Daily"
        ));
    }

    #[test]
    fn save_is_off_before_the_settings_load() {
        let state = State::new(room(), None, false);

        assert!(!state.name_changed());
        assert!(!state.topic_changed());
    }

    #[test]
    fn two_changes_first_fails_keeps_second() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::Name("Renamed".to_owned()), &mut out);
        state.update(Message::SaveName, &mut out);
        state.update(Message::Topic("Daily".to_owned()), &mut out);
        state.update(Message::SaveTopic, &mut out);
        let (name, topic) = match out.as_slice() {
            [
                Command::Rooms(RoomsCmd::SetRoomName { request: name, .. }),
                Command::Rooms(RoomsCmd::SetRoomTopic { request: topic, .. }),
            ] => (*name, *topic),
            other => panic!("expected a name and a topic, got {other:?}"),
        };

        state.on_event(&failed(name));

        assert_eq!(name_of(&state), Some("Design review"));
        assert_eq!(topic_of(&state), Some("Daily"));

        state.on_event(&failed(topic));

        assert_eq!(topic_of(&state), Some("Weekly"));
    }

    #[test]
    fn two_names_first_fails_keeps_second() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::Name("First".to_owned()), &mut out);
        state.update(Message::SaveName, &mut out);
        state.update(Message::Name("Second".to_owned()), &mut out);
        state.update(Message::SaveName, &mut out);
        let (first, second) = match out.as_slice() {
            [
                Command::Rooms(RoomsCmd::SetRoomName { request: first, .. }),
                Command::Rooms(RoomsCmd::SetRoomName {
                    request: second, ..
                }),
            ] => (*first, *second),
            other => panic!("expected two names, got {other:?}"),
        };

        state.on_event(&failed(first));
        assert_eq!(name_of(&state), Some("Second"));

        state.on_event(&failed(second));
        assert_eq!(name_of(&state), Some("Design review"));
    }

    #[test]
    fn action_done_forgets_the_change() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::Topic("Daily".to_owned()), &mut out);
        state.update(Message::SaveTopic, &mut out);
        let request = match single(&out) {
            Command::Rooms(RoomsCmd::SetRoomTopic { request, .. }) => *request,
            other => panic!("expected SetRoomTopic, got {other:?}"),
        };

        state.on_event(&Event::Rooms(RoomsEvt::ActionDone { request }));
        state.on_event(&failed(request));

        assert_eq!(topic_of(&state), Some("Daily"));
        assert!(!state.failed);
    }

    #[test]
    fn url_previews_sends_the_new_value() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        state.update(Message::UrlPreviews(true), &mut out);

        assert!(matches!(
            single(&out),
            Command::Rooms(RoomsCmd::SetUrlPreviews { enabled: true, .. })
        ));
        assert!(state.settings.loaded().is_some_and(|s| s.url_previews));
    }

    #[test]
    fn avatar_upload_marks_the_room_and_sends_the_picture() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        state.set_avatar("image/png".to_owned(), vec![1, 2], &mut out);

        match single(&out) {
            Command::Rooms(RoomsCmd::SetRoomAvatar { mime, data, .. }) => {
                assert_eq!(mime, "image/png");
                assert_eq!(data, &[1, 2]);
            }
            other => panic!("expected SetRoomAvatar, got {other:?}"),
        }
        assert!(state.settings.loaded().is_some_and(|s| s.has_avatar));
    }

    #[test]
    fn add_alias_uses_own_server_for_a_bare_name() {
        let mut state = loaded_state(Some(alice()));
        let mut out = Vec::new();
        state.update(Message::AliasDraft("team".to_owned()), &mut out);

        state.update(Message::AddAlias, &mut out);

        match single(&out) {
            Command::Rooms(RoomsCmd::AddLocalAlias { alias, .. }) => {
                assert_eq!(alias, "#team:lattice.test");
            }
            other => panic!("expected AddLocalAlias, got {other:?}"),
        }
        assert!(state.alias_draft.is_empty(), "cleared once queued");
    }

    #[test]
    fn add_alias_without_server_sends_nothing() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(Message::AliasDraft("team".to_owned()), &mut out);

        state.update(Message::AddAlias, &mut out);

        assert!(out.is_empty());
        assert_eq!(state.alias_draft, "team", "the draft stays as typed");
        assert_eq!(state.alias_error, Some(AliasError::NoServer));
    }

    #[test]
    fn alias_rejects_empty_whitespace_and_colon() {
        for typed in ["", "   ", "te am", "team:", ":team", "te:am:x", "#"] {
            let mut state = loaded_state(Some(alice()));
            let mut out = Vec::new();
            state.update(Message::AliasDraft(typed.to_owned()), &mut out);

            state.update(Message::AddAlias, &mut out);

            assert!(out.is_empty(), "{typed:?} sent {out:?}");
            assert_eq!(state.alias_draft, typed, "the draft stays as typed");
            assert_eq!(state.alias_error, Some(AliasError::Invalid), "{typed:?}");
        }
    }

    #[test]
    fn full_alias_keeps_a_complete_address() {
        let alice = alice();
        assert_eq!(
            full_alias("#other:matrix.test", Some(&alice)),
            Ok("#other:matrix.test".to_owned())
        );
        assert_eq!(
            full_alias("other:matrix.test", Some(&alice)),
            Ok("#other:matrix.test".to_owned())
        );
        assert_eq!(full_alias("  ", Some(&alice)), Err(AliasError::Invalid));
    }

    #[test]
    fn set_main_and_publish_send_alias_commands() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();

        state.update(
            Message::SetMain(Some("#design:lattice.test".to_owned())),
            &mut out,
        );
        state.update(
            Message::Publish("#design:lattice.test".to_owned(), true),
            &mut out,
        );

        assert!(matches!(
            out.as_slice(),
            [
                Command::Rooms(RoomsCmd::SetCanonicalAlias { alias: Some(_), .. }),
                Command::Rooms(RoomsCmd::SetAliasPublished {
                    published: true,
                    ..
                }),
            ]
        ));
    }

    #[test]
    fn alias_error_restores_the_addresses() {
        let mut state = loaded_state(None);
        let mut out = Vec::new();
        state.update(
            Message::RemoveAlias("#design:lattice.test".to_owned()),
            &mut out,
        );
        let request = match single(&out) {
            Command::Rooms(RoomsCmd::RemoveLocalAlias { request, .. }) => *request,
            other => panic!("expected RemoveLocalAlias, got {other:?}"),
        };

        state.on_event(&failed(request));

        assert_eq!(state.aliases.loaded().map(|a| a.local.len()), Some(1));
        assert_eq!(
            state.aliases.loaded().and_then(|a| a.canonical.clone()),
            Some("#design:lattice.test".to_owned())
        );
    }

    #[test]
    fn alias_error_keeps_the_other_addresses_changes() {
        let mut state = loaded_with(None, aliases(&["#a:lattice.test", "#b:lattice.test"], None));
        let mut out = Vec::new();
        state.update(
            Message::Publish("#a:lattice.test".to_owned(), true),
            &mut out,
        );
        state.update(Message::RemoveAlias("#b:lattice.test".to_owned()), &mut out);
        let remove = match out.as_slice() {
            [
                Command::Rooms(RoomsCmd::SetAliasPublished { .. }),
                Command::Rooms(RoomsCmd::RemoveLocalAlias { request, .. }),
            ] => *request,
            other => panic!("expected publish and remove, got {other:?}"),
        };

        state.on_event(&failed(remove));

        let shown = state.aliases.loaded();
        assert_eq!(
            shown.map(|a| a.local.clone()),
            Some(vec![
                "#a:lattice.test".to_owned(),
                "#b:lattice.test".to_owned()
            ])
        );
        assert_eq!(
            shown.map(|a| a.published.clone()),
            Some(vec!["#a:lattice.test".to_owned()])
        );
    }
}

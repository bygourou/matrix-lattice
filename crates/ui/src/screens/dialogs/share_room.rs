//! Share room dialog (F54): the matrix.to link of a room, with a Copy link button that writes it to
//! the clipboard and then says Copied. The link names the room by its canonical alias when it has
//! one, else by its room ID with the servers the room is joined through (see
//! [`crate::permalink`]). The link is also drawn as a QR code once it is known. Social links are
//! not offered.
//!
//! The dialog never talks to the core. On open it queues a [`RoomsCmd::GetAliases`] for the
//! canonical alias; the app sends what [`State::take_outbox`] returns, and the answer comes back
//! to [`State::on_event`]. When the answer does not come (no core, or an error), the link names
//! the room by its ID. The app builds the dialog with [`State::dialog`], writes what
//! [`State::take_clipboard`] returns, and closes it on the [`Outcome`] it takes.

use crate::theme::fonts::text;
use iced::alignment::Vertical;
use iced::widget::{Column, Row, container, qr_code};
use iced::{Color, Element, Length};
use lattice_core::api::rooms::{RoomsCmd, RoomsEvt};
use lattice_core::api::{Command, Event, RequestId, RoomId};

use crate::permalink;
use crate::t;
use crate::theme;
use crate::widgets::modal::Dialog;
use crate::widgets::spinner;

/// Width of the dialog, in logical pixels.
const DIALOG_WIDTH: f32 = 480.0;

/// Side of the spinner shown while the link is created, in logical pixels.
const SPINNER_SIZE: f32 = 16.0;

/// Side of one module (square) of the QR code, in logical pixels.
const QR_CELL_SIZE: f32 = 4.0;

/// The room being shared, the link of it, and the copy asked for.
#[derive(Debug, Default)]
pub struct State {
    /// Whether the dialog is open.
    open: bool,
    /// The room shared.
    room: Option<RoomId>,
    /// The servers the room ID link names, in order.
    via: Vec<String>,
    /// The link, once known: from the canonical alias, or from the room ID when no answer comes.
    link: Option<String>,
    /// The QR code of the link, built once when the link is known (`None` when it could not be
    /// encoded).
    qr: Option<qr_code::Data>,
    /// The request of the alias lookup being asked (answered by `Aliases` or by an error).
    lookup: Option<RequestId>,
    /// Whether the link was copied.
    copied: bool,
    /// Commands waiting for the app to send them.
    outbox: Vec<Command>,
    /// The text waiting for the app to write it to the clipboard.
    clipboard: Option<String>,
    /// How the dialog ended, once it did.
    outcome: Option<Outcome>,
}

/// Dialog messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// Copy the link to the clipboard.
    Copy,
    /// Close the dialog.
    Close,
}

/// How the dialog ended; the app closes it on any outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Closed.
    Closed,
}

impl State {
    /// Opens the dialog on `room`, whose link names the servers `via` when it has no alias, and
    /// asks the core for the room's canonical alias.
    pub fn open(&mut self, room: RoomId, via: Vec<String>) {
        self.reset();
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::GetAliases {
            request,
            room: room.clone(),
        }));
        self.room = Some(room);
        self.via = via;
        self.lookup = Some(request);
        self.open = true;
        self.outcome = None;
    }

    /// Closes the dialog without an outcome (the app's session ended). A lookup still running is
    /// forgotten: its late answer is ignored.
    pub fn close(&mut self) {
        self.reset();
        self.outcome = None;
    }

    /// Closes the dialog and records that it was closed.
    pub fn cancel(&mut self) {
        if !self.open {
            return;
        }
        self.reset();
        self.outcome = Some(Outcome::Closed);
    }

    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the link was copied.
    pub fn copied(&self) -> bool {
        self.copied
    }

    /// The link the dialog shows, once known.
    pub fn link(&self) -> Option<&str> {
        self.link.as_deref()
    }

    /// Whether the dialog shows a QR code: the link is known and could be encoded.
    pub fn has_qr(&self) -> bool {
        self.qr.is_some()
    }

    /// Takes the commands the app must send.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the text the app must write to the clipboard, if a copy was asked.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clipboard.take()
    }

    /// Takes how the dialog ended, if it did.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// The core is not connected, so the lookup was not sent: the link names the room by its ID.
    pub fn send_failed(&mut self) {
        if self.lookup.take().is_some() {
            self.use_room_id_link();
        }
    }

    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        match message {
            Message::Copy => {
                if let Some(link) = self.link.clone() {
                    self.copied = true;
                    self.clipboard = Some(link);
                }
            }
            Message::Close => self.cancel(),
        }
    }

    /// Applies a core event: the answer to our lookup sets the link, and an error makes it the
    /// room ID link.
    pub fn on_event(&mut self, event: &Event) {
        if !self.open {
            return;
        }
        match event {
            Event::Rooms(RoomsEvt::Aliases { request, aliases }) if self.is_looking(*request) => {
                self.lookup = None;
                let link = self.room.as_ref().map(|room| {
                    permalink::room_link(room, aliases.canonical.as_deref(), &self.via)
                });
                if let Some(link) = link {
                    self.set_link(link);
                }
            }
            Event::Error {
                request: Some(request),
                ..
            } if self.is_looking(*request) => {
                self.lookup = None;
                self.use_room_id_link();
            }
            _ => {}
        }
    }

    /// The link, the Copy link button (Copied once it was copied) and Close. `wrap` turns the
    /// dialog's messages into the app's.
    pub fn dialog<'a, M: Clone + 'a>(
        &'a self,
        wrap: impl Fn(Message) -> M + Copy + 'a,
    ) -> Dialog<'a, M> {
        let label = if self.copied {
            t!("w11-share-room-copied")
        } else {
            t!("w6-actions-copy-link")
        };
        Dialog::new(t!("w11-share-room-title"), self.body().map(wrap))
            .secondary(t!("w5-action-close"), Some(wrap(Message::Close)))
            .primary(label, self.link.is_some().then(|| wrap(Message::Copy)))
            .close_button(true)
            .width(DIALOG_WIDTH)
    }

    /// Whether `request` is the lookup being asked.
    fn is_looking(&self, request: RequestId) -> bool {
        self.lookup == Some(request)
    }

    /// The link names the room by its ID, with the servers of the open room.
    fn use_room_id_link(&mut self) {
        let link = self
            .room
            .as_ref()
            .map(|room| permalink::room_link(room, None, &self.via));
        if let Some(link) = link {
            self.set_link(link);
        }
    }

    /// Sets the link shown and builds its QR code. Without a QR code (the link cannot be encoded)
    /// the dialog shows the link alone.
    fn set_link(&mut self, link: String) {
        self.qr = qr_code::Data::new(link.as_bytes()).ok();
        self.link = Some(link);
    }

    /// Clears the dialog and closes it. The outcome is left alone.
    fn reset(&mut self) {
        self.open = false;
        self.room = None;
        self.via.clear();
        self.link = None;
        self.qr = None;
        self.lookup = None;
        self.copied = false;
        self.clipboard = None;
    }

    /// The link of the room, or a spinner while it is not known.
    fn body(&self) -> Element<'_, Message> {
        let tokens = theme::active();
        let colors = &tokens.colors;
        let Some(link) = self.link.as_ref() else {
            return pending();
        };
        let mut body = Column::new()
            .width(Length::Fill)
            .spacing(tokens.space.x3)
            .push(
                text(link.as_str())
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary),
            );
        if let Some(data) = self.qr.as_ref() {
            // Dark modules on a light ground, whichever way the theme runs.
            let ink = colors.text_primary;
            let paper = colors.bg_canvas_default;
            let (cell, background) = if brightness(ink) < brightness(paper) {
                (ink, paper)
            } else {
                (paper, ink)
            };
            body = body.push(
                container(
                    qr_code(data)
                        .cell_size(QR_CELL_SIZE)
                        .style(move |_: &iced::Theme| qr_code::Style { cell, background }),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
            );
        }
        body.into()
    }
}

/// The body while the link is created: a spinner and what it waits for. The Copy link button is
/// off until then, and this line says why.
fn pending<'a>() -> Element<'a, Message> {
    let tokens = theme::active();
    Row::new()
        .spacing(tokens.space.x2)
        .align_y(Vertical::Center)
        .push(spinner::spinner_static(SPINNER_SIZE))
        .push(
            text(t!("w11-share-room-creating"))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_secondary),
        )
        .into()
}

/// The sum of the channels of a colour: a rough measure of how light it is.
fn brightness(color: Color) -> f32 {
    color.r + color.g + color.b
}

#[cfg(test)]
mod tests {
    use lattice_core::api::Area;
    use lattice_core::api::rooms::RoomAliases;

    use super::*;

    const ROOM: &str = "!design:lattice.test";

    /// The dialog open on the design room, linked through `lattice.test` and `other.test`.
    fn opened() -> State {
        let mut state = State::default();
        state.open(
            RoomId::from(ROOM),
            vec!["lattice.test".to_owned(), "other.test".to_owned()],
        );
        state
    }

    /// The lookup requests queued so far.
    fn lookups(state: &mut State) -> Vec<RequestId> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Rooms(RoomsCmd::GetAliases { request, room }) => {
                    assert_eq!(room, RoomId::from(ROOM));
                    Some(request)
                }
                _ => None,
            })
            .collect()
    }

    fn answer(request: RequestId, canonical: Option<&str>) -> Event {
        Event::Rooms(RoomsEvt::Aliases {
            request,
            aliases: RoomAliases {
                room: RoomId::from(ROOM),
                canonical: canonical.map(str::to_owned),
                published: Vec::new(),
                local: Vec::new(),
            },
        })
    }

    #[test]
    fn open_asks_for_the_aliases_of_the_room() {
        let mut state = opened();
        assert_eq!(lookups(&mut state).len(), 1);
        assert!(state.is_open());
        assert_eq!(state.link(), None, "the link waits for the answer");
    }

    #[test]
    fn alias_answer_gives_the_alias_link() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&answer(request, Some("#design:lattice.test")));
        assert_eq!(
            state.link(),
            Some("https://matrix.to/#/#design:lattice.test")
        );
    }

    #[test]
    fn room_without_alias_gives_the_id_link_with_via() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&answer(request, None));
        assert_eq!(
            state.link(),
            Some("https://matrix.to/#/!design:lattice.test?via=lattice.test&via=other.test")
        );
    }

    #[test]
    fn failed_lookup_gives_the_id_link() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert_eq!(
            state.link(),
            Some("https://matrix.to/#/!design:lattice.test?via=lattice.test&via=other.test")
        );
    }

    #[test]
    fn send_failed_gives_the_id_link() {
        let mut state = opened();
        let _ = lookups(&mut state);
        state.send_failed();
        assert!(state.link().is_some_and(|link| link.contains("!design")));
    }

    #[test]
    fn copy_writes_the_link_and_says_copied() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&answer(request, Some("#design:lattice.test")));
        assert!(!state.copied());

        state.update(Message::Copy);
        assert!(state.copied());
        assert_eq!(
            state.take_clipboard().as_deref(),
            Some("https://matrix.to/#/#design:lattice.test")
        );
        assert_eq!(state.take_clipboard(), None, "the text is written once");
    }

    #[test]
    fn copy_is_off_until_the_link_is_known() {
        let mut state = opened();
        state.update(Message::Copy);
        assert!(!state.copied());
        assert_eq!(state.take_clipboard(), None);
    }

    #[test]
    fn close_ends_the_dialog_with_an_outcome() {
        let mut state = opened();
        state.update(Message::Close);
        assert!(!state.is_open());
        assert_eq!(state.take_outcome(), Some(Outcome::Closed));
    }

    #[test]
    fn answer_after_close_is_ignored() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.close();
        state.on_event(&answer(request, Some("#design:lattice.test")));
        assert_eq!(state.link(), None);
    }

    #[test]
    fn qr_absent_before_link() {
        let mut state = opened();
        assert!(state.qr.is_none(), "no QR while the link is unknown");
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: lattice_core::api::ErrorKind::Network,
        });
        assert!(state.qr.is_some(), "the ID link gets its QR code");

        let mut closed = opened();
        closed.close();
        assert!(closed.qr.is_none(), "no QR once the dialog is closed");
    }

    #[test]
    fn qr_built_once_link_known() {
        let mut state = opened();
        let [request] = lookups(&mut state).try_into().expect("one lookup");
        state.on_event(&answer(request, Some("#design:lattice.test")));
        let built = state
            .qr
            .as_ref()
            .map(std::ptr::from_ref)
            .expect("QR built once the link is known");

        state.update(Message::Copy);
        let after_copy = state.qr.as_ref().map(std::ptr::from_ref);
        assert_eq!(after_copy, Some(built), "the QR code is not built again");
    }
}

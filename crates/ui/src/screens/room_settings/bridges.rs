//! Room settings tab "Bridges" (W11, F59c): the bridges of the room to other networks, one card
//! per bridge (protocol, channel, workspace, bridge bot and creator). The room is read with
//! [`RoomsCmd::GetModeration`] when the dialog opens; the same answer carries the server ACL,
//! which the Advanced tab shows. Avatars are not drawn yet.

use iced::widget::{column, container};
use iced::{Element, Length};
use lattice_core::api::rooms::{
    BridgeEntity, BridgeInfo, RoomModeration, RoomsCmd, RoomsEvt, ServerAcl,
};
use lattice_core::api::{Area, Command, Event, RequestId, RoomId};

use super::{Load, heading, line};
use crate::screens::extras::streamer;
use crate::t;
use crate::theme::{self, Tokens};

/// The Bridges tab: the room, and the moderation data as the core answered it.
#[derive(Debug)]
pub struct State {
    /// The room.
    room: RoomId,
    /// The bridges and the server ACL, as the core answered them.
    load: Load<RoomModeration>,
}

impl State {
    /// A tab for `room`, not loaded yet.
    pub fn new(room: RoomId) -> Self {
        Self {
            room,
            load: Load::Idle,
        }
    }

    /// Queues the load of the room's bridges and server ACL.
    pub fn load(&mut self, out: &mut Vec<Command>) {
        let request = RequestId::next();
        self.load = Load::Loading(request);
        out.push(Command::Rooms(RoomsCmd::GetModeration {
            request,
            room: self.room.clone(),
        }));
    }

    /// Keeps the answer to this tab's request, or its failure.
    pub fn on_event(&mut self, event: &Event) {
        match event {
            Event::Rooms(RoomsEvt::Moderation { request, info })
                if self.load.is_loading(*request) =>
            {
                self.load = Load::Loaded(info.clone());
            }
            Event::Error {
                area: Area::Rooms,
                request: Some(request),
                ..
            } if self.load.is_loading(*request) => {
                self.load = Load::Failed;
            }
            _ => {}
        }
    }

    /// The moderation data of the room, once loaded. The Advanced tab reads the server ACL here.
    pub fn moderation(&self) -> Option<&RoomModeration> {
        self.load.loaded()
    }

    /// The server ACL of the room, when it has one.
    pub fn server_acl(&self) -> Option<&ServerAcl> {
        self.moderation()
            .and_then(|moderation| moderation.server_acl.as_ref())
    }

    /// Renders the tab.
    pub fn view<'a, M: 'a>(&'a self) -> Element<'a, M> {
        let tokens = theme::active();
        match &self.load {
            Load::Idle | Load::Loading(_) => line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w11-room-bridges-loading"),
            ),
            Load::Failed => line(
                &tokens,
                tokens.colors.text_critical_primary,
                t!("w11-room-bridges-failed"),
            ),
            Load::Loaded(moderation) if moderation.bridges.is_empty() => line(
                &tokens,
                tokens.colors.text_secondary,
                t!("w6-room-settings-bridges-empty"),
            ),
            Load::Loaded(moderation) => {
                let mut items: Vec<Element<'a, M>> = vec![line(
                    &tokens,
                    tokens.colors.text_secondary,
                    t!("w11-room-bridges-description"),
                )];
                items.extend(
                    moderation
                        .bridges
                        .iter()
                        .map(|bridge| bridge_card(&tokens, bridge)),
                );
                column(items).spacing(tokens.space.x3).into()
            }
        }
    }
}

/// The card of one bridge: its protocol as the title, then the channel, the workspace, the bridge
/// bot and the creator when the event names them.
fn bridge_card<'a, M: 'a>(tokens: &Tokens, bridge: &BridgeInfo) -> Element<'a, M> {
    let mut items: Vec<Element<'a, M>> = vec![heading(tokens, entity_name(&bridge.protocol))];
    items.push(line(
        tokens,
        tokens.colors.text_primary,
        t!(
            "w11-room-bridges-channel",
            channel = shown_entity(&bridge.channel)
        ),
    ));
    if let Some(url) = &bridge.channel.url {
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            streamer::name(url).into_owned(),
        ));
    }
    if let Some(network) = &bridge.network {
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            t!(
                "w11-room-bridges-workspace",
                network = shown_entity(network)
            ),
        ));
    }
    if let Some(bot) = &bridge.bridgebot {
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            t!(
                "w11-room-bridges-bot",
                bot = streamer::name(bot.as_str()).into_owned()
            ),
        ));
    }
    if let Some(creator) = &bridge.creator {
        items.push(line(
            tokens,
            tokens.colors.text_secondary,
            t!(
                "w11-room-bridges-creator",
                creator = streamer::name(creator.as_str()).into_owned()
            ),
        ));
    }
    let background = tokens.colors.bg_subtle_secondary;
    container(column(items).spacing(tokens.space.x1))
        .width(Length::Fill)
        .padding(tokens.space.x4)
        .style(move |_| container::Style {
            background: Some(background.into()),
            ..container::Style::default()
        })
        .into()
}

/// The name of a protocol, network or channel, or its identifier when it has no name.
fn entity_name(entity: &BridgeEntity) -> String {
    entity.name.clone().unwrap_or_else(|| entity.id.clone())
}

/// The name of a channel or network as the tab shows it: masked in the streamer mode, since it
/// names the people's workspace. The protocol is not masked: it names no one.
fn shown_entity(entity: &BridgeEntity) -> String {
    streamer::name(&entity_name(entity)).into_owned()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::ErrorKind;
    use lattice_core::api::UserId;

    use super::*;

    #[test]
    fn channel_and_network_names_are_masked_in_streamer_mode() {
        use crate::widgets::avatar::set_streamer_mode;
        let channel = BridgeEntity {
            id: "#general".to_owned(),
            name: Some("General".to_owned()),
            avatar: None,
            url: None,
        };
        set_streamer_mode(false);
        assert_eq!(shown_entity(&channel), "General");
        set_streamer_mode(true);
        assert_eq!(shown_entity(&channel), streamer::MASK);
        set_streamer_mode(false);
    }

    fn room() -> RoomId {
        RoomId::from("!room:lattice.test")
    }

    fn entity(id: &str) -> BridgeEntity {
        BridgeEntity {
            id: id.to_owned(),
            name: None,
            avatar: None,
            url: None,
        }
    }

    fn moderation() -> RoomModeration {
        RoomModeration {
            room: room(),
            server_acl: None,
            bridges: vec![BridgeInfo {
                state_key: "org.example.bridge://irc/beta".to_owned(),
                bridgebot: Some(UserId::from("@ircbot:lattice.test")),
                creator: None,
                protocol: entity("irc"),
                network: None,
                channel: entity("#lattice-design:irc.example"),
            }],
        }
    }

    /// A tab for the room whose load is answered with `info`.
    fn loaded(info: RoomModeration) -> State {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = request_of(&out);
        state.on_event(&Event::Rooms(RoomsEvt::Moderation { request, info }));
        state
    }

    /// The request of the single command in `out`.
    fn request_of(out: &[Command]) -> RequestId {
        match out {
            [Command::Rooms(RoomsCmd::GetModeration { request, .. })] => *request,
            other => panic!("expected one GetModeration, got {other:?}"),
        }
    }

    #[test]
    fn bridges_load_sends_get_moderation() {
        let mut state = State::new(room());
        let mut out = Vec::new();

        state.load(&mut out);

        assert!(matches!(
            out.as_slice(),
            [Command::Rooms(RoomsCmd::GetModeration { room: target, .. })] if *target == room()
        ));
        assert!(matches!(state.load, Load::Loading(_)));
    }

    #[test]
    fn bridges_answer_fills_list() {
        let state = loaded(moderation());

        assert_eq!(state.moderation(), Some(&moderation()));
        assert!(state.server_acl().is_none());
    }

    #[test]
    fn bridges_error_marks_failed() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = request_of(&out);

        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(request),
            kind: ErrorKind::Forbidden,
        });

        assert!(matches!(state.load, Load::Failed));
        assert!(state.moderation().is_none());
    }

    #[test]
    fn bridges_other_request_ignored() {
        let mut state = State::new(room());
        let mut out = Vec::new();
        state.load(&mut out);
        let request = request_of(&out);
        let other = RequestId::next();
        assert_ne!(other, request);

        state.on_event(&Event::Rooms(RoomsEvt::Moderation {
            request: other,
            info: moderation(),
        }));
        state.on_event(&Event::Error {
            area: Area::Rooms,
            request: Some(other),
            kind: ErrorKind::Forbidden,
        });

        assert!(matches!(state.load, Load::Loading(pending) if pending == request));
    }
}

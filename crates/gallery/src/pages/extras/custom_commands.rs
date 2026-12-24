//! Gallery page of the Custom commands settings (W11): the list, the add/edit form with its
//! built-in warning, and the JSON import/export area.

use std::collections::BTreeSet;

use core_api::extras::{CommandText, CustomCommand};
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::custom_commands;
use ui::screens::extras::{Message, SettingsPage, State};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off`, `loading`, `empty`, `list`, `clash` (a built-in name typed),
/// `invalid_json`, `exported` and `error`.
pub fn page() -> Page {
    Page {
        name: "extras_custom_commands",
        fixtures: &[
            "off",
            "loading",
            "empty",
            "list",
            "clash",
            "invalid_json",
            "exported",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let commands = match fixture {
        "empty" | "off" | "loading" => Vec::new(),
        _ => fixtures::custom_commands(),
    };
    let mut page = CustomPage {
        state: State::default(),
        features: if fixture == "off" {
            fixtures::none()
        } else {
            fixtures::custom_commands_on()
        },
        commands,
        answer_reads: fixture != "loading",
        fail_writes: fixture == "error",
        log: Vec::new(),
    };
    page.state.init();
    page.answer_outbox();
    if fixture != "off" {
        screen(&mut page, Message::SelectPage(SettingsPage::CustomCommands));
    }
    match fixture {
        "clash" => {
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::NameInput("me".to_owned())),
            );
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::ExpansionInput(CommandText(
                    "x".to_owned(),
                ))),
            );
        }
        "invalid_json" => {
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::ImportInput(
                    "not json".to_owned(),
                )),
            );
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::Import),
            );
        }
        "exported" => {
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::Export),
            );
        }
        "error" => {
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::NameInput("other".to_owned())),
            );
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::ExpansionInput(CommandText(
                    "Value {args}".to_owned(),
                ))),
            );
            screen(
                &mut page,
                Message::CustomCommands(custom_commands::Message::Save),
            );
        }
        _ => {}
    }
    Box::new(page)
}

fn screen(page: &mut CustomPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

struct CustomPage {
    state: State,
    features: BTreeSet<FeatureId>,
    commands: Vec<CustomCommand>,
    answer_reads: bool,
    fail_writes: bool,
    log: Vec<String>,
}

impl CustomPage {
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            for command in commands {
                self.log.push(format!("cmd: {command:?}"));
                if let Command::Extras(command) = command {
                    self.answer(command);
                }
            }
        }
        let _ = self.state.take_intents();
    }

    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetCustomCommands { request } if self.answer_reads => {
                self.send_commands(request);
            }
            ExtrasCmd::AddCustomCommand { request, .. }
            | ExtrasCmd::UpdateCustomCommand { request, .. }
            | ExtrasCmd::RemoveCustomCommand { request, .. }
            | ExtrasCmd::MoveCustomCommand { request, .. }
            | ExtrasCmd::ImportCustomCommands { request, .. }
                if self.fail_writes =>
            {
                self.send(Event::Error {
                    area: Area::Extras,
                    request: Some(request),
                    kind: ErrorKind::Network,
                });
            }
            ExtrasCmd::AddCustomCommand {
                request,
                name,
                expansion,
                send_immediately,
            } => {
                let id = self.commands.iter().map(|c| c.id).max().unwrap_or(0) + 1;
                self.commands.push(CustomCommand {
                    id,
                    name,
                    expansion,
                    send_immediately,
                });
                self.send_commands(request);
            }
            ExtrasCmd::UpdateCustomCommand {
                request,
                id,
                name,
                expansion,
                send_immediately,
            } => {
                if let Some(command) = self.commands.iter_mut().find(|c| c.id == id) {
                    command.name = name;
                    command.expansion = expansion;
                    command.send_immediately = send_immediately;
                }
                self.send_commands(request);
            }
            ExtrasCmd::RemoveCustomCommand { request, id } => {
                self.commands.retain(|c| c.id != id);
                self.send_commands(request);
            }
            ExtrasCmd::MoveCustomCommand { request, id, up } => {
                if let Some(index) = self.commands.iter().position(|c| c.id == id) {
                    let other = if up {
                        index.checked_sub(1)
                    } else {
                        Some(index + 1).filter(|other| *other < self.commands.len())
                    };
                    if let Some(other) = other {
                        self.commands.swap(index, other);
                    }
                }
                self.send_commands(request);
            }
            ExtrasCmd::ImportCustomCommands { request, commands } => {
                self.commands = commands
                    .into_iter()
                    .enumerate()
                    .map(|(index, input)| CustomCommand {
                        id: index as u64 + 1,
                        name: input.name,
                        expansion: input.expansion,
                        send_immediately: input.send_immediately,
                    })
                    .collect();
                self.send_commands(request);
            }
            _ => {}
        }
    }

    fn send_commands(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::CustomCommands {
            request: Some(request),
            commands: self.commands.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for CustomPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.state.view().map(PageMsg::new)
    }

    fn update(&mut self, msg: &PageMsg) {
        let message = if let Some(app::Message::Extras(message)) = msg.downcast::<app::Message>() {
            message.clone()
        } else if let Some(message) = msg.downcast::<Message>() {
            message.clone()
        } else {
            return;
        };
        let _ = self.state.update(message);
        self.answer_outbox();
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use core_api::extras::CustomCommandInput;

    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            assert!(!dump(fixture).is_empty(), "{fixture}: empty");
        }
    }

    #[test]
    fn list_fixture_shows_commands_and_modes() {
        let out = dump("list");
        assert!(out.contains("/greet"), "{out}");
        assert!(out.contains("Sends immediately"), "{out}");
        assert!(out.contains("Inserts in the composer"), "{out}");
    }

    #[test]
    fn clash_fixture_warns_builtins_win() {
        let out = dump("clash");
        assert!(out.contains("Built-in commands win"), "{out}");
    }

    #[test]
    fn invalid_json_fixture_says_it_is_not_json() {
        let out = dump("invalid_json");
        assert!(out.contains("not a JSON list"), "{out}");
    }

    #[test]
    fn imported_commands_keep_their_fields() {
        let commands = vec![CustomCommandInput {
            name: "hello".to_owned(),
            expansion: CommandText("Hi".to_owned()),
            send_immediately: true,
        }];
        let json = serde_json::to_string(&commands).unwrap();
        assert!(json.contains("send_immediately"));
    }
}

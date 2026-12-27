//! Gallery page of the incoming call toast (W8, task 8.4c): a direct message video ring and a group
//! voice notification, shown as the shell shows them. The page keeps the shell state: a toast's
//! close button and its actions are applied to it, and the actions the toasts carry are logged.
//! Nothing answers them: no core, no ringtone. Fixtures are plain data; no network, no audio.

use core_api::{CryptoEvt, Event, RoomsEvt};
use iced::Element;
use iced::widget::text;
use ui::app::{self, IncomingAction};
use ui::screens::call::IncomingCall;
use ui::screens::shell::{Message, Panes, State};

use crate::fixtures::call as fixtures;
use crate::fixtures::screens::shell as shell_fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The gallery's own user, in the user menu.
const OWN_USER: &str = "@em:example.org";
/// The gallery's own display name, in the user menu.
const OWN_NAME: &str = "Em";

/// The page, with fixtures `default` (the direct message ring and the group notification),
/// `dm_video` (the ring alone) and `group_voice` (the notification alone).
pub fn page() -> Page {
    Page {
        name: "call-incoming",
        fixtures: &["default", "dm_video", "group_voice"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    state.init();
    // The fixture is already loaded: the first queries are not logged.
    let _ = state.take_outbox();
    state.on_event(&Event::Rooms(RoomsEvt::SyncState(shell_fixtures::sync(
        "default",
    ))));
    state.on_event(&Event::Crypto(CryptoEvt::Status(shell_fixtures::crypto(
        "default",
    ))));
    if fixture != "group_voice" {
        push_call(&mut state, 1, &fixtures::dm_video_ring());
    }
    if fixture != "dm_video" {
        push_call(&mut state, 2, &fixtures::group_voice_notice());
    }
    Box::new(IncomingPage {
        state,
        log: Vec::new(),
    })
}

/// Shows the toast of `call` with the toast id `id`, its Join and Decline answers as the app
/// sends them.
fn push_call(state: &mut State, id: u64, call: &IncomingCall) {
    let answer = |action: IncomingAction| {
        app::Message::ToastAction(id, Box::new(app::Message::IncomingCall(action)))
    };
    let join = answer(IncomingAction::Join(call.clone()));
    let decline = answer(IncomingAction::Decline(call.clone()));
    state.push_toast(ui::screens::call::incoming::toast(id, call, join, decline));
}

/// The page: the shell screen, its messages wrapped as [`PageMsg`], and the log of the actions.
struct IncomingPage {
    state: State,
    /// Actions and commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for IncomingPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let panes = Panes {
            space_bar_slots: Vec::new(),
            user_menu: self.state.user_menu::<app::Message>(
                OWN_USER,
                Some(OWN_NAME),
                None,
                ui::screens::shell::AccountsMenu::default(),
                Vec::new(),
                Vec::new(),
            ),
            room_list: text("room list").into(),
            tabs: None,
            room: text("room").into(),
            right_panel: None,
        };
        self.state.view(panes).map(PageMsg::new)
    }

    /// Applies a shell message, or closes the toast of an action (the action is logged, as the app
    /// would answer it). The commands the shell queued are logged too.
    fn update(&mut self, msg: &PageMsg) {
        match msg.downcast::<app::Message>() {
            Some(app::Message::Shell(message)) => {
                // The drag's follow-up task is not run: the gallery has no runtime.
                let _ = self.state.update(message.clone());
            }
            Some(app::Message::ToastAction(id, action)) => {
                let _ = self.state.update(Message::DismissToast(*id));
                self.log.push(format!("action: {action:?}"));
            }
            _ => return,
        }
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(out.contains("room list"), "{fixture} has no panes:\n{out}");
        }
    }

    #[test]
    fn default_shows_the_ring_and_the_notification() {
        let out = dump("default");
        for wanted in [
            "Incoming video call from alice",
            "Voice call started in Design review",
        ] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }

    #[test]
    fn dm_video_shows_only_the_ring() {
        let out = dump("dm_video");
        assert!(out.contains("Incoming video call from alice"), "{out}");
        assert!(!out.contains("Design review"), "{out}");
    }

    #[test]
    fn group_voice_shows_only_the_notification() {
        let out = dump("group_voice");
        assert!(out.contains("Voice call started in Design review"), "{out}");
        assert!(!out.contains("alice"), "{out}");
    }

    #[test]
    fn toasts_show_join_and_decline() {
        let out = dump("dm_video");
        for wanted in ["Join", "Decline"] {
            assert!(out.contains(wanted), "{wanted} missing from:\n{out}");
        }
    }
}

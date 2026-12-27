//! Gallery page of the lock screen (17.12). The page keeps the screen state and answers what it asks
//! as the app would: every passcode is wrong. No network, no keyring.

use std::time::Duration;

use core_api::app_lock::{LockError, Passcode};
use iced::widget::{Space, container};
use iced::{Background, Element, Length, Radians, gradient};
use ui::screens::app_lock::{ActiveCall, Cover, Intent, Message, State};

use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `locked` (default), `wrong` (a wrong passcode), `wait` (too many wrong
/// ones), `ringing` (a call comes in), `call_mic_on` and `call_mic_off` (a call in progress with
/// its microphone on or off), `call_connecting` (a call being joined), `picture` (a theme with a background), `forgot` (the confirmation),
/// `forgot_failed` (the erase could not start), `keyring` (the keyring cannot be read), `damaged`
/// (the verifier is gone), `checking` and `erasing`.
pub fn page() -> Page {
    Page {
        name: "app_lock",
        fixtures: &[
            "locked",
            "wrong",
            "wait",
            "ringing",
            "call_mic_on",
            "call_mic_off",
            "call_connecting",
            "picture",
            "forgot",
            "forgot_failed",
            "keyring",
            "damaged",
            "checking",
            "erasing",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let mut state = State::default();
    let wrong = |secs| LockError::Wrong {
        wait: Duration::from_secs(secs),
    };
    match fixture {
        "wrong" => state.refused(wrong(0)),
        // A long time: the shown one must not depend on how fast the page renders.
        "wait" => state.refused(wrong(900)),
        "forgot" | "forgot_failed" => {
            let _ = state.update(Message::Forgot);
        }
        _ => {
            let _ = state.update(Message::Typed(Passcode::new("1234".to_owned())));
        }
    }
    if fixture == "forgot_failed" {
        state.erase_failed();
    }
    let cover = match fixture {
        "keyring" => Cover::Keyring,
        "damaged" => Cover::Damaged,
        "checking" => Cover::Checking,
        "erasing" => Cover::Erasing,
        _ => Cover::Locked,
    };
    let call = match fixture {
        "call_mic_on" => Some(ActiveCall {
            mic_muted: false,
            connecting: false,
        }),
        "call_mic_off" => Some(ActiveCall {
            mic_muted: true,
            connecting: false,
        }),
        "call_connecting" => Some(ActiveCall {
            mic_muted: false,
            connecting: true,
        }),
        _ => None,
    };
    Box::new(AppLockPage {
        state,
        cover,
        ringing: fixture == "ringing",
        call,
        picture: fixture == "picture",
        log: Vec::new(),
    })
}

struct AppLockPage {
    state: State,
    cover: Cover,
    ringing: bool,
    call: Option<ActiveCall>,
    picture: bool,
    /// What the screen asked for since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// Stands in for the background of a custom theme.
fn backdrop<'a>() -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_| {
            let colors = &ui::theme::active().colors;
            let gradient = gradient::Linear::new(Radians(2.4))
                .add_stop(0.0, colors.bg_critical_primary)
                .add_stop(1.0, colors.bg_accent_rest);
            container::Style::default().background(Background::Gradient(gradient.into()))
        })
        .into()
}

impl PageView for AppLockPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let picture = self.picture.then(backdrop);
        container(
            self.state
                .view(self.cover, self.ringing, self.call, picture)
                .map(PageMsg::new),
        )
        .height(640.0)
        .into()
    }

    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        let Some(intent) = self.state.take_intent() else {
            return;
        };
        self.log.push(format!("intent: {intent:?}"));
        match intent {
            Intent::Unlock(_) => self.state.refused(LockError::Wrong {
                wait: Duration::ZERO,
            }),
            Intent::Erase => self.cover = Cover::Erasing,
            Intent::Silence => self.ringing = false,
            Intent::MuteMic => {
                if let Some(call) = &mut self.call {
                    call.mic_muted = true;
                }
            }
            Intent::HangUp => self.call = None,
            Intent::Reload => {}
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

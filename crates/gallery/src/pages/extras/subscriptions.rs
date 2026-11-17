//! Gallery page of the message subscriptions (W10.10b). The page keeps the screen state: its
//! messages (the space bar buttons, the dialogs, the settings rows) are applied to it, and the
//! commands the screen queues are answered by a fake core that keeps the subscriptions and their
//! matches, as the app would answer them. The page shows the part of the screen its fixture
//! names: the space bar's buttons in the bar's width, the dialog's body, or the settings page.
//! Fixtures are plain `lattice_core::api` data; no network.

use std::collections::BTreeSet;

use iced::widget::{column, container};
use iced::{Element, Length};
use lattice_core::api::extras::{Subscription, SubscriptionMatch, SubscriptionWord};
use lattice_core::api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};
use ui::screens::extras::{Message, SettingsPage, State, settings, subscriptions};

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// Width of the space bar, in logical pixels.
const BAR_WIDTH: f32 = 68.0;

/// Width of a dialog's body and of the settings page, in logical pixels: the default width of a
/// modal.
const DIALOG_WIDTH: f32 = 480.0;

/// The page, with fixtures `off` (the feature is off: no button), `buttons` (3 subscriptions, one
/// with 120 new matches), `page` (the matches of a subscription, one with a long body), `empty`
/// (a subscription with no match yet), `loading` (the matches of a subscription still awaited),
/// `add` (the add dialog with a word), `add_invalid` (the add dialog after an empty word was
/// submitted), `settings` (the Subscriptions settings page) and `error` (the settings page after
/// the list read was refused).
pub fn page() -> Page {
    Page {
        name: "extras_subscriptions",
        fixtures: &[
            "off",
            "buttons",
            "page",
            "empty",
            "loading",
            "add",
            "add_invalid",
            "settings",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

/// What the page shows.
#[derive(Clone, Copy)]
enum Shown {
    /// The space bar's column of subscription buttons.
    SpaceBar,
    /// The dialog's body: the matches of a subscription, or the add dialog.
    Dialog,
    /// The Subscriptions settings page.
    Settings,
}

/// The page for `fixture`, with the screen set up as the app sets it after login, then the
/// fixture's messages applied.
fn new_page(fixture: &str) -> SubscriptionsPage {
    let mut page = SubscriptionsPage {
        state: State::default(),
        features: fixtures::subscriptions_on(),
        stored: fixtures::subscriptions_some(),
        matches: fixtures::subscription_matches_some(),
        fail_writes: false,
        fail_reads: false,
        hold_matches: false,
        shown: Shown::SpaceBar,
        log: Vec::new(),
    };
    match fixture {
        "off" => page.features = fixtures::none(),
        "page" | "buttons" => {}
        "empty" => {
            page.matches = fixtures::subscription_matches_none();
            page.shown = Shown::Dialog;
        }
        "loading" | "add" | "add_invalid" => page.shown = Shown::Dialog,
        "settings" => page.shown = Shown::Settings,
        "error" => {
            page.fail_reads = true;
            page.shown = Shown::Settings;
        }
        _ => {}
    }
    page.state.init();
    page.answer_outbox();
    match fixture {
        "page" => {
            page.shown = Shown::Dialog;
            let _ = page.state.update(Message::OpenSubscription(1));
        }
        "empty" => {
            let _ = page.state.update(Message::OpenSubscription(3));
        }
        // The matches read stays unanswered: the dialog shows the loading line.
        "loading" => {
            page.hold_matches = true;
            let _ = page.state.update(Message::OpenSubscription(1));
        }
        "add" => {
            let _ = page.state.update(Message::OpenAddSubscription(RoomId::from(
                "!general:example.org",
            )));
            let _ = page
                .state
                .update(Message::SubscriptionWordInput(SubscriptionWord(
                    "rust".to_owned(),
                )));
        }
        // An empty word is refused: the dialog shows why, and nothing is sent.
        "add_invalid" => {
            let _ = page.state.update(Message::OpenAddSubscription(RoomId::from(
                "!general:example.org",
            )));
            let _ = page
                .state
                .update(Message::SubscriptionWordInput(SubscriptionWord(
                    String::new(),
                )));
            let _ = page.state.update(Message::SubmitSubscription);
        }
        "settings" | "error" => {
            let _ = page
                .state
                .update(Message::SelectPage(SettingsPage::Subscriptions));
        }
        _ => {}
    }
    page.answer_outbox();
    page
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct SubscriptionsPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The subscriptions the fake core stores for the account, in creation order.
    stored: Vec<Subscription>,
    /// The matches the fake core finds for any subscription it stores.
    matches: Vec<SubscriptionMatch>,
    /// Whether the fake core refuses the adds and removes.
    fail_writes: bool,
    /// Whether the fake core refuses the list reads.
    fail_reads: bool,
    /// Whether the fake core leaves the matches reads unanswered, as while the core is still
    /// searching.
    hold_matches: bool,
    /// What the page shows.
    shown: Shown,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl SubscriptionsPage {
    /// Answers the commands the screen queued, the way the core would: reads give the stored
    /// subscriptions and matches, an add or a remove answers with the list after the change, and
    /// marking seen clears the new count. When `fail_writes` is set, adds and removes are refused.
    fn answer_outbox(&mut self) {
        // An answer can queue a command (a refetch): answer until nothing is left.
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            self.answer_commands(commands);
        }
    }

    /// Answers one batch of commands.
    fn answer_commands(&mut self, commands: Vec<Command>) {
        for command in commands {
            self.log.push(format!("cmd: {command:?}"));
            let Command::Extras(command) = command else {
                continue;
            };
            match command {
                ExtrasCmd::GetFeatures { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::Features {
                        request: Some(request),
                        enabled: self.features.iter().copied().collect(),
                    }));
                }
                ExtrasCmd::GetHiddenRooms { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
                        request: Some(request),
                        rooms: Vec::new(),
                    }));
                }
                ExtrasCmd::GetSubscriptions { request } => {
                    if self.fail_reads {
                        self.refuse(request);
                    } else {
                        self.answer_list(request);
                    }
                }
                ExtrasCmd::AddSubscription {
                    request,
                    room,
                    word,
                    days,
                } => {
                    if self.fail_writes {
                        self.refuse(request);
                    } else {
                        let id = self.stored.iter().map(|sub| sub.id).max().unwrap_or(0) + 1;
                        self.stored.push(Subscription {
                            id,
                            room_name: room.as_str().to_owned(),
                            room,
                            word,
                            days,
                            total: 0,
                            new: 0,
                        });
                        self.answer_list(request);
                    }
                }
                ExtrasCmd::RemoveSubscription { request, id } => {
                    if self.fail_writes {
                        self.refuse(request);
                    } else {
                        self.stored.retain(|sub| sub.id != id);
                        self.answer_list(request);
                    }
                }
                ExtrasCmd::MarkSubscriptionSeen { request, id } => {
                    for sub in self.stored.iter_mut().filter(|sub| sub.id == id) {
                        sub.new = 0;
                    }
                    self.answer_list(request);
                }
                ExtrasCmd::GetSubscriptionMatches { .. } if self.hold_matches => {}
                ExtrasCmd::GetSubscriptionMatches { request, id } => {
                    self.state
                        .on_event(&Event::Extras(ExtrasEvt::SubscriptionMatches {
                            request,
                            id,
                            matches: self.matches.clone(),
                        }));
                }
                _ => {}
            }
        }
    }

    /// Sends the stored subscriptions to the screen as the answer to `request`.
    fn answer_list(&mut self, request: RequestId) {
        self.state
            .on_event(&Event::Extras(ExtrasEvt::Subscriptions {
                request: Some(request),
                subscriptions: self.stored.clone(),
            }));
    }

    /// Sends the core's refusal of `request` to the screen.
    fn refuse(&mut self, request: RequestId) {
        self.state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }
}

impl PageView for SubscriptionsPage {
    /// The part of the screen the fixture names, in its width.
    fn view(&self) -> Element<'_, PageMsg> {
        match self.shown {
            Shown::SpaceBar => {
                let slot: Element<'_, Message> = match subscriptions::space_bar(&self.state) {
                    Some(element) => element,
                    None => column![].into(),
                };
                container(slot.map(PageMsg::new))
                    .width(Length::Fixed(BAR_WIDTH))
                    .into()
            }
            Shown::Dialog => {
                let body: Element<'_, Message> = self.state.overlay_view();
                container(body.map(PageMsg::new))
                    .width(Length::Fixed(DIALOG_WIDTH))
                    .into()
            }
            Shown::Settings => {
                let body: Element<'_, Message> = settings::view(&self.state);
                container(body.map(PageMsg::new))
                    .width(Length::Fixed(DIALOG_WIDTH))
                    .into()
            }
        }
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.state.update(message.clone());
        self.answer_outbox();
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
    fn off_shows_no_subscription_button() {
        let out = dump("off");
        assert!(!out.contains("120"), "{out}");
        assert!(!out.contains("rust"), "{out}");
    }

    #[test]
    fn buttons_show_one_per_subscription_with_its_new_count() {
        let out = dump("buttons");
        assert!(out.contains("120"), "{out}");
        let page = new_page("buttons");
        assert_eq!(page.state.subscriptions().len(), 3);
    }

    #[test]
    fn page_titles_the_dialog_and_lists_the_matches_newest_first() {
        let page = new_page("page");
        assert_eq!(page.state.overlay_title(), "rust in Design");
        let out = dump("page");
        assert!(out.contains("Jump"), "{out}");
        assert!(out.contains("Rust workshop notes:"), "{out}");
        assert!(out.contains("the whole team"), "{out}");
        assert!(out.contains("@marc:example.org"), "{out}");
        let newest = out.find("borrow checker").expect("newest match");
        let oldest = out.find("new service").expect("oldest match");
        assert!(newest < oldest, "{out}");
    }

    #[test]
    fn page_marks_the_subscription_seen() {
        let mut page = new_page("page");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("MarkSubscriptionSeen")),
            "{log:?}"
        );
        assert_eq!(page.state.find_subscription(1).map(|sub| sub.new), Some(0));
    }

    #[test]
    fn empty_says_no_messages_match_yet() {
        let out = dump("empty");
        assert!(out.contains("No messages match yet"), "{out}");
        assert!(!out.contains("Jump"), "{out}");
    }

    #[test]
    fn add_shows_the_word_and_the_look_back_fields() {
        let out = dump("add");
        assert!(out.contains("rust"), "{out}");
        assert!(out.contains("Look back (days)"), "{out}");
        assert!(out.contains("Subscribe"), "{out}");
        assert!(!out.contains("Enter a word"), "{out}");
    }

    #[test]
    fn add_invalid_says_what_is_wrong_and_sends_nothing() {
        let mut page = new_page("add_invalid");
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(
            out.contains("Enter a word of 1 to 100 characters."),
            "{out}"
        );
        assert!(
            !page
                .take_log()
                .iter()
                .any(|line| line.contains("AddSubscription")),
            "an invalid word must not reach the core"
        );
    }

    #[test]
    fn a_refused_add_shows_the_failure_and_keeps_the_dialog() {
        let mut page = new_page("add");
        page.fail_writes = true;
        let msg = PageMsg::new(Message::SubmitSubscription);
        page.update(&msg);
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("Could not add the subscription"), "{out}");
        assert!(out.contains("Subscribe"), "{out}");
    }

    #[test]
    fn settings_lists_each_subscription_with_its_remove_button() {
        let out = dump("settings");
        assert!(out.contains("Subscriptions"), "{out}");
        assert!(out.contains("rust"), "{out}");
        assert!(out.contains("Design"), "{out}");
        assert!(out.contains("7 days"), "{out}");
        assert!(out.contains("Remove"), "{out}");
        assert!(out.contains("Add one from a room's menu."), "{out}");
    }

    #[test]
    fn remove_queues_the_command_and_drops_the_row() {
        let mut page = build("settings");
        let msg = PageMsg::new(Message::RemoveSubscription(1));
        page.update(&msg);
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("RemoveSubscription")),
            "{log:?}"
        );
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("rust"), "{out}");
        assert!(!out.contains("Design"), "{out}");
        assert!(out.contains("release"), "{out}");
    }

    fn stored_subscription(id: u64) -> Subscription {
        Subscription {
            id,
            room: RoomId::from("!a:example.org"),
            room_name: "Room".to_owned(),
            word: SubscriptionWord(format!("word{id}")),
            days: 7,
            total: 0,
            new: 0,
        }
    }

    #[test]
    fn error_says_the_subscriptions_could_not_be_loaded() {
        let out = dump("error");
        assert!(
            out.contains("Could not load your subscriptions. Try again."),
            "{out}"
        );
        assert!(!out.contains("release"), "{out}");
    }

    #[test]
    fn loading_says_loading_and_not_that_nothing_matches() {
        let out = dump("loading");
        assert!(out.contains("Loading…"), "{out}");
        assert!(!out.contains("No messages match yet"), "{out}");
    }

    #[test]
    fn a_refused_remove_shows_the_failure_and_keeps_the_row() {
        let mut page = new_page("settings");
        page.fail_writes = true;
        page.update(&PageMsg::new(Message::RemoveSubscription(1)));
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(
            out.contains("Could not remove the subscription. Try again."),
            "{out}"
        );
        assert!(out.contains("rust"), "{out}");
    }

    #[test]
    fn open_in_settings_opens_the_subscription_matches() {
        let mut page = new_page("settings");
        page.update(&PageMsg::new(Message::OpenSubscription(2)));
        assert_eq!(page.state.overlay_title(), "release in General");
    }

    #[test]
    fn more_than_eight_subscriptions_count_the_others_on_the_space_bar() {
        let mut page = new_page("buttons");
        page.stored.extend((4..=9).map(stored_subscription));
        page.state.init();
        page.answer_outbox();
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("+1"), "{out}");
    }
}

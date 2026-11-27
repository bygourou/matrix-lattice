//! Gallery page of the overlays (W5.3c): a modal dialog, toasts and tab bars over a base view.
//! The page keeps what the user did: the open dialog (closed by its buttons or the scrim), the
//! toasts (removed by their close buttons) and the selected tab. Fixtures are plain data (see
//! `fixtures::widgets::overlays_dialogs`); no network.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};
use ui::theme;
use ui::widgets::modal::{Dialog, modal};
use ui::widgets::tabs::{Tab, tabs, vertical};
use ui::widgets::toast::{Toast, Toasts, overlay};

use crate::fixtures::widgets::overlays_dialogs::{Overlays, overlays};
use crate::registry::{Page, PageMsg, PageView};

/// Width of the vertical tab list (px).
const SIDEBAR_WIDTH: f32 = 200.0;

/// Height of the stage the overlays sit over (px). The gallery sizes a page to its content, so
/// the stage needs a height of its own, or the dialog would be centred in the base's height.
const STAGE_HEIGHT: f32 = 560.0;

/// The page, with fixtures `dialog` (default), `dialog_destructive`, `toasts`, `tabs` and
/// `long` (a very long dialog, six toasts and twelve tabs).
pub fn page() -> Page {
    Page {
        name: "overlays_dialogs",
        fixtures: &["dialog", "dialog_destructive", "toasts", "tabs", "long"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let spec = overlays(fixture);
    let mut toasts = Toasts::new(Msg::Dismiss);
    for (id, toast) in (0_u64..).zip(&spec.toasts) {
        let mut built = Toast::new(id, toast.kind, toast.text);
        for label in toast.actions {
            built = built.action(*label, Msg::ToastAction(id, label));
        }
        toasts.push(built);
    }
    Box::new(OverlaysPage {
        dialog_open: spec.dialog.is_some(),
        spec,
        toasts,
        selected: 0,
        log: Vec::new(),
    })
}

/// A message of the page, as its controls send it.
#[derive(Debug, Clone)]
enum Msg {
    /// The primary button of the dialog.
    Confirm,
    /// The secondary button, the close button or the scrim: the dialog is closed.
    Cancel,
    /// A tab was chosen, by its index.
    Tab(usize),
    /// The close button of a toast.
    Dismiss(u64),
    /// An action button of a toast: the toast's id, then the button's label.
    ToastAction(u64, &'static str),
}

/// The page: the fixture, and what the user did with it.
struct OverlaysPage {
    spec: Overlays,
    dialog_open: bool,
    toasts: Toasts<Msg>,
    selected: usize,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl PageView for OverlaysPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let spacing = theme::active().space.x4;
        let items: Vec<Tab<'_, usize>> = self
            .spec
            .tabs
            .iter()
            .enumerate()
            .map(|(index, spec)| Tab::new(index, spec.label, spec.icon).enabled(spec.enabled))
            .collect();
        let selected_label = items.get(self.selected).map_or("none", |item| item.label);

        let bar = scrollable(tabs(&items, &self.selected, Msg::Tab)).direction(
            scrollable::Direction::Horizontal(scrollable::Scrollbar::default()),
        );
        let sidebar = container(vertical(&items, &self.selected, Msg::Tab)).width(SIDEBAR_WIDTH);
        let body = text(format!("Selected tab: {selected_label}"));
        let content: Element<'_, Msg> = column![bar, row![sidebar, body].spacing(spacing)]
            .spacing(spacing)
            .padding(spacing)
            .width(Length::Fill)
            .height(Length::Fixed(STAGE_HEIGHT))
            .into();

        // The toasts sit under the dialog, as in the app (the shell draws them before the modal).
        let mut content: Element<'_, Msg> = overlay(content, &self.toasts);

        if self.dialog_open
            && let Some(spec) = &self.spec.dialog
        {
            let dialog = Dialog::new(spec.title, text(spec.body))
                .secondary(spec.secondary, Some(Msg::Cancel))
                .primary(spec.primary, Some(Msg::Confirm))
                .destructive_primary(spec.destructive)
                .close_button(true);
            let on_dismiss = spec.dismissable.then_some(Msg::Cancel);
            content = modal(content, dialog, on_dismiss);
        }

        content.map(PageMsg::new)
    }

    /// Applies a message to the page's state, and logs what the user decided.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Msg>() else {
            return;
        };
        match message {
            Msg::Confirm => {
                self.dialog_open = false;
                self.log.push("dialog confirmed".to_owned());
            }
            Msg::Cancel => {
                self.dialog_open = false;
                self.log.push("dialog dismissed".to_owned());
            }
            Msg::Tab(index) => self.selected = *index,
            Msg::Dismiss(id) => self.toasts.dismiss(*id),
            Msg::ToastAction(id, label) => self.log.push(format!("toast {id}: {label}")),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    #[test]
    fn clicking_delete_sends_the_confirm_message_and_closes_the_dialog() {
        let out = scripted("dialog_destructive", "click \"Delete\"\n");
        assert!(out.contains("msg: Confirm"), "{out}");
        assert!(out.contains("dialog confirmed"), "{out}");
        // The transcript starts with the open dialog: only the dump after the click counts.
        let after = out.rsplit("dialog confirmed").next().unwrap_or_default();
        assert!(
            !after.contains("It cannot be undone"),
            "dialog still open:\n{out}"
        );
    }

    #[test]
    fn dialog_shows_title_body_and_both_buttons() {
        let out = dump("dialog");
        for wanted in [
            "Leave room?",
            "You will no longer receive messages",
            "Cancel",
            "Leave",
        ] {
            assert!(out.contains(wanted), "{wanted} missing:\n{out}");
        }
    }

    #[test]
    fn toasts_show_four_and_keep_the_fifth_queued() {
        let out = dump("toasts");
        for wanted in [
            "Invitation sent",
            "Room created",
            "Could not reach the server",
            "Verification requested from another device",
        ] {
            assert!(out.contains(wanted), "{wanted} missing:\n{out}");
        }
        assert!(
            !out.contains("Settings saved"),
            "queued toast drawn:\n{out}"
        );
    }

    #[test]
    fn long_fixture_wraps_the_dialog_and_lists_all_tabs() {
        let out = dump("long");
        assert!(out.contains("Permanently remove the encrypted"), "{out}");
        assert!(out.contains("Help and about"), "{out}");
    }

    #[test]
    fn choosing_a_tab_selects_it() {
        let out = scripted("tabs", "click \"Notifications\"\n");
        assert!(out.contains("msg: Tab(1)"), "{out}");
        assert!(out.contains("Selected tab: Notifications"), "{out}");
    }

    #[test]
    fn clicking_a_disabled_tab_sends_nothing() {
        let out = scripted("tabs", "click \"Security\"\n");
        assert!(out.contains("(no message)"), "{out}");
        assert!(!out.contains("msg: Tab"), "{out}");
        assert!(out.contains("Selected tab: Account"), "{out}");
    }

    #[test]
    fn blocking_dialog_takes_the_clicks_meant_for_the_base() {
        let out = scripted("blocking", "click \"Notifications\"\n");
        assert!(out.contains("(no message)"), "{out}");
        assert!(!out.contains("msg: Tab"), "{out}");
        assert!(!out.contains("msg: Cancel"), "{out}");
        // The dump after the click still shows the open dialog.
        let after = out.rsplit("(no message)").next().unwrap_or_default();
        assert!(after.contains("Verification is needed"), "{out}");
    }

    #[test]
    fn click_on_the_scrim_dismisses_a_dismissable_dialog() {
        let out = scripted("dialog", "click \"Selected tab: none\"\n");
        assert!(out.contains("msg: Cancel"), "{out}");
        assert!(out.contains("dialog dismissed"), "{out}");
        let after = out.rsplit("dialog dismissed").next().unwrap_or_default();
        assert!(!after.contains("You will no longer receive"), "{out}");
    }

    #[test]
    fn each_action_of_a_toast_sends_its_own_message() {
        let verify = scripted("toasts", "click \"Verify\"\n");
        assert!(
            verify.contains("msg: ToastAction(3, \"Verify\")"),
            "{verify}"
        );
        assert!(verify.contains("toast 3: Verify"), "{verify}");

        let decline = scripted("toasts", "click \"Decline\"\n");
        assert!(
            decline.contains("msg: ToastAction(3, \"Decline\")"),
            "{decline}"
        );
        assert!(decline.contains("toast 3: Decline"), "{decline}");
    }

    #[test]
    fn single_action_toasts_still_send_their_action() {
        let out = scripted("toasts", "click \"View\"\n");
        assert!(out.contains("msg: ToastAction(1, \"View\")"), "{out}");
        assert!(out.contains("toast 1: View"), "{out}");
    }

    #[test]
    fn closing_a_toast_brings_the_queued_one_up() {
        let mut page = build("toasts");
        let msg = PageMsg::new(Msg::Dismiss(0));
        page.update(&msg);
        let out = crate::harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Settings saved"), "{out}");
        assert!(!out.contains("Invitation sent"), "{out}");
    }
}

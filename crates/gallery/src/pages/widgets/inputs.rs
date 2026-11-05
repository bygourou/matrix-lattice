//! Gallery page of the input widgets (W5.3b): text field, checkbox, toggle, radio group and
//! dropdown in one form. The page keeps the form's values: each message is applied to them,
//! so the typed text and the choices show as the user makes them. Fixtures are plain data
//! (see `fixtures::widgets::inputs`); no network.

use iced::Element;
use iced::widget::column;
use ui::theme;
use ui::widgets::checkbox::checkbox;
use ui::widgets::dropdown::dropdown;
use ui::widgets::radio::radio_group;
use ui::widgets::text_field::text_field;
use ui::widgets::toggle::toggle;

use crate::fixtures::widgets::inputs::{DENSITIES, Density, Form, LANGUAGES, form};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `empty` (default), `filled`, `errors` and `disabled`.
pub fn page() -> Page {
    Page {
        name: "inputs",
        fixtures: &["empty", "filled", "errors", "disabled"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(InputsPage {
        form: form(fixture),
        log: Vec::new(),
    })
}

/// A change of the form, as the controls send it.
#[derive(Debug, Clone)]
enum Msg {
    Name(String),
    Password(String),
    Submit,
    Accept(bool),
    Notify(bool),
    Density(Density),
    Language(&'static str),
}

/// The page: the form, and what the user did with it.
struct InputsPage {
    form: Form,
    /// Events since the last [`PageView::take_log`].
    log: Vec<String>,
}

/// Error text under the name field, in the `errors` fixture.
const NAME_ERROR: &str = "Enter a name of at most 40 characters.";

/// Help text under the password field, in the `errors` fixture.
const PASSWORD_HELP: &str = "At least 8 characters.";

impl PageView for InputsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let form = &self.form;
        let disabled = form.disabled;

        let mut name = text_field(
            Some(form.name_label.as_str()),
            &form.name,
            "Your name",
            Msg::Name,
        )
        .on_submit(Msg::Submit);
        if form.errors {
            name = name.error(NAME_ERROR);
        }

        let mut password = text_field(Some("Password"), &form.password, "", Msg::Password).secure();
        if form.errors {
            password = password.help(PASSWORD_HELP);
        }

        if disabled {
            name = name.disabled();
            password = password.disabled();
        }

        let accept = checkbox(
            "I accept the terms",
            form.accept,
            (!disabled).then_some(Msg::Accept),
        );
        let notify = toggle(
            "Notifications",
            form.notify,
            (!disabled).then_some(Msg::Notify),
        );
        // iced has no disabled radio group nor dropdown: they stay enabled when `disabled`.
        let density = radio_group(&DENSITIES, form.density, Msg::Density);
        let language = dropdown(LANGUAGES.to_vec(), form.language, "Language", Msg::Language);

        let spacing = theme::active().space.x3;
        let content: Element<'_, Msg> = column![
            Element::from(name),
            Element::from(password),
            Element::from(accept),
            Element::from(notify),
            density,
            language,
        ]
        .spacing(spacing)
        .into();
        content.map(PageMsg::new)
    }

    /// Applies a form message to the values, and logs a submit.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Msg>() else {
            return;
        };
        match message {
            Msg::Name(value) => self.form.name = value.clone(),
            Msg::Password(value) => self.form.password = value.clone(),
            Msg::Submit => self
                .log
                .push(format!("submitted: name is {:?}", self.form.name)),
            Msg::Accept(on) => self.form.accept = *on,
            Msg::Notify(on) => self.form.notify = *on,
            Msg::Density(choice) => self.form.density = Some(*choice),
            Msg::Language(choice) => self.form.language = Some(choice),
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use ui::theme::{Tokens, set_active};

    use super::*;
    use crate::harness::ACTIVE_TOKENS;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), None).expect("dump")
    }

    fn scripted(fixture: &str, script: &str) -> String {
        let mut page = build(fixture);
        crate::harness::transcript(page.as_mut(), Some(script)).expect("script")
    }

    /// The toggle, radio group and dropdown labels are drawn without being reported to the
    /// operation tree, so the harness cannot click them: only the text field and the checkbox
    /// are driven by script here.
    #[test]
    fn script_typing_and_checkbox_reach_the_page() {
        let out = scripted(
            "empty",
            "click \"text_input\"\ntype \"Ada\"\nclick \"I accept the terms\"\n",
        );
        assert!(out.contains("msg: Name(\"Ada\")"), "{out}");
        assert!(out.contains("msg: Accept(true)"), "{out}");
        assert!(out.contains("text_input \"Ada\""), "{out}");
    }

    #[test]
    fn errors_show_the_error_and_the_help_text() {
        let out = dump("errors");
        assert!(out.contains(NAME_ERROR), "{out}");
        assert!(out.contains(PASSWORD_HELP), "{out}");
    }

    /// The pixels of the named fixture, drawn with the active tokens.
    fn rendered(fixture: &str) -> Vec<u8> {
        let page = build(fixture);
        crate::harness::pixels(page.as_ref()).expect("render").2
    }

    /// Whether `rgba` has a pixel of `colour`, within one step per channel.
    fn has_colour(rgba: &[u8], colour: [u8; 4]) -> bool {
        rgba.chunks(4).any(|pixel| {
            pixel
                .iter()
                .zip(colour.iter())
                .all(|(got, want)| got.abs_diff(*want) <= 1)
        })
    }

    #[test]
    fn shot_draws_enabled_controls_in_enabled_style() {
        let _serial = ACTIVE_TOKENS.lock().unwrap_or_else(PoisonError::into_inner);
        let tokens = Tokens::default();
        set_active(tokens.clone());
        let filled = rendered("filled");
        let disabled = rendered("disabled");
        set_active(Tokens::default());
        assert_ne!(filled, disabled, "enabled and disabled controls draw alike");
        // The checkbox is checked in `filled`: its enabled fill is the action colour at rest.
        let fill = tokens.colors.bg_action_primary_rest.into_rgba8();
        assert!(
            has_colour(&filled, fill),
            "no pixel of the enabled checkbox fill {fill:?}: controls draw disabled"
        );
    }

    #[test]
    fn every_fixture_builds_and_shows_its_controls() {
        for fixture in ["empty", "filled", "errors", "disabled"] {
            let out = dump(fixture);
            for wanted in ["Password", "I accept the terms"] {
                assert!(
                    out.contains(wanted),
                    "{wanted} missing in {fixture}:\n{out}"
                );
            }
        }
    }
}

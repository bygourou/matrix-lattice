//! Gallery page of the Themes settings (W10.13b): the list of the themes (bundled and user), the
//! token editor, the rename and delete confirmation, the paste import and the failures. The page
//! keeps the screen state; a fake core keeps the themes and answers the commands the screen
//! queues, as the app would answer them. The stacked colours and the gradient behind the shell
//! are not drawn here. Fixtures are `core_api` data and the palette of an image (a `ui`
//! type built from fixed pixels); no network.

use std::collections::BTreeSet;
use std::path::PathBuf;

use core_api::extras::{StoredTheme, ThemeText};
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId};
use iced::Element;
use ui::app;
use ui::screens::extras::themes;
use ui::screens::extras::themes::editor::{ImageRead, ImageUse, Message as Edit, Slot};
use ui::screens::extras::{Message, SettingsPage, State};
use ui::theme::custom::image::PrepareError;
use ui::theme::custom::recipe::Part;
use ui::widgets::colour_picker::Event as Picked;

use crate::fixtures::extras as fixtures;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `off` (the feature is off: the Features page, no Themes tab),
/// `loading` (the themes are not read yet), `defaults` (the bundled themes, none enabled),
/// `enabled` (a bundled theme and two user themes, one of them off), `long` (long names and many
/// themes), `editor` (the theme editor of a user theme) and its states `editor_picker` (a colour
/// picker open), `editor_warning` (a text that is hard to read), `editor_picture` (a picture behind
/// the app), `editor_advanced` (the tokens), `editor_ask` (closed with changes), `editor_failed` (a
/// save the core refuses), `editor_solo` (opened with the feature off), `rename` (the rename of a user theme),
/// `delete_confirm` (the question before a delete), `import_error` (a pasted text that is not a
/// theme), `image_blur` (the blurred background switched on for the next image), `image_error`
/// (a picked image that does not decode), `image_palette` (a theme made from a picture, added with
/// its background), `import_element` (a pasted theme in the Element format), `error` (the core
/// refuses a change) and `empty` (no theme at all).
pub fn page() -> Page {
    Page {
        name: "extras_themes",
        fixtures: &[
            "off",
            "loading",
            "empty",
            "defaults",
            "enabled",
            "long",
            "editor",
            "editor_picker",
            "editor_warning",
            "editor_picture",
            "editor_advanced",
            "editor_ask",
            "editor_failed",
            "editor_solo",
            "rename",
            "delete_confirm",
            "import_error",
            "import_element",
            "image_blur",
            "image_error",
            "image_palette",
            "error",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    let themes = match fixture {
        "empty" => Vec::new(),
        "defaults" | "off" | "loading" | "import_error" | "import_element" | "image_blur"
        | "image_error" => fixtures::themes_defaults(),
        "long" => fixtures::themes_long(),
        _ => fixtures::themes_enabled(),
    };
    let mut page = ThemesPage {
        state: State::default(),
        features: if matches!(fixture, "off" | "editor_solo") {
            fixtures::none()
        } else {
            fixtures::themes_on()
        },
        themes,
        answer_reads: fixture != "loading",
        fail_writes: matches!(fixture, "error" | "editor_failed"),
        log: Vec::new(),
    };
    page.state.set_theme_base(&ui::theme::active());
    page.state.init();
    page.answer_outbox();
    if fixture != "off" {
        screen(&mut page, Message::SelectPage(SettingsPage::Themes));
    }
    if fixture == "image_error" || fixture == "image_palette" {
        // An image is taken first: its preparing starts, then its result comes back.
        screen(&mut page, Message::Themes(themes::Message::PickImage));
        screen(&mut page, Message::Themes(themes::Message::ImageStarted));
    }
    let step = match fixture {
        "editor_solo" => Some(themes::Message::Customise),
        _ if fixture.starts_with("editor") => {
            Some(themes::Message::EditStart("user-ocean".to_owned()))
        }
        "rename" => Some(themes::Message::RenameStart("user-ocean".to_owned())),
        "delete_confirm" => Some(themes::Message::DeleteAsk("user-mono".to_owned())),
        "error" => Some(themes::Message::ToggleEnabled("user-mono".to_owned(), true)),
        "image_blur" => Some(themes::Message::BlurToggle(true)),
        "image_error" => Some(themes::Message::ImagePrepared(Err(PrepareError::Decode))),
        "image_palette" => Some(themes::Message::ImagePrepared(Ok(
            fixtures::image_prepared(),
        ))),
        _ => None,
    };
    if let Some(step) = step {
        screen(&mut page, Message::Themes(step));
    }
    for step in editor_steps(fixture) {
        screen(&mut page, Message::Themes(themes::Message::Editor(step)));
    }
    if fixture == "import_error" {
        screen(
            &mut page,
            Message::Themes(themes::Message::PasteInput(ThemeText(
                "{ not json".to_owned(),
            ))),
        );
        screen(&mut page, Message::Themes(themes::Message::ImportPaste));
    }
    if fixture == "import_element" {
        screen(
            &mut page,
            Message::Themes(themes::Message::PasteInput(ThemeText(
                ELEMENT_THEME.to_owned(),
            ))),
        );
        screen(&mut page, Message::Themes(themes::Message::ImportPaste));
    }
    Box::new(page)
}

/// What is done in the open editor of a fixture.
fn editor_steps(fixture: &str) -> Vec<Edit> {
    let paint = |part, code: &str| {
        vec![
            Edit::Pick(Slot::Part(part)),
            Edit::Picker(Picked::Typed(ThemeText(code.to_owned()))),
            Edit::Pick(Slot::Part(part)),
        ]
    };
    match fixture {
        "editor_picker" => vec![Edit::Pick(Slot::Part(Part::Background))],
        "editor_warning" => [
            paint(Part::Background, "ffffff"),
            paint(Part::Text, "e8e8e8"),
        ]
        .concat(),
        "editor_picture" => vec![
            Edit::PickImage(ImageUse::Background),
            Edit::Image(
                1,
                fixtures::picture().map(|picture| Ok(ImageRead::Background(picture))),
            ),
        ],
        "editor_advanced" => vec![Edit::Advanced(true), Edit::AddToken],
        "editor_ask" => [paint(Part::Accent, "ff8800"), vec![Edit::Escape]].concat(),
        "editor_failed" => [paint(Part::Accent, "ff8800"), vec![Edit::Save]].concat(),
        _ => Vec::new(),
    }
}

/// A pasted theme in the Element format (`custom_themes`): legacy and compound colours, and one
/// unknown compound token that the import reports.
const ELEMENT_THEME: &str = r##"{"name":"Element Dusk","is_dark":true,"colors":{"accent-color":"#7af","timeline-background-color":"#1ab"},"compound":{"--cpd-color-text-primary":"#cce","--cpd-color-nope":"#000"},"fonts":{"inter":"Inter"}}"##;

/// Applies a screen message, then answers the commands it queued.
fn screen(page: &mut ThemesPage, message: Message) {
    let _ = page.state.update(message);
    page.answer_outbox();
}

/// The page: the screen, and the core it talks to.
struct ThemesPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The themes the fake core keeps, in list order.
    themes: Vec<StoredTheme>,
    /// Whether the fake core answers the reads (`loading` leaves them pending).
    answer_reads: bool,
    /// Whether the fake core refuses the changes of the themes (`error`). The reads still answer.
    fail_writes: bool,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl ThemesPage {
    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command, so answers go on until nothing is left.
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
    }

    /// Answers one command. With `fail_writes`, a change fails and nothing changes; otherwise a
    /// change stores it. Every answer to a change or a read carries the themes the core keeps.
    fn answer(&mut self, command: ExtrasCmd) {
        match command {
            ExtrasCmd::GetFeatures { request } => {
                let enabled = self.features.iter().copied().collect();
                self.send(Event::Extras(ExtrasEvt::Features {
                    request: Some(request),
                    enabled,
                }));
            }
            ExtrasCmd::GetThemes { request } if self.answer_reads => {
                self.send_themes(request);
            }
            ExtrasCmd::AddTheme { request, .. }
            | ExtrasCmd::SetThemeEnabled { request, .. }
            | ExtrasCmd::MoveTheme { request, .. }
            | ExtrasCmd::RenameTheme { request, .. }
            | ExtrasCmd::UpdateThemeJson { request, .. }
            | ExtrasCmd::DeleteTheme { request, .. }
            | ExtrasCmd::SetThemeBackground { request, .. }
                if self.fail_writes =>
            {
                self.send_error(request);
            }
            ExtrasCmd::AddTheme {
                request,
                name,
                json,
            } => {
                let id = format!("user-{}", self.themes.len());
                self.themes.push(StoredTheme {
                    id,
                    name,
                    enabled: false,
                    bundled: false,
                    json,
                    background: None,
                });
                self.send_themes(request);
            }
            ExtrasCmd::SetThemeEnabled {
                request,
                id,
                enabled,
            } => {
                if let Some(theme) = self.themes.iter_mut().find(|theme| theme.id == id) {
                    theme.enabled = enabled;
                }
                self.send_themes(request);
            }
            ExtrasCmd::MoveTheme {
                request,
                id,
                position,
            } => {
                if let Some(index) = self.themes.iter().position(|theme| theme.id == id) {
                    let theme = self.themes.remove(index);
                    let at = (position as usize).min(self.themes.len());
                    self.themes.insert(at, theme);
                }
                self.send_themes(request);
            }
            ExtrasCmd::RenameTheme { request, id, name } => {
                if let Some(theme) = self.themes.iter_mut().find(|theme| theme.id == id) {
                    theme.name = name;
                }
                self.send_themes(request);
            }
            ExtrasCmd::UpdateThemeJson { request, id, json } => {
                if let Some(theme) = self.themes.iter_mut().find(|theme| theme.id == id) {
                    theme.json = json;
                }
                self.send_themes(request);
            }
            ExtrasCmd::DeleteTheme { request, id } => {
                self.themes.retain(|theme| theme.id != id);
                self.send_themes(request);
            }
            ExtrasCmd::SetThemeBackground { request, id, image } => {
                if let Some(theme) = self.themes.iter_mut().find(|theme| theme.id == id) {
                    // The core keeps the stored file; the fake keeps a made-up path to it.
                    theme.background = image.map(|_| PathBuf::from(format!("fixtures/{id}.jpg")));
                }
                self.send_themes(request);
            }
            _ => {}
        }
    }

    /// Sends the failure of `request` to the screen.
    fn send_error(&mut self, request: RequestId) {
        self.send(Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }

    /// Sends the themes the core keeps as the answer to `request`.
    fn send_themes(&mut self, request: RequestId) {
        self.send(Event::Extras(ExtrasEvt::Themes {
            request: Some(request),
            themes: self.themes.clone(),
        }));
    }

    fn send(&mut self, event: Event) {
        self.state.on_event(&event);
    }
}

impl PageView for ThemesPage {
    /// The Themes settings page, or the panel of the theme editor while it is open.
    fn view(&self) -> Element<'_, PageMsg> {
        if let Some(panel) = self.state.theme_editor_view() {
            return panel.map(PageMsg::new);
        }
        self.state.view().map(PageMsg::new)
    }

    /// Applies a screen message, then answers the commands it queued.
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
    use super::*;
    use core_api::extras::THEME_BUNDLED;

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
    fn off_shows_the_features_page_without_themes() {
        let out = dump("off");
        assert!(!out.contains("Enabled themes apply in this order"), "{out}");
    }

    #[test]
    fn loading_says_so_until_the_themes_are_read() {
        let out = dump("loading");
        assert!(out.contains("Loading the themes"), "{out}");
        assert!(!out.contains("Bundled theme:"), "{out}");
    }

    #[test]
    fn defaults_show_the_intro_and_the_bundled_themes() {
        let out = dump("defaults");
        assert!(out.contains("Enabled themes apply in this order"), "{out}");
        assert!(
            out.contains("Bundled theme: it can be switched on"),
            "{out}"
        );
        // Only the user themes have an Edit button; the bundled ones have none.
        assert_eq!(out.matches("text \"Edit\"").count(), 0, "{out}");
        assert_eq!(
            out.matches("Bundled theme:").count(),
            THEME_BUNDLED.len(),
            "{out}"
        );
    }

    #[test]
    fn empty_fixture_invites_an_import() {
        let out = dump("empty");
        assert!(out.contains("No theme yet. Import one below."), "{out}");
        assert_eq!(out.matches("text \"Edit\"").count(), 0, "{out}");
    }

    #[test]
    fn enabled_fixture_lists_the_user_themes() {
        // The names sit in the switches, which the dump does not print: the description of
        // Ocean, and Rename on the two user themes: every theme has Customise.
        let out = dump("enabled");
        assert!(out.contains("A deep blue canvas with a gradient."), "{out}");
        assert_eq!(out.matches("text \"Rename\"").count(), 2, "{out}");
        assert_eq!(out.matches("text \"Customise\"").count(), 5, "{out}");
    }

    #[test]
    fn long_fixture_lists_twelve_user_themes() {
        let out = dump("long");
        assert_eq!(out.matches("text \"Rename\"").count(), 12, "{out}");
    }

    #[test]
    fn editor_asks_for_colours_in_plain_words() {
        let out = dump("editor");
        for word in [
            "Customise your colours",
            "Background",
            "Text",
            "Accent",
            "Links",
            "Save",
        ] {
            assert!(out.contains(word), "{word}: {out}");
        }
        assert!(!out.contains("Hard"), "{out}");
        assert!(!out.contains("Add token"), "the tokens are Advanced: {out}");
        assert!(dump("editor_advanced").contains("Add token"));
    }

    #[test]
    fn editor_states_say_what_happens() {
        for (fixture, said) in [
            (
                "editor_warning",
                "This text is hard to read on this background.",
            ),
            ("editor_picture", "Blur the picture"),
            ("editor_ask", "Leave without saving your colours?"),
            ("editor_failed", "The theme could not be saved"),
            ("editor_solo", "Saving also turns on Custom themes"),
        ] {
            let out = dump(fixture);
            assert!(out.contains(said), "{fixture}: {out}");
        }
    }

    #[test]
    fn the_editor_fits_a_narrow_window() {
        let window = iced::Size::new(340.0, 500.0);
        let mut page = build("editor_picker");
        let out = harness::transcript_in(page.as_mut(), window).expect("dump");
        assert!(out.contains("Save"), "{out}");
    }

    #[test]
    fn rename_fixture_shows_the_name_field() {
        let out = dump("rename");
        assert!(out.contains("Save"), "{out}");
        assert!(!out.contains("Delete this theme?"), "{out}");
    }

    #[test]
    fn delete_fixture_asks_for_a_second_confirm() {
        let out = dump("delete_confirm");
        assert!(
            out.contains("Delete this theme? This cannot be undone."),
            "{out}"
        );
        assert!(out.contains("Delete theme"), "{out}");
    }

    #[test]
    fn import_error_fixture_says_the_text_is_not_a_theme() {
        let out = dump("import_error");
        assert!(
            out.contains("This is not a theme that can be read."),
            "{out}"
        );
    }

    #[test]
    fn image_blur_fixture_shows_the_blur_switch() {
        let out = dump("image_blur");
        assert!(out.contains("Blurred background"), "{out}");
        assert!(out.contains("From image"), "{out}");
    }

    #[test]
    fn image_error_fixture_says_the_image_cannot_be_used() {
        let out = dump("image_error");
        assert!(
            out.contains("This image cannot be used as a theme."),
            "{out}"
        );
    }

    #[test]
    fn image_palette_fixture_adds_the_theme_then_its_background() {
        let mut page = build("image_palette");
        let log = page.take_log();
        let add = log
            .iter()
            .position(|line| line.contains("AddTheme") && line.contains("Dusk"));
        let background = log
            .iter()
            .position(|line| line.contains("SetThemeBackground"));
        assert!(add.is_some(), "{log:?}");
        assert!(background.is_some(), "{log:?}");
        assert!(add < background, "{log:?}");
    }

    #[test]
    fn import_element_fixture_adds_the_element_theme() {
        let mut page = build("import_element");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("AddTheme") && line.contains("Element Dusk")),
            "{log:?}"
        );
        let out = dump("import_element");
        assert!(out.contains("Unknown tokens ignored: 1."), "{out}");
    }

    #[test]
    fn error_fixture_says_the_change_was_refused() {
        let out = dump("error");
        assert!(
            out.contains("The change could not be made. Try again."),
            "{out}"
        );
    }

    #[test]
    fn switching_a_theme_is_sent_to_the_core() {
        let mut page = build("enabled");
        let _ = page.take_log();
        page.update(&PageMsg::new(Message::Themes(
            themes::Message::ToggleEnabled("user-mono".to_owned(), true),
        )));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetThemeEnabled")),
            "{log:?}"
        );
    }
}

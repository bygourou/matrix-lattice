//! Gallery page of the avatar and the buttons (W5.3a). `light` shows the avatars (sizes,
//! presence, squares, initials, an image); `all_states` shows every button kind and size,
//! enabled and disabled; `long` shows very long names, labels and CJK text; `content_buttons`
//! shows content buttons (an avatar and a name), enabled, disabled and long. Buttons send a
//! unit message; a content button logs the name of the row it was pressed on.

use iced::widget::image::Handle;
use iced::widget::{column, row, scrollable, text};
use iced::{Element, Length};
use ui::widgets::avatar::{self, Avatar};
use ui::widgets::button;

use crate::fixtures::widgets::avatar_buttons::{
    AvatarSpec, ButtonSpec, ContentSpec, avatars, buttons, content_buttons, image,
};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `light` (avatars), `all_states` (buttons), `long` (both) and
/// `content_buttons` (content buttons).
pub fn page() -> Page {
    Page {
        name: "avatar_buttons",
        fixtures: &["light", "all_states", "long", "content_buttons"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(AvatarButtonsPage {
        avatars: avatars(fixture),
        buttons: buttons(fixture),
        contents: content_buttons(fixture),
        picture: image(),
        log: Vec::new(),
    })
}

/// The messages of the page: an enabled content button was pressed on the row of `name`.
#[derive(Debug, Clone)]
enum Msg {
    Opened(&'static str),
}

/// The page: the avatars of the fixture, then its buttons, one row per kind, then its content
/// buttons.
struct AvatarButtonsPage {
    avatars: Vec<AvatarSpec>,
    buttons: Vec<ButtonSpec>,
    contents: Vec<ContentSpec>,
    /// The image of the image avatars.
    picture: Handle,
    /// Log lines not taken yet.
    log: Vec<String>,
}

impl PageView for AvatarButtonsPage {
    fn view(&self) -> Element<'_, PageMsg> {
        let avatar_rows = self
            .avatars
            .iter()
            .map(|spec| avatar_row(spec, &self.picture));
        // Buttons come in kind order: one row per run of buttons of the same kind.
        let button_rows = self
            .buttons
            .chunk_by(|a, b| a.kind == b.kind)
            .map(button_row);
        let mut sections = column![
            text("Avatars"),
            column(avatar_rows).spacing(8),
            text("Buttons"),
            column(button_rows).spacing(8),
        ]
        .spacing(16)
        .width(Length::Fill);
        if !self.contents.is_empty() {
            let rows = self.contents.iter().map(content_row);
            sections = sections.push(text("Content buttons"));
            sections = sections.push(column(rows).spacing(8).width(Length::Fill));
        }
        scrollable(sections).into()
    }

    fn update(&mut self, msg: &PageMsg) {
        if let Some(Msg::Opened(name)) = msg.downcast::<Msg>() {
            self.log.push(format!("opened: {name}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

/// One avatar and its caption (the name, else the id).
fn avatar_row<'a>(spec: &'a AvatarSpec, picture: &Handle) -> Element<'a, PageMsg> {
    let mut avatar = Avatar::new(spec.id, spec.name).size(spec.size);
    if spec.image {
        avatar = avatar.image(picture.clone());
    }
    if let Some(presence) = spec.presence {
        avatar = avatar.presence(presence);
    }
    if spec.square {
        avatar = avatar.square();
    }
    let caption = spec.name.unwrap_or(spec.id);
    row![avatar.view::<PageMsg>(), text(caption)]
        .spacing(12)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

/// The buttons of one kind, in the order of the fixture.
fn button_row(group: &[ButtonSpec]) -> Element<'_, PageMsg> {
    let buttons = group.iter().map(|spec| {
        let message = spec.enabled.then(|| PageMsg::new(()));
        button::sized(spec.kind, &spec.label, message, spec.size)
    });
    row(buttons.map(Element::from)).spacing(8).into()
}

/// One content button: the avatar and the name, the text under the name. It fills the width, so
/// long text wraps inside it. Pressing it logs its name; a disabled one sends nothing.
fn content_row(spec: &ContentSpec) -> Element<'_, PageMsg> {
    let avatar = Avatar::new(spec.id, Some(spec.name)).size(avatar::MD);
    let body = column![text(spec.name), text(spec.body).size(12)].width(Length::Fill);
    let message = spec.enabled.then(|| PageMsg::new(Msg::Opened(spec.name)));
    button::content(
        row![avatar.view::<PageMsg>(), body]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center),
        message,
    )
    .width(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::widgets::avatar_buttons::{KINDS, SIZES};
    use crate::harness::transcript;
    use ui::widgets::button::Size;

    #[test]
    fn light_shows_initials_captions_and_the_image_avatar() {
        let mut page = build("light");
        let out = transcript(page.as_mut(), None).expect("dump");
        for initial in ["A", "B", "\u{C9}", "\u{1F98A}", "\u{674E}", "R", "D", "?"] {
            assert!(
                out.contains(&format!("text \"{initial}\" [")),
                "{initial}\n{out}"
            );
        }
        assert!(out.contains("text \"Design team\" ["), "{out}");
        assert!(out.contains("text \"Picture\" ["), "{out}");
    }

    #[test]
    fn all_states_shows_every_kind_and_size() {
        let mut page = build("all_states");
        let out = transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("text \"Primary large\" ["), "{out}");
        assert!(out.contains("text \"Secondary medium\" ["), "{out}");
        assert!(out.contains("text \"Tertiary small\" ["), "{out}");
        assert!(out.contains("text \"Destructive small\" ["), "{out}");
        assert!(
            out.contains("text \"Destructive secondary large\" ["),
            "{out}"
        );
    }

    #[test]
    fn long_shows_long_names_labels_and_cjk() {
        let mut page = build("long");
        let out = transcript(page.as_mut(), None).expect("dump");
        assert!(
            out.contains(
                "text \"Marguerite-\u{C9}l\u{E9}onore de la Fontaine-Vasquez-Okonkwo-Abernathy\" ["
            ),
            "{out}"
        );
        assert!(out.contains("text \"M\" ["), "{out}");
        assert!(
            out.contains(
                "text \"Leave the conversation and archive every message from this room\" ["
            ),
            "{out}"
        );
        assert!(out.contains("text \"\u{53D6}\u{6D88}"), "{out}");
        assert!(out.contains("text \"\u{674E}\u{96F7}\u{306E}"), "{out}");
    }

    #[test]
    fn kinds_and_sizes_are_the_fixture_set() {
        assert_eq!(KINDS.len(), 5);
        assert_eq!(SIZES, [Size::Large, Size::Medium, Size::Small]);
    }

    #[test]
    fn content_buttons_show_enabled_disabled_and_long_rows() {
        let mut page = build("content_buttons");
        let out = transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("text \"Content buttons\" ["), "{out}");
        assert!(out.contains("text \"Alice Martin\" ["), "{out}");
        assert!(out.contains("text \"Bob\" ["), "{out}");
        assert!(out.contains("text \"Marguerite-"), "{out}");
    }

    #[test]
    fn pressing_an_enabled_content_button_logs_its_row() {
        let mut page = build("content_buttons");
        let messages: Vec<PageMsg> = {
            let mut sim = iced_test::simulator(page.view());
            sim.click("Alice Martin")
                .expect("the Alice row is on the page");
            sim.into_messages().collect()
        };
        for msg in &messages {
            page.update(msg);
        }
        assert_eq!(page.take_log(), vec!["opened: Alice Martin".to_owned()]);
    }

    #[test]
    fn pressing_a_disabled_content_button_sends_nothing() {
        let page = build("content_buttons");
        let messages: Vec<PageMsg> = {
            let mut sim = iced_test::simulator(page.view());
            sim.click("Bob").expect("the Bob row is on the page");
            sim.into_messages().collect()
        };
        assert!(
            messages.is_empty(),
            "a disabled content button sent a message"
        );
    }

    #[test]
    fn other_fixtures_have_no_content_buttons() {
        let mut page = build("light");
        let out = transcript(page.as_mut(), None).expect("dump");
        assert!(!out.contains("Content buttons"), "{out}");
    }
}

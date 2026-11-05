//! Gallery page of the avatar and the buttons (W5.3a). `light` shows the avatars (sizes,
//! presence, squares, initials, an image); `all_states` shows every button kind and size,
//! enabled and disabled; `long` shows very long names, labels and CJK text. Buttons send a
//! unit message, so the page logs nothing.

use iced::widget::image::Handle;
use iced::widget::{column, row, scrollable, text};
use iced::{Element, Length};
use ui::widgets::avatar::Avatar;
use ui::widgets::button;

use crate::fixtures::widgets::avatar_buttons::{AvatarSpec, ButtonSpec, avatars, buttons, image};
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `light` (avatars), `all_states` (buttons) and `long` (both).
pub fn page() -> Page {
    Page {
        name: "avatar_buttons",
        fixtures: &["light", "all_states", "long"],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(AvatarButtonsPage {
        avatars: avatars(fixture),
        buttons: buttons(fixture),
        picture: image(),
    })
}

/// The page: the avatars of the fixture, then its buttons, one row per kind.
struct AvatarButtonsPage {
    avatars: Vec<AvatarSpec>,
    buttons: Vec<ButtonSpec>,
    /// The image of the image avatars.
    picture: Handle,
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
        let content = column![
            text("Avatars"),
            column(avatar_rows).spacing(8),
            text("Buttons"),
            column(button_rows).spacing(8),
        ]
        .spacing(16)
        .width(Length::Fill);
        scrollable(content).into()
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
}

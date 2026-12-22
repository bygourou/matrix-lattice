//! Icons (W5.3a): the Compound icons the screens use, drawn as SVG and tinted with a colour
//! from the active tokens. Each icon is a file in `ui-kit/assets/icons/` (Compound, 24x24,
//! `fill="currentColor"`), so the tint applies to the whole glyph.

use std::sync::OnceLock;

use iced::widget::{Button, button, container, svg};
use iced::{Background, Border, Color, Element, Length};

use super::accessible;
use super::tooltip::{Position, tooltip};
use crate::theme;

/// Declares [`Icon`]: one variant per icon, its Compound file name (without `.svg`), and the
/// bytes of that file. The variants are in [`Icon::ALL`] order, so `self as usize` indexes
/// the handle cache.
macro_rules! icons {
    ($($variant:ident => $file:literal,)*) => {
        /// An icon of the Compound set, by its name in the set.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $(
                #[doc = concat!("The `", $file, "` icon.")]
                $variant,
            )*
        }

        impl Icon {
            /// Every icon, in declaration order.
            pub const ALL: &'static [Icon] = &[$(Icon::$variant,)*];

            /// The Compound name of the icon, the file name without `.svg`.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Icon::$variant => $file,)*
                }
            }

            /// The SVG file of the icon, as compiled in.
            fn bytes(self) -> &'static [u8] {
                match self {
                    $(Icon::$variant => include_bytes!(concat!("../../assets/icons/", $file, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    Chat => "chat",
    Close => "close",
    Check => "check",
    CheckCircle => "check-circle",
    Error => "error",
    Info => "info",
    Search => "search",
    Settings => "settings",
    User => "user",
    UserAdd => "user-add",
    Leave => "leave",
    Lock => "lock",
    LockOff => "lock-off",
    Key => "key",
    Notifications => "notifications",
    NotificationsOff => "notifications-off",
    Plus => "plus",
    Minus => "minus",
    Copy => "copy",
    Delete => "delete",
    Edit => "edit",
    Reply => "reply",
    Share => "share",
    Threads => "threads",
    Room => "room",
    Home => "home",
    Space => "space",
    ChevronDown => "chevron-down",
    ChevronUp => "chevron-up",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    OverflowHorizontal => "overflow-horizontal",
    VisibilityOn => "visibility-on",
    VisibilityOff => "visibility-off",
    Link => "link",
    Download => "download",
    Attachment => "attachment",
    Reaction => "reaction-add",
    MicOn => "mic-on",
    VideoCall => "video-call",
    Pin => "pin",
    Favourite => "favourite",
    Warning => "warning",
    Send => "send",
    History => "history",
    Time => "time",
    Devices => "devices",
    SignOut => "sign-out",
    Document => "document",
    Image => "image",
    Play => "play",
    Pause => "pause",
    Mention => "mention",
    Shield => "shield",
    Emoji => "reaction",
    SendSolid => "send-solid",
    LockSolid => "lock-solid",
    Sticker => "sticker",
    Block => "block",
    LeftPanelClose => "left-panel-close",
    ErrorSolid => "error-solid",
    CheckCircleSolid => "check-circle-solid",
    InfoSolid => "info-solid",
    Help => "help",
    Explore => "explore",
    Public => "public",
    VideoCallSolid => "video-call-solid",
    VoiceCall => "voice-call",
    Unpin => "unpin",
    TextFormatting => "text-formatting",
    Bold => "bold",
    Italics => "italic",
    Strikethrough => "strikethrough",
    InlineCode => "inline-code",
    Quote => "quote",
    Computer => "computer",
    Keyboard => "keyboard",
    RotateLeft => "rotate-left",
    RotateRight => "rotate-right",
}

/// Handles built so far, one per icon: a handle is built from the bytes once, then cloned.
static HANDLES: [OnceLock<svg::Handle>; Icon::ALL.len()] =
    [const { OnceLock::new() }; Icon::ALL.len()];

impl Icon {
    /// The SVG handle of the icon, built on first use.
    pub fn handle(self) -> svg::Handle {
        HANDLES[self as usize]
            .get_or_init(|| svg::Handle::from_memory(self.bytes()))
            .clone()
    }
}

/// The icon at `size` logical pixels square, drawn in `color`. The file is `currentColor`,
/// so `color` tints the whole glyph.
pub fn icon<'a, M: 'a>(icon: Icon, size: f32, color: Color) -> Element<'a, M> {
    svg(icon.handle())
        .width(size)
        .height(size)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// An icon-only button with the accessible name `label` (D27), shown as its tooltip below the
/// button. The look is [`icon_trigger`]'s.
pub fn icon_button_labelled<'a, M: Clone + 'a>(
    icon: Icon,
    size: f32,
    on_press: Option<M>,
    label: &str,
) -> Element<'a, M> {
    icon_button_labelled_at(icon, size, on_press, label, Position::Bottom)
}

/// [`icon_button_labelled`] with its tooltip at `position` beside the button, for the controls
/// whose tooltip is not below them.
pub fn icon_button_labelled_at<'a, M: Clone + 'a>(
    icon: Icon,
    size: f32,
    on_press: Option<M>,
    label: &str,
    position: Position,
) -> Element<'a, M> {
    tooltip(
        accessible::labelled(icon_trigger_of(icon, size, on_press, false), label),
        label,
        position,
    )
}

/// An icon-only button as a [`Button`], so it can be the trigger of [`super::menu::menu_button`]
/// (which takes a `Button`). The background is a secondary action background on hover and
/// press, the glyph is `icon_primary`, or `icon_disabled` when `on_press` is `None` (the button
/// is then disabled). It takes the keyboard focus like any button.
///
/// It has no accessible name of its own: a labelled icon button is [`icon_button_labelled`],
/// which adds the label ([`accessible::labelled`], D27) and a tooltip.
pub fn icon_trigger<'a, M: Clone + 'a>(
    icon: Icon,
    size: f32,
    on_press: Option<M>,
) -> Button<'a, M> {
    icon_trigger_of(icon, size, on_press, true)
}

/// [`icon_trigger`], with the [`accessible::IconOnly`] mark when `marked`. A labelled button is
/// not marked: its label is its name in the drive tree.
fn icon_trigger_of<'a, M: Clone + 'a>(
    icon: Icon,
    size: f32,
    on_press: Option<M>,
    marked: bool,
) -> Button<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let glyph = if on_press.is_some() {
        colors.icon_primary
    } else {
        colors.icon_disabled
    };
    let glyph_icon = self::icon(icon, size, glyph);
    let content = if marked {
        accessible::tagged(glyph_icon, accessible::IconOnly)
    } else {
        glyph_icon
    };
    trigger_around(content, glyph, on_press)
}

/// A button with the look of [`icon_trigger`] around any `content` (an emoji glyph in the
/// message action bar), so it lines up with the icon buttons beside it.
pub fn trigger_around<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    glyph: Color,
    on_press: Option<M>,
) -> Button<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let hovered = colors.bg_action_secondary_hovered;
    let pressed = colors.bg_action_secondary_pressed;
    let radius = tokens.radius.md;
    button(content)
        .padding(tokens.space.x2)
        .on_press_maybe(on_press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                button::Status::Hovered => Some(Background::Color(hovered)),
                button::Status::Pressed => Some(Background::Color(pressed)),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style {
                background,
                text_color: glyph,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
}

/// The side of a round icon button (its hit area), in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconButtonSize {
    /// 28 px square.
    Small,
    /// 32 px square.
    Medium,
}

impl IconButtonSize {
    /// The side of the button, in logical pixels.
    pub const fn side(self) -> f32 {
        match self {
            IconButtonSize::Small => 28.0,
            IconButtonSize::Medium => 32.0,
        }
    }
}

/// The side of the glyph of a round icon button, in logical pixels, whatever the button's size.
const ROUND_GLYPH_SIZE: f32 = 20.0;

/// An icon-only button, `size` square, as a [`Button`] (Element's round icon button): the glyph
/// centred in it, no padding, a fully round background. The glyph is `icon_secondary`, or
/// `icon_disabled` when `on_press` is `None` (the button is then disabled and sends nothing).
/// The background is none at rest, `bg_action_tertiary_hovered` when hovered and
/// `bg_action_tertiary_selected` when pressed. It takes the keyboard focus like any button.
///
/// It has no accessible name of its own: [`round_icon_button_labelled`] adds the label
/// ([`accessible::labelled`], D27) and a tooltip. It is a [`Button`] so it can be the trigger
/// of a menu ([`super::menu::menu_button`]).
pub fn round_icon_button<'a, M: Clone + 'a>(
    icon: Icon,
    size: IconButtonSize,
    on_press: Option<M>,
) -> Button<'a, M> {
    round_icon_button_of(icon, size, on_press, true)
}

/// [`round_icon_button`], with the [`accessible::IconOnly`] mark when `marked` (see
/// [`icon_trigger_of`]).
fn round_icon_button_of<'a, M: Clone + 'a>(
    icon: Icon,
    size: IconButtonSize,
    on_press: Option<M>,
    marked: bool,
) -> Button<'a, M> {
    let tokens = theme::active();
    let colors = &tokens.colors;
    let glyph = if on_press.is_some() {
        colors.icon_secondary
    } else {
        colors.icon_disabled
    };
    let hovered = colors.bg_action_tertiary_hovered;
    let pressed = colors.bg_action_tertiary_selected;
    let radius = tokens.radius.full;
    let side = size.side();
    let glyph_box = container(self::icon(icon, ROUND_GLYPH_SIZE, glyph)).center(Length::Fill);
    let content: Element<'a, M> = if marked {
        accessible::tagged(glyph_box, accessible::IconOnly)
    } else {
        glyph_box.into()
    };
    button(content)
        .width(side)
        .height(side)
        .padding(0)
        .on_press_maybe(on_press)
        .style(move |_: &iced::Theme, status| {
            let background = match status {
                button::Status::Hovered => Some(Background::Color(hovered)),
                button::Status::Pressed => Some(Background::Color(pressed)),
                button::Status::Active | button::Status::Disabled => None,
            };
            button::Style {
                background,
                text_color: glyph,
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        })
}

/// [`round_icon_button`] with its accessible name `label` (D27), shown as its tooltip at
/// `position`. The look is [`round_icon_button`]'s.
pub fn round_icon_button_labelled<'a, M: Clone + 'a>(
    icon: Icon,
    size: IconButtonSize,
    on_press: Option<M>,
    label: &str,
    position: Position,
) -> Element<'a, M> {
    tooltip(
        accessible::labelled(round_icon_button_of(icon, size, on_press, false), label),
        label,
        position,
    )
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::collections::HashSet;

    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::{Id, Operation};
    use iced::{Font, Pixels, Rectangle};
    use iced_test::runtime::user_interface::{Cache, UserInterface};

    use super::*;
    use crate::widgets::accessible::AccessibleLabel;

    /// The accessible names an operation reports, read as `tools/ui-dump` reads them.
    #[derive(Default)]
    struct Names(Vec<String>);

    impl Operation for Names {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
            if let Some(label) = state.downcast_ref::<AccessibleLabel>() {
                self.0.push(label.0.clone());
            }
        }
    }

    #[test]
    fn icon_button_labelled_exposes_label() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            Font::DEFAULT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("a tiny-skia renderer");
        let element: Element<'_, ()> = icon_button_labelled(Icon::Close, 16.0, Some(()), "Close");
        let mut ui = UserInterface::build(
            element,
            iced::Size::new(64.0, 64.0),
            Cache::default(),
            &mut renderer,
        );
        let mut names = Names::default();
        ui.operate(&renderer, &mut names);
        assert_eq!(names.0, ["Close"]);
    }

    #[test]
    fn every_icon_is_an_svg_on_the_24_grid() {
        for icon in Icon::ALL {
            let bytes = icon.bytes();
            assert!(bytes.starts_with(b"<svg"), "{} is not an svg", icon.name());
            let text = String::from_utf8_lossy(bytes);
            assert!(
                text.contains(r#"viewBox="0 0 24 24""#),
                "{} has no 24x24 viewBox",
                icon.name()
            );
            assert!(
                text.trim_end().ends_with("</svg>"),
                "{} is not a closed svg",
                icon.name()
            );
            assert!(
                text.contains(r#"fill="currentColor""#),
                "{} is not tinted by currentColor",
                icon.name()
            );
        }
    }

    #[test]
    fn icon_names_are_unique() {
        let names: HashSet<&str> = Icon::ALL.iter().map(|icon| icon.name()).collect();
        assert_eq!(names.len(), Icon::ALL.len());
        assert!(Icon::ALL.iter().all(|icon| !icon.name().is_empty()));
    }

    #[test]
    fn handle_cache_gives_the_bytes_of_each_icon_and_keeps_them() {
        for icon in Icon::ALL {
            assert_eq!(icon.handle(), svg::Handle::from_memory(icon.bytes()));
            assert_eq!(
                icon.handle(),
                icon.handle(),
                "{} changes handle",
                icon.name()
            );
        }
    }

    #[test]
    fn icon_button_sizes_are_28_and_32() {
        assert_eq!(IconButtonSize::Small.side(), 28.0);
        assert_eq!(IconButtonSize::Medium.side(), 32.0);
    }

    #[test]
    fn different_icons_have_different_handles() {
        for (i, first) in Icon::ALL.iter().enumerate() {
            for second in &Icon::ALL[i + 1..] {
                assert_ne!(first.handle(), second.handle(), "{first:?} == {second:?}");
            }
        }
    }
}

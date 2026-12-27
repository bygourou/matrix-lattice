//! The editor over the whole window, and the settings page of the mod.

use iced::alignment::Vertical;
use iced::widget::{Space, column, container, row};
use iced::{Alignment, Background, Border, Element, Length};

use super::editor::{Editor, Ratio, Thickness, ToolKind};
use super::{Message, Phase, State};
use crate::image_edit::codec::{MAX_PIXELS, Refusal};
use crate::t;
use crate::theme::fonts::{self, text};
use crate::theme::ink::INKS;
use crate::theme::{self, Tokens};
use crate::widgets::button::{self, Kind, Size};
use crate::widgets::colour_picker::swatch;
use crate::widgets::focusable::focusable;
use crate::widgets::icon::{Icon, IconButtonSize, round_icon_button_labelled};
use crate::widgets::image_surface::surface;
use crate::widgets::radio::radio_group;
use crate::widgets::toggle::toggle;
use crate::widgets::tooltip::Position;

/// The ID of the editor: the Tab key goes round inside it.
pub const PANEL: &str = "image-editor";
/// Diameter of a colour, in px.
const SWATCH: f32 = 24.0;
/// Width of the ring of the colour chosen, in px.
const RING: f32 = 2.0;

type Line<'a> = Element<'a, Message>;

/// A button the Tab key reaches. `chosen` is the tool or the option in use.
fn act<'a>(kind: Kind, label: &str, message: Option<Message>) -> Line<'a> {
    focusable(
        button::sized(kind, label, message.clone(), Size::Small),
        label,
        message,
    )
}

/// One of several choices: filled when it is the one in use.
fn choice<'a>(label: &str, chosen: bool, message: Message) -> Line<'a> {
    let kind = if chosen {
        Kind::Primary
    } else {
        Kind::Tertiary
    };
    act(kind, label, Some(message))
}

fn icon_act<'a>(glyph: Icon, label: &str, message: Message) -> Line<'a> {
    focusable(
        round_icon_button_labelled(
            glyph,
            IconButtonSize::Small,
            Some(message.clone()),
            label,
            Position::Bottom,
        ),
        label,
        Some(message),
    )
}

/// A line of small, quiet text.
fn quiet<'a>(tokens: &Tokens, line: String) -> Line<'a> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

fn tool_name(tool: ToolKind) -> String {
    match tool {
        ToolKind::Cover => t!("mod-image-editor-tool-solid"),
        ToolKind::Pixelate => t!("mod-image-editor-tool-pixelate"),
        ToolKind::Crop => t!("mod-image-editor-tool-crop"),
        ToolKind::Pen => t!("mod-image-editor-tool-pen"),
        ToolKind::Outline => t!("mod-image-editor-tool-rectangle"),
        ToolKind::Arrow => t!("mod-image-editor-tool-arrow"),
    }
}

/// What the tool does, in one line.
fn tool_hint(tool: ToolKind) -> String {
    match tool {
        ToolKind::Cover => t!("mod-image-editor-tool-solid-hint"),
        ToolKind::Pixelate => t!("mod-image-editor-pixelate-warning"),
        ToolKind::Crop => t!("mod-image-editor-tool-crop-hint"),
        ToolKind::Pen => t!("mod-image-editor-tool-pen-hint"),
        ToolKind::Outline => t!("mod-image-editor-tool-rectangle-hint"),
        ToolKind::Arrow => t!("mod-image-editor-tool-arrow-hint"),
    }
}

impl State {
    /// The editor, for the whole window. `None` while no picture is open.
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let session = self.session.as_ref()?;
        let tokens = theme::active();
        let space = tokens.space;
        let content: Line<'_> = match &session.phase {
            Phase::Opening => notice(&tokens, t!("mod-image-editor-opening")),
            Phase::Refused(refusal) => notice(
                &tokens,
                match refusal {
                    Refusal::TooLarge => {
                        t!("mod-image-editor-too-large", max = MAX_PIXELS / 1_000_000)
                    }
                    Refusal::Animated => t!("mod-image-editor-animated"),
                    Refusal::Unsupported | Refusal::Damaged => t!("mod-image-editor-damaged"),
                },
            ),
            Phase::Open(editor) => editor.view(&tokens),
        };
        let background = theme::colour::opaque(tokens.colors.bg_canvas_default);
        Some(
            container(content)
                .id(PANEL)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding([space.x3, space.x4])
                .style(move |_: &iced::Theme| container::Style {
                    background: Some(Background::Color(background)),
                    ..container::Style::default()
                })
                .into(),
        )
    }

    /// The settings page.
    pub(super) fn page(&self, tokens: &Tokens) -> Element<'_, Message> {
        let colours = &tokens.colors;
        let settings = self.settings.as_ref();
        let mut lines = column![
            quiet(tokens, t!("mod-image-editor-description")),
            toggle(
                t!("mod-image-editor-open-on-paste"),
                settings.is_some_and(|settings| settings.open_on_paste),
                settings.map(|_| Message::OpenOnPaste),
            ),
        ]
        .spacing(tokens.space.x4)
        .width(Length::Fill);
        if let Some(settings) = settings {
            let (solid, pixelate) = (
                t!("mod-image-editor-hide-solid"),
                t!("mod-image-editor-hide-pixelate"),
            );
            lines = lines.push(
                column![
                    text(t!("mod-image-editor-hide-with"))
                        .size(tokens.font.size_body_md)
                        .color(colours.text_primary),
                    radio_group(
                        &[(false, solid.as_str()), (true, pixelate.as_str())],
                        Some(settings.pixelate),
                        Message::StartPixelated,
                    ),
                    quiet(tokens, t!("mod-image-editor-pixelate-warning")),
                ]
                .spacing(tokens.space.x2),
            );
        } else if !self.failed {
            lines = lines.push(quiet(tokens, t!("mod-image-editor-loading")));
        }
        if self.failed {
            lines = lines.push(
                text(t!("mod-image-editor-failed"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_critical_primary),
            );
        }
        lines.into()
    }
}

/// The title of the editor.
fn title<'a>(tokens: &Tokens) -> Line<'a> {
    text(t!("mod-image-editor-title"))
        .size(tokens.font.size_heading_sm)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

/// The editor without a picture: why, and the way out.
fn notice<'a>(tokens: &Tokens, line: String) -> Line<'a> {
    let body = column![
        text(line)
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary)
            .center(),
        act(
            Kind::Secondary,
            &t!("mod-image-editor-close"),
            Some(Message::Leave)
        ),
    ]
    .spacing(tokens.space.x4)
    .align_x(Alignment::Center);
    column![title(tokens), container(body).center(Length::Fill)].into()
}

impl Editor {
    fn view<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let space = tokens.space;
        let size = self.size();
        let label = t!(
            "mod-image-editor-picture",
            width = size.width.round().to_string(),
            height = size.height.round().to_string(),
            tool = tool_name(self.tool)
        );
        let picture = surface(
            self.preview(),
            self.missing(),
            self.surface_tool(),
            &label,
            Message::Surface,
        );
        column![
            self.head(tokens),
            self.tools(tokens),
            self.options(tokens),
            container(picture).width(Length::Fill).height(Length::Fill),
            self.foot(tokens),
        ]
        .spacing(space.x2)
        .into()
    }

    /// The title, and what goes back.
    fn head<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let reset = (!self.edit().is_empty()).then_some(Message::Reset);
        row![
            title(tokens),
            Space::new().width(Length::Fill),
            act(
                Kind::Tertiary,
                &t!("mod-image-editor-undo"),
                self.can_undo().then_some(Message::Undo)
            ),
            act(
                Kind::Tertiary,
                &t!("mod-image-editor-redo"),
                self.can_redo().then_some(Message::Redo)
            ),
            act(Kind::Tertiary, &t!("mod-image-editor-reset"), reset),
        ]
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center)
        .into()
    }

    fn tools<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let tools = ToolKind::ALL.into_iter().map(|tool| {
            let name = tool_name(tool);
            crate::widgets::tooltip::tooltip(
                choice(&name, tool == self.tool, Message::Tool(tool)),
                &t!(
                    "mod-image-editor-with-key",
                    name = name.as_str(),
                    key = tool.key().to_uppercase()
                ),
                Position::Bottom,
            )
        });
        row(tools)
            .spacing(tokens.space.x1)
            .wrap()
            .vertical_spacing(tokens.space.x1)
            .into()
    }

    /// What the tool in use can be set to.
    fn options<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let mut options: Vec<Line<'a>> = Vec::new();
        if let Some(chosen) = self.ink() {
            for (at, (name, ink)) in INKS.into_iter().enumerate() {
                options.push(ink_button(tokens, at, name, ink.into(), at == chosen));
            }
        }
        match self.tool {
            ToolKind::Pen | ToolKind::Outline | ToolKind::Arrow => {
                options.push(Space::new().width(tokens.space.x2).into());
                for thickness in Thickness::ALL {
                    let name = match thickness {
                        Thickness::Thin => t!("mod-image-editor-size-thin"),
                        Thickness::Medium => t!("mod-image-editor-size-medium"),
                        Thickness::Thick => t!("mod-image-editor-size-thick"),
                    };
                    let message = Message::Thickness(thickness);
                    options.push(choice(&name, thickness == self.thickness, message));
                }
            }
            ToolKind::Crop => {
                options.push(icon_act(
                    Icon::RotateLeft,
                    &t!("mod-image-editor-rotate-left"),
                    Message::RotateLeft,
                ));
                options.push(icon_act(
                    Icon::RotateRight,
                    &t!("mod-image-editor-rotate-right"),
                    Message::RotateRight,
                ));
                for (name, message) in [
                    (t!("mod-image-editor-flip-across"), Message::FlipAcross),
                    (t!("mod-image-editor-flip-down"), Message::FlipDown),
                ] {
                    options.push(act(Kind::Tertiary, &name, Some(message)));
                }
                for ratio in Ratio::ALL {
                    let name = match ratio {
                        Ratio::Free => t!("mod-image-editor-ratio-free"),
                        Ratio::Of(1, 1) => t!("mod-image-editor-ratio-square"),
                        Ratio::Of(across, down) => {
                            t!("mod-image-editor-ratio", across = across, down = down)
                        }
                    };
                    options.push(choice(&name, ratio == self.ratio, Message::Ratio(ratio)));
                }
                options.push(act(
                    Kind::Tertiary,
                    &t!("mod-image-editor-crop-all"),
                    self.edit().crop.map(|_| Message::KeepAll),
                ));
            }
            ToolKind::Cover | ToolKind::Pixelate => {}
        }
        let hint = match self.tool {
            // Said once, where it matters, and seen before the first drag.
            ToolKind::Pixelate => text(tool_hint(self.tool))
                .size(tokens.font.size_body_sm)
                .color(tokens.colors.text_warning_primary)
                .into(),
            tool => quiet(tokens, tool_hint(tool)),
        };
        let mut lines = column![].spacing(tokens.space.x1);
        if !options.is_empty() {
            lines = lines.push(
                row(options)
                    .spacing(tokens.space.x1)
                    .align_y(Vertical::Center)
                    .wrap()
                    .vertical_spacing(tokens.space.x1),
            );
        }
        lines.push(hint).into()
    }

    /// The size of what is sent and the way out, or the question before the changes are lost.
    fn foot<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let space = tokens.space;
        if self.is_asking() {
            return row![
                text(t!("mod-image-editor-discard-question"))
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_primary)
                    .width(Length::Fill),
                act(
                    Kind::DestructiveSecondary,
                    &t!("mod-image-editor-discard"),
                    Some(Message::Discard)
                ),
                act(
                    Kind::Primary,
                    &t!("mod-image-editor-keep"),
                    Some(Message::KeepEditing)
                ),
            ]
            .spacing(space.x2)
            .align_y(Alignment::Center)
            .into();
        }
        let keys = match self.tool {
            ToolKind::Crop => t!("mod-image-editor-keys-crop"),
            ToolKind::Pen => String::new(),
            _ => t!("mod-image-editor-keys-place"),
        };
        row![
            container(quiet(tokens, keys)).width(Length::Fill),
            act(
                Kind::Secondary,
                &t!("mod-image-editor-cancel"),
                Some(Message::Leave)
            ),
            act(
                Kind::Primary,
                &t!("mod-image-editor-done"),
                Some(Message::Done)
            ),
        ]
        .spacing(space.x2)
        .align_y(Alignment::Center)
        .into()
    }
}

/// A colour to draw with, in a ring when it is the one in use.
fn ink_button<'a>(
    tokens: &Tokens,
    at: usize,
    name: &str,
    colour: iced::Color,
    chosen: bool,
) -> Line<'a> {
    let name = match name {
        "white" => t!("mod-image-editor-ink-white"),
        "red" => t!("mod-image-editor-ink-red"),
        "orange" => t!("mod-image-editor-ink-orange"),
        "yellow" => t!("mod-image-editor-ink-yellow"),
        "green" => t!("mod-image-editor-ink-green"),
        "blue" => t!("mod-image-editor-ink-blue"),
        _ => t!("mod-image-editor-ink-black"),
    };
    let label = t!("mod-image-editor-colour", name = name.as_str());
    let ring = if chosen {
        tokens.colors.border_focused
    } else {
        iced::Color::TRANSPARENT
    };
    let disc =
        container(swatch(colour, SWATCH))
            .padding(RING + 1.0)
            .style(move |_: &iced::Theme| container::Style {
                border: Border {
                    color: ring,
                    width: RING,
                    radius: SWATCH.into(),
                },
                ..container::Style::default()
            });
    let message = Message::Ink(at);
    crate::widgets::tooltip::tooltip(
        focusable(
            iced::widget::button(disc)
                .padding(0)
                .on_press(message.clone())
                .style(|_: &iced::Theme, _| iced::widget::button::Style::default()),
            &label,
            Some(message),
        ),
        &label,
        Position::Bottom,
    )
}

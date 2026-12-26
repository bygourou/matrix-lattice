use iced::widget::{Space, column, themer};

use super::*;
use crate::theme::custom::recipe::{
    ACCENT_PRESETS, CONTRAST_MAX, CONTRAST_NORMAL, TRANSPARENCY_MAX, TRANSPARENCY_MIN,
};
use crate::theme::{self, fonts};
use crate::widgets::button::{Kind, Size};
use crate::widgets::colour_picker::swatch;
use crate::widgets::focusable::focusable;
use crate::widgets::pad::slider;
use crate::widgets::separator;
use crate::widgets::shadow::shadowed;

/// The ID of the panel: the Tab key goes round inside it.
pub const PANEL: &str = "theme-editor";
/// Width of the panel, in px. A narrower window gives it all its width.
const WIDTH: f32 = 384.0;
/// Diameter of the colour of a row, in px.
const SWATCH: f32 = 32.0;
/// Diameter of a ready-made colour, in px.
const PRESET: f32 = 28.0;

type Line<'a> = Element<'a, super::super::Message>;

/// The editor's message, for the mod.
fn said(message: Message) -> super::super::Message {
    super::super::Message::Editor(message)
}

/// A button the Tab key reaches.
fn act<'a>(kind: Kind, label: &str, message: Option<Message>) -> Line<'a> {
    let message = message.map(said);
    focusable(
        button::sized(kind, label, message.clone(), Size::Small),
        label,
        message,
    )
}

/// A line of small, quiet text.
fn quiet<'a>(tokens: &Tokens, line: String) -> Line<'a> {
    text(line)
        .size(tokens.font.size_body_sm)
        .color(tokens.colors.text_secondary)
        .into()
}

/// The title of a part of the panel.
fn heading<'a>(tokens: &Tokens, line: String) -> Line<'a> {
    text(line)
        .size(tokens.font.size_body_lg)
        .font(fonts::weight(tokens.font.weight_semibold))
        .color(tokens.colors.text_primary)
        .into()
}

/// The name of a colour, and what it is used for.
fn part_names(part: Part) -> (String, String) {
    match part {
        Part::Background => (
            t!("theme-editor-background"),
            t!("theme-editor-background-hint"),
        ),
        Part::Text => (t!("theme-editor-text"), t!("theme-editor-text-hint")),
        Part::Accent => (t!("theme-editor-accent"), t!("theme-editor-accent-hint")),
        Part::Links => (t!("theme-editor-links"), t!("theme-editor-links-hint")),
    }
}

impl State {
    /// The panel of the open editor, on the right of the window: the app stays in view beside it.
    /// `None` when the editor is closed.
    pub fn editor_view<'a>(&self) -> Option<Element<'a, super::super::Message>> {
        let editor = self.editing.as_ref()?;
        // The standard colours, whatever the draft makes of the app.
        let tokens = Arc::new(self.standard_tokens());
        let iced_theme = tokens.iced_theme("Lattice theme editor");
        let panel = theme::scoped(Arc::clone(&tokens), || editor.panel(&tokens));
        Some(
            themer(Some(iced_theme), panel)
                .text_color(|theme: &iced::Theme| theme.palette().text)
                .into(),
        )
    }
}

impl Editor {
    fn panel<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let space = tokens.space;
        let radius = tokens.radius.xl;
        let surface = opaque(tokens.colors.bg_canvas_default);
        let line = tokens.colors.border_interactive_secondary;
        let body = scroll::vertical(
            column(self.body(tokens))
                .spacing(space.x4)
                .padding([space.x1, space.x1])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill);
        let content = column![
            text(t!("theme-editor-title"))
                .size(tokens.font.size_heading_sm)
                .font(fonts::weight(tokens.font.weight_semibold))
                .color(tokens.colors.text_primary),
            body,
            separator::horizontal(),
            self.foot(tokens),
        ]
        .spacing(space.x3);
        let card = container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(space.x5)
            .style(move |_: &iced::Theme| container::Style {
                background: Some(Background::Color(surface)),
                border: iced::Border {
                    color: line,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..container::Style::default()
            });
        container(iced::widget::opaque(shadowed(
            card,
            tokens.shadow.floating,
            radius,
        )))
        .id(PANEL)
        .max_width(WIDTH)
        .padding(space.x2)
        .height(Length::Fill)
        .into()
    }

    fn body<'a>(&self, tokens: &Tokens) -> Vec<Line<'a>> {
        let space = tokens.space;
        let mut lines = vec![quiet(tokens, t!("theme-editor-intro"))];
        if self.solo {
            lines.push(quiet(tokens, t!("theme-editor-solo")));
        } else if self.others {
            lines.push(quiet(tokens, t!("theme-editor-others")));
        }
        let name = t!("theme-editor-name");
        lines.push(
            text_field(Some(&name), &self.name, &name, |name| {
                said(Message::Name(ThemeText(name)))
            })
            .into(),
        );
        lines.push(self.sample());
        let (text_low, links_low) = self.hard_to_read();
        if text_low || links_low {
            lines.push(self.warning(tokens, text_low));
        }

        lines.push(heading(tokens, t!("theme-editor-colours")));
        for part in Part::ALL {
            let (name, hint) = part_names(part);
            let reset = self
                .draft
                .recipe
                .pick(part)
                .map(|_| Message::ResetPart(part));
            lines.push(self.colour_row(tokens, Slot::Part(part), name, Some(hint), reset));
            if part == Part::Accent {
                lines.push(self.presets(tokens));
            }
        }
        if self.draft.recipe.pick(Part::Background).is_some() {
            lines.push(quiet(tokens, t!("theme-editor-both-modes")));
        }
        lines.push(self.image_button(
            Kind::Secondary,
            t!("theme-editor-picture-colours"),
            ImageUse::Colours,
        ));

        lines.push(heading(tokens, t!("theme-editor-behind")));
        lines.push(self.backdrop_part(tokens));

        lines.push(heading(tokens, t!("theme-editor-panels")));
        lines.push(self.panels_part(tokens));

        let advanced = if self.advanced {
            t!("theme-editor-advanced-hide")
        } else {
            t!("theme-editor-advanced-show")
        };
        lines.push(act(
            Kind::Tertiary,
            &advanced,
            Some(Message::Advanced(!self.advanced)),
        ));
        if self.advanced {
            lines.push(self.advanced_part(tokens));
        }
        lines.push(Space::new().height(space.x2).into());
        lines
    }

    /// A few messages in the colours of the draft: what each colour is for, seen even when the
    /// panel covers the app.
    fn sample<'a>(&self) -> Line<'a> {
        let draft = Arc::new(self.preview.clone());
        theme::scoped(Arc::clone(&draft), || {
            let (c, font, space) = (&draft.colors, &draft.font, draft.space);
            let word =
                |line: String, colour: Color| text(line).size(font.size_body_md).color(colour);
            let canvas = opaque(c.bg_canvas_default);
            let panel = opaque(c.bg_subtle_secondary);
            let edge = c.border_interactive_secondary;
            let radius = draft.radius.md;
            let filled = |colour: Color, line: f32| {
                move |_: &iced::Theme| container::Style {
                    background: Some(Background::Color(colour)),
                    border: iced::Border {
                        color: edge,
                        width: line,
                        radius: radius.into(),
                    },
                    ..container::Style::default()
                }
            };
            let label = |fill: Color| {
                container(
                    text(t!("theme-editor-sample-button"))
                        .size(font.size_body_sm)
                        .color(c.text_on_solid_primary),
                )
                .padding([space.x1, space.x3])
                .style(filled(fill, 0.0))
            };
            let message = column![
                row![
                    word(t!("theme-editor-sample-name"), c.text_decorative_2),
                    word(t!("theme-editor-sample-time"), c.text_secondary),
                ]
                .spacing(space.x2),
                word(t!("theme-editor-sample-message"), c.text_primary),
                word(t!("theme-editor-sample-link"), c.text_link_external),
            ]
            .spacing(space.x1);
            let quoted = container(word(t!("theme-editor-sample-panel"), c.text_secondary))
                .width(Length::Fill)
                .padding([space.x1, space.x2])
                .style(filled(panel, 0.0));
            let last = row![
                label(c.bg_action_primary_rest),
                word(t!("theme-editor-sample-error"), c.text_critical_primary),
            ]
            .spacing(space.x3)
            .align_y(Alignment::Center);
            container(column![message, quoted, last].spacing(space.x2))
                .width(Length::Fill)
                .padding(space.x3)
                .style(filled(canvas, 1.0))
                .into()
        })
    }

    /// The colours are hard to read, and the button that moves them.
    fn warning<'a>(&self, tokens: &Tokens, on_text: bool) -> Line<'a> {
        let c = &tokens.colors;
        let line = if on_text {
            t!("theme-editor-unreadable-text")
        } else {
            t!("theme-editor-unreadable-links")
        };
        let edge = c.border_critical_subtle;
        let radius = tokens.radius.md;
        container(
            column![
                text(line)
                    .size(tokens.font.size_body_sm)
                    .color(c.text_primary),
                act(Kind::Secondary, &t!("theme-editor-fix"), Some(Message::Fix)),
            ]
            .spacing(tokens.space.x2),
        )
        .width(Length::Fill)
        .padding(tokens.space.x3)
        .style(move |_: &iced::Theme| container::Style {
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: radius.into(),
            },
            ..container::Style::default()
        })
        .into()
    }

    /// A colour: its swatch, its name, its code, and the picker under it when it is open.
    fn colour_row<'a>(
        &self,
        tokens: &Tokens,
        slot: Slot,
        name: String,
        hint: Option<String>,
        reset: Option<Message>,
    ) -> Line<'a> {
        let c = &tokens.colors;
        let colour = self.colour(slot);
        let open = self.open.as_ref().filter(|(open, _)| *open == slot);
        let code = colour::hex(colour);
        let mut names = column![
            text(name.clone())
                .size(tokens.font.size_body_md)
                .color(c.text_primary)
        ];
        if let Some(hint) = hint {
            names = names.push(quiet(tokens, hint));
        }
        let content = row![
            swatch(colour, SWATCH),
            names.width(Length::Fill),
            quiet(tokens, code.clone()),
        ]
        .spacing(tokens.space.x3)
        .align_y(Alignment::Center);
        let press = said(Message::Pick(slot));
        let mut line = row![focusable(
            button::content(content, Some(press.clone())).width(Length::Fill),
            &t!(
                "theme-editor-colour-label",
                name = name.as_str(),
                code = code.as_str()
            ),
            Some(press),
        )]
        .spacing(tokens.space.x1)
        .align_y(Alignment::Center);
        if let Some(reset) = reset {
            line = line.push(act(Kind::Tertiary, &t!("theme-editor-reset"), Some(reset)));
        }
        let mut lines = column![line].spacing(tokens.space.x3);
        if let Some((_, picker)) = open {
            lines = lines.push(
                container(picker.view(&name).map(|event| said(Message::Picker(event))))
                    .padding([0.0, tokens.space.x2]),
            );
        }
        lines.into()
    }

    /// The ready-made accent colours.
    fn presets<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let chosen = self.draft.recipe.pick(Part::Accent);
        let ring = tokens.colors.border_interactive_pressed;
        let discs = ACCENT_PRESETS.iter().map(|(key, pick)| {
            let label = preset_name(key);
            let press = said(Message::Preset(*pick));
            let on = chosen == Some(*pick);
            let disc = container(swatch(pick.colour(), PRESET)).padding(3).style(
                move |_: &iced::Theme| container::Style {
                    border: iced::Border {
                        color: ring,
                        width: if on { 2.0 } else { 0.0 },
                        radius: (PRESET / 2.0 + 3.0).into(),
                    },
                    ..container::Style::default()
                },
            );
            focusable(
                iced::widget::button(disc)
                    .padding(0)
                    .style(|_: &iced::Theme, _| iced::widget::button::Style::default())
                    .on_press(press.clone()),
                &label,
                Some(press),
            )
        });
        column![
            quiet(tokens, t!("theme-editor-presets")),
            row(discs).spacing(tokens.space.x0_5).wrap(),
        ]
        .spacing(tokens.space.x1)
        .padding([0.0, tokens.space.x2])
        .into()
    }

    /// A button that asks for an image; it says so while the image is read.
    fn image_button<'a>(&self, kind: Kind, label: String, image: ImageUse) -> Line<'a> {
        if self.image.is_some() {
            return act(kind, &t!("theme-editor-picture-reading"), None);
        }
        act(kind, &label, Some(Message::PickImage(image)))
    }

    /// What is behind the app: nothing, a gradient or a picture.
    fn backdrop_part<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let shown = self.backdrop_kind();
        let choice = |kind: BackdropKind, label: String| {
            let look = if kind == shown {
                Kind::Primary
            } else {
                Kind::Secondary
            };
            act(look, &label, Some(Message::Backdrop(kind)))
        };
        let mut lines: Vec<Line<'a>> = vec![
            row![
                choice(BackdropKind::Plain, t!("theme-editor-behind-none")),
                choice(BackdropKind::Gradient, t!("theme-editor-behind-gradient")),
                choice(BackdropKind::Picture, t!("theme-editor-behind-picture")),
            ]
            .spacing(tokens.space.x2)
            .wrap()
            .vertical_spacing(tokens.space.x2)
            .into(),
        ];
        match shown {
            BackdropKind::Plain => {}
            BackdropKind::Gradient => {
                for (slot, name) in [
                    (Slot::GradientFrom, t!("theme-editor-gradient-from")),
                    (Slot::GradientTo, t!("theme-editor-gradient-to")),
                ] {
                    lines.push(self.colour_row(tokens, slot, name, None, None));
                }
            }
            BackdropKind::Picture => {
                let mut row = row![self.image_button(
                    Kind::Secondary,
                    t!("theme-editor-picture-change"),
                    ImageUse::Background
                )]
                .spacing(tokens.space.x2)
                .align_y(Alignment::Center);
                if let Some(Picture::Picked(_, blurred)) = &self.draft.picture {
                    let label = t!("theme-editor-picture-blur");
                    let press = said(Message::Blur(!blurred));
                    row = row.push(act(
                        Kind::Secondary,
                        &t!("theme-editor-picture-use-colours"),
                        Some(Message::UsePictureColours),
                    ));
                    lines.push(row.wrap().vertical_spacing(tokens.space.x2).into());
                    lines.push(focusable(
                        checkbox(label.clone(), *blurred, Some(|on| said(Message::Blur(on)))),
                        &label,
                        Some(press),
                    ));
                } else {
                    lines.push(row.into());
                }
            }
        }
        column(lines).spacing(tokens.space.x2).into()
    }

    /// How the panels stand out, and how see-through they are.
    fn panels_part<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let mut lines: Vec<Line<'a>> = Vec::new();
        let contrast = self.draft.recipe.contrast();
        let label = t!("theme-editor-contrast");
        let mut head = row![
            text(label.clone())
                .size(tokens.font.size_body_md)
                .color(tokens.colors.text_primary)
                .width(Length::Fill)
        ]
        .align_y(Alignment::Center);
        if contrast.is_some() {
            head = head.push(act(
                Kind::Tertiary,
                &t!("theme-editor-reset"),
                Some(Message::ResetContrast),
            ));
        }
        lines.push(head.into());
        lines.push(slider(
            &label,
            0..=CONTRAST_MAX,
            contrast.unwrap_or(CONTRAST_NORMAL),
            |value| said(Message::Contrast(value)),
            said(Message::Released),
        ));
        if self.backdrop_kind() != BackdropKind::Plain {
            let label = t!("theme-editor-transparency");
            lines.push(
                text(label.clone())
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_primary)
                    .into(),
            );
            lines.push(slider(
                &label,
                TRANSPARENCY_MIN..=TRANSPARENCY_MAX,
                self.transparency()
                    .clamp(TRANSPARENCY_MIN, TRANSPARENCY_MAX),
                |value| said(Message::Transparency(value)),
                said(Message::Released),
            ));
        }
        column(lines).spacing(tokens.space.x1).into()
    }

    /// The token rows, for those who know them.
    fn advanced_part<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let name_hint = t!("w10-themes-token-placeholder");
        let value_hint = t!("w10-themes-value-placeholder");
        let remove = t!("w10-themes-remove-token");
        let mut lines: Vec<Line<'a>> = vec![quiet(tokens, t!("theme-editor-advanced-intro"))];
        for (index, part) in self.rows.iter().enumerate() {
            if self.is_replaced(part) {
                continue;
            }
            let shown = custom::parse_color(part.value.trim());
            let mut value = row![
                text_field(None, &part.value, &value_hint, move |value| {
                    said(Message::TokenValue(index, ThemeText(value)))
                })
                .width(Length::Fill)
            ]
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center);
            if let Some(colour) = shown {
                value = value.push(swatch(colour, tokens.font.size_heading_sm));
            }
            value = value.push(act(
                Kind::Tertiary,
                &remove,
                Some(Message::RemoveToken(index)),
            ));
            let mut both = column![
                text_field(None, &part.token, &name_hint, move |token| {
                    said(Message::TokenName(index, ThemeText(token)))
                }),
                value,
            ]
            .spacing(tokens.space.x1);
            if part.ignored {
                both = both.push(quiet(tokens, t!("theme-editor-token-unknown")));
            }
            lines.push(both.into());
        }
        lines.push(act(
            Kind::Secondary,
            &t!("w10-themes-add-token"),
            Some(Message::AddToken),
        ));
        column(lines).spacing(tokens.space.x3).into()
    }

    /// What went wrong or is asked, and the buttons that close the editor.
    fn foot<'a>(&self, tokens: &Tokens) -> Line<'a> {
        let space = tokens.space;
        if self.asking {
            return column![
                text(t!("theme-editor-ask"))
                    .size(tokens.font.size_body_md)
                    .color(tokens.colors.text_primary),
                row![
                    act(
                        Kind::Secondary,
                        &t!("theme-editor-keep"),
                        Some(Message::KeepEditing)
                    ),
                    act(
                        Kind::DestructivePrimary,
                        &t!("theme-editor-discard"),
                        Some(Message::Cancel)
                    ),
                ]
                .spacing(space.x2)
                .wrap()
                .vertical_spacing(space.x2),
            ]
            .spacing(space.x2)
            .into();
        }
        let saving = self.saving.is_some();
        let mut lines: Vec<Line<'a>> = Vec::new();
        if let Some(note) = self.note {
            lines.push(super::super::view::critical(tokens, note_text(note)));
        }
        let save = if saving {
            t!("theme-editor-saving")
        } else {
            t!("theme-editor-save")
        };
        let free = |message: Message| (!saving).then_some(message);
        lines.push(
            row![
                act(
                    Kind::Secondary,
                    &t!("theme-editor-undo"),
                    free(Message::Undo).filter(
                        |_| self.can_undo() || self.rows.last().is_some_and(|row| row.manual)
                    )
                ),
                Space::new().width(Length::Fill),
                act(
                    Kind::Secondary,
                    &t!("theme-editor-cancel"),
                    free(Message::Cancel)
                ),
                act(
                    Kind::Primary,
                    &save,
                    free(Message::Save).filter(|_| self.can_save())
                ),
            ]
            .spacing(space.x2)
            .align_y(Alignment::Center)
            .into(),
        );
        column(lines).spacing(space.x2).into()
    }

    /// Whether there is something to save, and nothing it waits for.
    fn can_save(&self) -> bool {
        self.image.is_none() && (self.is_changed() || self.added)
    }
}

fn note_text(note: EditNote) -> String {
    match note {
        EditNote::Colour => t!("w10-themes-err-colour"),
        EditNote::Empty => t!("theme-editor-err-empty"),
        EditNote::Name => t!("w10-themes-rename-invalid"),
        EditNote::TooLarge => t!("w10-themes-err-too-large"),
        EditNote::Failed => t!("w10-themes-err-save"),
        EditNote::Image => t!("theme-editor-picture-failed"),
        EditNote::ImageTooLarge => t!("w10-themes-image-too-large"),
    }
}

/// The name of a ready-made colour. The keys are data of `ui-kit`: each is written here for the
/// check of the translations.
fn preset_name(key: &str) -> String {
    match key {
        "theme-editor-preset-green" => t!("theme-editor-preset-green"),
        "theme-editor-preset-teal" => t!("theme-editor-preset-teal"),
        "theme-editor-preset-blue" => t!("theme-editor-preset-blue"),
        "theme-editor-preset-indigo" => t!("theme-editor-preset-indigo"),
        "theme-editor-preset-purple" => t!("theme-editor-preset-purple"),
        "theme-editor-preset-pink" => t!("theme-editor-preset-pink"),
        "theme-editor-preset-red" => t!("theme-editor-preset-red"),
        "theme-editor-preset-orange" => t!("theme-editor-preset-orange"),
        "theme-editor-preset-yellow" => t!("theme-editor-preset-yellow"),
        _ => t!("theme-editor-preset-grey"),
    }
}

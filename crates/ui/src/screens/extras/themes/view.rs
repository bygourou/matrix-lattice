use super::*;

/// The colour swatch of a token row: its colour, or none when the colour is not understood.
pub(super) fn swatch<'a>(tokens: &Tokens, value: &str) -> Element<'a, Message> {
    let colour = custom::parse_color(value);
    let size = tokens.font.size_body_md;
    container(text(""))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_| container::Style {
            background: colour.map(Background::Color),
            ..container::Style::default()
        })
        .into()
}

pub(super) fn critical<'a>(tokens: &Tokens, line: String) -> Element<'a, Message> {
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_critical_primary)
        .into()
}

impl State {
    /// Renders the Themes page: the list, or the token editor when open.
    pub fn view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        if let Some(editor) = &self.editing {
            return self.editor_view(tokens, editor);
        }
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-intro"))
                .size(tokens.font.size_body_md)
                .color(colours.text_secondary)
                .into(),
        ];
        match &self.themes {
            Some(list) if list.is_empty() => lines.push(
                text(t!("w10-themes-empty"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            ),
            Some(list) => {
                for (index, slot) in list.iter().enumerate() {
                    lines.push(self.theme_block(tokens, index, list.len(), slot));
                }
            }
            None if self.failed => lines.push(critical(tokens, t!("w10-themes-failed"))),
            None => lines.push(
                text(t!("w10-themes-loading"))
                    .size(tokens.font.size_body_md)
                    .color(colours.text_secondary)
                    .into(),
            ),
        }
        if self.error {
            lines.push(critical(tokens, t!("w10-themes-action-failed")));
        }
        lines.push(self.import_view(tokens));
        scroll::vertical(
            column(lines)
                .spacing(tokens.space.x4)
                .padding([0.0, tokens.space.x4])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .into()
    }

    /// One theme of the list: its switch, its move buttons, and for a user theme its actions.
    pub(super) fn theme_block<'a>(
        &self,
        tokens: &Tokens,
        index: usize,
        count: usize,
        slot: &Slot,
    ) -> Element<'a, Message> {
        let id = slot.stored.id.clone();
        let switch_id = id.clone();
        let switch = toggle(
            slot.stored.name.clone(),
            slot.stored.enabled,
            Some(move |on: bool| Message::ToggleEnabled(switch_id.clone(), on)),
        );
        let up = t!("w10-themes-up");
        let down = t!("w10-themes-down");
        let mut actions: Vec<Element<'a, Message>> = vec![
            button::labelled(
                button::secondary(&up, (index > 0).then(|| Message::MoveUp(id.clone()))),
                &up,
            ),
            button::labelled(
                button::secondary(
                    &down,
                    (index + 1 < count).then(|| Message::MoveDown(id.clone())),
                ),
                &down,
            ),
        ];
        let mut lines: Vec<Element<'a, Message>> = vec![switch];
        if slot.stored.bundled {
            lines.push(
                text(t!("w10-themes-bundled"))
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary)
                    .into(),
            );
        } else {
            let edit = t!("w10-themes-edit");
            let rename = t!("w10-themes-rename");
            let delete = t!("w10-themes-delete");
            actions.push(button::labelled(
                button::secondary(
                    &edit,
                    slot.parsed.as_ref().map(|_| Message::EditStart(id.clone())),
                ),
                &edit,
            ));
            actions.push(button::labelled(
                button::secondary(&rename, Some(Message::RenameStart(id.clone()))),
                &rename,
            ));
            actions.push(button::labelled(
                button::destructive_secondary(&delete, Some(Message::DeleteAsk(id.clone()))),
                &delete,
            ));
            if slot.parsed.is_none() {
                lines.push(critical(tokens, t!("w10-themes-unreadable")));
            }
            if let Some((renamed, typed)) = &self.renaming
                && *renamed == id
            {
                let label = t!("w10-themes-name");
                lines.push(
                    text_field(Some(label.as_str()), typed, &label, Message::RenameInput).into(),
                );
                if self.rename_invalid {
                    lines.push(critical(tokens, t!("w10-themes-rename-invalid")));
                }
                let save = t!("w10-themes-save");
                let cancel = t!("w10-themes-cancel");
                lines.push(
                    row![
                        button::labelled(button::primary(&save, Some(Message::RenameSave)), &save),
                        button::labelled(
                            button::secondary(&cancel, Some(Message::RenameCancel)),
                            &cancel
                        ),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
            }
            if self.confirm_delete.as_deref() == Some(id.as_str()) {
                let yes = t!("w10-themes-delete-yes");
                let no = t!("w10-themes-cancel");
                lines.push(
                    text(t!("w10-themes-delete-confirm"))
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_critical_primary)
                        .into(),
                );
                lines.push(
                    row![
                        button::labelled(
                            button::destructive_primary(&yes, Some(Message::DeleteConfirm)),
                            &yes
                        ),
                        button::labelled(button::secondary(&no, Some(Message::DeleteCancel)), &no),
                    ]
                    .spacing(tokens.space.x2)
                    .into(),
                );
            }
        }
        lines.push(row(actions).spacing(tokens.space.x2).into());
        if let Some(theme) = &slot.parsed
            && !theme.description.is_empty()
        {
            lines.push(
                text(theme.description.clone())
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary)
                    .width(Length::Fill)
                    .into(),
            );
        }
        column(lines)
            .spacing(tokens.space.x1)
            .width(Length::Fill)
            .into()
    }

    /// The token editor: the rows, Add token, the note, Save and Cancel.
    pub(super) fn editor_view<'a>(&self, tokens: &Tokens, editor: &Editor) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-edit-title"))
                .size(tokens.font.size_heading_sm)
                .color(colours.text_primary)
                .into(),
            text(t!("w10-themes-edit-intro"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        let token_placeholder = t!("w10-themes-token-placeholder");
        let value_placeholder = t!("w10-themes-value-placeholder");
        let ignored = t!("w10-themes-ignored");
        for (index, row_data) in editor.rows.iter().enumerate() {
            let mut cells: Vec<Element<'a, Message>> = vec![
                text_field(None, &row_data.token, &token_placeholder, move |token| {
                    Message::TokenName(index, token)
                })
                .width(Length::FillPortion(3))
                .into(),
                text_field(None, &row_data.value, &value_placeholder, move |value| {
                    Message::TokenValue(index, value)
                })
                .width(Length::FillPortion(2))
                .into(),
                swatch(tokens, &row_data.value),
            ];
            if row_data.ignored {
                cells.push(
                    text(ignored.clone())
                        .size(tokens.font.size_body_sm)
                        .color(colours.text_secondary)
                        .into(),
                );
            }
            let remove = t!("w10-themes-remove-token");
            cells.push(button::labelled(
                button::secondary(&remove, Some(Message::RemoveToken(index))),
                &remove,
            ));
            lines.push(
                row(cells)
                    .spacing(tokens.space.x2)
                    .align_y(Alignment::Center)
                    .into(),
            );
        }
        let add = t!("w10-themes-add-token");
        lines.push(button::labelled(
            button::secondary(&add, Some(Message::AddToken)),
            &add,
        ));
        match editor.note {
            Some(EditNote::Colour) => lines.push(critical(tokens, t!("w10-themes-err-colour"))),
            Some(EditNote::Empty) => lines.push(critical(tokens, t!("w10-themes-err-empty"))),
            Some(EditNote::TooLarge) => {
                lines.push(critical(tokens, t!("w10-themes-err-too-large")))
            }
            Some(EditNote::Failed) => lines.push(critical(tokens, t!("w10-themes-err-save"))),
            None => {}
        }
        let save = t!("w10-themes-save");
        let cancel = t!("w10-themes-cancel");
        lines.push(
            row![
                iced::widget::space::horizontal(),
                button::labelled(button::primary(&save, Some(Message::SaveEdit)), &save),
                button::labelled(
                    button::secondary(&cancel, Some(Message::CloseEdit)),
                    &cancel
                ),
            ]
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center)
            .into(),
        );
        scroll::vertical(
            column(lines)
                .spacing(tokens.space.x4)
                .padding([0.0, tokens.space.x4])
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .into()
    }

    /// The import: the note on what is used from a CSS theme, the pasted text, the file, and
    /// the URL, with the note of the last import.
    pub(super) fn import_view<'a>(&self, tokens: &Tokens) -> Element<'a, Message> {
        let colours = &tokens.colors;
        let mut lines: Vec<Element<'a, Message>> = vec![
            text(t!("w10-themes-import-title"))
                .size(tokens.font.size_heading_sm)
                .color(colours.text_primary)
                .into(),
            text(t!("w10-themes-css-note"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        ];
        let paste_placeholder = t!("w10-themes-paste-placeholder");
        lines.push(
            text_field(None, &self.import.paste, &paste_placeholder, |text| {
                Message::PasteInput(ThemeText(text))
            })
            .into(),
        );
        let import = t!("w10-themes-import");
        let pick = t!("w10-themes-pick-file");
        lines.push(
            row![
                button::labelled(
                    button::primary(&import, Some(Message::ImportPaste)),
                    &import
                ),
                button::labelled(button::secondary(&pick, Some(Message::PickFile)), &pick),
            ]
            .spacing(tokens.space.x2)
            .into(),
        );
        let busy = self.image_busy();
        let from_image = if busy {
            t!("w10-themes-image-busy")
        } else {
            t!("w10-themes-from-image")
        };
        let blur = t!("w10-themes-blur");
        let from_image_message = (!busy).then_some(Message::PickImage);
        lines.push(
            row![
                button::labelled(
                    button::secondary(&from_image, from_image_message),
                    &from_image
                ),
                checkbox(blur, self.import.blurred, Some(Message::BlurToggle)),
            ]
            .spacing(tokens.space.x2)
            .align_y(Alignment::Center)
            .into(),
        );
        lines.push(
            text(t!("w10-themes-image-note"))
                .size(tokens.font.size_body_sm)
                .color(colours.text_secondary)
                .into(),
        );
        if self.image == ImageState::Preparing {
            lines.push(
                text(t!("w10-themes-image-preparing"))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
        }
        let url_label = t!("w10-themes-url");
        let url_placeholder = t!("w10-themes-url-placeholder");
        lines.push(
            text_field(
                Some(url_label.as_str()),
                &self.import.url,
                &url_placeholder,
                |url| Message::UrlInput(ThemeUrl(url)),
            )
            .into(),
        );
        let fetch = t!("w10-themes-fetch");
        lines.push(button::labelled(
            button::secondary(&fetch, Some(Message::FetchUrl)),
            &fetch,
        ));
        let note = match self.import.note {
            Some(ImportNote::Invalid) => Some(t!("w10-themes-import-invalid")),
            Some(ImportNote::TooLarge) => Some(t!("w10-themes-import-too-large")),
            Some(ImportNote::Read) => Some(t!("w10-themes-import-read")),
            Some(ImportNote::Fetch) => Some(t!("w10-themes-import-fetch")),
            Some(ImportNote::ImageInvalid) => Some(t!("w10-themes-image-invalid")),
            Some(ImportNote::ImageTooLarge) => Some(t!("w10-themes-image-too-large")),
            Some(ImportNote::ImageBackgroundFailed) => {
                Some(t!("w10-themes-image-background-failed"))
            }
            Some(ImportNote::ImageAddFailed) => Some(t!("w10-themes-image-add-failed")),
            Some(ImportNote::ImageCancelled) => {
                lines.push(
                    text(t!("w10-themes-image-cancelled"))
                        .size(tokens.font.size_body_sm)
                        .color(colours.text_secondary)
                        .into(),
                );
                None
            }
            Some(ImportNote::Ignored { .. }) | None => None,
        };
        if let Some(note) = note {
            lines.push(critical(tokens, note));
        }
        if let Some(ImportNote::Ignored { count, css }) = self.import.note {
            lines.push(
                text(t!("w10-themes-import-ignored", count = count.to_string()))
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary)
                    .into(),
            );
            if css {
                lines.push(
                    text(t!("w10-themes-css-note"))
                        .size(tokens.font.size_body_sm)
                        .color(colours.text_secondary)
                        .into(),
                );
            }
        }
        column(lines)
            .spacing(tokens.space.x2)
            .width(Length::Fill)
            .into()
    }
}

use super::*;

impl State {
    /// Handles a message.
    pub fn update(&mut self, message: Message) {
        match message {
            Message::ToggleEnabled(id, enabled) => self.set_enabled(id, enabled),
            Message::MoveUp(id) => self.move_theme(id, true),
            Message::MoveDown(id) => self.move_theme(id, false),
            Message::RenameStart(id) => {
                if let Some(slot) = self
                    .themes
                    .iter()
                    .flatten()
                    .find(|slot| slot.stored.id == id && !slot.stored.bundled)
                {
                    self.renaming = Some((id, slot.stored.name.clone()));
                    self.rename_invalid = false;
                }
            }
            Message::RenameInput(name) => {
                if let Some((_, typed)) = &mut self.renaming {
                    *typed = name;
                }
            }
            Message::RenameSave => self.save_rename(),
            Message::RenameCancel => {
                self.renaming = None;
                self.rename_invalid = false;
            }
            Message::EditStart(id) => self.open_editor(&id),
            Message::TokenName(index, token) => {
                if let Some(row) = self.editing.as_mut().and_then(|e| e.rows.get_mut(index)) {
                    row.ignored = !token.trim().is_empty() && !is_known(token.trim());
                    row.token = token;
                }
            }
            Message::TokenValue(index, value) => {
                if let Some(row) = self.editing.as_mut().and_then(|e| e.rows.get_mut(index)) {
                    row.value = value;
                }
            }
            Message::RemoveToken(index) => {
                if let Some(editor) = &mut self.editing
                    && index < editor.rows.len()
                {
                    editor.rows.remove(index);
                }
            }
            Message::AddToken => {
                if let Some(editor) = &mut self.editing {
                    editor.rows.push(Row {
                        token: String::new(),
                        value: String::new(),
                        ignored: false,
                    });
                }
            }
            Message::SaveEdit => self.save_edit(),
            Message::CloseEdit => self.editing = None,
            Message::DeleteAsk(id) => {
                if self.is_user(&id) {
                    self.confirm_delete = Some(id);
                }
            }
            Message::DeleteConfirm => {
                if let Some(id) = self.confirm_delete.take() {
                    self.delete(id);
                }
            }
            Message::DeleteCancel => self.confirm_delete = None,
            Message::PasteInput(text) => self.import.paste = text.0,
            Message::ImportPaste => {
                let text = self.import.paste.clone();
                self.import_text(&text);
            }
            Message::UrlInput(url) => self.import.url = url.0,
            Message::FetchUrl => self.fetch_url(),
            Message::PickFile => self.intents.push(Intent::PickThemeFile),
            Message::File(Some(text)) => self.import_text(&text.0),
            Message::File(None) => self.import.note = Some(ImportNote::Read),
            Message::PickImage => {
                if self.image_busy() {
                    tracing::info!(
                        image = ?self.image,
                        staged = self.staged.is_some(),
                        background = self.background.is_some(),
                        "theme image: pick refused, the import is busy"
                    );
                } else {
                    self.image = ImageState::Picking;
                    self.intents.push(Intent::PickThemeImage {
                        blurred: self.import.blurred,
                    });
                }
            }
            Message::BlurToggle(on) => self.import.blurred = on,
            Message::ImageStarted => {
                if self.image == ImageState::Picking {
                    self.image = ImageState::Preparing;
                } else {
                    tracing::warn!(
                        image = ?self.image,
                        "theme image: start dropped, no image was being picked"
                    );
                }
            }
            Message::ImageCancelled => {
                if self.image == ImageState::Picking {
                    tracing::info!("theme image: no image chosen");
                    self.image = ImageState::Idle;
                    self.import.note = Some(ImportNote::ImageCancelled);
                } else {
                    tracing::warn!(
                        image = ?self.image,
                        "theme image: cancel dropped, no image was being picked"
                    );
                }
            }
            Message::ImagePrepared(result) => {
                match self.image {
                    ImageState::Preparing => {}
                    ImageState::Picking => {
                        // The start of the preparing was lost: the result is taken all the same.
                        tracing::warn!("theme image: result taken while picking, start was lost");
                    }
                    ImageState::Idle => {
                        // No image is being prepared (the session ended, or the result is late).
                        tracing::info!(
                            staged = self.staged.is_some(),
                            background = self.background.is_some(),
                            "theme image: result dropped, none was being prepared"
                        );
                        return;
                    }
                }
                self.image = ImageState::Idle;
                match result {
                    Ok(prepared) => self.add_image_theme(prepared),
                    Err(err) => {
                        self.import.note = Some(match err {
                            PrepareError::Read => ImportNote::Read,
                            PrepareError::TooLarge => ImportNote::ImageTooLarge,
                            PrepareError::Decode | PrepareError::Encode => ImportNote::ImageInvalid,
                        });
                    }
                }
            }
        }
    }

    /// Switches a theme on or off. The change shows at once and is sent.
    pub(super) fn set_enabled(&mut self, id: String, enabled: bool) {
        let Some(slot) = self.slot_mut(&id) else {
            return;
        };
        if slot.stored.enabled == enabled {
            return;
        }
        slot.stored.enabled = enabled;
        self.changed();
        self.queue_change(|request| ExtrasCmd::SetThemeEnabled {
            request,
            id,
            enabled,
        });
    }

    /// Moves a theme one place up or down. The change shows at once and is sent.
    pub(super) fn move_theme(&mut self, id: String, up: bool) {
        let Some(list) = self.themes.as_mut() else {
            return;
        };
        let Some(index) = list.iter().position(|slot| slot.stored.id == id) else {
            return;
        };
        let target = if up {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|target| *target < list.len())
        };
        let Some(target) = target else {
            return;
        };
        list.swap(index, target);
        self.changed();
        let position = u32::try_from(target).unwrap_or(u32::MAX);
        self.queue_change(|request| ExtrasCmd::MoveTheme {
            request,
            id,
            position,
        });
    }

    /// Saves the rename typed. A name that is not usable is kept on the form, with a note.
    pub(super) fn save_rename(&mut self) {
        let Some((id, typed)) = self.renaming.clone() else {
            return;
        };
        let Some(name) = usable_name(&typed) else {
            self.rename_invalid = true;
            return;
        };
        self.renaming = None;
        self.rename_invalid = false;
        self.queue_change(|request| ExtrasCmd::RenameTheme { request, id, name });
    }

    /// Opens the token editor of a user theme that reads.
    pub(super) fn open_editor(&mut self, id: &str) {
        if !self.is_user(id) {
            return;
        }
        let Some(base) = self
            .themes
            .iter()
            .flatten()
            .find(|slot| slot.stored.id == id)
            .and_then(|slot| slot.parsed.clone())
        else {
            return;
        };
        self.editing = Some(Editor {
            id: id.to_owned(),
            rows: rows_of(&base),
            base,
            note: None,
        });
        self.renaming = None;
        self.confirm_delete = None;
    }

    /// Saves the token editor: every colour must be understood, and a token name this app does
    /// not know is saved and ignored. Nothing is sent when a colour is wrong.
    pub(super) fn save_edit(&mut self) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        let mut overrides = Vec::new();
        for row in &editor.rows {
            let token = row.token.trim();
            let value = row.value.trim();
            if token.is_empty() && value.is_empty() {
                continue;
            }
            if token.is_empty() || custom::parse_color(value).is_none() {
                editor.note = Some(EditNote::Colour);
                return;
            }
            overrides.push(TokenOverride {
                token: token.to_owned(),
                value: value.to_owned(),
            });
        }
        if overrides.is_empty() {
            editor.note = Some(EditNote::Empty);
            return;
        }
        let theme = CustomTheme {
            overrides,
            ..editor.base.clone()
        };
        let id = editor.id.clone();
        match custom::to_json(&theme) {
            Ok(json) if json.len() > THEME_MAX_BYTES => {
                editor.note = Some(EditNote::TooLarge);
            }
            Ok(json) => {
                self.editing = None;
                self.queue_change(|request| ExtrasCmd::UpdateThemeJson {
                    request,
                    id,
                    json: ThemeText(json),
                });
            }
            Err(ThemeError::Write(_)) => editor.note = Some(EditNote::Failed),
            // `to_json` only fails by writing: no other error reaches here.
            Err(_) => editor.note = Some(EditNote::Failed),
        }
    }

    /// Deletes a user theme. Its editor, rename and confirm are closed with it.
    pub(super) fn delete(&mut self, id: String) {
        if !self.is_user(&id) {
            return;
        }
        if let Some(list) = self.themes.as_mut() {
            list.retain(|slot| slot.stored.id != id);
        }
        self.refresh_images();
        if self.editing.as_ref().is_some_and(|editor| editor.id == id) {
            self.editing = None;
        }
        if self
            .renaming
            .as_ref()
            .is_some_and(|(renamed, _)| *renamed == id)
        {
            self.renaming = None;
        }
        self.changed();
        self.queue_change(|request| ExtrasCmd::DeleteTheme { request, id });
    }

    /// Reads the text of a theme and adds it, disabled, after the others. JSON is read as it is;
    /// CSS is read for its colour tokens, and converted to JSON.
    pub(super) fn import_text(&mut self, text: &str) {
        self.import.note = None;
        match read_text(text) {
            Ok((json, theme)) => {
                let name =
                    usable_name(&theme.name).unwrap_or_else(|| t!("w10-themes-default-name"));
                self.import.note = Some(ImportNote::Ignored {
                    count: custom::unknown_tokens(&theme).len(),
                    css: !is_json(text),
                });
                self.import.paste.clear();
                self.queue_change(|request| ExtrasCmd::AddTheme {
                    request,
                    name,
                    json: ThemeText(json),
                });
            }
            Err(note) => self.import.note = Some(note),
        }
    }

    /// Fetches the theme at the URL typed. Only an `https://` URL is sent.
    pub(super) fn fetch_url(&mut self) {
        let url = self.import.url.trim().to_owned();
        if !url.starts_with("https://") {
            self.import.note = Some(ImportNote::Fetch);
            return;
        }
        let request = RequestId::next();
        self.import.fetch = Some(request);
        self.import.note = None;
        self.outbox.push(Command::Extras(ExtrasCmd::FetchThemeUrl {
            request,
            url: ThemeUrl(url),
        }));
    }
}

/// Whether an imported text is JSON (it starts with `{`); otherwise it is read as CSS.
pub(super) fn is_json(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

/// Reads an imported text as a theme: JSON when it starts with `{`, else CSS. Returns the JSON
/// text to store and the theme read. A CSS theme keeps only its colour tokens. An Element theme
/// (`custom_themes` format) is converted to our JSON; our own JSON is read as it is.
pub(super) fn read_text(text: &str) -> Result<(String, CustomTheme), ImportNote> {
    if text.len() > THEME_MAX_BYTES {
        return Err(ImportNote::TooLarge);
    }
    if is_json(text) {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|_| ImportNote::Invalid)?;
        if element::is_element_theme(&value) {
            let theme = element::from_element_value(&value, String::new())
                .map_err(|_| ImportNote::Invalid)?;
            let json = custom::to_json(&theme).map_err(|_| ImportNote::Invalid)?;
            if json.len() > THEME_MAX_BYTES {
                return Err(ImportNote::TooLarge);
            }
            return Ok((json, theme));
        }
        let theme = custom::from_json(text).map_err(|_| ImportNote::Invalid)?;
        return Ok((text.to_owned(), theme));
    }
    let theme = css::from_css(text, String::new()).map_err(|_| ImportNote::Invalid)?;
    let json = custom::to_json(&theme).map_err(|_| ImportNote::Invalid)?;
    Ok((json, theme))
}

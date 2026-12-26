use super::*;

/// Where a save is. The draft stays shown until the last answer, so the app does not go back to the
/// old look in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in super::super) enum Saving {
    /// The Themes feature was switched on; its themes are awaited.
    Enabling,
    /// The new theme is being added.
    Adding {
        /// The request of the add.
        request: RequestId,
        /// The IDs of the themes there were before.
        before: Vec<String>,
    },
    /// The last requests of the save, not answered yet.
    Finishing(Vec<RequestId>),
}

impl State {
    /// Saves the draft: the theme is written, switched on and put on top of the others, which is how
    /// it was shown. A new theme takes the place of the one it copies.
    pub(super) fn save_editor(&mut self) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        // Its picture is still being read: the button waits for it too.
        if editor.image.is_some() {
            return;
        }
        editor.asking = false;
        if !editor.rows_are_whole() {
            editor.advanced = true;
            editor.note = Some(EditNote::Colour);
            return;
        }
        if usable_name(&editor.name).is_none() {
            editor.note = Some(EditNote::Name);
            return;
        }
        let theme = editor.theme();
        if theme.overrides.is_empty() {
            editor.note = Some(EditNote::Empty);
            return;
        }
        match custom::to_json(&theme) {
            Ok(json) if json.len() > THEME_MAX_BYTES => {
                editor.note = Some(EditNote::TooLarge);
                return;
            }
            Ok(_) => {}
            Err(_) => {
                editor.note = Some(EditNote::Failed);
                return;
            }
        }
        editor.note = None;
        if self.feature_on && self.themes.is_some() {
            self.write_editor();
        } else {
            editor.saving = Some(Saving::Enabling);
            // The extras screen switches the feature on; the themes are read then.
            self.wants_feature = !self.feature_on;
            if self.feature_on {
                self.read();
            }
        }
    }

    /// Writes the draft: the add of a new theme, or the changes of an existing one.
    fn write_editor(&mut self) {
        let Some(editor) = self.editing.as_ref() else {
            return;
        };
        let theme = editor.theme();
        let (Some(name), Ok(json)) = (usable_name(&editor.name), custom::to_json(&theme)) else {
            self.save_failed();
            return;
        };
        let json = ThemeText(json);
        match editor.id.clone() {
            None => {
                let before = self
                    .themes
                    .iter()
                    .flatten()
                    .map(|slot| slot.stored.id.clone())
                    .collect();
                let request = self.queue_change(|request| ExtrasCmd::AddTheme {
                    request,
                    name,
                    json,
                });
                if let Some(editor) = &mut self.editing {
                    editor.saving = Some(Saving::Adding { request, before });
                }
            }
            Some(id) => {
                let stored = self
                    .themes
                    .iter()
                    .flatten()
                    .find(|slot| slot.stored.id == id)
                    .map(|slot| (slot.stored.name.clone(), slot.stored.json.clone()));
                let Some((old_name, old_json)) = stored else {
                    self.save_failed();
                    return;
                };
                let mut requests = Vec::new();
                if old_json != json {
                    let id = id.clone();
                    requests.push(self.queue_change(|request| ExtrasCmd::UpdateThemeJson {
                        request,
                        id,
                        json,
                    }));
                }
                if old_name != name {
                    let id = id.clone();
                    requests.push(self.queue_change(|request| ExtrasCmd::RenameTheme {
                        request,
                        id,
                        name,
                    }));
                }
                self.finish_editor(id, requests);
            }
        }
    }

    /// Sets the picture of the theme `id`, switches it on, puts it on top, and switches off what it
    /// replaces. `requests` are the ones of this save already sent.
    fn finish_editor(&mut self, id: String, mut requests: Vec<RequestId>) {
        let Some(editor) = self.editing.as_ref() else {
            return;
        };
        let solo = editor.solo;
        let replaces = editor.replaces.clone();
        let picture = editor.picture_changed().then(|| editor.picked_image());
        if let Some(image) = picture {
            let id = id.clone();
            requests.push(self.queue_change(|request| ExtrasCmd::SetThemeBackground {
                request,
                id,
                image,
            }));
        }
        let listed: Vec<(String, bool)> = self
            .themes
            .iter()
            .flatten()
            .map(|slot| (slot.stored.id.clone(), slot.stored.enabled))
            .collect();
        for (other, enabled) in &listed {
            let wanted = if *other == id {
                true
            } else {
                *enabled && !solo && replaces.as_ref() != Some(other)
            };
            if wanted != *enabled {
                let id = other.clone();
                requests.push(self.queue_change(|request| ExtrasCmd::SetThemeEnabled {
                    request,
                    id,
                    enabled: wanted,
                }));
            }
        }
        let last = listed.len().saturating_sub(1);
        if listed.last().is_none_or(|(top, _)| *top != id) {
            let id = id.clone();
            let position = u32::try_from(last).unwrap_or(u32::MAX);
            requests.push(self.queue_change(|request| ExtrasCmd::MoveTheme {
                request,
                id,
                position,
            }));
        }
        if requests.is_empty() {
            self.saved();
        } else if let Some(editor) = &mut self.editing {
            editor.saving = Some(Saving::Finishing(requests));
        }
    }

    /// Whether the running save awaits the answer of `request`.
    pub(in super::super) fn save_awaits(&self, request: RequestId) -> bool {
        match self
            .editing
            .as_ref()
            .and_then(|editor| editor.saving.as_ref())
        {
            // The read that follows the switch is the latest request.
            Some(Saving::Enabling) => self.latest == Some(request),
            Some(Saving::Adding { request: add, .. }) => *add == request,
            Some(Saving::Finishing(requests)) => requests.contains(&request),
            None => false,
        }
    }

    /// Whether the answer of `request` lists the theme the running save added.
    pub(in super::super) fn save_adds(&self, request: RequestId) -> bool {
        matches!(
            self.editing.as_ref().and_then(|editor| editor.saving.as_ref()),
            Some(Saving::Adding { request: add, .. }) if *add == request
        )
    }

    /// Goes on with the save after a list of the themes, the answer of `request` or a push.
    pub(in super::super) fn save_answered(
        &mut self,
        request: Option<RequestId>,
        list: &[StoredTheme],
    ) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        match editor.saving.clone() {
            Some(Saving::Enabling) if self.themes.is_some() => self.write_editor(),
            Some(Saving::Adding {
                request: add,
                before,
            }) if request == Some(add) => {
                let added = list
                    .iter()
                    .rev()
                    .find(|theme| !theme.bundled && !before.contains(&theme.id));
                let Some(added) = added.map(|theme| theme.id.clone()) else {
                    self.save_failed();
                    return;
                };
                editor.id = Some(added.clone());
                editor.added = true;
                self.finish_editor(added, Vec::new());
            }
            Some(Saving::Finishing(mut requests)) => {
                requests.retain(|sent| request != Some(*sent));
                if requests.is_empty() {
                    self.saved();
                } else {
                    editor.saving = Some(Saving::Finishing(requests));
                }
            }
            _ => {}
        }
    }

    /// The save is over: the stored themes give the look the draft had.
    fn saved(&mut self) {
        self.editing = None;
        self.changed();
        self.intents.push(Intent::CloseThemeEditor);
        self.intents.push(Intent::Toast(t!("theme-editor-saved")));
    }

    /// A step of the save failed: the draft stays, to try again or to cancel.
    pub(in super::super) fn save_failed(&mut self) {
        if let Some(editor) = &mut self.editing {
            editor.saving = None;
            editor.note = Some(EditNote::Failed);
        }
    }
}

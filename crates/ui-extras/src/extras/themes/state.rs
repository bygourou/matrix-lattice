use super::*;

/// The colours of `themes` over the base tokens, in list order. What the editor chose is applied over
/// the look under it (see [`custom::recipe::resolved`]).
pub(super) fn layered(base: &Tokens, themes: &[&CustomTheme]) -> Tokens {
    let mut tokens = base.clone();
    for theme in themes {
        let shown = custom::recipe::resolved(theme, &tokens);
        tokens = custom::apply(&tokens, &[&shown]);
    }
    tokens
}

/// The stacking of the enabled themes over the base tokens (see [`State::themed`]).
pub(super) fn stack(base: &Tokens, themes: &[&CustomTheme]) -> Tokens {
    let mut tokens = layered(base, themes);
    // A theme with a plain background hides what the ones under it put behind the app.
    let from = themes
        .iter()
        .rposition(|theme| is_plain(theme))
        .unwrap_or(0);
    if themes.iter().skip(from).any(|theme| theme.glass) {
        let colours = &mut tokens.colors;
        for colour in [
            &mut colours.bg_canvas_default,
            &mut colours.bg_subtle_primary,
            &mut colours.bg_subtle_secondary,
            &mut colours.bg_subtle_tertiary,
        ] {
            colour.a = colour.a.min(GLASS_ALPHA);
        }
    }
    tokens
}

/// Whether the theme asks for a plain background, whatever is under it.
fn is_plain(theme: &CustomTheme) -> bool {
    theme.recipe.as_ref().is_some_and(|recipe| recipe.plain)
}

/// A name, trimmed, when it is usable: 1 to [`THEME_NAME_MAX_CHARS`] characters.
pub(super) fn usable_name(name: &str) -> Option<String> {
    let name = name.trim();
    let count = name.chars().count();
    (1..=THEME_NAME_MAX_CHARS)
        .contains(&count)
        .then(|| name.to_owned())
}

/// A theme with the given overrides and no other settings, to ask about its token names.
pub(super) fn with_overrides(overrides: Vec<TokenOverride>) -> CustomTheme {
    CustomTheme {
        id: String::new(),
        name: String::new(),
        author: String::new(),
        description: String::new(),
        overrides,
        background: None,
        glass: false,
        blurred_background: false,
        recipe: None,
    }
}

/// Whether the token name is one this app knows.
pub(super) fn is_known(token: &str) -> bool {
    let theme = with_overrides(vec![TokenOverride {
        token: token.to_owned(),
        value: String::new(),
    }]);
    custom::unknown_tokens(&theme).is_empty()
}

impl State {
    /// Called when the shell is entered (after login): forgets the previous session. The list is
    /// read when the Themes feature is on (see [`State::feature_changed`]).
    pub fn init(&mut self) {
        self.reset();
    }

    /// Forgets the session: the themes, the editor, the import and the requests in flight. The
    /// commands waiting to be sent are kept. A theme that was applied stops being applied.
    pub fn reset(&mut self) {
        let was_applying = self.is_applying();
        self.feature_on = false;
        self.themes = None;
        self.failed = false;
        self.pending.clear();
        self.latest = None;
        self.refetch = None;
        self.error = false;
        self.confirm_delete = None;
        self.renaming = None;
        self.rename_invalid = false;
        if self.editing.take().is_some() {
            self.intents.push(Intent::CloseThemeEditor);
        }
        self.customise_when_read = false;
        self.wants_feature = false;
        self.shared = None;
        self.import = Import::default();
        self.staged = None;
        self.background = None;
        self.image = ImageState::Idle;
        self.applied = None;
        self.images.clear();
        if was_applying {
            self.intents.push(Intent::ThemeChanged);
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Takes the intents for the app.
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    /// Called when the Themes feature is switched on or off. The themes are read when it is on
    /// (the core refuses the theme commands while it is off). The applied themes change at once.
    pub fn feature_changed(&mut self, on: bool) {
        self.feature_on = on;
        if on {
            self.read();
        } else if let Some(editor) = &mut self.editing {
            // The save switched it on and the core refused, or it went off elsewhere.
            editor.solo = true;
            if editor.saving.is_some() {
                self.save_failed();
            }
        }
        self.refresh_editor_only();
        self.changed();
    }

    /// The enabled themes, in list order. None while the feature is off.
    pub(super) fn enabled(&self) -> impl DoubleEndedIterator<Item = &Slot> {
        self.themes
            .iter()
            .flatten()
            .filter(|slot| self.feature_on && slot.stored.enabled)
    }

    /// The names of the themes in use, in list order.
    pub fn in_use(&self) -> Vec<&str> {
        self.enabled()
            .filter(|slot| slot.parsed.is_some())
            .map(|slot| slot.stored.name.as_str())
            .collect()
    }

    /// Whether the Themes feature must be switched on, asked once.
    pub(crate) fn take_feature_wish(&mut self) -> bool {
        std::mem::take(&mut self.wants_feature)
    }

    /// Shows the draft over the themes as they are now, without telling the app.
    fn refresh_editor_only(&mut self) {
        self.with_editor(Editor::refresh);
    }

    /// Whether any theme is applied: the editor shows its draft, or the feature is on and an enabled
    /// theme reads.
    pub(super) fn is_applying(&self) -> bool {
        self.editing.is_some()
            || self.feature_on
                && self
                    .themes
                    .iter()
                    .flatten()
                    .any(|slot| slot.stored.enabled && slot.parsed.is_some())
    }

    /// The applied themes changed: the stacked result is stale, and the app is told.
    pub(super) fn changed(&mut self) {
        self.applied = None;
        self.intents.push(Intent::ThemeChanged);
    }

    /// Gives the base tokens the app uses, and keeps their stacked result. Called by the app
    /// whenever its appearance changes, and at start.
    pub fn set_base_tokens(&mut self, base: &Tokens) {
        if self.base.as_ref() != Some(base) {
            self.base = Some(base.clone());
            self.refresh_editor_only();
        }
        self.applied = self
            .is_applying()
            .then(|| (base.clone(), self.stack_over(base)));
    }

    /// The tokens to show for `base`: the base with the enabled themes stacked over it, in list
    /// order. The base itself when the feature is off or no enabled theme reads.
    pub fn themed(&self, base: Tokens) -> Tokens {
        if !self.is_applying() {
            return base;
        }
        match &self.applied {
            Some((cached, tokens)) if *cached == base => tokens.clone(),
            _ => self.stack_over(&base),
        }
    }

    /// The enabled themes stacked over `base`, with the draft of the open editor on top.
    pub(super) fn stack_over(&self, base: &Tokens) -> Tokens {
        if let Some(editor) = &self.editing {
            return editor.preview.clone();
        }
        let enabled: Vec<&CustomTheme> = self
            .enabled()
            .filter_map(|slot| slot.parsed.as_ref())
            .collect();
        stack(base, &enabled)
    }

    /// The background of the applied themes: the image file or the gradient of the last enabled
    /// theme that has one. A file background of the theme JSON is not shown (see the module
    /// note). `None` when no background applies.
    ///
    /// The app paints this behind the shell. The shell paints its panes with `bg_canvas_default`,
    /// so the background shows only through translucent glass tokens: a glass theme sets that
    /// token's alpha below 1 (see `stack`), and the background then shows through the panes. An
    /// opaque theme hides it.
    pub fn background<'a, M: 'a>(&self) -> Option<Element<'a, M>> {
        if !self.is_applying() {
            return None;
        }
        match self.backdrop()? {
            Backdrop::Image(handle) => Some(
                iced::widget::image(handle)
                    .content_fit(ContentFit::Cover)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            ),
            Backdrop::Gradient(from, to) => {
                let from = custom::parse_color(from)?;
                let to = custom::parse_color(to)?;
                let linear = Linear::new(std::f32::consts::FRAC_PI_4 * 3.0)
                    .add_stop(0.0, from)
                    .add_stop(1.0, to);
                Some(
                    container(text(""))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Gradient(Gradient::Linear(linear))),
                            ..container::Style::default()
                        })
                        .into(),
                )
            }
        }
    }

    /// The backdrop of the last enabled theme that has an image file or a gradient, the draft of the
    /// open editor first. `None` when no enabled theme has one, or when one over it is plain.
    pub(super) fn backdrop(&self) -> Option<Backdrop<'_>> {
        if let Some(editor) = &self.editing {
            if let Some(handle) = editor.picked_handle() {
                return Some(Backdrop::Image(handle));
            }
            if let Some(editor::Picture::Stored(path)) = &editor.draft.picture {
                return self.image_of(path).map(Backdrop::Image);
            }
            if let Some(gradient) = gradient_of(editor.draft.background.as_ref()) {
                return Some(gradient);
            }
            if editor.draft.recipe.plain || editor.solo {
                return None;
            }
        }
        for slot in self.enabled().rev() {
            if self
                .editing
                .as_ref()
                .is_some_and(|editor| editor.stands_for(&slot.stored.id))
            {
                continue;
            }
            if let Some(path) = &slot.stored.background {
                return self.image_of(path).map(Backdrop::Image);
            }
            let Some(theme) = &slot.parsed else {
                continue;
            };
            if let Some(gradient) = gradient_of(theme.background.as_ref()) {
                return Some(gradient);
            }
            if is_plain(theme) {
                return None;
            }
        }
        None
    }

    /// The image kept for the background file `path`.
    fn image_of(&self, path: &PathBuf) -> Option<Handle> {
        self.images
            .iter()
            .find(|(known, _)| known == path)
            .map(|(_, handle)| handle.clone())
    }

    /// Keeps one image handle per background file of the list: the handles of the files still
    /// listed are kept, a new file gets a new handle, and the others are dropped.
    pub(super) fn refresh_images(&mut self) {
        let mut images: Vec<(PathBuf, Handle)> = Vec::new();
        for path in self
            .themes
            .iter()
            .flatten()
            .filter_map(|slot| slot.stored.background.as_ref())
        {
            if images.iter().any(|(known, _)| known == path) {
                continue;
            }
            let handle = match self.images.iter().find(|(known, _)| known == path) {
                Some((_, handle)) => handle.clone(),
                None => Handle::from_path(path.clone()),
            };
            images.push((path.clone(), handle));
        }
        self.images = images;
    }

    /// Whether `request` is a request of this mod still awaiting its answer.
    pub fn awaits(&self, request: RequestId) -> bool {
        self.pending.contains(&request)
            || self.latest == Some(request)
            || self.refetch == Some(request)
            || self.import.fetch == Some(request)
    }

    /// Queues the read of the themes; its answer is the latest request.
    pub(super) fn read(&mut self) {
        let request = RequestId::next();
        self.latest = Some(request);
        self.outbox
            .push(Command::Extras(ExtrasCmd::GetThemes { request }));
    }

    /// Queues a change; its answer replaces the list when it is the latest request. Returns the
    /// request, to tell its answer later.
    pub(super) fn queue_change(&mut self, make: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.pending.push(request);
        self.latest = Some(request);
        self.error = false;
        self.outbox.push(Command::Extras(make(request)));
        request
    }

    /// The identity of the applied themes: their order, switches, texts and background files. A
    /// rename does not change it.
    pub(super) fn applied_key(&self) -> Vec<(String, bool, String, Option<PathBuf>)> {
        self.themes
            .iter()
            .flatten()
            .map(|slot| {
                (
                    slot.stored.id.clone(),
                    slot.stored.enabled,
                    slot.stored.json.0.clone(),
                    slot.stored.background.clone(),
                )
            })
            .collect()
    }

    /// Replaces the list. The applied themes are told to the app when they changed.
    pub(super) fn set_list(&mut self, list: &[StoredTheme]) {
        let before = self.applied_key();
        self.themes = Some(list.iter().cloned().map(Slot::new).collect());
        self.failed = false;
        self.refresh_images();
        if self.applied_key() != before {
            self.refresh_editor_only();
            self.changed();
        }
        if std::mem::take(&mut self.customise_when_read) {
            self.customise();
        }
    }

    /// Adds the theme made from an image: its palette is sent as a new theme, and the image
    /// becomes its background once the add is answered (see [`State::stage_background`]).
    pub(super) fn add_image_theme(&mut self, prepared: Prepared) {
        let Prepared { theme, background } = prepared;
        let Ok(json) = custom::to_json(&theme) else {
            tracing::warn!("theme image: theme could not be written as JSON");
            self.import.note = Some(ImportNote::ImageInvalid);
            return;
        };
        let name = usable_name(&theme.name).unwrap_or_else(|| t!("w10-themes-default-name"));
        let before = self
            .themes
            .iter()
            .flatten()
            .map(|slot| slot.stored.id.clone())
            .collect();
        self.import.note = None;
        let add = self.queue_change(|request| ExtrasCmd::AddTheme {
            request,
            name,
            json: ThemeText(json),
        });
        tracing::info!(add = ?add, "theme image: add queued");
        self.staged = Some(Staged {
            add,
            before,
            image: background,
        });
    }

    /// Sets the background of the theme staged, when `request` is its add. The new theme is the
    /// last user theme of the list that was not there before the add. The background is queued
    /// as a change of its own, so its answer replaces the list.
    pub(super) fn stage_background(&mut self, request: RequestId, list: &[StoredTheme]) {
        let Some(staged) = self.staged.take_if(|staged| staged.add == request) else {
            return;
        };
        tracing::info!(add = ?request, "theme image: add answered");
        let Some(added) = list
            .iter()
            .rev()
            .find(|theme| !theme.bundled && !staged.before.contains(&theme.id))
        else {
            tracing::warn!(add = ?request, "theme image: no new theme in the list, no background set");
            return;
        };
        let id = added.id.clone();
        let image = staged.image;
        let request = self.queue_change(|next| ExtrasCmd::SetThemeBackground {
            request: next,
            id,
            image: Some(image),
        });
        tracing::info!(background = ?request, "theme image: background queued");
        self.background = Some(request);
    }

    /// Releases the image steps whose request is no longer awaited: such a request can never be
    /// answered, so the image would keep the import busy. The user is told which step was lost.
    /// Called before an answer is taken, while the answered request is still pending.
    pub(super) fn release_orphans(&mut self) {
        if self
            .staged
            .as_ref()
            .is_some_and(|staged| !self.pending.contains(&staged.add))
        {
            tracing::warn!("theme image: the add is no longer awaited, released");
            self.staged = None;
            self.import.note = Some(ImportNote::ImageAddFailed);
        }
        if self
            .background
            .is_some_and(|background| !self.pending.contains(&background))
        {
            tracing::warn!("theme image: the background is no longer awaited, released");
            self.background = None;
            self.import.note = Some(ImportNote::ImageBackgroundFailed);
        }
    }

    /// Answer to a read or a change of the themes. Only the latest request's answer replaces
    /// the list. A push (no request) replaces it only while no change is in flight, and an empty
    /// push (logout) always does.
    pub fn on_list(&mut self, request: Option<RequestId>, list: &[StoredTheme]) {
        self.release_orphans();
        match request {
            Some(request) => {
                self.pending.retain(|pending| *pending != request);
                if self.background == Some(request) {
                    tracing::info!(background = ?request, "theme image: background answered");
                    self.background = None;
                }
                self.stage_background(request, list);
                if self.latest != Some(request) {
                    // A newer change will answer with the whole list; a save goes on all the same.
                    if self.save_adds(request) {
                        self.set_list(list);
                    }
                    self.save_answered(Some(request), list);
                    return;
                }
                if self.refetch == Some(request) {
                    self.refetch = None;
                }
            }
            None => {
                if !self.pending.is_empty() && !list.is_empty() {
                    return;
                }
            }
        }
        self.set_list(list);
        self.save_answered(request, list);
    }

    /// Answer to a fetch of a theme URL: the text is imported.
    pub fn on_text(&mut self, request: RequestId, json: &ThemeText) {
        if self.import.fetch == Some(request) {
            self.import.fetch = None;
            self.import_text(&json.0);
        }
    }

    /// A request failed. A failed fetch shows its note. A failed change shows its error and
    /// queues one read, to show the stored list again; a failed read of that kind shows the list
    /// as not loaded.
    pub fn on_error(&mut self, request: RequestId, _kind: &ErrorKind) {
        let awaited = self.save_awaits(request);
        self.release_orphans();
        self.pending.retain(|pending| *pending != request);
        if awaited {
            self.save_failed();
        }
        if std::mem::take(&mut self.customise_when_read) {
            self.intents.push(Intent::Toast(t!("w10-themes-failed")));
        }
        if self.import.fetch == Some(request) {
            self.import.fetch = None;
            self.import.note = Some(ImportNote::Fetch);
            return;
        }
        if self.refetch == Some(request) {
            self.refetch = None;
            self.themes = None;
            self.failed = true;
            // The list is not known any more: nothing is applied, the app shows the base.
            self.changed();
            return;
        }
        if self
            .staged
            .as_ref()
            .is_some_and(|staged| staged.add == request)
        {
            // The theme of the image was not added: its background is not set either.
            tracing::warn!(add = ?request, "theme image: add failed, nothing added");
            self.staged = None;
            self.import.note = Some(ImportNote::ImageAddFailed);
        }
        if self.background == Some(request) {
            // The theme was added without its background: it stays, and the user is told.
            tracing::warn!(background = ?request, "theme image: background failed, theme kept");
            self.background = None;
            self.import.note = Some(ImportNote::ImageBackgroundFailed);
        }
        if self.latest == Some(request) {
            self.error = true;
            self.read();
            self.refetch = self.latest;
        }
    }

    /// The slot of a theme, by ID.
    pub(super) fn slot_mut(&mut self, id: &str) -> Option<&mut Slot> {
        self.themes
            .as_mut()?
            .iter_mut()
            .find(|slot| slot.stored.id == id)
    }

    /// Whether an image is being taken or its theme is being saved: no other image is taken then.
    pub(super) fn image_busy(&self) -> bool {
        self.image != ImageState::Idle || self.staged.is_some() || self.background.is_some()
    }

    /// Whether `id` is a user theme (not bundled, so it can be renamed, edited and deleted).
    pub(super) fn is_user(&self, id: &str) -> bool {
        self.themes
            .iter()
            .flatten()
            .any(|slot| slot.stored.id == id && !slot.stored.bundled)
    }
}

/// The gradient of a theme, when it has one.
fn gradient_of(background: Option<&custom::ThemeBackground>) -> Option<Backdrop<'_>> {
    match background? {
        custom::ThemeBackground::Gradient { from, to } => Some(Backdrop::Gradient(from, to)),
        _ => None,
    }
}

use super::*;

/// The rows of a recipe: the theme's own overrides, then the typed ones.
fn rows_of(recipe: &Recipe) -> Vec<Row> {
    let row = |part: &TokenOverride, manual| Row {
        token: part.token.clone(),
        value: part.value.clone(),
        ignored: !is_known(&part.token),
        manual,
    };
    recipe
        .own
        .iter()
        .map(|part| row(part, false))
        .chain(recipe.manual.iter().map(|part| row(part, true)))
        .collect()
}

impl Editor {
    /// An editor of `theme`, not shown yet (see [`Editor::refresh`]). `picture` is its stored one.
    pub(in super::super) fn new(
        id: Option<String>,
        replaces: Option<String>,
        theme: &CustomTheme,
        name: String,
        picture: Option<PathBuf>,
        solo: bool,
    ) -> Self {
        // A path in a theme text is never shown (see the module note of `themes`), nor kept.
        let background = theme
            .background
            .clone()
            .filter(|background| !matches!(background, ThemeBackground::File(_)));
        let recipe = Recipe::of(theme);
        let draft = Draft {
            background,
            picture: picture.map(Picture::Stored),
            glass: theme.glass,
            recipe,
        };
        let tokens = crate::theme::active();
        Self {
            id,
            replaces,
            meta: CustomTheme {
                overrides: Vec::new(),
                background: None,
                recipe: None,
                ..theme.clone()
            },
            saved_name: name.clone(),
            name,
            rows: rows_of(&draft.recipe),
            original: draft.clone(),
            draft,
            undo: Vec::new(),
            step: None,
            open: None,
            under: (*tokens).clone(),
            preview: (*tokens).clone(),
            others: false,
            solo,
            advanced: false,
            note: None,
            image: None,
            saving: None,
            added: false,
            asking: false,
        }
    }

    /// Whether `id` is the theme edited, or the one its copy takes the place of.
    pub(in super::super) fn stands_for(&self, id: &str) -> bool {
        self.id.as_deref() == Some(id) || self.replaces.as_deref() == Some(id)
    }

    /// Shows the draft over `base` and the `others`, in their order.
    pub(in super::super) fn refresh(&mut self, base: &Tokens, others: &[&CustomTheme]) {
        self.others = !others.is_empty();
        let shown_with = |theme: &CustomTheme| {
            let mut themes = others.to_vec();
            themes.push(theme);
            (
                custom::layers::settle(base, &themes).under(others.len()),
                stack(base, &themes),
            )
        };
        // The draft's background chooses the palette under it.
        (self.under, self.preview) = shown_with(&self.theme());
    }

    /// The draft as a theme, with the overrides it has over [`Editor::under`].
    pub(super) fn theme(&self) -> CustomTheme {
        let recipe = &self.draft.recipe;
        CustomTheme {
            name: self.name.trim().to_owned(),
            overrides: recipe.overrides(&self.under),
            background: self.draft.background.clone(),
            glass: self.draft.glass,
            blurred_background: match &self.draft.picture {
                Some(Picture::Picked(_, blurred)) => *blurred,
                Some(Picture::Stored(_)) => self.meta.blurred_background,
                None => false,
            },
            recipe: (!recipe.is_empty()).then(|| recipe.clone()),
            ..self.meta.clone()
        }
    }

    /// Whether something would be lost by closing.
    pub(in super::super) fn is_changed(&self) -> bool {
        self.draft != self.original || self.name != self.saved_name
    }

    /// Whether the draft differs from what the editor opened on.
    pub(super) fn is_restyled(&self) -> bool {
        self.draft != self.original
    }

    /// Whether the picture is another one than the stored one.
    pub(super) fn picture_changed(&self) -> bool {
        self.draft.picture != self.original.picture
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// The colour shown for `slot`.
    pub(super) fn colour(&self, slot: Slot) -> Color {
        let shown = &self.preview.colors;
        opaque(match slot {
            Slot::Part(Part::Background) => shown.bg_canvas_default,
            Slot::Part(Part::Text) => shown.text_primary,
            Slot::Part(Part::Accent) => shown.bg_accent_rest,
            Slot::Part(Part::Links) => shown.text_link_external,
            Slot::GradientFrom => self.gradient().0,
            Slot::GradientTo => self.gradient().1,
        })
    }

    /// The two colours of the gradient, or the ones a new gradient starts with: the accent, into the
    /// background.
    fn gradient(&self) -> (Color, Color) {
        if let Some(ThemeBackground::Gradient { from, to }) = &self.draft.background
            && let (Some(from), Some(to)) = (custom::parse_color(from), custom::parse_color(to))
        {
            return (from, to);
        }
        let shown = &self.preview.colors;
        (
            opaque(shown.bg_accent_rest),
            opaque(shown.bg_canvas_default),
        )
    }

    /// What is behind the app.
    pub(super) fn backdrop_kind(&self) -> BackdropKind {
        match (&self.draft.picture, &self.draft.background) {
            (Some(_), _) => BackdropKind::Picture,
            (None, Some(ThemeBackground::Gradient { .. })) => BackdropKind::Gradient,
            (None, _) => BackdropKind::Plain,
        }
    }

    /// How see-through the panels are shown, in percent.
    pub(super) fn transparency(&self) -> u8 {
        self.draft.recipe.transparency().unwrap_or_else(|| {
            let alpha = self.preview.colors.bg_canvas_default.a;
            ((1.0 - alpha) * 100.0).round() as u8
        })
    }

    /// The backgrounds the text is read on: the panel as it is seen over what is behind the app.
    fn surfaces(&self) -> Vec<Color> {
        let canvas = self.preview.colors.bg_canvas_default;
        let behind = match (&self.draft.picture, self.backdrop_kind()) {
            (Some(Picture::Picked(fresh, _)), _) => {
                vec![fresh.picture.colours.background.colour()]
            }
            (_, BackdropKind::Gradient) => {
                let (from, to) = self.gradient();
                vec![from, to]
            }
            _ => Vec::new(),
        };
        if behind.is_empty() {
            return vec![opaque(canvas)];
        }
        behind
            .into_iter()
            .map(|below| over(canvas, below))
            .collect()
    }

    /// Whether the text and the links chosen are hard to read: said only once something changed, the
    /// theme opened is what the user has already.
    pub(super) fn hard_to_read(&self) -> (bool, bool) {
        if !self.is_restyled() {
            return (false, false);
        }
        let surfaces = self.surfaces();
        // A hair under the target: the colours are rounded to 8 bits.
        let low = |part: Part| {
            let ink = self.colour(Slot::Part(part));
            surfaces
                .iter()
                .any(|surface| contrast(ink, *surface) < TEXT_CONTRAST - 0.05)
        };
        (low(Part::Text), low(Part::Links))
    }

    /// Starts a change: the draft before it is kept for Undo, unless the change goes on with the
    /// last one.
    fn begin(&mut self, step: Option<Step>) {
        self.note = None;
        self.asking = false;
        if step.is_some() && step == self.step {
            return;
        }
        self.step = step;
        if self.undo.len() >= UNDO_MAX {
            self.undo.remove(0);
        }
        self.undo.push(self.draft.clone());
    }

    fn set_colour(&mut self, slot: Slot, colour: Color) {
        self.begin(Some(Step::Colour(slot)));
        match slot {
            Slot::Part(part) => {
                self.drop_typed(part);
                self.draft
                    .recipe
                    .set_pick(part, Some(colour.into()), &self.under);
            }
            Slot::GradientFrom | Slot::GradientTo => {
                let (from, to) = self.gradient();
                let (from, to) = if slot == Slot::GradientFrom {
                    (colour, to)
                } else {
                    (from, colour)
                };
                self.set_gradient(from, to);
            }
        }
    }

    fn set_gradient(&mut self, from: Color, to: Color) {
        self.draft.background = Some(ThemeBackground::Gradient {
            from: colour::hex(from),
            to: colour::hex(to),
        });
    }

    /// Makes the panels see-through, so that what is put behind the app shows.
    fn open_panels(&mut self) {
        let was_glass = std::mem::replace(&mut self.draft.glass, true);
        self.draft.recipe.plain = false;
        if !was_glass && self.draft.recipe.transparency().is_none() {
            self.draft.recipe.set_transparency(Some(TRANSPARENCY_START));
        }
    }

    fn take_colours(&mut self, colours: ImageColours) {
        self.begin(None);
        for (part, pick) in [
            (Part::Background, colours.background),
            (Part::Text, colours.text),
            (Part::Accent, colours.accent),
            (Part::Links, colours.links),
        ] {
            self.drop_typed(part);
            self.draft.recipe.set_pick(part, Some(pick), &self.under);
        }
    }

    /// Gives the typed rows to the recipe. A row that is not whole or not understood waits.
    fn sync_rows(&mut self) {
        let given = |manual: bool| {
            self.rows
                .iter()
                .filter(|row| row.manual == manual)
                .map(|row| TokenOverride {
                    token: row.token.trim().to_owned(),
                    value: row.value.trim().to_owned(),
                })
                .filter(|part| {
                    !manual
                        || (!part.token.is_empty() && custom::parse_color(&part.value).is_some())
                })
                .collect::<Vec<_>>()
        };
        let (own, manual) = (given(false), given(true));
        self.draft.recipe.own = own;
        self.draft.recipe.manual = manual;
    }

    /// Whether every token row is whole.
    pub(super) fn rows_are_whole(&self) -> bool {
        self.rows
            .iter()
            .filter(|row| row.manual)
            .filter(|row| !row.token.trim().is_empty() || !row.value.trim().is_empty())
            .all(|row| {
                !row.token.trim().is_empty() && custom::parse_color(row.value.trim()).is_some()
            })
    }

    /// Whether the choices replaced the row, so it is not shown.
    pub(super) fn is_replaced(&self, row: &Row) -> bool {
        !row.manual && self.draft.recipe.replaces(&row.token)
    }

    /// Moves the text and the links as little as makes them readable. When what is behind the app
    /// leaves no such colour, the panels become less see-through first.
    fn fix(&mut self, base: &Tokens, others: &[&CustomTheme]) {
        self.begin(None);
        loop {
            for (part, low) in [
                (Part::Text, self.hard_to_read().0),
                (Part::Links, self.hard_to_read().1),
            ] {
                if low {
                    self.drop_typed(part);
                    let ink = readable(
                        self.colour(Slot::Part(part)),
                        &self.surfaces(),
                        TEXT_CONTRAST,
                    );
                    self.draft
                        .recipe
                        .set_pick(part, Some(ink.into()), &self.under);
                }
            }
            self.refresh(base, others);
            let shown = self.transparency();
            if self.hard_to_read() == (false, false)
                || self.backdrop_kind() == BackdropKind::Plain
                || shown <= custom::recipe::TRANSPARENCY_MIN
            {
                break;
            }
            self.draft
                .recipe
                .set_transparency(Some(shown.saturating_sub(5)));
            self.refresh(base, others);
        }
    }

    /// Forgets the tokens typed by hand that give `part` its colour: the colour chosen now is seen.
    fn drop_typed(&mut self, part: Part) {
        let tokens: &[&str] = match part {
            Part::Background => &["bg-canvas-default", "theme-bg"],
            Part::Text => &["text-primary", "gray-1400"],
            Part::Accent => &["bg-accent-rest", "bg-action-primary-rest", "green-900"],
            Part::Links => &["text-link-external", "blue-1100"],
        };
        let count = self.rows.len();
        self.rows.retain(|row| {
            let token = row.token.trim().trim_start_matches("--");
            let name = token.strip_prefix("cpd-color-").unwrap_or(token);
            !row.manual || !tokens.contains(&name)
        });
        if self.rows.len() != count {
            self.sync_rows();
        }
    }
}

impl State {
    /// Opens the editor on the look in use: the theme on top, or a new one when none is on. The
    /// themes are read first when they are not known yet.
    pub(in super::super) fn customise(&mut self) {
        if self.editing.is_some() {
            return;
        }
        if !self.feature_on {
            let name = t!("theme-editor-new-name");
            self.show_editor(Editor::new(
                None,
                None,
                &CustomTheme::default(),
                name,
                None,
                true,
            ));
            return;
        }
        let Some(themes) = &self.themes else {
            self.customise_when_read = true;
            self.read();
            return;
        };
        let top = themes
            .iter()
            .rev()
            .find(|slot| slot.stored.enabled && slot.parsed.is_some())
            .map(|slot| slot.stored.id.clone());
        match top {
            Some(id) => self.open_editor(&id),
            None => {
                let name = self.free_name(&t!("theme-editor-new-name"));
                self.show_editor(Editor::new(
                    None,
                    None,
                    &CustomTheme::default(),
                    name,
                    None,
                    false,
                ));
            }
        }
    }

    /// Opens the editor on a theme that reads: a user one itself, a bundled one as a copy.
    pub(in super::super) fn open_editor(&mut self, id: &str) {
        let Some((stored, theme)) = self
            .themes
            .iter()
            .flatten()
            .find(|slot| slot.stored.id == id)
            .and_then(|slot| Some((&slot.stored, slot.parsed.as_ref()?)))
        else {
            return;
        };
        let editor = if stored.bundled {
            let name = self.free_name(&t!("theme-editor-copy-name", name = stored.name.as_str()));
            let copied = CustomTheme {
                author: String::new(),
                description: String::new(),
                ..theme.clone()
            };
            Editor::new(None, Some(stored.id.clone()), &copied, name, None, false)
        } else {
            Editor::new(
                Some(stored.id.clone()),
                None,
                theme,
                stored.name.clone(),
                stored.background.clone(),
                false,
            )
        };
        self.show_editor(editor);
    }

    fn show_editor(&mut self, editor: Editor) {
        self.renaming = None;
        self.confirm_delete = None;
        self.editing = Some(editor);
        self.refresh_editor();
        self.intents.push(Intent::OpenThemeEditor);
    }

    /// `name`, with a number when a theme has it already.
    fn free_name(&self, name: &str) -> String {
        let name: String = name.chars().take(THEME_NAME_MAX_CHARS - 4).collect();
        let taken = |name: &str| {
            self.themes
                .iter()
                .flatten()
                .any(|slot| slot.stored.name == name)
        };
        if !taken(&name) {
            return name;
        }
        (2..=99)
            .map(|number| format!("{name} {number}"))
            .find(|name| !taken(name))
            .unwrap_or(name)
    }

    /// Shows the draft as it is now, and tells the app.
    pub(in super::super) fn refresh_editor(&mut self) {
        self.with_editor(Editor::refresh);
        self.changed();
    }

    /// Runs `f` on the open editor with the standard colours and the themes the draft is over.
    pub(in super::super) fn with_editor(
        &mut self,
        f: impl FnOnce(&mut Editor, &Tokens, &[&CustomTheme]),
    ) {
        let Some(mut editor) = self.editing.take() else {
            return;
        };
        let base = self.standard_tokens();
        let others: Vec<&CustomTheme> = if editor.solo {
            Vec::new()
        } else {
            self.enabled()
                .filter(|slot| !editor.stands_for(&slot.stored.id))
                .filter_map(|slot| slot.parsed.as_ref())
                .collect()
        };
        f(&mut editor, &base, &others);
        self.editing = Some(editor);
    }

    /// The colours of the app without any theme.
    pub(in super::super) fn standard_tokens(&self) -> Tokens {
        self.base
            .clone()
            .unwrap_or_else(|| (*crate::theme::active()).clone())
    }

    /// Whether the editor is open.
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    /// Whether the editor is open and saves nothing now.
    pub fn is_editor_idle(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|editor| editor.saving.is_none())
    }

    /// Closes the editor without saving, if it is open: the saved look is shown again.
    pub fn cancel_editor(&mut self) {
        let Some(editor) = self.editing.take() else {
            return;
        };
        // A save that failed half-way left the theme it added.
        if editor.added
            && let Some(id) = editor.id
        {
            self.queue_change(|request| ExtrasCmd::DeleteTheme { request, id });
        }
        self.changed();
        self.intents.push(Intent::CloseThemeEditor);
    }

    /// Handles what the user does in the editor.
    pub(in super::super) fn update_editor(&mut self, message: Message) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        // The save sends what the draft was when it started: nothing changes until it ends.
        if editor.saving.is_some() {
            return;
        }
        match message {
            Message::Name(name) => {
                editor.name = name.0;
                editor.note = None;
                return;
            }
            Message::Pick(slot) => {
                editor.step = None;
                editor.open = match &editor.open {
                    Some((open, _)) if *open == slot => None,
                    _ => Some((slot, colour_picker::State::new(editor.colour(slot)))),
                };
                return;
            }
            Message::Picker(event) => {
                let Some((slot, picker)) = &mut editor.open else {
                    return;
                };
                let slot = *slot;
                match picker.update(event) {
                    colour_picker::Change::Colour(colour) => editor.set_colour(slot, colour),
                    colour_picker::Change::Done => {
                        editor.step = None;
                        return;
                    }
                    colour_picker::Change::None => return,
                }
            }
            Message::Released => {
                editor.step = None;
                return;
            }
            Message::Preset(pick) => {
                editor.step = None;
                editor.set_colour(Slot::Part(Part::Accent), pick.colour());
                editor.step = None;
            }
            Message::ResetPart(part) => {
                editor.begin(None);
                editor.draft.recipe.set_pick(part, None, &editor.under);
            }
            Message::Contrast(value) => {
                editor.begin(Some(Step::Contrast));
                editor.draft.recipe.set_contrast(Some(value));
            }
            Message::ResetContrast => {
                editor.begin(None);
                editor.draft.recipe.set_contrast(None);
            }
            Message::Transparency(value) => {
                editor.begin(Some(Step::Transparency));
                editor.draft.recipe.set_transparency(Some(value));
            }
            Message::Backdrop(BackdropKind::Plain) => {
                editor.begin(None);
                editor.draft.background = None;
                editor.draft.picture = None;
                editor.draft.glass = false;
                editor.draft.recipe.set_transparency(None);
                editor.draft.recipe.plain = true;
                editor.close_gradient_picker();
            }
            Message::Backdrop(BackdropKind::Gradient) => {
                if editor.backdrop_kind() == BackdropKind::Gradient {
                    return;
                }
                editor.begin(None);
                let (from, to) = editor.gradient();
                editor.draft.picture = None;
                editor.set_gradient(from, to);
                editor.open_panels();
            }
            Message::Backdrop(BackdropKind::Picture) => {
                self.pick_editor_image(ImageUse::Background);
                return;
            }
            Message::PickImage(image) => {
                self.pick_editor_image(image);
                return;
            }
            Message::Image(serial, result) => {
                if editor.image != Some(serial) {
                    return;
                }
                editor.image = None;
                match result {
                    None => return,
                    Some(Ok(ImageRead::Colours(colours))) => editor.take_colours(colours),
                    Some(Ok(ImageRead::Background(picture))) => {
                        editor.begin(None);
                        let handle =
                            |image: &ThemeImage| Handle::from_bytes(image.bytes.as_ref().clone());
                        let fresh = Fresh {
                            sharp: handle(&picture.sharp),
                            blurred: handle(&picture.blurred),
                            picture,
                        };
                        editor.draft.picture = Some(Picture::Picked(Arc::new(fresh), false));
                        editor.open_panels();
                        editor.close_gradient_picker();
                    }
                    Some(Err(err)) => {
                        editor.note = Some(match err {
                            PrepareError::TooLarge => EditNote::ImageTooLarge,
                            _ => EditNote::Image,
                        });
                        return;
                    }
                }
            }
            Message::Blur(on) => {
                let Some(Picture::Picked(fresh, _)) = &editor.draft.picture else {
                    return;
                };
                let fresh = Arc::clone(fresh);
                editor.begin(None);
                editor.draft.picture = Some(Picture::Picked(fresh, on));
            }
            Message::UsePictureColours => {
                let Some(Picture::Picked(fresh, _)) = &editor.draft.picture else {
                    return;
                };
                let colours = fresh.picture.colours;
                editor.take_colours(colours);
            }
            Message::Undo => {
                // A row just added, still blank, is the last step.
                let blank = |row: &Row| {
                    row.manual && row.token.trim().is_empty() && row.value.trim().is_empty()
                };
                if editor.rows.last().is_some_and(blank) {
                    editor.rows.pop();
                    return;
                }
                let Some(before) = editor.undo.pop() else {
                    return;
                };
                editor.draft = before;
                editor.step = None;
                editor.note = None;
                editor.rows = rows_of(&editor.draft.recipe);
                if editor.backdrop_kind() != BackdropKind::Gradient {
                    editor.close_gradient_picker();
                }
            }
            Message::Fix => {
                self.with_editor(Editor::fix);
            }
            Message::Advanced(shown) => {
                editor.advanced = shown;
                return;
            }
            Message::TokenName(index, token) => {
                editor.begin(Some(Step::Token(index)));
                if let Some(row) = editor.rows.get_mut(index) {
                    let name = token.0.trim();
                    row.ignored = !name.is_empty() && !is_known(name);
                    row.token = token.0;
                    row.manual = true;
                }
                editor.sync_rows();
            }
            Message::TokenValue(index, value) => {
                editor.begin(Some(Step::Token(index)));
                if let Some(row) = editor.rows.get_mut(index) {
                    row.value = value.0;
                    row.manual = true;
                }
                editor.sync_rows();
            }
            Message::RemoveToken(index) => {
                if index >= editor.rows.len() {
                    return;
                }
                editor.begin(None);
                editor.rows.remove(index);
                editor.sync_rows();
            }
            Message::AddToken => {
                editor.rows.push(Row {
                    token: String::new(),
                    value: String::new(),
                    ignored: false,
                    manual: true,
                });
                return;
            }
            Message::Save => {
                self.save_editor();
                return;
            }
            Message::Escape => {
                editor.step = None;
                if editor.open.take().is_some() {
                    return;
                }
                if editor.is_changed() && !editor.asking {
                    editor.asking = true;
                } else {
                    self.cancel_editor();
                }
                return;
            }
            Message::KeepEditing => {
                editor.asking = false;
                return;
            }
            Message::Cancel => {
                self.cancel_editor();
                return;
            }
        }
        self.refresh_editor();
        // A change made outside the picker shows in it.
        if let Some(editor) = &mut self.editing
            && let Some((slot, _)) = &editor.open
        {
            let shown = editor.colour(*slot);
            if let Some((_, picker)) = &mut editor.open {
                picker.set(shown);
            }
        }
    }

    /// Asks the app for an image file. One at a time.
    fn pick_editor_image(&mut self, image: ImageUse) {
        let Some(editor) = self.editing.as_mut() else {
            return;
        };
        if editor.image.is_some() {
            return;
        }
        self.image_serial += 1;
        editor.image = Some(self.image_serial);
        editor.note = None;
        self.intents.push(Intent::PickThemeEditorImage {
            serial: self.image_serial,
            image,
        });
    }
}

impl Editor {
    /// Closes the picker when it is on a colour of the gradient.
    fn close_gradient_picker(&mut self) {
        if matches!(self.open, Some((Slot::GradientFrom | Slot::GradientTo, _))) {
            self.open = None;
        }
    }

    /// The image of the draft's picture, if it is one picked here.
    pub(in super::super) fn picked_handle(&self) -> Option<Handle> {
        match self.draft.picture.as_ref()? {
            Picture::Picked(fresh, true) => Some(fresh.blurred.clone()),
            Picture::Picked(fresh, false) => Some(fresh.sharp.clone()),
            Picture::Stored(_) => None,
        }
    }

    /// The bytes to store for a picture picked here.
    pub(super) fn picked_image(&self) -> Option<ThemeImage> {
        match self.draft.picture.as_ref()? {
            Picture::Picked(fresh, true) => Some(fresh.picture.blurred.clone()),
            Picture::Picked(fresh, false) => Some(fresh.picture.sharp.clone()),
            Picture::Stored(_) => None,
        }
    }
}

//! The GIF picker (W10.11a2), a popover of the GIF button of the composer: a provider dropdown, a
//! search field (sent once the typing paused for [`DEBOUNCE`]), a grid of animated previews, the
//! favourites while the query is empty, a star on each preview to keep it, and a gear opening the
//! API key editor of the provider. A click on a preview asks the core for its full image, which is
//! then attached to the composer the picker was opened for (the popover closes).
//!
//! The screen never fetches. It asks the core for the search and for the preview bytes, and
//! decodes the bytes on the blocking pool through [`ImageView`]. The frame clock runs only while
//! an animated preview is on screen.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length, Subscription, Task, window};
use lattice_core::api::extras::{Gif, GifImage, GifProvider, Secret};
use lattice_core::api::{Command, EventId, ExtrasCmd, RequestId, RoomId};

use super::{Message, State};
use crate::t;
use crate::theme;
use crate::widgets::accessible;
use crate::widgets::button;
use crate::widgets::composer::Attachment;
use crate::widgets::dropdown::dropdown;
use crate::widgets::emoji_picker;
use crate::widgets::icon::{Icon, icon, icon_button_labelled};
use crate::widgets::media::image::{self, ImageView};
use crate::widgets::scroll;
use crate::widgets::text_field::text_field;

/// The pause after the last keystroke before the search is sent.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Previews per row of the grid.
const COLUMNS: usize = 3;

/// Largest size of a preview, in logical pixels.
const PREVIEW_MAX: (f32, f32) = (160.0, 120.0);

/// Size of the icons of the star and the gear, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// Width of the picker's panel, in logical pixels: the emoji picker's, so the composer's popovers
/// have the same size.
pub const PANEL_WIDTH: f32 = emoji_picker::WIDTH;

/// Height of the picker's panel, in logical pixels: the emoji picker's.
pub const PANEL_HEIGHT: f32 = emoji_picker::HEIGHT;

/// The composer the picked GIF goes to: its room and its thread, if it is in one.
#[derive(Debug, Clone, PartialEq)]
pub struct GifTarget {
    /// The room of the composer.
    pub room: RoomId,
    /// The thread root of the composer, `None` for the main timeline.
    pub thread: Option<EventId>,
}

/// The download of a picked GIF, awaited. Only its answer attaches the GIF.
struct Download {
    /// The request awaited.
    request: RequestId,
    /// The composer the GIF goes to, as it was when the GIF was picked.
    target: GifTarget,
}

/// One preview of the grid.
struct Tile {
    /// Tells the tile apart from the others, also when the same GIF is shown twice.
    serial: u64,
    gif: Gif,
    image: ImageView,
    /// The preview fetch awaited, if any.
    fetch: Option<RequestId>,
}

/// The API key editor of a provider. The key is kept only while the editor is open.
struct KeyEditor {
    provider: GifProvider,
    key: String,
}

/// The state of the GIF picker page.
#[derive(Default)]
pub struct GifState {
    /// Whether the GIF picker is open, as a popover of the composer's GIF button.
    open: bool,
    /// The composer the GIF goes to, set when the picker is opened.
    target: Option<GifTarget>,
    /// The provider used, as the core last answered (or as changed since).
    provider: GifProvider,
    /// The providers with a key stored.
    has_key: Vec<GifProvider>,
    /// The favourite GIFs, newest added first.
    favourites: Vec<Gif>,
    /// The settings requests awaiting an answer.
    settings_pending: Vec<RequestId>,
    /// The last settings request queued: only its answer replaces the settings.
    settings_latest: Option<RequestId>,
    /// The read queued after a failed settings change, to show the stored settings again.
    settings_refetch: Option<RequestId>,
    /// Whether the last settings change failed.
    settings_error: bool,
    /// The search text, as typed.
    query: String,
    /// Counts the typed queries: only the pause of the latest one sends the search.
    generation: u64,
    /// The search awaited. Only its answer replaces the results.
    search_latest: Option<RequestId>,
    /// Whether the last search failed.
    search_error: bool,
    /// The previews of the last search answered.
    results: Vec<Tile>,
    /// The previews of the favourites, kept across rebuilds when the GIF is still a favourite.
    favourite_tiles: Vec<Tile>,
    /// The serial of the next tile.
    next_serial: u64,
    /// The download of the GIF the user clicked last, while it is awaited.
    download: Option<Download>,
    /// Whether the last download failed.
    download_error: bool,
    /// The API key editor, when open.
    key_editor: Option<KeyEditor>,
    /// The decodes started by the answers, taken by the app after each update.
    tasks: Vec<Task<Message>>,
    /// The last frame of the clock, to measure the time an animation moves by.
    last_tick: Option<Instant>,
}

// The previews and the key are not printed: a log line with a whole animation or a key would
// be useless or wrong.
impl fmt::Debug for GifState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GifState")
            .field("open", &self.open)
            .field("provider", &self.provider)
            .field("results", &self.results.len())
            .field("favourites", &self.favourites.len())
            .finish_non_exhaustive()
    }
}

/// The provider as a dropdown choice.
#[derive(Clone, PartialEq)]
struct ProviderChoice(GifProvider);

impl fmt::Display for ProviderChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&provider_name(self.0))
    }
}

/// The name of a provider, as shown.
fn provider_name(provider: GifProvider) -> String {
    match provider {
        GifProvider::Giphy => t!("w10-gif-provider-giphy"),
        GifProvider::Klipy => t!("w10-gif-provider-klipy"),
    }
}

/// Whether two GIFs are the same one: the same provider and ID.
fn same_gif(a: &Gif, b: &Gif) -> bool {
    a.provider == b.provider && a.id == b.id
}

/// The size of a preview as declared by the provider, `None` when it did not say.
fn declared_size(image: &GifImage) -> Option<(u32, u32)> {
    (image.width > 0 && image.height > 0).then_some((image.width, image.height))
}

impl State {
    /// The frame clock of the previews: runs while the GIF picker page is open and an animated
    /// preview is on screen. `Subscription::none()` otherwise.
    pub fn subscription(&self) -> Subscription<Message> {
        if self.gif.wants_frames() {
            window::frames().map(Message::GifFrame)
        } else {
            Subscription::none()
        }
    }

    /// Takes the decodes the answers started, to run them as tasks.
    pub fn take_tasks(&mut self) -> Task<Message> {
        Task::batch(std::mem::take(&mut self.gif.tasks))
    }

    /// The composer the GIF picker was opened for, if it was.
    pub fn gif_target(&self) -> Option<&GifTarget> {
        self.gif.target.as_ref()
    }

    /// Whether the frame clock is wanted: the page is open and an animated preview is shown.
    pub fn wants_frames(&self) -> bool {
        self.gif.wants_frames()
    }

    /// Whether the GIF picker is open, as a popover of the composer's GIF button.
    pub fn gif_picker_open(&self) -> bool {
        self.gif.open
    }

    /// Whether the GIF picker is open for the composer of `room` (and `thread`): the composer the
    /// popover is shown in.
    pub fn gif_picker_open_for(&self, room: &RoomId, thread: Option<&EventId>) -> bool {
        self.gif.open
            && self
                .gif
                .target
                .as_ref()
                .is_some_and(|target| &target.room == room && target.thread.as_ref() == thread)
    }

    /// Closes the GIF picker: its previews stop and are freed with the results, and a search or
    /// a download still in flight is ignored. The favourites are fetched again on reopen.
    pub fn close_gif_picker(&mut self) {
        self.gif.open = false;
        self.gif.last_tick = None;
        self.gif.search_latest = None;
        self.gif.clear_download();
        self.gif.results.clear();
        self.gif.favourite_tiles.clear();
        self.sync_gif();
    }

    /// Called when the extras dialog closes (Escape, the close button, or a jump to a message):
    /// the key editor is dropped with its key, the GIF picker closes, and a search still in flight
    /// is ignored. The favourites are fetched again on reopen. A Clear log waiting for its second
    /// press is cancelled too. An add of a subscription still in flight is forgotten: its answer
    /// does not switch the dialog.
    pub fn overlay_closed(&mut self) {
        self.reset_subscription_add();
        self.clear_confirming = false;
        self.gif.key_editor = None;
        self.close_gif_picker();
    }

    /// Opens the GIF picker for the composer of `room` (and `thread`), as a popover of the GIF
    /// button. The favourites are fetched again, and a query typed before the close is searched
    /// again at once.
    pub(super) fn open_gif_picker(&mut self, room: RoomId, thread: Option<EventId>) {
        self.gif.open = true;
        self.gif.target = Some(GifTarget { room, thread });
        self.gif.clear_download();
        self.queue_gif(|request| ExtrasCmd::GetGifSettings { request });
        self.rebuild_favourite_tiles();
        if !self.gif.query.trim().is_empty() {
            self.gif.generation = self.gif.generation.wrapping_add(1);
            self.send_gif_search();
        }
        self.sync_gif();
    }

    /// Queues a settings command with a new request, which becomes the latest one, and returns
    /// that request.
    pub(super) fn queue_gif(&mut self, command: impl FnOnce(RequestId) -> ExtrasCmd) -> RequestId {
        let request = RequestId::next();
        self.gif.settings_pending.push(request);
        self.gif.settings_latest = Some(request);
        self.outbox.push(Command::Extras(command(request)));
        request
    }

    /// Handles a GIF picker message that starts a task.
    pub(super) fn gif_search(&mut self, query: String) -> Task<Message> {
        self.gif.query = query;
        self.gif.generation = self.gif.generation.wrapping_add(1);
        self.gif.search_error = false;
        let generation = self.gif.generation;
        let blank = self.gif.query.trim().is_empty();
        if blank {
            // The favourites are shown: an answer to the search still in flight is ignored.
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.sync_gif();
            return Task::none();
        }
        // The sleep is built inside the future so that it only needs a runtime when polled.
        let due = async move {
            tokio::time::sleep(DEBOUNCE).await;
            generation
        };
        self.sync_gif();
        Task::perform(due, Message::GifSearchDue)
    }

    /// The pause after a typed query ran out: the search is sent when `generation` is still the
    /// latest one.
    pub(super) fn gif_search_due(&mut self, generation: u64) {
        if generation == self.gif.generation {
            self.send_gif_search();
        }
    }

    /// Sends the search of the query with the provider, or clears the results when the provider
    /// has no key: the page then asks for one.
    fn send_gif_search(&mut self) {
        let query = self.gif.query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.gif.search_error = false;
        if !self.gif.has_key.contains(&self.gif.provider) {
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.sync_gif();
            return;
        }
        // The previews of the previous search go with it: the grid never shows another query's.
        self.gif.results.clear();
        let request = RequestId::next();
        self.gif.search_latest = Some(request);
        self.outbox.push(Command::Extras(ExtrasCmd::SearchGifs {
            request,
            provider: self.gif.provider,
            query,
        }));
        self.sync_gif();
    }

    /// The user chose a provider: it is remembered by the core, and a query typed is searched
    /// again with it at once.
    pub(super) fn select_gif_provider(&mut self, provider: GifProvider) {
        self.gif.provider = provider;
        self.gif.settings_error = false;
        self.queue_gif(|request| ExtrasCmd::SetGifProvider { request, provider });
        // A search of the previous provider still in its pause is dropped.
        self.gif.generation = self.gif.generation.wrapping_add(1);
        self.send_gif_search();
    }

    /// The GIF of the tile with `serial`, shown now.
    fn tile_gif(&self, serial: u64) -> Option<Gif> {
        self.gif
            .results
            .iter()
            .chain(self.gif.favourite_tiles.iter())
            .find(|tile| tile.serial == serial)
            .map(|tile| tile.gif.clone())
    }

    /// The user clicked the star of the tile `serial`: its GIF leaves the favourites, or joins
    /// them at the top.
    pub(super) fn toggle_gif_favourite(&mut self, serial: u64) {
        let Some(gif) = self.tile_gif(serial) else {
            return;
        };
        self.gif.settings_error = false;
        let kept = self.gif.favourites.iter().any(|fav| same_gif(fav, &gif));
        if kept {
            let (provider, id) = (gif.provider, gif.id.clone());
            self.gif.favourites.retain(|fav| !same_gif(fav, &gif));
            self.queue_gif(|request| ExtrasCmd::RemoveGifFavourite {
                request,
                provider,
                id,
            });
        } else {
            self.gif.favourites.insert(0, gif.clone());
            self.queue_gif(|request| ExtrasCmd::AddGifFavourite { request, gif });
        }
        self.rebuild_favourite_tiles();
        self.sync_gif();
    }

    /// The user clicked the preview of the tile `serial`: its full image is downloaded, for the
    /// composer the page was opened for. A pick while another download is awaited replaces it.
    pub(super) fn pick_gif(&mut self, serial: u64) {
        let (Some(gif), Some(target)) = (self.tile_gif(serial), self.gif.target.clone()) else {
            return;
        };
        let request = RequestId::next();
        self.gif.download = Some(Download { request, target });
        self.gif.download_error = false;
        self.outbox
            .push(Command::Extras(ExtrasCmd::DownloadGif { request, gif }));
        self.sync_gif();
    }

    /// The full image of the picked GIF, with the composer it goes to. Nothing when `request` is
    /// not the download awaited (the page was closed, or another GIF was picked since). The bytes
    /// are shared, not copied.
    pub(super) fn gif_file(
        &mut self,
        request: RequestId,
        name: &str,
        mime: &str,
        bytes: &Arc<Vec<u8>>,
    ) -> Option<(GifTarget, Attachment)> {
        let download = self
            .gif
            .download
            .take_if(|download| download.request == request)?;
        let attachment = Attachment {
            name: name.to_owned(),
            mime: mime.to_owned(),
            data: Arc::clone(bytes),
        };
        Some((download.target, attachment))
    }

    /// The user clicked the gear of a provider: its key editor opens, empty.
    pub(super) fn open_gif_keys(&mut self, provider: GifProvider) {
        self.gif.key_editor = Some(KeyEditor {
            provider,
            key: String::new(),
        });
    }

    /// The user typed in the key editor.
    pub(super) fn gif_key_input(&mut self, key: Secret) {
        if let Some(editor) = self.gif.key_editor.as_mut() {
            editor.key = key.0;
        }
    }

    /// The user chose Save in the key editor: the key is stored by the core, and the editor
    /// closes.
    pub(super) fn save_gif_key(&mut self) {
        let Some(editor) = self.gif.key_editor.take() else {
            return;
        };
        self.gif.settings_error = false;
        let provider = editor.provider;
        self.queue_gif(|request| ExtrasCmd::SetGifKey {
            request,
            provider,
            key: Some(Secret(editor.key)),
        });
        self.sync_gif();
    }

    /// The user chose Remove key: the core deletes the stored key, and the editor closes.
    pub(super) fn remove_gif_key(&mut self) {
        let Some(editor) = self.gif.key_editor.take() else {
            return;
        };
        self.gif.settings_error = false;
        let provider = editor.provider;
        self.queue_gif(|request| ExtrasCmd::SetGifKey {
            request,
            provider,
            key: None,
        });
        self.sync_gif();
    }

    /// The user chose Cancel in the key editor.
    pub(super) fn close_gif_keys(&mut self) {
        self.gif.key_editor = None;
    }

    /// Handles a frame of the clock: the animated previews on screen move on by the time since
    /// the last frame.
    pub(super) fn gif_frame(&mut self, now: Instant) {
        let elapsed = self
            .gif
            .last_tick
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        self.gif.last_tick = Some(now);
        let tiles = if self.gif.query.trim().is_empty() {
            &mut self.gif.favourite_tiles
        } else {
            &mut self.gif.results
        };
        for tile in tiles.iter_mut() {
            tile.image.tick(elapsed);
        }
    }

    /// Applies the answer of a decode to its preview.
    pub(super) fn gif_image(&mut self, serial: u64, message: image::Message) {
        let tile = self
            .gif
            .results
            .iter_mut()
            .chain(self.gif.favourite_tiles.iter_mut())
            .find(|tile| tile.serial == serial);
        if let Some(tile) = tile {
            tile.image.update(message);
        }
        self.sync_gif();
    }

    /// The settings of the account, as the core answered them. An answer to an older change
    /// would undo a later one, so only the latest request's answer replaces them; a push (no
    /// request) is kept unless a change is in flight, except an empty one (logout).
    pub(super) fn gif_settings(
        &mut self,
        request: Option<RequestId>,
        provider: GifProvider,
        has_key: &[GifProvider],
        favourites: &[Gif],
    ) {
        let apply = match request {
            Some(request) => {
                self.gif
                    .settings_pending
                    .retain(|pending| *pending != request);
                self.gif.settings_latest == Some(request)
            }
            None => {
                self.gif.settings_pending.is_empty()
                    || (has_key.is_empty() && favourites.is_empty())
            }
        };
        if !apply {
            return;
        }
        if request.is_some() {
            self.gif.settings_error = false;
        }
        self.gif.provider = provider;
        self.gif.has_key = has_key.to_vec();
        self.gif.favourites = favourites.to_vec();
        self.rebuild_favourite_tiles();
        self.sync_gif();
    }

    /// The results of a search: they replace the previews only when they answer the latest
    /// search.
    pub(super) fn gif_results(&mut self, request: RequestId, gifs: &[Gif]) {
        if self.gif.search_latest != Some(request) {
            return;
        }
        self.gif.search_latest = None;
        self.gif.search_error = false;
        let results: Vec<Tile> = gifs.iter().cloned().map(|gif| self.new_tile(gif)).collect();
        self.gif.results = results;
        self.sync_gif();
    }

    /// The bytes of a preview: the decode starts for the tile that asked for them.
    pub(super) fn gif_preview(&mut self, request: RequestId, bytes: &[u8]) {
        let tile = self
            .gif
            .results
            .iter_mut()
            .chain(self.gif.favourite_tiles.iter_mut())
            .find(|tile| tile.fetch == Some(request));
        if let Some(tile) = tile {
            tile.fetch = None;
            let serial = tile.serial;
            let task = tile.image.start(Arc::new(bytes.to_vec()));
            self.gif
                .tasks
                .push(task.map(move |message| Message::GifImage(serial, message)));
        }
        self.sync_gif();
    }

    /// Whether `request` is one of the GIF picker's: a settings change, the search or a preview.
    pub(super) fn gif_awaits(&self, request: RequestId) -> bool {
        self.gif.settings_pending.contains(&request)
            || self.gif.search_latest == Some(request)
            || self
                .gif
                .download
                .as_ref()
                .is_some_and(|download| download.request == request)
            || self
                .gif
                .results
                .iter()
                .chain(self.gif.favourite_tiles.iter())
                .any(|tile| tile.fetch == Some(request))
    }

    /// A failed request of the GIF picker. A failed settings change shows the error and reverts
    /// the settings to the stored ones, once: the refetch fails at most once. A failed search
    /// shows the error. A failed preview leaves its tile empty.
    pub(super) fn gif_error(&mut self, request: RequestId) {
        if self.gif.settings_pending.contains(&request) {
            self.gif
                .settings_pending
                .retain(|pending| *pending != request);
            if self.gif.settings_latest == Some(request) {
                self.gif.settings_error = true;
                if self.gif.settings_refetch != Some(request) {
                    let refetch = self.queue_gif(|request| ExtrasCmd::GetGifSettings { request });
                    self.gif.settings_refetch = Some(refetch);
                }
            }
        } else if self.gif.search_latest == Some(request) {
            self.gif.search_latest = None;
            self.gif.search_error = true;
            self.gif.results.clear();
        } else if self
            .gif
            .download
            .as_ref()
            .is_some_and(|download| download.request == request)
        {
            self.gif.download = None;
            self.gif.download_error = true;
        } else {
            for tile in self
                .gif
                .results
                .iter_mut()
                .chain(self.gif.favourite_tiles.iter_mut())
            {
                if tile.fetch == Some(request) {
                    tile.fetch = None;
                }
            }
        }
        self.sync_gif();
    }

    /// Makes a tile for `gif` and queues the fetch of its preview.
    fn new_tile(&mut self, gif: Gif) -> Tile {
        let serial = self.gif.next_serial;
        self.gif.next_serial += 1;
        let request = RequestId::next();
        self.outbox
            .push(Command::Extras(ExtrasCmd::FetchGifPreview {
                request,
                url: gif.preview.url.clone(),
            }));
        Tile {
            serial,
            image: ImageView::new(declared_size(&gif.preview), PREVIEW_MAX, None),
            gif,
            fetch: Some(request),
        }
    }

    /// Rebuilds the favourite previews: a GIF still a favourite keeps its tile (and its picture),
    /// a new one gets a tile and a fetch.
    fn rebuild_favourite_tiles(&mut self) {
        let mut old = std::mem::take(&mut self.gif.favourite_tiles);
        let favourites = self.gif.favourites.clone();
        for gif in favourites {
            let kept = old.iter().position(|tile| same_gif(&tile.gif, &gif));
            let tile = match kept {
                Some(position) => old.swap_remove(position),
                None => self.new_tile(gif),
            };
            self.gif.favourite_tiles.push(tile);
        }
    }

    /// Brings the previews, the frame clock and the key editor in line with the state: a preview
    /// moves only while the page is open and shown; the clock restarts from the next frame when
    /// it is off.
    fn sync_gif(&mut self) {
        let blank = self.gif.query.trim().is_empty();
        let open = self.gif.open;
        for tile in self.gif.favourite_tiles.iter_mut() {
            tile.image.set_visible(open && blank);
        }
        for tile in self.gif.results.iter_mut() {
            tile.image.set_visible(open && !blank);
        }
        if !self.gif.wants_frames() {
            self.gif.last_tick = None;
        }
    }
}

impl GifState {
    /// The previews shown: the favourites while the query is empty, else the results.
    fn shown(&self) -> &[Tile] {
        if self.query.trim().is_empty() {
            &self.favourite_tiles
        } else {
            &self.results
        }
    }

    /// Whether the frame clock is wanted: the page is open and an animated preview is shown.
    fn wants_frames(&self) -> bool {
        self.open && self.shown().iter().any(|tile| tile.image.wants_ticks())
    }

    /// Whether `gif` is one of the favourites.
    fn is_favourite(&self, gif: &Gif) -> bool {
        self.favourites.iter().any(|fav| same_gif(fav, gif))
    }

    /// Drops the download awaited and its error: the page was closed, or the account changed.
    pub(super) fn clear_download(&mut self) {
        self.download = None;
        self.download_error = false;
    }
}

/// Renders the page: the provider and the gear, the search field, the key editor when open, the
/// state line, then the grid of previews, or the empty line when there is none to show.
pub fn view(state: &State) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let gif = &state.gif;
    let choices: Vec<ProviderChoice> = GifProvider::ALL.into_iter().map(ProviderChoice).collect();
    let picker = accessible::labelled(
        dropdown(
            choices,
            Some(ProviderChoice(gif.provider)),
            &t!("w10-gif-provider"),
            |choice: ProviderChoice| Message::SelectGifProvider(choice.0),
        ),
        &t!("w10-gif-provider"),
    );
    let gear = icon_button_labelled(
        Icon::Settings,
        ICON_SIZE,
        Some(Message::OpenGifKeys(gif.provider)),
        &t!(
            "w10-gif-keys-named",
            provider = provider_name(gif.provider).as_str()
        ),
    );
    let header = row![picker, gear]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    let search = text_field(
        Some(&t!("w10-gif-search")),
        &gif.query,
        &t!("w10-gif-search"),
        Message::GifSearch,
    );

    let mut lines: Vec<Element<'_, Message>> = vec![header.into(), search.into()];
    if !gif.has_key.contains(&gif.provider) {
        lines.push(
            text(t!(
                "w10-gif-no-key",
                provider = provider_name(gif.provider).as_str()
            ))
            .size(tokens.font.size_body_md)
            .color(colours.text_secondary)
            .into(),
        );
    }
    if let Some(editor) = &gif.key_editor {
        lines.push(key_editor_view(
            editor,
            gif.has_key.contains(&editor.provider),
        ));
    }
    if gif.settings_error {
        lines.push(critical(t!("w10-gif-settings-failed")));
    }
    if gif.search_error {
        lines.push(critical(t!("w10-gif-search-failed")));
    } else if gif.search_latest.is_some() {
        lines.push(secondary(t!("w10-gif-searching")));
    }

    let blank = gif.query.trim().is_empty();
    let shown = gif.shown();
    if shown.is_empty() {
        let empty = if blank {
            t!("w10-gif-no-favourites")
        } else if gif.has_key.contains(&gif.provider)
            && gif.search_latest.is_none()
            && !gif.search_error
        {
            t!("w10-gif-no-results")
        } else {
            String::new()
        };
        if !empty.is_empty() {
            lines.push(secondary(empty));
        }
    } else {
        lines.extend(shown.chunks(COLUMNS).map(|chunk| {
            row(chunk
                .iter()
                .map(|tile| tile_view(tile, gif.is_favourite(&tile.gif))))
            .spacing(tokens.space.x2)
            .into()
        }));
    }
    if gif.download.is_some() {
        lines.push(secondary(t!("w10-gif-downloading")));
    } else if gif.download_error {
        lines.push(critical(t!("w10-gif-download-failed")));
    }
    let body = scroll::vertical(
        column(lines)
            .spacing(tokens.space.x2)
            .padding([0.0, tokens.space.x4])
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill);
    container(body)
        .width(Length::Fixed(PANEL_WIDTH))
        .height(Length::Fixed(PANEL_HEIGHT))
        .into()
}

/// One preview: the picture (a click picks it) and its star below. The star's colour shows
/// whether the GIF is a favourite, and its spoken label says what the click does.
fn tile_view(tile: &Tile, favourite: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let colours = &tokens.colors;
    let colour = if favourite {
        colours.icon_accent_primary
    } else {
        colours.icon_secondary
    };
    let label = if favourite {
        t!("w10-gif-unfavourite")
    } else {
        t!("w10-gif-favourite")
    };
    let star = button::labelled(
        button::content(
            icon(Icon::Favourite, ICON_SIZE, colour),
            Some(Message::ToggleGifFavourite(tile.serial)),
        ),
        &label,
    );
    let title = if tile.gif.title.trim().is_empty() {
        t!("w10-gif")
    } else {
        tile.gif.title.clone()
    };
    let picture =
        accessible::labelled(tile.image.view(Some(Message::PickGif(tile.serial))), &title);
    column![picture, star]
        .spacing(tokens.space.x1)
        .width(Length::FillPortion(1))
        .into()
}

/// The API key editor: its title, the secure field, Save, Remove (when a key is stored) and
/// Cancel.
fn key_editor_view(editor: &KeyEditor, has_key: bool) -> Element<'_, Message> {
    let tokens = theme::active();
    let name = provider_name(editor.provider);
    let field: Element<'_, Message> = text_field(
        Some(&t!("w10-gif-key-label")),
        &editor.key,
        &t!("w10-gif-key-placeholder"),
        |key| Message::GifKeyInput(Secret(key)),
    )
    .secure()
    .on_submit(Message::SaveGifKey)
    .into();
    let save_label = t!("w10-gif-key-save");
    let save = button::labelled(
        button::primary(&save_label, Some(Message::SaveGifKey)),
        &save_label,
    );
    let cancel = button::secondary(&t!("w10-gif-key-cancel"), Some(Message::CloseGifKeys));
    let mut actions = row![save].spacing(tokens.space.x2);
    if has_key {
        actions = actions.push(button::destructive_secondary(
            &t!("w10-gif-key-remove"),
            Some(Message::RemoveGifKey),
        ));
    }
    let actions = actions.push(cancel);
    column![
        text(t!("w10-gif-key-title", provider = name.as_str()))
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary),
        field,
        actions,
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    .into()
}

/// A line of the page in the critical colour.
fn critical(line: String) -> Element<'static, Message> {
    let tokens = theme::active();
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_critical_primary)
        .into()
}

/// A line of the page in the secondary colour.
fn secondary(line: String) -> Element<'static, Message> {
    let tokens = theme::active();
    text(line)
        .size(tokens.font.size_body_md)
        .color(tokens.colors.text_secondary)
        .into()
}

#[cfg(test)]
mod tests {
    use lattice_core::api::{Area, ErrorKind, Event, ExtrasEvt};

    use super::*;

    fn gif(id: &str) -> Gif {
        Gif {
            provider: GifProvider::Giphy,
            id: id.to_owned(),
            title: String::new(),
            preview: GifImage {
                url: format!("https://media.example/{id}.gif"),
                width: 0,
                height: 0,
                mime: "image/gif".to_owned(),
            },
            full: GifImage {
                url: format!("https://media.example/{id}/full.gif"),
                width: 0,
                height: 0,
                mime: "image/gif".to_owned(),
            },
        }
    }

    /// The extras commands queued, the core's other commands left out.
    fn queued(state: &mut State) -> Vec<ExtrasCmd> {
        state
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Extras(command) => Some(command),
                _ => None,
            })
            .collect()
    }

    /// A state with the GIF settings loaded: a Giphy key stored, no favourite.
    fn loaded() -> State {
        let mut state = State::default();
        state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
            request: None,
            provider: GifProvider::Giphy,
            has_key: vec![GifProvider::Giphy],
            favourites: Vec::new(),
        }));
        state
    }

    /// A loaded state with the picker open for a room.
    fn open() -> State {
        let mut state = loaded();
        state.open_gif_picker(RoomId::from("!a:example.org"), None);
        let _ = queued(&mut state);
        state
    }

    /// The request of the single search queued.
    fn search_request(state: &mut State) -> RequestId {
        match queued(state).as_slice() {
            [ExtrasCmd::SearchGifs { request, .. }] => *request,
            other => panic!("expected one SearchGifs, got {other:?}"),
        }
    }

    #[test]
    fn init_reads_settings_and_closed_page_wants_no_frames() {
        let mut state = State::default();
        state.init();
        assert!(
            queued(&mut state)
                .iter()
                .any(|command| matches!(command, ExtrasCmd::GetGifSettings { .. }))
        );
        assert!(!state.gif.wants_frames());
    }

    #[test]
    fn search_waits_for_the_pause_and_sends_the_latest_query() {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        let _ = state.update(Message::GifSearch("cats".to_owned()));
        let generation = state.gif.generation;
        state.gif_search_due(generation - 1);
        assert!(queued(&mut state).is_empty());
        state.gif_search_due(generation);
        match queued(&mut state).as_slice() {
            [
                ExtrasCmd::SearchGifs {
                    provider, query, ..
                },
            ] => {
                assert_eq!(*provider, GifProvider::Giphy);
                assert_eq!(query, "cats");
            }
            other => panic!("expected one SearchGifs, got {other:?}"),
        }
    }

    #[test]
    fn blank_query_sends_nothing_and_shows_favourites() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
            request: None,
            provider: GifProvider::Giphy,
            has_key: vec![GifProvider::Giphy],
            favourites: vec![gif("a")],
        }));
        state.open_gif_picker(RoomId::from("!a:example.org"), None);
        // The open asks for the settings and the previews: drained before the blank search.
        let _ = queued(&mut state);
        let _ = state.update(Message::GifSearch("  ".to_owned()));
        assert_eq!(state.gif.favourite_tiles.len(), 1);
        assert!(queued(&mut state).is_empty());
    }

    #[test]
    fn only_the_latest_search_answer_fills_the_grid() {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        let first = search_request(&mut state);
        let _ = state.update(Message::GifSearch("dog".to_owned()));
        state.gif_search_due(state.gif.generation);
        let second = search_request(&mut state);
        state.gif_results(first, &[gif("old")]);
        assert!(state.gif.results.is_empty());
        state.gif_results(second, &[gif("new")]);
        assert_eq!(state.gif.results.len(), 1);
        assert_eq!(state.gif.results[0].gif.id, "new");
    }

    /// A loaded state with `gif` shown as the one result of a search, its preview fetch answered
    /// by nothing (the decode is not run here).
    fn with_result(id: &str) -> State {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        let search = search_request(&mut state);
        state.gif_results(search, &[gif(id)]);
        let _ = queued(&mut state);
        state
    }

    #[test]
    fn star_adds_then_removes_a_favourite() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::ToggleGifFavourite(serial));
        assert!(matches!(
            queued(&mut state).as_slice(),
            [ExtrasCmd::AddGifFavourite { .. }, ..]
        ));
        assert_eq!(state.gif.favourites.len(), 1);
        let _ = state.update(Message::ToggleGifFavourite(serial));
        assert!(queued(&mut state).iter().any(|command| matches!(
            command,
            ExtrasCmd::RemoveGifFavourite { id, .. } if id == "a"
        )));
        assert!(state.gif.favourites.is_empty());
    }

    #[test]
    fn failed_settings_change_refetches_once() {
        let mut state = open();
        let _ = state.update(Message::SelectGifProvider(GifProvider::Klipy));
        let change = match queued(&mut state).as_slice() {
            [ExtrasCmd::SetGifProvider { request, .. }] => *request,
            other => panic!("expected one SetGifProvider, got {other:?}"),
        };
        let error = |request| Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        };
        state.on_event(&error(change));
        let refetch = match queued(&mut state).as_slice() {
            [ExtrasCmd::GetGifSettings { request }] => *request,
            other => panic!("expected one GetGifSettings, got {other:?}"),
        };
        state.on_event(&error(refetch));
        assert!(state.gif.settings_error);
        assert!(queued(&mut state).is_empty());
    }

    #[test]
    fn key_editor_saves_and_removes_a_key() {
        let mut state = open();
        let _ = state.update(Message::OpenGifKeys(GifProvider::Klipy));
        let _ = state.update(Message::GifKeyInput(Secret("secret".to_owned())));
        let _ = state.update(Message::SaveGifKey);
        assert!(state.gif.key_editor.is_none());
        match queued(&mut state).as_slice() {
            [ExtrasCmd::SetGifKey { provider, key, .. }] => {
                assert_eq!(*provider, GifProvider::Klipy);
                assert_eq!(key.as_ref().map(|key| key.0.as_str()), Some("secret"));
            }
            other => panic!("expected one SetGifKey, got {other:?}"),
        }
        let _ = state.update(Message::OpenGifKeys(GifProvider::Giphy));
        let _ = state.update(Message::RemoveGifKey);
        assert!(state.gif.key_editor.is_none());
        match queued(&mut state).as_slice() {
            [ExtrasCmd::SetGifKey { key, .. }] => assert!(key.is_none()),
            other => panic!("expected one SetGifKey, got {other:?}"),
        }
    }

    #[test]
    fn preview_answer_starts_one_decode() {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        let search = search_request(&mut state);
        state.gif_results(search, &[gif("a")]);
        let fetch = match queued(&mut state).as_slice() {
            [ExtrasCmd::FetchGifPreview { request, .. }] => *request,
            other => panic!("expected one FetchGifPreview, got {other:?}"),
        };
        state.on_event(&Event::Extras(ExtrasEvt::GifPreview {
            request: fetch,
            url: "https://media.example/a.gif".to_owned(),
            bytes: vec![1, 2, 3],
        }));
        assert_eq!(state.gif.tasks.len(), 1);
        assert!(state.gif.results[0].fetch.is_none());
    }

    #[test]
    fn opening_the_picker_opens_no_overlay_and_only_its_room() {
        let mut state = loaded();
        let room = RoomId::from("!a:example.org");
        state.open_gif_picker(room.clone(), None);
        assert!(state.gif_picker_open());
        assert!(state.gif_picker_open_for(&room, None));
        assert!(!state.gif_picker_open_for(&RoomId::from("!b:example.org"), None));
        assert!(!state.gif_picker_open_for(&room, Some(&EventId::from("$root:example.org"))));
        assert!(state.take_intents().is_empty());
        assert!(
            queued(&mut state)
                .iter()
                .any(|command| matches!(command, ExtrasCmd::GetGifSettings { .. }))
        );
    }

    #[test]
    fn closing_the_picker_closes_it_and_stops_the_frames() {
        let mut state = with_result("a");
        assert!(state.gif_picker_open());
        let _ = state.update(Message::CloseGifPicker);
        assert!(!state.gif_picker_open());
        assert!(!state.wants_frames());
        assert!(state.gif.results.is_empty());
        assert!(state.gif.favourite_tiles.is_empty());
        assert!(state.take_intents().is_empty());
    }

    #[test]
    fn closing_the_picker_ignores_a_search_still_in_flight() {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        let search = search_request(&mut state);
        state.close_gif_picker();
        state.gif_results(search, &[gif("a")]);
        assert!(state.gif.results.is_empty());
        assert!(!state.gif_picker_open());
    }

    #[test]
    fn closing_the_page_stops_the_frames() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        assert!(state.gif.download.is_some());
        state.overlay_closed();
        assert!(!state.gif.open);
        assert!(!state.gif.wants_frames());
        assert!(!state.wants_frames());
    }

    #[test]
    fn the_frame_clock_is_off_while_idle_and_closed() {
        let state = State::default();
        assert!(!state.wants_frames());
        let mut state = with_result("a");
        assert!(!state.wants_frames());
        state.overlay_closed();
        assert!(!state.wants_frames());
    }

    #[test]
    fn a_new_search_clears_the_previous_results_before_its_answer() {
        let mut state = with_result("a");
        assert_eq!(state.gif.results.len(), 1);
        let _ = state.update(Message::GifSearch("dog".to_owned()));
        state.gif_search_due(state.gif.generation);
        let _ = search_request(&mut state);
        assert!(state.gif.results.is_empty());
    }

    #[test]
    fn a_failed_search_clears_the_results_and_shows_no_empty_line() {
        let mut state = with_result("a");
        let _ = state.update(Message::GifSearch("dog".to_owned()));
        state.gif_search_due(state.gif.generation);
        let search = search_request(&mut state);
        state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(search),
            kind: ErrorKind::Network,
        });
        assert!(state.gif.results.is_empty());
        assert!(state.gif.search_error);
    }

    #[test]
    fn closing_frees_the_previews_and_reopen_fetches_the_favourites_again() {
        let mut state = loaded();
        state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
            request: None,
            provider: GifProvider::Giphy,
            has_key: vec![GifProvider::Giphy],
            favourites: vec![gif("fav")],
        }));
        state.open_gif_picker(RoomId::from("!a:example.org"), None);
        assert_eq!(state.gif.favourite_tiles.len(), 1);
        let _ = queued(&mut state);
        state.overlay_closed();
        assert!(state.gif.favourite_tiles.is_empty());
        assert!(state.gif.results.is_empty());
        state.open_gif_picker(RoomId::from("!a:example.org"), None);
        assert_eq!(state.gif.favourite_tiles.len(), 1);
        let commands = queued(&mut state);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, ExtrasCmd::GetGifSettings { .. }))
        );
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, ExtrasCmd::FetchGifPreview { .. }))
        );
    }

    #[test]
    fn a_search_answer_arriving_after_the_close_is_ignored() {
        let mut state = open();
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        let search = search_request(&mut state);
        state.overlay_closed();
        state.gif_results(search, &[gif("late")]);
        assert!(state.gif.results.is_empty());
    }

    /// The request of the single download queued.
    fn download_request(state: &mut State) -> RequestId {
        match queued(state).as_slice() {
            [ExtrasCmd::DownloadGif { request, .. }] => *request,
            other => panic!("expected one DownloadGif, got {other:?}"),
        }
    }

    #[test]
    fn pick_downloads_the_full_gif_for_the_composer_room() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        match queued(&mut state).as_slice() {
            [ExtrasCmd::DownloadGif { request, gif }] => {
                assert_eq!(gif.id, "a");
                assert_eq!(gif.full.url, "https://media.example/a/full.gif");
                assert!(state.gif_awaits(*request));
            }
            other => panic!("expected one DownloadGif, got {other:?}"),
        }
        let target = state.gif.download.as_ref().map(|download| &download.target);
        assert_eq!(
            target,
            Some(&GifTarget {
                room: RoomId::from("!a:example.org"),
                thread: None,
            })
        );
    }

    #[test]
    fn the_downloaded_gif_goes_to_its_composer_once() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        let request = download_request(&mut state);
        let bytes = Arc::new(vec![1, 2, 3]);
        let (target, attachment) = state
            .gif_file(request, "a.gif", "image/gif", &bytes)
            .expect("the answer is the one awaited");
        assert_eq!(target.room, RoomId::from("!a:example.org"));
        assert_eq!(
            attachment,
            Attachment::new("a.gif", "image/gif", vec![1, 2, 3])
        );
        assert!(Arc::ptr_eq(&attachment.data, &bytes));
        assert!(!state.gif_awaits(request));
        assert!(
            state
                .gif_file(request, "a.gif", "image/gif", &Arc::new(vec![]))
                .is_none()
        );
    }

    #[test]
    fn logging_out_drops_the_download_awaited() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        let request = download_request(&mut state);
        state.gif.clear_download();
        assert!(!state.gif_awaits(request));
        assert!(
            state
                .gif_file(request, "a.gif", "image/gif", &Arc::new(vec![1]))
                .is_none()
        );
    }

    #[test]
    fn a_download_answer_after_a_newer_pick_or_the_close_is_ignored() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        let first = download_request(&mut state);
        let _ = state.update(Message::PickGif(serial));
        let second = download_request(&mut state);
        let file = |state: &mut State, request| {
            state.gif_file(request, "a.gif", "image/gif", &Arc::new(vec![1]))
        };
        assert!(file(&mut state, first).is_none());
        state.overlay_closed();
        assert!(file(&mut state, second).is_none());
    }

    #[test]
    fn a_failed_download_shows_the_error_and_a_new_pick_clears_it() {
        let mut state = with_result("a");
        let serial = state.gif.results[0].serial;
        let _ = state.update(Message::PickGif(serial));
        let request = download_request(&mut state);
        assert!(state.gif_awaits(request));
        state.gif_error(request);
        assert!(state.gif.download.is_none());
        assert!(state.gif.download_error);
        assert!(!state.gif_awaits(request));
        let _ = state.update(Message::PickGif(serial));
        assert!(!state.gif.download_error);
        assert!(state.gif.download.is_some());
    }
}

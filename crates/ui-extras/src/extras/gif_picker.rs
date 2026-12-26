//! The GIF picker (W10.11a2), a popover of the GIF button of the composer: a provider dropdown, a
//! search field and its Search button (a query is also sent once the typing paused for
//! [`DEBOUNCE`]), a two-column masonry of animated previews at their aspect ratio, the favourites
//! while the query is empty, a star overlaid on each preview to keep it, the file size of the full
//! GIF when the provider reported it, an accent outline on the hovered or selected preview, and a
//! gear opening the API key editor of the provider. A click on a preview asks the core for its full
//! image, which is then attached to the composer the picker was opened for (the popover closes).
//!
//! The screen never fetches. It asks the core for the search and for the preview bytes, and
//! decodes the bytes on the blocking pool through [`ImageView`]. The frame clock runs only while
//! an animated preview is on screen.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::theme::fonts::text;
use core_api::extras::{Gif, GifImage, GifProvider, Secret};
use core_api::{Command, EventId, ExtrasCmd, RequestId, RoomId};
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{button as iced_button, column, container, mouse_area, responsive, row, stack};
use iced::{Alignment, Background, Border, Element, Length, Subscription, Task, Theme, window};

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

/// Columns of the masonry grid.
const COLUMNS: usize = 2;

/// Bounds used to keep the declared aspect ratio of a preview in its [`ImageView`]; the masonry
/// draws it at the width of its column.
const PREVIEW_MAX: (f32, f32) = (160.0, 120.0);

/// Size of the icons of the star and the gear, in logical pixels.
const ICON_SIZE: f32 = 16.0;

/// Width of the accent outline of a hovered or selected preview, in logical pixels.
const OUTLINE_WIDTH: f32 = 2.0;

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
    /// The tile under the pointer, if any.
    hovered: Option<u64>,
    /// The tile chosen last (its download is awaited), outlined until another pick or the close.
    selected: Option<u64>,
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
        GifProvider::UrGif => t!("w10-gif-provider-urgif"),
        GifProvider::Imgflip => t!("w10-gif-provider-imgflip"),
        GifProvider::Wikimedia => t!("w10-gif-provider-wikimedia"),
    }
}

/// Whether search can be sent with the settings known now: a keyless provider always can, a
/// provider with keys only when its key is stored.
fn can_search(provider: GifProvider, has_key: &[GifProvider]) -> bool {
    !provider.needs_key() || has_key.contains(&provider)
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
        self.gif.hovered = None;
        self.gif.selected = None;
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
        self.mods.dialog_closed();
    }

    /// Opens the GIF picker for the composer of `room` (and `thread`), as a popover of the GIF
    /// button. The favourites are fetched again, and a query typed before the close is searched
    /// again at once.
    pub(super) fn open_gif_picker(&mut self, room: RoomId, thread: Option<EventId>) {
        self.gif.open = true;
        self.gif.target = Some(GifTarget { room, thread });
        self.gif.hovered = None;
        self.gif.selected = None;
        self.gif.clear_download();
        self.queue_gif(|request| ExtrasCmd::GetGifSettings { request });
        self.rebuild_favourite_tiles();
        if !self.gif.query.trim().is_empty() || self.gif.provider == GifProvider::Imgflip {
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
        if blank && self.gif.provider != GifProvider::Imgflip {
            // The favourites are shown: an answer to the search still in flight is ignored.
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.gif.hovered = None;
            self.gif.selected = None;
            self.sync_gif();
            return Task::none();
        }
        if blank {
            // Imgflip's popular templates replace a previous query's results while its search
            // runs.
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.gif.hovered = None;
            self.gif.selected = None;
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

    /// The user submitted the search (Enter or the Search button): the pause is skipped and the
    /// search is sent now, or the favourites are shown when the query is blank.
    pub(super) fn gif_search_submit(&mut self) {
        self.gif.generation = self.gif.generation.wrapping_add(1);
        if self.gif.query.trim().is_empty() && self.gif.provider != GifProvider::Imgflip {
            self.gif.search_latest = None;
            self.gif.search_error = false;
            self.gif.results.clear();
            self.gif.hovered = None;
            self.gif.selected = None;
            self.sync_gif();
            return;
        }
        self.send_gif_search();
    }

    /// The pointer entered (`Some`) or left (`None`) a preview.
    pub(super) fn gif_hover(&mut self, serial: Option<u64>) {
        self.gif.hovered = serial;
    }

    /// Sends the search of the query with the provider, or clears the results when the provider
    /// has no key: the page then asks for one.
    fn send_gif_search(&mut self) {
        let query = self.gif.query.trim().to_owned();
        let popular = query.is_empty() && self.gif.provider == GifProvider::Imgflip;
        if query.is_empty() && !popular {
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.sync_gif();
            return;
        }
        self.gif.search_error = false;
        if !can_search(self.gif.provider, &self.gif.has_key) {
            self.gif.search_latest = None;
            self.gif.results.clear();
            self.sync_gif();
            return;
        }
        // The previews of the previous search go with it: the grid never shows another query's.
        self.gif.results.clear();
        self.gif.hovered = None;
        self.gif.selected = None;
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
        self.gif.selected = Some(serial);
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
            waiting: None,
        };
        Some((download.target, attachment))
    }

    /// The user clicked the gear of a provider: its key editor opens, empty. A keyless provider
    /// has no key to edit, so nothing opens.
    pub(super) fn open_gif_keys(&mut self, provider: GifProvider) {
        if !provider.needs_key() {
            return;
        }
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
        let blank = self.gif.query.trim().is_empty();
        if blank {
            for tile in self.gif.favourite_tiles.iter_mut() {
                tile.image.tick(elapsed);
            }
        }
        if !blank || self.gif.shows_popular() {
            for tile in self.gif.results.iter_mut() {
                tile.image.tick(elapsed);
            }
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
        self.gif.hovered = None;
        self.gif.selected = None;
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
        let popular = self.gif.shows_popular();
        for tile in self.gif.favourite_tiles.iter_mut() {
            tile.image.set_visible(open && blank);
        }
        for tile in self.gif.results.iter_mut() {
            tile.image.set_visible(open && (!blank || popular));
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

    /// Whether the blank query shows Imgflip's popular templates under the favourites.
    fn shows_popular(&self) -> bool {
        self.provider == GifProvider::Imgflip && self.query.trim().is_empty()
    }

    /// Whether the frame clock is wanted: the page is open and an animated preview is shown.
    fn wants_frames(&self) -> bool {
        self.open
            && if self.shows_popular() {
                self.favourite_tiles
                    .iter()
                    .chain(self.results.iter())
                    .any(|tile| tile.image.wants_ticks())
            } else {
                self.shown().iter().any(|tile| tile.image.wants_ticks())
            }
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

/// Renders the page: the provider and the gear, the search field and its Search button, the key
/// editor when open, the state line, then the masonry of previews, or the empty line when there is
/// none to show.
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
    let mut header_items: Vec<Element<'_, Message>> = vec![picker];
    if gif.provider.needs_key() {
        let gear = icon_button_labelled(
            Icon::Settings,
            ICON_SIZE,
            Some(Message::OpenGifKeys(gif.provider)),
            &t!(
                "w10-gif-keys-named",
                provider = provider_name(gif.provider).as_str()
            ),
        );
        header_items.push(gear);
    }
    let header = row(header_items)
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center);
    let provider_label = provider_name(gif.provider);
    let attribution = secondary(t!(
        "w10-gif-attribution",
        provider = provider_label.as_str()
    ));
    let privacy = secondary(t!("w10-gif-privacy", provider = provider_label.as_str()));
    let search_label = t!("w10-gif-search");
    let search: Element<'_, Message> = accessible::labelled(
        text_field(None, &gif.query, &search_label, Message::GifSearch)
            .on_submit(Message::GifSearchSubmit)
            .width(Length::Fill),
        &search_label,
    );
    let submit_label = t!("w10-gif-search-button");
    let submit = button::labelled(
        button::primary(&submit_label, Some(Message::GifSearchSubmit)),
        &submit_label,
    );
    let search_row = row![container(search).width(Length::Fill), submit]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let mut lines: Vec<Element<'_, Message>> =
        vec![header.into(), attribution, privacy, search_row.into()];
    if gif.provider.needs_key() {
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
    } else {
        lines.push(secondary(t!("w10-gif-no-key-needed")));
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
    let popular = gif.shows_popular();
    let shown = gif.shown();
    if popular {
        if !gif.favourite_tiles.is_empty() {
            let favourites = &gif.favourite_tiles;
            let grid = responsive(move |size| masonry_view(gif, favourites, size.width))
                .width(Length::Fill)
                .height(Length::Shrink);
            lines.push(grid.into());
        }
        if !gif.results.is_empty() {
            lines.push(secondary(t!(
                "w10-gif-popular",
                provider = provider_label.as_str()
            )));
            let templates = &gif.results;
            let grid = responsive(move |size| masonry_view(gif, templates, size.width))
                .width(Length::Fill)
                .height(Length::Shrink);
            lines.push(grid.into());
        } else if gif.search_latest.is_none() && !gif.search_error {
            lines.push(secondary(t!("w10-gif-no-results")));
        }
    } else if shown.is_empty() {
        let empty = if blank {
            t!("w10-gif-no-favourites")
        } else if can_search(gif.provider, &gif.has_key)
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
        let grid = responsive(move |size| masonry_view(gif, shown, size.width))
            .width(Length::Fill)
            .height(Length::Shrink);
        lines.push(grid.into());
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

/// The two masonry columns of `shown` at `column_width`: each tile goes to the shorter column, at
/// full column width and with the height its aspect ratio gives. Returns the tile and its height.
fn masonry_columns(shown: &[Tile], column_width: f32, gap: f32) -> [Vec<(&Tile, f32)>; COLUMNS] {
    let mut columns: [Vec<(&Tile, f32)>; COLUMNS] = std::array::from_fn(|_| Vec::new());
    let mut heights = [0.0_f32; COLUMNS];
    for tile in shown {
        let (frame_width, frame_height) = tile.image.frame_size();
        let ratio = if frame_width > 0.0 {
            frame_height / frame_width
        } else {
            0.75
        };
        let image_height = (column_width * ratio).max(1.0);
        let mut target = 0;
        for index in 1..COLUMNS {
            if heights[index] < heights[target] {
                target = index;
            }
        }
        if !columns[target].is_empty() {
            heights[target] += gap;
        }
        columns[target].push((tile, image_height));
        heights[target] += image_height;
    }
    columns
}

/// The masonry grid at the width the scroller gives it: two columns of previews, side by side.
fn masonry_view<'a>(gif: &'a GifState, shown: &'a [Tile], width: f32) -> Element<'a, Message> {
    let tokens = theme::active();
    let gap = tokens.space.x2;
    let column_width = ((width - gap * (COLUMNS as f32 - 1.0)) / COLUMNS as f32).max(1.0);
    let mut columns = masonry_columns(shown, column_width, gap).into_iter();
    let column_of = |tiles: Vec<(&'a Tile, f32)>| -> Element<'a, Message> {
        let children: Vec<Element<'a, Message>> = tiles
            .into_iter()
            .map(|(tile, height)| {
                let favourite = gif.is_favourite(&tile.gif);
                let active = gif.hovered == Some(tile.serial) || gif.selected == Some(tile.serial);
                tile_view(tile, column_width, height, favourite, active)
            })
            .collect();
        column(children)
            .spacing(gap)
            .width(Length::Fixed(column_width))
            .into()
    };
    let left = columns.next().unwrap_or_default();
    let right = columns.next().unwrap_or_default();
    row![column_of(left), column_of(right)]
        .spacing(gap)
        .align_y(Vertical::Top)
        .width(Length::Fill)
        .into()
}

/// One preview at the width of its column: the picture (a click picks it), the star overlaid in
/// the top-right corner (its colour shows whether the GIF is a favourite, its spoken label says
/// what the click does), the size of the full GIF in the bottom-left corner when known, and the
/// accent outline when the tile is hovered or selected.
fn tile_view<'a>(
    tile: &'a Tile,
    width: f32,
    height: f32,
    favourite: bool,
    active: bool,
) -> Element<'a, Message> {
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
    let title = if tile.gif.title.trim().is_empty() {
        t!("w10-gif")
    } else {
        tile.gif.title.clone()
    };
    let picture = accessible::labelled(
        tile.image
            .view_with_size((width, height), Some(Message::PickGif(tile.serial))),
        &title,
    );
    let star_tokens = tokens.clone();
    let star = iced_button(icon(Icon::Favourite, ICON_SIZE, colour))
        .padding(tokens.space.x1)
        .on_press(Message::ToggleGifFavourite(tile.serial))
        .style(move |_: &Theme, status| {
            let background = match status {
                iced_button::Status::Hovered | iced_button::Status::Pressed => {
                    star_tokens.colors.bg_action_secondary_hovered
                }
                _ => star_tokens.colors.bg_subtle_secondary,
            };
            iced_button::Style {
                background: Some(Background::Color(background)),
                text_color: colour,
                border: Border {
                    radius: star_tokens.radius.full.into(),
                    ..Border::default()
                },
                ..iced_button::Style::default()
            }
        });
    let star = accessible::labelled(star, &label);
    let star_layer = container(star)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Horizontal::Right)
        .align_y(Vertical::Top)
        .padding(tokens.space.x1);

    let mut layers: Vec<Element<'a, Message>> = vec![picture, star_layer.into()];
    if let Some(bytes) = tile.gif.full.size_bytes {
        let badge_tokens = tokens.clone();
        let badge = container(
            text(format_size(bytes))
                .size(tokens.font.size_body_xs)
                .color(colours.text_primary),
        )
        .padding([tokens.space.x0_5, tokens.space.x1])
        .style(move |_: &Theme| {
            let mut background = badge_tokens.colors.bg_canvas_default;
            background.a = 0.85;
            container::Style {
                background: Some(Background::Color(background)),
                border: Border {
                    radius: badge_tokens.radius.sm.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }
        });
        let size_layer = container(badge)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Horizontal::Left)
            .align_y(Vertical::Bottom)
            .padding(tokens.space.x1);
        layers.push(size_layer.into());
    }
    let outline_tokens = tokens.clone();
    let frame = container(stack(layers))
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .clip(true)
        .style(move |_: &Theme| container::Style {
            border: Border {
                color: if active {
                    outline_tokens.colors.border_accent_primary
                } else {
                    outline_tokens.colors.transparent
                },
                width: if active { OUTLINE_WIDTH } else { 0.0 },
                radius: outline_tokens.radius.md.into(),
            },
            ..container::Style::default()
        });
    mouse_area(frame)
        .on_enter(Message::GifHover(Some(tile.serial)))
        .on_exit(Message::GifHover(None))
        .into()
}

/// A file size as shown on a preview: "1.2 MB", "345 KB", "12 B".
fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let value = bytes as f64;
    if value >= MB {
        format!("{:.1} MB", value / MB)
    } else if value >= KB {
        format!("{:.0} KB", (value / KB).round())
    } else {
        format!("{bytes} B")
    }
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
mod tests;

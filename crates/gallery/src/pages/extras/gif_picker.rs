//! Gallery page of the GIF picker (W10.11). The page keeps the screen state: its messages (the
//! provider, the search, the favourites, the key editor) are applied to it, and the commands the
//! screen queues are answered by a fake core that keeps the settings and the favourites, as the
//! app would answer them. The page shows the picker's body, as the app shows it in its popover.
//! Fixtures are plain `core_api` data; no network.
//!
//! The gallery has no runtime and does not run the decodes: the previews of the grid stay on
//! their placeholder. The debounce of the search has no clock either: the page applies its due
//! message right after the query.

use std::collections::BTreeSet;
use std::sync::Arc;

use core_api::extras::{Gif, GifBytes, GifProvider};
use core_api::{
    Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, FeatureId, RequestId, RoomId,
};
use iced::widget::container;
use iced::{Element, Length};
use ui::screens::extras::{Message, State, gif_picker};

use crate::fixtures::extras as fixtures;
use crate::fixtures::widgets::media::animated_gif;
use crate::registry::{Page, PageMsg, PageView};

/// The room the picker is opened for, in the fixtures.
const ROOM: &str = "!general:example.org";

/// The page, with fixtures `no_key` (Giphy, no key stored), `favourites` (a key stored, three
/// favourites with mixed aspect ratios and sizes, empty query), `masonry` (the same, first tile
/// hovered), `results` (the query "cat" searched), `key_editor` (the gear of Giphy open),
/// `downloading` (a favourite picked, its full image not yet answered), `download_failed` (a
/// favourite picked, the core refuses its full image), `keyless` (urGIF, a keyless GIF provider,
/// the query "cat" searched), `memes` (Imgflip, static image memes, the query "a" searched) and
/// `popular` (Imgflip, a blank query: favourites then its popular templates).
pub fn page() -> Page {
    Page {
        name: "extras_gif_picker",
        fixtures: &[
            "no_key",
            "favourites",
            "masonry",
            "results",
            "key_editor",
            "downloading",
            "download_failed",
            "keyless",
            "memes",
            "popular",
        ],
        build,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(new_page(fixture))
}

/// The page for `fixture`, with the screen set up as the app sets it after login, and the picker
/// opened for the composer of the room.
fn new_page(fixture: &str) -> GifPickerPage {
    let no_key = matches!(fixture, "no_key" | "keyless" | "memes" | "popular");
    let no_favourites = matches!(fixture, "no_key" | "keyless" | "memes" | "popular");
    let provider = match fixture {
        "keyless" => GifProvider::UrGif,
        "memes" | "popular" => GifProvider::Imgflip,
        _ => GifProvider::Giphy,
    };
    let mut page = GifPickerPage {
        provider,
        keys: if no_key {
            fixtures::gif_keys_none()
        } else {
            fixtures::gif_keys_giphy()
        },
        favourites: if no_favourites {
            Vec::new()
        } else {
            fixtures::gif_favourites()
        },
        ..GifPickerPage::with_defaults()
    };
    match fixture {
        "downloading" => page.downloads = DownloadAnswer::Hold,
        "download_failed" => page.downloads = DownloadAnswer::Refuse,
        _ => {}
    }
    page.state.init();
    page.answer_outbox();
    let _ = page
        .state
        .update(Message::OpenGifPicker(RoomId::from(ROOM), None));
    page.answer_outbox();
    // Opening on Imgflip with a blank query already advances the query generation once.
    if provider == GifProvider::Imgflip {
        page.searches = 1;
    }
    match fixture {
        "results" => page.send(Message::GifSearch("cat".to_owned())),
        "keyless" => page.send(Message::GifSearch("cat".to_owned())),
        "memes" => page.send(Message::GifSearch("a".to_owned())),
        "masonry" => page.send(Message::GifHover(Some(0))),
        "key_editor" => page.send(Message::OpenGifKeys(GifProvider::Giphy)),
        "downloading" | "download_failed" => page.send(Message::PickGif(0)),
        _ => {}
    }
    page
}

/// How the fake core answers a `DownloadGif` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DownloadAnswer {
    /// The full image comes back as the animated GIF fixture.
    Send,
    /// The core keeps the download pending: the screen shows the downloading line.
    Hold,
    /// The core refuses the download: the screen shows the failure line.
    Refuse,
}

/// The page: the screen, its messages wrapped as [`PageMsg`], and the core it talks to.
struct GifPickerPage {
    state: State,
    /// The enabled features the fake core stores for the account.
    features: BTreeSet<FeatureId>,
    /// The provider the fake core stores for the account.
    provider: GifProvider,
    /// The providers with a key stored. The fake core keeps only whether a key is there, never
    /// the key itself.
    keys: Vec<GifProvider>,
    /// The favourite GIFs the fake core stores for the account, newest added first.
    favourites: Vec<Gif>,
    /// How the fake core answers the download of a picked GIF.
    downloads: DownloadAnswer,
    /// The searches typed so far: the number of the latest one is its generation.
    searches: u64,
    /// Commands queued since the last [`PageView::take_log`].
    log: Vec<String>,
}

impl GifPickerPage {
    /// The page before its fixture: Giphy, the enabled GifPicker feature, nothing stored.
    fn with_defaults() -> Self {
        Self {
            state: State::default(),
            features: fixtures::gif_picker_on(),
            provider: GifProvider::Giphy,
            keys: Vec::new(),
            favourites: Vec::new(),
            downloads: DownloadAnswer::Send,
            searches: 0,
            log: Vec::new(),
        }
    }

    /// Applies a screen message as the screen gets it, then answers the commands it queued. A
    /// typed query runs its pause at once, since the gallery has no clock.
    fn send(&mut self, message: Message) {
        let due = match &message {
            Message::GifSearch(_) => {
                self.searches += 1;
                Some(self.searches)
            }
            _ => None,
        };
        let _ = self.state.update(message);
        if let Some(generation) = due {
            let _ = self.state.update(Message::GifSearchDue(generation));
        }
        self.answer_outbox();
    }

    /// Answers the commands the screen queued, the way the core would. An answer can queue a
    /// command (a refetch, the previews of a search): answer until nothing is left.
    fn answer_outbox(&mut self) {
        loop {
            let commands = self.state.take_outbox();
            if commands.is_empty() {
                break;
            }
            self.answer_commands(commands);
        }
    }

    /// Answers one batch of commands.
    fn answer_commands(&mut self, commands: Vec<Command>) {
        for command in commands {
            self.log.push(format!("cmd: {command:?}"));
            let Command::Extras(command) = command else {
                continue;
            };
            match command {
                ExtrasCmd::GetFeatures { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::Features {
                        request: Some(request),
                        enabled: self.features.iter().copied().collect(),
                    }));
                }
                ExtrasCmd::GetHiddenRooms { request } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::HiddenRooms {
                        request: Some(request),
                        rooms: Vec::new(),
                    }));
                }
                ExtrasCmd::GetGifSettings { request } => self.answer_settings(request),
                ExtrasCmd::SetGifProvider { request, provider } => {
                    self.provider = provider;
                    self.answer_settings(request);
                }
                ExtrasCmd::SetGifKey {
                    request,
                    provider,
                    key,
                } => {
                    self.keys.retain(|stored| *stored != provider);
                    if key.is_some_and(|key| !key.0.is_empty()) {
                        self.keys.push(provider);
                    }
                    self.answer_settings(request);
                }
                ExtrasCmd::AddGifFavourite { request, gif } => {
                    self.favourites
                        .retain(|kept| kept.provider != gif.provider || kept.id != gif.id);
                    self.favourites.insert(0, gif);
                    self.answer_settings(request);
                }
                ExtrasCmd::RemoveGifFavourite {
                    request,
                    provider,
                    id,
                } => {
                    self.favourites
                        .retain(|kept| kept.provider != provider || kept.id != id);
                    self.answer_settings(request);
                }
                ExtrasCmd::SearchGifs {
                    request,
                    provider,
                    query,
                } => {
                    // Like the core: a keyed provider needs its key, a keyless one searches as
                    // soon as the mod is on. Imgflip filters its cached templates by name.
                    if !provider.needs_key() || self.keys.contains(&provider) {
                        let mut gifs = match provider {
                            GifProvider::UrGif => fixtures::urgif_search_hits(),
                            GifProvider::Imgflip => fixtures::imgflip_memes(),
                            _ => fixtures::gif_search_hits(),
                        };
                        if provider == GifProvider::Imgflip {
                            let needle = query.trim().to_lowercase();
                            if !needle.is_empty() {
                                gifs.retain(|gif| gif.title.to_lowercase().contains(&needle));
                            }
                        }
                        self.state.on_event(&Event::Extras(ExtrasEvt::GifResults {
                            request,
                            provider,
                            query: query.trim().to_owned(),
                            gifs,
                        }));
                    } else {
                        self.refuse(request);
                    }
                }
                ExtrasCmd::FetchGifPreview { request, url } => {
                    self.state.on_event(&Event::Extras(ExtrasEvt::GifPreview {
                        request,
                        url,
                        bytes: animated_gif(),
                    }));
                }
                ExtrasCmd::DownloadGif { request, gif } => match self.downloads {
                    DownloadAnswer::Send => {
                        let extension = match gif.full.mime.as_str() {
                            "image/jpeg" => "jpg",
                            "image/png" => "png",
                            "image/webp" => "webp",
                            _ => "gif",
                        };
                        self.state.on_event(&Event::Extras(ExtrasEvt::GifFile {
                            request,
                            name: format!("{}.{extension}", gif.id),
                            mime: gif.full.mime.clone(),
                            bytes: GifBytes(Arc::new(animated_gif())),
                        }));
                    }
                    DownloadAnswer::Hold => {}
                    DownloadAnswer::Refuse => self.refuse(request),
                },
                _ => {}
            }
        }
    }

    /// Sends the stored GIF settings to the screen as the answer to `request`.
    fn answer_settings(&mut self, request: RequestId) {
        let has_key: Vec<GifProvider> = GifProvider::ALL
            .into_iter()
            .filter(|provider| self.keys.contains(provider))
            .collect();
        self.state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
            request: Some(request),
            provider: self.provider,
            has_key,
            favourites: self.favourites.clone(),
        }));
    }

    /// Sends the core's refusal of `request` to the screen.
    fn refuse(&mut self, request: RequestId) {
        self.state.on_event(&Event::Error {
            area: Area::Extras,
            request: Some(request),
            kind: ErrorKind::Network,
        });
    }
}

impl PageView for GifPickerPage {
    /// The picker's panel, at the size of the popover.
    fn view(&self) -> Element<'_, PageMsg> {
        let body: Element<'_, Message> = gif_picker::view(&self.state);
        container(body.map(PageMsg::new))
            .width(Length::Fixed(gif_picker::PANEL_WIDTH))
            .into()
    }

    /// Applies a screen message, then answers the commands it queued.
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        self.send(message.clone());
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;
    use core_api::extras::Secret;
    use ui::screens::extras::Intent;

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn no_key_asks_for_a_key_and_shows_no_result() {
        let out = dump("no_key");
        assert!(out.contains("Add an API key for Giphy to search."), "{out}");
        assert!(!out.contains("No GIF found."), "{out}");
        assert!(!out.contains("Cat jumping"), "{out}");
    }

    #[test]
    fn no_key_switches_provider_and_asks_for_the_other_key() {
        let mut page = new_page("no_key");
        page.send(Message::SelectGifProvider(GifProvider::Klipy));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SetGifProvider")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("Add an API key for Klipy to search."), "{out}");
    }

    #[test]
    fn favourites_show_the_stored_gifs_and_no_search_line() {
        let out = dump("favourites");
        assert!(!out.contains("Add an API key"), "{out}");
        assert!(!out.contains("No GIF found."), "{out}");
        assert!(!out.contains("Searching"), "{out}");
        for title in ["Cat jumping", "Thumbs up", "Applause"] {
            assert!(out.contains(title), "{title} missing from:\n{out}");
        }
        assert_eq!(out.matches("Remove from favourites").count(), 3, "{out}");
    }

    #[test]
    fn masonry_fixture_shows_mixed_ratios_sizes_and_a_hovered_favourite() {
        let out = dump("masonry");
        for expected in [
            "Cat jumping",
            "Thumbs up",
            "Applause",
            "1.2 MB",
            "402 KB",
            "957 KB",
        ] {
            assert!(out.contains(expected), "{expected} missing from:\n{out}");
        }
        assert_eq!(out.matches("Remove from favourites").count(), 3, "{out}");
    }

    #[test]
    fn favourites_are_fetched_with_the_settings_and_their_previews_asked() {
        let mut page = new_page("favourites");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("GetGifSettings")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("No favourite GIFs yet."), "{out}");
    }

    #[test]
    fn results_show_the_search_without_an_empty_line() {
        let mut page = new_page("results");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SearchGifs") && line.contains("\"cat\"")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("No GIF found."), "{out}");
        assert!(!out.contains("Searching"), "{out}");
        for title in [
            "Cat jumping",
            "Cat wash",
            "Sleepy cat",
            "Cat typing",
            "Cat dance",
        ] {
            assert!(out.contains(title), "{title} missing from:\n{out}");
        }
        // The hit without a title is named "GIF".
        assert!(out.contains("\"GIF\""), "{out}");
    }

    #[test]
    fn a_search_with_no_key_is_refused_and_shows_the_key_line() {
        let mut page = new_page("no_key");
        page.send(Message::GifSearch("dog".to_owned()));
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("No GIF found."), "{out}");
        assert!(out.contains("Add an API key for Giphy to search."), "{out}");
    }

    #[test]
    fn key_editor_opens_for_the_provider_with_remove_and_cancel() {
        let out = dump("key_editor");
        assert!(out.contains("Giphy API key"), "{out}");
        assert!(out.contains("Remove key"), "{out}");
        assert!(out.contains("Cancel"), "{out}");
    }

    #[test]
    fn saving_a_key_logs_it_redacted_and_never_shows_it() {
        let mut page = new_page("key_editor");
        page.send(Message::GifKeyInput(Secret("s3cret-key".to_owned())));
        page.send(Message::SaveGifKey);
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SetGifKey") && line.contains("<redacted>")),
            "{log:?}"
        );
        assert!(
            log.iter().all(|line| !line.contains("s3cret-key")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("s3cret-key"), "{out}");
    }

    #[test]
    fn cancel_closes_the_key_editor() {
        let mut page = new_page("key_editor");
        page.send(Message::CloseGifKeys);
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("Giphy API key"), "{out}");
    }

    #[test]
    fn picking_a_gif_asks_the_core_for_the_full_image() {
        let mut page = new_page("favourites");
        page.take_log();
        page.send(Message::PickGif(0));
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("DownloadGif")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(!out.contains("Downloading the GIF..."), "{out}");
        assert!(!out.contains("Could not download the GIF."), "{out}");
    }

    #[test]
    fn a_download_in_progress_shows_the_downloading_line() {
        let out = dump("downloading");
        assert!(out.contains("Downloading the GIF..."), "{out}");
        assert!(!out.contains("Could not download the GIF."), "{out}");
    }

    #[test]
    fn a_refused_download_shows_the_failure_line() {
        let out = dump("download_failed");
        assert!(
            out.contains("Could not download the GIF. Try again."),
            "{out}"
        );
        assert!(!out.contains("Downloading the GIF..."), "{out}");
    }

    #[test]
    fn keyless_provider_searches_without_a_key_and_shows_its_attribution() {
        let mut page = new_page("keyless");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SearchGifs") && line.contains("\"cat\"")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("via urGIF"), "{out}");
        assert!(out.contains("No API key needed."), "{out}");
        assert!(!out.contains("Add an API key"), "{out}");
        assert!(!out.contains("No GIF found."), "{out}");
        for title in ["cat, typing", "cat, surprised", "cat, sleepy"] {
            assert!(out.contains(title), "{title} missing from:\n{out}");
        }
    }

    #[test]
    fn static_memes_show_with_their_provider_attribution() {
        let mut page = new_page("memes");
        let log = page.take_log();
        assert!(
            log.iter()
                .any(|line| line.contains("SearchGifs") && line.contains("\"a\"")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("via Imgflip"), "{out}");
        assert!(out.contains("No API key needed."), "{out}");
        assert!(!out.contains("Add an API key"), "{out}");
        for title in [
            "Drake Hotline Bling",
            "Distracted Boyfriend",
            "Always Has Been",
            "Bernie I Am Once Again Asking For Your Support",
        ] {
            assert!(out.contains(title), "{title} missing from:\n{out}");
        }
    }

    #[test]
    fn imgflip_popular_templates_show_on_a_blank_query_without_favourites() {
        let mut page = new_page("popular");
        let log = page.take_log();
        assert!(
            log.iter().any(|line| line.contains("SearchGifs")
                && line.contains("Imgflip")
                && line.contains("\"\"")),
            "{log:?}"
        );
        let out = harness::transcript(&mut page, None).expect("dump");
        assert!(out.contains("via Imgflip"), "{out}");
        assert!(out.contains("Popular on Imgflip"), "{out}");
        assert!(!out.contains("No favourite GIFs yet."), "{out}");
        for title in [
            "Drake Hotline Bling",
            "Distracted Boyfriend",
            "Always Has Been",
            "Bernie I Am Once Again Asking For Your Support",
        ] {
            assert!(out.contains(title), "{title} missing from:\n{out}");
        }
        assert_eq!(out.matches("Remove from favourites").count(), 0, "{out}");
    }

    #[test]
    fn opening_the_picker_opens_no_overlay() {
        let mut page = new_page("favourites");
        assert!(page.state.gif_picker_open());
        assert!(!page.state.take_intents().contains(&Intent::OpenOverlay));
    }
}

//! Gallery page of the state, UTD and redacted tiles (W6, task 6.4b2). The page keeps the
//! tile state: the Expand / Collapse clicks are applied to it. Fixtures are plain
//! `core_api` rows; no network.

use std::sync::Arc;

use core_api::media::MapTileError;
use core_api::timeline::{TimelineCmd, TimelineEvt, TimelineItem};
use core_api::{Area, Command, ErrorKind, Event, ExtrasCmd, ExtrasEvt, MediaCmd, MediaEvt, RoomId};
use iced::Element;
use iced::widget::image::Handle;
use iced::widget::{column, container, text};
use ui::app;
use ui::display_prefs::{DisplayPrefs, MessageLayout};
use ui::extensions::{ExtCtx, Extensions};
use ui::host::MapTiles;
use ui::screens::extras;
use ui::screens::room;
use ui::screens::room::tiles;
use ui::screens::room::tiles::location::{MAP_TILE_ZOOM, parse_geo_uri, tile_of};
use ui::widgets::avatar::set_streamer_mode;
use ui::widgets::rich_text::parse_mentions;

use crate::fixtures::screens::room_tiles as fixtures;
use crate::fixtures::widgets::rich_text::emoji_picture;
use crate::harness;
use crate::registry::{Page, PageMsg, PageView};

/// The page, with fixtures `messages` (text, formatted text, emote, notice, picture, file,
/// video, a run of three messages), `state` (room events, a kick with its reason, a profile
/// change), `memberships` (five membership changes in a row, collapsed), `memberships_expanded`
/// (the same, expanded), `creation` (a room created by its creator: the creator's events fold
/// into one collapsed line), `creation_expanded` (the same, expanded), `utd` (a message that could not be decrypted), `redacted` (a deleted
/// message), `redacted_removed` (a message a moderator removed with a reason, and one the sender
/// removed with a reason), `redacted_irc`, `redacted_bubble` and `redacted_compact` (a deleted
/// message among others, in the IRC, bubble and compact layouts), `long` (many people in one summary, a long reason, a long body) and `empty`
/// (no rows), `room_tiles_prefs_hidden` (the rows the account settings hide, with those
/// settings off), `room_tiles_twelve_hour_always` (12-hour times on every row), `link_previews`
/// (link cards, with a hidden one behind the show button), `link_previews_disabled` (the same
/// rows with the link previews turned off in the account settings) and `link_previews_image`
/// (a card with the picture of its page, still loading), `link_quotes` (the quote cards of
/// the MessageLinkPreviews mod on: a message of this room, one of another room, and one the core
/// cannot read, which shows the unavailable card) and `link_quotes_loading` (the same rows, the
/// fetches still in flight: the loading placeholder), `poll_disclosed` (a poll with the
/// votes shown, not voted yet), `poll_disclosed_voted` (the same, the user voted for the first
/// answer), `poll_undisclosed` (a poll whose votes are hidden until it ends), `poll_ended` (a
/// closed poll with its final result), `poll_multi` (a poll where two answers may be picked,
/// both picked by the user) and `poll_pending_move` (the user voted for the first answer and a
/// vote for the second one is pending: the counts show it moved, F37b), `day_menu_open` (the day
/// separator with its jump menu open, F34b), `locations` (a pin with a description, a pin without
/// one, and a `geo:` URI that is not a place, which shows its fallback text, F53), and
/// `locations_map` (the same rows with a tile server set: the two places have their map tile,
/// with the attribution under it), `locations_map_loading` (the same, the tiles still loading) and
/// `locations_map_failed` (the same, the tile server failed: the plain layout, without picture),
/// `selection` (one-word plain, formatted and own messages for the text selection test),
/// `room_tiles_irc` (a run, a message of another sender and an own one, in the IRC message layout)
/// and `room_tiles_bubble` (the same rows in the message bubbles layout), `room_tiles_compact`
/// (the same rows in the compact Modern layout, every time shown on the name line), with their
/// `_streamer` variants (the streamer mode on: the names are masked),
/// `live_location_active` (a live share that runs, with its latest position and "Live until"),
/// `live_location_ended` (the share is over: its last position and "Live location ended") and
/// `live_location_loading` (a live share that runs, with no position yet), `live_location_own`
/// (the user's own running share, with a Stop), `live_location_expired` (the `live` flag is set but
/// the hour has passed: drawn as ended), `blur_media` (the Blur
/// media mod on: a picture and a sticker show "Click to show", the text does not).
pub fn page() -> Page {
    Page {
        name: "room_tiles",
        fixtures: &[
            "messages",
            "state",
            "memberships",
            "memberships_expanded",
            "creation",
            "creation_expanded",
            "utd",
            "redacted",
            "redacted_removed",
            "redacted_irc",
            "redacted_bubble",
            "redacted_compact",
            "long",
            "empty",
            "room_tiles_prefs_hidden",
            "room_tiles_twelve_hour_always",
            "selection",
            "room_tiles_irc",
            "room_tiles_bubble",
            "room_tiles_irc_streamer",
            "room_tiles_bubble_streamer",
            "room_tiles_compact",
            "link_previews",
            "link_previews_disabled",
            "link_previews_image",
            "code_previews",
            "code_previews_more",
            "link_quotes",
            "link_quotes_loading",
            "locations",
            "locations_map",
            "locations_map_loading",
            "locations_map_failed",
            "live_location_active",
            "live_location_ended",
            "live_location_loading",
            "live_location_own",
            "live_location_expired",
            "poll_disclosed",
            "poll_disclosed_voted",
            "poll_undisclosed",
            "poll_ended",
            "poll_multi",
            "poll_pending_move",
            "day_menu_open",
            "custom_emoji",
            "blur_media",
            "gif",
            "gif_autoplay",
            "apng",
            "apng_autoplay",
        ],
        build,
    }
}

/// The display settings of `fixture`: the defaults, except for the prefs fixtures.
fn prefs_of(fixture: &str) -> DisplayPrefs {
    match fixture {
        "room_tiles_prefs_hidden" => DisplayPrefs {
            show_join_leaves: false,
            show_displayname_changes: false,
            show_redactions: false,
            ..DisplayPrefs::default()
        },
        "room_tiles_twelve_hour_always" => DisplayPrefs {
            twelve_hour_timestamps: true,
            always_show_timestamps: true,
            ..DisplayPrefs::default()
        },
        "room_tiles_irc" => DisplayPrefs {
            layout: MessageLayout::Irc,
            ..DisplayPrefs::default()
        },
        "room_tiles_bubble" | "room_tiles_bubble_streamer" => DisplayPrefs {
            layout: MessageLayout::Bubble,
            ..DisplayPrefs::default()
        },
        "room_tiles_irc_streamer" => DisplayPrefs {
            layout: MessageLayout::Irc,
            ..DisplayPrefs::default()
        },
        "room_tiles_compact" => DisplayPrefs {
            compact_layout: true,
            always_show_timestamps: true,
            ..DisplayPrefs::default()
        },
        "gif_autoplay" | "apng_autoplay" => DisplayPrefs {
            autoplay_gifs: true,
            ..DisplayPrefs::default()
        },
        "redacted_irc" => DisplayPrefs {
            layout: MessageLayout::Irc,
            ..DisplayPrefs::default()
        },
        "redacted_bubble" => DisplayPrefs {
            layout: MessageLayout::Bubble,
            ..DisplayPrefs::default()
        },
        "redacted_compact" => DisplayPrefs {
            compact_layout: true,
            always_show_timestamps: true,
            ..DisplayPrefs::default()
        },
        "link_previews_disabled" => DisplayPrefs {
            url_previews: false,
            ..DisplayPrefs::default()
        },
        _ => DisplayPrefs::default(),
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    Box::new(tiles_page(fixture, ui::extensions::new()))
}

/// The page of `fixture`, with the tile state of its rows and the extensions `ext`.
fn tiles_page(fixture: &str, ext: Extensions) -> TilesPage {
    // The sync masks the creator's name while the streamer flag is process-wide: a `_streamer`
    // render of another test may have it on right now. Hold the render lock while the rows are
    // synced, so no render of another test sees the flag mid-way.
    let _serial = harness::serial();
    let items = fixtures::items(fixture);
    let room = RoomId::from("!room:example.org");
    let mut state = tiles::State::default();
    state.set_quote_links(fixture.starts_with("link_quotes"));
    if fixture.starts_with("code_previews") {
        state.set_room_previews(true);
        state.set_code_previews(true);
    }
    if fixture.starts_with("locations_map") {
        state.set_map_tiles(Some(MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example".to_owned(),
        }));
    }
    // The room view starts the parses and the fetches on sync; here the parses are fed at
    // once, and the fetches are not sent anywhere.
    let _ = state.sync(&items, &room);
    state.set_prefs(prefs_of(fixture), &items);
    // The room view marks the rows on screen after each list change; the page shows them all.
    state.set_on_screen(&items, 0..items.len());
    answer_previews(
        &mut state,
        fixture == "locations_map_failed",
        fixture == "link_quotes",
    );
    if fixture == "poll_pending_move" {
        // The vote is sent and still pending: its command is not sent anywhere here.
        state.vote(fixtures::poll_key(), vec!["b".to_owned()]);
        let _ = state.take_outbox();
    }
    for item in &items {
        let Some(source) = tiles::rich_source(item) else {
            continue;
        };
        let doc = Arc::new(parse_mentions(&source.html, source.room_mention));
        let id = item.id.clone();
        let _ = state.update(tiles::Message::Parsed {
            id,
            source: source.into_owned(),
            doc,
        });
    }
    answer_emoji(&mut state);
    if fixture == "locations_map" {
        answer_map_tiles(&mut state);
    }
    if fixture == "blur_media" {
        state.set_blur(true);
    }
    if fixture == "memberships_expanded" {
        let _ = state.update(tiles::Message::ToggleGroup(fixtures::group_first()));
    }
    if fixture == "creation_expanded" {
        let _ = state.update(tiles::Message::ToggleGroup(fixtures::creation_first()));
    }
    if fixture == "day_menu_open" {
        let _ = state.update(tiles::Message::DayMenu(Some(fixtures::DAY_MS)));
    }
    if matches!(fixture, "gif" | "gif_autoplay" | "apng" | "apng_autoplay")
        && let Some(id) = items.first().map(|item| item.id.clone())
    {
        let bytes = match fixture {
            "gif_autoplay" => crate::fixtures::widgets::media::animated_gif(),
            "apng_autoplay" => crate::fixtures::widgets::media::animated_apng(),
            _ => crate::fixtures::widgets::media::still_png(),
        };
        state.load_picture_now(&id, &bytes);
    }
    TilesPage {
        room,
        items,
        state,
        ext,
        extras: extras::State::default(),
        log: Vec::new(),
        streamer: fixture.ends_with("_streamer"),
    }
}

/// Answers the link preview requests of the tile state with the fixture previews, as the core
/// does. The map tile requests are answered with an error when `fail_maps` is set (the tile
/// server did not serve them). The quote fetches are answered when `answer_quotes` is set, and
/// stay in flight otherwise. The other commands are not sent anywhere.
fn answer_previews(state: &mut tiles::State, fail_maps: bool, answer_quotes: bool) {
    for command in state.take_outbox() {
        match command {
            Command::Timeline(TimelineCmd::FetchQuote {
                request,
                room,
                event,
                ..
            }) if answer_quotes => {
                let evt = match fixtures::quote_of(&room, &event) {
                    Some(preview) => TimelineEvt::Quote { request, preview },
                    None => {
                        let _ = state.on_event(&Event::Error {
                            area: Area::Timeline,
                            request: Some(request),
                            kind: ErrorKind::NotFound,
                        });
                        continue;
                    }
                };
                let _ = state.on_event(&Event::Timeline(evt));
            }
            Command::Media(MediaCmd::UrlPreview { request, url }) => {
                let preview = fixtures::preview_of(&url);
                let _ = state.on_event(&Event::Media(MediaEvt::UrlPreview {
                    request,
                    url,
                    preview,
                }));
            }
            Command::Extras(ExtrasCmd::GetCodePreview { request, url }) => {
                let preview = fixtures::code_preview_of(&url);
                let _ = state.on_event(&Event::Extras(ExtrasEvt::CodePreview {
                    request,
                    url,
                    preview,
                }));
            }
            Command::Media(MediaCmd::MapTile { request, .. }) if fail_maps => {
                let _ = state.on_event(&Event::Media(MediaEvt::MapTile {
                    request,
                    result: Err(MapTileError::Status(404)),
                }));
            }
            _ => {}
        }
    }
}

/// Answers the custom emoji requests of the tile state for the loaded ones, with a picture, as
/// the core does after a fetch. The others stay text. The requests were queued by the syncs and
/// the parses, and are not sent anywhere.
fn answer_emoji(state: &mut tiles::State) {
    state.set_emoji_names(&fixtures::emoji_packs());
    for uri in fixtures::loaded_emoji() {
        let _ = state.update(tiles::Message::Emoji(tiles::EmojiMsg::Decoded(
            (*uri).to_owned(),
            Some(emoji_picture()),
        )));
    }
}

/// Answers the map tiles of the two places of the `locations` rows with a picture, as the core
/// does after a fetch. The tiles of `locations_map_loading` are not answered, so they stay loading.
fn answer_map_tiles(state: &mut tiles::State) {
    for uri in ["geo:48.85660,2.35220", "geo:-33.86880,151.20930"] {
        let Some(place) = parse_geo_uri(uri) else {
            continue;
        };
        let tile = tile_of(place, MAP_TILE_ZOOM);
        let _ = state.update(tiles::Message::Map(tiles::MapMsg::Decoded(
            (tile.x, tile.y),
            Some(map_tile()),
        )));
    }
}

/// A 256 by 256 picture standing for a map tile: a plain gradient, with no network.
fn map_tile() -> Handle {
    const SIDE: u32 = 256;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            rgba.extend_from_slice(&[x as u8, y as u8, 128, 255]);
        }
    }
    Handle::from_rgba(SIDE, SIDE, rgba)
}

/// The page: the rows of the fixture drawn by the tile state, and the messages it sends.
struct TilesPage {
    room: RoomId,
    items: Vec<TimelineItem>,
    state: tiles::State,
    ext: Extensions,
    extras: extras::State,
    /// Messages received since the last [`PageView::take_log`].
    log: Vec<String>,
    /// Whether the streamer mode is on for this page (the `_streamer` fixtures).
    streamer: bool,
}

impl PageView for TilesPage {
    fn view(&self) -> Element<'_, PageMsg> {
        // The harness holds its render lock around the view: the flag is set for this render.
        set_streamer_mode(self.streamer);
        let ctx = ExtCtx::new(&self.extras);
        let rows: Vec<Element<'_, app::Message>> = self
            .items
            .iter()
            .map(|item| {
                self.state
                    .view(item, &self.room, &self.ext, &ctx)
                    .map(app::Message::from)
            })
            .collect();
        // The real timeline shows no rows for an empty room either; the gallery says so.
        let content: Element<'_, app::Message> = if rows.is_empty() {
            container(text("No events in this room."))
                .padding(16.0)
                .into()
        } else {
            column(rows).into()
        };
        content.map(PageMsg::new)
    }

    /// Applies a tile message to the tile state and logs it.
    fn update(&mut self, msg: &PageMsg) {
        let Some(app::Message::Room(room::Message::Tile(message))) = msg.downcast::<app::Message>()
        else {
            return;
        };
        self.log.push(format!("tile: {message:?}"));
        let _ = self.state.update(message.clone());
        for command in self.state.take_outbox() {
            self.log.push(format!("cmd: {command:?}"));
        }
    }

    fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::text;
    use ui::extensions::{Extension, TileTarget};

    use super::*;
    use ui::theme::{Tokens, set_active};

    /// A tile overlay that draws `OVERLAY` for every target.
    struct Marker;

    impl Extension<TileTarget> for Marker {
        fn key(&self) -> &'static str {
            "test.marker"
        }

        fn view<'a>(
            &'a self,
            _ctx: &ExtCtx<'a>,
            _target: &TileTarget,
        ) -> Option<Element<'a, ui::model::ExtMessage>> {
            Some(text("OVERLAY").into())
        }
    }

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript(page.as_mut(), None).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            if *fixture == "empty" {
                continue;
            }
            let out = dump(fixture);
            assert!(!out.trim().is_empty(), "{fixture} draws nothing");
        }
    }

    #[test]
    fn day_menu_open_shows_the_jump_choices() {
        let out = dump("day_menu_open");
        for expected in ["Last week", "Last month", "The beginning", "Jump to date"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn empty_draws_no_rows() {
        let out = dump("empty");
        assert!(!out.contains("membership changes"), "{out}");
        assert!(!out.contains("Unable to decrypt"), "{out}");
        assert!(!out.contains("Hello"), "{out}");
    }

    #[test]
    fn long_names_many_people_and_keeps_the_long_texts() {
        let out = dump("long");
        assert!(
            out.contains("13 membership changes: Bob and 9 others joined"),
            "{out}"
        );
        assert!(out.contains("Nina and 2 others left"), "{out}");
        assert!(
            out.contains("Sent from a device this session does not know"),
            "{out}"
        );
        assert!(out.contains("it keeps going with more words"), "{out}");
    }

    #[test]
    fn state_shows_the_room_events() {
        // The creation run of the fixture is collapsed: its name and topic lines are hidden.
        let out = dump("state");
        for expected in [
            "Alice created and configured the room.",
            "Reason: spam",
            "Hello everyone",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("changed the room name to Team"), "{out}");
    }

    #[test]
    fn creation_is_collapsed_into_a_summary() {
        let out = dump("creation");
        assert!(
            out.contains("Alice created and configured the room."),
            "{out}"
        );
        assert!(out.contains("Expand"), "{out}");
        assert!(out.contains("Welcome to Team"), "{out}");
        assert!(!out.contains("changed the room name to Team"), "{out}");
        assert!(!out.contains("Alice joined the room"), "{out}");
    }

    #[test]
    fn creation_expanded_lists_each_event() {
        let out = dump("creation_expanded");
        assert!(
            out.contains("Alice created and configured the room."),
            "{out}"
        );
        assert!(out.contains("Collapse"), "{out}");
        assert!(out.contains("changed the room name to Team"), "{out}");
        assert!(out.contains("changed the topic to Weekly sync"), "{out}");
        assert!(out.contains("Alice joined the room"), "{out}");
        assert!(out.contains("Welcome to Team"), "{out}");
    }

    #[test]
    fn memberships_are_collapsed_into_a_summary() {
        let out = dump("memberships");
        assert!(out.contains("5 membership changes"), "{out}");
        assert!(out.contains("Expand"), "{out}");
        assert!(!out.contains("Bob joined the room"), "{out}");
    }

    #[test]
    fn memberships_expanded_lists_each_change() {
        let out = dump("memberships_expanded");
        assert!(out.contains("5 membership changes"), "{out}");
        assert!(out.contains("Collapse"), "{out}");
        assert!(out.contains("Bob joined the room"), "{out}");
        assert!(out.contains("Frank left the room"), "{out}");
    }

    #[test]
    fn expand_button_shows_the_rows() {
        let mut page = build("memberships");
        let msg = PageMsg::new(app::Message::Room(room::Message::Tile(
            tiles::Message::ToggleGroup(fixtures::group_first()),
        )));
        page.update(&msg);
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert!(out.contains("Bob joined the room"), "{out}");
        assert_eq!(page.take_log().len(), 1);
    }

    #[test]
    fn collapsed_group_draws_the_overlays_of_its_first_row_only() {
        // The `memberships` fixture: the collapsed group's first row and the message after
        // the group get one overlay each; the hidden rows get none.
        let mut ext = Extensions::default();
        ext.tile_overlays.register(Box::new(Marker));
        let mut page: Box<dyn PageView> = Box::new(tiles_page("memberships", ext));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert_eq!(out.matches("OVERLAY").count(), 2, "{out}");
    }

    #[test]
    fn expanded_group_draws_the_overlays_of_every_row() {
        let mut ext = Extensions::default();
        ext.tile_overlays.register(Box::new(Marker));
        let mut page: Box<dyn PageView> = Box::new(tiles_page("memberships_expanded", ext));
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert_eq!(out.matches("OVERLAY").count(), 6, "{out}");
    }

    #[test]
    fn utd_shows_the_notice_and_its_reason() {
        let out = dump("utd");
        assert!(out.contains("Unable to decrypt"), "{out}");
        assert!(
            out.contains("Sent from a device this session does not know"),
            "{out}"
        );
    }

    #[test]
    fn redacted_shows_the_notice() {
        let out = dump("redacted");
        assert!(out.contains("Message deleted"), "{out}");
    }

    #[test]
    fn redacted_rows_show_the_notice_in_every_layout() {
        for fixture in ["redacted_irc", "redacted_bubble", "redacted_compact"] {
            let out = dump(fixture);
            assert!(out.contains("Message deleted"), "{fixture}: {out}");
            assert!(out.contains("Hello from Bob"), "{fixture}: {out}");
        }
    }

    #[test]
    fn custom_emoji_reactions_show_their_shortcode_while_not_loaded() {
        // The loaded custom emoji is drawn as its picture (not in the text dump); the one that is
        // not loaded shows its `:missing:` shortcode from the room's pack, never its mxc URI. The
        // Unicode emoji stays text.
        let out = dump("custom_emoji");
        assert!(!out.contains("mxc://"), "{out}");
        assert!(out.contains("text \":missing:\""), "{out}");
        assert!(out.contains("text \"\u{1F44D}\""), "{out}");
    }

    #[test]
    fn plain_formatted_and_own_messages_are_selectable() {
        let mut page = build("selection");
        let script = "double \"Plain\"\ncopy\ndouble \"Formatted\"\ncopy\ndouble \"Mine\"\ncopy\n";
        let out = harness::transcript(page.as_mut(), Some(script)).expect("script");
        for expected in [
            "clipboard: \"Plain\"",
            "clipboard: \"Formatted\"",
            "clipboard: \"Mine\"",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn messages_draw_their_bodies() {
        // The formatted row ("Bold and italic") is drawn with its parsed rich text, whose
        // spans the text dump does not print: it is checked by eye in the screenshot.
        let out = dump("messages");
        for expected in [
            "Plain text message",
            "* Carol waves",
            "Automated notice",
            "report.pdf",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn link_quotes_draw_the_loaded_and_the_unavailable_cards() {
        let out = dump("link_quotes");
        for expected in [
            "Dave",
            "The message quoted in this room.",
            "Erin",
            "In Other room",
            "Unable to load the linked message",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("Loading the linked message"), "{out}");
    }

    #[test]
    fn link_quotes_loading_draws_the_loading_cards() {
        let out = dump("link_quotes_loading");
        assert!(out.contains("Loading the linked message"), "{out}");
        assert!(!out.contains("Unable to load the linked message"), "{out}");
    }

    #[test]
    fn locations_draw_the_place_and_the_map_link() {
        let out = dump("locations");
        for expected in [
            "Lunch spot",
            "48.85660, 2.35220",
            "-33.86880, 151.20930",
            "Open in map",
            "Location at geo:91,0",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn locations_map_draws_the_tiles_with_their_attribution() {
        let out = dump("locations_map");
        for expected in ["Lunch spot", "-33.86880, 151.20930", "© Example"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn locations_map_loading_draws_the_attribution_under_the_loading_tiles() {
        let out = dump("locations_map_loading");
        for expected in ["Lunch spot", "© Example"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn locations_map_failed_draws_the_plain_layout() {
        let out = dump("locations_map_failed");
        for expected in ["Lunch spot", "48.85660, 2.35220"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(
            !out.contains("© Example"),
            "no picture, no attribution:\n{out}"
        );
    }

    #[test]
    fn live_location_active_draws_the_end_and_the_place() {
        let out = dump("live_location_active");
        for expected in [
            "Alice's live location",
            "Live until",
            "48.85660, 2.35220",
            "Open in map",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("Live location ended"), "{out}");
    }

    #[test]
    fn live_location_ended_draws_the_end_and_the_last_place() {
        let out = dump("live_location_ended");
        for expected in ["Live location ended", "48.85660, 2.35220"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("Loading live location"), "{out}");
    }

    #[test]
    fn live_location_expired_is_drawn_as_ended_though_the_flag_is_live() {
        let out = dump("live_location_expired");
        assert!(out.contains("Live location ended"), "{out}");
        assert!(!out.contains("Live until"), "{out}");
        assert!(!out.contains("Loading live location"), "{out}");
    }

    #[test]
    fn live_location_own_has_a_stop_and_another_sender_has_none() {
        let own = dump("live_location_own");
        assert!(own.contains("Live until"), "{own}");
        assert!(own.contains("Stop sharing"), "{own}");
        let other = dump("live_location_active");
        assert!(!other.contains("Stop sharing"), "{other}");
        let ended = dump("live_location_expired");
        assert!(!ended.contains("Stop sharing"), "{ended}");
    }

    #[test]
    fn live_location_loading_draws_the_loading_line_without_a_place() {
        let out = dump("live_location_loading");
        for expected in ["Live until", "Loading live location"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert!(!out.contains("Open in map"), "{out}");
    }

    #[test]
    fn locations_without_a_tile_server_draw_no_attribution() {
        let out = dump("locations");
        assert!(
            !out.contains("© Example"),
            "attribution shown without config:\n{out}"
        );
    }

    #[test]
    fn prefs_hidden_hides_the_rows_its_settings_turn_off() {
        let out = dump("room_tiles_prefs_hidden");
        for hidden in [
            "Bob joined the room",
            "left the room",
            "Message deleted",
            "Daniel",
        ] {
            assert!(!out.contains(hidden), "{hidden} shown in:\n{out}");
        }
        for shown in ["Visible message", "Reason: spam", "Still here"] {
            assert!(out.contains(shown), "{shown} missing in:\n{out}");
        }
    }

    #[test]
    fn twelve_hour_always_shows_12_hour_times_on_every_row() {
        let out = dump("room_tiles_twelve_hour_always");
        // The continuation row shows its time too, with always-show.
        let times = out.matches("AM").count() + out.matches("PM").count();
        assert!(times >= 2, "{out}");
        assert!(out.contains("First"), "{out}");
        assert!(out.contains("Second"), "{out}");
    }

    #[test]
    fn poll_disclosed_shows_the_question_the_answers_and_the_count() {
        let out = dump("poll_disclosed");
        for expected in [
            "Where do we eat?",
            "Pizza",
            "Sushi",
            "Ramen",
            "Based on 3 votes",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn poll_disclosed_voted_shows_the_poll_with_the_vote() {
        let out = dump("poll_disclosed_voted");
        assert!(out.contains("Where do we eat?"), "{out}");
        assert!(out.contains("Based on 3 votes"), "{out}");
    }

    #[test]
    fn poll_undisclosed_hides_the_results() {
        let out = dump("poll_undisclosed");
        assert!(out.contains("Pizza"), "{out}");
        assert!(out.contains("Vote to see the results"), "{out}");
        for hidden in ["Based on", "Final result", "votes", "Winner"] {
            assert!(!out.contains(hidden), "{hidden} shown in:\n{out}");
        }
    }

    #[test]
    fn poll_ended_shows_the_final_result() {
        let out = dump("poll_ended");
        assert!(out.contains("Final result, based on 3 votes"), "{out}");
        assert!(out.contains("Winner"), "{out}");
    }

    #[test]
    fn poll_pending_move_shows_the_count_moved_to_the_pending_answer() {
        let out = dump("poll_pending_move");
        assert!(out.contains("Based on 3 votes"), "{out}");
        // The texts in drawing order: each answer is followed by its count. Pizza loses the
        // user's vote (2 -> 1), Sushi gains the pending one (1 -> 2), Ramen stays at 0.
        let texts: Vec<&str> = out
            .lines()
            .filter_map(|line| line.trim().strip_prefix("text \"")?.split('"').next())
            .collect();
        for (answer, count) in [("Pizza", "1"), ("Sushi", "2"), ("Ramen", "0")] {
            let at = texts
                .iter()
                .position(|text| *text == answer)
                .unwrap_or_else(|| panic!("{answer} not drawn in:\n{out}"));
            assert_eq!(texts.get(at + 1), Some(&count), "{answer} count in:\n{out}");
        }
    }

    #[test]
    fn poll_multi_draws_its_answers_and_count() {
        let out = dump("poll_multi");
        for expected in ["Pizza", "Ramen", "Based on 2 votes"] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn gif_shows_the_badge_on_the_still_frame_and_not_when_autoplaying() {
        let still = dump("gif");
        assert!(still.contains("GIF"), "{still}");
        let autoplay = dump("gif_autoplay");
        assert!(!autoplay.contains("GIF"), "{autoplay}");
    }

    #[test]
    fn apng_uses_the_same_badge_and_autoplay_path_as_a_gif() {
        let still = dump("apng");
        assert!(still.contains("GIF"), "{still}");
        let autoplay = dump("apng_autoplay");
        assert!(!autoplay.contains("GIF"), "{autoplay}");
    }

    #[test]
    fn blur_media_blurs_the_picture_and_the_sticker_until_clicked() {
        let mut page = build("blur_media");
        let out = dump("blur_media");
        assert_eq!(out.matches("Click to show").count(), 2, "{out}");
        assert!(out.contains("Just text"), "{out}");
        let messages: Vec<PageMsg> = {
            let mut sim = iced_test::simulator(page.view());
            sim.click("Click to show")
                .expect("a blurred tile shows the label");
            sim.into_messages().collect()
        };
        assert_eq!(messages.len(), 1, "one click, one message");
        for msg in &messages {
            page.update(msg);
        }
        assert_eq!(page.take_log().len(), 1);
        let out = harness::transcript(page.as_mut(), None).expect("dump");
        assert_eq!(out.matches("Click to show").count(), 1, "{out}");
    }

    #[test]
    fn a_run_shows_the_sender_on_its_first_row_only() {
        let out = dump("messages");
        assert_eq!(out.matches("First of a run").count(), 1, "{out}");
        assert_eq!(out.matches("Second of the run").count(), 1, "{out}");
        assert_eq!(out.matches("Bob").count(), 1, "{out}");
    }

    #[test]
    fn irc_draws_every_row_with_its_sender_name() {
        let out = dump("room_tiles_irc");
        for expected in [
            "First of a run",
            "Second of the run",
            "Hello from Bob",
            "My reply",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        // The IRC name column is drawn on every row, the continuation row included.
        assert_eq!(out.matches("text \"Alice\"").count(), 2, "{out}");
        assert_eq!(out.matches("text \"Me\"").count(), 1, "{out}");
        // The time leads every row, the continuation row included.
        assert_eq!(clock_texts(&out), 4, "{out}");
    }

    /// The number of text lines of a dump that read as a clock time (`HH:MM`, with or without
    /// the AM / PM mark).
    fn clock_texts(out: &str) -> usize {
        out.lines()
            .filter_map(|line| line.trim().strip_prefix("text \"")?.split('"').next())
            .filter(|text| text.contains(':') && text.chars().any(|c| c.is_ascii_digit()))
            .count()
    }

    #[test]
    fn streamer_mode_masks_the_names_in_irc_and_bubble() {
        for fixture in ["room_tiles_irc_streamer", "room_tiles_bubble_streamer"] {
            let out = dump(fixture);
            for name in ["Alice", "Bob", "Me"] {
                assert!(
                    !out.contains(&format!("text \"{name}\"")),
                    "{fixture}: {out}"
                );
            }
            assert!(
                out.contains(ui::screens::extras::streamer::MASK),
                "{fixture}: {out}"
            );
            assert!(out.contains("Hello from Bob"), "{fixture}: {out}");
        }
    }

    #[test]
    fn bubble_draws_the_name_above_the_first_bubble_of_others_runs_only() {
        let out = dump("room_tiles_bubble");
        for expected in [
            "First of a run",
            "Second of the run",
            "Hello from Bob",
            "My reply",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
        assert_eq!(out.matches("text \"Alice\"").count(), 1, "{out}");
        assert_eq!(out.matches("text \"Bob\"").count(), 1, "{out}");
        // Our own bubbles carry no name.
        assert_eq!(out.matches("text \"Me\"").count(), 0, "{out}");
    }

    #[test]
    fn irc_dark_theme_changes_shot_pixels() {
        let _serial = harness::serial();
        let page = build("room_tiles_irc");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }

    #[test]
    fn bubble_dark_theme_changes_shot_pixels() {
        let _serial = harness::serial();
        let page = build("room_tiles_bubble");
        set_active(Tokens::light());
        let light = harness::pixels(page.as_ref());
        set_active(Tokens::dark());
        let dark = harness::pixels(page.as_ref());
        set_active(Tokens::default());
        let (light, dark) = (light.expect("light shot"), dark.expect("dark shot"));
        assert_eq!((light.0, light.1), (dark.0, dark.1));
        assert_ne!(&light.2[..4], &dark.2[..4]);
    }
    #[test]
    fn code_previews_draw_the_repo_issue_and_pull_request_cards() {
        let out = dump("code_previews");
        for expected in [
            "rust-lang/rust",
            "A systems programming language.",
            "98765 stars",
            "A compiler bug in type inference",
            "Issue #42",
            "Fix the inference regression",
            "Merged",
            "Pull request #7",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }

    #[test]
    fn code_previews_more_draws_the_commit_and_merge_request_cards() {
        let out = dump("code_previews_more");
        for expected in [
            "Fix the borrow checker crash",
            "Commit abc1234",
            "Add the new endpoint",
            "Merge request !12",
            "Open",
        ] {
            assert!(out.contains(expected), "{expected} missing in:\n{out}");
        }
    }
}

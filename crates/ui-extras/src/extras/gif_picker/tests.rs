use core_api::{Area, ErrorKind, Event, ExtrasEvt};

use super::*;

fn gif(id: &str) -> Gif {
    gif_sized(id, 0, 0, None)
}

fn gif_sized(id: &str, width: u32, height: u32, size_bytes: Option<u64>) -> Gif {
    Gif {
        provider: GifProvider::Giphy,
        id: id.to_owned(),
        title: String::new(),
        preview: GifImage {
            url: format!("https://media.example/{id}.gif"),
            width,
            height,
            mime: "image/gif".to_owned(),
            size_bytes: None,
        },
        full: GifImage {
            url: format!("https://media.example/{id}/full.gif"),
            width,
            height,
            mime: "image/gif".to_owned(),
            size_bytes,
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

#[test]
fn search_button_sends_the_query_without_waiting_for_the_pause() {
    let mut state = open();
    let _ = state.update(Message::GifSearch("cat".to_owned()));
    assert!(queued(&mut state).is_empty());
    let _ = state.update(Message::GifSearchSubmit);
    match queued(&mut state).as_slice() {
        [
            ExtrasCmd::SearchGifs {
                provider, query, ..
            },
        ] => {
            assert_eq!(*provider, GifProvider::Giphy);
            assert_eq!(query, "cat");
        }
        other => panic!("expected one SearchGifs, got {other:?}"),
    }
}

#[test]
fn blank_search_submit_shows_the_favourites_and_sends_nothing() {
    let mut state = open();
    let _ = state.update(Message::GifSearch("   ".to_owned()));
    let _ = state.update(Message::GifSearchSubmit);
    assert!(state.gif.results.is_empty());
    assert!(queued(&mut state).is_empty());
}

#[test]
fn masonry_places_each_tile_in_the_shorter_column() {
    let mut state = open();
    let _ = state.update(Message::GifSearch("cat".to_owned()));
    state.gif_search_due(state.gif.generation);
    let search = search_request(&mut state);
    let gifs = [
        gif_sized("wide", 300, 100, Some(1_000)),
        gif_sized("square", 200, 200, None),
        gif_sized("tall", 100, 300, None),
        gif_sized("next", 300, 100, None),
    ];
    state.gif_results(search, &gifs);
    let columns = masonry_columns(&state.gif.results, 100.0, 8.0);
    let ids = |column: &[(&Tile, f32)]| -> Vec<String> {
        column.iter().map(|(tile, _)| tile.gif.id.clone()).collect()
    };
    assert_eq!(ids(&columns[0]), ["wide", "tall"]);
    assert_eq!(ids(&columns[1]), ["square", "next"]);
    assert_eq!(columns[0][0].1, 100.0 / 3.0);
    assert_eq!(columns[1][0].1, 100.0);
}

#[test]
fn hover_and_pick_mark_the_tile_and_the_close_clears_it() {
    let mut state = with_result("a");
    let serial = state.gif.results[0].serial;
    let _ = state.update(Message::GifHover(Some(serial)));
    assert_eq!(state.gif.hovered, Some(serial));
    assert!(state.gif.selected.is_none());
    let _ = state.update(Message::GifHover(None));
    assert!(state.gif.hovered.is_none());
    let _ = state.update(Message::PickGif(serial));
    assert_eq!(state.gif.selected, Some(serial));
    state.close_gif_picker();
    assert!(state.gif.selected.is_none());
    assert!(state.gif.hovered.is_none());
}

#[test]
fn a_full_gif_size_is_formatted_for_the_preview_badge() {
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(1023), "1023 B");
    assert_eq!(format_size(1024), "1 KB");
    assert_eq!(format_size(345_678), "338 KB");
    assert_eq!(format_size(1_258_291), "1.2 MB");
}

/// A state with the picker open on `provider`, with no key stored (a keyless provider or one
/// whose key is missing).
fn open_provider(provider: GifProvider) -> State {
    let mut state = State::default();
    state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
        request: None,
        provider,
        has_key: Vec::new(),
        favourites: Vec::new(),
    }));
    state.open_gif_picker(RoomId::from("!a:example.org"), None);
    let _ = queued(&mut state);
    state
}

#[test]
fn keyless_provider_searches_without_a_key() {
    for provider in [
        GifProvider::UrGif,
        GifProvider::Imgflip,
        GifProvider::Wikimedia,
    ] {
        let mut state = open_provider(provider);
        let _ = state.update(Message::GifSearch("cat".to_owned()));
        state.gif_search_due(state.gif.generation);
        match queued(&mut state).as_slice() {
            [
                ExtrasCmd::SearchGifs {
                    provider: sent,
                    query,
                    ..
                },
            ] => {
                assert_eq!(*sent, provider);
                assert_eq!(query, "cat");
            }
            other => panic!("expected one SearchGifs for {provider:?}, got {other:?}"),
        }
    }
}

#[test]
fn keyless_provider_never_opens_the_key_editor() {
    let mut state = open_provider(GifProvider::Imgflip);
    let _ = state.update(Message::OpenGifKeys(GifProvider::Imgflip));
    assert!(state.gif.key_editor.is_none());
    assert!(queued(&mut state).is_empty());
}

#[test]
fn a_missing_key_still_stops_a_keyed_provider_search() {
    let mut state = open_provider(GifProvider::Giphy);
    let _ = state.update(Message::GifSearch("cat".to_owned()));
    state.gif_search_due(state.gif.generation);
    assert!(queued(&mut state).is_empty());
    assert!(state.gif.results.is_empty());
}

#[test]
fn static_image_mime_reaches_the_composer_attachment() {
    let mut state = open_provider(GifProvider::Imgflip);
    let _ = state.update(Message::GifSearch("drake".to_owned()));
    state.gif_search_due(state.gif.generation);
    let search = search_request(&mut state);
    let mut meme = gif("181913649");
    meme.provider = GifProvider::Imgflip;
    meme.preview.mime = "image/jpeg".to_owned();
    meme.full.mime = "image/jpeg".to_owned();
    state.gif_results(search, &[meme]);
    let _ = queued(&mut state);
    let serial = state.gif.results[0].serial;
    let _ = state.update(Message::PickGif(serial));
    let request = download_request(&mut state);
    let bytes = Arc::new(vec![0xff, 0xd8, 0xff]);
    let (_, attachment) = state
        .gif_file(request, "181913649.jpg", "image/jpeg", &bytes)
        .expect("the answer is the one awaited");
    assert_eq!(
        attachment,
        Attachment::new("181913649.jpg", "image/jpeg", vec![0xff, 0xd8, 0xff])
    );
}

#[test]
fn imgflip_blank_query_requests_popular_templates_on_open() {
    let mut state = State::default();
    state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
        request: None,
        provider: GifProvider::Imgflip,
        has_key: Vec::new(),
        favourites: vec![gif("fav")],
    }));
    state.open_gif_picker(RoomId::from("!a:example.org"), None);
    let commands = queued(&mut state);
    let search = commands
        .iter()
        .find_map(|command| match command {
            ExtrasCmd::SearchGifs {
                request,
                provider,
                query,
            } => Some((*request, *provider, query.clone())),
            _ => None,
        })
        .expect("the popular templates are searched on open");
    assert_eq!(search.1, GifProvider::Imgflip);
    assert_eq!(search.2, "");

    let mut meme = gif("181913649");
    meme.provider = GifProvider::Imgflip;
    meme.full.mime = "image/jpeg".to_owned();
    meme.preview.mime = "image/jpeg".to_owned();
    state.gif_results(search.0, &[meme]);
    assert_eq!(state.gif.favourite_tiles.len(), 1);
    assert_eq!(state.gif.results.len(), 1);
    assert!(state.gif.shows_popular());
    assert_eq!(state.gif.shown().len(), 1);
}

#[test]
fn clearing_the_query_on_imgflip_fetches_popular_templates_again() {
    let mut state = open_provider(GifProvider::Imgflip);
    let _ = state.update(Message::GifSearch("drake".to_owned()));
    state.gif_search_due(state.gif.generation);
    let _ = search_request(&mut state);
    let _ = state.update(Message::GifSearch(String::new()));
    assert!(state.gif.results.is_empty());
    state.gif_search_due(state.gif.generation);
    match queued(&mut state).as_slice() {
        [
            ExtrasCmd::SearchGifs {
                provider, query, ..
            },
        ] => {
            assert_eq!(*provider, GifProvider::Imgflip);
            assert_eq!(query, "");
        }
        other => panic!("expected one blank SearchGifs, got {other:?}"),
    }
}

#[test]
fn switching_to_imgflip_with_a_blank_query_fetches_popular_templates() {
    let mut state = State::default();
    state.on_event(&Event::Extras(ExtrasEvt::GifSettings {
        request: None,
        provider: GifProvider::Giphy,
        has_key: vec![GifProvider::Giphy],
        favourites: Vec::new(),
    }));
    state.open_gif_picker(RoomId::from("!a:example.org"), None);
    let _ = queued(&mut state);
    let _ = state.update(Message::SelectGifProvider(GifProvider::Imgflip));
    let commands = queued(&mut state);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            ExtrasCmd::SearchGifs {
                provider: GifProvider::Imgflip,
                query,
                ..
            } if query.is_empty()
        )),
        "{commands:?}"
    );
}

#[test]
fn leaving_imgflip_on_a_blank_query_shows_favourites_only() {
    let mut state = open_provider(GifProvider::Imgflip);
    let _ = state.update(Message::GifSearch("drake".to_owned()));
    state.gif_search_due(state.gif.generation);
    let search = search_request(&mut state);
    state.gif_results(search, &[gif("meme")]);
    let _ = queued(&mut state);
    let _ = state.update(Message::GifSearch(String::new()));
    state.gif_search_due(state.gif.generation);
    let search = search_request(&mut state);
    state.gif_results(search, &[gif("popular")]);
    let _ = queued(&mut state);
    assert!(state.gif.shows_popular());
    let _ = state.update(Message::SelectGifProvider(GifProvider::UrGif));
    let _ = queued(&mut state);
    assert!(!state.gif.shows_popular());
    assert!(state.gif.results.is_empty());
}

use core_api::timeline::{FileInfo, ImageInfo, MessageContent, VideoInfo};

use super::*;

fn uris(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| format!("mxc://h/{name}")).collect()
}

fn pixel() -> Handle {
    Handle::from_rgba(1, 1, vec![0, 0, 0, 255])
}

#[test]
fn each_emoji_is_asked_once_while_it_is_kept() {
    let mut emoji = Emoji::default();
    assert_eq!(emoji.want(uris(&["a", "b", "a"])).len(), 2);
    assert!(emoji.want(uris(&["a", "b"])).is_empty());
}

#[test]
fn an_emoji_is_fetched_as_a_thumbnail_of_its_plain_mxc() {
    let mut emoji = Emoji::default();
    let commands = emoji.want(uris(&["a"]));
    let [
        Command::Media(MediaCmd::Fetch {
            source, thumbnail, ..
        }),
    ] = commands.as_slice()
    else {
        panic!("one fetch expected");
    };
    assert_eq!(source, &MediaRef::plain(MxcUri::from("mxc://h/a")));
    assert_eq!(*thumbnail, Some(EMOJI_THUMBNAIL));
}

#[test]
fn a_uri_that_is_not_mxc_is_not_asked() {
    let mut emoji = Emoji::default();
    assert!(emoji.want(vec!["https://h/a".to_owned()]).is_empty());
}

#[test]
fn the_cache_is_bounded_and_drops_the_oldest() {
    let mut emoji = Emoji::default();
    let names: Vec<String> = (0..MAX_EMOJI + 10)
        .map(|n| format!("mxc://h/{n}"))
        .collect();
    assert_eq!(emoji.want(names.clone()).len(), MAX_EMOJI + 10);
    assert_eq!(emoji.slots.len(), MAX_EMOJI);
    assert!(!emoji.slots.contains_key(&names[0]));
    assert!(emoji.slots.contains_key(&names[MAX_EMOJI + 9]));
    assert_eq!(emoji.order.len(), MAX_EMOJI);
}

#[test]
fn a_decoded_emoji_is_its_image_and_a_failed_one_is_not_asked_again() {
    let mut emoji = Emoji::default();
    emoji.want(uris(&["ok", "bad"]));
    emoji.loaded("mxc://h/ok", Some(pixel()));
    emoji.loaded("mxc://h/bad", None);
    assert!(emoji.image("mxc://h/ok").is_some());
    assert!(emoji.image("mxc://h/bad").is_none());
    assert!(emoji.want(uris(&["ok", "bad"])).is_empty());
}

#[test]
fn a_custom_emoji_is_named_by_its_pack_shortcode_while_it_is_not_loaded() {
    let mut emoji = Emoji::default();
    emoji.set_names(&[ImagePack {
        id: "user".to_owned(),
        name: "Zorbs".to_owned(),
        avatar: None,
        emoticons: vec![core_api::timeline::Emoticon {
            shortcode: "zorb".to_owned(),
            mxc: MxcUri::from("mxc://h/zorb"),
            body: None,
        }],
    }]);
    let named = emoji.custom("mxc://h/zorb");
    assert!(named.image.is_none());
    assert_eq!(named.name.as_deref(), Some(":zorb:"));
    assert!(emoji.custom("mxc://h/other").name.is_none());
    emoji.set_names(&[]);
    assert!(emoji.custom("mxc://h/zorb").name.is_none());
}

#[test]
fn a_failed_fetch_leaves_the_text_of_the_emoji() {
    let mut emoji = Emoji::default();
    let commands = emoji.want(uris(&["a"]));
    let [Command::Media(MediaCmd::Fetch { request, .. })] = commands.as_slice() else {
        panic!("one fetch expected");
    };
    emoji.on_error(request);
    assert!(emoji.image("mxc://h/a").is_none());
    assert!(emoji.want(uris(&["a"])).is_empty());
}

#[test]
fn the_owner_feeds_back_the_decoded_answer_through_update() {
    let mut emoji = Emoji::default();
    emoji.want(uris(&["a"]));
    let _ = emoji.update(EmojiMsg::Decoded("mxc://h/a".to_owned(), Some(pixel())));
    assert!(emoji.image("mxc://h/a").is_some());
}

#[test]
fn an_answer_for_an_evicted_emoji_is_dropped() {
    let mut emoji = Emoji::default();
    emoji.want(uris(&["a"]));
    emoji.slots.clear();
    emoji.order.clear();
    emoji.loaded("mxc://h/a", Some(pixel()));
    assert!(emoji.image("mxc://h/a").is_none());
}

/// An image message `id`, with a declared size and no thumbnail.
fn image_item(id: &str) -> TimelineItem {
    super::super::testing::item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "loop.gif".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://h/loop"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: None,
                width: Some(4),
                height: Some(4),
                blurhash: None,
                mimetype: None,
                is_animated: None,
            }),
        }),
    )
}

/// A GIF of three frames of 100 ms.
fn animated() -> Vec<u8> {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba, RgbaImage};
    let frames = (0u8..3).map(|shade| {
        let pixels = RgbaImage::from_pixel(2, 2, Rgba([shade * 40, 0, 255, 255]));
        Frame::from_parts(pixels, 0, 0, Delay::from_numer_denom_ms(100, 1))
    });
    let mut out = Vec::new();
    GifEncoder::new(&mut out)
        .encode_frames(frames)
        .expect("a GIF of generated frames");
    out
}

/// A media with two animated pictures, `first` and `second`, both decoded.
fn two_animations(first: &TimelineItem, second: &TimelineItem) -> Media {
    let mut media = Media::default();
    media.sync(&[first.clone(), second.clone()]);
    for item in [first, second] {
        let view = media.views.get_mut(&item.id).expect("a view per picture");
        view.load(&animated());
    }
    media
}

/// A media of the pictures `ids`, none decoded yet, with the bound at `budget`.
fn pictures(ids: &[&str], budget: usize) -> (Media, Vec<TimelineItem>) {
    let items: Vec<TimelineItem> = ids.iter().map(|id| image_item(id)).collect();
    let mut media = Media {
        max_offscreen: Some(budget),
        ..Media::default()
    };
    media.sync(&items);
    (media, items)
}

/// Decodes the picture `id` (48 bytes) as the answer of a fetch would.
fn decode_now(media: &mut Media, id: &TimelineItemId) {
    media.views.get_mut(id).expect("a view").load(&animated());
}

/// Three pictures `a`, `b`, `c` of 48 bytes under a bound of 60: `a` and `b` were on screen
/// in turn, then `c`, which pushed the off-screen pixels over the bound.
fn three_seen_in_turn() -> (Media, Vec<TimelineItemId>) {
    let (mut media, items) = pictures(&["a", "b", "c"], 60);
    let ids: Vec<TimelineItemId> = items.iter().map(|item| item.id.clone()).collect();
    for id in &ids {
        decode_now(&mut media, id);
        media.set_on_screen(HashSet::from([id.clone()]));
    }
    (media, ids)
}

#[test]
fn pictures_off_screen_over_the_bound_are_dropped_oldest_first() {
    let (media, ids) = three_seen_in_turn();
    let [a, b, c] = [&ids[0], &ids[1], &ids[2]];
    assert_eq!(
        media.views[a].decoded_bytes(),
        0,
        "seen longest ago: dropped"
    );
    assert_eq!(
        media.views[a].status(),
        crate::widgets::media::image::Status::Loading
    );
    assert_eq!(media.views[b].decoded_bytes(), 48, "the next one fits");
    assert_eq!(media.views[c].decoded_bytes(), 48, "on screen: kept");
}

#[test]
fn a_dropped_picture_is_fetched_again_when_it_comes_back() {
    let (mut media, ids) = three_seen_in_turn();
    assert!(media.reload().is_empty(), "nothing dropped is on screen");
    media.requests.clear();
    media.set_on_screen(HashSet::from([ids[0].clone()]));
    let commands = media.reload();
    let [
        Command::Media(MediaCmd::Fetch {
            request, thumbnail, ..
        }),
    ] = commands.as_slice()
    else {
        panic!("one fetch, got {commands:?}");
    };
    assert!(thumbnail.is_some(), "the same size as the first fetch");
    assert_eq!(media.requests.get(request), Some(&ids[0]));
    assert!(media.reload().is_empty(), "asked once");
}

#[test]
fn pictures_on_screen_are_kept_whatever_the_bound() {
    let (mut media, items) = pictures(&["a", "b"], 0);
    for item in &items {
        decode_now(&mut media, &item.id);
    }
    media.set_on_screen(HashSet::from([items[0].id.clone()]));
    assert_eq!(media.views[&items[0].id].decoded_bytes(), 48);
    assert_eq!(media.views[&items[1].id].decoded_bytes(), 0);
}

#[test]
fn a_blurred_picture_in_view_keeps_its_pixels() {
    let (mut media, items) = pictures(&["a", "b"], 0);
    for item in &items {
        decode_now(&mut media, &item.id);
    }
    media.set_blurred_in_view(HashSet::from([items[0].id.clone()]));
    media.set_on_screen(HashSet::new());
    assert_eq!(
        media.views[&items[0].id].decoded_bytes(),
        48,
        "in view: kept"
    );
    assert_eq!(
        media.views[&items[1].id].decoded_bytes(),
        0,
        "out of view: dropped"
    );
}

#[test]
fn a_picture_decoded_off_screen_over_the_bound_is_dropped_at_once() {
    let (mut media, items) = pictures(&["a"], 0);
    let id = items[0].id.clone();
    decode_now(&mut media, &id);
    assert_eq!(media.views[&id].decoded_bytes(), 48);
    media.evict_off_screen();
    assert_eq!(media.views[&id].decoded_bytes(), 0);
    assert!(
        media.evicted.contains(&id),
        "and asked again when it is back"
    );
}

#[test]
fn a_hovered_animation_plays_and_the_others_wait() {
    let (first, second) = (image_item("a"), image_item("b"));
    let mut media = two_animations(&first, &second);
    assert!(!media.wants_ticks());
    let _ = media.set_motion(Some(&first.id));
    assert!(media.views[&first.id].is_visible());
    assert!(!media.views[&second.id].is_visible());
    assert!(media.wants_ticks(), "a hovered GIF wants the frame clock");
    let _ = media.set_motion(None);
    assert!(!media.wants_ticks(), "leaving the row stops it");
}

#[test]
fn autoplay_plays_a_gif_on_screen_without_a_hover() {
    let (first, second) = (image_item("a"), image_item("b"));
    let mut media = two_animations(&first, &second);
    media.set_autoplay(false);
    media.set_on_screen(HashSet::from([first.id.clone()]));
    let _ = media.set_motion(None);
    assert!(!media.wants_ticks(), "autoplay is off: nothing moves");

    media.set_autoplay(true);
    let _ = media.set_motion(None);
    assert!(media.views[&first.id].is_visible(), "on screen: it plays");
    assert!(!media.views[&second.id].is_visible());
    assert!(media.wants_ticks());

    media.set_on_screen(HashSet::new());
    let _ = media.set_motion(None);
    assert!(!media.views[&first.id].is_visible(), "off screen: it waits");
    assert!(!media.wants_ticks());
}

#[test]
fn a_tick_advances_the_playing_frame() {
    let first = image_item("a");
    let mut media = two_animations(&first, &image_item("b"));
    let _ = media.set_motion(Some(&first.id));
    let step = Duration::from_millis(100);
    assert!(
        !media.tick(step),
        "the first tick after playing starts the clock"
    );
    assert!(media.tick(step));
    assert_eq!(media.views[&first.id].frame_index(), 1);
    let _ = media.set_motion(None);
    assert!(!media.tick(step), "a paused GIF does not move");
    assert_eq!(
        media.views[&first.id].frame_index(),
        0,
        "and shows its first frame"
    );
}

/// A video message `id`: its poster is `mxc://h/poster`, its full file `mxc://h/clip`.
fn video_item(id: &str) -> TimelineItem {
    super::super::testing::item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "clip.mp4".to_owned(),
            formatted_html: None,
            kind: MessageKind::Video(VideoInfo {
                file: FileInfo {
                    source: MediaRef {
                        uri: MxcUri::from("mxc://h/clip"),
                        source_json: "{}".to_owned(),
                    },
                    filename: None,
                    size: None,
                    mimetype: None,
                },
                thumbnail: Some(MediaRef {
                    uri: MxcUri::from("mxc://h/poster"),
                    source_json: "{}".to_owned(),
                }),
                width: Some(4),
                height: Some(4),
                blurhash: None,
                duration_ms: None,
            }),
        }),
    )
}

#[test]
fn inline_videos_wait_for_the_setting() {
    let video = video_item("v");
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&video));
    media.set_on_screen(HashSet::from([video.id.clone()]));
    assert!(media.sync_inline().is_empty(), "AUTOPLAY_VIDEO is off");
    assert!(!media.wants_ticks());
}

#[test]
fn an_on_screen_video_is_fetched_in_full_when_the_setting_is_on() {
    let (first, second, third) = (video_item("a"), video_item("b"), video_item("c"));
    let mut media = Media::default();
    media.sync(&[first.clone(), second.clone(), third.clone()]);
    media.set_autoplay_video(true);
    media.set_on_screen(HashSet::from([
        first.id.clone(),
        second.id.clone(),
        third.id.clone(),
    ]));
    let commands = media.sync_inline();
    if cfg!(feature = "video") {
        // At most two inline players, the first two in timeline order: two fetches of the
        // full file, not of the poster.
        assert_eq!(commands.len(), MAX_INLINE_VIDEOS);
        for command in &commands {
            let Command::Media(MediaCmd::Fetch {
                source, thumbnail, ..
            }) = command
            else {
                panic!("a fetch expected");
            };
            assert_eq!(source.uri, MxcUri::from("mxc://h/clip"));
            assert_eq!(*thumbnail, None);
        }
        assert!(
            media.sync_inline().is_empty(),
            "a video in flight is not asked again"
        );
    } else {
        assert!(commands.is_empty(), "no player without the video feature");
    }
}

#[test]
fn leaving_the_screen_stops_an_inline_video() {
    let video = video_item("v");
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&video));
    media.set_autoplay_video(true);
    media.set_on_screen(HashSet::from([video.id.clone()]));
    media
        .inline
        .insert(video.id.clone(), Inline::Fetching(RequestId::next()));
    media.set_on_screen(HashSet::new());
    assert!(media.sync_inline().is_empty());
    assert!(media.inline.is_empty(), "off screen: it stops");
}

#[test]
fn stopping_the_inline_videos_empties_them() {
    let video = video_item("v");
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&video));
    media
        .inline
        .insert(video.id.clone(), Inline::Fetching(RequestId::next()));
    media.stop_inline();
    assert!(media.inline.is_empty(), "the room closed: nothing plays");
}

/// A GIF image message `id`: its thumbnail is `mxc://h/thumb`, its full file `mxc://h/loop`.
fn gif_item(id: &str) -> TimelineItem {
    super::super::testing::item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: "loop.gif".to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://h/loop"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: Some(MediaRef {
                    uri: MxcUri::from("mxc://h/thumb"),
                    source_json: "{}".to_owned(),
                }),
                width: Some(4),
                height: Some(4),
                blurhash: None,
                mimetype: Some("image/gif".to_owned()),
                is_animated: None,
            }),
        }),
    )
}

#[test]
fn a_gif_asks_for_its_full_file_only_when_it_should_play() {
    let gif = gif_item("g");
    let mut media = Media::default();
    let commands = media.sync(std::slice::from_ref(&gif));
    let [
        Command::Media(MediaCmd::Fetch {
            source, thumbnail, ..
        }),
    ] = commands.as_slice()
    else {
        panic!("the still fetch expected");
    };
    assert_eq!(source.uri, MxcUri::from("mxc://h/thumb"));
    assert_eq!(*thumbnail, None, "a sender thumbnail is already small");

    assert!(
        media.set_motion(None).is_empty(),
        "not hovered, autoplay off"
    );
    let commands = media.set_motion(Some(&gif.id));
    let [
        Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail,
        }),
    ] = commands.as_slice()
    else {
        panic!("one full fetch expected, got {commands:?}");
    };
    assert_eq!(source.uri, MxcUri::from("mxc://h/loop"));
    assert_eq!(*thumbnail, None, "the full file, not a thumbnail");
    assert!(media.set_motion(Some(&gif.id)).is_empty(), "asked once");
    assert_eq!(media.gif_requests.get(request), Some(&gif.id));
}

/// An image message `id` with `mime`, body `name` and the full file `mxc://h/loop`.
fn image_item_of_mime(id: &str, name: &str, mime: Option<&str>) -> TimelineItem {
    super::super::testing::item_with_id(
        id,
        "@alice:x",
        Some("Alice"),
        TimelineContent::Message(MessageContent {
            mentions_room: false,
            body: name.to_owned(),
            formatted_html: None,
            kind: MessageKind::Image(ImageInfo {
                source: MediaRef {
                    uri: MxcUri::from("mxc://h/loop"),
                    source_json: "{}".to_owned(),
                },
                thumbnail: Some(MediaRef {
                    uri: MxcUri::from("mxc://h/thumb"),
                    source_json: "{}".to_owned(),
                }),
                width: Some(4),
                height: Some(4),
                blurhash: None,
                mimetype: mime.map(str::to_owned),
                is_animated: None,
            }),
        }),
    )
}

#[test]
fn animated_webp_and_apng_ask_for_their_full_file_like_a_gif() {
    for (id, name, mime) in [
        ("w", "loop.webp", Some("image/webp")),
        ("a", "loop.apng", Some("image/apng")),
        ("p", "loop.png", Some("image/png")),
        ("n", "loop.webp", None),
    ] {
        let item = image_item_of_mime(id, name, mime);
        let mut media = Media::default();
        media.sync(std::slice::from_ref(&item));
        assert!(
            media.set_motion(None).is_empty(),
            "{id}: not hovered, autoplay off"
        );
        let commands = media.set_motion(Some(&item.id));
        let [
            Command::Media(MediaCmd::Fetch {
                source, thumbnail, ..
            }),
        ] = commands.as_slice()
        else {
            panic!("{id}: one full fetch expected, got {commands:?}");
        };
        assert_eq!(source.uri, MxcUri::from("mxc://h/loop"));
        assert_eq!(*thumbnail, None, "{id}: the full file, not a thumbnail");
    }
}

#[test]
fn only_a_sender_who_says_still_takes_the_badge_away() {
    for mime in ["image/png", "image/webp", "image/gif"] {
        for (flag, animated) in [(Some(false), false), (Some(true), true), (None, true)] {
            let mut item = image_item_of_mime("p", "picture", Some(mime));
            if let TimelineItemKind::Event(event) = &mut item.kind
                && let TimelineContent::Message(message) = &mut event.content
                && let MessageKind::Image(info) = &mut message.kind
            {
                info.is_animated = flag;
            }
            let mut media = Media::default();
            media.sync(std::slice::from_ref(&item));
            assert_eq!(
                media.shows_gif_badge(&item.id, None),
                animated,
                "{mime} {flag:?}"
            );
            let full = media.set_motion(Some(&item.id));
            assert_eq!(full.len(), usize::from(animated), "{mime} {flag:?}");
        }
    }
}

#[test]
fn a_still_png_loses_the_badge_once_its_full_file_is_decoded() {
    let item = image_item_of_mime("p", "still.png", Some("image/png"));
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&item));
    assert!(
        media.shows_gif_badge(&item.id, None),
        "like Element, a png may be animated before the check"
    );
    let full = match media.set_motion(Some(&item.id)).as_slice() {
        [Command::Media(MediaCmd::Fetch { request, .. })] => *request,
        other => panic!("one full fetch expected, got {other:?}"),
    };
    let still = {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 255]));
        let mut out = Vec::new();
        image
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .expect("a PNG of generated pixels");
        out
    };
    let _ = media.on_evt(&MediaEvt::FetchedBytes {
        request: full,
        bytes: still.clone(),
    });
    assert!(media.gif_is_loaded(&item.id));
    // The decode runs in the task the answer returned; decode it here to read its status.
    media
        .views
        .get_mut(&item.id)
        .expect("a view per picture")
        .load(&still);
    assert_eq!(
        media.view(&item.id).map(|view| view.status()),
        Some(ImageStatus::Still)
    );
    assert!(
        !media.shows_gif_badge(&item.id, None),
        "a still png has no badge"
    );
}

#[test]
fn a_gif_badge_shows_on_the_still_frame_and_hides_while_hovered() {
    let gif = gif_item("g");
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&gif));
    assert!(media.shows_gif_badge(&gif.id, None));
    assert!(!media.shows_gif_badge(&gif.id, Some(&gif.id)));
    media.set_autoplay(true);
    assert!(!media.shows_gif_badge(&gif.id, None), "autoplay: no badge");
}

#[test]
fn autoplay_fetches_the_full_file_of_an_on_screen_gif() {
    let gif = gif_item("g");
    let mut media = Media::default();
    media.sync(std::slice::from_ref(&gif));
    media.set_autoplay(true);
    media.set_on_screen(HashSet::from([gif.id.clone()]));
    let commands = media.set_motion(None);
    let [
        Command::Media(MediaCmd::Fetch {
            source, thumbnail, ..
        }),
    ] = commands.as_slice()
    else {
        panic!("one full fetch expected, got {commands:?}");
    };
    assert_eq!(source.uri, MxcUri::from("mxc://h/loop"));
    assert_eq!(*thumbnail, None);
}

#[test]
fn a_gif_full_file_keeps_the_still_answer_from_overwriting_it() {
    let gif = gif_item("g");
    let mut media = Media::default();
    let commands = media.sync(std::slice::from_ref(&gif));
    let [Command::Media(MediaCmd::Fetch { request: still, .. })] = commands.as_slice() else {
        panic!("the still fetch expected");
    };
    let full = match media.set_motion(Some(&gif.id)).as_slice() {
        [Command::Media(MediaCmd::Fetch { request, .. })] => *request,
        other => panic!("one full fetch expected, got {other:?}"),
    };
    let _ = media.on_evt(&MediaEvt::FetchedBytes {
        request: full,
        bytes: animated(),
    });
    assert!(media.gif_is_loaded(&gif.id));
    assert_eq!(
        media
            .sources
            .get(&gif.id)
            .map(|(source, resize)| (source.uri.clone(), *resize)),
        Some((MxcUri::from("mxc://h/loop"), false)),
        "a reload fetches the full file again"
    );
    // The still answer arriving after the full one is ignored.
    let _ = media.on_evt(&MediaEvt::FetchedBytes {
        request: *still,
        bytes: vec![0; 8],
    });
    assert!(media.gif_is_loaded(&gif.id));
}

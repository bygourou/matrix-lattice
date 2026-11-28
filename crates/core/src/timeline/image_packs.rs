//! Custom emoji packs (MSC2545, F61a): the packs the user can use, read from the account data
//! and from the room state. The pack reading is pure; the sources are read as they are stored.

use std::collections::BTreeMap;

use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::{GlobalAccountDataEventType, StateEventType};
use matrix_sdk::{Client, Room};
use serde_json::Value;

use crate::api::timeline::{Emoticon, ImagePack, TimelineEvt};
use crate::api::{Area, Event, MxcUri, RequestId, RoomId};
use crate::ctx::CoreCtx;

use super::TimelineError;

/// The account's personal emoji pack (the `user` pack).
const USER_EMOTES: &str = "im.ponies.user_emotes";
/// The account's `m.image_pack` pack, the global pack of MSC2545.
const ACCOUNT_IMAGE_PACK: &str = "m.image_pack";
/// The rooms whose packs the account lists as its own.
const EMOTE_ROOMS: &str = "im.ponies.emote_rooms";
/// The room state types holding a room pack, in the order they are tried per state key.
const ROOM_PACK_TYPES: [&str; 2] = ["im.ponies.room_emotes", "m.room.image_pack"];

/// The pack in `content`, the content of an image pack event, under the id `id`. `None` when
/// it has no emoticon. The pack is named by its `display_name`, else `fallback_name`, else
/// `id`. Images with a `usage` that lacks `emoticon` are stickers and are left out; the
/// `emoticons` key of older packs is read when `images` is absent.
pub(super) fn pack_from(
    id: &str,
    content: &Value,
    fallback_name: Option<&str>,
) -> Option<ImagePack> {
    let meta = content.get("pack");
    let name = meta
        .and_then(|meta| meta.get("display_name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .or(fallback_name)
        .unwrap_or(id)
        .to_owned();
    let avatar = meta
        .and_then(|meta| meta.get("avatar_url"))
        .and_then(Value::as_str)
        .and_then(mxc);
    let images = content
        .get("images")
        .or_else(|| content.get("emoticons"))
        .and_then(Value::as_object)?;
    let mut emoticons: Vec<Emoticon> = images
        .iter()
        .filter_map(|(shortcode, image)| emoticon(shortcode, image))
        .collect();
    if emoticons.is_empty() {
        return None;
    }
    emoticons.sort_by(|a, b| a.shortcode.cmp(&b.shortcode));
    Some(ImagePack {
        id: id.to_owned(),
        name,
        avatar,
        emoticons,
    })
}

/// One image of a pack, or `None` when it cannot be used as an emoticon: a shortcode that
/// cannot be written as `:shortcode:`, a sticker-only usage, or no `mxc://` image.
fn emoticon(shortcode: &str, image: &Value) -> Option<Emoticon> {
    if shortcode.is_empty() || shortcode.chars().any(|c| c == ':' || c.is_whitespace()) {
        return None;
    }
    if let Some(usage) = image.get("usage").and_then(Value::as_array)
        && !usage.iter().any(|usage| usage.as_str() == Some("emoticon"))
    {
        return None;
    }
    let mxc = image.get("url").and_then(Value::as_str).and_then(mxc)?;
    let body = image.get("body").and_then(Value::as_str).map(str::to_owned);
    Some(Emoticon {
        shortcode: shortcode.to_owned(),
        mxc,
        body,
    })
}

/// The URI when `url` is an `mxc://` URI with a server and a media id.
fn mxc(url: &str) -> Option<MxcUri> {
    url.strip_prefix("mxc://")
        .is_some_and(|rest| !rest.is_empty())
        .then(|| MxcUri::from(url))
}

/// The packs with their ids unique: the first of each id stays, the order is kept.
pub(super) fn merge(packs: Vec<ImagePack>) -> Vec<ImagePack> {
    let mut seen = Vec::<String>::new();
    packs
        .into_iter()
        .filter(|pack| {
            if seen.contains(&pack.id) {
                return false;
            }
            seen.push(pack.id.clone());
            true
        })
        .collect()
}

/// Answers `TimelineCmd::GetImagePacks`: the account's packs, then the packs of `room`, then
/// the packs of the rooms the account lists. A source that cannot be read is left out.
pub(super) async fn get(request: RequestId, room: Option<RoomId>, ctx: &CoreCtx) {
    let Some(client) = ctx.client() else {
        ctx.error(
            Area::Timeline,
            Some(request),
            TimelineError::NotLoggedIn.kind(),
        );
        return;
    };
    let mut packs = Vec::new();
    for (event_type, id) in [
        (USER_EMOTES, "user"),
        (ACCOUNT_IMAGE_PACK, "user/m.image_pack"),
    ] {
        if let Some(content) = account_content(&client, event_type).await {
            packs.extend(pack_from(id, &content, None));
        }
    }
    if let Some(room) = &room {
        packs.extend(room_packs_of(&client, room.as_str()).await);
    }
    let listed = account_content(&client, EMOTE_ROOMS).await;
    for listed_room in listed.as_ref().map(listed_rooms).unwrap_or_default() {
        packs.extend(room_packs_of(&client, &listed_room).await);
    }
    ctx.emit(Event::Timeline(TimelineEvt::ImagePacks {
        request,
        room,
        packs: merge(packs),
    }));
}

/// The content of the account data of `event_type`, or `None` when it is absent or unreadable.
async fn account_content(client: &Client, event_type: &str) -> Option<Value> {
    let raw = match client
        .account()
        .account_data_raw(GlobalAccountDataEventType::from(event_type.to_owned()))
        .await
    {
        Ok(Some(raw)) => raw,
        Ok(None) => return None,
        Err(err) => {
            tracing::warn!(error = %err, event_type, "reading the account data failed");
            return None;
        }
    };
    match serde_json::from_str(raw.json().get()) {
        Ok(content) => Some(content),
        Err(err) => {
            tracing::warn!(error = %err, event_type, "account data does not parse");
            None
        }
    }
}

/// The room ids that `im.ponies.emote_rooms` content lists.
fn listed_rooms(content: &Value) -> Vec<String> {
    content
        .get("rooms")
        .and_then(Value::as_object)
        .map(|rooms| rooms.keys().cloned().collect())
        .unwrap_or_default()
}

/// The packs of the room `room_id`. A room the client does not know gives none.
async fn room_packs_of(client: &Client, room_id: &str) -> Vec<ImagePack> {
    let Ok(id) = OwnedRoomId::try_from(room_id) else {
        tracing::warn!("a room id of the image packs does not parse");
        return Vec::new();
    };
    match client.get_room(&id) {
        Some(room) => read_room_packs(&room).await,
        None => {
            tracing::debug!("a room with image packs is not known to the client");
            Vec::new()
        }
    }
}

/// The packs of `room`, one per state key. For a state key, the first of the two state types
/// that yields a pack wins. The packs are named by the room's name.
async fn read_room_packs(room: &Room) -> Vec<ImagePack> {
    let name = room
        .cached_display_name()
        .map(|name| crate::rooms::name::name_text(&name));
    let room_id = room.room_id().to_string();
    let mut by_key: BTreeMap<String, ImagePack> = BTreeMap::new();
    for event_type in ROOM_PACK_TYPES {
        let raws = match room
            .get_state_events(StateEventType::from(event_type))
            .await
        {
            Ok(raws) => raws,
            Err(err) => {
                tracing::warn!(error = %err, event_type, "reading the room packs failed");
                continue;
            }
        };
        for raw in raws {
            // The serialized form is the event JSON: its state key and its content.
            let Ok(event) = serde_json::to_value(&raw) else {
                continue;
            };
            let (Some(state_key), Some(content)) = (
                event.get("state_key").and_then(Value::as_str),
                event.get("content"),
            ) else {
                continue;
            };
            if by_key.contains_key(state_key) {
                continue;
            }
            let id = format!("{room_id}/{state_key}");
            if let Some(pack) = pack_from(&id, content, name.as_deref()) {
                by_key.insert(state_key.to_owned(), pack);
            }
        }
    }
    by_key.into_values().collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_util::{self, await_event};

    const TIMEOUT: Duration = Duration::from_secs(5);
    const ROOM: &str = "!room:localhost";

    /// A pack with no emoticons, to order and dedupe packs.
    fn pack(id: &str) -> ImagePack {
        ImagePack {
            id: id.to_owned(),
            name: id.to_owned(),
            avatar: None,
            emoticons: Vec::new(),
        }
    }

    #[test]
    fn pack_from_reads_images_and_meta() {
        let content = json!({
            "pack": { "display_name": "Cats", "avatar_url": "mxc://localhost/av" },
            "images": {
                "sad": { "url": "mxc://localhost/s" },
                "happy": { "url": "mxc://localhost/h", "body": "happy cat" },
            },
        });

        let got = pack_from("user", &content, None).unwrap();

        assert_eq!(got.id, "user");
        assert_eq!(got.name, "Cats");
        assert_eq!(got.avatar, Some(MxcUri::from("mxc://localhost/av")));
        assert_eq!(
            got.emoticons,
            vec![
                Emoticon {
                    shortcode: "happy".to_owned(),
                    mxc: MxcUri::from("mxc://localhost/h"),
                    body: Some("happy cat".to_owned()),
                },
                Emoticon {
                    shortcode: "sad".to_owned(),
                    mxc: MxcUri::from("mxc://localhost/s"),
                    body: None,
                },
            ]
        );
    }

    #[test]
    fn pack_from_reads_legacy_emoticons_key() {
        let content = json!({ "emoticons": { "wave": { "url": "mxc://localhost/w" } } });

        let got = pack_from("!room:localhost/main", &content, Some("Lobby")).unwrap();

        assert_eq!(got.name, "Lobby");
        assert_eq!(got.emoticons.len(), 1);
        assert_eq!(got.emoticons[0].shortcode, "wave");
    }

    #[test]
    fn pack_from_filters_sticker_only_usage() {
        let content = json!({
            "images": {
                "a": { "url": "mxc://localhost/a", "usage": ["sticker"] },
                "b": { "url": "mxc://localhost/b", "usage": ["emoticon"] },
                "c": { "url": "mxc://localhost/c" },
            },
        });
        let only_stickers = json!({
            "images": { "a": { "url": "mxc://localhost/a", "usage": ["sticker"] } },
        });

        let got = pack_from("user", &content, None).unwrap();

        let shortcodes: Vec<&str> = got.emoticons.iter().map(|e| e.shortcode.as_str()).collect();
        assert_eq!(shortcodes, ["b", "c"]);
        assert_eq!(pack_from("user", &only_stickers, None), None);
    }

    #[test]
    fn pack_from_skips_bad_shortcode_and_non_mxc() {
        let content = json!({
            "images": {
                "": { "url": "mxc://localhost/e" },
                "a:b": { "url": "mxc://localhost/x" },
                "sp ace": { "url": "mxc://localhost/y" },
                "web": { "url": "https://localhost/w" },
                "nourl": {},
                "ok": { "url": "mxc://localhost/ok" },
            },
        });

        let got = pack_from("user", &content, None).unwrap();

        let shortcodes: Vec<&str> = got.emoticons.iter().map(|e| e.shortcode.as_str()).collect();
        assert_eq!(shortcodes, ["ok"]);
    }

    #[test]
    fn packs_ordered_user_room_global_and_deduped() {
        let packs = vec![
            pack("user"),
            pack("!room:localhost/main"),
            pack("!global:localhost/main"),
            pack("user"),
        ];

        let ids: Vec<String> = merge(packs).into_iter().map(|pack| pack.id).collect();

        assert_eq!(
            ids,
            ["user", "!room:localhost/main", "!global:localhost/main"]
        );
    }

    /// A client synced with `ROOM` holding `state` as its room state and `account` as the
    /// global account data.
    async fn harness(
        state: Vec<Value>,
        account: Vec<Value>,
    ) -> (
        MatrixMockServer,
        CoreCtx,
        broadcast::Receiver<Event>,
        tempfile::TempDir,
    ) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/_matrix/client/v3/sync$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": state },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" },
                        }
                    }
                },
                "account_data": { "events": account },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        (server, ctx, rx, dir)
    }

    #[tokio::test]
    async fn get_image_packs_reads_room_state() {
        let (_server, ctx, mut rx, _dir) = harness(
            vec![json!({
                "type": "im.ponies.room_emotes",
                "state_key": "main",
                "event_id": "$pack:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": 1_700_000_000_000u64,
                "content": {
                    "pack": { "display_name": "Room cats" },
                    "images": { "cat": { "url": "mxc://localhost/cat" } },
                },
            })],
            vec![
                json!({
                    "type": "im.ponies.user_emotes",
                    "content": { "images": { "me": { "url": "mxc://localhost/me" } } },
                }),
                json!({
                    "type": "im.ponies.emote_rooms",
                    "content": { "rooms": { ROOM: { "*": {} } } },
                }),
            ],
        )
        .await;
        let request = RequestId::next();

        get(request, Some(RoomId::from(ROOM)), &ctx).await;

        let got = await_event(&mut rx, TIMEOUT, move |evt| match evt {
            Event::Timeline(TimelineEvt::ImagePacks { request: got, .. }) => *got == request,
            _ => false,
        })
        .await;
        let Some(Event::Timeline(TimelineEvt::ImagePacks { packs, room, .. })) = got else {
            panic!("no image packs answer: {got:?}");
        };
        assert_eq!(room, Some(RoomId::from(ROOM)));
        let ids: Vec<&str> = packs.iter().map(|pack| pack.id.as_str()).collect();
        assert_eq!(ids, ["user", "!room:localhost/main"]);
        assert_eq!(packs[1].name, "Room cats");
        assert_eq!(packs[1].emoticons[0].shortcode, "cat");
    }
}

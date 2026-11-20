//! Map pictures of the location messages (M5b): the tile of each place, fetched from the tile server
//! of `config.json`. Without a configured server there is no picture and no request. The tile URL
//! is never logged: it can hold a key, and it names the place.

use std::collections::{HashMap, HashSet, VecDeque};

use iced::Task;
use iced::widget::image::Handle;
use lattice_core::api::timeline::{MessageKind, TimelineContent, TimelineItem, TimelineItemKind};
use lattice_core::api::{Command, MediaCmd, MediaEvt, RequestId};

use super::location::{MAP_TILE_ZOOM, MapPicture, Tile, parse_geo_uri, tile_of, tile_url};
use crate::host::MapTiles;
use crate::widgets::media::image::decode_first_frame;

/// Most map tiles kept at once. A tile that no location of the timeline is on, and that is not
/// loading, is dropped to make room, and asked again if a location on it is shown again. When every
/// tile is in use, the cache grows past this bound until a later sync frees some.
const MAX_TILES: usize = 64;

/// A tile, by its column and row at [`MAP_TILE_ZOOM`].
type Key = (u32, u32);

/// The answers of the map cache that the owner feeds back to [`Maps::update`].
#[derive(Debug, Clone)]
pub enum MapMsg {
    /// The tile was decoded (`None` when it did not decode), by its key.
    Decoded(Key, Option<Handle>),
}

/// The map tiles of the screen: each one is asked from the core once while it is kept.
#[derive(Default)]
pub struct Maps {
    /// The tile server, `None` when `config.json` has none.
    config: Option<MapTiles>,
    slots: HashMap<Key, Slot>,
    /// The keys in the order they were asked: the oldest goes first when the cache is full.
    order: VecDeque<Key>,
    /// The key each fetch in flight is for.
    requests: HashMap<RequestId, Key>,
}

/// The state of one tile.
enum Slot {
    /// Asked from the core, not answered yet.
    Loading,
    /// Decoded: drawn as the picture of the place.
    Ready(Handle),
    /// The fetch or the decode failed: the place is drawn without its picture, and not asked again.
    Failed,
}

// The slots hold decoded pictures: only their count is printed.
impl std::fmt::Debug for Maps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Maps")
            .field("configured", &self.config.is_some())
            .field("slots", &self.slots.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

impl Maps {
    /// Sets the tile server from `config.json`: `None` turns the map pictures off.
    pub fn set_config(&mut self, config: Option<MapTiles>) {
        self.config = config;
    }

    /// Asks the core for the tiles of the places `geo_uris` that are not in the cache yet: one fetch
    /// per tile. The tiles not in use by these places are dropped to make room, the loaded and
    /// failed ones first. A URI that is not a place is skipped. Nothing is asked without a tile
    /// server.
    pub fn sync<'a>(&mut self, geo_uris: impl IntoIterator<Item = &'a str>) -> Vec<Command> {
        let Some(template) = self
            .config
            .as_ref()
            .map(|config| config.url_template.clone())
        else {
            return Vec::new();
        };
        let tiles: Vec<Tile> = geo_uris
            .into_iter()
            .filter_map(parse_geo_uri)
            .map(|place| tile_of(place, MAP_TILE_ZOOM))
            .collect();
        let in_use: HashSet<Key> = tiles.iter().map(|tile| (tile.x, tile.y)).collect();
        self.trim_to(&in_use, MAX_TILES);
        let mut commands = Vec::new();
        for tile in &tiles {
            let key = (tile.x, tile.y);
            if self.slots.contains_key(&key) {
                continue;
            }
            self.trim_to(&in_use, MAX_TILES - 1);
            let request = RequestId::next();
            commands.push(Command::Media(MediaCmd::MapTile {
                request,
                url: tile_url(&template, MAP_TILE_ZOOM, tile),
            }));
            self.requests.insert(request, key);
            self.slots.insert(key, Slot::Loading);
            self.order.push_back(key);
        }
        commands
    }

    /// Forgets the places of the previous room. The tiles still loading are dropped with their
    /// fetches: their late answers are ignored, and the next sync asks them again. The loaded and
    /// failed tiles and the tile server are kept.
    pub fn clear_room(&mut self) {
        self.slots.retain(|_, slot| !matches!(slot, Slot::Loading));
        let slots = &self.slots;
        self.order.retain(|key| slots.contains_key(key));
        self.requests.retain(|_, key| slots.contains_key(key));
    }

    /// Applies a media event: the bytes of a tile are decoded, a failed tile is not drawn. The
    /// answer of an unknown request is ignored. The owner feeds the returned task's messages to
    /// [`Maps::update`].
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<MapMsg> {
        let MediaEvt::MapTile { request, result } = event else {
            return Task::none();
        };
        let Some(key) = self.requests.remove(request) else {
            return Task::none();
        };
        match result {
            Ok(bytes) => {
                let bytes = bytes.clone();
                Task::perform(decode_in_background(bytes), move |tile| {
                    MapMsg::Decoded(key, tile)
                })
            }
            Err(_) => {
                self.fail(&key);
                Task::none()
            }
        }
    }

    /// A fetch failed: its tile is not drawn, and not asked again.
    pub fn on_error(&mut self, request: &RequestId) {
        if let Some(key) = self.requests.remove(request) {
            self.fail(&key);
        }
    }

    /// Applies the answer of a decode. A tile that is no longer loading (dropped, or already
    /// answered) is left as it is.
    pub fn update(&mut self, msg: MapMsg) {
        match msg {
            MapMsg::Decoded(key, tile) => {
                if let Some(slot) = self.slots.get_mut(&key)
                    && matches!(slot, Slot::Loading)
                {
                    *slot = tile.map_or(Slot::Failed, Slot::Ready);
                }
            }
        }
    }

    /// The map picture of the place `geo_uri`, while it is loading or once it is decoded. `None`
    /// when there is no tile server, the URI is not a place, or the tile failed: the location is
    /// then drawn without a picture.
    pub fn picture(&self, geo_uri: &str) -> Option<MapPicture> {
        let config = self.config.as_ref()?;
        let tile = tile_of(parse_geo_uri(geo_uri)?, MAP_TILE_ZOOM);
        let attribution = config.attribution.clone();
        match self.slots.get(&(tile.x, tile.y))? {
            Slot::Loading => Some(MapPicture::Loading { attribution }),
            Slot::Ready(handle) => Some(MapPicture::Ready {
                tile: handle.clone(),
                attribution,
            }),
            Slot::Failed => None,
        }
    }

    /// Marks the tile `key` as failed, when it is still waiting.
    fn fail(&mut self, key: &Key) {
        if let Some(slot) = self.slots.get_mut(key)
            && matches!(slot, Slot::Loading)
        {
            *slot = Slot::Failed;
        }
    }

    /// Drops tiles until at most `cap` are kept, or until none is left that may go.
    fn trim_to(&mut self, in_use: &HashSet<Key>, cap: usize) {
        while self.slots.len() > cap && self.evict_one(in_use) {}
    }

    /// Drops the oldest tile that is not in `in_use` and not loading, with the fetch it was waiting
    /// for (there is none for a tile that is not loading). `false` when no tile may go.
    fn evict_one(&mut self, in_use: &HashSet<Key>) -> bool {
        let Some(position) = self.order.iter().position(|key| {
            !in_use.contains(key) && !matches!(self.slots.get(key), Some(Slot::Loading))
        }) else {
            return false;
        };
        let Some(key) = self.order.remove(position) else {
            return false;
        };
        self.slots.remove(&key);
        self.requests.retain(|_, requested| *requested != key);
        true
    }
}

/// The geo URI of a location message, or of the latest position of a live location, when the item
/// is one and has a position.
pub fn location_uri(item: &TimelineItem) -> Option<&str> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(message) => match &message.kind {
            MessageKind::Location { geo_uri, .. } => Some(geo_uri.as_str()),
            MessageKind::LiveLocation(info) => info.latest_geo_uri.as_deref(),
            _ => None,
        },
        _ => None,
    }
}

/// The first frame of a map tile, decoded on the blocking pool. `None` when it does not decode.
async fn decode_in_background(bytes: Vec<u8>) -> Option<Handle> {
    tokio::task::spawn_blocking(move || decode_first_frame(&bytes))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_core::api::media::MapTileError;

    const PARIS: &str = "geo:48.8566,2.3522";
    const PARIS_NEXT_DOOR: &str = "geo:48.8566,2.3523";
    const SYDNEY: &str = "geo:-33.5,151.25";

    fn config() -> Option<MapTiles> {
        Some(MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example".to_owned(),
        })
    }

    fn fetches(commands: &[Command]) -> Vec<(RequestId, String)> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Media(MediaCmd::MapTile { request, url }) => Some((*request, url.clone())),
                _ => None,
            })
            .collect()
    }

    fn key_of(uri: &str) -> Key {
        let tile = tile_of(parse_geo_uri(uri).expect("a place"), MAP_TILE_ZOOM);
        (tile.x, tile.y)
    }

    /// A tile of one pixel, as a decode gives it.
    fn handle() -> Option<Handle> {
        Some(Handle::from_rgba(1, 1, vec![0, 0, 0, 255]))
    }

    /// A small PNG, as the core answers a tile with.
    fn png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("a png");
        bytes.into_inner()
    }

    /// `count` places a degree apart: each one is on a tile of its own.
    fn places(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("geo:10.0,{i}")).collect()
    }

    #[test]
    fn requests_one_tile_per_place() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let commands = maps.sync([PARIS, PARIS_NEXT_DOOR, PARIS, SYDNEY]);
        let asked = fetches(&commands);
        assert_eq!(asked.len(), 2, "Paris and its neighbour share a tile");
        assert_eq!(
            asked[0].1,
            "https://tiles.example.org/16/33196/22546.png".to_owned()
        );
        assert!(maps.sync([PARIS, SYDNEY]).is_empty());
        assert!(matches!(
            maps.picture(PARIS),
            Some(MapPicture::Loading { .. })
        ));
    }

    #[test]
    fn no_request_without_config() {
        let mut maps = Maps::default();
        assert!(maps.sync([PARIS]).is_empty());
        assert!(maps.picture(PARIS).is_none());
    }

    #[test]
    fn failed_tile_falls_back() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let commands = maps.sync([PARIS]);
        let [(request, _)] = fetches(&commands).try_into().expect("one fetch");
        let _ = maps.on_evt(&MediaEvt::MapTile {
            request,
            result: Err(MapTileError::Status(404)),
        });
        assert!(maps.picture(PARIS).is_none());
        assert!(
            maps.sync([PARIS]).is_empty(),
            "a failed tile is not asked again"
        );
    }

    #[test]
    fn ok_answer_decodes_to_ready() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let [(request, _)] = fetches(&maps.sync([PARIS])).try_into().expect("one fetch");
        let _ = maps.on_evt(&MediaEvt::MapTile {
            request,
            result: Ok(png()),
        });
        // The task of `on_evt` decodes the bytes and feeds the answer back to `update`.
        let decoded = decode_first_frame(&png());
        assert!(decoded.is_some(), "the core's tile must decode");
        maps.update(MapMsg::Decoded(key_of(PARIS), decoded));
        assert!(matches!(
            maps.picture(PARIS),
            Some(MapPicture::Ready { .. })
        ));
    }

    #[test]
    fn unknown_request_ignored() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let _ = maps.sync([PARIS]);
        let _ = maps.on_evt(&MediaEvt::MapTile {
            request: RequestId::next(),
            result: Ok(png()),
        });
        maps.on_error(&RequestId::next());
        assert!(matches!(
            maps.picture(PARIS),
            Some(MapPicture::Loading { .. })
        ));
    }

    #[test]
    fn stale_decoded_after_eviction_ignored() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let names = places(MAX_TILES);
        let asked = fetches(&maps.sync(names.iter().map(String::as_str)));
        assert_eq!(asked.len(), MAX_TILES);
        for name in &names {
            maps.update(MapMsg::Decoded(key_of(name), handle()));
        }
        // A new place on a new tile: the oldest loaded tile, not in use, makes room.
        let newcomer = format!("geo:10.0,{}", MAX_TILES);
        assert_eq!(fetches(&maps.sync([newcomer.as_str()])).len(), 1);
        assert!(
            maps.picture(&names[0]).is_none(),
            "the oldest tile is dropped"
        );
        assert!(matches!(
            maps.picture(names.last().map_or("", String::as_str)),
            Some(MapPicture::Ready { .. })
        ));
        // Its late decode does not bring it back.
        maps.update(MapMsg::Decoded(key_of(&names[0]), handle()));
        assert!(maps.picture(&names[0]).is_none());
    }

    #[test]
    fn full_cache_of_tiles_in_use_grows_and_asks_each_once() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let names = places(70);
        let asked = fetches(&maps.sync(names.iter().map(String::as_str)));
        assert_eq!(asked.len(), 70, "one request per distinct place");
        assert!(
            maps.sync(names.iter().map(String::as_str)).is_empty(),
            "a second sync asks nothing"
        );
    }

    #[test]
    fn clear_room_keeps_the_config_and_the_loaded_tiles() {
        let mut maps = Maps::default();
        maps.set_config(config());
        let asked = fetches(&maps.sync([PARIS, SYDNEY]));
        let paris_request = asked[0].0;
        maps.update(MapMsg::Decoded(key_of(SYDNEY), handle()));
        maps.clear_room();
        // The late answer of the dropped fetch is ignored.
        let _ = maps.on_evt(&MediaEvt::MapTile {
            request: paris_request,
            result: Ok(png()),
        });
        assert!(maps.picture(PARIS).is_none());
        assert!(matches!(
            maps.picture(SYDNEY),
            Some(MapPicture::Ready { .. })
        ));
        // The config is kept: the loading tile is asked again.
        let again = fetches(&maps.sync([PARIS, SYDNEY]));
        assert_eq!(again.len(), 1);
        assert!(matches!(
            maps.picture(PARIS),
            Some(MapPicture::Loading { .. })
        ));
    }
}

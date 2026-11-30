//! The map of the pin way of the share location dialog (Element's `LocationPicker`): the user pans
//! the map by dragging it, zooms with the buttons or the wheel, and clicks to drop the pin, which
//! moves with the next click. The tiles come from the tile server of `config.json`, the same
//! source as the map pictures of location messages ([`crate::screens::room::tiles::map`]); without
//! a configured server there is no map and no request, and the place is typed.
//!
//! The pin is not kept here: it is the place of the dialog's coordinates field, so the field and
//! the map always agree. A click answers the place under the cursor, at full precision.

use std::collections::{HashMap, HashSet, VecDeque};
use std::f64::consts::PI;

use iced::widget::image::Handle;
use iced::widget::{Space, column, container, image, mouse_area, row, stack};
use iced::{Element, Length, Padding, Point, Rectangle, Task, mouse};
use lattice_core::api::{Command, MediaCmd, MediaEvt, RequestId};

use crate::host::MapTiles;
use crate::screens::room::tiles::location::{Coordinates, TILE_SIZE, tile_url};
use crate::t;
use crate::theme::fonts::text;
use crate::theme::{self, Tokens};
use crate::widgets::icon::{Icon, icon, icon_button_labelled};
use crate::widgets::media::image::decode_first_frame;

/// Width of the map, in logical pixels.
pub const VIEW_W: f32 = 320.0;
/// Height of the map, in logical pixels.
pub const VIEW_H: f32 = 240.0;
/// Side of the pin icon.
const PIN_SIZE: f32 = 16.0;
/// Zoom of a map not centred on a place: the world fits in a few tiles, as Element's.
const DEFAULT_ZOOM: u32 = 2;
/// The smallest zoom: the world is wider than the map.
const MIN_ZOOM: u32 = 2;
/// The largest zoom of the usual raster tile servers.
const MAX_ZOOM: u32 = 18;
/// Zoom of the map when it moves to a place typed by the user.
const PLACE_ZOOM: u32 = 15;
/// A press that moves less than this, in pixels, is a click and not a pan.
const CLICK_SLOP: f32 = 4.0;
/// Most tiles kept: the ones off the map go first.
const MAX_TILES: usize = 48;
/// The largest latitude of the Web Mercator map.
const MAX_LATITUDE: f64 = 85.051_128_78;

/// A tile: its zoom, column and row.
type Key = (u32, u32, u32);

/// A message of the map.
#[derive(Debug, Clone)]
pub enum Msg {
    /// A tile was decoded (`None` when it did not decode).
    Decoded(Key, Option<Handle>),
    /// The button went down on the map.
    Pressed,
    /// The button went up: a click when the map was not dragged.
    Released,
    /// The cursor moved over the map, to this point of it.
    Moved(Point),
    /// The cursor left the map.
    Left,
    /// Zoom by this many levels (the buttons, the wheel).
    Zoom(i32),
}

/// The state of one tile.
enum Slot {
    Loading,
    Ready(Handle),
    Failed,
}

/// The map: the tile cache and the view.
pub struct Picker {
    /// The tile server, `None` when `config.json` has none.
    config: Option<MapTiles>,
    zoom: u32,
    /// The centre of the map, in pixels of the whole world at `zoom`.
    center: (f64, f64),
    /// Where the cursor is on the map.
    cursor: Option<Point>,
    /// The pixels travelled since the button went down, while it is down.
    dragged: Option<f32>,
    slots: HashMap<Key, Slot>,
    /// The tiles in the order they were asked: the oldest off the map goes first.
    order: VecDeque<Key>,
    requests: HashMap<RequestId, Key>,
}

impl Default for Picker {
    fn default() -> Self {
        Self {
            config: None,
            zoom: DEFAULT_ZOOM,
            center: (
                world_size(DEFAULT_ZOOM) / 2.0,
                world_size(DEFAULT_ZOOM) / 2.0,
            ),
            cursor: None,
            dragged: None,
            slots: HashMap::new(),
            order: VecDeque::new(),
            requests: HashMap::new(),
        }
    }
}

// The slots hold decoded pictures: only their count is printed.
impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker")
            .field("configured", &self.config.is_some())
            .field("zoom", &self.zoom)
            .field("slots", &self.slots.len())
            .finish()
    }
}

/// Side of the whole world at `zoom`, in pixels.
fn world_size(zoom: u32) -> f64 {
    f64::from(TILE_SIZE) * 2f64.powi(i32::try_from(zoom).unwrap_or(0))
}

/// The pixel of the whole world at `zoom` where `place` is.
fn to_world(place: Coordinates, zoom: u32) -> (f64, f64) {
    let size = world_size(zoom);
    let latitude = place
        .latitude
        .clamp(-MAX_LATITUDE, MAX_LATITUDE)
        .to_radians();
    let x = (place.longitude + 180.0) / 360.0 * size;
    let y = (1.0 - latitude.tan().asinh() / PI) / 2.0 * size;
    (x.clamp(0.0, size), y.clamp(0.0, size))
}

/// The place at the pixel `(x, y)` of the whole world at `zoom`, at full precision.
fn from_world(x: f64, y: f64, zoom: u32) -> Option<Coordinates> {
    let size = world_size(zoom);
    let longitude = x.clamp(0.0, size) / size * 360.0 - 180.0;
    let latitude = (PI * (1.0 - 2.0 * y.clamp(0.0, size) / size))
        .sinh()
        .atan()
        .to_degrees();
    Coordinates::new(latitude, longitude)
}

/// `center` moved so that the map stays inside the world.
fn clamp_center(center: (f64, f64), zoom: u32) -> (f64, f64) {
    let size = world_size(zoom);
    let (half_w, half_h) = (f64::from(VIEW_W) / 2.0, f64::from(VIEW_H) / 2.0);
    (
        center.0.clamp(half_w, size - half_w),
        center.1.clamp(half_h, size - half_h),
    )
}

impl Picker {
    /// Sets the tile server from `config.json`: `None` turns the map off.
    pub fn set_config(&mut self, config: Option<MapTiles>) {
        self.config = config;
        self.slots.clear();
        self.order.clear();
        self.requests.clear();
    }

    /// Whether a tile server is configured, so the map is drawn.
    pub fn is_on(&self) -> bool {
        self.config.is_some()
    }

    /// Back to the world view, for a dialog opened again. The tiles and the requests in flight are
    /// kept.
    pub fn reset(&mut self) {
        self.zoom = DEFAULT_ZOOM;
        self.center = (
            world_size(DEFAULT_ZOOM) / 2.0,
            world_size(DEFAULT_ZOOM) / 2.0,
        );
        self.cursor = None;
        self.dragged = None;
    }

    /// Moves the map to `place`, zoomed in when it was far out.
    pub fn center_on(&mut self, place: Coordinates) {
        self.zoom = self.zoom.max(PLACE_ZOOM);
        self.center = clamp_center(to_world(place, self.zoom), self.zoom);
    }

    /// The world pixel of the top left corner of the map, whole pixels so the tiles line up.
    fn top_left(&self) -> (f64, f64) {
        (
            (self.center.0 - f64::from(VIEW_W) / 2.0).round(),
            (self.center.1 - f64::from(VIEW_H) / 2.0).round(),
        )
    }

    /// The tiles the map shows, row by row.
    fn visible(&self) -> Vec<Key> {
        let (left, top) = self.top_left();
        let tile = f64::from(TILE_SIZE);
        let last = (world_size(self.zoom) / tile) as u32;
        let range = |from: f64, length: f32| {
            let first = (from / tile).floor().max(0.0) as u32;
            let end = (((from + f64::from(length) - 1.0) / tile).floor().max(0.0) as u32)
                .min(last.saturating_sub(1));
            first..=end
        };
        let mut keys = Vec::new();
        for y in range(top, VIEW_H) {
            for x in range(left, VIEW_W) {
                keys.push((self.zoom, x, y));
            }
        }
        keys
    }

    /// Asks the core for the visible tiles that are not asked yet. Nothing without a tile server.
    pub fn sync(&mut self) -> Vec<Command> {
        let Some(template) = self
            .config
            .as_ref()
            .map(|config| config.url_template.clone())
        else {
            return Vec::new();
        };
        let visible = self.visible();
        let in_use: HashSet<Key> = visible.iter().copied().collect();
        let mut commands = Vec::new();
        for key in visible {
            if self.slots.contains_key(&key) {
                continue;
            }
            while self.slots.len() >= MAX_TILES && self.evict_one(&in_use) {}
            let request = RequestId::next();
            let (zoom, x, y) = key;
            let tile = crate::screens::room::tiles::location::Tile {
                x,
                y,
                pin_x: 0.0,
                pin_y: 0.0,
            };
            commands.push(Command::Media(MediaCmd::MapTile {
                request,
                url: tile_url(&template, zoom, &tile),
            }));
            self.requests.insert(request, key);
            self.slots.insert(key, Slot::Loading);
            self.order.push_back(key);
        }
        commands
    }

    /// Drops the oldest tile that is off the map and not loading. `false` when none may go.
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
        true
    }

    /// Applies a media event: the bytes of a tile are decoded off the UI thread, a failed tile is
    /// drawn blank. The answer of an unknown request is ignored.
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<Msg> {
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
                    Msg::Decoded(key, tile)
                })
            }
            Err(_) => {
                self.fail(&key);
                Task::none()
            }
        }
    }

    /// A fetch failed: its tile is drawn blank, and not asked again.
    pub fn on_error(&mut self, request: &RequestId) {
        if let Some(key) = self.requests.remove(request) {
            self.fail(&key);
        }
    }

    fn fail(&mut self, key: &Key) {
        if let Some(slot) = self.slots.get_mut(key)
            && matches!(slot, Slot::Loading)
        {
            *slot = Slot::Failed;
        }
    }

    /// Applies a message. Answers the place the user clicked, if the message was a click.
    pub fn update(&mut self, message: Msg) -> Option<Coordinates> {
        match message {
            Msg::Decoded(key, tile) => {
                if let Some(slot) = self.slots.get_mut(&key)
                    && matches!(slot, Slot::Loading)
                {
                    *slot = tile.map_or(Slot::Failed, Slot::Ready);
                }
                None
            }
            Msg::Pressed => {
                self.dragged = Some(0.0);
                None
            }
            Msg::Moved(point) => {
                if let (Some(travelled), Some(before)) = (self.dragged, self.cursor) {
                    let (dx, dy) = (point.x - before.x, point.y - before.y);
                    self.dragged = Some(travelled + dx.abs() + dy.abs());
                    // Past the slop it is a pan: the map follows the cursor.
                    if travelled + dx.abs() + dy.abs() > CLICK_SLOP {
                        self.center = clamp_center(
                            (self.center.0 - f64::from(dx), self.center.1 - f64::from(dy)),
                            self.zoom,
                        );
                    }
                }
                self.cursor = Some(point);
                None
            }
            Msg::Released => {
                let travelled = self.dragged.take()?;
                if travelled > CLICK_SLOP {
                    return None;
                }
                let point = self.cursor?;
                let (left, top) = self.top_left();
                from_world(
                    left + f64::from(point.x),
                    top + f64::from(point.y),
                    self.zoom,
                )
            }
            Msg::Left => {
                self.dragged = None;
                self.cursor = None;
                None
            }
            Msg::Zoom(levels) => {
                let zoom = self
                    .zoom
                    .saturating_add_signed(levels)
                    .clamp(MIN_ZOOM, MAX_ZOOM);
                if zoom != self.zoom {
                    let place = from_world(self.center.0, self.center.1, self.zoom);
                    self.zoom = zoom;
                    if let Some(place) = place {
                        self.center = clamp_center(to_world(place, zoom), zoom);
                    }
                }
                None
            }
        }
    }

    /// The map, with the pin at `pin` when it is on the map, the zoom buttons, the hint and the
    /// attribution. `None` without a tile server.
    pub fn view(&self, pin: Option<Coordinates>) -> Option<Element<'_, Msg>> {
        let config = self.config.as_ref()?;
        let tokens = theme::active();
        let colors = &tokens.colors;
        let (left, top) = self.top_left();
        let tile = f64::from(TILE_SIZE);

        let mut rows = column![];
        let mut keys = self.visible().into_iter().peekable();
        while let Some(&(_, _, y)) = keys.peek() {
            let mut line = row![];
            while let Some(&(zoom, x, key_y)) = keys.peek() {
                if key_y != y {
                    break;
                }
                keys.next();
                line = line.push(self.cell((zoom, x, y), left, top, tile, &tokens));
            }
            rows = rows.push(line);
        }

        let mut layers: Vec<Element<'_, Msg>> = vec![rows.into()];
        if let Some(place) = pin {
            let (x, y) = to_world(place, self.zoom);
            let (px, py) = (x - left, y - top);
            if (0.0..=f64::from(VIEW_W)).contains(&px) && (0.0..=f64::from(VIEW_H)).contains(&py) {
                let tip = PIN_SIZE * 22.0 / 24.0;
                let pin_left = (px as f32 - PIN_SIZE / 2.0).max(0.0);
                let pin_top = (py as f32 - tip).max(0.0);
                layers.push(
                    container(icon(Icon::Pin, PIN_SIZE, colors.text_primary))
                        .padding(Padding::new(0.0).top(pin_top).left(pin_left))
                        .into(),
                );
            }
        }
        let map = stack(layers)
            .width(Length::Fixed(VIEW_W))
            .height(Length::Fixed(VIEW_H))
            .clip(true);
        let map = mouse_area(map)
            .on_press(Msg::Pressed)
            .on_release(Msg::Released)
            .on_move(Msg::Moved)
            .on_exit(Msg::Left)
            .on_scroll(|delta| {
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } => y,
                };
                Msg::Zoom(if lines > 0.0 { 1 } else { -1 })
            })
            .interaction(mouse::Interaction::Crosshair);

        let hint = if pin.is_some() {
            t!("w11-location-pick-move")
        } else {
            t!("w11-location-pick-drop")
        };
        let controls = row![
            text(hint)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
            Space::new().width(Length::Fill),
            icon_button_labelled(
                Icon::Minus,
                16.0,
                (self.zoom > MIN_ZOOM).then_some(Msg::Zoom(-1)),
                &t!("w11-lightbox-zoom-out"),
            ),
            icon_button_labelled(
                Icon::Plus,
                16.0,
                (self.zoom < MAX_ZOOM).then_some(Msg::Zoom(1)),
                &t!("w11-lightbox-zoom-in"),
            ),
        ]
        .align_y(iced::Alignment::Center)
        .width(Length::Fixed(VIEW_W))
        .spacing(tokens.space.x1);
        let mut parts =
            column![Element::from(map), Element::from(controls)].spacing(tokens.space.x1);
        if !config.attribution.is_empty() {
            parts = parts.push(
                text(config.attribution.clone())
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_secondary),
            );
        }
        Some(parts.into())
    }

    /// The part of the tile `key` that the map shows: its picture cropped to the map, or a blank
    /// box while it loads or when it failed.
    fn cell(&self, key: Key, left: f64, top: f64, tile: f64, tokens: &Tokens) -> Element<'_, Msg> {
        let (_, x, y) = key;
        let (x0, y0) = (f64::from(x) * tile, f64::from(y) * tile);
        let from_x = left.max(x0);
        let to_x = (left + f64::from(VIEW_W)).min(x0 + tile);
        let from_y = top.max(y0);
        let to_y = (top + f64::from(VIEW_H)).min(y0 + tile);
        let (width, height) = (
            (to_x - from_x).max(0.0) as u32,
            (to_y - from_y).max(0.0) as u32,
        );
        let (w, h) = (width as f32, height as f32);
        match self.slots.get(&key) {
            Some(Slot::Ready(handle)) => image(handle.clone())
                .width(Length::Fixed(w))
                .height(Length::Fixed(h))
                .crop(Rectangle {
                    x: (from_x - x0) as u32,
                    y: (from_y - y0) as u32,
                    width,
                    height,
                })
                .into(),
            _ => {
                let blank = tokens.colors.bg_subtle_secondary;
                container(Space::new())
                    .width(Length::Fixed(w))
                    .height(Length::Fixed(h))
                    .style(move |_| container::Style::default().background(blank))
                    .into()
            }
        }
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

    fn config() -> Option<MapTiles> {
        Some(MapTiles {
            url_template: "https://tiles.example.org/{z}/{x}/{y}.png".to_owned(),
            attribution: "© Example".to_owned(),
        })
    }

    fn on() -> Picker {
        let mut picker = Picker::default();
        picker.set_config(config());
        picker
    }

    fn place(latitude: f64, longitude: f64) -> Coordinates {
        Coordinates::new(latitude, longitude).expect("a place")
    }

    fn urls(commands: &[Command]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                Command::Media(MediaCmd::MapTile { url, .. }) => Some(url.clone()),
                _ => None,
            })
            .collect()
    }

    /// A click at `point`: the cursor moves there, the button goes down and up.
    fn click(picker: &mut Picker, point: Point) -> Option<Coordinates> {
        picker.update(Msg::Moved(point));
        picker.update(Msg::Pressed);
        picker.update(Msg::Released)
    }

    #[test]
    fn world_pixels_round_trip_to_the_place() {
        for (lat, lon) in [(48.8566, 2.3522), (-33.8688, 151.2093), (0.0, 0.0)] {
            let (x, y) = to_world(place(lat, lon), 17);
            let back = from_world(x, y, 17).expect("a place");
            assert!((back.latitude - lat).abs() < 1e-9, "{lat}");
            assert!((back.longitude - lon).abs() < 1e-9, "{lon}");
        }
    }

    #[test]
    fn no_request_without_a_tile_server() {
        let mut picker = Picker::default();
        assert!(!picker.is_on());
        assert!(picker.sync().is_empty());
        assert!(picker.view(None).is_none());
    }

    #[test]
    fn world_view_asks_the_tiles_under_the_map_once() {
        let mut picker = on();
        let commands = picker.sync();
        // Zoom 2 is 1024 pixels: the 320 by 240 map centred on it spans 2 by 2 tiles.
        assert_eq!(
            urls(&commands),
            vec![
                "https://tiles.example.org/2/1/1.png".to_owned(),
                "https://tiles.example.org/2/2/1.png".to_owned(),
                "https://tiles.example.org/2/1/2.png".to_owned(),
                "https://tiles.example.org/2/2/2.png".to_owned(),
            ]
        );
        assert!(picker.sync().is_empty(), "each tile is asked once");
    }

    #[test]
    fn click_answers_the_place_under_the_cursor_at_full_precision() {
        let mut picker = on();
        picker.center_on(place(48.8566, 2.3522));
        // The centre of the map is the centre of the place.
        let got = click(
            &mut picker,
            Point::new(VIEW_W / 2.0 + 0.0, VIEW_H / 2.0 + 0.0),
        )
        .expect("a click");
        assert!((got.latitude - 48.8566).abs() < 1e-4, "{got:?}");
        assert!((got.longitude - 2.3522).abs() < 1e-4, "{got:?}");
        // Not rounded to a few decimals.
        let text = format!("{}", got.latitude);
        assert!(text.len() > 9, "{text}");
    }

    #[test]
    fn click_off_centre_moves_the_place_by_the_pixels() {
        let mut picker = on();
        picker.center_on(place(0.0, 0.0));
        let east =
            click(&mut picker, Point::new(VIEW_W / 2.0 + 100.0, VIEW_H / 2.0)).expect("a click");
        let west =
            click(&mut picker, Point::new(VIEW_W / 2.0 - 100.0, VIEW_H / 2.0)).expect("a click");
        assert!(east.longitude > 0.0 && west.longitude < 0.0);
        assert!((east.longitude + west.longitude).abs() < 1e-9);
    }

    #[test]
    fn drag_pans_the_map_and_is_not_a_click() {
        let mut picker = on();
        picker.center_on(place(10.0, 20.0));
        let before = picker.center;
        picker.update(Msg::Moved(Point::new(100.0, 100.0)));
        picker.update(Msg::Pressed);
        picker.update(Msg::Moved(Point::new(140.0, 120.0)));
        assert_eq!(picker.update(Msg::Released), None, "a drag is no click");
        assert_eq!(picker.center, (before.0 - 40.0, before.1 - 20.0));
    }

    #[test]
    fn tiny_move_while_pressed_stays_a_click() {
        let mut picker = on();
        picker.center_on(place(10.0, 20.0));
        let before = picker.center;
        picker.update(Msg::Moved(Point::new(100.0, 100.0)));
        picker.update(Msg::Pressed);
        picker.update(Msg::Moved(Point::new(101.0, 101.0)));
        assert!(picker.update(Msg::Released).is_some());
        assert_eq!(picker.center, before);
    }

    #[test]
    fn pan_stays_inside_the_world() {
        let mut picker = on();
        picker.update(Msg::Moved(Point::new(0.0, 0.0)));
        picker.update(Msg::Pressed);
        picker.update(Msg::Moved(Point::new(-5000.0, 5000.0)));
        picker.update(Msg::Released);
        let (x, y) = picker.center;
        assert!(x <= world_size(picker.zoom) - f64::from(VIEW_W) / 2.0);
        assert!(y >= f64::from(VIEW_H) / 2.0);
    }

    #[test]
    fn zoom_keeps_the_centre_place_and_stays_in_bounds() {
        let mut picker = on();
        picker.center_on(place(48.8566, 2.3522));
        let before = from_world(picker.center.0, picker.center.1, picker.zoom).expect("place");
        picker.update(Msg::Zoom(1));
        let after = from_world(picker.center.0, picker.center.1, picker.zoom).expect("place");
        assert!((before.latitude - after.latitude).abs() < 1e-6);
        assert!((before.longitude - after.longitude).abs() < 1e-6);
        for _ in 0..40 {
            picker.update(Msg::Zoom(1));
        }
        assert_eq!(picker.zoom, MAX_ZOOM);
        for _ in 0..40 {
            picker.update(Msg::Zoom(-1));
        }
        assert_eq!(picker.zoom, MIN_ZOOM);
    }

    #[test]
    fn center_on_a_typed_place_zooms_in_and_asks_its_tiles() {
        let mut picker = on();
        picker.sync();
        picker.center_on(place(48.8566, 2.3522));
        assert_eq!(picker.zoom, PLACE_ZOOM);
        let asked = urls(&picker.sync());
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|url| url.contains("/15/")), "{asked:?}");
    }

    #[test]
    fn failed_tile_is_not_asked_again() {
        let mut picker = on();
        let commands = picker.sync();
        let Some(Command::Media(MediaCmd::MapTile { request, .. })) = commands.first() else {
            panic!("a fetch")
        };
        let _ = picker.on_evt(&MediaEvt::MapTile {
            request: *request,
            result: Err(MapTileError::Status(404)),
        });
        assert!(picker.sync().is_empty());
    }

    #[test]
    fn tiles_are_trimmed_to_the_cap_keeping_the_visible_ones() {
        let mut picker = on();
        picker.update(Msg::Zoom(0));
        for i in 0..MAX_TILES as u32 {
            picker.slots.insert((9, i, 0), Slot::Failed);
            picker.order.push_back((9, i, 0));
        }
        let visible = picker.visible();
        let commands = picker.sync();
        assert_eq!(commands.len(), visible.len());
        assert!(picker.slots.len() <= MAX_TILES);
        assert!(visible.iter().all(|key| picker.slots.contains_key(key)));
    }

    #[test]
    fn view_is_drawn_with_a_tile_server_and_with_or_without_a_pin() {
        let picker = on();
        assert!(picker.view(None).is_some());
        assert!(picker.view(Some(place(0.0, 0.0))).is_some());
    }
}

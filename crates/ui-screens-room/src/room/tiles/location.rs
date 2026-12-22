//! Location tiles (W11, F53): a pin, the description of the place, its coordinates, and a link to
//! the map. The map opens in the browser through the URL opener. A location whose `geo:` URI
//! cannot be read shows its fallback text instead. When a tile server is configured (M5b), the
//! place is also drawn on a map picture, with its attribution under it.

use std::f64::consts::PI;

use crate::theme::fonts::text;
use iced::widget::image::Handle;
use iced::widget::{Space, column, container, image, row, stack};
use iced::{Alignment, Element, Length, Padding};

use super::Message;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon};
use crate::widgets::rich_text::emoji;

/// Side of the pin icon, in logical pixels.
const PIN_SIZE: f32 = 16.0;

/// Zoom level of the map link.
const MAP_ZOOM: u32 = 17;

/// Side of a map tile, in logical pixels: the usual raster tile servers serve 256 by 256 tiles.
pub const TILE_SIZE: f32 = 256.0;

/// Zoom level of the map picture of a location.
pub const MAP_TILE_ZOOM: u32 = 16;

/// Where the top left corner of the pin goes in the tile, so that its tip is on the point
/// `(px, py)`. The tip is at 12 of the 24 icon units across and 22 down. Near a tile edge the pin
/// is kept inside the tile, so it then sits up to `PIN_SIZE` pixels off the point.
fn pin_offset(px: f32, py: f32) -> (f32, f32) {
    let tip_y = PIN_SIZE * 22.0 / 24.0;
    let left = (px - PIN_SIZE / 2.0).clamp(0.0, TILE_SIZE - PIN_SIZE);
    let top = (py - tip_y).clamp(0.0, TILE_SIZE - PIN_SIZE);
    (left, top)
}

/// A place on the Earth, in degrees: latitude north positive, longitude east positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coordinates {
    pub latitude: f64,
    pub longitude: f64,
}

impl Coordinates {
    /// A place from its coordinates, `None` when they are not on the Earth.
    pub fn new(latitude: f64, longitude: f64) -> Option<Self> {
        let on_earth = latitude.is_finite()
            && longitude.is_finite()
            && (-90.0..=90.0).contains(&latitude)
            && (-180.0..=180.0).contains(&longitude);
        on_earth.then_some(Self {
            latitude,
            longitude,
        })
    }

    /// The coordinates to read, with five decimals (about a metre).
    pub fn label(&self) -> String {
        format!("{:.5}, {:.5}", self.latitude, self.longitude)
    }

    /// The OpenStreetMap page of the place.
    pub fn osm_url(&self) -> String {
        let (lat, lon) = (self.latitude, self.longitude);
        format!(
            "https://www.openstreetmap.org/?mlat={lat:.5}&mlon={lon:.5}#map={MAP_ZOOM}/{lat:.5}/{lon:.5}"
        )
    }
}

/// The place of a `geo:` URI (RFC 5870), such as `geo:48.8566,2.3522`. An altitude and the
/// parameters after `;` are ignored. `None` when the URI does not hold a place on the Earth.
pub fn parse_geo_uri(uri: &str) -> Option<Coordinates> {
    let uri = uri.trim();
    if !uri.get(..4)?.eq_ignore_ascii_case("geo:") {
        return None;
    }
    let coordinates = uri.get(4..)?.split(';').next()?;
    let mut parts = coordinates.split(',');
    let latitude = parts.next()?.parse::<f64>().ok()?;
    let longitude = parts.next()?.parse::<f64>().ok()?;
    if let Some(altitude) = parts.next() {
        altitude.parse::<f64>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Coordinates::new(latitude, longitude)
}

/// The map tile that holds a place, and where the place is in that tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    /// Column of the tile, west to east, at its zoom level.
    pub x: u32,
    /// Row of the tile, north to south, at its zoom level.
    pub y: u32,
    /// Horizontal position of the place in the tile, in pixels from its left edge.
    pub pin_x: f32,
    /// Vertical position of the place in the tile, in pixels from its top edge.
    pub pin_y: f32,
}

/// The Web Mercator tile of `place` at `zoom`, with the position of the place in that tile.
/// Latitudes beyond the Mercator limit are clamped to the edge of the map.
pub fn tile_of(place: Coordinates, zoom: u32) -> Tile {
    let tiles = 2f64.powi(i32::try_from(zoom).unwrap_or(i32::MAX));
    let latitude = place.latitude.to_radians();
    // Stays inside the map: the last column and row are `tiles - 1`, never `tiles`.
    let x = ((place.longitude + 180.0) / 360.0 * tiles).clamp(0.0, tiles - 1e-6);
    let y = ((1.0 - latitude.tan().asinh() / PI) / 2.0 * tiles).clamp(0.0, tiles - 1e-6);
    Tile {
        x: x.floor() as u32,
        y: y.floor() as u32,
        pin_x: ((x - x.floor()) * f64::from(TILE_SIZE)) as f32,
        pin_y: ((y - y.floor()) * f64::from(TILE_SIZE)) as f32,
    }
}

/// The URL of a tile of the XYZ template `template`: `{z}`, `{x}` and `{y}` are replaced.
pub fn tile_url(template: &str, zoom: u32, tile: &Tile) -> String {
    template
        .replace("{z}", &zoom.to_string())
        .replace("{x}", &tile.x.to_string())
        .replace("{y}", &tile.y.to_string())
}

/// The map picture of a location, when a tile server is configured.
#[derive(Debug, Clone)]
pub enum MapPicture {
    /// The tile of the place is decoded.
    Ready {
        /// The decoded 256 by 256 tile.
        tile: Handle,
        /// The credit of the tile server, shown under the picture.
        attribution: String,
    },
    /// The tile of the place is still being fetched: a blank picture.
    Loading {
        /// The credit of the tile server, shown under the picture.
        attribution: String,
    },
}

/// Renders a location: the pin, its description (or "Location"), its coordinates and the link to
/// the map. `body` is the text shown when `geo_uri` cannot be read. With `map`, the place is drawn
/// on its map picture, above the description.
pub fn view<'a>(
    body: String,
    geo_uri: &str,
    description: Option<&str>,
    map: Option<MapPicture>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let Some(place) = parse_geo_uri(geo_uri) else {
        return emoji::text(&body)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary)
            .into();
    };
    let title = match description {
        Some(text) => text.to_owned(),
        None => t!("w11-location-title"),
    };
    let names = column![
        emoji::text(&title)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary),
        text(place.label())
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        button::link(
            &t!("w11-location-open-map"),
            Some(Message::OpenLink(place.osm_url()))
        ),
    ]
    .spacing(tokens.space.x1);
    match map {
        Some(map) => column![map_picture(place, map, tokens), names]
            .spacing(tokens.space.x2)
            .into(),
        None => row![icon(Icon::Pin, PIN_SIZE, colors.text_secondary), names]
            .spacing(tokens.space.x2)
            .align_y(Alignment::Start)
            .into(),
    }
}

/// Renders a live location (M5d): its header (`header`, the sender's live location), its status
/// line (`status`), then the place of the latest position when it has one, drawn as [`view`]
/// does. Until a position comes, a live share shows that it is loading, and an ended share shows
/// its status only.
pub fn live_view<'a>(
    header: String,
    status: String,
    live: bool,
    on_stop: Option<Message>,
    latest_geo_uri: Option<&str>,
    map: Option<MapPicture>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let body: Element<'a, Message> =
        if let Some(geo_uri) = latest_geo_uri.filter(|uri| parse_geo_uri(uri).is_some()) {
            // The status is the title of the place: it stays readable when the place is drawn.
            view(status.clone(), geo_uri, Some(&status), map, tokens)
        } else {
            let mut lines = column![
                text(status)
                    .size(tokens.font.size_body_md)
                    .color(colors.text_primary)
            ]
            .spacing(tokens.space.x1);
            if live {
                lines = lines.push(
                    text(t!("w10-live-loading"))
                        .size(tokens.font.size_body_sm)
                        .color(colors.text_secondary),
                );
            }
            row![icon(Icon::Pin, PIN_SIZE, colors.text_secondary), lines]
                .spacing(tokens.space.x2)
                .align_y(Alignment::Start)
                .into()
        };
    let mut tile = column![
        emoji::text(&header)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
        body
    ]
    .spacing(tokens.space.x1);
    if let Some(stop) = on_stop {
        tile = tile.push(button::link(&t!("rel-loc-stop"), Some(stop)));
    }
    tile.into()
}

/// The map picture of `place`: the tile (or a blank box while it loads), the pin at the place,
/// and the attribution under it.
fn map_picture<'a>(place: Coordinates, map: MapPicture, tokens: &Tokens) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let (tile, attribution): (Element<'a, Message>, String) = match map {
        MapPicture::Ready { tile, attribution } => (
            image(tile)
                .width(Length::Fixed(TILE_SIZE))
                .height(Length::Fixed(TILE_SIZE))
                .into(),
            attribution,
        ),
        MapPicture::Loading { attribution } => {
            let blank = colors.bg_subtle_secondary;
            (
                container(Space::new())
                    .width(Length::Fixed(TILE_SIZE))
                    .height(Length::Fixed(TILE_SIZE))
                    .style(move |_| container::Style::default().background(blank))
                    .into(),
                attribution,
            )
        }
    };
    let spot = tile_of(place, MAP_TILE_ZOOM);
    let (left, top) = pin_offset(spot.pin_x, spot.pin_y);
    let pin = container(icon(Icon::Pin, PIN_SIZE, colors.text_primary))
        .padding(Padding::new(0.0).top(top).left(left));
    let picture = stack([tile, pin.into()])
        .width(Length::Fixed(TILE_SIZE))
        .height(Length::Fixed(TILE_SIZE));
    column![
        picture,
        text(attribution)
            .size(tokens.font.size_body_sm)
            .color(colors.text_secondary),
    ]
    .spacing(tokens.space.x1)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geo_uri_gives_its_place_and_ignores_altitude_and_parameters() {
        assert_eq!(
            parse_geo_uri("geo:48.8566,2.3522"),
            Coordinates::new(48.8566, 2.3522)
        );
        assert_eq!(
            parse_geo_uri("GEO:48.201,16.3695,183;crs=wgs84;u=40"),
            Coordinates::new(48.201, 16.3695)
        );
        assert_eq!(
            parse_geo_uri("  geo:-33.5,151.25  "),
            Coordinates::new(-33.5, 151.25)
        );
    }

    #[test]
    fn geo_uri_outside_the_earth_or_malformed_is_none() {
        for uri in [
            "geo:91,0",
            "geo:0,181",
            "geo:nan,1",
            "geo:0,inf",
            "geo:1",
            "geo:0,0,1,2",
            "geo:a,b",
            "https://www.openstreetmap.org/?mlat=1&mlon=2",
            "",
        ] {
            assert_eq!(parse_geo_uri(uri), None, "{uri}");
        }
    }

    #[test]
    fn label_has_five_decimals() {
        let place = Coordinates::new(48.8566, 2.3522).expect("a place");
        assert_eq!(place.label(), "48.85660, 2.35220");
    }

    #[test]
    fn osm_link_names_the_place() {
        let place = Coordinates::new(48.8566, 2.3522).expect("a place");
        assert_eq!(
            place.osm_url(),
            "https://www.openstreetmap.org/?mlat=48.85660&mlon=2.35220#map=17/48.85660/2.35220"
        );
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn tile_of_gives_the_web_mercator_tile_and_the_pin_inside_it() {
        let paris = Coordinates::new(48.8566, 2.3522).expect("a place");
        let tile = tile_of(paris, MAP_TILE_ZOOM);
        assert_eq!((tile.x, tile.y), (33196, 22546));
        assert!(near(tile.pin_x, 52.465), "{}", tile.pin_x);
        assert!(near(tile.pin_y, 62.828), "{}", tile.pin_y);

        let origin = Coordinates::new(0.0, 0.0).expect("a place");
        let tile = tile_of(origin, MAP_TILE_ZOOM);
        assert_eq!((tile.x, tile.y), (32768, 32768));
        assert!(near(tile.pin_x, 0.0) && near(tile.pin_y, 0.0));
    }

    #[test]
    fn tile_of_stays_on_the_map_at_the_edges() {
        for (lat, lon) in [(90.0, 180.0), (-90.0, -180.0), (85.0511, 179.999)] {
            let place = Coordinates::new(lat, lon).expect("a place");
            let tile = tile_of(place, MAP_TILE_ZOOM);
            let tiles = 1u32 << MAP_TILE_ZOOM;
            assert!(tile.x < tiles && tile.y < tiles, "{lat} {lon}");
            assert!((0.0..TILE_SIZE).contains(&tile.pin_x), "{lat} {lon}");
            assert!((0.0..TILE_SIZE).contains(&tile.pin_y), "{lat} {lon}");
        }
    }

    #[test]
    fn pin_tip_sits_on_the_point_inside_the_tile() {
        let (left, top) = pin_offset(128.0, 128.0);
        assert!(near(left + PIN_SIZE / 2.0, 128.0), "{left}");
        assert!(near(top + PIN_SIZE * 22.0 / 24.0, 128.0), "{top}");
    }

    #[test]
    fn pin_stays_inside_the_tile_near_the_edges() {
        assert_eq!(pin_offset(0.0, 0.0), (0.0, 0.0));
        assert_eq!(
            pin_offset(TILE_SIZE, TILE_SIZE),
            (TILE_SIZE - PIN_SIZE, TILE_SIZE - PIN_SIZE)
        );
        let (left, top) = pin_offset(3.0, 250.0);
        assert_eq!(left, 0.0, "clamped to the left edge");
        assert!((0.0..=TILE_SIZE - PIN_SIZE).contains(&top), "{top}");
    }

    #[test]
    fn tile_url_fills_the_xyz_template() {
        let tile = Tile {
            x: 33196,
            y: 22546,
            pin_x: 0.0,
            pin_y: 0.0,
        };
        assert_eq!(
            tile_url("https://tiles.example.org/{z}/{x}/{y}.png", 16, &tile),
            "https://tiles.example.org/16/33196/22546.png"
        );
    }
}

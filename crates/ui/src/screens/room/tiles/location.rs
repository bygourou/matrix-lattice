//! Location tiles (W11, F53): a pin, the description of the place, its coordinates, and a link to
//! the map. The map opens in the browser through the URL opener. A location whose `geo:` URI
//! cannot be read shows its fallback text instead.

use iced::widget::{column, row, text};
use iced::{Alignment, Element};

use super::Message;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon};

/// Side of the pin icon, in logical pixels.
const PIN_SIZE: f32 = 16.0;

/// Zoom level of the map link.
const MAP_ZOOM: u32 = 17;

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

/// Renders a location: the pin, its description (or "Location"), its coordinates and the link to
/// the map. `body` is the text shown when `geo_uri` cannot be read.
pub fn view<'a>(
    body: String,
    geo_uri: &str,
    description: Option<&str>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let Some(place) = parse_geo_uri(geo_uri) else {
        return text(body)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary)
            .into();
    };
    let title = match description {
        Some(text) => text.to_owned(),
        None => t!("w11-location-title"),
    };
    let names = column![
        text(title)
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
    row![icon(Icon::Pin, PIN_SIZE, colors.text_secondary), names]
        .spacing(tokens.space.x2)
        .align_y(Alignment::Start)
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
}

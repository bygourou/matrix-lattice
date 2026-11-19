//! Fixtures of the emoji picker page (W5.9): the recent glyphs, the tab, the query and the skin
//! tone the picker starts with, for each fixture. Plain data, no network.

use lattice_core::api::MxcUri;
use lattice_core::api::timeline::{Emoticon, ImagePack};
use ui::widgets::emoji_picker::Category;
use ui::widgets::emoji_picker::data::{self, Group};
use ui::widgets::emoji_picker::recent::CAP;

/// What the picker starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The stored recent glyphs, as the settings give them back.
    pub recent: Vec<String>,
    /// The tab shown.
    pub category: Category,
    /// The search query (empty for no search).
    pub query: String,
    /// The skin tone: 0 for the default, 1 to 5 for the tones.
    pub tone: u8,
    /// The image packs of the room, one tab each.
    pub packs: Vec<ImagePack>,
}

/// The starting state of the named fixture: `default` (the "Frequently used" tab with a few
/// glyphs), `recent` (a full row of them, [`CAP`] in all), `empty_recent` (no glyph yet),
/// `search_smile` (the query "smile"), `no_results` (a query that matches nothing), `tone_3`
/// (the people tab in the medium skin tone), `people_category` (the people tab, default tone)
/// and `packs` (the first image pack's tab, of two packs).
pub fn start(fixture: &str) -> Start {
    let mut start = Start {
        recent: Vec::new(),
        category: Category::Recent,
        query: String::new(),
        tone: 0,
        packs: Vec::new(),
    };
    match fixture {
        "packs" => {
            start.category = Category::Pack(0);
            start.packs = packs();
        }
        "recent" => {
            start.recent = data::group(Group::SmileysEmotion)
                .take(CAP)
                .map(|entry| entry.glyph.clone())
                .collect();
        }
        "empty_recent" => {}
        "search_smile" => start.query = "smile".to_owned(),
        "no_results" => start.query = "zzzzzz".to_owned(),
        "tone_3" => {
            start.category = Category::Group(Group::PeopleBody);
            start.tone = 3;
        }
        "people_category" => start.category = Category::Group(Group::PeopleBody),
        _ => {
            start.recent = [
                "\u{1F44B}",
                "\u{1F44D}",
                "\u{1F602}",
                "\u{1F389}",
                "\u{1F525}",
                "\u{1F64F}",
                "\u{1F62D}",
                "\u{1F3E0}",
            ]
            .iter()
            .map(|glyph| (*glyph).to_owned())
            .collect();
        }
    }
    start
}

fn emoticon(shortcode: &str, mxc: &str) -> Emoticon {
    Emoticon {
        shortcode: shortcode.to_owned(),
        mxc: MxcUri::from(mxc),
        body: None,
    }
}

/// Two image packs: a user pack with an avatar, and a room pack without one. The gallery loads
/// no images, so each custom emoji is drawn as its `:shortcode:` text.
fn packs() -> Vec<ImagePack> {
    vec![
        ImagePack {
            id: "user".to_owned(),
            name: "Zorbs".to_owned(),
            avatar: Some(MxcUri::from("mxc://example.org/zorb-avatar")),
            emoticons: vec![
                emoticon("zorbcat", "mxc://example.org/zorbcat"),
                emoticon("zorbwave", "mxc://example.org/zorbwave"),
                emoticon("zorbparty", "mxc://example.org/zorbparty"),
            ],
        },
        ImagePack {
            id: "!room:example.org/emotes".to_owned(),
            name: "Party room".to_owned(),
            avatar: None,
            emoticons: vec![
                emoticon("confetti", "mxc://example.org/confetti"),
                emoticon("cake", "mxc://example.org/cake"),
            ],
        },
    ]
}

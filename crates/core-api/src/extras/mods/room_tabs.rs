//! Room tabs: the rooms open in the tab strip, kept on this device. The app keeps the live state of
//! each tab (the reading position, the draft in progress); the core stores which rooms are open and
//! pushes what their tabs show, whatever the room list is filtered on.

use super::*;

/// The most tabs an account keeps open.
pub const TABS_MAX: usize = 10;

/// The name of a room on its tab. Its `Debug` prints `<redacted>`, since events are logged.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabName(pub String);

impl From<&str> for TabName {
    fn from(name: &str) -> Self {
        Self(name.to_owned())
    }
}

impl std::fmt::Debug for TabName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// The tabs of the account, as they are stored: only the rooms, never their names.
/// `serde(default)`: a store from before a field was added reads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTabs {
    /// The rooms, from left to right. A room has at most one tab.
    pub rooms: Vec<RoomId>,
    /// The room of the tab shown.
    pub active: Option<RoomId>,
}

/// What the tab of a room shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabRoom {
    /// The room.
    pub room: RoomId,
    /// Its name, empty while it is not known.
    pub name: TabName,
    /// Its avatar.
    pub avatar: Option<MxcUri>,
    /// Unread messages, as the room list counts them.
    pub unread_count: u64,
    /// Unread mentions, as the room list counts them.
    pub highlight_count: u64,
    /// Whether the user flagged the room unread.
    pub marked_unread: bool,
    /// Whether the user is no longer in the room: they left it or were removed. A room that is not
    /// known (yet) is not gone.
    pub gone: bool,
}

/// Commands of the Room tabs mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomTabsCmd {
    /// Reads the stored tabs: answered with [`RoomTabsEvt::Tabs`], then [`RoomTabsEvt::Rooms`] is
    /// pushed.
    Get {
        /// Correlates the answer.
        request: RequestId,
    },
    /// Stores the tabs, over [`TABS_MAX`] the last ones are dropped: answered with
    /// [`RoomTabsEvt::Tabs`]. Refused while the feature is off.
    Save {
        /// Correlates the answer.
        request: RequestId,
        /// The tabs.
        tabs: SavedTabs,
    },
}

/// Events of the Room tabs mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RoomTabsEvt {
    /// The stored tabs. `request` is `None` at logout, with no tab.
    Tabs {
        /// The request being answered, if any.
        request: Option<RequestId>,
        /// The tabs.
        tabs: SavedTabs,
    },
    /// What the tabs show, one per stored room and in their order. Pushed when the rooms change or
    /// one of them does. Empty while the feature is off.
    Rooms {
        /// The rooms.
        rooms: Vec<TabRoom>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_names() {
        let event = RoomTabsEvt::Rooms {
            rooms: vec![TabRoom {
                room: RoomId::from("!a:example.org"),
                name: "Divorce".into(),
                avatar: None,
                unread_count: 0,
                highlight_count: 0,
                marked_unread: false,
                gone: false,
            }],
        };
        let shown = format!("{event:?}");
        assert!(!shown.contains("Divorce"), "{shown}");
    }

    #[test]
    fn stored_tabs_without_the_later_fields_still_read() {
        let tabs: SavedTabs = serde_json::from_str(r#"{"rooms":["!a:example.org"]}"#).unwrap();
        assert_eq!(tabs.rooms, [RoomId::from("!a:example.org")]);
        assert_eq!(tabs.active, None);
    }
}

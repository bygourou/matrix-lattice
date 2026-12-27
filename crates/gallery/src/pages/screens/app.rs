//! Gallery page of the composed app (W11): the real `ui::app::App` in the shell, with the space
//! bar, the room list, the open room (timeline and composer) and the right panel, as the app draws
//! them. The `shell` page draws placeholders instead, so the cross-panel bugs show only here. The
//! page feeds the app the state of a signed-in session through the messages the app takes: core
//! events, list diffs, and the row click of the room list. The commands the app sends go to a core
//! channel nothing answers. Fixtures are plain `core_api` data; no network.

use core_api::calls::CallIntent;
use core_api::extras::ThemeText;
use core_api::rooms::Membership;
use core_api::{CoreEndpoint, CoreHandle, CryptoEvt, Event, ListDiff, RequestId, RoomId};
use core_api::{ExtrasEvt, RoomsEvt, SessionEvt};
use iced::Element;
use ui::app::accounts::AccountKey;
use ui::app::{App, Message, Screen};
use ui::screens::call::CallMessage;
use ui::screens::extras::Message as ExtrasMessage;
use ui::screens::extras::themes;
use ui::screens::extras::themes::editor::{Message as Edit, Slot};
use ui::screens::room_list::Message as RoomListMessage;
use ui::screens::shell::Message as ShellMessage;
use ui::screens::user_settings::{Message as SettingsMessage, Section};
use ui::theme::Variant;
use ui::theme::custom::recipe::Part;
use ui::widgets::colour_picker::Event as Picked;

use crate::fixtures::extras as extras_fixtures;
use crate::fixtures::screens::{
    auth, right_panel, room, room_list, shell as shell_fixtures, spaces,
};
use crate::registry::{Page, PageMsg, PageView};

/// The display name of the signed-in user, in the user menu.
const OWN_NAME: &str = "Alice Martin";

/// The page, with fixtures `default` (the shell: spaces, room list, the joined room open with its
/// timeline and composer), `right_panel` (the same, with the right panel open on room info),
/// `settings` (the same, with the user settings dialog open), `quick_switcher` (the quick switcher
/// open over the shell) and `call_lobby` (the same, with the pre-join call lobby of the open room,
/// as the app's room pane draws it). The fixtures `glass`, `glass_user_menu`, `oled` and
/// `tokyo-night` are the same shell with that bundled theme applied through the Themes mod, as
/// the app applies it (its tokens stacked over the appearance, with its backdrop behind the shell).
/// `settings_appearance` has the Appearance tab open; `theme_editor` has the theme editor open on a
/// copy of Tokyo Night, `theme_editor_bright` and `theme_editor_dark` with a very bright and a very
/// dark draft.
pub fn page() -> Page {
    Page {
        name: "app",
        fixtures: &[
            "default",
            "right_panel",
            "settings",
            "quick_switcher",
            "call_lobby",
            "glass",
            "glass_user_menu",
            "oled",
            "tokyo-night",
            "settings_appearance",
            "theme_editor",
            "theme_editor_bright",
            "theme_editor_dark",
        ],
        build,
    }
}

/// The bundled theme a fixture applies, by its stored ID, `None` for a fixture without a theme.
fn applied_theme(fixture: &str) -> Option<&'static str> {
    match fixture {
        "glass" | "glass_user_menu" => Some("bundled:vibrant-glass"),
        "oled" => Some("bundled:oled"),
        "tokyo-night" | "theme_editor" | "settings_appearance" => Some("bundled:tokyo-night"),
        _ => None,
    }
}

fn build(fixture: &str) -> Box<dyn PageView> {
    build_in(fixture, crate::harness::viewport())
}

/// [`build`] in a window `window` big: the side panes fit it.
fn app_in(fixture: &str, window: iced::Size) -> AppPage {
    // Building the app writes the process-wide streamer flag (its updates sync it), so the build
    // holds the render lock too: no render of another test sees the flag mid-way.
    let _serial = crate::harness::serial();
    let dark = !ui::theme::colour::is_light(ui::theme::active().colors.bg_canvas_default);
    let (handle, endpoint) = CoreHandle::channel();
    let mut app = App::new(Some(handle));
    app.screen = Screen::Shell;
    // The window the shot is taken in (`--size`), so window-relative layout (the settings
    // dialog) is drawn as in a real window of that size.
    let _ = app.update(Message::WindowResized(window, false));
    // The session: the account, its display name, the sync and the crypto state.
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Session(SessionEvt::Restored {
            request: RequestId::next(),
            account: auth::account(),
        }),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Session(SessionEvt::OwnProfile {
            request: RequestId::next(),
            display_name: Some(OWN_NAME.to_owned()),
            avatar: None,
        }),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Rooms(RoomsEvt::SyncState(shell_fixtures::sync(fixture))),
    ));
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Crypto(CryptoEvt::Status(shell_fixtures::crypto(fixture))),
    ));
    // The features, as the core answers them: until this answer the app hides the names (the
    // streamer mode is assumed on), so it is always delivered. The default mods are on, and the
    // Themes feature too when the fixture applies a bundled theme.
    let mut enabled = extras_fixtures::default_on();
    if applied_theme(fixture).is_some() {
        enabled.extend(extras_fixtures::themes_on());
    }
    let enabled = enabled.into_iter().collect();
    let _ = app.update(Message::Core(
        AccountKey::FIRST,
        Event::Extras(ExtrasEvt::Features {
            request: None,
            enabled,
        }),
    ));
    // The Themes mod, when the fixture applies a bundled theme: the list with the theme enabled.
    // The app then stacks it over its tokens and draws its backdrop.
    if let Some(theme) = applied_theme(fixture) {
        let _ = app.update(Message::Core(
            AccountKey::FIRST,
            Event::Extras(ExtrasEvt::Themes {
                request: None,
                themes: extras_fixtures::bundled_theme_on(theme),
            }),
        ));
    }
    // The lists: the space bar, then the room list, which also lists the room that is open.
    app.spaces.on_spaces(ListDiff::Reset(spaces::spaces(false)));
    // The fixture's invite to "Design review" is the room the page opens: the list shows it once.
    let mut rooms = room_list::rooms("default");
    rooms.retain(|room| room.membership != Membership::Invited);
    rooms.push(room::joined_room());
    let _ = app.room_list.on_diff(ListDiff::Reset(rooms));
    // The row click of the room list: the app opens the room and gives the right panel its summary.
    let _ = app.update(Message::RoomList(RoomListMessage::Open(RoomId::from(
        room::ROOM_ID,
    ))));
    let _ = app.room.on_diff(ListDiff::Reset(room::timeline()));
    let _ = app.update(Message::MembersDiff(
        RoomId::from(room::ROOM_ID),
        ListDiff::Reset(right_panel::members()),
    ));
    match fixture {
        "right_panel" => {
            let _ = app.update(Message::Shell(ShellMessage::ToggleRightPanel));
        }
        "settings" => {
            let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
        }
        "quick_switcher" => {
            let _ = app.update(Message::OpenQuickSwitcher);
        }
        "settings_appearance" => {
            let _ = app.update(Message::Shell(ShellMessage::OpenSettings));
            let _ = app.update(Message::UserSettings(SettingsMessage::Select(
                Section::Appearance,
            )));
        }
        "theme_editor" => edit_theme(&mut app, None, dark),
        "theme_editor_bright" => edit_theme(&mut app, Some("ffee00"), dark),
        "theme_editor_dark" => edit_theme(&mut app, Some("050008"), dark),
        "glass_user_menu" => {
            let _ = app.update(Message::Shell(ShellMessage::UserMenu(true)));
        }
        "call_lobby" => {
            let _ = app.update(Message::CallView(
                RoomId::from(room::ROOM_ID),
                CallMessage::OpenLobby(CallIntent::Audio),
            ));
        }
        _ => {}
    }
    AppPage {
        app,
        // Kept alive, so that the commands of the app are queued, not refused.
        _endpoint: endpoint,
    }
}

/// Opens the theme editor as the Appearance tab does, and types a background, if any.
fn edit_theme(app: &mut App, background: Option<&str>, dark: bool) {
    let variant = if dark { Variant::Dark } else { Variant::Light };
    let _ = app.update(Message::SystemTheme(variant));
    let mut messages = vec![themes::Message::Customise];
    if let Some(code) = background {
        let code = ThemeText(code.to_owned());
        messages.push(themes::Message::Editor(Edit::Pick(Slot::Part(
            Part::Background,
        ))));
        messages.push(themes::Message::Editor(Edit::Picker(Picked::Typed(code))));
    }
    for message in messages {
        let _ = app.update(Message::Extras(ExtrasMessage::Themes(message)));
    }
}

/// [`build`] in a window `window` big, boxed as a gallery page.
fn build_in(fixture: &str, window: iced::Size) -> Box<dyn PageView> {
    Box::new(app_in(fixture, window))
}

/// The page: the composed app. Its own messages are the app's messages.
struct AppPage {
    app: App,
    _endpoint: CoreEndpoint,
}

impl PageView for AppPage {
    fn view(&self) -> Element<'_, PageMsg> {
        self.app.view().map(PageMsg::new)
    }

    /// Applies an app message. The task it returns is not run (the gallery has no runtime).
    fn update(&mut self, msg: &PageMsg) {
        let Some(message) = msg.downcast::<Message>() else {
            return;
        };
        let _ = self.app.update(message.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness;

    /// The last message of the timeline fixture: the bottom of the room view.
    const BODY: &str = "Will do. Anything else for the review?";

    fn dump(fixture: &str) -> String {
        let mut page = build(fixture);
        harness::transcript_capped(page.as_mut(), None, 0).expect("dump")
    }

    /// [`dump`] in a window `window` big.
    fn dump_in(fixture: &str, window: iced::Size) -> String {
        let mut page = build_in(fixture, window);
        harness::transcript_in(page.as_mut(), window).expect("dump")
    }

    #[test]
    fn every_fixture_renders() {
        for fixture in page().fixtures {
            let out = dump(fixture);
            assert!(
                out.contains("Team Lattice"),
                "{fixture} has no room list:\n{out}"
            );
            assert!(
                out.contains(room::ROOM_NAME),
                "{fixture} has no open room:\n{out}"
            );
            assert!(out.contains(BODY), "{fixture} has no timeline:\n{out}");
        }
    }

    /// Text only the room info page of the right panel draws. ("Room info" itself is also the
    /// label of the header button, drawn with the panel closed.)
    const ROOM_INFO_ONLY: &str = "Pinned messages";

    /// Text only the user settings dialog draws: the sections of the closed shell do not show it.
    const SETTINGS_ONLY: &str = "Voice & Video";

    #[test]
    fn default_has_the_right_panel_closed() {
        let out = dump("default");
        assert!(!out.contains(ROOM_INFO_ONLY), "{out}");
        assert!(!out.contains(SETTINGS_ONLY), "{out}");
    }

    /// The bounds `[x,y WxH]` at the end of a dumped line, when it has one.
    fn line_bounds(line: &str) -> Option<(f32, f32, f32, f32)> {
        let start = line.rfind('[')?;
        let end = line[start..].find(']')? + start;
        let (xy, wh) = line[start + 1..end].split_once(' ')?;
        let (x, y) = xy.split_once(',')?;
        let (w, h) = wh.split_once('x')?;
        Some((
            x.parse().ok()?,
            y.parse().ok()?,
            w.parse().ok()?,
            h.parse().ok()?,
        ))
    }

    /// At 700 px the composer placeholder is ellipsized to the field's width instead of
    /// wrapping under its one-line height: its text bounds stay inside the window.
    #[test]
    fn composer_placeholder_fits_the_narrow_window() {
        let window = iced::Size::new(700.0, 800.0);
        let out = dump_in("default", window);

        let line = out
            .lines()
            .find_map(|line| {
                let line = line.trim_start();
                line.strip_prefix("text \"Send a message\u{2026}\"")
                    .map(|rest| (line, rest))
            })
            .unwrap_or_else(|| panic!("the composer placeholder is missing:\n{out}"));
        let (x, y, width, height) = line_bounds(line.1).expect("placeholder bounds");
        assert!(x >= 0.0 && y >= 0.0, "{}", line.0);
        assert!(
            x + width <= window.width,
            "placeholder overflows the window: {}",
            line.0
        );
        assert!(width > 0.0 && height > 0.0, "{}", line.0);
    }

    #[test]
    fn right_panel_shows_room_info() {
        // At the default 800 px the shell gives the panel's room to the room pane, so this fixture
        // is drawn in a wider window, where the panel fits.
        let out = dump_in("right_panel", iced::Size::new(1200.0, 800.0));
        assert!(out.contains("Room info"), "{out}");
        assert!(out.contains(ROOM_INFO_ONLY), "{out}");
    }

    #[test]
    fn settings_opens_the_user_settings() {
        let out = dump("settings");
        assert!(out.contains(SETTINGS_ONLY), "{out}");
        assert!(out.contains("Deactivate account"), "{out}");
    }

    #[test]
    fn quick_switcher_opens_over_the_shell() {
        let out = dump("quick_switcher");
        assert!(out.contains("Quick switcher"), "{out}");
        assert!(out.contains("Search for"), "{out}");
        let out = dump_in("quick_switcher", iced::Size::new(600.0, 420.0));
        assert!(out.contains("Quick switcher"), "{out}");
    }

    #[test]
    fn glass_user_menu_opens_the_account_menu() {
        let out = dump("glass_user_menu");
        assert!(out.contains("All settings"), "{out}");
    }

    /// An image event of the fixture room, for the lightbox test.
    fn image_item() -> core_api::timeline::TimelineItem {
        use core_api::media::MediaRef;
        use core_api::timeline::{
            EventItem, EventKey, ImageInfo, MessageContent, MessageKind, TimelineContent,
            TimelineItem, TimelineItemId, TimelineItemKind,
        };
        use core_api::{EventId, MxcUri, UserId};
        TimelineItem {
            id: TimelineItemId("image".to_owned()),
            kind: TimelineItemKind::Event(Box::new(EventItem {
                key: EventKey::Remote(EventId::from("$image")),
                sender: UserId::from("@alice:lattice.test"),
                sender_name: Some("Alice".to_owned()),
                sender_avatar: None,
                timestamp_ms: 1_800_000_000_000,
                is_own: false,
                content: TimelineContent::Message(MessageContent {
                    mentions_room: false,
                    body: "photo.png".to_owned(),
                    formatted_html: None,
                    kind: MessageKind::Image(ImageInfo {
                        source: MediaRef {
                            uri: MxcUri::from("mxc://example.org/photo"),
                            source_json: "{}".to_owned(),
                        },
                        thumbnail: None,
                        width: Some(640),
                        height: Some(480),
                        blurhash: None,
                        mimetype: Some("image/png".to_owned()),
                        is_animated: None,
                    }),
                }),
                reactions: Vec::new(),
                read_by: Vec::new(),
                send_state: None,
                edited: false,
                in_reply_to: None,
                thread_root: None,
                thread_summary: None,
                shield: None,
                can_edit: false,
                can_reply: true,
                redaction_pending: false,
                redaction: None,
            })),
        }
    }

    /// The scrollable at `bounds`, and its vertical offset, in the current widget tree.
    fn timeline_offset(
        session: &mut harness::TestSession,
        page: &mut AppPage,
        bounds: iced::Rectangle,
    ) -> f32 {
        session
            .nodes(page)
            .into_iter()
            .find(|node| node.kind == ui::drive::dump::Kind::Scrollable && node.bounds == bounds)
            .and_then(|node| node.offset)
            .map(|offset| offset.y)
            .expect("the timeline scrollable is in the tree")
    }

    #[test]
    fn opening_overlays_keeps_the_timeline_scroll_offset() {
        let size = iced::Size::new(800.0, 600.0);
        let mut page = app_in("default", size);
        let mut session = harness::TestSession::new(size).expect("session");
        // The image at the end of the timeline, so the lightbox can be opened from its tile.
        let _ = page.app.update(Message::TimelineDiff(
            RoomId::from(room::ROOM_ID),
            ListDiff::PushBack(image_item()),
        ));
        // Point at the room pane and scroll its timeline away from its initial offset.
        let centre = iced::Point::new(600.0, 300.0);
        for message in session.dispatch(
            &page,
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: centre }),
        ) {
            page.update(&message);
        }
        for message in session.dispatch(
            &page,
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: -10.0 },
            }),
        ) {
            page.update(&message);
        }
        let scrollable = session
            .nodes(&mut page)
            .into_iter()
            .find(|node| {
                node.kind == ui::drive::dump::Kind::Scrollable
                    && node.offset.is_some_and(|offset| offset.y > 0.0)
            })
            .expect("the room timeline is scrollable and scrolled");
        let bounds = scrollable.bounds;
        let before = scrollable.offset.expect("offset").y;
        assert!(before > 0.0, "timeline offset is {before}");

        // Opening Settings and closing it keeps the timeline where it was.
        page.update(&PageMsg::new(Message::Shell(ShellMessage::OpenSettings)));
        let opened = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(opened, before, "timeline moved when Settings opened");
        // A wheel on the modal scrim, outside the dialog box, does not reach the timeline.
        let scrim_point = iced::Point::new(780.0, 300.0);
        for message in session.dispatch(
            &page,
            iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: scrim_point,
            }),
        ) {
            page.update(&message);
        }
        for message in session.dispatch(
            &page,
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 10.0 },
            }),
        ) {
            page.update(&message);
        }
        let wheeled = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(
            wheeled, before,
            "a wheel on the modal scrim scrolled the timeline"
        );
        page.update(&PageMsg::new(Message::CloseOverlay));
        let closed = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(closed, before, "timeline moved when Settings closed");

        // The lightbox, opened from the image tile, does the same; a wheel over it does not
        // scroll the timeline behind it.
        page.update(&PageMsg::new(Message::Room(
            ui::screens::room::Message::Tile(ui::screens::room::tiles::Message::OpenImage(
                core_api::timeline::EventKey::Remote(core_api::EventId::from("$image")),
            )),
        )));
        let opened = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(opened, before, "timeline moved when the lightbox opened");
        for message in session.dispatch(
            &page,
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 10.0 },
            }),
        ) {
            page.update(&message);
        }
        let wheeled = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(
            wheeled, before,
            "a wheel over the lightbox scrolled the timeline"
        );
        page.update(&PageMsg::new(Message::CloseOverlay));
        let closed = timeline_offset(&mut session, &mut page, bounds);
        assert_eq!(closed, before, "timeline moved when the lightbox closed");
    }
}

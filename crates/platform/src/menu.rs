//! Application menu: the macOS menu bar (the app menu, Edit, View, Window, Help) with the
//! standard accelerators. Behaviour follows Element Desktop (`apps/desktop/src/vectormenu.ts`).
//! Element has no menu bar on Windows and Linux, so none is installed there.
//!
//! Labels are not literals here: the caller passes the translated [`MenuLabels`]. The app menu
//! title is the app name ([`brand::APP_NAME`]), and predefined items take the OS labels.
//!
//! The plain data ([`MenuAction`], [`MenuSpec`], [`app_menu_spec`], [`action_for_id`],
//! [`handle_menu_event`]) is always compiled and tested. The muda menu ([`AppMenu`]) is behind
//! the `tray` feature, which is the feature that pulls in muda.
//!
//! One menu event handler for the whole app. muda keeps only the FIRST global `MenuEvent`
//! handler: a later `MenuEvent::set_event_handler` call is ignored. The tray also sends menu
//! events, so the app installs ONE handler with [`install_event_handlers`], the only caller of
//! `set_event_handler`. It routes each id with [`route`]: `menu.*` ids go to the app menu, the
//! tray's own ids go to the tray. [`AppMenu::new`] installs nothing.
//!
//! Platform use: [`AppMenu`] is for macOS only. Do not build it on Linux before `gtk::init` on
//! that thread, since muda's Linux backend builds GTK widgets. winit installs its default menu
//! when the app finishes launching, so either call [`AppMenu::install_macos`] after the event
//! loop has started (first `resumed`), or create the event loop with `with_default_menu(false)`.
//!
//! Edit items: Undo, Redo, Cut, Copy, Paste and Select All are predefined items that rely on the
//! responder chain. winit may not implement all of these responders: check on a macOS runner
//! that each one works in the text fields.
//!
//! Not verified: the macOS path ([`AppMenu::install_macos`] and the Window and Help submenu
//! registration) was written without a macOS toolchain and has not been compiled or run.
//! The muda construction ([`AppMenu::new`]) is not run by the tests either: muda's Linux backend
//! builds GTK widgets, and the tests do not start GTK.

use std::sync::Arc;

use brand::APP_NAME;
#[cfg(feature = "tray")]
use lattice_core::ports::PortError;
#[cfg(feature = "tray")]
use muda::accelerator::Accelerator;

use crate::tray::TrayEvent;

/// Actions the app can honour from the menu. Roles the OS handles itself (cut, copy, paste,
/// minimise, ...) are [`Predef`] items and produce no action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// The Zoom In item of the View menu.
    ZoomIn,
    /// The Zoom Out item of the View menu.
    ZoomOut,
    /// The Actual Size item of the View menu.
    ZoomReset,
    /// The Toggle Full Screen item of the View menu.
    ToggleFullscreen,
    /// The Preferences item of the app menu.
    ShowSettings,
    /// The Quit item of the app menu. The glue must quit unconditionally, bypassing the close
    /// policy (`CloseAction::Hide`), with the same shutdown as `TrayEvent::Quit`.
    Quit,
}

/// Receives the [`MenuAction`]s chosen in the menu. Called from the OS event thread.
pub type MenuCallback = Arc<dyn Fn(MenuAction) + Send + Sync>;

/// Items the OS implements itself (muda predefined items). Their labels come from the OS,
/// so they are localised by the OS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predef {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimise,
    CloseWindow,
}

/// One line of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    /// An item that sends a [`MenuAction`]. `accelerator` is in muda syntax, for example
    /// `"CmdOrCtrl+Q"`; every action has one. `label` is already translated.
    Action {
        id: &'static str,
        label: String,
        accelerator: &'static str,
        action: MenuAction,
    },
    /// An item the OS handles itself.
    Predefined(Predef),
    /// A separator line.
    Separator,
}

/// One top-level menu of the menu bar: its title and its entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuSpec {
    pub title: String,
    pub entries: Vec<MenuEntry>,
}

/// The translated labels of the menu bar, supplied by the caller. The app menu title is not
/// here: it is the app name. Predefined items have no label here either: the OS names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuLabels {
    pub edit: String,
    pub view: String,
    pub window: String,
    pub help: String,
    pub preferences: String,
    pub zoom_in: String,
    pub zoom_out: String,
    pub actual_size: String,
    pub toggle_fullscreen: String,
    pub quit: String,
}

#[cfg(test)]
impl MenuLabels {
    /// English labels, for tests only.
    pub(crate) fn english() -> Self {
        Self {
            edit: "Edit".to_owned(),
            view: "View".to_owned(),
            window: "Window".to_owned(),
            help: "Help".to_owned(),
            preferences: "Preferences…".to_owned(),
            zoom_in: "Zoom In".to_owned(),
            zoom_out: "Zoom Out".to_owned(),
            actual_size: "Actual Size".to_owned(),
            toggle_fullscreen: "Toggle Full Screen".to_owned(),
            quit: "Quit".to_owned(),
        }
    }
}

const ID_ZOOM_IN: &str = "menu.zoom-in";
const ID_ZOOM_OUT: &str = "menu.zoom-out";
const ID_ZOOM_RESET: &str = "menu.zoom-reset";
const ID_TOGGLE_FULLSCREEN: &str = "menu.toggle-fullscreen";
const ID_SHOW_SETTINGS: &str = "menu.show-settings";
const ID_QUIT: &str = "menu.quit";

// muda 0.21 has no "Plus" key name, so zoom in is on "=" (the key that Cmd+Plus uses).
const ACCEL_ZOOM_IN: &str = "CmdOrCtrl+=";
const ACCEL_ZOOM_OUT: &str = "CmdOrCtrl+-";
const ACCEL_ZOOM_RESET: &str = "CmdOrCtrl+0";
const ACCEL_TOGGLE_FULLSCREEN: &str = "Ctrl+Cmd+F";
const ACCEL_SHOW_SETTINGS: &str = "CmdOrCtrl+,";
const ACCEL_QUIT: &str = "CmdOrCtrl+Q";

/// The menu bar, in order: the app menu (titled with the app name), Edit, View, Window, Help.
/// Help has no entry yet: Element's "Help" link needs an action the app does not have.
pub fn app_menu_spec(labels: &MenuLabels) -> Vec<MenuSpec> {
    vec![
        MenuSpec {
            title: APP_NAME.to_owned(),
            entries: vec![
                MenuEntry::Predefined(Predef::About),
                MenuEntry::Separator,
                MenuEntry::Action {
                    id: ID_SHOW_SETTINGS,
                    label: labels.preferences.clone(),
                    accelerator: ACCEL_SHOW_SETTINGS,
                    action: MenuAction::ShowSettings,
                },
                MenuEntry::Separator,
                MenuEntry::Predefined(Predef::Services),
                MenuEntry::Separator,
                MenuEntry::Predefined(Predef::Hide),
                MenuEntry::Predefined(Predef::HideOthers),
                MenuEntry::Predefined(Predef::ShowAll),
                MenuEntry::Separator,
                // Quit is an app action (not the predefined role), so the glue can quit
                // unconditionally: see MenuAction::Quit.
                MenuEntry::Action {
                    id: ID_QUIT,
                    label: labels.quit.clone(),
                    accelerator: ACCEL_QUIT,
                    action: MenuAction::Quit,
                },
            ],
        },
        MenuSpec {
            title: labels.edit.clone(),
            entries: vec![
                MenuEntry::Predefined(Predef::Undo),
                MenuEntry::Predefined(Predef::Redo),
                MenuEntry::Separator,
                MenuEntry::Predefined(Predef::Cut),
                MenuEntry::Predefined(Predef::Copy),
                MenuEntry::Predefined(Predef::Paste),
                MenuEntry::Predefined(Predef::SelectAll),
            ],
        },
        MenuSpec {
            title: labels.view.clone(),
            entries: vec![
                MenuEntry::Action {
                    id: ID_ZOOM_IN,
                    label: labels.zoom_in.clone(),
                    accelerator: ACCEL_ZOOM_IN,
                    action: MenuAction::ZoomIn,
                },
                MenuEntry::Action {
                    id: ID_ZOOM_OUT,
                    label: labels.zoom_out.clone(),
                    accelerator: ACCEL_ZOOM_OUT,
                    action: MenuAction::ZoomOut,
                },
                MenuEntry::Action {
                    id: ID_ZOOM_RESET,
                    label: labels.actual_size.clone(),
                    accelerator: ACCEL_ZOOM_RESET,
                    action: MenuAction::ZoomReset,
                },
                MenuEntry::Separator,
                MenuEntry::Action {
                    id: ID_TOGGLE_FULLSCREEN,
                    label: labels.toggle_fullscreen.clone(),
                    accelerator: ACCEL_TOGGLE_FULLSCREEN,
                    action: MenuAction::ToggleFullscreen,
                },
            ],
        },
        MenuSpec {
            title: labels.window.clone(),
            entries: vec![
                MenuEntry::Predefined(Predef::Minimise),
                MenuEntry::Predefined(Predef::CloseWindow),
            ],
        },
        // Open choice: Help is empty. Element's "Help" link needs a help URL and an action the
        // app does not have yet.
        MenuSpec {
            title: labels.help.clone(),
            entries: vec![],
        },
    ]
}

/// Returns the action sent for a menu item id, or `None` for ids that are not app actions
/// (predefined items have no id here).
pub fn action_for_id(id: &str) -> Option<MenuAction> {
    match id {
        ID_ZOOM_IN => Some(MenuAction::ZoomIn),
        ID_ZOOM_OUT => Some(MenuAction::ZoomOut),
        ID_ZOOM_RESET => Some(MenuAction::ZoomReset),
        ID_TOGGLE_FULLSCREEN => Some(MenuAction::ToggleFullscreen),
        ID_SHOW_SETTINGS => Some(MenuAction::ShowSettings),
        ID_QUIT => Some(MenuAction::Quit),
        _ => None,
    }
}

/// Forwards a menu event id to `callback` as an action. Unknown ids are ignored.
pub fn handle_menu_event(callback: &MenuCallback, id: &str) {
    if let Some(action) = action_for_id(id) {
        callback(action);
    }
}

/// Where a menu event id goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// An app menu item.
    Menu(MenuAction),
    /// A tray item, see `tray::event_for_menu_id`.
    Tray(TrayEvent),
    /// Neither: the id is ignored.
    None,
}

/// Prefix of every app menu item id. Any other id is offered to the tray.
const MENU_ID_PREFIX: &str = "menu.";

/// Routes a menu event id: `menu.*` ids are app actions, any other id is offered to the tray.
pub fn route(id: &str) -> Route {
    if id.starts_with(MENU_ID_PREFIX) {
        return action_for_id(id).map_or(Route::None, Route::Menu);
    }
    crate::tray::event_for_menu_id(id).map_or(Route::None, Route::Tray)
}

/// Installs the app's one global `MenuEvent` handler: menu ids go to `on_menu` (through
/// [`route`]), tray ids go to `on_tray`. Call it once, after the event loop has started. muda
/// keeps only the first handler, so later calls are ignored.
#[cfg(feature = "tray")]
pub fn install_event_handlers(on_menu: MenuCallback, on_tray: crate::tray::TrayCallback) {
    muda::MenuEvent::set_event_handler(Some(move |event: muda::MenuEvent| {
        match route(event.id().0.as_str()) {
            Route::Menu(action) => on_menu(action),
            Route::Tray(tray_event) => on_tray(tray_event),
            Route::None => {}
        }
    }));
}

/// The application menu bar as muda items, for macOS only.
///
/// Build and install it on the main thread: muda and AppKit require it, and muda's types are not
/// `Send`. Keep the value alive for the whole process lifetime; do not drop it after
/// [`AppMenu::install_macos`].
#[cfg(feature = "tray")]
pub struct AppMenu {
    menu: muda::Menu,
    /// Titles of the Window and Help submenus, to find them when the menu is installed.
    window_title: String,
    help_title: String,
}

#[cfg(feature = "tray")]
impl AppMenu {
    /// Builds the menu from [`app_menu_spec`] with the caller's `labels`. macOS only: on Linux
    /// this must not run before `gtk::init` on the same thread, since muda's Linux backend builds
    /// GTK widgets. Installs no event handler, see [`install_event_handlers`].
    pub fn new(labels: &MenuLabels) -> Result<AppMenu, PortError> {
        let menu = muda::Menu::new();
        for spec in app_menu_spec(labels) {
            let submenu = muda::Submenu::new(spec.title.as_str(), true);
            for entry in &spec.entries {
                append_entry(&submenu, entry)?;
            }
            menu.append(&submenu).map_err(menu_error)?;
        }
        Ok(AppMenu {
            menu,
            window_title: labels.window.clone(),
            help_title: labels.help.clone(),
        })
    }

    /// Installs the menu as the macOS menu bar, replacing winit's default menu. Call it after
    /// the event loop has launched (in the first `resumed`), because winit installs its default
    /// menu when the app finishes launching. Otherwise create the event loop with
    /// `with_default_menu(false)`. Does nothing on other OSes, which have no menu bar here.
    /// Main thread only.
    pub fn install_macos(&self) -> Result<(), PortError> {
        install_nsapp(&self.menu, &self.window_title, &self.help_title);
        Ok(())
    }
}

/// Appends one entry to `submenu`.
#[cfg(feature = "tray")]
fn append_entry(submenu: &muda::Submenu, entry: &MenuEntry) -> Result<(), PortError> {
    let appended = match entry {
        MenuEntry::Separator => submenu.append(&muda::PredefinedMenuItem::separator()),
        MenuEntry::Predefined(predef) => submenu.append(&predefined_item(*predef)),
        MenuEntry::Action {
            id,
            label,
            accelerator,
            ..
        } => {
            let parsed = accelerator.parse::<Accelerator>().map_err(|err| {
                PortError::Failed(format!("invalid accelerator \"{accelerator}\": {err}"))
            })?;
            submenu.append(&muda::MenuItem::with_id(
                *id,
                label.as_str(),
                true,
                Some(parsed),
            ))
        }
    };
    appended.map_err(menu_error)
}

/// The muda item for an OS-handled entry. Labels are the OS defaults (`None`).
#[cfg(feature = "tray")]
fn predefined_item(predef: Predef) -> muda::PredefinedMenuItem {
    use muda::PredefinedMenuItem as Item;
    match predef {
        Predef::About => Item::about(None, None),
        Predef::Services => Item::services(None),
        Predef::Hide => Item::hide(None),
        Predef::HideOthers => Item::hide_others(None),
        Predef::ShowAll => Item::show_all(None),
        Predef::Undo => Item::undo(None),
        Predef::Redo => Item::redo(None),
        Predef::Cut => Item::cut(None),
        Predef::Copy => Item::copy(None),
        Predef::Paste => Item::paste(None),
        Predef::SelectAll => Item::select_all(None),
        Predef::Minimise => Item::minimize(None),
        Predef::CloseWindow => Item::close_window(None),
    }
}

#[cfg(feature = "tray")]
fn menu_error(err: muda::Error) -> PortError {
    PortError::Failed(format!("cannot build the application menu: {err}"))
}

/// Puts `menu` in the macOS menu bar, then marks the Window and Help submenus (found by their
/// titles, which the caller translated) so that macOS treats them as its own (Help gets the
/// search field). The marking must come after `init_for_nsapp`.
#[cfg(all(feature = "tray", target_os = "macos"))]
fn install_nsapp(menu: &muda::Menu, window_title: &str, help_title: &str) {
    menu.init_for_nsapp();
    for item in menu.items() {
        if let muda::MenuItemKind::Submenu(submenu) = item {
            let text = submenu.text();
            if text == window_title {
                submenu.set_as_windows_menu_for_nsapp();
            } else if text == help_title {
                submenu.set_as_help_menu_for_nsapp();
            }
        }
    }
}

/// Other OSes have no menu bar: nothing to install.
#[cfg(all(feature = "tray", not(target_os = "macos")))]
fn install_nsapp(_menu: &muda::Menu, _window_title: &str, _help_title: &str) {}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::PoisonError;

    use super::*;

    const ALL_ACTIONS: [MenuAction; 6] = [
        MenuAction::ZoomIn,
        MenuAction::ZoomOut,
        MenuAction::ZoomReset,
        MenuAction::ToggleFullscreen,
        MenuAction::ShowSettings,
        MenuAction::Quit,
    ];

    /// The spec with English labels.
    fn english_spec() -> Vec<MenuSpec> {
        app_menu_spec(&MenuLabels::english())
    }

    /// Index of `action` in [`ALL_ACTIONS`]. Exhaustive on purpose: a new variant does not
    /// compile here until it is added to the list.
    fn position(action: MenuAction) -> usize {
        match action {
            MenuAction::ZoomIn => 0,
            MenuAction::ZoomOut => 1,
            MenuAction::ZoomReset => 2,
            MenuAction::ToggleFullscreen => 3,
            MenuAction::ShowSettings => 4,
            MenuAction::Quit => 5,
        }
    }

    #[test]
    fn all_actions_lists_every_variant_in_place() {
        for (index, action) in ALL_ACTIONS.iter().enumerate() {
            assert_eq!(position(*action), index, "{action:?} is misplaced");
        }
    }

    #[test]
    fn route_sends_menu_ids_to_the_app_and_tray_ids_to_the_tray() {
        assert_eq!(route(ID_ZOOM_IN), Route::Menu(MenuAction::ZoomIn));
        assert_eq!(route(ID_QUIT), Route::Menu(MenuAction::Quit));
        assert_eq!(route("menu.unknown"), Route::None);
        assert_eq!(
            route(crate::tray::MENU_ID_TOGGLE),
            Route::Tray(TrayEvent::ToggleWindow)
        );
        assert_eq!(
            route(crate::tray::MENU_ID_QUIT),
            Route::Tray(TrayEvent::Quit)
        );
        assert_eq!(route("unknown.id"), Route::None);
        assert_eq!(route(""), Route::None);
    }

    /// Every `Action` entry of the spec, as (id, accelerator, action), in menu order.
    fn actions_in_spec() -> Vec<(&'static str, &'static str, MenuAction)> {
        english_spec()
            .iter()
            .flat_map(|menu| menu.entries.iter())
            .filter_map(|entry| match *entry {
                MenuEntry::Action {
                    id,
                    accelerator,
                    action,
                    ..
                } => Some((id, accelerator, action)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn menus_are_in_macos_order() {
        let labels = MenuLabels::english();
        let titles: Vec<String> = english_spec().into_iter().map(|menu| menu.title).collect();
        assert_eq!(
            titles,
            [
                APP_NAME.to_owned(),
                labels.edit,
                labels.view,
                labels.window,
                labels.help,
            ]
        );
    }

    #[test]
    fn custom_labels_appear_in_the_spec() {
        let labels = MenuLabels {
            edit: "x-edit".to_owned(),
            view: "x-view".to_owned(),
            window: "x-window".to_owned(),
            help: "x-help".to_owned(),
            preferences: "x-preferences".to_owned(),
            zoom_in: "x-zoom_in".to_owned(),
            zoom_out: "x-zoom_out".to_owned(),
            actual_size: "x-actual_size".to_owned(),
            toggle_fullscreen: "x-toggle_fullscreen".to_owned(),
            quit: "x-quit".to_owned(),
        };
        let menus = app_menu_spec(&labels);
        let titles: Vec<&str> = menus.iter().map(|menu| menu.title.as_str()).collect();
        assert_eq!(titles, [APP_NAME, "x-edit", "x-view", "x-window", "x-help"]);
        let action_labels: Vec<&str> = menus
            .iter()
            .flat_map(|menu| menu.entries.iter())
            .filter_map(|entry| match entry {
                MenuEntry::Action { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            action_labels,
            [
                "x-preferences",
                "x-quit",
                "x-zoom_in",
                "x-zoom_out",
                "x-actual_size",
                "x-toggle_fullscreen",
            ]
        );
    }

    #[test]
    fn action_ids_are_unique() {
        let actions = actions_in_spec();
        let mut ids: Vec<&str> = actions.iter().map(|(id, _, _)| *id).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), count);
        assert_eq!(count, ALL_ACTIONS.len());
    }

    #[test]
    fn every_action_has_label_accelerator_and_id() {
        for menu in english_spec() {
            for entry in &menu.entries {
                if let MenuEntry::Action {
                    id,
                    label,
                    accelerator,
                    ..
                } = entry
                {
                    assert!(!id.is_empty(), "empty id in {}", menu.title);
                    assert!(!label.is_empty(), "empty label for {id}");
                    assert!(!accelerator.is_empty(), "no accelerator for {id}");
                }
            }
        }
    }

    #[test]
    fn every_action_is_in_the_spec_and_maps_back_to_its_id() {
        let actions = actions_in_spec();
        for action in ALL_ACTIONS {
            let found = actions.iter().find(|(_, _, a)| *a == action);
            assert!(found.is_some(), "{action:?} is not in the spec");
            if let Some((id, _, _)) = found {
                assert_eq!(action_for_id(id), Some(action));
            }
        }
    }

    #[test]
    fn zoom_shortcuts_exist() {
        let actions = actions_in_spec();
        let accel = |wanted: MenuAction| {
            actions
                .iter()
                .find(|(_, _, a)| *a == wanted)
                .map(|(_, accelerator, _)| *accelerator)
        };
        assert_eq!(accel(MenuAction::ZoomIn), Some("CmdOrCtrl+="));
        assert_eq!(accel(MenuAction::ZoomOut), Some("CmdOrCtrl+-"));
        assert_eq!(accel(MenuAction::ZoomReset), Some("CmdOrCtrl+0"));
        assert_eq!(accel(MenuAction::ToggleFullscreen), Some("Ctrl+Cmd+F"));
    }

    #[test]
    fn app_menu_has_settings_and_quit() {
        let menus = english_spec();
        let app = &menus[0];
        assert_eq!(app.title, APP_NAME);
        let has = |wanted: MenuAction, accel: &str| {
            app.entries.iter().any(|entry| {
                matches!(
                    entry,
                    MenuEntry::Action { accelerator, action, .. }
                        if *action == wanted && *accelerator == accel
                )
            })
        };
        assert!(has(MenuAction::ShowSettings, "CmdOrCtrl+,"));
        assert!(has(MenuAction::Quit, "CmdOrCtrl+Q"));
    }

    #[test]
    fn edit_window_and_help_have_no_actions() {
        let labels = MenuLabels::english();
        let titles = [
            labels.edit.as_str(),
            labels.window.as_str(),
            labels.help.as_str(),
        ];
        for menu in english_spec() {
            if titles.contains(&menu.title.as_str()) {
                assert!(
                    menu.entries
                        .iter()
                        .all(|entry| !matches!(entry, MenuEntry::Action { .. })),
                    "{} must hold only OS-handled items",
                    menu.title
                );
            }
        }
    }

    #[test]
    fn action_for_id_maps_known_ids_only() {
        assert_eq!(action_for_id(ID_ZOOM_IN), Some(MenuAction::ZoomIn));
        assert_eq!(action_for_id(ID_ZOOM_OUT), Some(MenuAction::ZoomOut));
        assert_eq!(action_for_id(ID_ZOOM_RESET), Some(MenuAction::ZoomReset));
        assert_eq!(
            action_for_id(ID_TOGGLE_FULLSCREEN),
            Some(MenuAction::ToggleFullscreen)
        );
        assert_eq!(
            action_for_id(ID_SHOW_SETTINGS),
            Some(MenuAction::ShowSettings)
        );
        assert_eq!(action_for_id(ID_QUIT), Some(MenuAction::Quit));
        assert_eq!(action_for_id(""), None);
        assert_eq!(action_for_id("menu.unknown"), None);
    }

    #[test]
    fn handle_menu_event_forwards_known_ids_only() {
        let seen = Arc::new(Mutex::new(Vec::<MenuAction>::new()));
        let sink = Arc::clone(&seen);
        let callback: MenuCallback = Arc::new(move |action: MenuAction| {
            sink.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(action);
        });
        handle_menu_event(&callback, ID_ZOOM_IN);
        handle_menu_event(&callback, "menu.unknown");
        handle_menu_event(&callback, ID_QUIT);
        let got = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(got, vec![MenuAction::ZoomIn, MenuAction::Quit]);
    }
}

#[cfg(all(test, feature = "tray"))]
mod muda_tests {
    use super::*;

    #[test]
    fn every_accelerator_parses_in_muda() {
        for menu in app_menu_spec(&MenuLabels::english()) {
            for entry in &menu.entries {
                if let MenuEntry::Action {
                    id, accelerator, ..
                } = *entry
                {
                    assert!(
                        accelerator.parse::<Accelerator>().is_ok(),
                        "{id}: {accelerator} does not parse"
                    );
                }
            }
        }
    }
}

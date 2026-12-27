//! The Room tabs mod: it stores the rooms open in the tabs, and pushes what the tabs show (name,
//! avatar, unread) as it changes. The room list cannot give it: it holds only the rooms of the
//! space, the folder or the filter shown.
//!
//! No timeline is opened for a tab. Turning the feature off forgets the tabs.

use std::sync::Arc;

use matrix_sdk::{Client, RoomState};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

use crate::api::extras::{
    FeatureId, RoomTabsCmd, RoomTabsEvt, SavedTabs, TABS_MAX, TabName, TabRoom,
};
use crate::api::{Area, Event, RequestId, RoomId};
use crate::ctx::CoreCtx;
use crate::rooms::name::name_text;
use crate::rooms::{room_avatar, unread_mentions, unread_messages};

use super::super::error::ExtrasError;
use super::super::features::{self, StoreState};
use super::super::status;
use super::super::store::{ExtrasStore, ModSettings, feature_on};
use super::{Account, ModHooks};

/// Where the tabs are stored.
const TABS: ModSettings<SavedTabs> = ModSettings::new("mod.room_tabs.tabs");

/// Key of the task that follows the rooms of the tabs. It runs only while the feature is on.
const WATCH_TASK: &str = "extras-room-tabs";

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a change or a read and its answer, so the answers leave in the order the store
    /// changed. Never hold it across a network request.
    order: tokio::sync::Mutex<()>,
    /// The rooms of the tabs of the logged-in account. Empty while the feature is off.
    rooms: watch::Sender<Vec<RoomId>>,
}

impl ModHooks for Mod {
    async fn login(&self, account: &Account) {
        let _order = self.order.lock().await;
        if let Some(Some(rooms)) = account.read("room tabs", rooms_to_follow).await {
            self.start(rooms, account);
        }
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.abort_task(WATCH_TASK);
        self.rooms.send_replace(Vec::new());
        ctx.emit(event(None, SavedTabs::default()));
        ctx.emit(RoomTabsEvt::Rooms { rooms: Vec::new() }.into());
    }

    async fn feature_changed(&self, account: &Account, feature: FeatureId) {
        if feature != FeatureId::RoomTabs {
            return;
        }
        let _order = self.order.lock().await;
        let rooms = account
            .read("room tabs", |store| {
                if !store.with_conn(|conn| feature_on(conn, FeatureId::RoomTabs))? {
                    TABS.write(store, &SavedTabs::default())?;
                }
                rooms_to_follow(store)
            })
            .await;
        match rooms {
            Some(Some(rooms)) => self.start(rooms, account),
            Some(None) if features::still_owner(&account.ctx, &account.user).is_ok() => {
                account.ctx.abort_task(WATCH_TASK);
                self.rooms.send_replace(Vec::new());
                account
                    .ctx
                    .emit(RoomTabsEvt::Rooms { rooms: Vec::new() }.into());
            }
            // Another account's, or the store could not be read.
            _ => {}
        }
    }
}

impl Mod {
    /// Follows `rooms` for `account`, whose feature is on. Nothing once it is logged out.
    fn start(&self, rooms: Vec<RoomId>, account: &Account) {
        if features::still_owner(&account.ctx, &account.user).is_ok() {
            self.rooms.send_replace(rooms);
            follow(self.rooms.subscribe(), &account.ctx, &account.user);
        }
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: RoomTabsCmd, ctx: &CoreCtx) {
    let this = &state.mods.room_tabs;
    let _order = this.order.lock().await;
    match cmd {
        RoomTabsCmd::Get { request } => {
            let result = status::for_account(state, ctx, |store| TABS.read(store)).await;
            let read = result.is_ok();
            answer(request, result, ctx);
            if read {
                // The UI follows one account at a time: it may have missed the last push.
                this.rooms.send_modify(|_| {});
            }
        }
        RoomTabsCmd::Save { request, tabs } => {
            let result = status::for_account(state, ctx, move |store| {
                if !store.with_conn(|conn| feature_on(conn, FeatureId::RoomTabs))? {
                    return Err(ExtrasError::FeatureOff);
                }
                let tabs = checked(tabs);
                TABS.write(store, &tabs)?;
                Ok(tabs)
            })
            .await;
            if let Ok(tabs) = &result {
                this.rooms.send_if_modified(|rooms| {
                    let changed = *rooms != tabs.rooms;
                    rooms.clone_from(&tabs.rooms);
                    changed
                });
            }
            answer(request, result, ctx);
        }
    }
}

/// The tabs with each room once, at most [`TABS_MAX`], and an active tab among them.
fn checked(tabs: SavedTabs) -> SavedTabs {
    let mut rooms: Vec<RoomId> = Vec::new();
    for room in tabs.rooms {
        if rooms.len() < TABS_MAX && !rooms.contains(&room) {
            rooms.push(room);
        }
    }
    let active = tabs.active.filter(|room| rooms.contains(room));
    SavedTabs { rooms, active }
}

/// The rooms whose tabs are shown, `None` while the feature is off.
fn rooms_to_follow(store: &ExtrasStore) -> Result<Option<Vec<RoomId>>, ExtrasError> {
    if store.with_conn(|conn| feature_on(conn, FeatureId::RoomTabs))? {
        Ok(Some(TABS.read(store)?.rooms))
    } else {
        Ok(None)
    }
}

/// The `Tabs` event, answering `request` or pushed when it is `None`.
fn event(request: Option<RequestId>, tabs: SavedTabs) -> Event {
    RoomTabsEvt::Tabs { request, tabs }.into()
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<SavedTabs, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(tabs) => ctx.emit(event(Some(request), tabs)),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Starts the task that pushes what the tabs of `owner` show, replacing the previous one.
fn follow(rooms: watch::Receiver<Vec<RoomId>>, ctx: &CoreCtx, owner: &str) {
    let Some(client) = ctx.client() else {
        return;
    };
    let task = tokio::spawn(run(rooms, ctx.clone(), client, owner.to_owned()));
    ctx.replace_task(WATCH_TASK, task.abort_handle());
}

/// Pushes what the tabs show: when their rooms change, and when an update of one of these rooms
/// changes it.
async fn run(mut rooms: watch::Receiver<Vec<RoomId>>, ctx: CoreCtx, client: Client, owner: String) {
    // Subscribed before the first look, so no update is missed.
    let mut updates = client.room_info_notable_update_receiver();
    let mut last = Vec::new();
    rooms.mark_changed();
    loop {
        let asked = tokio::select! {
            changed = rooms.changed() => {
                if changed.is_err() {
                    return;
                }
                true
            }
            update = updates.recv() => match update {
                Ok(update) => {
                    let ours = rooms
                        .borrow()
                        .iter()
                        .any(|room| room.as_str() == update.room_id.as_str());
                    if !ours {
                        continue;
                    }
                    false
                }
                // Updates were missed: any room may have changed.
                Err(RecvError::Lagged(_)) => false,
                Err(RecvError::Closed) => return,
            },
        };
        // The copy releases the watch lock before the rooms are read.
        let ids = rooms.borrow_and_update().clone();
        let mut fresh = Vec::with_capacity(ids.len());
        for id in ids {
            fresh.push(shown(&client, id).await);
        }
        if features::still_owner(&ctx, &owner).is_err() {
            return;
        }
        if asked || fresh != last {
            last.clone_from(&fresh);
            ctx.emit(RoomTabsEvt::Rooms { rooms: fresh }.into());
        }
    }
}

/// What the tab of `id` shows now.
async fn shown(client: &Client, id: RoomId) -> TabRoom {
    let room = matrix_sdk::ruma::RoomId::parse(id.as_str())
        .ok()
        .and_then(|id| client.get_room(&id));
    let Some(room) = room else {
        return TabRoom {
            room: id,
            name: TabName::default(),
            avatar: None,
            unread_count: 0,
            highlight_count: 0,
            marked_unread: false,
            // Not known yet, as after a fresh login: its tab waits for the sync.
            gone: false,
        };
    };
    TabRoom {
        name: TabName(
            room.cached_display_name()
                .map(|name| name_text(&name))
                .unwrap_or_default(),
        ),
        avatar: room_avatar(&room).await,
        unread_count: unread_messages(&room),
        highlight_count: unread_mentions(&room),
        marked_unread: room.is_marked_unread(),
        gone: matches!(room.state(), RoomState::Left | RoomState::Banned),
        room: id,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::room_id;

    use super::*;
    use crate::api::extras::ModEvt;
    use crate::api::{Command, ExtrasCmd, ExtrasEvt};
    use crate::extras::extras_test::{LoggedIn, logged_in};

    const A: &str = "!a:localhost";
    const B: &str = "!b:localhost";

    fn mod_event(event: &Event) -> Option<&RoomTabsEvt> {
        match event {
            Event::Extras(ExtrasEvt::Mod(ModEvt::RoomTabs(event))) => Some(event),
            _ => None,
        }
    }

    fn tabs(rooms: &[&str], active: Option<&str>) -> SavedTabs {
        SavedTabs {
            rooms: rooms.iter().map(|room| RoomId::from(*room)).collect(),
            active: active.map(RoomId::from),
        }
    }

    fn tabs_in(answer: &Event) -> SavedTabs {
        match mod_event(answer) {
            Some(RoomTabsEvt::Tabs { tabs, .. }) => tabs.clone(),
            _ => panic!("expected the tabs, got {answer:?}"),
        }
    }

    async fn save(account: &mut LoggedIn, tabs: SavedTabs) -> Event {
        account
            .send(|request| RoomTabsCmd::Save { request, tabs })
            .await
    }

    async fn get(account: &mut LoggedIn) -> SavedTabs {
        let answer = account.send(|request| RoomTabsCmd::Get { request }).await;
        tabs_in(&answer)
    }

    /// The next push of the rooms that `wanted` accepts.
    async fn rooms(account: &mut LoggedIn, wanted: impl Fn(&[TabRoom]) -> bool) -> Vec<TabRoom> {
        let event = account
            .pushed(|event| match mod_event(event) {
                Some(RoomTabsEvt::Rooms { rooms }) => wanted(rooms),
                _ => false,
            })
            .await;
        match mod_event(&event) {
            Some(RoomTabsEvt::Rooms { rooms }) => rooms.clone(),
            _ => unreachable!("`pushed` returns what it accepted"),
        }
    }

    #[test]
    fn a_room_has_one_tab_and_the_tabs_are_bounded() {
        assert_eq!(
            checked(tabs(&[A, B, A], Some(B))),
            tabs(&[A, B], Some(B)),
            "a duplicate goes"
        );
        assert_eq!(checked(tabs(&[A], Some(B))), tabs(&[A], None));
        let many: Vec<String> = (0..TABS_MAX + 3).map(|i| format!("!{i}:h")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(checked(tabs(&many, None)).rooms.len(), TABS_MAX);
    }

    #[tokio::test]
    async fn tabs_are_refused_while_the_feature_is_off() {
        let mut account = logged_in().await;
        assert!(!account.ctx.has_task(WATCH_TASK), "off is no task");
        let answer = save(&mut account, tabs(&[A], Some(A))).await;
        assert!(
            matches!(&answer, Event::Error { kind, .. } if *kind == ExtrasError::FeatureOff.kind()),
            "{answer:?}"
        );
        assert_eq!(get(&mut account).await, SavedTabs::default());
    }

    #[tokio::test]
    async fn tabs_come_back_after_a_login_and_go_with_the_feature() {
        let mut account = logged_in().await;
        account.turn_on(FeatureId::RoomTabs).await;
        let saved = tabs(&[A, B], Some(B));
        assert_eq!(tabs_in(&save(&mut account, saved.clone()).await), saved);

        account.log_out();
        account
            .pushed(|event| {
                matches!(mod_event(event), Some(RoomTabsEvt::Tabs { request: None, tabs })
                    if tabs.rooms.is_empty())
            })
            .await;
        account.log_in().await;
        // Pushed once the login is done.
        rooms(&mut account, |rooms| rooms.len() == 2).await;
        assert!(account.ctx.has_task(WATCH_TASK));
        assert_eq!(get(&mut account).await, saved);

        let off = account
            .send(|request| {
                Command::Extras(ExtrasCmd::SetFeature {
                    request,
                    feature: FeatureId::RoomTabs,
                    enabled: false,
                })
            })
            .await;
        assert!(!matches!(off, Event::Error { .. }), "{off:?}");
        rooms(&mut account, <[TabRoom]>::is_empty).await;
        assert!(!account.ctx.has_task(WATCH_TASK));
        assert_eq!(get(&mut account).await, SavedTabs::default());
    }

    #[tokio::test]
    async fn a_joined_room_is_shown_and_an_unknown_one_waits() {
        let mut account = logged_in().await;
        account.turn_on(FeatureId::RoomTabs).await;
        let client = account.ctx.client().unwrap();
        account
            .server
            .sync_joined_room(&client, room_id!("!a:localhost"))
            .await;

        save(&mut account, tabs(&[A, B], Some(A))).await;

        let shown = rooms(&mut account, |rooms| rooms.len() == 2).await;
        assert_eq!(shown[0].room, RoomId::from(A));
        assert!(!shown[0].gone);
        assert!(!shown[1].gone, "the sync may still bring it");
        assert_eq!(shown[1].name, TabName::default());
    }

    #[tokio::test]
    async fn a_read_pushes_the_rooms_again() {
        let mut account = logged_in().await;
        account.turn_on(FeatureId::RoomTabs).await;
        save(&mut account, tabs(&[A], Some(A))).await;
        rooms(&mut account, |rooms| rooms.len() == 1).await;

        get(&mut account).await;

        rooms(&mut account, |rooms| rooms.len() == 1).await;
    }
}

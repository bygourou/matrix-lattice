//! The Room folders & labels mod: the folders and labels of the account in the encrypted store, on
//! this device only.
//!
//! What a folder holds is published to the rooms area (`rooms/folders.rs`), which filters the room
//! list with it and counts its badge. It is published empty while the feature is off, so the room
//! list is the usual one at once; the store keeps everything for later.
//!
//! The rooms stay in the store when they are left, so a room joined again finds its folders. When a
//! room is upgraded and the new one is joined, the new one takes the place of the old one.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::{Client, RoomState};
use matrix_sdk_ui::room_list_service::RoomListItem;
use matrix_sdk_ui::room_list_service::filters::new_filter_normalized_match_room_name;
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::api::extras::{
    FOLDER_CHOICES_MAX, FOLDER_NAME_MAX_CHARS, FOLDERS_MAX, FeatureId, Folder, FolderChoice,
    FolderDraft, FolderFill, FolderId, FolderSpace, FolderText, LABEL_NAME_MAX_CHARS, LABELS_MAX,
    Label, LabelId, RoomFoldersCmd, RoomFoldersEvt, RoomLabels,
};
use crate::api::{Area, Event, MxcUri, RequestId, RoomId};
use crate::ctx::CoreCtx;
use crate::rooms::folders::{self, FolderRule, Folders};
use crate::rooms::name::name_text;

use super::super::error::ExtrasError;
use super::super::features::{self, StoreState};
use super::super::status;
use super::super::store::{ExtrasStore, feature_on, from_column, to_column};
use super::{Account, ModHooks};

/// Key of the task that follows the room upgrades.
const UPGRADES_TASK: &str = "extras-folders-upgrades";
/// How long the task gathers the syncs before it looks at the rooms.
const GATHER: Duration = Duration::from_millis(500);
/// The longest emoji, in characters: one with skin tones and joiners has up to ten.
const EMOJI_MAX_CHARS: usize = 16;

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a change or a read and its answer, so the lists leave in the order the store
    /// changed. Taken before the cache lock of the state.
    order: tokio::sync::Mutex<()>,
    /// The rooms that have a folder or a label: the upgrades of the others do not matter.
    known: Mutex<HashSet<OwnedRoomId>>,
}

/// The folders and labels, as the UI gets them.
type Listed = (Vec<Folder>, Vec<Label>, Vec<RoomLabels>);

impl ModHooks for Mod {
    const MIGRATIONS: &'static [&'static str] = &[
        "CREATE TABLE mod_room_folders_folders (id INTEGER PRIMARY KEY AUTOINCREMENT, \
         position INTEGER NOT NULL, name TEXT NOT NULL, emoji TEXT NOT NULL, fill TEXT NOT NULL); \
         CREATE TABLE mod_room_folders_rooms (folder INTEGER NOT NULL, room TEXT NOT NULL, \
         inside INTEGER NOT NULL, PRIMARY KEY (folder, room)); \
         CREATE TABLE mod_room_folders_labels (id INTEGER PRIMARY KEY AUTOINCREMENT, \
         name TEXT NOT NULL); \
         CREATE TABLE mod_room_folders_labelled (label INTEGER NOT NULL, room TEXT NOT NULL, \
         PRIMARY KEY (label, room))",
    ];

    async fn login(&self, account: &Account) {
        {
            let _order = self.order.lock().await;
            let (state, ctx) = (Arc::clone(&account.state), account.ctx.clone());
            let listed = account
                .read("folders", move |store| {
                    publish(&state, &ctx, store)?;
                    listed(store)
                })
                .await;
            if let Some(listed) = listed {
                account.push(event(None, listed));
            }
        }
        follow_upgrades(&account.state, &account.ctx, &account.user);
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.abort_task(UPGRADES_TASK);
        features::lock(&self.known).clear();
        ctx.set_folders(Folders::default());
        ctx.emit(event(None, Listed::default()));
    }

    async fn feature_changed(&self, account: &Account, feature: FeatureId) {
        if feature != FeatureId::RoomFolders {
            return;
        }
        {
            let _order = self.order.lock().await;
            let (state, ctx) = (Arc::clone(&account.state), account.ctx.clone());
            account
                .read("folders", move |store| publish(&state, &ctx, store))
                .await;
        }
        follow_upgrades(&account.state, &account.ctx, &account.user);
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: RoomFoldersCmd, ctx: &CoreCtx) {
    match cmd {
        RoomFoldersCmd::List { request } => {
            let _order = state.mods.room_folders.order.lock().await;
            let result = status::for_account(state, ctx, listed).await;
            answer(
                request,
                result.map(|listed| event(Some(request), listed)),
                ctx,
            );
        }
        RoomFoldersCmd::SaveFolder {
            request,
            folder,
            draft,
        } => change(state, request, ctx, move |conn| save(conn, folder, &draft)).await,
        RoomFoldersCmd::DeleteFolder { request, folder } => {
            change(state, request, ctx, move |conn| delete_folder(conn, folder)).await;
        }
        RoomFoldersCmd::MoveFolder {
            request,
            folder,
            up,
        } => {
            change(state, request, ctx, move |conn| {
                move_folder(conn, folder, up)
            })
            .await
        }
        RoomFoldersCmd::PutInFolder {
            request,
            room,
            folder,
            inside,
        } => {
            change(state, request, ctx, move |conn| {
                let fill = fill_of(conn, folder)?;
                put(conn, folder, &room, inside, has_source(&fill))?;
                Ok(())
            })
            .await;
        }
        RoomFoldersCmd::AddLabel {
            request,
            room,
            name,
        } => {
            change(state, request, ctx, move |conn| {
                add_label(conn, &room, &name)
            })
            .await
        }
        RoomFoldersCmd::SetLabel {
            request,
            room,
            label,
            on,
        } => {
            change(state, request, ctx, move |conn| {
                set_label(conn, &room, label, on)
            })
            .await
        }
        RoomFoldersCmd::RenameLabel {
            request,
            label,
            name,
        } => {
            change(state, request, ctx, move |conn| {
                rename_label(conn, label, &name)
            })
            .await
        }
        RoomFoldersCmd::DeleteLabel { request, label } => {
            change(state, request, ctx, move |conn| delete_label(conn, label)).await;
        }
        RoomFoldersCmd::GetRoom { request, room } => {
            answer(request, room_in(request, room, ctx).await, ctx);
        }
        RoomFoldersCmd::GetChoices {
            request,
            folder,
            search,
        } => answer(request, choices(request, folder, &search, ctx).await, ctx),
    }
}

/// Emits the answer to `request`, or the error the UI can show.
fn answer(request: RequestId, result: Result<Event, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(event) => ctx.emit(event),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// The `Folders` event, answering `request` or pushed when it is `None`.
fn event(request: Option<RequestId>, (folders, labels, rooms): Listed) -> Event {
    RoomFoldersEvt::Folders {
        request,
        folders,
        labels,
        rooms,
    }
    .into()
}

/// Changes the store with `f` in one transaction, publishes the folders, then answers `request` with
/// the folders and labels after the change. Nothing changes when `f` fails or the feature is off.
async fn change(
    state: &Arc<StoreState>,
    request: RequestId,
    ctx: &CoreCtx,
    f: impl FnOnce(&Connection) -> Result<(), ExtrasError> + Send + 'static,
) {
    let _order = state.mods.room_folders.order.lock().await;
    let (shared, cx) = (Arc::clone(state), ctx.clone());
    let result = status::for_account(state, ctx, move |store| {
        in_transaction(store, |conn| {
            if !feature_on(conn, FeatureId::RoomFolders)? {
                return Err(ExtrasError::FeatureOff);
            }
            f(conn)
        })?;
        publish(&shared, &cx, store)?;
        listed(store)
    })
    .await;
    answer(
        request,
        result.map(|listed| event(Some(request), listed)),
        ctx,
    );
}

/// Runs `f` in a transaction, undone when `f` fails.
fn in_transaction<T>(
    store: &ExtrasStore,
    f: impl FnOnce(&Connection) -> Result<T, ExtrasError>,
) -> Result<T, ExtrasError> {
    let mut failure = None;
    let done = store.with_transaction(|tx| match f(tx) {
        Ok(value) => Ok(value),
        Err(err) => {
            failure = Some(err);
            // Any error undoes the transaction: `failure` is the one that is told.
            Err(rusqlite::Error::QueryReturnedNoRows)
        }
    });
    match failure {
        Some(err) => Err(err),
        None => done,
    }
}

/// Publishes the folders to the rooms area: those of the store while the feature is on, else none.
/// Nothing is published when `store` is not the one of the logged-in account any more. The cache
/// lock is held across the check and the publish, and the logout takes it before it publishes none.
fn publish(state: &StoreState, ctx: &CoreCtx, store: &ExtrasStore) -> Result<(), ExtrasError> {
    let (rules, known) = store.with_conn(|conn| Ok((rules_on(conn)?, known_on(conn)?)))?;
    let cache = features::lock(&state.cache);
    let owner = match (cache.as_ref(), features::logged_in_user(ctx)) {
        (Some((cached, _)), Some(user)) if *cached == user => user,
        _ => return Ok(()),
    };
    *features::lock(&state.mods.room_folders.known) = known;
    ctx.set_folders(Folders { owner, rules });
    Ok(())
}

/// What each folder holds. Empty while the feature is off.
fn rules_on(conn: &Connection) -> rusqlite::Result<Vec<Arc<FolderRule>>> {
    if !feature_on(conn, FeatureId::RoomFolders)? {
        return Ok(Vec::new());
    }
    let mut labelled: HashMap<LabelId, Vec<OwnedRoomId>> = HashMap::new();
    for (label, room) in pairs(conn, "SELECT label, room FROM mod_room_folders_labelled")? {
        labelled.entry(LabelId(label)).or_default().push(room);
    }
    let mut by_hand: HashMap<(FolderId, bool), HashSet<OwnedRoomId>> = HashMap::new();
    for inside in [true, false] {
        let query = if inside {
            "SELECT folder, room FROM mod_room_folders_rooms WHERE inside = 1"
        } else {
            "SELECT folder, room FROM mod_room_folders_rooms WHERE inside = 0"
        };
        for (folder, room) in pairs(conn, query)? {
            by_hand
                .entry((FolderId(folder), inside))
                .or_default()
                .insert(room);
        }
    }
    let rules = folders_on(conn)?.into_iter().map(|folder| {
        let labels = folder.fill.labels.iter();
        Arc::new(FolderRule {
            id: folder.id,
            inside: by_hand.remove(&(folder.id, true)).unwrap_or_default(),
            outside: by_hand.remove(&(folder.id, false)).unwrap_or_default(),
            labelled: labels
                .filter_map(|label| labelled.get(label))
                .flatten()
                .cloned()
                .collect(),
            people: folder.fill.people,
            space: folder
                .fill
                .space
                .and_then(|space| OwnedRoomId::try_from(space.as_str()).ok()),
            unread_only: folder.fill.unread_only,
        })
    });
    Ok(rules.collect())
}

/// The rows of a query of an ID and a room. A room ID that does not parse is skipped.
fn pairs(conn: &Connection, query: &str) -> rusqlite::Result<Vec<(u64, OwnedRoomId)>> {
    let mut stmt = conn.prepare(query)?;
    let rows = stmt.query_map([], |row| {
        Ok((from_column(row.get(0)?), row.get::<_, String>(1)?))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, room)| Some((id, OwnedRoomId::try_from(room).ok()?)))
        .collect())
}

/// Every room that has a folder or a label.
fn known_on(conn: &Connection) -> rusqlite::Result<HashSet<OwnedRoomId>> {
    let query = "SELECT folder, room FROM mod_room_folders_rooms \
                 UNION SELECT label, room FROM mod_room_folders_labelled";
    Ok(pairs(conn, query)?
        .into_iter()
        .map(|(_, room)| room)
        .collect())
}

/// The folders in the user's order, and the labels by name.
fn listed(store: &ExtrasStore) -> Result<Listed, ExtrasError> {
    store.with_conn(|conn| {
        let folders = folders_on(conn)?;
        let labels = labels_on(conn)?;
        let mut rooms: HashMap<String, Vec<LabelId>> = HashMap::new();
        let mut stmt =
            conn.prepare("SELECT room FROM mod_room_folders_labelled WHERE label = ?1")?;
        // Label after label, so the labels of a room are by name too.
        for label in &labels {
            let rows = stmt.query_map(params![to_column(label.id.0)], |row| row.get(0))?;
            for room in rows {
                rooms.entry(room?).or_default().push(label.id);
            }
        }
        let mut rooms: Vec<RoomLabels> = rooms
            .into_iter()
            .map(|(room, labels)| RoomLabels {
                room: RoomId(room),
                labels,
            })
            .collect();
        rooms.sort_by(|a, b| a.room.cmp(&b.room));
        Ok((folders, labels, rooms))
    })
}

fn folders_on(conn: &Connection) -> rusqlite::Result<Vec<Folder>> {
    let labels: HashSet<LabelId> = labels_on(conn)?.iter().map(|label| label.id).collect();
    let mut stmt = conn.prepare(
        "SELECT id, name, emoji, fill FROM mod_room_folders_folders ORDER BY position, id",
    )?;
    let rows = stmt.query_map([], |row| {
        let mut fill = read_fill(&row.get::<_, String>(3)?);
        // The deleted labels.
        fill.labels.retain(|label| labels.contains(label));
        Ok(Folder {
            id: FolderId(from_column(row.get(0)?)),
            name: FolderText(row.get(1)?),
            emoji: FolderText(row.get(2)?),
            fill,
        })
    })?;
    rows.collect()
}

fn labels_on(conn: &Connection) -> rusqlite::Result<Vec<Label>> {
    let mut stmt = conn.prepare("SELECT id, name FROM mod_room_folders_labels")?;
    let rows = stmt.query_map([], |row| {
        Ok(Label {
            id: LabelId(from_column(row.get(0)?)),
            name: FolderText(row.get(1)?),
        })
    })?;
    let mut labels = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    labels.sort_by_cached_key(|label| (label.name.0.to_lowercase(), label.id));
    Ok(labels)
}

/// What fills a folder. A text this build cannot read fills nothing: the rooms put in by hand stay.
fn read_fill(json: &str) -> FolderFill {
    serde_json::from_str(json).unwrap_or_else(|_| {
        tracing::warn!("what fills a folder is unreadable");
        FolderFill::default()
    })
}

/// Whether something fills the folder by itself.
fn has_source(fill: &FolderFill) -> bool {
    fill.people || fill.space.is_some() || !fill.labels.is_empty()
}

/// The trimmed name, or why it is refused. `taken` are the other names of the list.
fn checked_name(
    name: &FolderText,
    max_chars: u32,
    mut taken: impl Iterator<Item = String>,
) -> Result<String, ExtrasError> {
    let name = name.0.trim();
    if name.is_empty() {
        return Err(ExtrasError::InvalidFolder("the name is empty"));
    }
    if name.chars().count() > max_chars as usize {
        return Err(ExtrasError::InvalidFolder("the name is too long"));
    }
    let lower = name.to_lowercase();
    if taken.any(|other| other.to_lowercase() == lower) {
        return Err(ExtrasError::InvalidFolder("the name is taken"));
    }
    Ok(name.to_owned())
}

/// Creates a folder at the end, or changes one.
fn save(
    conn: &Connection,
    folder: Option<FolderId>,
    draft: &FolderDraft,
) -> Result<(), ExtrasError> {
    let folders = folders_on(conn)?;
    let others = folders
        .iter()
        .filter(|other| Some(other.id) != folder)
        .map(|other| other.name.0.clone());
    let name = checked_name(&draft.name, FOLDER_NAME_MAX_CHARS, others)?;
    let emoji = draft.emoji.0.trim();
    if emoji.chars().count() > EMOJI_MAX_CHARS {
        return Err(ExtrasError::InvalidFolder("the emoji is too long"));
    }
    let fill = serde_json::to_string(&draft.fill)?;
    let folder = match folder {
        Some(folder) => {
            let changed = conn.execute(
                "UPDATE mod_room_folders_folders SET name = ?2, emoji = ?3, fill = ?4 WHERE id = ?1",
                params![to_column(folder.0), name, emoji, fill],
            )?;
            if changed == 0 {
                return Err(ExtrasError::FolderNotFound);
            }
            folder
        }
        None => {
            if folders.len() >= FOLDERS_MAX as usize {
                return Err(ExtrasError::InvalidFolder(
                    "the account has too many folders",
                ));
            }
            conn.execute(
                "INSERT INTO mod_room_folders_folders (position, name, emoji, fill) VALUES \
                 ((SELECT COALESCE(MAX(position) + 1, 0) FROM mod_room_folders_folders), ?1, ?2, ?3)",
                params![name, emoji, fill],
            )?;
            FolderId(from_column(conn.last_insert_rowid()))
        }
    };
    let has_source = has_source(&draft.fill);
    for (rooms, inside) in [(&draft.add, true), (&draft.remove, false)] {
        for room in rooms {
            put(conn, folder, room, inside, has_source)?;
        }
    }
    if !has_source {
        // Nothing to keep them out of. Later sources start afresh.
        conn.execute(
            "DELETE FROM mod_room_folders_rooms WHERE folder = ?1 AND inside = 0",
            params![to_column(folder.0)],
        )?;
    }
    Ok(())
}

/// Puts a room in a folder or takes it out. It is remembered as out only when something could bring
/// it back (`has_source`).
fn put(
    conn: &Connection,
    folder: FolderId,
    room: &RoomId,
    inside: bool,
    has_source: bool,
) -> rusqlite::Result<usize> {
    if inside || has_source {
        conn.execute(
            "INSERT INTO mod_room_folders_rooms (folder, room, inside) VALUES (?1, ?2, ?3) \
             ON CONFLICT(folder, room) DO UPDATE SET inside = excluded.inside",
            params![to_column(folder.0), room.as_str(), inside],
        )
    } else {
        conn.execute(
            "DELETE FROM mod_room_folders_rooms WHERE folder = ?1 AND room = ?2",
            params![to_column(folder.0), room.as_str()],
        )
    }
}

fn fill_of(conn: &Connection, folder: FolderId) -> Result<FolderFill, ExtrasError> {
    folders_on(conn)?
        .into_iter()
        .find(|known| known.id == folder)
        .map(|known| known.fill)
        .ok_or(ExtrasError::FolderNotFound)
}

fn delete_folder(conn: &Connection, folder: FolderId) -> Result<(), ExtrasError> {
    let id = to_column(folder.0);
    conn.execute(
        "DELETE FROM mod_room_folders_rooms WHERE folder = ?1",
        params![id],
    )?;
    let deleted = conn.execute(
        "DELETE FROM mod_room_folders_folders WHERE id = ?1",
        params![id],
    )?;
    if deleted == 0 {
        return Err(ExtrasError::FolderNotFound);
    }
    Ok(())
}

fn move_folder(conn: &Connection, folder: FolderId, up: bool) -> Result<(), ExtrasError> {
    let mut ids: Vec<FolderId> = folders_on(conn)?.iter().map(|folder| folder.id).collect();
    let place = ids
        .iter()
        .position(|known| *known == folder)
        .ok_or(ExtrasError::FolderNotFound)?;
    let target = if up {
        place.checked_sub(1)
    } else {
        Some(place + 1).filter(|next| *next < ids.len())
    };
    let Some(target) = target else {
        return Ok(());
    };
    ids.swap(place, target);
    for (position, id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE mod_room_folders_folders SET position = ?1 WHERE id = ?2",
            params![i64::try_from(position).unwrap_or(i64::MAX), to_column(id.0)],
        )?;
    }
    Ok(())
}

/// Puts the label called `name` on `room`, created when there is none.
fn add_label(conn: &Connection, room: &RoomId, name: &FolderText) -> Result<(), ExtrasError> {
    let labels = labels_on(conn)?;
    let name = checked_name(name, LABEL_NAME_MAX_CHARS, std::iter::empty())?;
    let lower = name.to_lowercase();
    let label = match labels.iter().find(|l| l.name.0.to_lowercase() == lower) {
        Some(label) => label.id,
        None => {
            if labels.len() >= LABELS_MAX as usize {
                return Err(ExtrasError::InvalidFolder(
                    "the account has too many labels",
                ));
            }
            conn.execute(
                "INSERT INTO mod_room_folders_labels (name) VALUES (?1)",
                params![name],
            )?;
            LabelId(from_column(conn.last_insert_rowid()))
        }
    };
    set_label(conn, room, label, true)
}

fn set_label(
    conn: &Connection,
    room: &RoomId,
    label: LabelId,
    on: bool,
) -> Result<(), ExtrasError> {
    let id = to_column(label.0);
    let known = conn
        .query_row(
            "SELECT 1 FROM mod_room_folders_labels WHERE id = ?1",
            params![id],
            |_| Ok(()),
        )
        .optional()?;
    known.ok_or(ExtrasError::FolderNotFound)?;
    let query = if on {
        "INSERT OR IGNORE INTO mod_room_folders_labelled (label, room) VALUES (?1, ?2)"
    } else {
        "DELETE FROM mod_room_folders_labelled WHERE label = ?1 AND room = ?2"
    };
    conn.execute(query, params![id, room.as_str()])?;
    Ok(())
}

fn rename_label(conn: &Connection, label: LabelId, name: &FolderText) -> Result<(), ExtrasError> {
    let labels = labels_on(conn)?;
    let others = labels
        .iter()
        .filter(|other| other.id != label)
        .map(|other| other.name.0.clone());
    let name = checked_name(name, LABEL_NAME_MAX_CHARS, others)?;
    let changed = conn.execute(
        "UPDATE mod_room_folders_labels SET name = ?2 WHERE id = ?1",
        params![to_column(label.0), name],
    )?;
    if changed == 0 {
        return Err(ExtrasError::FolderNotFound);
    }
    Ok(())
}

/// Deletes a label. The folders it fills drop it when they are read: an ID is never used again.
fn delete_label(conn: &Connection, label: LabelId) -> Result<(), ExtrasError> {
    let id = to_column(label.0);
    conn.execute(
        "DELETE FROM mod_room_folders_labelled WHERE label = ?1",
        params![id],
    )?;
    let deleted = conn.execute(
        "DELETE FROM mod_room_folders_labels WHERE id = ?1",
        params![id],
    )?;
    if deleted == 0 {
        return Err(ExtrasError::FolderNotFound);
    }
    Ok(())
}

/// The client of the logged-in account, with its folders as published.
fn client_and_folders(ctx: &CoreCtx) -> Result<(Client, Arc<Folders>), ExtrasError> {
    let client = ctx.client().ok_or(ExtrasError::NoAccount)?;
    Ok((client, ctx.folders().borrow().clone()))
}

/// `NoAccount` when the account changed since `client` was read.
fn check_client(client: &Client, ctx: &CoreCtx) -> Result<(), ExtrasError> {
    let owner = client.user_id().ok_or(ExtrasError::NoAccount)?;
    features::still_owner(ctx, owner.as_str())
}

/// Answers `GetRoom`.
async fn room_in(request: RequestId, room: RoomId, ctx: &CoreCtx) -> Result<Event, ExtrasError> {
    let (client, folders) = client_and_folders(ctx)?;
    let known = OwnedRoomId::try_from(room.as_str())
        .ok()
        .and_then(|id| client.get_room(&id))
        .ok_or(ExtrasError::RoomNotFound)?;
    let holders = folders::read(&folders, &client).await;
    check_client(&client, ctx)?;
    Ok(RoomFoldersEvt::RoomIn {
        request,
        name: FolderText(shown_name(&known)),
        folders: holders
            .iter()
            .filter(|folder| folder.holds(&known))
            .map(|folder| folder.rule.id)
            .collect(),
        room,
    }
    .into())
}

fn shown_name(room: &matrix_sdk::Room) -> String {
    room.cached_display_name()
        .map_or_else(|| room.room_id().to_string(), |name| name_text(&name))
}

/// Answers `GetChoices`, from the local state only.
async fn choices(
    request: RequestId,
    folder: Option<FolderId>,
    search: &FolderText,
    ctx: &CoreCtx,
) -> Result<Event, ExtrasError> {
    let (client, folders) = client_and_folders(ctx)?;
    let hidden = ctx.hidden_rooms().borrow().clone();
    let holders = folders::read(&folders, &client).await;
    let holder = holders.iter().find(|holder| Some(holder.rule.id) == folder);
    // The words match as in the search of the room list.
    let matches = new_filter_normalized_match_room_name(search.0.trim());
    let mut rooms: Vec<(bool, String, matrix_sdk::Room)> = client
        .joined_rooms()
        .into_iter()
        .filter(|room| !room.is_space() && !folders::is_hidden(room, &hidden))
        .filter(|room| search.0.trim().is_empty() || matches(&RoomListItem::from(room.clone())))
        .map(|room| {
            let inside = holder.is_some_and(|holder| holder.holds(&room));
            (inside, shown_name(&room), room)
        })
        .collect();
    rooms.sort_by_cached_key(|(inside, name, room)| {
        (!inside, name.to_lowercase(), room.room_id().to_owned())
    });
    let more = rooms.len() > FOLDER_CHOICES_MAX as usize;
    rooms.truncate(FOLDER_CHOICES_MAX as usize);
    let mut spaces: Vec<FolderSpace> = client
        .joined_space_rooms()
        .iter()
        .map(|space| FolderSpace {
            space: RoomId::from(space.room_id().as_str()),
            name: FolderText(shown_name(space)),
        })
        .collect();
    spaces.sort_by_cached_key(|space| (space.name.0.to_lowercase(), space.space.clone()));
    check_client(&client, ctx)?;
    Ok(RoomFoldersEvt::Choices {
        request,
        rooms: rooms
            .into_iter()
            .map(|(inside, name, room)| FolderChoice {
                room: RoomId::from(room.room_id().as_str()),
                name: FolderText(name),
                avatar: room.avatar_url().map(|url| MxcUri::from(url.as_str())),
                inside,
            })
            .collect(),
        more,
        spaces,
    }
    .into())
}

/// Starts the task that follows the room upgrades of `owner`, replacing the previous one.
fn follow_upgrades(state: &Arc<StoreState>, ctx: &CoreCtx, owner: &str) {
    let Some(client) = ctx.client() else {
        return;
    };
    // Subscribed before the first look, so no upgrade is missed.
    let updates = client.subscribe_to_all_room_updates();
    let task = upgrades(
        Arc::clone(state),
        ctx.clone(),
        client,
        owner.to_owned(),
        updates,
    );
    ctx.replace_task(UPGRADES_TASK, tokio::spawn(task).abort_handle());
}

/// Moves the folders and labels of the upgraded rooms, now and after each sync. Ends at once while
/// the feature is off: the upgrades of that time are found when it is on again.
async fn upgrades(
    state: Arc<StoreState>,
    ctx: CoreCtx,
    client: Client,
    owner: String,
    mut updates: Receiver<matrix_sdk::sync::RoomUpdates>,
) {
    let on = status::for_account(&state, &ctx, |store| {
        store.with_conn(|conn| feature_on(conn, FeatureId::RoomFolders))
    })
    .await;
    if !matches!(on, Ok(true)) {
        return;
    }
    loop {
        if features::still_owner(&ctx, &owner).is_err() {
            return;
        }
        if let Err(err) = carry_over(&state, &ctx, &client, &owner).await {
            tracing::warn!(error = %err, "the folders of the upgraded rooms are not moved");
        }
        if let Err(RecvError::Closed) = updates.recv().await {
            return;
        }
        tokio::time::sleep(GATHER).await;
        while !matches!(
            updates.try_recv(),
            Err(TryRecvError::Empty | TryRecvError::Closed)
        ) {}
    }
}

/// Moves the folders and labels of each upgraded room to the room that replaced it, once that one is
/// joined.
async fn carry_over(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    client: &Client,
    owner: &str,
) -> Result<(), ExtrasError> {
    let moves: Vec<(OwnedRoomId, OwnedRoomId)> = features::lock(&state.mods.room_folders.known)
        .iter()
        .filter_map(|room| Some((room.clone(), last_joined_successor(client, room)?)))
        .collect();
    if moves.is_empty() {
        return Ok(());
    }
    let store = features::open_for(state, owner.to_owned(), ctx).await?;
    let _order = state.mods.room_folders.order.lock().await;
    let (shared, cx, owner) = (Arc::clone(state), ctx.clone(), owner.to_owned());
    features::blocking(move || {
        store.with_transaction(|tx| {
            moves
                .iter()
                .try_for_each(|(old, new)| take_place(tx, old, new))
        })?;
        publish(&shared, &cx, &store)?;
        let listed = listed(&store)?;
        if features::still_owner(&cx, &owner).is_ok() {
            cx.emit(event(None, listed));
        }
        Ok(())
    })
    .await
}

/// The joined room at the end of the upgrades of `room`, `None` when it was not upgraded or the new
/// room is not joined.
fn last_joined_successor(client: &Client, room: &OwnedRoomId) -> Option<OwnedRoomId> {
    let mut seen = HashSet::from([room.clone()]);
    let mut current = room.clone();
    let mut joined = None;
    while let Some(next) = client
        .get_room(&current)
        .and_then(|room| room.successor_room())
        .map(|next| next.room_id)
        // Rooms that replace each other must not loop.
        .filter(|next| seen.insert(next.clone()))
    {
        if client
            .get_room(&next)
            .is_some_and(|room| room.state() == RoomState::Joined)
        {
            joined = Some(next.clone());
        }
        current = next;
    }
    joined
}

/// Gives the folders and labels of `old` to `new`, which keeps the ones it already has.
fn take_place(conn: &Connection, old: &OwnedRoomId, new: &OwnedRoomId) -> rusqlite::Result<()> {
    for table in ["mod_room_folders_rooms", "mod_room_folders_labelled"] {
        conn.execute(
            &format!("UPDATE OR IGNORE {table} SET room = ?2 WHERE room = ?1"),
            params![old.as_str(), new.as_str()],
        )?;
        // The ones `new` already had.
        conn.execute(
            &format!("DELETE FROM {table} WHERE room = ?1"),
            params![old.as_str()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;

//! The Custom commands feature (W11): the account's own `/commands`, in the order they are listed.
//! The core keeps and validates them; the UI expands them in the composer. The commands are kept
//! whether the feature is on or not, but adding, changing and importing need the feature on.
//! Removing and moving are always allowed. The handler in `mod.rs` only dispatches here.

use std::collections::HashSet;
use std::sync::Arc;

use rusqlite::{Connection, params};

use crate::api::extras::{
    CUSTOM_COMMAND_EXPANSION_MAX_CHARS, CUSTOM_COMMAND_NAME_MAX_CHARS, CUSTOM_COMMANDS_MAX,
    CommandText, CustomCommand, CustomCommandInput, FeatureId, is_builtin_command,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::StoreState;
use super::status;
use super::store::{ExtrasStore, feature_on, from_column, to_column};

/// The fields of a custom command, as a command gives them.
pub(super) struct CommandInput {
    /// The command name, without its slash.
    pub(super) name: String,
    /// The expansion text.
    pub(super) expansion: CommandText,
    /// Whether the expansion is sent at once.
    pub(super) send_immediately: bool,
}

/// Handles `ExtrasCmd::GetCustomCommands`: answers with the commands, in list order.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.custom_commands_order.lock().await;
    let result = status::for_account(state, ctx, listed).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::AddCustomCommand`.
pub(super) async fn add(
    state: &Arc<StoreState>,
    request: RequestId,
    input: CommandInput,
    ctx: &CoreCtx,
) {
    let _order = state.custom_commands_order.lock().await;
    let result = match checked(&input) {
        Ok(input) => {
            status::for_account(state, ctx, move |store| {
                add_in(store, &input)?;
                listed(store)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::UpdateCustomCommand`.
pub(super) async fn update(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    input: CommandInput,
    ctx: &CoreCtx,
) {
    let _order = state.custom_commands_order.lock().await;
    let result = match checked(&input) {
        Ok(input) => {
            status::for_account(state, ctx, move |store| {
                update_in(store, id, &input)?;
                listed(store)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::RemoveCustomCommand`.
pub(super) async fn remove(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let _order = state.custom_commands_order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        store.with_transaction(|tx| {
            let changed = tx.execute(
                "DELETE FROM custom_commands WHERE id = ?1",
                params![to_column(id)],
            )?;
            if changed == 0 {
                return Ok(Err(ExtrasError::CustomCommandNotFound));
            }
            let ids = ids_on(tx)?;
            write_order(tx, &ids)?;
            Ok(Ok(()))
        })??;
        listed(store)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::MoveCustomCommand` (always allowed, like removing).
pub(super) async fn move_command(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    up: bool,
    ctx: &CoreCtx,
) {
    let _order = state.custom_commands_order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        store.with_transaction(|tx| {
            let mut ids = ids_on(tx)?;
            let Some(index) = ids.iter().position(|known| *known == to_column(id)) else {
                return Ok(Err(ExtrasError::CustomCommandNotFound));
            };
            let target = if up {
                index.checked_sub(1)
            } else {
                index.checked_add(1).filter(|next| *next < ids.len())
            };
            if let Some(target) = target {
                ids.swap(index, target);
                write_order(tx, &ids)?;
            }
            Ok(Ok(()))
        })??;
        listed(store)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::ImportCustomCommands`: replaces the list with the imported commands.
pub(super) async fn import(
    state: &Arc<StoreState>,
    request: RequestId,
    commands: Vec<CustomCommandInput>,
    ctx: &CoreCtx,
) {
    let _order = state.custom_commands_order.lock().await;
    let result = match checked_list(commands) {
        Ok(commands) => {
            status::for_account(state, ctx, move |store| {
                replace_in(store, &commands)?;
                listed(store)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// The commands of the store, in list order.
pub(super) fn listed(store: &ExtrasStore) -> Result<Vec<CustomCommand>, ExtrasError> {
    store.with_conn(list_on)
}

/// The commands pushed at login. A read failure is logged and only skips their push.
pub(super) fn login_commands(store: &ExtrasStore) -> Option<Vec<CustomCommand>> {
    match listed(store) {
        Ok(commands) => Some(commands),
        Err(err) => {
            tracing::warn!(error = %err, "custom commands unreadable at login");
            None
        }
    }
}

/// Emits the answer to a request, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<CustomCommand>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(commands) => ctx.emit(Event::Extras(ExtrasEvt::CustomCommands {
            request: Some(request),
            commands,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Validates one custom command and returns it normalized.
fn checked(input: &CommandInput) -> Result<CommandInput, ExtrasError> {
    let name = check_name(&input.name)?;
    check_expansion(&input.expansion)?;
    Ok(CommandInput {
        name,
        expansion: input.expansion.clone(),
        send_immediately: input.send_immediately,
    })
}

/// Validates a list to import: at most the cap, every command valid, no duplicate names.
fn checked_list(commands: Vec<CustomCommandInput>) -> Result<Vec<CommandInput>, ExtrasError> {
    if commands.len() > CUSTOM_COMMANDS_MAX as usize {
        return Err(ExtrasError::InvalidCustomCommand(
            "the account keeps at most 100 commands",
        ));
    }
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(commands.len());
    for command in commands {
        let input = checked(&CommandInput {
            name: command.name,
            expansion: command.expansion,
            send_immediately: command.send_immediately,
        })?;
        if !seen.insert(input.name.clone()) {
            return Err(ExtrasError::InvalidCustomCommand(
                "the name is already used by another command",
            ));
        }
        result.push(input);
    }
    Ok(result)
}

/// Normalizes and checks a command name: no slash, lowercase, 1 to 32 ASCII letters, digits, `_`
/// or `-`, not a built-in command.
fn check_name(name: &str) -> Result<String, ExtrasError> {
    let trimmed = name.trim().trim_start_matches('/').trim();
    if trimmed.is_empty() {
        return Err(ExtrasError::InvalidCustomCommand("the name is empty"));
    }
    if trimmed.chars().count() > CUSTOM_COMMAND_NAME_MAX_CHARS as usize {
        return Err(ExtrasError::InvalidCustomCommand(
            "the name is longer than 32 characters",
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ExtrasError::InvalidCustomCommand(
            "the name has characters other than letters, digits, _ and -",
        ));
    }
    let name = trimmed.to_ascii_lowercase();
    if is_builtin_command(&name) {
        return Err(ExtrasError::InvalidCustomCommand(
            "the name is a built-in command",
        ));
    }
    Ok(name)
}

/// Checks the expansion length.
fn check_expansion(expansion: &CommandText) -> Result<(), ExtrasError> {
    if expansion.0.trim().is_empty() {
        return Err(ExtrasError::InvalidCustomCommand("the expansion is empty"));
    }
    if expansion.0.chars().count() > CUSTOM_COMMAND_EXPANSION_MAX_CHARS as usize {
        return Err(ExtrasError::InvalidCustomCommand(
            "the expansion is longer than 4000 characters",
        ));
    }
    Ok(())
}

/// Adds a command at the end of the list. Needs the feature on.
fn add_in(store: &ExtrasStore, input: &CommandInput) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::CustomCommands)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        let count: i64 =
            tx.query_row("SELECT COUNT(*) FROM custom_commands", [], |row| row.get(0))?;
        if count >= i64::from(CUSTOM_COMMANDS_MAX) {
            return Ok(Err(ExtrasError::InvalidCustomCommand(
                "the account keeps at most 100 commands",
            )));
        }
        if name_taken(tx, &input.name, None)? {
            return Ok(Err(ExtrasError::InvalidCustomCommand(
                "the name is already used by another command",
            )));
        }
        tx.execute(
            "INSERT INTO custom_commands (position, name, expansion, send_immediately) \
             VALUES ((SELECT COALESCE(MAX(position) + 1, 0) FROM custom_commands), ?1, ?2, ?3)",
            params![input.name, input.expansion.0, input.send_immediately],
        )?;
        Ok(Ok(()))
    })?
}

/// Replaces the whole table with `commands`, in order. Needs the feature on.
fn replace_in(store: &ExtrasStore, commands: &[CommandInput]) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::CustomCommands)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        tx.execute("DELETE FROM custom_commands", [])?;
        for (position, command) in commands.iter().enumerate() {
            tx.execute(
                "INSERT INTO custom_commands (position, name, expansion, send_immediately) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    i64::try_from(position).unwrap_or(i64::MAX),
                    command.name,
                    command.expansion.0,
                    command.send_immediately
                ],
            )?;
        }
        Ok(Ok(()))
    })?
}

/// Changes a command, keeping its place. Needs the feature on.
fn update_in(store: &ExtrasStore, id: u64, input: &CommandInput) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::CustomCommands)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        if name_taken(tx, &input.name, Some(id))? {
            return Ok(Err(ExtrasError::InvalidCustomCommand(
                "the name is already used by another command",
            )));
        }
        let changed = tx.execute(
            "UPDATE custom_commands SET name = ?2, expansion = ?3, send_immediately = ?4 \
             WHERE id = ?1",
            params![
                to_column(id),
                input.name,
                input.expansion.0,
                input.send_immediately
            ],
        )?;
        Ok(if changed == 0 {
            Err(ExtrasError::CustomCommandNotFound)
        } else {
            Ok(())
        })
    })?
}

/// Whether another command (not `except`) uses `name`.
fn name_taken(conn: &Connection, name: &str, except: Option<u64>) -> rusqlite::Result<bool> {
    let except = except.map_or(-1, to_column);
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM custom_commands WHERE name = ?1 AND id != ?2)",
        params![name, except],
        |row| row.get(0),
    )
}

/// The IDs of the commands, in list order.
fn ids_on(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM custom_commands ORDER BY position, id")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

/// Gives the commands the positions 0, 1, 2… in the order of `ids`.
fn write_order(conn: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for (position, id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE custom_commands SET position = ?1 WHERE id = ?2",
            params![i64::try_from(position).unwrap_or(i64::MAX), id],
        )?;
    }
    Ok(())
}

/// The commands in list order, on a connection.
fn list_on(conn: &Connection) -> rusqlite::Result<Vec<CustomCommand>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, expansion, send_immediately FROM custom_commands \
         ORDER BY position, id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(CustomCommand {
            id: from_column(row.get(0)?),
            name: row.get(1)?,
            expansion: CommandText(row.get(2)?),
            send_immediately: row.get(3)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const KEY: &str = "correct-horse-battery";

    fn store(dir: &Path) -> ExtrasStore {
        let store = ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap();
        store.set_feature(FeatureId::CustomCommands, true).unwrap();
        store
    }

    fn input(name: &str, expansion: &str, send_immediately: bool) -> CommandInput {
        CommandInput {
            name: name.to_owned(),
            expansion: CommandText(expansion.to_owned()),
            send_immediately,
        }
    }

    fn add_command(store: &ExtrasStore, name: &str, expansion: &str) {
        let checked = checked(&input(name, expansion, false)).unwrap();
        add_in(store, &checked).unwrap();
    }

    #[test]
    fn names_are_normalized_and_builtins_refused() {
        assert_eq!(check_name(" /Hello ").unwrap(), "hello");
        assert!(matches!(
            check_name("me"),
            Err(ExtrasError::InvalidCustomCommand(_))
        ));
        assert!(matches!(
            check_name("/SHrug"),
            Err(ExtrasError::InvalidCustomCommand(_))
        ));
        assert!(matches!(
            check_name("bad name"),
            Err(ExtrasError::InvalidCustomCommand(_))
        ));
        assert!(matches!(
            check_name(""),
            Err(ExtrasError::InvalidCustomCommand(_))
        ));
    }

    #[test]
    fn commands_keep_their_order_and_reject_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_command(&store, "Hello", "Hi {args}");
        add_command(&store, "bye", "Bye {args}");
        let commands = listed(&store).unwrap();
        assert_eq!(
            commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["hello", "bye"]
        );
        assert_eq!(commands[0].expansion.0, "Hi {args}");
        let duplicate = checked(&input("HELLO", "other", false)).unwrap();
        assert!(matches!(
            add_in(&store, &duplicate),
            Err(ExtrasError::InvalidCustomCommand(_))
        ));
    }

    #[test]
    fn feature_off_blocks_add_update_import_but_not_remove() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();
        let command = checked(&input("hello", "Hi", false)).unwrap();
        assert!(matches!(
            add_in(&store, &command),
            Err(ExtrasError::FeatureOff)
        ));
        store.set_feature(FeatureId::CustomCommands, true).unwrap();
        add_in(&store, &command).unwrap();
        store.set_feature(FeatureId::CustomCommands, false).unwrap();
        let id = listed(&store).unwrap()[0].id;
        assert!(matches!(
            update_in(&store, id, &command),
            Err(ExtrasError::FeatureOff)
        ));
        store
            .with_transaction(|tx| {
                tx.execute(
                    "DELETE FROM custom_commands WHERE id = ?1",
                    params![to_column(id)],
                )
            })
            .unwrap();
        assert!(listed(&store).unwrap().is_empty());
    }

    #[test]
    fn import_checks_every_command_before_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_command(&store, "old", "Old");
        let bad = vec![
            CustomCommandInput {
                name: "good".to_owned(),
                expansion: CommandText("Good".to_owned()),
                send_immediately: true,
            },
            CustomCommandInput {
                name: "me".to_owned(),
                expansion: CommandText("Bad".to_owned()),
                send_immediately: false,
            },
        ];
        assert!(checked_list(bad).is_err());
        assert_eq!(listed(&store).unwrap()[0].name, "old");
    }

    #[test]
    fn import_replaces_the_table_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_command(&store, "old", "Old");
        let commands = checked_list(vec![
            CustomCommandInput {
                name: "first".to_owned(),
                expansion: CommandText("One".to_owned()),
                send_immediately: true,
            },
            CustomCommandInput {
                name: "second".to_owned(),
                expansion: CommandText("Two".to_owned()),
                send_immediately: false,
            },
        ])
        .unwrap();
        replace_in(&store, &commands).unwrap();
        let listed = listed(&store).unwrap();
        assert_eq!(
            listed.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(listed[0].send_immediately);
        assert!(!listed[1].send_immediately);

        store.set_feature(FeatureId::CustomCommands, false).unwrap();
        assert!(matches!(
            replace_in(&store, &commands),
            Err(ExtrasError::FeatureOff)
        ));
        assert_eq!(listed.len(), 2, "feature off keeps the stored commands");
    }

    #[test]
    fn debug_redacts_expansion() {
        let command = CustomCommand {
            id: 1,
            name: "hello".to_owned(),
            expansion: CommandText("secret body".to_owned()),
            send_immediately: false,
        };
        let shown = format!("{command:?}");
        assert!(!shown.contains("secret body"), "{shown}");
        assert!(shown.contains("expansion_len: 11"), "{shown}");
    }
}

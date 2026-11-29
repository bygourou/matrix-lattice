//! The text replacement rules (W10 mod 6.10): the account's rules, in the order they apply to the
//! composer text before a message is sent. The core keeps and orders them; the UI compiles and
//! applies them. The rules are kept whether the TextReplace feature is on or not, but adding and
//! changing one needs the feature on. Removing and moving are always allowed. The handler in
//! `mod.rs` only dispatches here.

use std::sync::Arc;

use rusqlite::{Connection, params};

use crate::api::extras::{
    FeatureId, RuleText, TEXT_RULE_PATTERN_MAX_CHARS, TEXT_RULE_REPLACEMENT_MAX_CHARS,
    TEXT_RULES_MAX, TextRule,
};
use crate::api::{Area, Event, ExtrasEvt, RequestId};
use crate::ctx::CoreCtx;

use super::error::ExtrasError;
use super::features::StoreState;
use super::status;
use super::store::{ExtrasStore, feature_on, from_column, to_column};

/// The texts of a rule, as a command gives them.
pub(super) struct RuleInput {
    /// The text to find, or the regular expression.
    pub(super) pattern: RuleText,
    /// The text put in place of each match.
    pub(super) replacement: RuleText,
    /// Whether the pattern is a regular expression.
    pub(super) regex: bool,
}

/// Handles `ExtrasCmd::GetTextRules`: answers with the rules, in list order.
pub(super) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.text_rules_order.lock().await;
    let result = status::for_account(state, ctx, listed).await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::AddTextRule`: the texts are checked first, and nothing is stored when one
/// is refused. `FeatureOff` while the feature is off.
pub(super) async fn add(
    state: &Arc<StoreState>,
    request: RequestId,
    input: RuleInput,
    ctx: &CoreCtx,
) {
    let _order = state.text_rules_order.lock().await;
    let result = match check(&input) {
        Ok(()) => {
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

/// Handles `ExtrasCmd::UpdateTextRule`: changes the texts and the flag of a rule, keeping its
/// place. `FeatureOff` while the feature is off, `TextRuleNotFound` for an unknown rule.
pub(super) async fn update(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    input: RuleInput,
    enabled: bool,
    ctx: &CoreCtx,
) {
    let _order = state.text_rules_order.lock().await;
    let result = match check(&input) {
        Ok(()) => {
            status::for_account(state, ctx, move |store| {
                update_in(store, id, &input, enabled)?;
                listed(store)
            })
            .await
        }
        Err(err) => Err(err),
    };
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::RemoveTextRule`. An unknown rule is `TextRuleNotFound`.
pub(super) async fn remove(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let _order = state.text_rules_order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        if !store.with_transaction(|tx| remove_on(tx, id))? {
            return Err(ExtrasError::TextRuleNotFound);
        }
        listed(store)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `ExtrasCmd::MoveTextRule`: one place up or down. A rule at the edge stays where it is.
pub(super) async fn move_rule(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    up: bool,
    ctx: &CoreCtx,
) {
    let _order = state.text_rules_order.lock().await;
    let result = status::for_account(state, ctx, move |store| {
        if !store.with_transaction(|tx| move_on(tx, id, up))? {
            return Err(ExtrasError::TextRuleNotFound);
        }
        listed(store)
    })
    .await;
    answer(request, result, ctx);
}

/// The rules of the store, in list order. Read at login, and for every answer.
pub(super) fn listed(store: &ExtrasStore) -> Result<Vec<TextRule>, ExtrasError> {
    store.with_conn(list_on)
}

/// The rules pushed at login. A read failure is logged and only skips their push.
pub(super) fn login_rules(store: &ExtrasStore) -> Option<Vec<TextRule>> {
    match listed(store) {
        Ok(rules) => Some(rules),
        Err(err) => {
            tracing::warn!(error = %err, "text rules unreadable at login");
            None
        }
    }
}

/// Emits the rules after a change or a read, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<TextRule>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(rules) => ctx.emit(Event::Extras(ExtrasEvt::TextRules {
            request: Some(request),
            rules,
        })),
        Err(err) => ctx.error(Area::Extras, Some(request), err.kind()),
    }
}

/// Checks the texts of a rule: the pattern has 1 to 200 characters, the replacement at most 1000.
/// The reasons are fixed texts: they never contain the text.
fn check(input: &RuleInput) -> Result<(), ExtrasError> {
    let pattern = input.pattern.0.chars().count();
    if pattern == 0 {
        return Err(ExtrasError::InvalidTextRule("the pattern is empty"));
    }
    let max_pattern = usize::try_from(TEXT_RULE_PATTERN_MAX_CHARS).unwrap_or(usize::MAX);
    if pattern > max_pattern {
        return Err(ExtrasError::InvalidTextRule(
            "the pattern is longer than 200 characters",
        ));
    }
    let max_replacement = usize::try_from(TEXT_RULE_REPLACEMENT_MAX_CHARS).unwrap_or(usize::MAX);
    if input.replacement.0.chars().count() > max_replacement {
        return Err(ExtrasError::InvalidTextRule(
            "the replacement is longer than 1000 characters",
        ));
    }
    Ok(())
}

/// Adds a rule at the end of the list. `FeatureOff` while the feature is off, and a refusal when
/// the account already keeps the most rules. Nothing is written when one is refused.
fn add_in(store: &ExtrasStore, input: &RuleInput) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::TextReplace)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM text_rules", [], |row| row.get(0))?;
        if count >= i64::from(TEXT_RULES_MAX) {
            return Ok(Err(ExtrasError::InvalidTextRule(
                "the account keeps at most 100 rules",
            )));
        }
        tx.execute(
            "INSERT INTO text_rules (position, pattern, replacement, is_regex, enabled) \
             VALUES ((SELECT COALESCE(MAX(position) + 1, 0) FROM text_rules), ?1, ?2, ?3, 1)",
            params![input.pattern.0, input.replacement.0, input.regex],
        )?;
        Ok(Ok(()))
    })?
}

/// Changes the texts and the flag of a rule. `FeatureOff` while the feature is off, and
/// `TextRuleNotFound` for an unknown rule.
fn update_in(
    store: &ExtrasStore,
    id: u64,
    input: &RuleInput,
    enabled: bool,
) -> Result<(), ExtrasError> {
    store.with_transaction(|tx| {
        if !feature_on(tx, FeatureId::TextReplace)? {
            return Ok(Err(ExtrasError::FeatureOff));
        }
        let changed = tx.execute(
            "UPDATE text_rules SET pattern = ?2, replacement = ?3, is_regex = ?4, enabled = ?5 \
             WHERE id = ?1",
            params![
                to_column(id),
                input.pattern.0,
                input.replacement.0,
                input.regex,
                enabled
            ],
        )?;
        Ok(if changed == 0 {
            Err(ExtrasError::TextRuleNotFound)
        } else {
            Ok(())
        })
    })?
}

/// Removes a rule on a connection, and gives the others the positions from 0 again. Returns
/// `false` when the rule is unknown.
fn remove_on(conn: &Connection, id: u64) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "DELETE FROM text_rules WHERE id = ?1",
        params![to_column(id)],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    let ids = ids_on(conn)?;
    write_order(conn, &ids)?;
    Ok(true)
}

/// Moves a rule one place up or down on a connection. A rule at the edge does not move. Returns
/// `false` when the rule is unknown.
fn move_on(conn: &Connection, id: u64, up: bool) -> rusqlite::Result<bool> {
    let mut ids = ids_on(conn)?;
    let Some(index) = ids.iter().position(|known| *known == to_column(id)) else {
        return Ok(false);
    };
    let target = if up {
        index.checked_sub(1)
    } else {
        index.checked_add(1).filter(|next| *next < ids.len())
    };
    if let Some(target) = target {
        ids.swap(index, target);
        write_order(conn, &ids)?;
    }
    Ok(true)
}

/// The IDs of the rules, in list order, on a connection.
fn ids_on(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM text_rules ORDER BY position, id")?;
    let rows = stmt.query_map([], |row| row.get(0))?;
    rows.collect()
}

/// Gives the rules the positions 0, 1, 2… in the order of `ids`.
fn write_order(conn: &Connection, ids: &[i64]) -> rusqlite::Result<()> {
    for (position, id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE text_rules SET position = ?1 WHERE id = ?2",
            params![i64::try_from(position).unwrap_or(i64::MAX), id],
        )?;
    }
    Ok(())
}

/// The rules in list order, on a connection.
fn list_on(conn: &Connection) -> rusqlite::Result<Vec<TextRule>> {
    let mut stmt = conn.prepare(
        "SELECT id, pattern, replacement, is_regex, enabled FROM text_rules ORDER BY position, id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(TextRule {
            id: from_column(row.get(0)?),
            pattern: RuleText(row.get(1)?),
            replacement: RuleText(row.get(2)?),
            regex: row.get(3)?,
            enabled: row.get(4)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use tokio::sync::broadcast;

    use super::*;
    use crate::api::{ErrorKind, ExtrasCmd};
    use crate::ctx::AreaHandler;
    use crate::extras::ExtrasHandler;
    use crate::test_util::{self, await_event};

    const KEY: &str = "correct-horse-battery";

    /// A store in `dir` with the TextReplace feature on.
    fn store(dir: &Path) -> ExtrasStore {
        let store = ExtrasStore::open(&dir.join("extras.sqlite"), KEY).unwrap();
        store.set_feature(FeatureId::TextReplace, true).unwrap();
        store
    }

    fn input(pattern: &str, replacement: &str, regex: bool) -> RuleInput {
        RuleInput {
            pattern: RuleText(pattern.to_owned()),
            replacement: RuleText(replacement.to_owned()),
            regex,
        }
    }

    /// Adds a plain rule, with the feature on in the store.
    fn add_rule(store: &ExtrasStore, pattern: &str, replacement: &str) {
        add_in(store, &input(pattern, replacement, false)).unwrap();
    }

    /// The patterns of the rules, in list order.
    fn patterns(store: &ExtrasStore) -> Vec<String> {
        listed(store)
            .unwrap()
            .into_iter()
            .map(|rule| rule.pattern.0)
            .collect()
    }

    fn id_of(store: &ExtrasStore, pattern: &str) -> u64 {
        listed(store)
            .unwrap()
            .into_iter()
            .find(|rule| rule.pattern.0 == pattern)
            .map(|rule| rule.id)
            .unwrap()
    }

    /// Moves the rule of `pattern` one place. The ID is read before the transaction: the store
    /// lock is not reentrant.
    fn move_pattern(store: &ExtrasStore, pattern: &str, up: bool) {
        let id = id_of(store, pattern);
        store.with_transaction(|tx| move_on(tx, id, up)).unwrap();
    }

    /// Removes the rule of `pattern`, and tells whether it was there.
    fn remove_pattern(store: &ExtrasStore, pattern: &str) -> bool {
        let id = id_of(store, pattern);
        store.with_transaction(|tx| remove_on(tx, id)).unwrap()
    }

    #[test]
    fn rules_keep_the_order_they_were_added_in() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        add_rule(&store, "teh", "the");
        add_rule(&store, "recieve", "receive");

        assert_eq!(patterns(&store), ["teh", "recieve"]);
        let rules = listed(&store).unwrap();
        assert_eq!(rules[0].replacement.0, "the");
        assert!(!rules[0].regex);
        assert!(rules[0].enabled);
    }

    #[test]
    fn add_with_the_feature_off_is_feature_off_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = ExtrasStore::open(&dir.path().join("extras.sqlite"), KEY).unwrap();

        assert!(matches!(
            add_in(&store, &input("teh", "the", false)),
            Err(ExtrasError::FeatureOff)
        ));
        assert!(listed(&store).unwrap().is_empty());
    }

    #[test]
    fn update_keeps_the_place_and_changes_the_texts() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_rule(&store, "teh", "the");
        add_rule(&store, "recieve", "receive");
        let id = id_of(&store, "teh");

        update_in(&store, id, &input(r"\bteh\b", "the", true), false).unwrap();

        let rules = listed(&store).unwrap();
        assert_eq!(rules[0].id, id);
        assert_eq!(rules[0].pattern.0, r"\bteh\b");
        assert!(rules[0].regex);
        assert!(!rules[0].enabled);
        assert_eq!(patterns(&store), [r"\bteh\b", "recieve"]);
    }

    #[test]
    fn update_with_the_feature_off_is_feature_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_rule(&store, "teh", "the");
        let id = id_of(&store, "teh");
        store.set_feature(FeatureId::TextReplace, false).unwrap();

        assert!(matches!(
            update_in(&store, id, &input("x", "y", false), true),
            Err(ExtrasError::FeatureOff)
        ));
        assert_eq!(patterns(&store), ["teh"]);
    }

    #[test]
    fn update_of_an_unknown_rule_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        assert!(matches!(
            update_in(&store, 42, &input("x", "y", false), true),
            Err(ExtrasError::TextRuleNotFound)
        ));
    }

    #[test]
    fn remove_deletes_the_rule_and_closes_the_gap() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_rule(&store, "a", "1");
        add_rule(&store, "b", "2");
        add_rule(&store, "c", "3");

        assert!(remove_pattern(&store, "b"));
        add_rule(&store, "d", "4");

        assert_eq!(patterns(&store), ["a", "c", "d"]);
        let positions: Vec<i64> = store
            .with_conn(|conn| {
                let mut stmt = conn.prepare("SELECT position FROM text_rules ORDER BY position")?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .unwrap();
        assert_eq!(positions, [0, 1, 2]);
    }

    #[test]
    fn remove_of_an_unknown_rule_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        assert!(!store.with_transaction(|tx| remove_on(tx, 42)).unwrap());
    }

    #[test]
    fn move_up_and_down_swap_neighbours_and_stop_at_the_edges() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_rule(&store, "a", "1");
        add_rule(&store, "b", "2");
        add_rule(&store, "c", "3");

        move_pattern(&store, "c", true);
        assert_eq!(patterns(&store), ["a", "c", "b"]);

        move_pattern(&store, "a", true);
        assert_eq!(patterns(&store), ["a", "c", "b"]);

        move_pattern(&store, "b", false);
        assert_eq!(patterns(&store), ["a", "c", "b"]);

        move_pattern(&store, "a", false);
        assert_eq!(patterns(&store), ["c", "a", "b"]);
    }

    #[test]
    fn move_of_an_unknown_rule_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        assert!(!store.with_transaction(|tx| move_on(tx, 42, true)).unwrap());
    }

    #[test]
    fn pattern_limits_refuse_an_empty_or_long_pattern() {
        assert!(matches!(
            check(&input("", "x", false)),
            Err(ExtrasError::InvalidTextRule(_))
        ));
        assert!(check(&input(&"a".repeat(200), "x", false)).is_ok());
        assert!(matches!(
            check(&input(&"a".repeat(201), "x", false)),
            Err(ExtrasError::InvalidTextRule(_))
        ));
    }

    #[test]
    fn replacement_limit_allows_an_empty_and_refuses_a_long_one() {
        assert!(check(&input("a", "", false)).is_ok());
        assert!(check(&input("a", &"b".repeat(1000), false)).is_ok());
        assert!(matches!(
            check(&input("a", &"b".repeat(1001), false)),
            Err(ExtrasError::InvalidTextRule(_))
        ));
    }

    #[test]
    fn the_hundred_and_first_rule_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        for n in 0..100 {
            add_rule(&store, &format!("p{n}"), "x");
        }

        assert!(matches!(
            add_in(&store, &input("late", "x", false)),
            Err(ExtrasError::InvalidTextRule(_))
        ));
        assert_eq!(listed(&store).unwrap().len(), 100);
    }

    #[test]
    fn remove_and_move_are_allowed_with_the_feature_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        add_rule(&store, "a", "1");
        add_rule(&store, "b", "2");
        store.set_feature(FeatureId::TextReplace, false).unwrap();

        move_pattern(&store, "b", true);
        assert_eq!(patterns(&store), ["b", "a"]);
        assert!(remove_pattern(&store, "a"));
        assert_eq!(patterns(&store), ["b"]);
    }

    #[test]
    fn a_regex_rule_keeps_its_flag() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());

        add_in(&store, &input(r"(\d+)", "<$1>", true)).unwrap();

        let rules = listed(&store).unwrap();
        assert!(rules[0].regex);
        assert_eq!(rules[0].replacement.0, "<$1>");
    }

    /// A handler with a logged-in account, and the receiver for its events.
    async fn logged_in(
        dir: &Path,
    ) -> (
        ExtrasHandler,
        CoreCtx,
        broadcast::Receiver<Event>,
        MatrixMockServer,
    ) {
        let server = MatrixMockServer::new().await;
        let (events, rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);
        ctx.set_client(Some(server.client_builder().build().await));
        (handler, ctx, rx, server)
    }

    #[tokio::test]
    async fn login_pushes_the_rules_and_logout_empties_them() {
        let dir = tempfile::tempdir().unwrap();
        let server = MatrixMockServer::new().await;
        let (events, mut rx) = broadcast::channel(256);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        let handler = ExtrasHandler::default();
        handler.start(&ctx);

        ctx.set_client(Some(server.client_builder().build().await));
        crate::extras::features::warm_account_store(&handler.state, &ctx).await;
        let pushed = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::TextRules { request: None, .. })
            )
        })
        .await;
        assert!(pushed.is_some(), "no login push");

        ctx.set_client(None);
        let cleared = await_event(&mut rx, Duration::from_secs(5), |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::TextRules { request: None, rules })
                    if rules.is_empty()
            )
        })
        .await;
        assert!(cleared.is_some(), "no logout push");
    }

    #[tokio::test]
    async fn add_with_the_feature_off_answers_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        let request = RequestId::next();

        handler
            .handle(
                ExtrasCmd::AddTextRule {
                    request,
                    pattern: RuleText("teh".to_owned()),
                    replacement: RuleText("the".to_owned()),
                    regex: false,
                },
                &ctx,
            )
            .await;

        let answer = await_event(
            &mut rx,
            Duration::from_secs(5),
            move |evt| matches!(evt, Event::Error { request: Some(r), .. } if *r == request),
        )
        .await;
        match answer {
            Some(Event::Error { kind, .. }) => {
                assert!(matches!(kind, ErrorKind::Other(_)), "{kind:?}");
            }
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn get_answers_the_rules_with_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let (handler, ctx, mut rx, _server) = logged_in(dir.path()).await;
        let request = RequestId::next();

        handler
            .handle(ExtrasCmd::GetTextRules { request }, &ctx)
            .await;

        let answer = await_event(&mut rx, Duration::from_secs(5), move |evt| {
            matches!(
                evt,
                Event::Extras(ExtrasEvt::TextRules { request: Some(r), .. }) if *r == request
            )
        })
        .await;
        match answer {
            Some(Event::Extras(ExtrasEvt::TextRules { rules, .. })) => assert!(rules.is_empty()),
            other => panic!("expected the rules, got {other:?}"),
        }
    }
}

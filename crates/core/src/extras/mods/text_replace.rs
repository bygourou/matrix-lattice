//! The text replacement rules (W10 mod 6.10): the account's rules, in the order they apply to the
//! composer text before a message is sent. The core keeps and orders them; the UI compiles and
//! applies them. The rules are kept whether the TextReplace feature is on or not, but adding and
//! changing one needs the feature on. Removing and moving are always allowed. The worked example of
//! a mod with one file (`docs/rules/mods.md`).

use std::sync::Arc;

use rusqlite::{Connection, params};

use crate::api::extras::{
    FeatureId, RuleText, TEXT_RULE_PATTERN_MAX_CHARS, TEXT_RULE_REPLACEMENT_MAX_CHARS,
    TEXT_RULES_MAX, TextReplaceCmd, TextReplaceEvt, TextRule,
};
use crate::api::{Area, Event, RequestId};
use crate::ctx::CoreCtx;

use super::super::error::ExtrasError;
use super::super::features::StoreState;
use super::super::status;
use super::super::store::{ExtrasStore, feature_on, from_column, to_column};
use super::{Account, ModHooks};

/// The state of the mod.
#[derive(Debug, Default)]
pub(in crate::extras) struct Mod {
    /// Held across a rule change or read and its answer, and across the login push of the rules,
    /// so the lists leave in the order the store changed.
    order: tokio::sync::Mutex<()>,
}

impl ModHooks for Mod {
    async fn login(&self, account: &Account) {
        let _order = self.order.lock().await;
        if let Some(rules) = account.read("text rules", listed).await {
            account.push(event(None, rules));
        }
    }

    fn logout(&self, ctx: &CoreCtx) {
        ctx.emit(event(None, Vec::new()));
    }
}

/// Handles a command of the mod.
pub(super) async fn handle(state: &Arc<StoreState>, cmd: TextReplaceCmd, ctx: &CoreCtx) {
    let _order = state.mods.text_replace.order.lock().await;
    match cmd {
        TextReplaceCmd::List { request } => get(state, request, ctx).await,
        TextReplaceCmd::Add {
            request,
            pattern,
            replacement,
            regex,
        } => {
            let input = RuleInput {
                pattern,
                replacement,
                regex,
            };
            add(state, request, input, ctx).await;
        }
        TextReplaceCmd::Update {
            request,
            id,
            pattern,
            replacement,
            regex,
            enabled,
        } => {
            let input = RuleInput {
                pattern,
                replacement,
                regex,
            };
            update(state, request, id, input, enabled, ctx).await;
        }
        TextReplaceCmd::Remove { request, id } => remove(state, request, id, ctx).await,
        TextReplaceCmd::Move { request, id, up } => move_rule(state, request, id, up, ctx).await,
    }
}

/// The texts of a rule, as a command gives them.
struct RuleInput {
    /// The text to find, or the regular expression.
    pattern: RuleText,
    /// The text put in place of each match.
    replacement: RuleText,
    /// Whether the pattern is a regular expression.
    regex: bool,
}

/// Handles `TextReplaceCmd::List`: answers with the rules, in list order.
async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let result = status::for_account(state, ctx, listed).await;
    answer(request, result, ctx);
}

/// Handles `TextReplaceCmd::Add`: the texts are checked first, and nothing is stored when one
/// is refused. `FeatureOff` while the feature is off.
async fn add(state: &Arc<StoreState>, request: RequestId, input: RuleInput, ctx: &CoreCtx) {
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

/// Handles `TextReplaceCmd::Update`: changes the texts and the flag of a rule, keeping its
/// place. `FeatureOff` while the feature is off, `TextRuleNotFound` for an unknown rule.
async fn update(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    input: RuleInput,
    enabled: bool,
    ctx: &CoreCtx,
) {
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

/// Handles `TextReplaceCmd::Remove`. An unknown rule is `TextRuleNotFound`.
async fn remove(state: &Arc<StoreState>, request: RequestId, id: u64, ctx: &CoreCtx) {
    let result = status::for_account(state, ctx, move |store| {
        if !store.with_transaction(|tx| remove_on(tx, id))? {
            return Err(ExtrasError::TextRuleNotFound);
        }
        listed(store)
    })
    .await;
    answer(request, result, ctx);
}

/// Handles `TextReplaceCmd::Move`: one place up or down. A rule at the edge stays where it is.
async fn move_rule(state: &Arc<StoreState>, request: RequestId, id: u64, up: bool, ctx: &CoreCtx) {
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
fn listed(store: &ExtrasStore) -> Result<Vec<TextRule>, ExtrasError> {
    store.with_conn(list_on)
}

/// The `Rules` event, answering `request` or pushed when it is `None`.
fn event(request: Option<RequestId>, rules: Vec<TextRule>) -> Event {
    TextReplaceEvt::Rules { request, rules }.into()
}

/// Emits the rules after a change or a read, or the error the UI can show.
fn answer(request: RequestId, result: Result<Vec<TextRule>, ExtrasError>, ctx: &CoreCtx) {
    match result {
        Ok(rules) => ctx.emit(event(Some(request), rules)),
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

    use matrix_sdk::ruma::{owned_device_id, owned_user_id};

    use super::*;
    use crate::api::extras::ModEvt;
    use crate::api::{ErrorKind, ExtrasEvt};
    use crate::extras::extras_test::logged_in;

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

    /// Whether `event` is a push of the rules (no request) with `count` rules.
    fn pushes(event: &Event, count: usize) -> bool {
        matches!(
            event,
            Event::Extras(ExtrasEvt::Mod(ModEvt::TextReplace(TextReplaceEvt::Rules {
                request: None,
                rules,
            }))) if rules.len() == count
        )
    }

    /// The command that adds the rule `teh` to `the`.
    fn add_teh(request: RequestId) -> TextReplaceCmd {
        TextReplaceCmd::Add {
            request,
            pattern: RuleText("teh".to_owned()),
            replacement: RuleText("the".to_owned()),
            regex: false,
        }
    }

    #[tokio::test]
    async fn login_pushes_the_rules_and_logout_empties_them() {
        let mut account = logged_in().await;
        account.pushed(|event| pushes(event, 0)).await;
        account.turn_on(FeatureId::TextReplace).await;
        account.send(add_teh).await;

        account.log_out();
        account.pushed(|event| pushes(event, 0)).await;

        account
            .ctx
            .set_client(Some(account.server.client_builder().build().await));
        account.pushed(|event| pushes(event, 1)).await;
    }

    #[tokio::test]
    async fn switching_accounts_empties_the_rules_before_the_next_login() {
        let mut account = logged_in().await;
        account.pushed(|event| pushes(event, 0)).await;
        account.turn_on(FeatureId::TextReplace).await;
        account.send(add_teh).await;

        // The watcher sees the second client only: the logout in between is missed.
        let other = account
            .server
            .client_builder()
            .logged_in_with_token(
                "other-token".to_owned(),
                owned_user_id!("@other:example.org"),
                owned_device_id!("OTHER"),
            )
            .build()
            .await;
        account.ctx.set_client(Some(other));

        // One empty push from the logout, then one from the login of the empty account.
        account.pushed(|event| pushes(event, 0)).await;
        account.pushed(|event| pushes(event, 0)).await;
    }

    #[tokio::test]
    async fn add_answers_the_rules_and_needs_the_feature() {
        let mut account = logged_in().await;
        assert!(matches!(
            account.send(add_teh).await,
            Event::Error {
                kind: ErrorKind::Other(_),
                ..
            }
        ));

        account.turn_on(FeatureId::TextReplace).await;
        let answer = account.send(add_teh).await;

        match answer {
            Event::Extras(ExtrasEvt::Mod(ModEvt::TextReplace(TextReplaceEvt::Rules {
                request: Some(_),
                rules,
            }))) => assert_eq!(rules.len(), 1),
            other => panic!("expected the rules, got {other:?}"),
        }
    }
}

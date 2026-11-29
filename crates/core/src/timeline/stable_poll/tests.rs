use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::poll::start::PollContentBlock;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, UInt, user_id};
use serde_json::json;

use super::*;

fn poll(max_selections: u64) -> PollContentBlock {
    serde_json::from_value(json!({
        "question": { "m.text": [{ "body": "Lunch?" }] },
        "kind": "m.disclosed",
        "max_selections": max_selections,
        "answers": [
            { "m.id": "0", "m.text": [{ "body": "Pizza" }] },
            { "m.id": "1", "m.text": [{ "body": "Soup" }] }
        ]
    }))
    .expect("poll content")
}

fn ts(ms: u64) -> MilliSecondsSinceUnixEpoch {
    MilliSecondsSinceUnixEpoch(UInt::try_from(ms).expect("fits"))
}

fn response(sender: &str, at: u64, selections: &[&str]) -> Response {
    Response {
        sender: OwnedUserId::try_from(sender).expect("user id"),
        ts: ts(at),
        selections: selections.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn end(sender: &str, at: u64) -> End {
    End {
        sender: OwnedUserId::try_from(sender).expect("user id"),
        ts: ts(at),
    }
}

const CREATOR: &str = "@alice:localhost";

#[test]
fn fold_counts_the_last_response_of_each_user() {
    let responses = [
        response("@bob:localhost", 10, &["0"]),
        response("@bob:localhost", 20, &["1"]),
        response("@carol:localhost", 15, &["1"]),
    ];
    let tally = fold(
        &poll(1),
        user_id!("@alice:localhost"),
        &responses,
        &[],
        |_| false,
    );
    assert!(!tally.ended);
    assert!(tally.votes.get("0").is_none_or(Vec::is_empty));
    assert_eq!(tally.votes["1"].len(), 2);
}

#[test]
fn fold_ignores_unknown_answers_and_votes_after_the_end() {
    let responses = [
        response("@bob:localhost", 10, &["nope"]),
        response("@carol:localhost", 10, &["0"]),
        response("@dave:localhost", 30, &["0"]),
    ];
    let ends = [end(CREATOR, 20)];
    let tally = fold(
        &poll(1),
        user_id!("@alice:localhost"),
        &responses,
        &ends,
        |_| false,
    );
    assert!(tally.ended);
    assert_eq!(tally.votes["0"].len(), 1);
}

#[test]
fn fold_does_not_close_on_the_end_of_a_stranger() {
    let ends = [end("@bob:localhost", 20)];
    let tally = fold(&poll(1), user_id!("@alice:localhost"), &[], &ends, |_| {
        false
    });
    assert!(!tally.ended);
    let moderated = fold(&poll(1), user_id!("@alice:localhost"), &[], &ends, |_| true);
    assert!(moderated.ended);
}

#[test]
fn to_vm_counts_votes_and_marks_the_own_ones() {
    let responses = [
        response("@bob:localhost", 10, &["1"]),
        response(CREATOR, 11, &["1"]),
    ];
    let tally = fold(
        &poll(1),
        user_id!("@alice:localhost"),
        &responses,
        &[],
        |_| false,
    );
    let vm = to_vm(&poll(1), Some(&tally), Some(user_id!("@alice:localhost")));
    assert_eq!(vm.question, "Lunch?");
    assert_eq!(vm.kind, PollKind::Disclosed);
    assert_eq!(vm.total_votes, 2);
    assert_eq!(vm.answers[0].votes, 0);
    assert_eq!(vm.answers[1].votes, 2);
    assert_eq!(vm.answers[1].text, "Soup");
    assert_eq!(vm.own_votes, vec!["1".to_owned()]);
    assert!(!vm.ended);
}

#[test]
fn to_vm_shows_an_unread_poll_open_without_votes() {
    let vm = to_vm(&poll(1), None, None);
    assert_eq!(vm.total_votes, 0);
    assert!(!vm.ended);
    assert_eq!(vm.answers.len(), 2);
}

#[test]
fn only_a_new_stable_start_passes_the_filter() {
    let start = json!({
        "type": "m.poll.start", "event_id": "$p:localhost", "sender": CREATOR,
        "origin_server_ts": 1,
        "content": {
            "m.poll": serde_json::to_value(poll(1)).expect("json"),
            "m.text": [{ "body": "Lunch?" }]
        }
    });
    let mut edit = start.clone();
    edit["content"]["m.new_content"] = start["content"].clone();
    edit["content"]["m.relates_to"] =
        json!({ "rel_type": "m.replace", "event_id": "$p:localhost" });
    let parse = |value: serde_json::Value| -> AnySyncTimelineEvent {
        serde_json::from_value(value).expect("event")
    };
    assert!(is_new_start(&parse(start)));
    assert!(!is_new_start(&parse(edit)));
}

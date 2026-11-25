//! MatrixRTC membership of a room call: the state event that says a device is in the call, and
//! the reading of those events into the list the UI shows.
//!
//! The content is written as the JSON Element Call writes it, not as ruma's typed membership: the
//! typed builder picks another focus selection and has no membership ID.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::serde::Raw;
use serde::Deserialize;
use serde_json::{Value, json};

use super::CallsError;
use crate::api::calls::{CallIntent, CallMemberVm};
use crate::api::{DeviceId, UserId};

/// The state event type of a membership (MSC3401).
const MEMBER_EVENT_TYPE: &str = "org.matrix.msc3401.call.member";
/// The call ID of a room call: the empty string, as Element Call sends it.
const CALL_ID: &str = "";
/// The lifetime of a membership when the event does not say: 4 hours, as Element Call sends it.
const EXPIRES_MS: u64 = 14_400_000;

/// A membership read from the room state.
#[allow(dead_code)] // used by 8.1b
pub(crate) struct StateMember {
    /// The user who sent the event, which must be the user of the state key.
    pub user: String,
    /// The state key, `_@user:server_DEVICE_m.call`.
    pub state_key: String,
    /// The content of the event: `{}` for a leave, else the membership fields.
    pub content: Value,
    /// When the event was sent, in milliseconds since the Unix epoch.
    pub origin_ts: u64,
}

/// The state key of the membership of `device_id` for `user_id`, in the form
/// `_@user:server_DEVICE_m.call`.
pub fn state_key(user_id: &str, device_id: &str) -> Result<String, CallsError> {
    OwnedUserId::try_from(user_id).map_err(|_| CallsError::InvalidId(user_id.to_owned()))?;
    Ok(format!("_{user_id}_{device_id}_m.call"))
}

/// The content that joins a room call from `device_id` of `user_id`.
///
/// The LiveKit focus is at `service_url`, with the room as the alias. `sfu_url` is the SFU the
/// device connects to, when known. `intent` is the media the call starts with.
pub fn join_content(
    user_id: &str,
    device_id: &str,
    service_url: &str,
    sfu_url: Option<&str>,
    room_id: &str,
    intent: &CallIntent,
) -> Value {
    let mut focus = json!({
        "type": "livekit",
        "livekit_alias": room_id,
        "livekit_service_url": service_url,
    });
    if let Some(url) = sfu_url {
        focus["url"] = json!(url);
    }
    json!({
        "application": "m.call",
        "call_id": CALL_ID,
        "scope": "m.room",
        "device_id": device_id,
        "expires": EXPIRES_MS,
        "m.call.intent": intent_name(intent),
        "membershipID": format!("{user_id}:{device_id}"),
        "focus_active": {"type": "livekit", "focus_selection": "multi_sfu"},
        "foci_preferred": [focus],
    })
}

/// The content that leaves the call: an empty object under the same state key.
pub fn leave_content() -> Value {
    json!({})
}

/// The wire name of a call intent.
fn intent_name(intent: &CallIntent) -> &'static str {
    match intent {
        CallIntent::Audio => "audio",
        CallIntent::Video => "video",
    }
}

/// Sends the membership `content` under `state_key` in `room`.
pub async fn send_membership(
    room: &Room,
    state_key: &str,
    content: Value,
) -> Result<(), CallsError> {
    room.send_state_event_raw(MEMBER_EVENT_TYPE, state_key, content)
        .await?;
    Ok(())
}

/// The devices in the room call of `room` right now, read from the room state.
///
/// Reads the state the client holds (no request is sent). Events that do not parse are skipped.
#[allow(dead_code)] // used by 8.1b
pub(crate) async fn read_members(
    room: &Room,
    now_ms: u64,
) -> Result<Vec<CallMemberVm>, CallsError> {
    let events = room.get_state_events(MEMBER_EVENT_TYPE.into()).await?;
    let members: Vec<StateMember> = events
        .iter()
        .filter_map(|event| match event {
            RawAnySyncOrStrippedState::Sync(raw) => parse_member(raw),
            RawAnySyncOrStrippedState::Stripped(_) => None,
        })
        .collect();
    Ok(active_members(&members, now_ms))
}

/// The fields of a membership event that the calls area reads.
#[derive(Deserialize)]
#[allow(dead_code)] // used by 8.1b
struct MemberEvent {
    sender: String,
    state_key: String,
    origin_server_ts: u64,
    content: Value,
}

/// Reads one state event. `None` when the event does not have the expected fields.
#[allow(dead_code)] // used by 8.1b
fn parse_member(raw: &Raw<AnySyncStateEvent>) -> Option<StateMember> {
    // The event type is a custom one, so the cast check of the SDK does not apply.
    let event: MemberEvent = raw.deserialize_as_unchecked().ok()?;
    Some(StateMember {
        user: event.sender,
        state_key: event.state_key,
        content: event.content,
        origin_ts: event.origin_server_ts,
    })
}

/// Splits a state key `_@user:server_DEVICE_m.call` into the user and the device. User IDs can
/// hold `_`, so the device is what follows the last `_`. `None` when the key has another shape.
#[allow(dead_code)] // used by 8.1b
fn split_state_key(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix('_')?.strip_suffix("_m.call")?;
    let (user, device) = rest.rsplit_once('_')?;
    (!user.is_empty() && !device.is_empty()).then_some((user, device))
}

/// The live room-call memberships among `members`, one per device.
///
/// A membership counts when it is an `m.call` with a `device_id`, and it is live until its
/// `created_ts` (or the event time without it) plus its `expires` (4 hours without it). The check
/// uses `now_ms`, not the clock, so it can be tested. A leave (`{}`) counts for nothing. The user
/// and the device come from the state key, and the event is dropped when the sender is another user
/// or the content names another device. When one device appears twice, the newest join is kept.
#[allow(dead_code)] // used by 8.1b
pub(crate) fn active_members(members: &[StateMember], now_ms: u64) -> Vec<CallMemberVm> {
    let mut kept: Vec<CallMemberVm> = Vec::new();
    let mut index: HashMap<(UserId, DeviceId), usize> = HashMap::new();
    for vm in members
        .iter()
        .filter_map(|member| live_member(member, now_ms))
    {
        match index.entry((vm.user.clone(), vm.device.clone())) {
            Entry::Occupied(slot) => {
                let known = &mut kept[*slot.get()];
                if vm.joined_at_ms > known.joined_at_ms {
                    *known = vm;
                }
            }
            Entry::Vacant(slot) => {
                slot.insert(kept.len());
                kept.push(vm);
            }
        }
    }
    kept
}

/// The device of `member` as a listed device, when the event is a live and consistent membership.
#[allow(dead_code)] // used by 8.1b
fn live_member(member: &StateMember, now_ms: u64) -> Option<CallMemberVm> {
    let (key_user, key_device) = split_state_key(&member.state_key)?;
    // A member may only speak for itself.
    if key_user != member.user {
        return None;
    }
    let content = &member.content;
    if content.get("application")?.as_str()? != "m.call" {
        return None;
    }
    let device = content.get("device_id")?.as_str()?;
    if device != key_device {
        return None;
    }
    let created = content
        .get("created_ts")
        .and_then(Value::as_u64)
        .unwrap_or(member.origin_ts);
    let expires = content
        .get("expires")
        .and_then(Value::as_u64)
        .unwrap_or(EXPIRES_MS);
    (created.saturating_add(expires) > now_ms).then(|| CallMemberVm {
        user: UserId::from(member.user.as_str()),
        device: DeviceId::from(device),
        joined_at_ms: Some(created),
    })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::Client;
    use matrix_sdk::ruma::RoomId;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use wiremock::matchers::{body_partial_json, method, path, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const ROOM: &str = "!room:localhost";
    const SERVICE: &str = "https://livekit.example";

    /// A membership of `user` from `device`, sent at `origin` by Element Call's shape.
    fn joined(user: &str, device: &str, origin: u64) -> StateMember {
        StateMember {
            user: user.to_owned(),
            state_key: state_key(user, device).unwrap(),
            content: join_content(user, device, SERVICE, None, ROOM, &CallIntent::Video),
            origin_ts: origin,
        }
    }

    /// The live devices that a sync-shaped membership event reads as, through the parser.
    fn read_event(event: Value) -> Vec<CallMemberVm> {
        let raw: Raw<AnySyncStateEvent> = serde_json::from_str(&event.to_string()).unwrap();
        let members: Vec<StateMember> = parse_member(&raw).into_iter().collect();
        active_members(&members, 1200)
    }

    /// A sync-shaped state event `event_id` of `sender` under `state_key`, sent at 1000 ms.
    fn member_event(event_id: &str, sender: &str, state_key: &str, content: Value) -> Value {
        json!({
            "type": MEMBER_EVENT_TYPE,
            "state_key": state_key,
            "sender": sender,
            "event_id": event_id,
            "origin_server_ts": 1000,
            "content": content,
        })
    }

    #[test]
    fn state_key_has_the_membership_format() {
        let key = state_key("@alice:localhost", "DEVICEID").unwrap();

        assert_eq!(key, "_@alice:localhost_DEVICEID_m.call");
    }

    #[test]
    fn state_key_rejects_an_invalid_user() {
        let result = state_key("alice", "DEVICEID");
        assert!(matches!(result, Err(CallsError::InvalidId(_))));
    }

    #[test]
    fn join_content_has_the_element_call_shape() {
        let value = join_content(
            "@alice:localhost",
            "DEVICEID",
            SERVICE,
            None,
            ROOM,
            &CallIntent::Video,
        );

        assert_eq!(value["application"], "m.call");
        assert_eq!(value["call_id"], "");
        assert_eq!(value["scope"], "m.room");
        assert_eq!(value["device_id"], "DEVICEID");
        assert_eq!(value["expires"], 14_400_000);
        assert_eq!(value["m.call.intent"], "video");
        assert_eq!(value["membershipID"], "@alice:localhost:DEVICEID");
        assert_eq!(value["focus_active"]["focus_selection"], "multi_sfu");
        assert_eq!(value["foci_preferred"][0]["type"], "livekit");
        assert_eq!(value["foci_preferred"][0]["livekit_alias"], ROOM);
        assert_eq!(value["foci_preferred"][0]["livekit_service_url"], SERVICE);
        assert!(value["foci_preferred"][0].get("url").is_none());
    }

    #[test]
    fn join_content_names_the_sfu_url_when_known() {
        let value = join_content(
            "@alice:localhost",
            "DEVICEID",
            SERVICE,
            Some("ws://localhost:7880"),
            ROOM,
            &CallIntent::Audio,
        );

        assert_eq!(value["foci_preferred"][0]["url"], "ws://localhost:7880");
        assert_eq!(value["m.call.intent"], "audio");
    }

    #[test]
    fn leave_content_is_an_empty_object() {
        assert_eq!(leave_content(), json!({}));
    }

    #[test]
    fn active_members_lists_a_live_device() {
        let members = [joined("@alice:localhost", "DEVICEID", 1000)];

        let active = active_members(&members, 1200);

        assert_eq!(
            active,
            vec![CallMemberVm {
                user: UserId::from("@alice:localhost"),
                device: DeviceId::from("DEVICEID"),
                joined_at_ms: Some(1000),
            }]
        );
    }

    #[test]
    fn active_members_drops_an_expired_device() {
        let members = [joined("@alice:localhost", "DEVICEID", 1000)];

        assert!(active_members(&members, 14_401_000).is_empty());
    }

    #[test]
    fn active_members_keeps_a_device_until_its_expiry_instant() {
        let members = [joined("@alice:localhost", "DEVICEID", 1000)];

        assert_eq!(active_members(&members, 14_400_999).len(), 1);
    }

    #[test]
    fn active_members_expires_from_created_ts_when_present() {
        let mut member = joined("@alice:localhost", "DEVICEID", 1000);
        member.content["created_ts"] = json!(5000);

        let active = active_members(&[member], 14_405_000);

        assert!(active.is_empty());
    }

    #[test]
    fn active_members_drops_a_left_device() {
        let members = [StateMember {
            user: "@alice:localhost".to_owned(),
            state_key: "_@alice:localhost_DEVICEID_m.call".to_owned(),
            content: leave_content(),
            origin_ts: 1000,
        }];

        assert!(active_members(&members, 1200).is_empty());
    }

    #[test]
    fn active_members_skips_other_applications() {
        let members = [StateMember {
            user: "@alice:localhost".to_owned(),
            state_key: "_@alice:localhost_DEVICEID_m.call".to_owned(),
            content: json!({"application": "m.other", "device_id": "DEVICEID"}),
            origin_ts: 1000,
        }];

        assert!(active_members(&members, 1200).is_empty());
    }

    #[test]
    fn active_members_keeps_one_entry_per_device_with_the_newest_join() {
        let older = joined("@alice:localhost", "PHONE", 1000);
        let newer = joined("@alice:localhost", "PHONE", 2000);

        let active = active_members(&[older, newer], 3000);

        assert_eq!(active.len(), 1);
        assert_eq!(active[0].joined_at_ms, Some(2000));
    }

    #[test]
    fn active_members_keeps_the_newest_join_whatever_the_order() {
        let newer = joined("@alice:localhost", "PHONE", 2000);
        let older = joined("@alice:localhost", "PHONE", 1000);

        let active = active_members(&[newer, older], 3000);

        assert_eq!(active.len(), 1);
        assert_eq!(active[0].joined_at_ms, Some(2000));
    }

    #[test]
    fn active_members_drops_an_event_sent_by_another_user() {
        let mut member = joined("@alice:localhost", "PHONE", 1000);
        member.user = "@mallory:localhost".to_owned();

        assert!(active_members(&[member], 1200).is_empty());
    }

    #[test]
    fn active_members_drops_content_naming_another_device() {
        let mut member = joined("@alice:localhost", "PHONE", 1000);
        member.content["device_id"] = json!("LAPTOP");

        assert!(active_members(&[member], 1200).is_empty());
    }

    #[test]
    fn state_key_user_with_underscore_parses() {
        let key = state_key("@a_b:localhost", "DEVICEID").unwrap();

        assert_eq!(split_state_key(&key), Some(("@a_b:localhost", "DEVICEID")));
    }

    #[test]
    fn active_members_reads_a_user_id_with_underscore() {
        let members = [joined("@a_b:localhost", "PHONE", 1000)];

        let active = active_members(&members, 1200);

        assert_eq!(active[0].user, UserId::from("@a_b:localhost"));
        assert_eq!(active[0].device, DeviceId::from("PHONE"));
    }

    #[test]
    fn split_state_key_rejects_another_shape() {
        assert_eq!(split_state_key("@alice:localhost_DEVICEID_m.call"), None);
        assert_eq!(split_state_key("_@alice:localhost_m.call"), None);
        assert_eq!(split_state_key("_@alice:localhost_DEVICEID"), None);
    }

    #[test]
    fn parser_skips_null_content() {
        assert!(
            read_event(member_event(
                "$null",
                "@alice:localhost",
                "_@alice:localhost_PHONE_m.call",
                Value::Null,
            ))
            .is_empty()
        );
    }

    #[test]
    fn parser_skips_a_numeric_device_id() {
        let content = json!({"application": "m.call", "device_id": 42});

        assert!(
            read_event(member_event(
                "$number",
                "@alice:localhost",
                "_@alice:localhost_42_m.call",
                content,
            ))
            .is_empty()
        );
    }

    #[test]
    fn parser_defaults_a_string_expires_to_four_hours() {
        let content = json!({
            "application": "m.call",
            "device_id": "PHONE",
            "expires": "900",
        });
        let event = member_event(
            "$string",
            "@alice:localhost",
            "_@alice:localhost_PHONE_m.call",
            content,
        );

        let raw: Raw<AnySyncStateEvent> = serde_json::from_str(&event.to_string()).unwrap();
        let members: Vec<StateMember> = parse_member(&raw).into_iter().collect();

        // Alive until 1000 + 4 h, so the string is not read as a 900 ms lifetime.
        assert_eq!(active_members(&members, 14_400_999).len(), 1);
        assert!(active_members(&members, 14_401_000).is_empty());
    }

    #[test]
    fn parser_skips_an_event_without_sender() {
        let mut event = member_event(
            "$nosender",
            "@alice:localhost",
            "_@alice:localhost_PHONE_m.call",
            json!({"application": "m.call", "device_id": "PHONE"}),
        );
        event.as_object_mut().unwrap().remove("sender");

        assert!(read_event(event).is_empty());
    }

    #[test]
    fn parser_reads_a_well_formed_event() {
        let event = member_event(
            "$ok",
            "@alice:localhost",
            "_@alice:localhost_PHONE_m.call",
            join_content(
                "@alice:localhost",
                "PHONE",
                SERVICE,
                None,
                ROOM,
                &CallIntent::Audio,
            ),
        );

        assert_eq!(
            read_event(event),
            vec![CallMemberVm {
                user: UserId::from("@alice:localhost"),
                device: DeviceId::from("PHONE"),
                joined_at_ms: Some(1000),
            }]
        );
    }

    /// A client of `server` in a room that is joined, with the sync answer `events` in its state.
    async fn joined_room_with_state(
        server: &MatrixMockServer,
        events: Vec<Value>,
    ) -> (Client, Room) {
        let client = server.client_builder().build().await;
        let body = json!({
            "next_batch": "s1",
            "rooms": {
                "join": {
                    "!room:localhost": {
                        "state": {"events": events},
                        "timeline": {"events": [], "limited": false, "prev_batch": "p0"},
                    }
                }
            }
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
        let room = client.get_room(&RoomId::parse(ROOM).unwrap()).unwrap();
        (client, room)
    }

    #[tokio::test]
    async fn read_members_lists_the_consistent_devices_of_the_state() {
        let server = MatrixMockServer::new().await;
        let phone = join_content(
            "@alice:localhost",
            "PHONE",
            SERVICE,
            None,
            ROOM,
            &CallIntent::Video,
        );
        let forged = join_content(
            "@alice:localhost",
            "EVIL",
            SERVICE,
            None,
            ROOM,
            &CallIntent::Video,
        );
        let events = vec![
            member_event(
                "$phone",
                "@alice:localhost",
                "_@alice:localhost_PHONE_m.call",
                phone,
            ),
            member_event(
                "$forged",
                "@mallory:localhost",
                "_@alice:localhost_EVIL_m.call",
                forged,
            ),
        ];
        let (_client, room) = joined_room_with_state(&server, events).await;

        let members = read_members(&room, 1200).await.unwrap();

        assert_eq!(
            members,
            vec![CallMemberVm {
                user: UserId::from("@alice:localhost"),
                device: DeviceId::from("PHONE"),
                joined_at_ms: Some(1000),
            }]
        );
    }

    #[tokio::test]
    async fn send_membership_puts_the_call_member_state() {
        let server = MatrixMockServer::new().await;
        let (_client, room) = joined_room_with_state(&server, Vec::new()).await;
        let key = state_key("@alice:localhost", "DEVICEID").unwrap();
        let content = join_content(
            "@alice:localhost",
            "DEVICEID",
            SERVICE,
            None,
            ROOM,
            &CallIntent::Video,
        );
        Mock::given(method("PUT"))
            .and(path_regex(
                r"^/_matrix/client/v3/rooms/.*/state/org\.matrix\.msc3401\.call\.member/_@alice:localhost_DEVICEID_m\.call$",
            ))
            .and(body_partial_json(json!({
                "application": "m.call",
                "device_id": "DEVICEID",
                "membershipID": "@alice:localhost:DEVICEID",
            })))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"event_id": "$member:localhost"})),
            )
            .expect(1)
            .mount(server.server())
            .await;

        send_membership(&room, &key, content).await.unwrap();
    }

    #[test]
    fn active_members_lists_every_device_of_a_user() {
        let members = [
            joined("@alice:localhost", "PHONE", 1000),
            joined("@alice:localhost", "LAPTOP", 1000),
        ];

        let devices: Vec<DeviceId> = active_members(&members, 1200)
            .into_iter()
            .map(|vm| vm.device)
            .collect();

        assert_eq!(devices, [DeviceId::from("PHONE"), DeviceId::from("LAPTOP")]);
    }
}

//! `SearchCmd::FindFilter` (17.8): the people and the joined rooms that a `from:` or `in:` value
//! names, from the local state only. No request is made, so someone this device never saw is not
//! found by name (their full user id still works, it needs no lookup).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::RoomId as SdkRoomId;
use matrix_sdk::{Client, Room, RoomMemberships};
use tokio::sync::Mutex;

use super::SearchError;
use crate::api::search::{
    FilterLookup, FilterMatch, FilterTarget, FilterText, MAX_FILTER_MATCHES, SearchEvt, SearchScope,
};
use crate::api::{Area, Event, RequestId, RoomId, UserId};
use crate::ctx::CoreCtx;

/// How long the people read stay in memory: one lookup runs per key typed, and reading the members
/// of every room takes too long for that.
const KEPT: Duration = Duration::from_secs(60);

/// The people read last, for the next keys typed.
#[derive(Clone, Default)]
pub(super) struct People(Arc<Mutex<Option<Known>>>);

/// The members of the rooms of a scope, for one account.
struct Known {
    account: String,
    scope: SearchScope,
    people: Vec<Named>,
}

/// Someone or something that has names: the display names (one per room at most) and the ids. The
/// first name is the one shown.
struct Named {
    id: String,
    names: Vec<String>,
    aliases: Vec<String>,
}

// The names stay out of any debug output.
impl std::fmt::Debug for People {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("People")
    }
}

/// Answers `FilterMatches`, or one `Error`.
pub(super) async fn find(
    people: &People,
    request: RequestId,
    lookup: FilterLookup,
    text: FilterText,
    scope: SearchScope,
    ctx: &CoreCtx,
) {
    let Some(client) = ctx.client() else {
        ctx.error(Area::Search, Some(request), SearchError::NoClient.kind());
        return;
    };
    let found = match lookup {
        FilterLookup::People => people.find(&client, scope, &text.0).await,
        FilterLookup::Rooms => {
            let rooms = client.joined_rooms();
            let rooms: Vec<Named> = rooms.iter().filter(|r| !r.is_space()).map(room).collect();
            best(&rooms, &text.0, |id| FilterTarget::Room(RoomId::from(id)))
        }
    };
    let (matches, more) = found;
    ctx.emit(Event::Search(SearchEvt::FilterMatches {
        request,
        matches,
        more,
    }));
}

impl People {
    /// The people of `scope` that `text` names. Lookups wait for each other, so the members are
    /// read once however fast the user types.
    async fn find(
        &self,
        client: &Client,
        scope: SearchScope,
        text: &str,
    ) -> (Vec<FilterMatch>, bool) {
        let account = client
            .user_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        let mut known = self.0.lock().await;
        let known = match &mut *known {
            Some(known) if known.account == account && known.scope == scope => known,
            stale => {
                let people = members(client, &scope).await;
                let cache = Arc::clone(&self.0);
                tokio::spawn(async move {
                    tokio::time::sleep(KEPT).await;
                    *cache.lock().await = None;
                });
                stale.insert(Known {
                    account,
                    scope,
                    people,
                })
            }
        };
        best(&known.people, text, |id| {
            FilterTarget::Person(UserId::from(id))
        })
    }
}

/// Everyone the device knows in the rooms of `scope`, the people who left included: their messages
/// are still there.
async fn members(client: &Client, scope: &SearchScope) -> Vec<Named> {
    let rooms = match scope {
        SearchScope::AllRooms => client.joined_rooms(),
        SearchScope::Room(id) => SdkRoomId::parse(id.as_str())
            .ok()
            .and_then(|id| client.get_room(&id))
            .into_iter()
            .collect(),
    };
    let mut people: HashMap<String, Named> = HashMap::new();
    for room in rooms {
        let members = match room.members_no_sync(RoomMemberships::all()).await {
            Ok(members) => members,
            Err(err) => {
                tracing::warn!(room = %room.room_id(), error = %err, "search: members not read");
                continue;
            }
        };
        for member in members {
            let id = member.user_id();
            let person = people.entry(id.to_string()).or_insert_with(|| Named {
                id: id.to_string(),
                names: Vec::new(),
                aliases: vec![id.localpart().to_owned()],
            });
            if let Some(name) = member.display_name()
                && !person.names.iter().any(|known| known == name)
            {
                person.names.push(name.to_owned());
            }
        }
    }
    people.into_values().collect()
}

/// The names of a room: its display name, and its aliases with and without the server.
fn room(room: &Room) -> Named {
    let mut aliases = Vec::new();
    for alias in room.canonical_alias().into_iter().chain(room.alt_aliases()) {
        aliases.push(alias.to_string());
        aliases.push(format!("#{}", alias.alias()));
    }
    Named {
        id: room.room_id().to_string(),
        names: room
            .cached_display_name()
            .map(|name| name.to_string())
            .into_iter()
            .collect(),
        aliases,
    }
}

/// How well a name answers what was typed, the best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Exact,
    Start,
    WordStart,
    Inside,
}

fn fit(name: &str, typed: &str) -> Option<Fit> {
    let name = name.to_lowercase();
    if name == typed {
        return Some(Fit::Exact);
    }
    if name.starts_with(typed) {
        return Some(Fit::Start);
    }
    if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(typed))
    {
        return Some(Fit::WordStart);
    }
    name.contains(typed).then_some(Fit::Inside)
}

/// The best matches of `typed`, and whether some were left out. A leading `@` or `#` is only a way
/// to write the name.
fn best(
    all: &[Named],
    typed: &str,
    target: impl Fn(&str) -> FilterTarget,
) -> (Vec<FilterMatch>, bool) {
    let typed = typed.trim().to_lowercase();
    let bare = typed.trim_start_matches(['@', '#']);
    let mut found: Vec<(Fit, String, &Named)> = all
        .iter()
        .filter_map(|named| {
            let whole = std::iter::once(&named.id).chain(&named.aliases);
            let fits = named
                .names
                .iter()
                .filter_map(|name| fit(name, &typed).or_else(|| fit(name, bare)))
                .chain(whole.filter_map(|id| {
                    fit(id, &typed).or_else(|| fit(id.trim_start_matches(['@', '#', '!']), bare))
                }));
            let shown = named.names.first().unwrap_or(&named.id).to_lowercase();
            Some((fits.min()?, shown, named))
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1, &a.2.id).cmp(&(b.0, &b.1, &b.2.id)));
    let more = found.len() > MAX_FILTER_MATCHES;
    let matches = found
        .into_iter()
        .take(MAX_FILTER_MATCHES)
        .map(|(fit, _, named)| {
            let target = target(&named.id);
            let detail = match &target {
                FilterTarget::Person(_) => Some(named.id.clone()),
                FilterTarget::Room(_) => named.aliases.first().cloned(),
            };
            let name = named.names.first().unwrap_or(&named.id).clone();
            FilterMatch {
                detail: detail.filter(|detail| *detail != name),
                target,
                name,
                exact: fit == Fit::Exact,
            }
        })
        .collect();
    (matches, more)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::test_util::test_config;

    const TEAM: &str = "!team:localhost";
    const DESIGN: &str = "!design:localhost";

    fn member(id: &str, name: &str, membership: &str) -> Value {
        json!({
            "type": "m.room.member", "state_key": id, "sender": id,
            "event_id": format!("$m{}", id.len()), "origin_server_ts": 1,
            "content": { "membership": membership, "displayname": name },
        })
    }

    fn state(kind: &str, content: Value) -> Value {
        json!({
            "type": kind, "state_key": "", "sender": "@ann:localhost",
            "event_id": format!("${kind}"), "origin_server_ts": 1, "content": content,
        })
    }

    /// A core that synced two rooms, with nothing but `/sync` served.
    async fn core(
        dir: &std::path::Path,
    ) -> (MatrixMockServer, CoreCtx, broadcast::Receiver<Event>) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let timeline = json!({ "events": [], "limited": false });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": { "join": {
                    TEAM: { "timeline": timeline, "state": { "events": [
                        state("m.room.name", json!({ "name": "Team Lattice" })),
                        state("m.room.canonical_alias", json!({ "alias": "#team:localhost" })),
                        member("@ann:localhost", "Ann", "join"),
                        member("@annie:localhost", "Annie Lee", "leave"),
                        member("@bob:localhost", "Bob", "join"),
                    ] } },
                    DESIGN: { "timeline": timeline, "state": { "events": [
                        state("m.room.name", json!({ "name": "Design" })),
                        member("@other-ann:localhost", "Ann", "join"),
                    ] } },
                } },
            })))
            .mount(server.server())
            .await;
        client
            .sync_once(matrix_sdk::config::SyncSettings::default())
            .await
            .unwrap();
        let (events, rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir), events);
        ctx.set_client(Some(client));
        (server, ctx, rx)
    }

    async fn ask(
        ctx: &CoreCtx,
        rx: &mut broadcast::Receiver<Event>,
        lookup: FilterLookup,
        text: &str,
        scope: SearchScope,
    ) -> Vec<(String, String, bool)> {
        let request = RequestId::next();
        let text = FilterText(text.to_owned());
        find(&People::default(), request, lookup, text, scope, ctx).await;
        match rx.try_recv() {
            Ok(Event::Search(SearchEvt::FilterMatches {
                request: got,
                matches,
                ..
            })) if got == request => matches
                .into_iter()
                .map(|found| {
                    let id = match found.target {
                        FilterTarget::Person(id) => id.as_str().to_owned(),
                        FilterTarget::Room(id) => id.as_str().to_owned(),
                    };
                    (id, found.name, found.exact)
                })
                .collect(),
            other => panic!("no answer: {other:?}"),
        }
    }

    fn row(id: &str, name: &str, exact: bool) -> (String, String, bool) {
        (id.to_owned(), name.to_owned(), exact)
    }

    #[tokio::test]
    async fn people_are_found_by_name_without_a_request() {
        let dir = tempfile::tempdir().unwrap();
        let (server, ctx, mut rx) = core(dir.path()).await;
        let requests = server.server().received_requests().await.unwrap().len();
        let team = SearchScope::Room(RoomId::from(TEAM));

        // Two people called Ann, and a person who left whose name starts the same way.
        let all = ask(
            &ctx,
            &mut rx,
            FilterLookup::People,
            "ANN",
            SearchScope::AllRooms,
        )
        .await;
        assert_eq!(
            all,
            [
                row("@ann:localhost", "Ann", true),
                row("@other-ann:localhost", "Ann", true),
                row("@annie:localhost", "Annie Lee", false),
            ]
        );
        let here = ask(&ctx, &mut rx, FilterLookup::People, "ann", team.clone()).await;
        assert_eq!(here.len(), 2, "{here:?}");
        let last_name = ask(&ctx, &mut rx, FilterLookup::People, "lee", team.clone()).await;
        assert_eq!(last_name, [row("@annie:localhost", "Annie Lee", false)]);
        let at = ask(&ctx, &mut rx, FilterLookup::People, "@bob", team.clone()).await;
        assert_eq!(at, [row("@bob:localhost", "Bob", true)]);
        assert!(
            ask(&ctx, &mut rx, FilterLookup::People, "zoe", team)
                .await
                .is_empty()
        );

        let after = server.server().received_requests().await.unwrap().len();
        assert_eq!(after, requests, "a lookup asked the server");
    }

    #[tokio::test]
    async fn rooms_are_found_by_name_and_alias() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, ctx, mut rx) = core(dir.path()).await;
        for text in ["team lattice", "#team:localhost", "#team"] {
            let found = ask(
                &ctx,
                &mut rx,
                FilterLookup::Rooms,
                text,
                SearchScope::AllRooms,
            )
            .await;
            assert_eq!(found, [row(TEAM, "Team Lattice", true)], "{text}");
        }
        let found = ask(
            &ctx,
            &mut rx,
            FilterLookup::Rooms,
            "",
            SearchScope::AllRooms,
        )
        .await;
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[tokio::test]
    async fn a_lookup_without_a_client_is_an_auth_error() {
        let dir = tempfile::tempdir().unwrap();
        let (events, mut rx) = broadcast::channel(16);
        let ctx = CoreCtx::new(test_config(dir.path()), events);
        let request = RequestId::next();
        let text = FilterText("ann".to_owned());
        let lookup = FilterLookup::People;
        let scope = SearchScope::AllRooms;
        find(&People::default(), request, lookup, text, scope, &ctx).await;
        assert_eq!(
            rx.try_recv().ok(),
            Some(Event::Error {
                area: Area::Search,
                request: Some(request),
                kind: crate::api::ErrorKind::Auth,
            })
        );
    }
}

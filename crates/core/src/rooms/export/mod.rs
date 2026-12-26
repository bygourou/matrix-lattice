//! Chat export (D32: everything the user can see). Reads a range of a room's events by pagination,
//! renders them (`render`) and writes the file, or a zip with the attachments (`archive`). Runs as
//! its own task per export, cancellable by its request ID.

mod archive;
mod render;

#[cfg(feature = "search-index")]
pub(crate) use render::utc_parts;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use matrix_sdk::Room;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, uint};
use serde_json::Value;
use tokio::task::AbortHandle;

use crate::api::rooms::{ExportFormat, ExportOptions, ExportRange, RoomsEvt};
use crate::api::{Event, RequestId, RoomId};
use crate::ctx::CoreCtx;
use crate::media::{fetch_bytes, fetch_bytes_uncached};

use super::{RoomsError, report};
use archive::Cancel;

/// The least time between two progress events.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// The exports running, by request. Whoever removes an entry answers its request: the export when
/// it ends, `CancelExport` when it cancels it. So each request is answered exactly once.
#[derive(Clone, Debug, Default)]
pub(super) struct Exports(Arc<Mutex<HashMap<RequestId, Running>>>);

/// A running export: its task, and its cancel state.
#[derive(Debug)]
struct Running {
    /// Aborts the task, which stops its network reads. A blocking write cannot be aborted: the
    /// cancel state stops it before its rename instead.
    task: AbortHandle,
    /// Claimed by `cancel`, or by the export's commit, whichever comes first.
    cancel: Cancel,
}

impl Exports {
    /// Starts the export `request` as a task. Answers `ExportFinished`, or an error.
    pub(super) fn start(
        &self,
        request: RequestId,
        room: RoomId,
        options: ExportOptions,
        destination: PathBuf,
        ctx: &CoreCtx,
    ) {
        // Held across the spawn: the task cannot look itself up before its handle is stored.
        let mut running = self.lock();
        let registry = self.clone();
        let cancel = Cancel::default();
        let task_cancel = cancel.clone();
        let task_ctx = ctx.clone();
        let task = tokio::spawn(async move {
            let outcome = run(
                request,
                &room,
                &options,
                destination,
                &task_ctx,
                task_cancel,
            )
            .await;
            // Still registered means `cancel` did not take it: this task answers. A cancelled export
            // is answered by whichever of the two removes the entry first.
            if registry.lock().remove(&request).is_none() {
                return;
            }
            match outcome {
                Ok(done) => task_ctx.emit(Event::Rooms(RoomsEvt::ExportFinished {
                    request,
                    path: done.path,
                    events: done.events,
                    skipped_attachments: done.skipped,
                })),
                Err(err) => {
                    tracing::warn!(error = %err, "chat export failed");
                    report(request, &err, &task_ctx);
                }
            }
        });
        running.insert(
            request,
            Running {
                task: task.abort_handle(),
                cancel,
            },
        );
    }

    /// Cancels the export `request`: it stops, and is answered with the cancelled error. Does
    /// nothing when it is not running (finished, or never started).
    /// An export that has already committed its file is not cancelled: it finishes and answers
    /// as finished.
    pub(super) fn cancel(&self, request: RequestId, ctx: &CoreCtx) {
        let mut running = self.lock();
        let Some(entry) = running.get(&request) else {
            return;
        };
        if !entry.cancel.cancel() {
            return;
        }
        if let Some(entry) = running.remove(&request) {
            entry.task.abort();
            report(request, &RoomsError::ExportCancelled, ctx);
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<RequestId, Running>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a finished export reports.
struct Done {
    /// The file written.
    path: PathBuf,
    /// Events in the range.
    events: u32,
    /// Attachments left out.
    skipped: u32,
}

/// Reads, renders and writes one export.
async fn run(
    request: RequestId,
    room: &RoomId,
    options: &ExportOptions,
    destination: PathBuf,
    ctx: &CoreCtx,
    cancel: Cancel,
) -> Result<Done, RoomsError> {
    let room = find_room(room, ctx)?;
    let events = read_range(&room, request, options.range, ctx).await?;
    let names = member_names(&room, &events).await;
    let mut lines = render::lines(&events, &names);

    let mut output = archive::Output::create(destination, options.attachments, cancel).await?;
    let mut skipped = 0u32;
    if options.attachments {
        let mut next = 0u32;
        for line in &mut lines {
            let Some(media) = &line.media else { continue };
            if media
                .size
                .is_some_and(|size| size > options.max_attachment_bytes)
            {
                skipped += 1;
                continue;
            }
            // A declared size is checked before the download, and the file is cached. An undeclared
            // one is downloaded without the cache, and checked after the download.
            let fetched = match media.size {
                Some(_) => fetch_bytes(&media.source, ctx).await,
                None => fetch_bytes_uncached(&media.source, ctx).await,
            };
            let bytes = match fetched {
                Ok(bytes) => bytes,
                Err(err) => {
                    tracing::warn!(error = %err, "attachment not downloaded, skipped");
                    skipped += 1;
                    continue;
                }
            };
            if bytes.len() as u64 > options.max_attachment_bytes {
                skipped += 1;
                continue;
            }
            next += 1;
            let path = format!("attachments/{next}-{}", archive::safe_name(&media.name));
            output = output.add_attachment(path.clone(), bytes).await?;
            line.attachment = Some(path);
        }
    }

    let meta = render::Meta {
        room_name: room.name().unwrap_or_else(|| room.room_id().to_string()),
        room_id: room.room_id().to_string(),
        export_date: render::export_date(),
        exported_by: ctx
            .client()
            .and_then(|client| client.user_id().map(ToString::to_string))
            .unwrap_or_default(),
        range: range_label(options.range),
    };
    let (entry, body) = match options.format {
        ExportFormat::Html => ("export.html", render::html(&meta, &lines)),
        ExportFormat::PlainText => ("export.txt", render::text(&meta, &lines)),
        ExportFormat::Json => (
            "export.json",
            render::json(&meta, &events).map_err(|err| RoomsError::Export(err.to_string()))?,
        ),
    };
    let path = output.finish(entry.to_owned(), body).await?;
    Ok(Done {
        path,
        events: count(events.len()),
        skipped,
    })
}

/// The events of `range`, oldest first. Pages backwards from the room's latest event, reading
/// 100 at a time (`uint!(100)`); `LastMessages` stops once it has the messages it asked for.
async fn read_range(
    room: &Room,
    request: RequestId,
    range: ExportRange,
    ctx: &CoreCtx,
) -> Result<Vec<Value>, RoomsError> {
    let wanted = match range {
        ExportRange::Beginning => None,
        ExportRange::LastMessages(n) => Some(n as usize),
    };
    if wanted == Some(0) {
        return Ok(Vec::new());
    }
    // Newest first, as the pages come.
    let mut newest: Vec<Value> = Vec::new();
    let mut messages = 0usize;
    let mut token: Option<String> = None;
    let mut last_progress = Instant::now();
    loop {
        let mut options = MessagesOptions::backward().from(token.as_deref());
        options.limit = uint!(100);
        let page = room.messages(options).await.map_err(RoomsError::from_sdk)?;
        for event in &page.chunk {
            let value = event_json(event)?;
            if wanted.is_some() && render::counts_as_message(&value) {
                messages += 1;
            }
            newest.push(value);
        }
        if wanted.is_some_and(|n| messages >= n) {
            break;
        }
        if last_progress.elapsed() >= PROGRESS_EVERY {
            last_progress = Instant::now();
            ctx.emit(Event::Rooms(RoomsEvt::ExportProgress {
                request,
                events: count(newest.len()),
            }));
        }
        match page.end {
            // A page that gives no new events, or the token we asked with, ends the paging.
            Some(end) if !page.chunk.is_empty() && token.as_deref() != Some(end.as_str()) => {
                token = Some(end);
            }
            _ => break,
        }
    }
    if let Some(n) = wanted {
        // Keep what is newer than the n-th message counting back from the newest; the rest of
        // the last page is older than the range.
        let mut seen = 0usize;
        let mut keep = newest.len();
        for (index, value) in newest.iter().enumerate() {
            if render::counts_as_message(value) {
                seen += 1;
                if seen == n {
                    keep = index + 1;
                    break;
                }
            }
        }
        newest.truncate(keep);
    }
    newest.reverse();
    Ok(newest)
}

/// The raw JSON of a timeline event, decrypted when the SDK could decrypt it.
fn event_json(
    event: &matrix_sdk::deserialized_responses::TimelineEvent,
) -> Result<Value, RoomsError> {
    serde_json::from_str(event.raw().json().get())
        .map_err(|err| RoomsError::Export(format!("event not readable: {err}")))
}

/// Display names of the senders and of the members a membership event is about, by user ID.
/// Members the room does not know keep their user ID.
async fn member_names(room: &Room, events: &[Value]) -> HashMap<String, String> {
    let mut users = BTreeSet::new();
    for event in events {
        if let Some(sender) = event.get("sender").and_then(Value::as_str) {
            users.insert(sender);
        }
        let is_member = event.get("type").and_then(Value::as_str) == Some("m.room.member");
        if let Some(target) = event
            .get("state_key")
            .and_then(Value::as_str)
            .filter(|_| is_member)
        {
            users.insert(target);
        }
    }
    let mut names = HashMap::new();
    for user in users {
        let Ok(id) = OwnedUserId::try_from(user) else {
            continue;
        };
        let member = room.get_member_no_sync(&id).await.ok().flatten();
        if let Some(name) = member.as_ref().and_then(|member| member.display_name()) {
            names.insert(user.to_owned(), name.to_owned());
        }
    }
    names
}

/// The range as the header says it.
fn range_label(range: ExportRange) -> String {
    match range {
        ExportRange::Beginning => "from the beginning".to_owned(),
        ExportRange::LastMessages(1) => "last message".to_owned(),
        ExportRange::LastMessages(n) => format!("last {n} messages"),
    }
}

/// A count as the contract's `u32`, saturating.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The room, if it is known to the logged-in client.
fn find_room(room: &RoomId, ctx: &CoreCtx) -> Result<Room, RoomsError> {
    let client = ctx.client().ok_or(RoomsError::NotLoggedIn)?;
    // An ID that does not parse cannot name a known room.
    let id = OwnedRoomId::try_from(room.as_str()).map_err(|_| RoomsError::RoomNotFound)?;
    client.get_room(&id).ok_or(RoomsError::RoomNotFound)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use matrix_sdk::config::SyncSettings;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::json;
    use tokio::sync::broadcast;
    use wiremock::matchers::{method, path, path_regex, query_param, query_param_is_missing};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;
    use crate::api::ErrorKind;
    use crate::test_util::{self, await_event};

    const ROOM: &str = "!room:localhost";
    const TIMEOUT: Duration = Duration::from_secs(5);
    const BASE_TS: u64 = 1_767_323_040_000;

    /// A mock server, a client synced with `ROOM` (with Alice's membership), and a core context.
    struct Harness {
        server: MatrixMockServer,
        ctx: CoreCtx,
        rx: broadcast::Receiver<Event>,
        _dir: tempfile::TempDir,
    }

    async fn harness() -> Harness {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let alice = json!({
            "type": "m.room.member",
            "event_id": "$alice:localhost",
            "sender": "@alice:localhost",
            "state_key": "@alice:localhost",
            "origin_server_ts": 1,
            "content": { "membership": "join", "displayname": "Alice" },
        });
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/sync"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "next_batch": "s1",
                "rooms": {
                    "join": {
                        ROOM: {
                            "state": { "events": [alice] },
                            "timeline": { "events": [], "limited": false, "prev_batch": "p" }
                        }
                    }
                },
            })))
            .mount(server.server())
            .await;
        client.sync_once(SyncSettings::default()).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let (events, rx) = broadcast::channel(64);
        let ctx = CoreCtx::new(test_util::test_config(dir.path()), events);
        ctx.set_client(Some(client));
        Harness {
            server,
            ctx,
            rx,
            _dir: dir,
        }
    }

    /// A text message of Alice (`$m<n>`, at `BASE_TS + n` ms).
    fn text(n: u64, body: &str) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": format!("$m{n}:localhost"),
            "sender": "@alice:localhost",
            "origin_server_ts": BASE_TS + n,
            "room_id": ROOM,
            "content": { "msgtype": "m.text", "body": body },
        })
    }

    /// Mounts the messages of `ROOM` read from `from` (`None` for the first page), answering
    /// `chunk` (newest first) with the token `end`, expected `times` times.
    async fn mount_page(
        server: &MatrixMockServer,
        from: Option<&str>,
        chunk: Vec<Value>,
        end: Option<&str>,
        times: u64,
    ) {
        let mock = Mock::given(method("GET"))
            .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"));
        let mock = match from {
            Some(token) => mock.and(query_param("from", token)),
            None => mock.and(query_param_is_missing("from")),
        };
        mock.respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "start": "s",
            "end": end,
            "chunk": chunk,
        })))
        .expect(times)
        .mount(server.server())
        .await;
    }

    /// Runs an export of `ROOM` with `options` to `destination`, and returns its answer.
    async fn export(
        h: &mut Harness,
        exports: &Exports,
        options: ExportOptions,
        destination: PathBuf,
    ) -> Event {
        let request = RequestId::next();
        exports.start(request, RoomId::from(ROOM), options, destination, &h.ctx);
        answer_of(&mut h.rx, request).await
    }

    /// The answer (finished or error) of the export `request`.
    async fn answer_of(rx: &mut broadcast::Receiver<Event>, request: RequestId) -> Event {
        await_event(rx, TIMEOUT, |evt| match evt {
            Event::Rooms(RoomsEvt::ExportFinished { request: got, .. }) => *got == request,
            Event::Error {
                request: Some(got), ..
            } => *got == request,
            _ => false,
        })
        .await
        .expect("the export is answered")
    }

    fn options(format: ExportFormat, range: ExportRange) -> ExportOptions {
        ExportOptions {
            format,
            range,
            attachments: false,
            max_attachment_bytes: 1024,
        }
    }

    #[tokio::test]
    async fn export_text_writes_the_lines_to_the_destination() {
        let mut h = harness().await;
        mount_page(
            &h.server,
            None,
            vec![text(2, "second"), text(1, "first")],
            None,
            1,
        )
        .await;
        let dir = h._dir.path().join("out");
        std::fs::create_dir(&dir).unwrap();
        let destination = dir.join("chat.txt");

        let got = export(
            &mut h,
            &Exports::default(),
            options(ExportFormat::PlainText, ExportRange::Beginning),
            destination.clone(),
        )
        .await;

        assert!(
            matches!(&got, Event::Rooms(RoomsEvt::ExportFinished { path, events: 2, skipped_attachments: 0, .. }) if *path == destination),
            "{got:?}"
        );
        let written = std::fs::read_to_string(&destination).unwrap();
        assert!(written.contains("Range: from the beginning"), "{written}");
        assert!(written.contains("Alice: first\n"), "{written}");
        assert!(
            written.find("first").unwrap() < written.find("second").unwrap(),
            "{written}"
        );
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "no temporary file is left"
        );
    }

    #[tokio::test]
    async fn export_last_messages_stops_at_the_limit() {
        let mut h = harness().await;
        // Three messages on the first page: two are asked for, so no second page is read.
        mount_page(
            &h.server,
            None,
            vec![text(3, "third"), text(2, "second"), text(1, "first")],
            Some("older"),
            1,
        )
        .await;
        let destination = h._dir.path().join("last.txt");

        let got = export(
            &mut h,
            &Exports::default(),
            options(ExportFormat::PlainText, ExportRange::LastMessages(2)),
            destination.clone(),
        )
        .await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished { events: 2, .. })
            ),
            "{got:?}"
        );
        let written = std::fs::read_to_string(&destination).unwrap();
        assert!(
            written.contains("second") && written.contains("third"),
            "{written}"
        );
        assert!(!written.contains("first"), "{written}");
        assert!(written.contains("Range: last 2 messages"), "{written}");
    }

    #[tokio::test]
    async fn export_json_has_the_documented_shape() {
        let mut h = harness().await;
        mount_page(&h.server, None, vec![text(1, "hello")], None, 1).await;
        let destination = h._dir.path().join("chat.json");

        let got = export(
            &mut h,
            &Exports::default(),
            options(ExportFormat::Json, ExportRange::Beginning),
            destination.clone(),
        )
        .await;

        assert!(
            matches!(&got, Event::Rooms(RoomsEvt::ExportFinished { .. })),
            "{got:?}"
        );
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&destination).unwrap()).unwrap();
        assert_eq!(written["room_id"], ROOM);
        let me = h
            .ctx
            .client()
            .and_then(|client| client.user_id().map(ToString::to_string));
        assert_eq!(written["exported_by"].as_str(), me.as_deref());
        assert!(
            written["export_date"]
                .as_str()
                .is_some_and(|date| date.ends_with("UTC"))
        );
        assert_eq!(written["messages"][0]["event_id"], "$m1:localhost");
        assert_eq!(written["messages"][0]["content"]["body"], "hello");
    }

    #[tokio::test]
    async fn export_with_attachments_writes_a_zip_with_the_file() {
        let mut h = harness().await;
        let image = json!({
            "type": "m.room.message",
            "event_id": "$img:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": BASE_TS + 5,
            "room_id": ROOM,
            "content": { "msgtype": "m.image", "body": "cat.png", "url": "mxc://localhost/cat", "info": { "size": 7 } },
        });
        mount_page(&h.server, None, vec![image], None, 1).await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"PNGDATA".to_vec(), "application/octet-stream"),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let destination = h._dir.path().join("chat.zip");
        let mut attached = options(ExportFormat::Html, ExportRange::Beginning);
        attached.attachments = true;

        let got = export(&mut h, &Exports::default(), attached, destination.clone()).await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished {
                    skipped_attachments: 0,
                    ..
                })
            ),
            "{got:?}"
        );
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&destination).unwrap()).unwrap();
        let mut html = String::new();
        archive
            .by_name("export.html")
            .unwrap()
            .read_to_string(&mut html)
            .unwrap();
        assert!(html.contains(r#"src="attachments/1-cat.png""#), "{html}");
        let mut png = Vec::new();
        archive
            .by_name("attachments/1-cat.png")
            .unwrap()
            .read_to_end(&mut png)
            .unwrap();
        assert_eq!(png, b"PNGDATA");
    }

    #[tokio::test]
    async fn export_skips_attachments_over_the_size_limit() {
        let mut h = harness().await;
        // The first file declares its size: skipped without a download. The second does not, so
        // it is downloaded, and is then too big.
        let declared = json!({
            "type": "m.room.message", "event_id": "$a:localhost", "sender": "@alice:localhost",
            "origin_server_ts": BASE_TS + 2, "room_id": ROOM,
            "content": { "msgtype": "m.image", "body": "big.png", "url": "mxc://localhost/big", "info": { "size": 100 } },
        });
        let undeclared = json!({
            "type": "m.room.message", "event_id": "$b:localhost", "sender": "@alice:localhost",
            "origin_server_ts": BASE_TS + 1, "room_id": ROOM,
            "content": { "msgtype": "m.file", "body": "notes.txt", "url": "mxc://localhost/notes" },
        });
        mount_page(&h.server, None, vec![declared, undeclared], None, 1).await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(vec![7u8; 20], "application/octet-stream"),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let destination = h._dir.path().join("limit.zip");
        let mut limited = options(ExportFormat::PlainText, ExportRange::Beginning);
        limited.attachments = true;
        limited.max_attachment_bytes = 10;

        let got = export(&mut h, &Exports::default(), limited, destination.clone()).await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished {
                    skipped_attachments: 2,
                    events: 2,
                    ..
                })
            ),
            "{got:?}"
        );
        let archive = zip::ZipArchive::new(std::fs::File::open(&destination).unwrap()).unwrap();
        assert_eq!(archive.len(), 1, "only the export is in the zip");
    }

    #[tokio::test]
    async fn export_undeclared_size_is_downloaded_without_the_cache() {
        let mut h = harness().await;
        let undeclared = json!({
            "type": "m.room.message", "event_id": "$n:localhost", "sender": "@alice:localhost",
            "origin_server_ts": BASE_TS + 1, "room_id": ROOM,
            "content": { "msgtype": "m.file", "body": "notes.txt", "url": "mxc://localhost/notes" },
        });
        mount_page(&h.server, None, vec![undeclared], None, 1).await;
        Mock::given(method("GET"))
            .and(path_regex(
                r"^/_matrix/(client/v1|media/v3)/(media/)?(download|thumbnail)/",
            ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(b"notes".to_vec(), "application/octet-stream"),
            )
            .expect(1)
            .mount(h.server.server())
            .await;
        let destination = h._dir.path().join("notes.zip");
        let mut attached = options(ExportFormat::PlainText, ExportRange::Beginning);
        attached.attachments = true;

        let got = export(&mut h, &Exports::default(), attached, destination.clone()).await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished {
                    skipped_attachments: 0,
                    ..
                })
            ),
            "{got:?}"
        );
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&destination).unwrap()).unwrap();
        let mut kept = Vec::new();
        archive
            .by_name("attachments/1-notes.txt")
            .unwrap()
            .read_to_end(&mut kept)
            .unwrap();
        assert_eq!(kept, b"notes");
        // The bytes went to the export only: the disk cache holds nothing.
        assert_eq!(count_files(&h._dir.path().join("cache")), 0);
    }

    /// The number of files under `dir`, at any depth (0 when it does not exist).
    fn count_files(dir: &std::path::Path) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        entries
            .map(|entry| {
                let path = entry.unwrap().path();
                if path.is_dir() { count_files(&path) } else { 1 }
            })
            .sum()
    }

    #[tokio::test]
    async fn export_stops_when_the_server_repeats_the_token() {
        let mut h = harness().await;
        // The first page points at "t1"; the page asked with "t1" points back at "t1". Without the
        // check, the export would ask for "t1" again forever.
        mount_page(&h.server, None, vec![text(2, "second")], Some("t1"), 1).await;
        mount_page(&h.server, Some("t1"), vec![text(1, "first")], Some("t1"), 1).await;
        let destination = h._dir.path().join("loop.txt");

        let got = export(
            &mut h,
            &Exports::default(),
            options(ExportFormat::PlainText, ExportRange::Beginning),
            destination.clone(),
        )
        .await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished { events: 2, .. })
            ),
            "{got:?}"
        );
    }

    #[tokio::test]
    async fn export_cancel_stops_and_reports_cancelled() {
        let mut h = harness().await;
        // The page is slow: the cancel arrives while the export waits for it.
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/(!|%21)room(:|%3A)localhost/messages$"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(30))
                    .set_body_json(json!({
                        "start": "s", "chunk": [text(1, "late")],
                    })),
            )
            .mount(h.server.server())
            .await;
        let destination = h._dir.path().join("cancelled.txt");
        let exports = Exports::default();
        let request = RequestId::next();

        exports.start(
            request,
            RoomId::from(ROOM),
            options(ExportFormat::PlainText, ExportRange::Beginning),
            destination.clone(),
            &h.ctx,
        );
        exports.cancel(request, &h.ctx);

        let got = answer_of(&mut h.rx, request).await;
        assert!(
            matches!(&got, Event::Error { kind: ErrorKind::Other(message), .. } if message == "export cancelled"),
            "{got:?}"
        );
        assert!(
            !destination.exists(),
            "no file is written by a cancelled export"
        );
        // Cancelling again, or an export that does not run, answers nothing.
        exports.cancel(request, &h.ctx);
    }

    #[tokio::test]
    async fn export_of_an_empty_room_writes_the_header_only() {
        let mut h = harness().await;
        mount_page(&h.server, None, Vec::new(), None, 1).await;
        let destination = h._dir.path().join("empty.txt");

        let got = export(
            &mut h,
            &Exports::default(),
            options(ExportFormat::PlainText, ExportRange::Beginning),
            destination.clone(),
        )
        .await;

        assert!(
            matches!(
                &got,
                Event::Rooms(RoomsEvt::ExportFinished { events: 0, .. })
            ),
            "{got:?}"
        );
        let written = std::fs::read_to_string(&destination).unwrap();
        assert!(written.starts_with("Chat export: "), "{written}");
        assert!(!written.contains("] "), "no event lines: {written}");
    }

    #[tokio::test]
    async fn export_of_an_unknown_room_answers_not_found() {
        let mut h = harness().await;
        let request = RequestId::next();
        let destination = h._dir.path().join("none.txt");

        Exports::default().start(
            request,
            RoomId::from("!unknown:localhost"),
            options(ExportFormat::PlainText, ExportRange::Beginning),
            destination.clone(),
            &h.ctx,
        );

        let got = answer_of(&mut h.rx, request).await;
        assert!(
            matches!(
                &got,
                Event::Error {
                    kind: ErrorKind::NotFound,
                    ..
                }
            ),
            "{got:?}"
        );
        assert!(!destination.exists());
    }
}

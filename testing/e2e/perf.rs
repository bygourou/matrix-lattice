//! Performance of a device with 500 rooms: cold start to a full room list, the memory held once
//! idle, and the switch to the A to Z sort. Budgets are warnings only: the test fails on errors
//! and timeouts.
//! Run with `tools/perf` (prints the `PERF` lines).

use std::time::{Duration, Instant};

use lattice_core::api::rooms::{CreateRoomOptions, RoomListQuery, RoomSort, RoomSummary};
use lattice_core::api::{
    Command, Event, ListDiff, ListKey, ListStream, RequestId, RoomsCmd, RoomsEvt, SessionCmd,
    SessionEvt,
};
use lattice_core::test_util;
use tokio::sync::broadcast::error::RecvError;

use crate::harness::Device;

/// Rooms of the test device.
const ROOMS: usize = 500;
/// Rooms created at once: the requests are sent together and their answers awaited together.
const BATCH: usize = 20;
/// Rooms the room list shows at first, and one more page per `LoadMoreRooms`
/// (`PAGE_SIZE` in `crates/core/src/rooms/room_list.rs`).
const PAGE: usize = 50;
/// Budget of a cold start to a full room list, in milliseconds.
const COLD_START_BUDGET_MS: u128 = 1000;
/// Budget of the resident memory once idle, in megabytes.
const IDLE_RSS_BUDGET_MB: f64 = 200.0;
/// Budget of a switch to the A to Z sort of the full room list, in milliseconds.
const NAME_SORT_BUDGET_MS: u128 = 200;
/// Time the restored core is left idle before its memory is read.
const IDLE: Duration = Duration::from_secs(10);
/// Longest wait for a batch of rooms or for the restore: seeding 500 rooms takes longer than
/// a harness step.
const LONG: Duration = Duration::from_secs(300);

/// Creates `count` unencrypted rooms, `BATCH` at a time, waiting for each batch's answers.
async fn create_rooms(device: &mut Device, count: usize) {
    for first in (0..count).step_by(BATCH) {
        let mut pending = Vec::new();
        for i in first..(first + BATCH).min(count) {
            let request = RequestId::next();
            pending.push(request);
            device.send(Command::Rooms(RoomsCmd::CreateRoom {
                request,
                options: CreateRoomOptions {
                    name: format!("perf room {i}"),
                    ..CreateRoomOptions::default()
                },
            }));
        }
        tokio::time::timeout(LONG, async {
            while !pending.is_empty() {
                match device.events.recv().await {
                    Ok(Event::Rooms(RoomsEvt::RoomCreated { request, .. })) => {
                        pending.retain(|r| *r != request);
                    }
                    Ok(Event::Error {
                        request: Some(request),
                        kind,
                        ..
                    }) if pending.contains(&request) => {
                        panic!("creating a room failed: {kind:?}")
                    }
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => panic!("the core stopped while creating rooms"),
                }
            }
        })
        .await
        .expect("timed out creating rooms");
    }
}

/// Applies the diffs of the room list until it holds `count` rooms.
async fn wait_for_rooms(
    stream: &mut ListStream<RoomSummary>,
    rooms: &mut Vec<RoomSummary>,
    count: usize,
) {
    tokio::time::timeout(LONG, async {
        while rooms.len() < count {
            let diff = stream
                .next()
                .await
                .unwrap_or_else(|| panic!("the room list ended at {} rooms", rooms.len()));
            diff.apply(rooms)
                .unwrap_or_else(|err| panic!("a room list diff does not apply: {err}"));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out with {} of {count} rooms", rooms.len()));
}

/// Applies the diffs of the room list until a reset brings it to `count` rooms. The reset is
/// the whole list sent again, as a sort switch does.
async fn wait_for_reset(
    stream: &mut ListStream<RoomSummary>,
    rooms: &mut Vec<RoomSummary>,
    count: usize,
) {
    tokio::time::timeout(LONG, async {
        loop {
            let diff = stream
                .next()
                .await
                .unwrap_or_else(|| panic!("the room list ended at {} rooms", rooms.len()));
            let is_reset = matches!(diff, ListDiff::Reset(_));
            diff.apply(rooms)
                .unwrap_or_else(|err| panic!("a room list diff does not apply: {err}"));
            if is_reset && rooms.len() == count {
                return;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for a reset to {count} rooms"));
}

/// Shows `count` rooms in the room list: one page at first, then one `LoadMoreRooms` per
/// page, as the UI does when it scrolls.
async fn show_rooms(
    device: &Device,
    stream: &mut ListStream<RoomSummary>,
    rooms: &mut Vec<RoomSummary>,
    count: usize,
) {
    let mut shown = PAGE;
    wait_for_rooms(stream, rooms, shown.min(count)).await;
    while shown < count {
        device.send(Command::Rooms(RoomsCmd::LoadMoreRooms));
        shown += PAGE;
        wait_for_rooms(stream, rooms, shown.min(count)).await;
    }
}

/// Resident set size of this process in megabytes, from `/proc/self/status` (Linux only).
fn idle_rss_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

fn verdict(within_budget: bool) -> &'static str {
    if within_budget { "OK" } else { "OVER" }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the testing/ stack: run tools/perf"]
async fn cold_start_and_idle_memory_with_500_rooms() {
    // Seed: user 6 gets 500 rooms, and the room list holds them all, so the store is synced.
    let mut device = Device::logged_in(6).await;
    create_rooms(&mut device, ROOMS).await;
    let mut seeded = device.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    let mut seeded_rooms = Vec::new();
    show_rooms(&device, &mut seeded, &mut seeded_rooms, ROOMS).await;
    drop(seeded);

    // Cold start: a new core on the same stores and config restores the session. The clock
    // runs from the restore until the room list holds every room.
    let mut device = device.restart().await;
    let mut stream = device.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    let request = RequestId::next();
    let started = Instant::now();
    device.send(Command::Session(SessionCmd::RestoreSession { request }));
    test_util::await_event(&mut device.events, LONG, |event| {
        matches!(event, Event::Session(SessionEvt::Restored { request: r, .. }) if *r == request)
    })
    .await
    .expect("the session is restored");
    let mut rooms = Vec::new();
    show_rooms(&device, &mut stream, &mut rooms, ROOMS).await;
    let cold_start = started.elapsed();
    let cold_ms = cold_start.as_millis();
    println!(
        "PERF cold_start_500_rooms {cold_ms} ms (budget {COLD_START_BUDGET_MS} ms) {}",
        verdict(cold_ms <= COLD_START_BUDGET_MS)
    );

    // Idle: after the restore, the memory of this process (harness included).
    tokio::time::sleep(IDLE).await;
    match idle_rss_mb() {
        Some(rss) => println!(
            "PERF idle_rss_500_rooms {rss:.1} MB (budget {IDLE_RSS_BUDGET_MB:.0} MB) {}",
            verdict(rss <= IDLE_RSS_BUDGET_MB)
        ),
        None => println!("PERF idle_rss_500_rooms skipped: /proc/self/status is Linux only"),
    }

    // A to Z: the clock runs from the sort switch until the list is reset in name order.
    let started = Instant::now();
    device.send(Command::Rooms(RoomsCmd::SetRoomListQuery(RoomListQuery {
        sort: RoomSort::Name,
        ..RoomListQuery::default()
    })));
    wait_for_reset(&mut stream, &mut rooms, ROOMS).await;
    let sort_ms = started.elapsed().as_millis();
    println!(
        "PERF name_sort_500_ms={sort_ms} (budget {NAME_SORT_BUDGET_MS} ms) {}",
        verdict(sort_ms <= NAME_SORT_BUDGET_MS)
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "diag"]
async fn diag_restart_plain() {
    let device = Device::logged_in(5).await;
    let _device = device.restart().await;
    println!("DIAG restart_plain ok");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "diag"]
async fn diag_restart_rooms() {
    let mut device = Device::logged_in(4).await;
    create_rooms(&mut device, 40).await;
    let mut seeded = device.core.subscribe_list::<RoomSummary>(ListKey::RoomList);
    let mut seeded_rooms = Vec::new();
    show_rooms(&device, &mut seeded, &mut seeded_rooms, 40).await;
    drop(seeded);
    let _device = device.restart().await;
    println!("DIAG restart_rooms ok");
}

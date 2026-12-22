//! Preloading a room's timeline in the background (the PreloadOnHover mod): build it and load
//! its first page exactly like a real open, but with no list subscriber, and keep it in its
//! own slots until it is opened or expires.

use std::time::Instant;

use crate::api::extras::PreloadAggressiveness;

use super::*;

/// Events of the first page a preload loads: the page the room view asks for first when a
/// room is opened (`PAGE_SIZE` in the ui's room screen).
const PRELOAD_PAGE: u16 = 50;
/// Events loaded by an Aggressive preload: twice the first page, so the open has more to show.
const PRELOAD_PAGE_AGGRESSIVE: u16 = PRELOAD_PAGE * 2;
/// Preloaded rooms kept for the Light level.
const PRELOAD_SLOTS_LIGHT: usize = 1;
/// Preloaded rooms kept for the Aggressive level (twice the Balanced default).
const PRELOAD_SLOTS_AGGRESSIVE: usize = PRELOAD_SLOTS * 2;

/// What a preload loads and keeps at one aggressiveness level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Profile {
    /// Events loaded for the room's timeline.
    page: u16,
    /// Preloaded rooms kept, most recent first.
    slots: usize,
}

/// The page and slot budget of `aggressiveness`. Balanced is the previous fixed behaviour.
fn profile(aggressiveness: PreloadAggressiveness) -> Profile {
    match aggressiveness {
        PreloadAggressiveness::Light => Profile {
            page: PRELOAD_PAGE,
            slots: PRELOAD_SLOTS_LIGHT,
        },
        PreloadAggressiveness::Balanced => Profile {
            page: PRELOAD_PAGE,
            slots: PRELOAD_SLOTS,
        },
        PreloadAggressiveness::Aggressive => Profile {
            page: PRELOAD_PAGE_AGGRESSIVE,
            slots: PRELOAD_SLOTS_AGGRESSIVE,
        },
    }
}

/// Handles `TimelineCmd::Preload`. Fire-and-forget: nothing is answered, a failure is logged
/// only. A room already open, warm, preloaded or being preloaded is left alone; a preload
/// still building for another room is abandoned (its timeline is discarded, not stored).
pub(in crate::timeline) async fn preload(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    aggressiveness: PreloadAggressiveness,
) {
    reg.ensure_watcher(ctx);
    let generation = reg.generation();
    let profile = profile(aggressiveness);
    let Some(id) = reg.claim_preload(room, profile.slots) else {
        return;
    };
    let started = Instant::now();
    let built = build_preload(reg, ctx, room, id, profile.page).await;
    match built {
        Some((timeline, show_hidden)) => {
            if reg.store_preloaded(room, timeline, show_hidden, id, generation, profile.slots) {
                let ttl = reg.preload_ttl();
                let expiring = reg.clone();
                let expiring_room = room.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(ttl).await;
                    expiring.expire_preload(&expiring_room, id);
                });
                tracing::debug!(
                    room = %room,
                    elapsed_ms = started.elapsed().as_millis(),
                    "timeline preloaded"
                );
            }
        }
        None => {
            if reg.preload_current(id, room) {
                tracing::warn!(room = %room, "preload failed");
            }
        }
    }
    reg.clear_preload_flight(id);
}

/// Builds `room`'s timeline like a real open (same build, with the room's focus) and loads
/// its first `page` events. `None` when the build failed (already logged by the caller) or when
/// the flight `id` was superseded meanwhile: the timeline is then abandoned.
async fn build_preload(
    reg: &Registry,
    ctx: &CoreCtx,
    room: &RoomId,
    id: u64,
    page: u16,
) -> Option<(Arc<Timeline>, bool)> {
    let built: Result<(Arc<Timeline>, bool), Failure> = async {
        let client = client(ctx)?;
        let sdk_room = sdk_room(&client, room)?;
        let show_hidden = hidden_events_shown(ctx).await;
        let timeline = build(
            &sdk_room,
            reg.focus_of(room),
            reg.utd_hook(ctx, &client),
            show_hidden,
            Arc::clone(ctx.thread_members()),
        )
        .await?;
        Ok((timeline, show_hidden))
    }
    .await;
    let (timeline, show_hidden) = match built {
        Ok(built) => built,
        Err(failure) => {
            tracing::warn!(error = ?failure, room = %room, "preload build failed");
            return None;
        }
    };
    if !reg.preload_current(id, room) {
        return None;
    }
    // The first page (or two for Aggressive), as the room view loads it on open. A failure
    // leaves the timeline usable (the open loads the page then, as usual), so it is logged only.
    if let Err(err) = timeline.paginate_backwards(page).await {
        tracing::warn!(error = %err, room = %room, "preload first page failed");
    }
    Some((timeline, show_hidden))
}

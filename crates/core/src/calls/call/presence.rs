//! This device's membership in a call while it is in one: the presence published to the room,
//! its keep-alive, and the end of the membership.

use super::*;

/// The membership of this device while it is in a call: the state key, the delayed leave, and the
/// keep-alive task. Dropping it stops the keep-alive; the delayed leave then ends the membership.
pub(crate) struct Presence {
    state_key: String,
    pub(super) delay: DelayId,
    keep_alive: JoinHandle<()>,
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.keep_alive.abort();
    }
}

/// The content of the ring or notification that starts a call. It points at the membership event
/// that started it. `ring` is set for a direct message of two.
pub(crate) fn notification_content(
    ring: bool,
    intent: &CallIntent,
    membership_id: &str,
    sender_ts: u64,
    room_id: &str,
) -> Value {
    json!({
        "notification_type": if ring { "ring" } else { "notification" },
        "sender_ts": sender_ts,
        "lifetime": NOTIFICATION_LIFETIME_MS,
        "m.mentions": {"room": true, "user_ids": []},
        "m.call.intent": intent_name(intent),
        "slot_id": format!("m.call#{room_id}"),
        "msc4354_sticky_key": format!("m.call#{room_id}"),
        "m.relates_to": {"rel_type": "m.reference", "event_id": membership_id},
    })
}

/// Publishes the membership `membership` of `me` (user, device) under `state_key` in `room`, then
/// runs `connect` (the LiveKit connect of a live call), and returns the presence with the value of
/// `connect`.
///
/// Schedules the delayed leave, sends the membership, starts the keep-alive, then waits for
/// `connect`. A failure at any step after the delayed leave was created rolls the membership back:
/// the delayed leave is sent now, or, without one, the leave is written when the membership may
/// have been written. The ring or notification comes last, once `connect` succeeded, and only when
/// no other device is live in the call. A failed notification is logged and does not fail the join.
pub(crate) async fn publish_presence<T>(
    room: &Room,
    state_key: &str,
    me: (&str, &str),
    membership: Value,
    intent: &CallIntent,
    pace: Pace,
    connect: impl Future<Output = Result<T, CallsError>>,
) -> Result<(Presence, T), CallsError> {
    let delay: DelayId = Arc::new(StdMutex::new(send_delayed_leave(room, state_key).await?));
    let mut written = false;
    let (first, event_id) =
        match write_membership(room, state_key, me, &membership, &mut written).await {
            Ok(joined) => joined,
            Err(err) => {
                if let Err(undo) = end_membership(room, state_key, &delay, written).await {
                    debug!("cannot undo the membership after a failed join: {undo}");
                }
                return Err(err);
            }
        };
    let presence = Presence {
        state_key: state_key.to_owned(),
        keep_alive: spawn_keep_alive(
            room.clone(),
            state_key.to_owned(),
            Arc::clone(&delay),
            membership,
            pace,
        ),
        delay,
    };
    let value = match connect.await {
        Ok(value) => value,
        Err(err) => {
            if let Err(undo) = end_presence(room, &presence).await {
                debug!("cannot undo the membership after a failed connect: {undo}");
            }
            return Err(err);
        }
    };
    if first && let Err(err) = notify(room, intent, &event_id).await {
        warn!("cannot notify the room of the call: {err}");
    }
    Ok((presence, value))
}

/// Reads the call and writes the membership. Returns whether no other device was live, and the
/// event ID of the membership. `written` is set before the membership is sent, because a failed
/// send may still have written it.
pub(super) async fn write_membership(
    room: &Room,
    state_key: &str,
    me: (&str, &str),
    membership: &Value,
    written: &mut bool,
) -> Result<(bool, String), CallsError> {
    let members = read_state(room).await?;
    let first = !live_devices(&members, now_ms())
        .iter()
        .any(|device| device.vm.user.as_str() != me.0 || device.vm.device.as_str() != me.1);
    *written = true;
    let event_id = send_membership(room, state_key, membership.clone()).await?;
    Ok((first, event_id))
}

/// Sends the ring (a direct message of two joined members) or the notification of a call that
/// started with the membership `membership_id`.
pub(super) async fn notify(
    room: &Room,
    intent: &CallIntent,
    membership_id: &str,
) -> Result<(), CallsError> {
    let ring = room.is_direct().await.unwrap_or(false) && room.joined_members_count() == 2;
    let content = notification_content(
        ring,
        intent,
        membership_id,
        now_ms(),
        room.room_id().as_str(),
    );
    room.send_raw(NOTIFICATION_EVENT_TYPE, content).await?;
    Ok(())
}

/// The delay ID that is current, if there is one.
pub(super) fn current_delay(delay: &DelayId) -> Option<String> {
    delay.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Keeps the membership alive until it is aborted: restarts the delayed leave every
/// [`RESTART_EVERY`], and sends `membership` again every [`RESEND_EVERY`].
///
/// A failed restart is retried at the next tick. After [`RESTART_FAILURES_BEFORE_RECOVERY`]
/// failures in a row, [`recover`] replaces the delayed leave and sends the membership again. Missed
/// ticks are skipped, so a slow restart does not make a burst of them.
pub(super) fn spawn_keep_alive(
    room: Room,
    state_key: String,
    delay: DelayId,
    membership: Value,
    pace: Pace,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut restart = interval_at(Instant::now() + pace.restart, pace.restart);
        restart.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut resend = interval_at(Instant::now() + pace.resend, pace.resend);
        resend.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut failures: u32 = 0;
        loop {
            tokio::select! {
                _ = restart.tick() => {
                    if let Some(id) = current_delay(&delay) {
                        match update_delayed(&room, &id, DelayedAction::Restart).await {
                            Ok(()) => failures = 0,
                            Err(err) => {
                                failures += 1;
                                warn!("cannot restart the delayed leave ({failures} in a row): {err}");
                                if failures >= RESTART_FAILURES_BEFORE_RECOVERY
                                    && recover(&room, &state_key, &delay, &membership).await
                                {
                                    failures = 0;
                                }
                            }
                        }
                    }
                }
                _ = resend.tick() => {
                    if let Err(err) = send_membership(&room, &state_key, membership.clone()).await {
                        warn!("cannot renew the membership: {err}");
                    }
                }
            }
        }
    })
}

/// Replaces the delayed leave of a membership whose restarts fail, then sends the membership again.
/// The new delay ID is stored as soon as it exists, so the next restart uses it even when the
/// membership cannot be sent. Returns whether the membership was sent.
pub(super) async fn recover(
    room: &Room,
    state_key: &str,
    delay: &DelayId,
    membership: &Value,
) -> bool {
    match send_delayed_leave(room, state_key).await {
        Ok(fresh) => *delay.lock().unwrap_or_else(PoisonError::into_inner) = fresh,
        Err(err) => {
            warn!("cannot create a new delayed leave: {err}");
            return false;
        }
    }
    match send_membership(room, state_key, membership.clone()).await {
        Ok(_) => true,
        Err(err) => {
            warn!("cannot send the membership again: {err}");
            false
        }
    }
}

/// Ends the membership of `presence`: stops the keep-alive, then ends the membership (see
/// [`end_membership`]).
pub(crate) async fn end_presence(room: &Room, presence: &Presence) -> Result<(), CallsError> {
    presence.keep_alive.abort();
    end_membership(room, &presence.state_key, &presence.delay, true).await
}

/// Ends the membership under `state_key`: the delayed leave is sent now. When there is none, or
/// sending it fails, the leave is written, if the membership may have been written (`written`).
/// A delayed leave that cannot be sent is an error only when nothing was written.
pub(super) async fn end_membership(
    room: &Room,
    state_key: &str,
    delay: &DelayId,
    written: bool,
) -> Result<(), CallsError> {
    if let Some(id) = current_delay(delay) {
        match update_delayed(room, &id, DelayedAction::Send).await {
            Ok(()) => return Ok(()),
            Err(err) if !written => return Err(err),
            Err(err) => debug!("cannot send the delayed leave now, leaving directly: {err}"),
        }
    }
    if written {
        send_membership(room, state_key, leave_content()).await?;
    }
    Ok(())
}

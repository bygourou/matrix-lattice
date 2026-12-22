//! The producer task of a list: relays SDK diffs to the list and watches the hidden events.

use matrix_sdk_ui::timeline::{EncryptedMessage, MsgLikeKind, TimelineItemContent};

use super::*;

/// The producer of the list of `source`. It re-opens the timeline and sends a fresh
/// `Reset` when the focus changes or the sink asks for a reset. A smooth re-subscribe (a
/// return from an event focus to live) sends only the diffs from the old snapshot to the new
/// one, so the list is not rebuilt for items it already shows.
pub(super) async fn produce(
    reg: Registry,
    ctx: CoreCtx,
    source: Source,
    mut sink: ListSink<TimelineItem>,
) {
    let key = source.key();
    let mut run = reg.start(&key);
    publish_watched(&reg, &ctx);
    let _running = Running {
        reg: reg.clone(),
        key: key.clone(),
        id: run.id,
        ctx: ctx.clone(),
    };
    // The checks of the poll ends run as this producer's tasks: they outlive the re-subscribes
    // and end with the list.
    let tasks = CheckTasks::default();
    // The timeline and conversion of the previous iteration, to diff a smooth re-subscribe.
    let mut previous: Option<(Arc<Timeline>, OwnedUserId, bool)> = None;
    loop {
        // Read before the timeline is looked up: a focus change from here on is seen by
        // `relay`, which then restarts the loop.
        let generation = *run.requested.borrow_and_update();
        let smooth = *run.smooth.borrow();
        // Read on every (re)subscribe, so a changed setting applies from the next snapshot.
        let strict = exclude_insecure_devices(&ctx).await;
        let opened = async {
            let timeline = open_source(&reg, &ctx, &source).await?;
            let own = own_user(&ctx)?;
            let (items, diffs) = timeline.subscribe().await;
            Ok::<_, Failure>((timeline, own, items, diffs))
        }
        .await;
        let (timeline, own, items, diffs) = match opened {
            Ok(opened) => opened,
            Err(failure) => {
                tracing::warn!(error = ?failure, "timeline list stopped");
                ctx.error(Area::Timeline, None, failure.kind());
                return;
            }
        };
        // `timeline` stays alive for the whole relay: the diff stream ends with it.
        let checks = EndChecks::new(&reg, &key, timeline.room().clone(), &tasks);
        // Kept until the next re-subscribe: a stable poll is read again when it gets a response.
        let _stable_watch = checks.watch_stable();
        checks.scan(items.iter().map(|item| item.as_ref()), false);
        let fill = ProfileFill::new(&timeline, &tasks);
        items.iter().for_each(|item| fill.scan_item(item));
        items
            .iter()
            .for_each(|item| scan_backup_download(&ctx, timeline.room().room_id(), item));
        let mut snapshot = ListDiff::Reset(
            items
                .iter()
                .map(|item| item::to_vm_strict(item, &own, strict, checks.ends()))
                .collect(),
        );
        item::fill_redactions(timeline.room(), &mut snapshot).await;
        let ListDiff::Reset(snapshot) = snapshot else {
            return;
        };
        let mut rows = ThreadRows::new(matches!(source, Source::Thread { .. }), &snapshot);
        let old = match previous.take() {
            Some((old_timeline, old_own, old_strict)) if smooth => {
                let old_items = old_timeline.items().await;
                let mut old_snapshot = ListDiff::Reset(
                    old_items
                        .iter()
                        .map(|item| item::to_vm_strict(item, &old_own, old_strict, checks.ends()))
                        .collect(),
                );
                item::fill_redactions(old_timeline.room(), &mut old_snapshot).await;
                match old_snapshot {
                    ListDiff::Reset(items) => Some(items),
                    _ => None,
                }
            }
            _ => None,
        };
        let reset = match old {
            Some(old) => match swap_diffs(old, &snapshot) {
                Some(diffs) => {
                    let mut needs_reset = false;
                    for diff in diffs {
                        match sink.send(diff) {
                            SinkState::Sent => {}
                            SinkState::NeedsReset => {
                                needs_reset = true;
                                break;
                            }
                            SinkState::Closed => return,
                        }
                    }
                    needs_reset
                }
                None => true,
            },
            None => true,
        };
        if reset && sink.reset(snapshot).await == SinkState::Closed {
            return;
        }
        run.applied.send_replace(generation);
        let next = relay(
            &mut sink,
            diffs,
            &mut run.requested,
            &own,
            strict,
            Watch {
                checks: &checks,
                fill: &fill,
                rows: &mut rows,
                ctx: &ctx,
            },
            timeline.room(),
        )
        .await;
        previous = match next {
            Next::Stop => return,
            Next::Restart => Some((timeline, own, strict)),
            Next::NeedsReset => None,
        };
    }
}

/// Whether two timeline items stand for the same row across timelines: the same event
/// (its key does not change between timelines) or the same virtual separator. The SDK's
/// internal item ids differ from one timeline to another.
fn same_slot(left: &TimelineItem, right: &TimelineItem) -> bool {
    use crate::api::timeline::{EventKey, TimelineItemKind, VirtualItem};
    match (&left.kind, &right.kind) {
        (TimelineItemKind::Event(left), TimelineItemKind::Event(right)) => {
            matches!((&left.key, &right.key), (EventKey::Remote(a), EventKey::Remote(b)) if a == b)
                || matches!((&left.key, &right.key), (EventKey::Local(a), EventKey::Local(b)) if a == b)
        }
        (TimelineItemKind::Virtual(left), TimelineItemKind::Virtual(right)) => {
            matches!(
                (left, right),
                (VirtualItem::DayDivider { timestamp_ms: a }, VirtualItem::DayDivider { timestamp_ms: b }) if a == b
            ) || matches!(
                (left, right),
                (VirtualItem::ReadMarker, VirtualItem::ReadMarker)
                    | (VirtualItem::TimelineStart, VirtualItem::TimelineStart)
            )
        }
        _ => false,
    }
}

/// Diffs turning `old` into `new` without a `Reset`, when the two share a common prefix or
/// suffix of items. Items in the same slot but with changed content are sent as `Set`. Returns
/// `None` when there is nothing to share: a `Reset` is cheaper then.
pub(super) fn swap_diffs(
    old: Vec<TimelineItem>,
    new: &[TimelineItem],
) -> Option<Vec<ListDiff<TimelineItem>>> {
    let prefix = old
        .iter()
        .zip(new)
        .take_while(|(left, right)| same_slot(left, right))
        .count();
    let max_suffix = old.len().min(new.len()) - prefix;
    let mut suffix = 0;
    while suffix < max_suffix
        && same_slot(&old[old.len() - 1 - suffix], &new[new.len() - 1 - suffix])
    {
        suffix += 1;
    }
    if prefix == 0 && suffix == 0 && !old.is_empty() && !new.is_empty() {
        return None;
    }
    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];
    let mut diffs = Vec::new();
    for (index, item) in new[..prefix].iter().enumerate() {
        if old[index] != *item {
            diffs.push(ListDiff::Set {
                index,
                value: item.clone(),
            });
        }
    }
    if suffix == 0 {
        if prefix < old.len() {
            diffs.push(ListDiff::Truncate { length: prefix });
        }
    } else {
        for _ in 0..old_mid.len() {
            diffs.push(ListDiff::Remove { index: prefix });
        }
    }
    for (offset, item) in new_mid.iter().enumerate() {
        diffs.push(ListDiff::Insert {
            index: prefix + offset,
            value: item.clone(),
        });
    }
    let base = new.len() - suffix;
    for (offset, item) in new[base..].iter().enumerate() {
        if old[old.len() - suffix + offset] != *item {
            diffs.push(ListDiff::Set {
                index: base + offset,
                value: item.clone(),
            });
        }
    }
    Some(diffs)
}

/// Asks the timeline for the members of its room when an item shows a sender whose profile the
/// SDK could not read. The SDK reads sender profiles from the member store only, and sync loads
/// members lazily, so the sender of an older event may be missing (the row then shows the raw user
/// id). `Timeline::fetch_members` loads the members and fills the profiles; it is asked once per
/// subscription, and the request does nothing when the members are already synced.
#[derive(Clone)]
pub(in crate::timeline) struct ProfileFill {
    timeline: Arc<Timeline>,
    tasks: CheckTasks,
    asked: Arc<AtomicBool>,
}

impl ProfileFill {
    fn new(timeline: &Arc<Timeline>, tasks: &CheckTasks) -> Self {
        Self {
            timeline: timeline.clone(),
            tasks: tasks.clone(),
            asked: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Asks for the members if `item` is an event with a sender profile that is not ready.
    fn scan_item(&self, item: &SdkItem) {
        let unresolved = item
            .as_event()
            .is_some_and(|event| !event.sender_profile().is_ready());
        if !unresolved || self.asked.swap(true, Ordering::SeqCst) {
            return;
        }
        let timeline = self.timeline.clone();
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.spawn(async move { timeline.fetch_members().await });
    }

    /// Scans the items a diff brings in.
    fn scan_diff(&self, diff: &VectorDiff<Arc<SdkItem>>) {
        match diff {
            VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                values.iter().for_each(|item| self.scan_item(item));
            }
            VectorDiff::PushFront { value }
            | VectorDiff::PushBack { value }
            | VectorDiff::Insert { value, .. }
            | VectorDiff::Set { value, .. } => self.scan_item(value),
            _ => {}
        }
    }
}

/// Asks the backup downloader for the key of a UTD item, at most once per `(room, session)`
/// this run (see `crate::crypto::request_utd`).
fn scan_backup_download(ctx: &CoreCtx, room_id: &matrix_sdk::ruma::RoomId, item: &SdkItem) {
    let Some(event) = item.as_event() else {
        return;
    };
    let TimelineItemContent::MsgLike(content) = event.content() else {
        return;
    };
    let MsgLikeKind::UnableToDecrypt(EncryptedMessage::MegolmV1AesSha2 { session_id, .. }) =
        &content.kind
    else {
        return;
    };
    crate::crypto::request_utd(ctx, room_id, session_id, None);
}

/// Calls `scan` for every item in a vector diff.
fn scan_diff_items(diff: &VectorDiff<Arc<SdkItem>>, mut scan: impl FnMut(&SdkItem)) {
    match diff {
        VectorDiff::Append { values } | VectorDiff::Reset { values } => {
            values.iter().for_each(|item| scan(item));
        }
        VectorDiff::PushFront { value }
        | VectorDiff::PushBack { value }
        | VectorDiff::Insert { value, .. }
        | VectorDiff::Set { value, .. } => scan(value),
        _ => {}
    }
}

/// The "exclude insecure devices" setting: it decides the shield of encrypted events.
/// `false` when unset.
pub(in crate::timeline) async fn exclude_insecure_devices(ctx: &CoreCtx) -> bool {
    crate::settings::device_bool(ctx, crate::api::settings::EXCLUDE_INSECURE_DEVICES, false).await
}

/// The "show hidden events in timeline" setting: a timeline built with it keeps every event.
/// Read on each build, so it applies from the next (re)subscribe.
pub(in crate::timeline) async fn hidden_events_shown(ctx: &CoreCtx) -> bool {
    let setting = crate::api::settings::SHOW_HIDDEN_EVENTS;
    crate::settings::device_bool(ctx, setting.key, setting.default).await
}

/// What the producer does after a relay ends.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::timeline) enum Next {
    /// Open the timeline again; a smooth re-subscribe sends only the diffs.
    Restart,
    /// Open the timeline again and send a fresh `Reset`.
    NeedsReset,
    /// The list is over.
    Stop,
}

/// What `relay` looks at in each diff, to start the checks the SDK does not do itself, and the
/// rows it keeps for a thread.
pub(in crate::timeline) struct Watch<'a> {
    checks: &'a EndChecks,
    fill: &'a ProfileFill,
    rows: &'a mut ThreadRows,
    ctx: &'a CoreCtx,
}

/// Sends the diffs of one subscription until it must restart or the list is over.
pub(in crate::timeline) async fn relay(
    sink: &mut ListSink<TimelineItem>,
    diffs: impl Stream<Item = Vec<VectorDiff<Arc<SdkItem>>>>,
    focus: &mut watch::Receiver<u64>,
    own: &OwnedUserId,
    strict: bool,
    watch: Watch<'_>,
    room: &matrix_sdk::Room,
) -> Next {
    let Watch {
        checks,
        fill,
        rows,
        ctx,
    } = watch;
    let mut diffs = pin!(diffs);
    loop {
        tokio::select! {
            batch = diffs.next() => {
                let Some(batch) = batch else {
                    return Next::Stop;
                };
                for diff in batch {
                    checks.scan_diff(&diff);
                    fill.scan_diff(&diff);
                    scan_diff_items(&diff, |item| {
                        scan_backup_download(ctx, room.room_id(), item)
                    });
                    let mut diff = list_diff(diff, own, strict, checks.ends());
                    item::fill_redactions(room, &mut diff).await;
                    rows.track(room, &mut diff).await;
                    match sink.send(diff) {
                        SinkState::Sent => {}
                        // The sink's snapshot could not be taken from `items()`: it would
                        // already hold the diffs still queued here. A fresh subscription
                        // gives a consistent snapshot and stream.
                        SinkState::NeedsReset => return Next::NeedsReset,
                        SinkState::Closed => return Next::Stop,
                    }
                }
            }
            changed = focus.changed() => {
                return if changed.is_ok() { Next::Restart } else { Next::Stop };
            }
            () = sink.closed() => return Next::Stop,
        }
    }
}

/// Maps one SDK diff to the list contract, variant by variant.
pub(in crate::timeline) fn list_diff(
    diff: VectorDiff<Arc<SdkItem>>,
    own: &OwnedUserId,
    strict: bool,
    ends: &PollEnds,
) -> ListDiff<TimelineItem> {
    let convert = |item: &SdkItem| item::to_vm_strict(item, own, strict, ends);
    match diff {
        VectorDiff::Append { values } => {
            ListDiff::Append(values.iter().map(|item| convert(item)).collect())
        }
        VectorDiff::Clear => ListDiff::Clear,
        VectorDiff::PushFront { value } => ListDiff::PushFront(convert(&value)),
        VectorDiff::PushBack { value } => ListDiff::PushBack(convert(&value)),
        VectorDiff::PopFront => ListDiff::PopFront,
        VectorDiff::PopBack => ListDiff::PopBack,
        VectorDiff::Insert { index, value } => ListDiff::Insert {
            index,
            value: convert(&value),
        },
        VectorDiff::Set { index, value } => ListDiff::Set {
            index,
            value: convert(&value),
        },
        VectorDiff::Remove { index } => ListDiff::Remove { index },
        VectorDiff::Truncate { length } => ListDiff::Truncate { length },
        VectorDiff::Reset { values } => {
            ListDiff::Reset(values.iter().map(|item| convert(item)).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::timeline::{TimelineItemId, TimelineItemKind, VirtualItem};

    fn item(id: &str, timestamp_ms: u64) -> TimelineItem {
        TimelineItem {
            id: TimelineItemId(id.to_owned()),
            kind: TimelineItemKind::Virtual(VirtualItem::DayDivider { timestamp_ms }),
        }
    }

    fn apply(mut list: Vec<TimelineItem>, diffs: Vec<ListDiff<TimelineItem>>) -> Vec<TimelineItem> {
        for diff in diffs {
            diff.apply(&mut list).expect("diff applies");
        }
        list
    }

    #[test]
    fn swap_same_list_sends_nothing() {
        let old = vec![item("a", 1), item("b", 2)];
        assert_eq!(swap_diffs(old.clone(), &old), Some(Vec::new()));
    }

    #[test]
    fn swap_drops_old_front_items() {
        let old = vec![item("a", 1), item("b", 2), item("c", 3)];
        let new = vec![item("b", 2), item("c", 3)];
        let diffs = swap_diffs(old.clone(), &new).expect("a diff");
        assert!(!diffs.iter().any(|diff| matches!(diff, ListDiff::Reset(_))));
        assert_eq!(apply(old, diffs), new);
    }

    #[test]
    fn swap_adds_new_front_items() {
        let old = vec![item("b", 2), item("c", 3)];
        let new = vec![item("a", 1), item("b", 2), item("c", 3)];
        let diffs = swap_diffs(old.clone(), &new).expect("a diff");
        assert!(!diffs.iter().any(|diff| matches!(diff, ListDiff::Reset(_))));
        assert_eq!(apply(old, diffs), new);
    }

    #[test]
    fn swap_replaces_a_middle_item_and_sets_changed_content() {
        let old = vec![item("a", 1), item("x", 2), item("c", 3)];
        let new = vec![item("a", 1), item("y", 2), item("c", 4)];
        let diffs = swap_diffs(old.clone(), &new).expect("a diff");
        assert!(!diffs.iter().any(|diff| matches!(diff, ListDiff::Reset(_))));
        assert_eq!(apply(old, diffs), new);
    }

    #[test]
    fn swap_gives_up_without_a_shared_end_or_start() {
        let old = vec![item("a", 1)];
        let new = vec![item("b", 2)];
        assert_eq!(swap_diffs(old, &new), None);
    }
}

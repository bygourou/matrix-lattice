//! The producer task of a list: relays SDK diffs to the list and watches the hidden events.

use super::*;

/// The producer of the list of `source`. It re-opens the timeline and sends a fresh
/// `Reset` whenever the focus changes or the sink asks for a reset.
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
    loop {
        // Read before the timeline is looked up: a focus change from here on is seen by
        // `relay`, which then restarts the loop.
        let generation = *run.requested.borrow_and_update();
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
        // `_timeline` stays alive for the whole relay: the diff stream ends with it.
        let checks = EndChecks::new(&reg, &key, timeline.room().clone(), &tasks);
        // Kept until the next re-subscribe: a stable poll is read again when it gets a response.
        let _stable_watch = checks.watch_stable();
        checks.scan(items.iter().map(|item| item.as_ref()), false);
        let fill = ProfileFill::new(&timeline, &tasks);
        items.iter().for_each(|item| fill.scan_item(item));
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
        if sink.reset(snapshot).await == SinkState::Closed {
            return;
        }
        run.applied.send_replace(generation);
        if relay(
            &mut sink,
            diffs,
            &mut run.requested,
            &own,
            strict,
            Watch {
                checks: &checks,
                fill: &fill,
                rows: &mut rows,
            },
            timeline.room(),
        )
        .await
            == Next::Stop
        {
            return;
        }
    }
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
    /// Open the timeline again and send a `Reset`.
    Restart,
    /// The list is over.
    Stop,
}

/// What `relay` looks at in each diff, to start the checks the SDK does not do itself, and the
/// rows it keeps for a thread.
pub(in crate::timeline) struct Watch<'a> {
    checks: &'a EndChecks,
    fill: &'a ProfileFill,
    rows: &'a mut ThreadRows,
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
    let Watch { checks, fill, rows } = watch;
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
                    let mut diff = list_diff(diff, own, strict, checks.ends());
                    item::fill_redactions(room, &mut diff).await;
                    rows.track(room, &mut diff).await;
                    match sink.send(diff) {
                        SinkState::Sent => {}
                        // The sink's snapshot could not be taken from `items()`: it would
                        // already hold the diffs still queued here. A fresh subscription
                        // gives a consistent snapshot and stream.
                        SinkState::NeedsReset => return Next::Restart,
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

//! The subscription operations the handler dispatches (get, add, remove, mark seen, matches) and the list
//! emitted to the UI.

use super::*;

/// Pushes the list of `owner` to the UI, as a push with no request. Errors are logged only: the
/// list is pushed again at the next change.
pub(super) async fn push_list(state: &Arc<StoreState>, ctx: &CoreCtx, owner: String) {
    let store = match open_for(state, owner.clone(), ctx).await {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!(error = %err, "subscriptions unavailable");
            return;
        }
    };
    match blocking(move || snapshot(&store)).await {
        Ok(subscriptions) => {
            if let Err(err) = emit_list(state, ctx, &owner, None, subscriptions) {
                tracing::debug!(error = %err, "subscriptions pushed for another account");
            }
        }
        Err(err) => tracing::warn!(error = %err, "subscriptions read failed"),
    }
}

/// Answers a command with the list, or with its error.
pub(super) fn answer_list(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    request: RequestId,
    owner: Option<&str>,
    result: Result<Vec<Subscription>, ExtrasError>,
) {
    let emitted = result.and_then(|subscriptions| {
        let owner = owner.ok_or(ExtrasError::NoAccount)?;
        emit_list(state, ctx, owner, Some(request), subscriptions)
    });
    if let Err(err) = emitted {
        ctx.error(Area::Extras, Some(request), err.kind());
    }
}

/// Emits the list, with the room names the client knows. Nothing is emitted once the logged-in
/// account is no longer `owner`. The check and the emit hold the cache lock, which logout takes to
/// clear the cache, so a list of a previous account cannot land after the logout.
pub(super) fn emit_list(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    request: Option<RequestId>,
    mut subscriptions: Vec<Subscription>,
) -> Result<(), ExtrasError> {
    let _cache = lock(&state.cache);
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return Err(ExtrasError::NoAccount);
    }
    name_rooms(ctx, &mut subscriptions);
    ctx.emit(Event::Extras(ExtrasEvt::Subscriptions {
        request,
        subscriptions,
    }));
    Ok(())
}

/// Emits one event, once the logged-in account is still `owner` (see `emit_list`).
pub(super) fn emit_for(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    event: Event,
) -> Result<(), ExtrasError> {
    let _cache = lock(&state.cache);
    if logged_in_user(ctx).as_deref() != Some(owner) {
        return Err(ExtrasError::NoAccount);
    }
    ctx.emit(event);
    Ok(())
}

/// Replaces the room IDs of the list by the room names the client knows. The ID stays when the
/// client does not know the room.
pub(super) fn name_rooms(ctx: &CoreCtx, subscriptions: &mut [Subscription]) {
    let Some(client) = ctx.client() else {
        return;
    };
    for subscription in subscriptions {
        if let Some(name) = room_name(&client, subscription.room.as_str()) {
            subscription.room_name = name;
        }
    }
}

/// The name of a room the client knows, `None` otherwise.
pub(super) fn room_name(client: &Client, room: &str) -> Option<String> {
    let room = known_room(client, room)?;
    room.cached_display_name()
        .map(|name| crate::rooms::name::name_text(&name))
}

/// The room of the client, joined or not. `None` when it is unknown or the ID does not parse.
pub(super) fn known_room(client: &Client, room: &str) -> Option<Room> {
    let id = SdkRoomId::parse(room).ok()?;
    client.get_room(&id)
}

/// The room of the client when the account has joined it. `None` otherwise.
pub(super) fn joined_room(client: &Client, room: &str) -> Option<Room> {
    known_room(client, room).filter(|room| room.state() == RoomState::Joined)
}

/// Fills the sender names of the matches, from the member of the room the client knows. A name
/// is looked up once per sender and room.
pub(super) async fn name_senders(client: &Client, matches: &mut [SubscriptionMatch]) {
    let mut names: HashMap<(String, String), Option<String>> = HashMap::new();
    for found in matches {
        let key = (
            found.room.as_str().to_owned(),
            found.sender.as_str().to_owned(),
        );
        let name = match names.get(&key) {
            Some(name) => name.clone(),
            None => {
                let name = member_name(client, found.room.as_str(), found.sender.as_str()).await;
                names.insert(key, name.clone());
                name
            }
        };
        found.sender_name = name;
    }
}

/// The display name of a member of a room the client knows, `None` when unknown.
pub(super) async fn member_name(client: &Client, room: &str, sender: &str) -> Option<String> {
    let room = known_room(client, room)?;
    let sender = SdkUserId::parse(sender).ok()?;
    let member = room.get_member_no_sync(&sender).await.ok()??;
    member.display_name().map(str::to_owned)
}

/// Handles `ExtrasCmd::GetSubscriptions`: answers with the list, empty while the feature is off.
pub(in crate::extras) async fn get(state: &Arc<StoreState>, request: RequestId, ctx: &CoreCtx) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, snapshot).await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::AddSubscription`: adds the word unless the room already has it, then
/// answers with the list. A new subscription is backfilled in the background. `FeatureOff` while
/// the feature is off.
pub(in crate::extras) async fn add(
    state: &Arc<StoreState>,
    request: RequestId,
    room: RoomId,
    word: SubscriptionWord,
    days: u32,
    ctx: &CoreCtx,
) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = match checked_add(&room, &word.0, ctx) {
        Ok(word) => {
            status::for_account(state, ctx, move |store| {
                let now = now_millis_u64();
                let added = add_in(store, &room, &word, days, now)?;
                Ok((added, snapshot(store)?))
            })
            .await
        }
        Err(err) => Err(err),
    };
    let result = result.map(|(added, subscriptions)| {
        if added {
            spawn_backfill(state, ctx);
        }
        subscriptions
    });
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::RemoveSubscription`: removes the subscription and its matches, then
/// answers with the list. An unknown ID (or the feature being off) is `SubscriptionNotFound`.
pub(in crate::extras) async fn remove(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    ctx: &CoreCtx,
) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        if !remove_in(store, id)? {
            return Err(ExtrasError::SubscriptionNotFound);
        }
        snapshot(store)
    })
    .await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::MarkSubscriptionSeen`: the matches up to now are no longer new, then
/// answers with the list.
pub(in crate::extras) async fn mark_seen(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    ctx: &CoreCtx,
) {
    let _order = state.subscription_order.lock().await;
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        if !mark_seen_in(store, id, now_millis_u64())? {
            return Err(ExtrasError::SubscriptionNotFound);
        }
        snapshot(store)
    })
    .await;
    answer_list(state, ctx, request, owner.as_deref(), result);
}

/// Handles `ExtrasCmd::GetSubscriptionMatches`: answers with the matches of the subscription
/// within its window, newest first, with the sender names the client knows.
pub(in crate::extras) async fn matches(
    state: &Arc<StoreState>,
    request: RequestId,
    id: u64,
    ctx: &CoreCtx,
) {
    let owner = logged_in_user(ctx);
    let result = status::for_account(state, ctx, move |store| {
        matches_in(store, id, now_millis_u64())
    })
    .await;
    let result = match result {
        Ok(mut matches) => {
            if let Some(client) = ctx.client() {
                name_senders(&client, &mut matches).await;
            }
            Ok(matches)
        }
        Err(err) => Err(err),
    };
    let emitted = result.and_then(|matches| {
        let owner = owner.as_deref().ok_or(ExtrasError::NoAccount)?;
        emit_for(
            state,
            ctx,
            owner,
            Event::Extras(ExtrasEvt::SubscriptionMatches {
                request,
                id,
                matches,
            }),
        )
    });
    if let Err(err) = emitted {
        ctx.error(Area::Extras, Some(request), err.kind());
    }
}

/// Called when the MessageSubscriptions feature changes, after its answer. Turning it on backfills
/// the subscriptions; turning it off cancels the backfill. Either way the visible list is pushed.
pub(in crate::extras) async fn feature_changed(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    enabled: bool,
) {
    let _order = state.subscription_order.lock().await;
    if enabled {
        spawn_backfill(state, ctx);
    } else {
        state.subscriptions.cancel();
        ctx.abort_task(BACKFILL_TASK);
    }
    if let Some(owner) = logged_in_user(ctx) {
        push_list(state, ctx, owner).await;
    }
}

/// Called at logout: the backfill is cancelled and the empty list is pushed.
pub(in crate::extras) fn logout(state: &Arc<StoreState>, ctx: &CoreCtx) {
    state.subscriptions.cancel();
    ctx.abort_task(BACKFILL_TASK);
    ctx.emit(Event::Extras(ExtrasEvt::Subscriptions {
        request: None,
        subscriptions: Vec::new(),
    }));
}

/// Starts the backfill of every subscription of the logged-in account, unless a run of that account
/// already goes (the request is then merged into its next pass). Nothing starts without an account.
pub(in crate::extras) fn spawn_backfill(state: &Arc<StoreState>, ctx: &CoreCtx) {
    let Some(owner) = logged_in_user(ctx) else {
        return;
    };
    let Some(cancel) = state.subscriptions.request(&owner) else {
        return;
    };
    let task = tokio::spawn(backfill(Arc::clone(state), ctx.clone(), owner, cancel));
    ctx.replace_task(BACKFILL_TASK, task.abort_handle());
}

/// The list at login, pushed with the other login pushes, and the backfill started when there is
/// a subscription. The caller holds `subscription_order`, and must not be waiting on it.
pub(in crate::extras) fn emit_at_login(
    state: &Arc<StoreState>,
    ctx: &CoreCtx,
    owner: &str,
    subscriptions: Vec<Subscription>,
) {
    let any = !subscriptions.is_empty();
    match emit_list(state, ctx, owner, None, subscriptions) {
        Ok(()) if any => spawn_backfill(state, ctx),
        Ok(()) => {}
        Err(err) => tracing::debug!(error = %err, "login list not pushed: the account changed"),
    }
}

/// The subscriptions of the store, within their windows, as the UI shows them. Empty while the
/// MessageSubscriptions feature is off.
pub(in crate::extras) fn snapshot(store: &ExtrasStore) -> Result<Vec<Subscription>, ExtrasError> {
    store.with_conn(|conn| snapshot_on(conn, now_millis_u64()))
}

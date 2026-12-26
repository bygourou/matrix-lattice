//! Rooms area (W2). The handler only dispatches; features live in sibling files.

mod account_rules;
mod actions;
mod aliases;
mod banned;
mod create;
mod devtools;
mod directory;
mod error;
mod export;
mod filters;
pub(crate) mod folders;
mod general;
mod ignore;
mod invites;
mod join;
mod members;
mod moderation;
pub(crate) mod name;
mod notif_list;
pub(crate) mod notification_mode;
mod notifications;
mod notify;
mod pins;
mod read_state;
mod removal;
mod roles;
mod room_list;
mod security;
mod space_hierarchy;
mod space_list;
mod space_manage;
mod space_order;
mod space_targets;
mod spaces;
mod state;
mod state_writes;
mod sync;
mod thread_unread;
mod unread_backfill;
mod upgrade;

pub use error::RoomsError;
#[cfg(feature = "search-index")]
pub(crate) use export::utc_parts;
pub use state::{RoomsState, Synced};

/// The unread messages and mentions of a room, as the badges count them (see `room_list`).
/// Also used by the space bar and the pinned rooms.
pub(crate) use read_state::{clear_counts_locally, mark_room_read_locally, record_own_receipt};
pub(crate) use room_list::{room_avatar, unread_mentions, unread_messages};

use std::sync::{Arc, OnceLock};

use crate::api::{Area, Event, ListKey, ListSubscription, RoomsCmd, RoomsEvt};
use crate::ctx::{AreaHandler, CoreCtx};

/// Key of the task that starts and stops sync with the client, in the core's task registry.
const CLIENT_WATCH_TASK: &str = "rooms.client_watch";
/// Key of the task that turns sync notifications into `RoomsEvt::Notification`.
const NOTIFY_TASK: &str = "rooms.notify";
/// Key of the task that scans the rooms with unread threads.
const THREAD_UNREAD_TASK: &str = "rooms.thread_unread";
/// Key of the task that counts the unread messages of the folders.
const FOLDER_COUNTS_TASK: &str = "rooms.folder_counts";

/// Handles [`RoomsCmd`].
#[derive(Debug, Default)]
pub struct RoomsHandler {
    /// Shared with the client watcher task, which outlives any single command.
    state: Arc<RoomsState>,
    /// Set once the client watcher is running; its value is unused.
    watcher: OnceLock<()>,
    /// Root space orders written by this session, shared with the spaces list producer.
    order: Arc<space_order::OrderEcho>,
    /// Held across a space move (read of the orders, then the writes), so that two moves
    /// running at once do not both plan from the same orders.
    order_writes: tokio::sync::Mutex<()>,
    /// The chat exports running, so `CancelExport` can stop them.
    exports: export::Exports,
}

impl RoomsHandler {
    /// Starts the task that runs sync while a client exists. Only the first call starts it:
    /// the handler has no context at construction, so the first command or list
    /// subscription does it.
    fn ensure_watcher(&self, ctx: &CoreCtx) {
        self.watcher.get_or_init(|| {
            // Subscribe here, not in the task: a client set before the task runs is still seen.
            let changes = ctx.client_changes();
            let state = Arc::clone(&self.state);
            let task_ctx = ctx.clone();
            let task = tokio::spawn(async move {
                sync::watch_client(&state, &task_ctx, changes).await;
            });
            ctx.replace_task(CLIENT_WATCH_TASK, task.abort_handle());

            let notify_changes = ctx.client_changes();
            let notify_ctx = ctx.clone();
            let notify = tokio::spawn(async move {
                notify::watch_clients(&notify_ctx, notify_changes).await;
            });
            ctx.replace_task(NOTIFY_TASK, notify.abort_handle());

            let subscribe_state = Arc::clone(&self.state);
            let subscribe_ctx = ctx.clone();
            let subscribe = tokio::spawn(async move {
                sync::follow_timeline_rooms(&subscribe_state, &subscribe_ctx).await;
            });
            ctx.replace_task(sync::SUBSCRIBE_TASK, subscribe.abort_handle());

            let threads_state = Arc::clone(&self.state);
            let threads_ctx = ctx.clone();
            let threads = tokio::spawn(async move {
                thread_unread::watch_clients(&threads_state, &threads_ctx).await;
            });
            ctx.replace_task(THREAD_UNREAD_TASK, threads.abort_handle());

            let counts_state = Arc::clone(&self.state);
            let counts_ctx = ctx.clone();
            let counts = tokio::spawn(async move {
                folders::counts::watch(&counts_state, &counts_ctx).await;
            });
            ctx.replace_task(FOLDER_COUNTS_TASK, counts.abort_handle());
        });
    }
}

impl AreaHandler for RoomsHandler {
    type Cmd = RoomsCmd;

    fn start(&self, ctx: &CoreCtx) {
        self.ensure_watcher(ctx);
    }

    async fn handle(&self, cmd: RoomsCmd, ctx: &CoreCtx) {
        self.ensure_watcher(ctx);
        match cmd {
            RoomsCmd::Ping { request } => ctx.emit(Event::Rooms(RoomsEvt::Pong { request })),
            RoomsCmd::StartSync => sync::start(&self.state, ctx).await,
            RoomsCmd::StopSync => sync::stop(&self.state, ctx).await,
            RoomsCmd::SetRoomListQuery(query) => {
                self.state.query.send_replace(query);
            }
            RoomsCmd::LoadMoreRooms => self.state.more_rooms.notify_one(),
            RoomsCmd::SetFavourite {
                request,
                room,
                value,
            } => actions::set_favourite(request, room, value, ctx).await,
            RoomsCmd::SetLowPriority {
                request,
                room,
                value,
            } => actions::set_low_priority(request, room, value, ctx).await,
            RoomsCmd::SetUnread {
                request,
                room,
                unread,
                private,
            } => actions::set_unread(request, room, unread, private, ctx).await,
            RoomsCmd::MarkAllRead {
                request,
                scope,
                private,
            } => {
                let thread_unread = self.state.thread_unread.borrow().clone();
                actions::mark_all_read(request, scope, private, thread_unread, ctx).await;
            }
            RoomsCmd::Leave { request, room } => actions::leave(request, room, ctx).await,
            RoomsCmd::Forget { request, room } => actions::forget(request, room, ctx).await,
            RoomsCmd::GetInvitePreview { request, room } => {
                invites::preview(request, room, ctx).await;
            }
            RoomsCmd::AcceptInvite { request, room } => {
                invites::accept(request, room, ctx).await;
            }
            RoomsCmd::DeclineInvite {
                request,
                room,
                ignore_inviter,
            } => invites::decline(request, room, ignore_inviter, ctx).await,
            RoomsCmd::CreateRoom { request, options } => {
                create::create_room(request, options, ctx).await;
            }
            RoomsCmd::CreateDm { request, user } => create::create_dm(request, user, ctx).await,
            RoomsCmd::JoinRoom {
                request,
                target,
                via,
            } => join::join(request, target, via, ctx).await,
            RoomsCmd::Knock {
                request,
                target,
                via,
                reason,
            } => join::knock(request, target, via, reason, ctx).await,
            RoomsCmd::GetRoomPreview {
                request,
                target,
                via,
            } => join::preview(request, target, via, ctx).await,
            RoomsCmd::SearchDirectory {
                request,
                server,
                term,
                since,
                limit,
                room_type,
            } => directory::search(request, server, term, since, limit, room_type, ctx).await,
            RoomsCmd::InviteUser {
                request,
                room,
                user,
                reason,
            } => members::invite(request, room, user, reason, ctx).await,
            RoomsCmd::KickUser {
                request,
                room,
                user,
                reason,
            } => {
                members::moderate(request, members::Moderation::Kick, room, user, reason, ctx).await
            }
            RoomsCmd::BanUser {
                request,
                room,
                user,
                reason,
            } => {
                members::moderate(request, members::Moderation::Ban, room, user, reason, ctx).await
            }
            RoomsCmd::UnbanUser {
                request,
                room,
                user,
                reason,
            } => {
                members::moderate(request, members::Moderation::Unban, room, user, reason, ctx)
                    .await
            }
            RoomsCmd::SearchUsers {
                request,
                term,
                limit,
            } => members::search_users(request, term, limit, ctx).await,
            RoomsCmd::GetUserProfile { request, user } => {
                members::user_profile(request, user, ctx).await
            }
            RoomsCmd::GetRoomSummary { request, room } => {
                general::summary(request, room, ctx).await
            }
            RoomsCmd::GetRoomSettings { request, room } => general::get(request, room, ctx).await,
            RoomsCmd::SetRoomName {
                request,
                room,
                name,
            } => {
                general::set_name(request, room, name, ctx).await;
            }
            RoomsCmd::SetRoomTopic {
                request,
                room,
                topic,
            } => {
                general::set_topic(request, room, topic, ctx).await;
            }
            RoomsCmd::SetRoomAvatar {
                request,
                room,
                mime,
                data,
            } => {
                general::set_avatar(request, room, mime, data, ctx).await;
            }
            RoomsCmd::RemoveRoomAvatar { request, room } => {
                general::remove_avatar(request, room, ctx).await;
            }
            RoomsCmd::SetRoomAvatarUrl { request, room, url } => {
                general::set_avatar_url(request, room, url, ctx).await;
            }
            RoomsCmd::SetUrlPreviews {
                request,
                room,
                enabled,
            } => {
                general::set_url_previews(request, room, enabled, ctx).await;
            }
            RoomsCmd::GetAliases { request, room } => aliases::get(request, room, ctx).await,
            RoomsCmd::AddLocalAlias {
                request,
                room,
                alias,
            } => {
                aliases::add_local(request, room, alias, ctx).await;
            }
            RoomsCmd::RemoveLocalAlias {
                request,
                room,
                alias,
            } => {
                aliases::remove_local(request, room, alias, ctx).await;
            }
            RoomsCmd::SetAliasPublished {
                request,
                room,
                alias,
                published,
            } => {
                aliases::set_published(request, room, alias, published, ctx).await;
            }
            RoomsCmd::SetCanonicalAlias {
                request,
                room,
                alias,
            } => {
                aliases::set_canonical(request, room, alias, ctx).await;
            }
            RoomsCmd::GetSecuritySettings { request, room } => {
                security::get(request, room, ctx).await;
            }
            RoomsCmd::SetJoinRule {
                request,
                room,
                rule,
            } => {
                security::set_join_rule(request, room, rule, ctx).await;
            }
            RoomsCmd::SetGuestAccess {
                request,
                room,
                allowed,
            } => {
                security::set_guest_access(request, room, allowed, ctx).await;
            }
            RoomsCmd::SetHistoryVisibility {
                request,
                room,
                visibility,
            } => {
                security::set_history_visibility(request, room, visibility, ctx).await;
            }
            RoomsCmd::EnableEncryption { request, room } => {
                security::enable_encryption(request, room, ctx).await;
            }
            RoomsCmd::GetPermissions { request, room } => roles::get(request, room, ctx).await,
            RoomsCmd::SetUserPowerLevel {
                request,
                room,
                user,
                level,
            } => {
                roles::set_user_level(request, room, user, level, ctx).await;
            }
            RoomsCmd::SetEventPowerLevel {
                request,
                room,
                event_type,
                level,
            } => {
                roles::set_event_level(request, room, event_type, level, ctx).await;
            }
            RoomsCmd::SetPowerDefaults {
                request,
                room,
                defaults,
            } => {
                roles::set_defaults(request, room, defaults, ctx).await;
            }
            RoomsCmd::GetRoomNotificationMode { request, room } => {
                notifications::get(request, room, ctx).await;
            }
            RoomsCmd::SetRoomNotificationMode {
                request,
                room,
                mode,
            } => {
                notifications::set(request, room, mode, ctx).await;
            }
            RoomsCmd::IgnoreUser { request, user } => ignore::ignore(request, user, ctx).await,
            RoomsCmd::UnignoreUser { request, user } => ignore::unignore(request, user, ctx).await,
            RoomsCmd::GetIgnoredUsers { request } => ignore::list(request, ctx).await,
            RoomsCmd::GetPinnedEvents { request, room } => pins::list(request, room, ctx).await,
            RoomsCmd::PinEvent {
                request,
                room,
                event,
            } => {
                pins::pin(request, room, event, ctx).await;
            }
            RoomsCmd::UnpinEvent {
                request,
                room,
                event,
            } => {
                pins::unpin(request, room, event, ctx).await;
            }
            RoomsCmd::GetNotificationSettings { request } => account_rules::get(request, ctx).await,
            RoomsCmd::SetDefaultNotifyMode {
                request,
                category,
                mode,
            } => {
                account_rules::set_default_mode(request, category, mode, ctx).await;
            }
            RoomsCmd::SetNotifyRule {
                request,
                rule,
                enabled,
            } => {
                account_rules::set_rule(request, rule, enabled, ctx).await;
            }
            RoomsCmd::AddKeyword { request, keyword } => {
                account_rules::add_keyword(request, keyword, ctx).await;
            }
            RoomsCmd::RemoveKeyword { request, keyword } => {
                account_rules::remove_keyword(request, keyword, ctx).await;
            }
            RoomsCmd::SetEmailNotifications {
                request,
                email,
                enabled,
            } => {
                account_rules::set_email(request, email, enabled, ctx).await;
            }
            RoomsCmd::ListNotifications {
                request,
                from,
                only_highlight,
            } => notif_list::list(request, from, only_highlight, ctx).await,
            RoomsCmd::GetAdvanced { request, room } => upgrade::advanced(request, room, ctx).await,
            RoomsCmd::GetSuccessor { request, room } => upgrade::successor(request, room, ctx),
            RoomsCmd::UpgradeRoom {
                request,
                room,
                version,
                invite_members,
            } => upgrade::upgrade(request, room, version, invite_members, ctx).await,
            RoomsCmd::GetBanned { request, room } => banned::list(request, room, ctx).await,
            RoomsCmd::GetRemoval { request, room } => removal::answer(request, room, ctx).await,
            RoomsCmd::SetRoomNick {
                request,
                room,
                name,
            } => members::set_room_nick(request, room, name, ctx).await,
            RoomsCmd::SetDirect {
                request,
                room,
                is_direct,
            } => members::set_direct(request, room, is_direct, ctx).await,
            RoomsCmd::ReportRoom {
                request,
                room,
                reason,
            } => moderation::report_room(request, room, reason, ctx).await,
            RoomsCmd::ReportUser {
                request,
                user,
                reason,
            } => moderation::report_user(request, user, reason, ctx).await,
            RoomsCmd::GetModeration { request, room } => {
                moderation::moderation(request, room, ctx).await;
            }
            RoomsCmd::GetRoomState { request, room } => {
                devtools::room_state(request, room, ctx).await;
            }
            RoomsCmd::SendCustomEvent {
                request,
                room,
                event_type,
                state_key,
                content,
            } => {
                devtools::send_custom_event(request, room, event_type, state_key, content, ctx)
                    .await;
            }
            RoomsCmd::GetAccountData { request, room } => {
                devtools::list_account_data(request, room, ctx).await;
            }
            RoomsCmd::GetAccountDataEntry {
                request,
                room,
                event_type,
            } => {
                devtools::get_account_data_entry(request, room, event_type, ctx).await;
            }
            RoomsCmd::SetAccountData {
                request,
                room,
                event_type,
                content,
            } => {
                devtools::set_account_data(request, room, event_type, content, ctx).await;
            }
            RoomsCmd::SetSpaceScope { scope } => spaces::set_scope(scope, &self.state),
            RoomsCmd::LoadMoreSpaceChildren { space } => {
                space_hierarchy::load_more(space, ctx).await;
            }
            RoomsCmd::AddSpaceChild {
                request,
                space,
                child,
                suggested,
            } => {
                space_manage::add_child(request, space, child, suggested, ctx).await;
            }
            RoomsCmd::RemoveSpaceChild {
                request,
                space,
                child,
            } => {
                space_manage::remove_child(request, space, child, ctx).await;
            }
            RoomsCmd::SpaceTargets { request, room } => {
                let scope = self.state.scope.borrow().clone();
                space_targets::targets(request, room, scope, &self.order, ctx).await;
            }
            RoomsCmd::MoveToSpace {
                request,
                room,
                to,
                from,
            } => space_targets::move_to(request, room, to, from, ctx).await,
            RoomsCmd::SpaceCandidates { request, space } => {
                space_targets::candidates(request, space, ctx).await;
            }
            RoomsCmd::CreateSpace {
                request,
                name,
                topic,
                access,
                alias,
                rooms,
            } => {
                space_manage::create_space(
                    request,
                    space_manage::NewSpace {
                        name,
                        topic,
                        access,
                        alias,
                        rooms,
                    },
                    ctx,
                )
                .await;
            }
            RoomsCmd::MoveSpace { request, space, to } => {
                space_manage::move_space(request, space, to, &self.order, &self.order_writes, ctx)
                    .await;
            }
            RoomsCmd::ExportChat {
                request,
                room,
                options,
                destination,
            } => self.exports.start(request, room, options, destination, ctx),
            RoomsCmd::CancelExport { request } => self.exports.cancel(request, ctx),
        }
    }

    async fn subscribe_list(&self, sub: ListSubscription, ctx: &CoreCtx) {
        self.ensure_watcher(ctx);
        match sub.key {
            ListKey::RoomList => room_list::subscribe(sub, &self.state, ctx),
            ListKey::Members(ref room) => {
                let room = room.clone();
                members::subscribe(sub, room, ctx);
            }
            ListKey::Spaces => space_list::subscribe(sub, ctx, Arc::clone(&self.order)),
            ListKey::UnreadThreads => thread_unread::subscribe(sub, &self.state, ctx),
            ListKey::SpaceChildren(ref space) => {
                let space = space.clone();
                space_hierarchy::subscribe(sub, space, ctx);
            }
            _ => tracing::warn!(key = ?sub.key, "list not served by the rooms area yet"),
        }
    }
}

/// Reports a failed command on the event channel.
fn report(request: crate::api::RequestId, err: &RoomsError, ctx: &CoreCtx) {
    ctx.error(Area::Rooms, Some(request), err.kind());
}

/// Reports a failed slash command: a 403 or 404 with the server's message carries that message.
fn report_command(request: crate::api::RequestId, err: &RoomsError, ctx: &CoreCtx) {
    ctx.error(Area::Rooms, Some(request), err.command_kind());
}

//! Timeline area (W3). The handler only dispatches; features live in sibling files.

mod actions;
mod attachment;
pub(crate) mod compose;
mod draft;
mod edit;
mod error;
mod image_packs;
mod item;
mod jump;
mod key;
mod location;
mod poll;
mod poll_end;
mod queue;
mod quote;
mod reactions;
mod receipts;
mod registry;
pub(crate) mod room_lists;
pub(crate) mod sanitize;
mod send;
mod stable_poll;
mod state;
pub(crate) mod taps;
mod thread;
pub(crate) mod thread_members;

use crate::api::{Event, EventId, ListSubscription, RoomId, TimelineCmd, TimelineEvt};
use crate::ctx::{AreaHandler, CoreCtx, Turn};
use crate::turns::Turns;

pub use error::TimelineError;

/// Handles [`TimelineCmd`].
#[derive(Debug, Default)]
pub struct TimelineHandler {
    registry: registry::Registry,
    /// The open poll-history walks, resumed by `GetPollHistory { from }`.
    poll_cursors: poll::PollCursors,
    /// The live location shares started by this account.
    live_shares: location::LiveShares,
    /// The draft commands of a room or a thread, one after another: a load gives what the saves sent
    /// before it stored.
    drafts: Turns<(RoomId, Option<EventId>)>,
}

impl AreaHandler for TimelineHandler {
    type Cmd = TimelineCmd;

    fn turn(&self, cmd: &TimelineCmd) -> Option<Turn> {
        match cmd {
            TimelineCmd::SaveDraft { room, thread, .. }
            | TimelineCmd::LoadDraft { room, thread, .. } => {
                Some(self.drafts.take((room.clone(), thread.clone())))
            }
            _ => None,
        }
    }

    async fn handle(&self, cmd: TimelineCmd, ctx: &CoreCtx) {
        match cmd {
            TimelineCmd::Ping { request } => {
                ctx.emit(Event::Timeline(TimelineEvt::Pong { request }))
            }
            TimelineCmd::Close { request, room } => {
                registry::close(&self.registry, ctx, request, &room)
            }
            TimelineCmd::Preload {
                room,
                aggressiveness,
            } => registry::preload(&self.registry, ctx, &room, aggressiveness).await,
            TimelineCmd::PaginateBackwards {
                request,
                room,
                num_events,
            } => registry::paginate(&self.registry, request, room, num_events, ctx).await,
            TimelineCmd::Focus {
                request,
                room,
                event,
            } => registry::focus(&self.registry, request, room, event, ctx).await,
            TimelineCmd::FindEventAt {
                request,
                room,
                timestamp_ms,
            } => jump::find_event_at(request, room, timestamp_ms, ctx).await,
            TimelineCmd::GetFullyRead { request, room } => {
                jump::fully_read(request, room, ctx).await
            }
            TimelineCmd::SendText {
                request,
                room,
                body,
                format,
                kind,
                emoticons,
                mentions_room,
            } => {
                let text = send::NewText {
                    request,
                    room,
                    body,
                    format,
                    kind,
                    emoticons,
                    mentions_room,
                };
                send::handle(&self.registry, text, ctx).await
            }
            TimelineCmd::RetrySend { request, room, key } => {
                queue::retry(&self.registry, request, room, key, ctx).await
            }
            TimelineCmd::CancelSend { request, room, key } => {
                queue::cancel(&self.registry, request, room, key, ctx).await
            }
            TimelineCmd::Reply {
                request,
                room,
                to,
                body,
                format,
                kind,
            } => {
                let args = edit::Reply {
                    request,
                    room,
                    to,
                    body,
                    format,
                    kind,
                };
                edit::reply(&self.registry, args, ctx).await
            }
            TimelineCmd::Edit {
                request,
                room,
                key,
                body,
                format,
            } => edit::edit(&self.registry, request, room, key, body, format, ctx).await,
            TimelineCmd::Redact {
                request,
                room,
                key,
                reason,
            } => edit::redact(&self.registry, request, room, key, reason, ctx).await,
            TimelineCmd::FetchEditHistory {
                request,
                room,
                event,
            } => edit::history(&self.registry, request, room, event, ctx).await,
            TimelineCmd::ToggleReaction {
                request,
                room,
                key,
                reaction,
            } => reactions::toggle(&self.registry, request, room, key, reaction, ctx).await,
            TimelineCmd::SendLocation {
                request,
                room,
                thread,
                latitude,
                longitude,
                description,
            } => {
                let new = location::NewLocation {
                    request,
                    room,
                    thread,
                    latitude,
                    longitude,
                    description,
                };
                location::send(&self.registry, new, ctx).await
            }
            TimelineCmd::StartLiveLocation {
                request,
                room,
                duration_ms,
                description,
            } => {
                location::start_live(
                    &self.live_shares,
                    request,
                    room,
                    duration_ms,
                    description,
                    ctx,
                )
                .await
            }
            TimelineCmd::StopLiveLocation { request, room } => {
                location::stop_live(&self.live_shares, request, room, ctx).await
            }
            TimelineCmd::SendBeacon {
                request,
                room,
                latitude,
                longitude,
                accuracy_m,
            } => {
                location::send_beacon(
                    &self.live_shares,
                    request,
                    room,
                    latitude,
                    longitude,
                    accuracy_m,
                    ctx,
                )
                .await
            }
            TimelineCmd::SendPoll {
                request,
                room,
                thread,
                question,
                answers,
                kind,
                max_selections,
            } => {
                let new = poll::NewPoll {
                    request,
                    room,
                    thread,
                    question,
                    answers,
                    kind,
                    max_selections,
                };
                poll::send(&self.registry, new, ctx).await
            }
            TimelineCmd::VotePoll {
                request,
                room,
                thread,
                poll: key,
                answers,
            } => poll::vote(&self.registry, request, room, thread, key, answers, ctx).await,
            TimelineCmd::EndPoll {
                request,
                room,
                thread,
                poll: key,
            } => poll::end(&self.registry, request, room, thread, key, ctx).await,
            TimelineCmd::EditPoll {
                request,
                room,
                thread,
                poll: key,
                question,
                answers,
                kind,
                max_selections,
            } => {
                let edit = poll::PollEdit {
                    request,
                    room,
                    thread,
                    poll: key,
                    question,
                    answers,
                    kind,
                    max_selections,
                };
                poll::edit(&self.registry, edit, ctx).await
            }
            TimelineCmd::GetPollHistory {
                request,
                room,
                days,
                from,
            } => poll::history(request, room, days, from, &self.poll_cursors, ctx).await,
            TimelineCmd::MarkRead {
                room,
                event,
                private,
            } => receipts::mark_read(&self.registry, room, event, private, ctx).await,
            TimelineCmd::SetTyping { room, typing } => {
                receipts::set_typing(&self.registry, room, typing, ctx).await
            }
            TimelineCmd::WatchTyping { room } => {
                receipts::watch_typing(&self.registry, room, ctx).await
            }
            TimelineCmd::StopWatchTyping => receipts::stop_watch_typing(ctx),
            TimelineCmd::SendAttachment {
                request,
                room,
                name,
                mime,
                bytes,
                caption,
                in_reply_to,
                thread,
            } => {
                let upload = attachment::Upload {
                    request,
                    room,
                    name,
                    mime,
                    bytes,
                    caption,
                    in_reply_to,
                    thread,
                    voice: None,
                };
                attachment::send(&self.registry, upload, ctx).await
            }
            TimelineCmd::SendVoice {
                request,
                room,
                ogg,
                duration_ms,
                waveform,
                in_reply_to,
            } => {
                let voice = attachment::VoiceMeta {
                    duration_ms,
                    waveform,
                };
                let upload = attachment::Upload::voice(request, room, ogg, voice, in_reply_to);
                attachment::send(&self.registry, upload, ctx).await
            }
            TimelineCmd::PaginateThread {
                request,
                room,
                root,
                num_events,
            } => {
                registry::paginate_thread(&self.registry, request, room, root, num_events, ctx)
                    .await
            }
            TimelineCmd::SendThreadText {
                request,
                room,
                root,
                body,
                format,
                kind,
                in_reply_to,
                emoticons,
            } => {
                let text = thread::ThreadText {
                    request,
                    room,
                    root,
                    body,
                    format,
                    kind,
                    in_reply_to,
                    emoticons,
                };
                thread::send(&self.registry, text, ctx).await
            }
            TimelineCmd::ListThreads {
                request,
                room,
                from,
                filter,
            } => room_lists::threads(request, room, from, filter, ctx).await,
            TimelineCmd::MarkThreadRead {
                room,
                root,
                event,
                private,
            } => receipts::mark_thread_read(room, root, event, private, ctx).await,
            TimelineCmd::ListFiles {
                request,
                room,
                from,
            } => room_lists::files(request, room, from, ctx).await,
            TimelineCmd::GetEventSource {
                request,
                room,
                thread,
                event,
            } => actions::event_source(&self.registry, request, room, thread, event, ctx).await,
            TimelineCmd::Forward {
                request,
                room,
                thread,
                event,
                to,
            } => actions::forward(&self.registry, request, room, thread, event, to, ctx).await,
            TimelineCmd::Report {
                request,
                room,
                event,
                reason,
            } => actions::report(request, room, event, reason, ctx).await,
            TimelineCmd::SaveDraft {
                room,
                thread,
                draft,
            } => draft::save(room, thread, draft, ctx).await,
            TimelineCmd::LoadDraft {
                request,
                room,
                thread,
            } => draft::load(request, room, thread, ctx).await,
            TimelineCmd::GetImagePacks { request, room } => {
                image_packs::get(request, room, ctx).await
            }
            TimelineCmd::FetchQuote {
                request,
                room,
                event,
                into_encrypted,
            } => quote::fetch(request, room, event, into_encrypted, ctx).await,
        }
    }

    fn start(&self, ctx: &CoreCtx) {
        queue::start(ctx);
        attachment::start(ctx);
    }

    async fn subscribe_list(&self, sub: ListSubscription, ctx: &CoreCtx) {
        registry::subscribe(&self.registry, sub, ctx).await;
    }
}

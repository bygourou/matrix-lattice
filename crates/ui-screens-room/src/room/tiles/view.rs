use iced::widget::column;

use super::request::{Card, Ended};
use super::*;

/// The msgtype of an in-room verification request.
const VERIFICATION_REQUEST: &str = "m.key.verification.request";

/// An in-room verification request: its text, then what its state offers (see `request::Card`):
/// Accept while it is pending, its final state once it is not.
fn verification_request<'a>(
    event: &EventItem,
    card: Card,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let from = event
        .sender_name
        .clone()
        .unwrap_or_else(|| event.sender.as_str().to_owned());
    let mut tile = column![
        text(t!("w6-app-verify-request", from = from.as_str()))
            .size(tokens.font.size_body_md)
            .color(tokens.colors.text_primary)
    ]
    .spacing(tokens.space.x1);
    match card {
        Card::Accept(flow) => {
            tile = tile.push(button::primary(
                &t!("w6-room-accept"),
                Some(Message::AcceptVerification(flow)),
            ));
        }
        Card::Ended(ended) => {
            let line = match ended {
                Ended::Verified => t!("rel-fix-verify-done"),
                Ended::Cancelled => t!("rel-fix-verify-cancelled"),
                Ended::Closed => t!("rel-fix-verify-closed"),
            };
            tile = tile.push(
                text(line)
                    .size(tokens.font.size_body_sm)
                    .color(tokens.colors.text_secondary),
            );
        }
        Card::Nothing => {}
    }
    tile.into()
}

impl State {
    /// Renders the tile of `item` in `room`, with the W0.7 tile overlays. Returns an empty
    /// element for a row hidden in a collapsed group.
    pub fn view<'a>(
        &'a self,
        item: &'a TimelineItem,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
    ) -> Element<'a, room::Message> {
        if self.is_hidden(item) {
            return Column::new().into();
        }
        let tokens = theme::active();
        match &item.kind {
            TimelineItemKind::Virtual(separator) => {
                // The thread view offers the jumps too: a choice moves the room's timeline.
                virtual_row(separator, self.day_menu, true, &tokens)
            }
            TimelineItemKind::Event(event) => match self.groups.group_of(&item.id) {
                None => self.own_row(item, event, room, ext, ctx, &tokens),
                Some(run) if run.first == item.id => {
                    let open = self.expanded.contains(&item.id);
                    let header = summary::header(
                        run,
                        open,
                        &self.member_names,
                        &self.member_avatars,
                        &tokens,
                    );
                    if open {
                        column![header, self.own_row(item, event, room, ext, ctx, &tokens)].into()
                    } else {
                        // Only the overlays of the first row are drawn under the header. The
                        // rows hidden by the collapsed group get no tile, so their overlays
                        // are not drawn either.
                        column![header, overlays_only(event, room, ext, ctx)].into()
                    }
                }
                Some(_) => self.own_row(item, event, room, ext, ctx, &tokens),
            },
        }
    }

    /// One event drawn on its own, followed by the tile overlays of its target.
    pub(super) fn own_row<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        room: &'a RoomId,
        ext: &'a Extensions,
        ctx: &ExtCtx<'a>,
        tokens: &Tokens,
    ) -> Element<'a, room::Message> {
        let call = match &event.content {
            TimelineContent::Call { notice, .. } => Some((
                self.calls
                    .line(item, event, *notice, self.member_names.len()),
                None,
            )),
            _ => None,
        };
        let main = match call.or_else(|| notice_text(event, &self.member_names)) {
            Some((line, detail)) if is_state(event) => state::view(line, detail, tokens),
            Some((line, detail)) if !is_redacted(event) => notice::view(line, detail, tokens),
            // A message row: a message, or a redacted event whose line is its body. The line
            // then lines up with the bodies of the messages in every layout.
            notice => {
                let place = message::Place {
                    continuation: self.continuations.contains(&item.id),
                    hovered: self.hovered.as_ref() == Some(&item.id),
                    thread_link: !self.thread_view,
                    waiting: self.waiting.contains(&event.key),
                };
                let mut body: Element<'a, Message> = match notice {
                    Some((line, _)) => text(line)
                        .size(tokens.font.size_body_sm)
                        .color(tokens.colors.text_secondary)
                        .into(),
                    None => self.body(item, event, tokens),
                };
                // The link previews go inside the body: message::view keeps its arguments. Their
                // pictures are not drawn while the media are blurred.
                if let Some(cards) = self.previews.view(&item.id, tokens, self.blur) {
                    body = column![body, cards].into();
                }
                // The quoted messages go after the link cards: the text of a quote is not blurred.
                if let Some(quotes) = self.quotes.view(&item.id, self.room.as_ref(), tokens) {
                    body = column![body, quotes].into();
                }
                let body = body.map(wrap);
                let upload = self.upload(&event.key);
                let main = message::view(
                    event,
                    place,
                    body,
                    upload,
                    &self.prefs,
                    &|mxc| self.emoji.custom(mxc),
                    &self.member_avatars,
                    tokens,
                );
                // The whole row, its top padding included, reports the pointer.
                mouse_area(main)
                    .on_enter(wrap(Message::Hover(item.id.clone())))
                    .on_exit(wrap(Message::Unhover(item.id.clone())))
                    .into()
            }
        };
        let main = if event.redaction_pending {
            dimmed(main, tokens)
        } else {
            main
        };
        with_overlays(main, event, room, ext, ctx, is_redacted(event))
    }

    /// The body of a message tile: its rich text, its picture or its file. Without a picture
    /// yet, the label of the media.
    pub(super) fn body<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        if let TimelineContent::Poll(poll) = &event.content {
            let pending = self.votes.get(&event.key);
            return poll::view(poll, &event.key, pending, tokens).map(Message::Poll);
        }
        let TimelineContent::Message(message) = &event.content else {
            return self.picture_or_label(item, event, tokens);
        };
        // A local echo has no file on the server yet: nothing to download.
        let downloadable = matches!(event.key, EventKey::Remote(_));
        match &message.kind {
            MessageKind::Text | MessageKind::Notice | MessageKind::Emote => rich::body(
                &self.rich,
                item,
                event,
                &|mxc| self.emoji.image(mxc),
                Look {
                    big_emoji: self.prefs.big_emoji,
                    line_numbers: self.prefs.show_code_line_numbers,
                    syntax_detection: self.prefs.syntax_highlight_detection,
                    collapse_code: true,
                    expand_code: self.prefs.expand_code_by_default,
                    pill_avatar: self.prefs.show_pill_avatar,
                },
                tokens,
            ),
            MessageKind::Image(_) => self.picture_or_label(item, event, tokens),
            MessageKind::LiveLocation(info) => {
                let now = now_ms();
                let status = live_status(info, self.prefs.twelve_hour_timestamps, now);
                let live = live_at(info, now);
                // Only the sharer can stop the share, and only while it runs.
                let on_stop = (live && event.is_own).then_some(Message::StopLiveLocation);
                let name = event
                    .sender_name
                    .clone()
                    .unwrap_or_else(|| event.sender.as_str().to_owned());
                let name = streamer::name(&name);
                let header = t!("w10-live-header", name = name.as_ref());
                let latest = info.latest_geo_uri.as_deref();
                location::live_view(
                    header,
                    status,
                    live,
                    on_stop,
                    latest,
                    latest.and_then(|geo_uri| self.maps.picture(geo_uri)),
                    tokens,
                )
            }
            // A video without a poster is drawn as a placeholder frame, and a click plays it.
            MessageKind::Video(info) => match self.media.view(&item.id) {
                Some(poster) if self.is_blurred(item, event) => blurred_frame(
                    poster.frame_size(),
                    &item.id,
                    tokens,
                    info.blurhash.as_deref(),
                ),
                Some(poster) => {
                    let on_play = downloadable.then(|| Message::OpenVideo(event.key.clone()));
                    video_tile_with_frame(
                        poster,
                        self.media.frame(&item.id),
                        info.duration_ms.map(Duration::from_millis),
                        on_play,
                    )
                }
                None => {
                    let on_play = downloadable.then(|| Message::OpenVideo(event.key.clone()));
                    video_placeholder(
                        info.width.zip(info.height),
                        info.duration_ms.map(Duration::from_millis),
                        on_play,
                        tokens,
                    )
                }
            },
            MessageKind::File(info) => {
                file_row(info, &message.body, downloadable.then_some(&event.key))
            }
            MessageKind::Audio(info) => {
                let key = event.key.clone();
                let on_toggle =
                    downloadable.then(|| Message::Voice(event.key.clone(), VoiceAction::Toggle));
                let download = downloadable.then(|| Message::Download(event.key.clone()));
                let speed = self.playback_speed.map(|speed| {
                    (
                        speed,
                        Message::Voice(event.key.clone(), VoiceAction::CycleSpeed),
                    )
                });
                let name = info
                    .filename
                    .clone()
                    .unwrap_or_else(|| message.body.clone());
                audio_tile(
                    &name,
                    info.size,
                    self.voice_progress(&event.key),
                    speed,
                    on_toggle,
                    move |fraction| Message::Voice(key.clone(), VoiceAction::Seek(fraction)),
                    download,
                )
            }
            MessageKind::Voice(info) => {
                let key = event.key.clone();
                let on_toggle =
                    downloadable.then(|| Message::Voice(event.key.clone(), VoiceAction::Toggle));
                let download = downloadable.then(|| Message::Download(event.key.clone()));
                let speed = self.playback_speed.map(|speed| {
                    (
                        speed,
                        Message::Voice(event.key.clone(), VoiceAction::CycleSpeed),
                    )
                });
                voice_tile(
                    &info.waveform,
                    info.duration_ms,
                    self.voice_progress(&event.key),
                    speed,
                    on_toggle,
                    move |fraction| Message::Voice(key.clone(), VoiceAction::Seek(fraction)),
                    download,
                )
            }
            MessageKind::Location {
                geo_uri,
                description,
            } => location::view(
                message::body(event),
                geo_uri,
                description.as_deref(),
                self.maps.picture(geo_uri),
                tokens,
            ),
            MessageKind::Other { msgtype } if msgtype == VERIFICATION_REQUEST => {
                verification_request(event, self.requests.card(event), tokens)
            }
            MessageKind::Other { .. } => plain_body(event, tokens),
        }
    }

    /// The picture of a row, or its text when it has none (yet).
    /// The picture of the image event `key` among `items`, as the lightbox opens it: the full
    /// file, and the frame the timeline shows as its preview.
    pub fn picture_of(&self, items: &[TimelineItem], key: &EventKey) -> Option<Picture> {
        items.iter().find_map(|item| match &item.kind {
            TimelineItemKind::Event(event) if &event.key == key => {
                let mut picture = lightbox_of(event)?;
                picture.preview = self
                    .media
                    .view(&item.id)
                    .and_then(image::ImageView::preview);
                picture.forward = self.forward_of(event);
                Some(picture)
            }
            _ => None,
        })
    }

    /// The message a forward of `event` sends: its room, its event and, in a thread, the thread
    /// root. `None` for a local echo, which the server does not know yet, and before the room of
    /// the timeline is known.
    pub(super) fn forward_of(&self, event: &EventItem) -> Option<MessageRef> {
        let EventKey::Remote(id) = &event.key else {
            return None;
        };
        Some(MessageRef {
            room: self.room.clone()?,
            event: id.clone(),
            thread: self.thread.clone(),
        })
    }

    pub(super) fn picture_or_label<'a>(
        &'a self,
        item: &'a TimelineItem,
        event: &'a EventItem,
        tokens: &Tokens,
    ) -> Element<'a, Message> {
        match self.media.view(&item.id) {
            Some(view) if self.is_blurred(item, event) => {
                blurred_frame(view.frame_size(), &item.id, tokens, blurhash_of(event))
            }
            // A local echo has no full file on the server yet: nothing to open.
            Some(view) => {
                let on_press = matches!(event.key, EventKey::Remote(_))
                    .then(|| Message::OpenImage(event.key.clone()));
                let picture = view.view(on_press);
                if self.media.shows_gif_badge(&item.id, self.hovered.as_ref()) {
                    gif_badge(picture, view.frame_size(), tokens)
                } else {
                    picture
                }
            }
            None => plain_body(event, tokens),
        }
    }
}

/// The "GIF" badge over the still frame of an animated image: a small label at the top-left,
/// hidden while the animation plays, as Element draws it.
fn gif_badge<'a>(
    picture: Element<'a, Message>,
    size: (f32, f32),
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colours = &tokens.colors;
    let mut background = colours.bg_action_primary_rest;
    background.a = 0.7;
    let ink = colours.text_on_solid_primary;
    let radius = tokens.radius.sm;
    let badge = container(
        text(t!("w10-gif"))
            .size(tokens.font.size_body_xs)
            .color(ink),
    )
    .padding([tokens.space.x0_5, tokens.space.x1])
    .style(move |_: &iced::Theme| container::Style {
        background: Some(Background::Color(background)),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let layer = container(badge)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Left)
        .align_y(iced::alignment::Vertical::Top)
        .padding(tokens.space.x1);
    container(stack([picture, layer.into()]))
        .width(Length::Fixed(size.0))
        .height(Length::Fixed(size.1))
        .into()
}

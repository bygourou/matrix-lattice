//! Chat export, rendering: the events of a range as lines, and the three documents built from
//! them. Pure functions over the raw event JSON the SDK holds (decrypted when the keys are known),
//! so they are tested without a server.
//!
//! Texts are in English: core has no translations. Edits show their latest content, marked
//! "(edited)"; the edit events themselves are not lines. Reactions are counted per key and shown
//! under their target.

use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::api::MxcUri;
use crate::api::media::MediaRef;

/// What a line is; the text output shows each kind differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Someone said something: `sender: text`.
    Message,
    /// An emote: `* sender text`.
    Emote,
    /// A room or membership change: `sender text`, where the text is the change.
    State,
}

/// A file a line refers to. It is downloaded only when attachments are included.
#[derive(Debug)]
pub(super) struct Media {
    /// Where the file is.
    pub source: MediaRef,
    /// The file name, used for the entry in the zip.
    pub name: String,
    /// The size the event declares, when it does.
    pub size: Option<u64>,
    /// Whether it is an image, shown inline in HTML.
    pub image: bool,
}

/// One exported line.
#[derive(Debug)]
pub(super) struct Line {
    /// Server time in milliseconds since the epoch.
    pub ts_ms: Option<u64>,
    /// What the line is.
    pub kind: Kind,
    /// The sender's display name, or user ID when unknown. For `State`, who made the change.
    pub sender: String,
    /// The text, without markup.
    pub text: String,
    /// The text as HTML: escaped, or the sanitised formatted body.
    pub html: String,
    /// `In reply to ...`, for a reply.
    pub reply: Option<String>,
    /// `👍 2, ❤ 1`, for a message with reactions.
    pub reactions: Option<String>,
    /// The file the line refers to.
    pub media: Option<Media>,
    /// Where the file is stored in the zip (`attachments/1-cat.png`), once it is.
    pub attachment: Option<String>,
}

/// What the header of each document says.
#[derive(Debug)]
pub(super) struct Meta {
    /// The room's name, or its ID when it has none.
    pub room_name: String,
    /// The room's ID.
    pub room_id: String,
    /// When the export was made, in UTC.
    pub export_date: String,
    /// The user who exported.
    pub exported_by: String,
    /// The part of the room exported, in words.
    pub range: String,
}

impl Line {
    /// A line with no reply, reaction or file. `html` defaults to the escaped text.
    fn new(
        ts_ms: Option<u64>,
        kind: Kind,
        sender: String,
        text: String,
        html: Option<String>,
    ) -> Self {
        let html = html.unwrap_or_else(|| text_html(&text));
        Self {
            ts_ms,
            kind,
            sender,
            text,
            html,
            reply: None,
            reactions: None,
            media: None,
            attachment: None,
        }
    }
}

/// Whether an event is one message of the count `LastMessages` takes: a message, a sticker, a poll
/// or an undecryptable message. Edits are not counted: they change a message. An undecryptable
/// event is not counted when it is a reaction, an edit or state: its relation is in the clear
/// (`m.relates_to`), or it has a state key, which is never encrypted.
pub(super) fn counts_as_message(event: &Value) -> bool {
    let content = content_of(event);
    match str_field(event, "type") {
        Some("m.room.message") => !is_replacement(content),
        Some("m.room.encrypted") => {
            let relation_kind = str_field(relation(content), "rel_type");
            let is_state = event.get("state_key").is_some();
            !is_state && !matches!(relation_kind, Some("m.annotation" | "m.replace"))
        }
        Some("m.sticker" | "m.poll.start") => true,
        _ => false,
    }
}

/// The lines of `events` (oldest first), with names from `names` (user ID to display name).
pub(super) fn lines(events: &[Value], names: &HashMap<String, String>) -> Vec<Line> {
    let index = Index::new(events, names);
    events
        .iter()
        .filter_map(|event| index.line(event))
        .collect()
}

/// The plain-text document: a header, then one line per event, replies and reactions indented.
pub(super) fn text(meta: &Meta, lines: &[Line]) -> String {
    let mut out = format!(
        "Chat export: {}\nRoom: {}\nExported: {} by {}\nRange: {}\n\n",
        meta.room_name, meta.room_id, meta.export_date, meta.exported_by, meta.range
    );
    for line in lines {
        let when = stamp(line.ts_ms);
        let mut text = line.text.clone();
        if let Some(path) = &line.attachment {
            text.push_str(&format!(" [{path}]"));
        }
        let row = match line.kind {
            Kind::Message => format!("[{when}] {}: {text}", line.sender),
            Kind::Emote => format!("[{when}] * {} {text}", line.sender),
            Kind::State => format!("[{when}] {} {text}", line.sender),
        };
        out.push_str(&row);
        out.push('\n');
        if let Some(reply) = &line.reply {
            out.push_str(&format!("    {reply}\n"));
        }
        if let Some(reactions) = &line.reactions {
            out.push_str(&format!("    Reactions: {reactions}\n"));
        }
    }
    out
}

/// The HTML document: one self-contained page with inline CSS. Images are inline when stored.
pub(super) fn html(meta: &Meta, lines: &[Line]) -> String {
    let title = escape(&meta.room_name);
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n\
         <h1>{title}</h1>\n<p class=\"meta\">{room} &middot; exported {date} by {by} &middot; {range}</p>\n<main>\n",
        room = escape(&meta.room_id),
        date = escape(&meta.export_date),
        by = escape(&meta.exported_by),
        range = escape(&meta.range),
    );
    for line in lines {
        let class = match line.kind {
            Kind::Message => "msg",
            Kind::Emote => "emote",
            Kind::State => "state",
        };
        let sender = match line.kind {
            Kind::Emote => format!("* {}", escape(&line.sender)),
            _ => escape(&line.sender),
        };
        let mut body = line.html.clone();
        if let (Some(media), Some(path)) = (&line.media, &line.attachment) {
            let (path, name) = (escape(path), escape(&media.name));
            if media.image {
                body.push_str(&format!(
                    "<br><img class=\"attachment\" src=\"{path}\" alt=\"{name}\">"
                ));
            } else {
                body.push_str(&format!(" <a href=\"{path}\">{name}</a>"));
            }
        }
        out.push_str(&format!(
            "<div class=\"ev {class}\"><span class=\"time\">{}</span> \
             <span class=\"sender\">{sender}</span> <span class=\"body\">{body}</span>",
            escape(&stamp(line.ts_ms)),
        ));
        if let Some(reply) = &line.reply {
            out.push_str(&format!("<div class=\"reply\">{}</div>", escape(reply)));
        }
        if let Some(reactions) = &line.reactions {
            out.push_str(&format!(
                "<div class=\"reactions\">Reactions: {}</div>",
                escape(reactions)
            ));
        }
        out.push_str("</div>\n");
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

/// The JSON document: the header fields and the raw events of the range, oldest first.
pub(super) fn json(meta: &Meta, events: &[Value]) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&json!({
        "room_name": meta.room_name,
        "room_id": meta.room_id,
        "export_date": meta.export_date,
        "exported_by": meta.exported_by,
        "messages": events,
    }))
}

/// The export date: now, `YYYY-MM-DD HH:MM UTC`.
pub(super) fn export_date() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok());
    format!("{} UTC", stamp(now))
}

/// `YYYY-MM-DD HH:MM` in UTC, or a placeholder for an event without a time.
pub(super) fn stamp(ts_ms: Option<u64>) -> String {
    let Some(ms) = ts_ms.and_then(|ms| i64::try_from(ms).ok()) else {
        return "unknown time".to_owned();
    };
    let (year, month, day, hour, minute) = utc_parts(ms);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// Year, month, day, hour and minute in UTC of `ms` milliseconds since the epoch (proleptic
/// Gregorian calendar, the day-count algorithm of H. Hinnant's `civil_from_days`).
pub(crate) fn utc_parts(ms: i64) -> (i64, i64, i64, i64, i64) {
    let days = ms.div_euclid(86_400_000);
    let minute_of_day = ms.rem_euclid(86_400_000) / 60_000;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day, minute_of_day / 60, minute_of_day % 60)
}

/// What the lines need from the whole range: edits, reactions and who sent each event.
struct Index<'a> {
    /// Display names by user ID.
    names: &'a HashMap<String, String>,
    /// The latest `m.new_content` of each edited event, by the event's ID.
    edits: HashMap<String, Value>,
    /// Reaction counts by key, per reacted event.
    reactions: HashMap<String, BTreeMap<String, u64>>,
    /// The sender of each event, by event ID.
    senders: HashMap<String, String>,
}

impl<'a> Index<'a> {
    /// Reads the edits, reactions and senders of `events` (oldest first).
    fn new(events: &[Value], names: &'a HashMap<String, String>) -> Self {
        let mut index = Index {
            names,
            edits: HashMap::new(),
            reactions: HashMap::new(),
            senders: HashMap::new(),
        };
        for event in events {
            if let (Some(id), Some(sender)) =
                (str_field(event, "event_id"), str_field(event, "sender"))
            {
                index.senders.insert(id.to_owned(), sender.to_owned());
            }
            let content = content_of(event);
            match str_field(event, "type") {
                Some("m.room.message") if is_replacement(content) => {
                    let target = str_field(relation(content), "event_id");
                    if let (Some(target), Some(new)) = (target, content.get("m.new_content")) {
                        index.edits.insert(target.to_owned(), new.clone());
                    }
                }
                Some("m.reaction") if !is_redacted(event) => {
                    let rel = relation(content);
                    if let (Some(target), Some(key), Some("m.annotation")) = (
                        str_field(rel, "event_id"),
                        str_field(rel, "key"),
                        str_field(rel, "rel_type"),
                    ) {
                        let count = index
                            .reactions
                            .entry(target.to_owned())
                            .or_default()
                            .entry(key.to_owned())
                            .or_insert(0);
                        *count += 1;
                    }
                }
                _ => {}
            }
        }
        index
    }

    /// The line of `event`, or `None` for an event that is not shown (edits, reactions, hidden
    /// state, unknown event types).
    fn line(&self, event: &Value) -> Option<Line> {
        let ty = str_field(event, "type")?;
        let content = content_of(event);
        let ts = event.get("origin_server_ts").and_then(Value::as_u64);
        let sender = str_field(event, "sender")?;
        let is_state = event.get("state_key").is_some();
        if is_state && is_redacted(event) {
            return None;
        }
        match ty {
            "m.room.message" | "m.sticker" | "m.poll.start" | "m.room.encrypted" => {
                self.message(event, ty, content, ts, sender)
            }
            "m.room.member" if is_state => self.member(event, content, ts, sender),
            _ if is_state => Some(self.state(ty, content, ts, sender)),
            _ => None,
        }
    }

    /// A message, sticker, poll or undecryptable event, with its reply and reactions.
    fn message(
        &self,
        event: &Value,
        ty: &str,
        content: &Value,
        ts: Option<u64>,
        sender: &str,
    ) -> Option<Line> {
        if ty == "m.room.message" && is_replacement(content) {
            return None;
        }
        let id = str_field(event, "event_id");
        let name = self.name(sender);
        let reply_to = relation(content)
            .get("m.in_reply_to")
            .and_then(|reply| str_field(reply, "event_id"));
        let is_reply = reply_to.is_some();
        let mut line = if is_redacted(event) {
            Line::new(ts, Kind::Message, name, "Message deleted".to_owned(), None)
        } else if ty == "m.room.encrypted" {
            Line::new(
                ts,
                Kind::Message,
                name,
                "Unable to decrypt message".to_owned(),
                None,
            )
        } else {
            let edited = id.and_then(|id| self.edits.get(id));
            let mut line = content_line(ty, edited.unwrap_or(content), is_reply, ts, name)?;
            if edited.is_some() {
                line.text.push_str(" (edited)");
                line.html.push_str(" <em>(edited)</em>");
            }
            line
        };
        if let Some(target) = reply_to {
            let who = match self.senders.get(target) {
                Some(sender) => self.name(sender),
                None => "an earlier message".to_owned(),
            };
            line.reply = Some(format!("In reply to {who}"));
        }
        if let Some(counts) = id.and_then(|id| self.reactions.get(id)) {
            line.reactions = Some(format_reactions(counts));
        }
        Some(line)
    }

    /// A membership change. The subject is the one who acted: the user themselves for a join,
    /// the actor for an invite, kick or ban.
    fn member(&self, event: &Value, content: &Value, ts: Option<u64>, actor: &str) -> Option<Line> {
        let target = str_field(event, "state_key")?;
        let prev = event
            .get("unsigned")
            .and_then(|unsigned| unsigned.get("prev_content"))
            .unwrap_or(&Value::Null);
        let before = str_field(prev, "membership");
        let target_name = self.name(target);
        let reason = str_field(content, "reason")
            .filter(|reason| !reason.is_empty())
            .map(|reason| format!(" (reason: {reason})"))
            .unwrap_or_default();
        let (subject, phrase) = match str_field(content, "membership")? {
            "join" if before == Some("join") => {
                let (name, prev_name) = (
                    str_field(content, "displayname"),
                    str_field(prev, "displayname"),
                );
                let (avatar, prev_avatar) = (
                    str_field(content, "avatar_url"),
                    str_field(prev, "avatar_url"),
                );
                if name != prev_name {
                    let phrase = match name.filter(|name| !name.is_empty()) {
                        Some(name) => format!("changed their display name to {name}"),
                        None => "removed their display name".to_owned(),
                    };
                    (target, phrase)
                } else if avatar != prev_avatar {
                    (target, "changed their profile picture".to_owned())
                } else {
                    return None;
                }
            }
            "join" => (target, "joined the room".to_owned()),
            "invite" => (actor, format!("invited {target_name}")),
            "leave" if actor == target => {
                let phrase = if before == Some("invite") {
                    "rejected the invitation"
                } else {
                    "left the room"
                };
                (target, phrase.to_owned())
            }
            "leave" => {
                let phrase = match before {
                    Some("invite") => format!("withdrew the invitation for {target_name}"),
                    Some("ban") => format!("unbanned {target_name}"),
                    _ => format!("kicked {target_name}"),
                };
                (actor, phrase)
            }
            "ban" => (actor, format!("banned {target_name}")),
            "knock" => (target, "requested to join the room".to_owned()),
            _ => (target, "changed their membership".to_owned()),
        };
        let name = self.name(subject);
        Some(Line::new(
            ts,
            Kind::State,
            name,
            format!("{phrase}{reason}"),
            None,
        ))
    }

    /// Any other state event: the room's name, topic, avatar and a few others by their meaning,
    /// the rest as `changed <event type>`.
    fn state(&self, ty: &str, content: &Value, ts: Option<u64>, sender: &str) -> Line {
        let phrase = match ty {
            "m.room.name" => match str_field(content, "name").filter(|name| !name.is_empty()) {
                Some(name) => format!("changed the room name to {name}"),
                None => "removed the room name".to_owned(),
            },
            "m.room.topic" => match str_field(content, "topic").filter(|topic| !topic.is_empty()) {
                Some(topic) => format!("changed the topic to {topic}"),
                None => "removed the topic".to_owned(),
            },
            "m.room.avatar" => match str_field(content, "url").filter(|url| !url.is_empty()) {
                Some(_) => "changed the room avatar".to_owned(),
                None => "removed the room avatar".to_owned(),
            },
            "m.room.encryption" => "turned on end-to-end encryption".to_owned(),
            "m.room.create" => "created the room".to_owned(),
            "m.room.power_levels" => "changed the power levels".to_owned(),
            "m.room.pinned_events" => "changed the pinned messages".to_owned(),
            other => format!("changed {other}"),
        };
        Line::new(ts, Kind::State, self.name(sender), phrase, None)
    }

    /// The display name of `user`, or the user ID when it has none.
    fn name(&self, user: &str) -> String {
        self.names
            .get(user)
            .cloned()
            .unwrap_or_else(|| user.to_owned())
    }
}

/// The line of a message-like event's content (`content` may be the edit's new content).
/// `None` when the content has no text the export can show.
fn content_line(
    ty: &str,
    content: &Value,
    is_reply: bool,
    ts: Option<u64>,
    name: String,
) -> Option<Line> {
    let body = str_field(content, "body").unwrap_or_default();
    if ty == "m.poll.start" {
        let text = poll_text(content).unwrap_or_else(|| body.to_owned());
        return Some(Line::new(ts, Kind::Message, name, text, None));
    }
    if ty == "m.sticker" {
        let mut line = Line::new(ts, Kind::Message, name, file_label(content), None);
        line.media = media_of(content, true);
        return Some(line);
    }
    let body = if is_reply {
        without_reply_fallback(body)
    } else {
        body
    };
    let msgtype = str_field(content, "msgtype").unwrap_or_default();
    match msgtype {
        "m.emote" => {
            let html = html_of(content, is_reply);
            Some(Line::new(ts, Kind::Emote, name, body.to_owned(), html))
        }
        "m.text" | "m.notice" => {
            let html = html_of(content, is_reply);
            Some(Line::new(ts, Kind::Message, name, body.to_owned(), html))
        }
        "m.image" | "m.video" | "m.audio" | "m.file" => {
            let mut line = Line::new(ts, Kind::Message, name, file_label(content), None);
            line.media = media_of(content, msgtype == "m.image");
            Some(line)
        }
        "m.location" => {
            let geo = str_field(content, "geo_uri").unwrap_or_default();
            let text = if body.is_empty() {
                format!("Location: {geo}")
            } else {
                format!("Location: {body} ({geo})")
            };
            Some(Line::new(ts, Kind::Message, name, text, None))
        }
        _ => {
            let text = if body.is_empty() {
                format!("Unsupported message type: {msgtype}")
            } else {
                body.to_owned()
            };
            Some(Line::new(ts, Kind::Message, name, text, None))
        }
    }
}

/// The content's file label: the name, with the file name in brackets when it differs.
fn file_label(content: &Value) -> String {
    let body = str_field(content, "body").unwrap_or_default();
    match str_field(content, "filename").filter(|file| !file.is_empty() && *file != body) {
        Some(filename) if !body.is_empty() => format!("{body} ({filename})"),
        Some(filename) => filename.to_owned(),
        None => body.to_owned(),
    }
}

/// The file a media content points at: a plain `url`, or the `file` of encrypted media.
fn media_of(content: &Value, image: bool) -> Option<Media> {
    let size = content
        .get("info")
        .and_then(|info| info.get("size"))
        .and_then(Value::as_u64);
    let name = str_field(content, "filename")
        .filter(|name| !name.is_empty())
        .or_else(|| str_field(content, "body"))
        .unwrap_or("file")
        .to_owned();
    let source = match content.get("file") {
        Some(file) if file.is_object() => MediaRef {
            uri: MxcUri::from(str_field(file, "url")?),
            source_json: file.to_string(),
        },
        _ => MediaRef::plain(MxcUri::from(str_field(content, "url")?)),
    };
    Some(Media {
        source,
        name,
        size,
        image,
    })
}

/// The HTML of a formatted body, sanitised; `None` for plain text (the escaped text is used).
fn html_of(content: &Value, is_reply: bool) -> Option<String> {
    if str_field(content, "format") != Some("org.matrix.custom.html") {
        return None;
    }
    let formatted = str_field(content, "formatted_body")?;
    let formatted = if is_reply {
        without_html_reply(formatted)
    } else {
        formatted.to_owned()
    };
    Some(sanitize_export(&formatted))
}

/// The export's HTML sanitiser: the shared policy without `img`. An exported page is opened later,
/// possibly offline, and must not load remote images from message bodies. The only images in the
/// export are the attachments it writes itself, and they are added outside the body.
fn sanitize_export(html: &str) -> String {
    let mut builder = ammonia::Builder::default();
    builder.rm_tags(["img"]);
    builder.clean(html).to_string()
}

/// The text of a poll: its question and answers.
fn poll_text(content: &Value) -> Option<String> {
    let poll = content.get("m.poll")?;
    let question = poll
        .get("question")
        .and_then(|question| question.get("m.text"))
        .and_then(text_block)?;
    let answers: Vec<String> = poll
        .get("answers")?
        .as_array()?
        .iter()
        .filter_map(|answer| answer.get("m.text").and_then(text_block))
        .collect();
    Some(format!("Poll: {question} [{}]", answers.join("; ")))
}

/// The text of an `m.text` block: a string, a list of representations, or one representation.
fn text_block(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => Some(text.as_str()),
        Value::Array(items) => items.iter().find_map(|item| str_field(item, "body")),
        Value::Object(_) => str_field(value, "body"),
        _ => None,
    }?;
    Some(text.to_owned())
}

/// `👍 2, ❤ 1`: each reaction key with its count, in key order.
fn format_reactions(counts: &BTreeMap<String, u64>) -> String {
    counts
        .iter()
        .map(|(key, count)| format!("{key} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A plain body without the fallback quote that older clients put before a reply: the quoted
/// lines and the blank line after them.
fn without_reply_fallback(body: &str) -> &str {
    let quoted = body
        .starts_with("> ")
        .then(|| body.split_once("\n\n"))
        .flatten();
    quoted.map_or(body, |(_, rest)| rest)
}

/// A formatted body without the `<mx-reply>` quote of a reply.
fn without_html_reply(html: &str) -> String {
    let mut out = html.to_owned();
    while let (Some(start), Some(end)) = (out.find("<mx-reply>"), out.find("</mx-reply>")) {
        if end < start {
            break;
        }
        out.replace_range(start..end + "</mx-reply>".len(), "");
    }
    out
}

/// The content of an event, or `null` when it has none.
fn content_of(event: &Value) -> &Value {
    event.get("content").unwrap_or(&Value::Null)
}

/// The `m.relates_to` of a content, or `null`.
fn relation(content: &Value) -> &Value {
    content.get("m.relates_to").unwrap_or(&Value::Null)
}

/// Whether a content edits another event.
fn is_replacement(content: &Value) -> bool {
    str_field(relation(content), "rel_type") == Some("m.replace")
}

/// Whether an event was redacted (its content is gone).
fn is_redacted(event: &Value) -> bool {
    event
        .get("unsigned")
        .and_then(|unsigned| unsigned.get("redacted_because"))
        .is_some()
        || event.get("redacted_because").is_some()
}

/// A string field of a JSON object.
fn str_field<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

/// Escapes text for HTML, both in element text and in attribute values.
pub(super) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Plain text as HTML: escaped, with line breaks kept.
fn text_html(text: &str) -> String {
    escape(text).replace('\n', "<br>")
}

/// The CSS of the HTML document.
const STYLE: &str = "body{font-family:sans-serif;max-width:52rem;margin:2rem auto;padding:0 1rem;color:#222}\
.meta{color:#666}.ev{padding:.3rem 0;border-bottom:1px solid #eee}\
.time{color:#888;font-size:.85em;font-family:monospace;margin-right:.4rem}\
.sender{font-weight:600;margin-right:.4rem}.ev.emote .body{font-style:italic}\
.ev.state{color:#555;font-style:italic}.reply,.reactions{color:#666;font-size:.9em;margin-left:5.5rem}\
img.attachment{max-width:24rem;display:block;margin-top:.3rem}";

#[cfg(test)]
mod tests {
    use super::*;

    /// A joined member event of `user` with the display name `name`.
    fn member(user: &str, membership: &str, prev: Value, ts: u64) -> Value {
        json!({
            "type": "m.room.member",
            "event_id": format!("$m{ts}:localhost"),
            "sender": user,
            "state_key": user,
            "origin_server_ts": ts,
            "content": { "membership": membership, "displayname": "Alice" },
            "unsigned": { "prev_content": prev },
        })
    }

    /// A message event from `sender` with `content`.
    fn message(id: &str, sender: &str, ts: u64, content: Value) -> Value {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "sender": sender,
            "origin_server_ts": ts,
            "content": content,
        })
    }

    fn names() -> HashMap<String, String> {
        HashMap::from([("@alice:localhost".to_owned(), "Alice".to_owned())])
    }

    fn meta() -> Meta {
        Meta {
            room_name: "Room".to_owned(),
            room_id: "!room:localhost".to_owned(),
            export_date: "2026-11-27 10:00 UTC".to_owned(),
            exported_by: "@me:localhost".to_owned(),
            range: "from the beginning".to_owned(),
        }
    }

    #[test]
    fn text_render_covers_the_common_event_kinds() {
        // 2026-01-02 03:04 UTC
        let base = 1_767_323_040_000;
        let events = vec![
            member("@alice:localhost", "join", Value::Null, base),
            message(
                "$1:localhost",
                "@alice:localhost",
                base + 1000,
                json!({ "msgtype": "m.text", "body": "hello <b>there</b>" }),
            ),
            message(
                "$2:localhost",
                "@alice:localhost",
                base + 2000,
                json!({ "msgtype": "m.emote", "body": "waves" }),
            ),
            message(
                "$3:localhost",
                "@alice:localhost",
                base + 3000,
                json!({ "msgtype": "m.file", "body": "report.pdf", "filename": "q4.pdf", "url": "mxc://localhost/f" }),
            ),
            message(
                "$4:localhost",
                "@alice:localhost",
                base + 4000,
                json!({ "msgtype": "m.text", "body": "x" }),
            ),
            json!({
                "type": "m.room.redaction",
                "event_id": "$r:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": base + 5000,
                "content": {},
            }),
            json!({
                "type": "m.reaction",
                "event_id": "$react1:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": base + 6000,
                "content": { "m.relates_to": { "rel_type": "m.annotation", "event_id": "$1:localhost", "key": "👍" } },
            }),
            json!({
                "type": "m.room.encrypted",
                "event_id": "$5:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": base + 7000,
                "content": { "algorithm": "m.megolm.v1.aes-sha2" },
            }),
            json!({
                "type": "m.room.name",
                "event_id": "$6:localhost",
                "sender": "@alice:localhost",
                "state_key": "",
                "origin_server_ts": base + 8000,
                "content": { "name": "Project" },
            }),
            json!({
                "type": "m.room.join_rules",
                "event_id": "$7:localhost",
                "sender": "@alice:localhost",
                "state_key": "",
                "origin_server_ts": base + 9000,
                "content": { "join_rule": "public" },
            }),
        ];

        let got = text(&meta(), &lines(&events, &names()));

        let expected = "Chat export: Room\nRoom: !room:localhost\nExported: 2026-11-27 10:00 UTC by @me:localhost\nRange: from the beginning\n\n\
[2026-01-02 03:04] Alice joined the room\n\
[2026-01-02 03:04] Alice: hello <b>there</b>\n\
\x20\x20\x20\x20Reactions: 👍 1\n\
[2026-01-02 03:04] * Alice waves\n\
[2026-01-02 03:04] Alice: report.pdf (q4.pdf)\n\
[2026-01-02 03:04] Alice: x\n\
[2026-01-02 03:04] Alice: Unable to decrypt message\n\
[2026-01-02 03:04] Alice changed the room name to Project\n\
[2026-01-02 03:04] Alice changed m.room.join_rules\n";
        assert_eq!(got, expected);
    }

    #[test]
    fn edits_show_the_latest_content_and_replies_name_the_sender() {
        let base = 1_767_323_040_000;
        let events = vec![
            message(
                "$orig:localhost",
                "@alice:localhost",
                base,
                json!({ "msgtype": "m.text", "body": "helo" }),
            ),
            message(
                "$reply:localhost",
                "@alice:localhost",
                base + 1000,
                json!({
                    "msgtype": "m.text",
                    "body": "> <@alice:localhost> helo\n\nhello",
                    "m.relates_to": { "m.in_reply_to": { "event_id": "$orig:localhost" } },
                }),
            ),
            message(
                "$edit:localhost",
                "@alice:localhost",
                base + 2000,
                json!({
                    "msgtype": "m.text",
                    "body": "* hello",
                    "m.new_content": { "msgtype": "m.text", "body": "hello" },
                    "m.relates_to": { "rel_type": "m.replace", "event_id": "$orig:localhost" },
                }),
            ),
        ];

        let got = lines(&events, &names());

        assert_eq!(got.len(), 2, "the edit is not a line of its own");
        assert_eq!(got[0].text, "hello (edited)");
        assert_eq!(got[1].text, "hello");
        assert_eq!(got[1].reply.as_deref(), Some("In reply to Alice"));
    }

    #[test]
    fn redacted_and_undecryptable_messages_have_their_placeholders() {
        let base = 1_767_323_040_000;
        let mut deleted = message("$d:localhost", "@alice:localhost", base, json!({}));
        deleted["unsigned"] = json!({ "redacted_because": { "event_id": "$x" } });
        let events = vec![deleted];

        let got = lines(&events, &names());

        assert_eq!(got.len(), 1);
        assert_eq!(got[0].text, "Message deleted");
    }

    #[test]
    fn poll_and_location_render_their_text() {
        let base = 1_767_323_040_000;
        let poll = json!({
            "type": "m.poll.start",
            "event_id": "$p:localhost",
            "sender": "@alice:localhost",
            "origin_server_ts": base,
            "content": {
                "m.text": [{ "body": "fallback" }],
                "m.poll": {
                    "kind": "m.disclosed",
                    "max_selections": 1,
                    "question": { "m.text": [{ "body": "Lunch?" }] },
                    "answers": [
                        { "m.id": "a", "m.text": [{ "body": "pizza" }] },
                        { "m.id": "b", "m.text": [{ "body": "soup" }] },
                    ],
                },
            },
        });
        let location = message(
            "$l:localhost",
            "@alice:localhost",
            base + 1,
            json!({ "msgtype": "m.location", "body": "Office", "geo_uri": "geo:1,2" }),
        );
        let events = vec![poll, location];

        let got = lines(&events, &names());

        assert_eq!(got[0].text, "Poll: Lunch? [pizza; soup]");
        assert_eq!(got[1].text, "Location: Office (geo:1,2)");
    }

    #[test]
    fn html_escapes_text_and_sanitises_formatted_bodies() {
        let base = 1_767_323_040_000;
        let events = vec![message(
            "$h:localhost",
            "@alice:localhost",
            base,
            json!({
                "msgtype": "m.text",
                "body": "a < b",
                "format": "org.matrix.custom.html",
                "formatted_body": "a &lt; <b>b</b><script>alert(1)</script>",
            }),
        )];

        let got = html(&meta(), &lines(&events, &names()));

        assert!(got.contains("a &lt; <b>b</b>"), "{got}");
        assert!(!got.contains("<script"), "{got}");
        assert!(got.contains("<!DOCTYPE html>"));
    }

    #[test]
    fn json_keeps_the_raw_events_and_the_header_fields() {
        let event = message(
            "$j:localhost",
            "@alice:localhost",
            1,
            json!({ "msgtype": "m.text", "body": "hi" }),
        );

        let got: Value =
            serde_json::from_str(&json(&meta(), std::slice::from_ref(&event)).unwrap()).unwrap();

        assert_eq!(got["room_name"], "Room");
        assert_eq!(got["room_id"], "!room:localhost");
        assert_eq!(got["exported_by"], "@me:localhost");
        assert_eq!(got["messages"], json!([event]));
    }

    #[test]
    fn counts_as_message_skips_edits_and_state() {
        let base = 1;
        let plain = message(
            "$a:localhost",
            "@alice:localhost",
            base,
            json!({ "msgtype": "m.text", "body": "a" }),
        );
        let edit = message(
            "$b:localhost",
            "@alice:localhost",
            base,
            json!({ "m.new_content": {}, "m.relates_to": { "rel_type": "m.replace", "event_id": "$a:localhost" } }),
        );
        let state = member("@alice:localhost", "join", Value::Null, base);

        assert!(counts_as_message(&plain));
        assert!(!counts_as_message(&edit));
        assert!(!counts_as_message(&state));
    }

    #[test]
    fn counts_as_message_skips_undecryptable_reactions_and_state() {
        let encrypted = |relates_to: Option<Value>, state_key: Option<&str>| {
            let mut event = json!({
                "type": "m.room.encrypted",
                "event_id": "$e:localhost",
                "sender": "@alice:localhost",
                "origin_server_ts": 1,
                "content": { "algorithm": "m.megolm.v1.aes-sha2", "ciphertext": "AAAA" },
            });
            if let Some(relates_to) = relates_to {
                event["content"]["m.relates_to"] = relates_to;
            }
            if let Some(key) = state_key {
                event["state_key"] = json!(key);
            }
            event
        };
        let reaction =
            json!({ "rel_type": "m.annotation", "event_id": "$a:localhost", "key": "👍" });
        let edit = json!({ "rel_type": "m.replace", "event_id": "$a:localhost" });

        // A message the client cannot read still counts: its relation is not visible.
        assert!(counts_as_message(&encrypted(None, None)));
        // A reaction or an edit whose relation is visible does not.
        assert!(!counts_as_message(&encrypted(Some(reaction), None)));
        assert!(!counts_as_message(&encrypted(Some(edit), None)));
        // State has a state key, which is never encrypted.
        assert!(!counts_as_message(&encrypted(None, Some(""))));
    }

    #[test]
    fn html_drops_remote_images_from_bodies() {
        let events = vec![message(
            "$i:localhost",
            "@alice:localhost",
            1,
            json!({
                "msgtype": "m.text",
                "body": "hi",
                "format": "org.matrix.custom.html",
                "formatted_body": "<b>hi</b><img src=\"https://tracker.example/pixel.png\"><img src=\"mxc://localhost/emoji\">",
            }),
        )];

        let got = html(&meta(), &lines(&events, &names()));

        assert!(got.contains("<b>hi</b>"), "{got}");
        assert!(!got.contains("<img"), "{got}");
        assert!(!got.contains("tracker.example"), "{got}");
    }

    #[test]
    fn stamp_is_utc_minutes_or_a_placeholder() {
        assert_eq!(stamp(Some(1_767_323_040_000)), "2026-01-02 03:04");
        assert_eq!(stamp(None), "unknown time");
    }
}

//! Link previews under the messages (F30c): a card for the first links of a text, notice or
//! emote message, from the core's preview of each link (`MediaCmd::UrlPreview`). Each link is
//! asked once. The tiles decide whether previews are on (`enabled`): the account settings, the
//! room flag and the encryption of the room. A card with nothing to show (no title, no
//! description, no image) is left out. At most [`VISIBLE_CARDS`] cards are drawn per message
//! until the user shows the others. Permalinks are never previewed: they are pills.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use core_api::extras::{
    CodePlatform, CodePreview, CodeState, CommitPreview, IssuePreview, RepoPreview,
};
use core_api::media::{MediaRef, ThumbnailSize, UrlPreview};
use core_api::timeline::{
    MessageKind, TimelineContent, TimelineItem, TimelineItemId, TimelineItemKind,
};
use core_api::{Command, ExtrasCmd, MediaCmd, MediaEvt, RequestId};
use iced::widget::{Column, container, row};
use iced::{Background, Border, Element, Length, Task, Theme};

use super::media::Bytes;
use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon_button_labelled};
use crate::widgets::media::image::{ImageView, Message as ImageMessage};
use crate::widgets::rich_text::emoji;
use crate::widgets::rich_text::{find_urls, may_hold_url};

/// Cards drawn per message before the user shows the others.
const VISIBLE_CARDS: usize = 2;

/// Side of the card's image, at most (logical px).
const IMAGE_FRAME: (f32, f32) = (360.0, 240.0);

/// The size asked from the core for a preview image.
const THUMBNAIL: ThumbnailSize = ThumbnailSize {
    width: 800,
    height: 600,
    crop: false,
};

/// Side of the close icon (logical px).
const ICON_SIZE: f32 = 16.0;

/// Where the answer of a fetch goes.
#[derive(Debug)]
enum Asked {
    /// The preview of this link.
    Preview(String),
    /// The code preview of this link.
    Code(String),
    /// The image of the preview of this link.
    Image(String),
}

/// Most links kept in the cache. Past it, the answered links are forgotten and asked again when
/// shown.
const MAX_LINKS: usize = 200;
/// Most code-preview requests in flight at once. The other links wait in a queue.
const MAX_CODE_IN_FLIGHT: usize = 4;

/// What is known about a link.
#[derive(Debug)]
enum Entry {
    /// Asked, not answered yet.
    Pending,
    /// Answered: the preview, when the link has one.
    Ready(Option<UrlPreview>),
    /// The fetch failed. Not asked again in the session.
    Failed,
}

/// What is known about a code link.
#[derive(Debug)]
enum CodeEntry {
    /// Waiting for a free in-flight slot.
    Queued,
    /// Asked, not answered yet.
    Pending,
    /// Answered: the code preview, when the link is a code link with something to show.
    Ready(Option<CodePreview>),
    /// The fetch failed. Not asked again in the session.
    Failed,
}

/// The link previews of the timeline: the links of each message, the answers by link, the
/// images, and the cards the user closed or expanded.
#[derive(Default)]
pub struct Previews {
    /// Whether previews are on. Set by the tiles from the policy.
    enabled: bool,
    /// Whether code link previews are on (the feature is on and the privacy policy allows them).
    code_enabled: bool,
    /// What is known about each code link asked.
    code_entries: HashMap<String, CodeEntry>,
    /// Code links waiting for an in-flight slot, in ask order.
    code_queue: VecDeque<String>,
    /// The links of each message, in order, without duplicates.
    rows: HashMap<TimelineItemId, Vec<String>>,
    /// The fingerprint of the body each row with links was read from: the row is read again
    /// only when its body changed (an edit), not on each diff of the timeline.
    prints: HashMap<TimelineItemId, u64>,
    /// What is known about each link asked.
    entries: HashMap<String, Entry>,
    /// The fetch in flight, by request.
    requests: HashMap<RequestId, Asked>,
    /// The image of each preview.
    images: HashMap<String, ImageView>,
    /// The messages whose other cards the user showed.
    expanded: HashSet<TimelineItemId>,
    /// The messages whose cards the user closed.
    closed: HashSet<TimelineItemId>,
    /// Commands to send to the core, taken by the tiles.
    outbox: Vec<Command>,
}

// The views hold decoded pictures: only their count is printed.
impl std::fmt::Debug for Previews {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Previews")
            .field("enabled", &self.enabled)
            .field("code_enabled", &self.code_enabled)
            .field("links", &self.entries.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

/// Messages of the link previews.
#[derive(Debug, Clone)]
pub enum Message {
    /// The close button of a message's cards: none of them is drawn again.
    Close(TimelineItemId),
    /// The button that shows the other cards of a message.
    ShowAll(TimelineItemId),
    /// A decode of a preview image answered.
    Image(String, ImageMessage),
    /// The cache file of a preview image was read (empty when it could not be read).
    FileRead(String, Bytes),
}

impl Previews {
    /// Takes the rows of `items` and sets whether previews are on. The links not asked yet are
    /// asked when they are on.
    pub fn sync(&mut self, items: &[TimelineItem], on: bool) {
        let mut before = std::mem::take(&mut self.rows);
        let mut before_prints = std::mem::take(&mut self.prints);
        let mut prints: HashMap<TimelineItemId, u64> = HashMap::new();
        let mut rows: HashMap<TimelineItemId, Vec<String>> = HashMap::new();
        for item in items {
            // Most rows hold no link: a byte scan skips them.
            let Some(body) = body_of(item).filter(|body| may_hold_url(body)) else {
                continue;
            };
            let print = body_print(body);
            let kept = match (before.remove(&item.id), before_prints.remove(&item.id)) {
                (Some(links), Some(old)) if old == print => Some(links),
                _ => None,
            };
            let links = kept.unwrap_or_else(|| links_of(item));
            if !links.is_empty() {
                prints.insert(item.id.clone(), print);
                rows.insert(item.id.clone(), links);
            }
        }
        self.prints = prints;
        self.closed.retain(|id| rows.contains_key(id));
        self.expanded.retain(|id| rows.contains_key(id));
        self.rows = rows;
        self.enabled = on;
        self.track();
    }

    /// Like [`Previews::sync`] for `items` that only grew at the end: the rows from `from` on are
    /// new, the rows before it are unchanged and were tracked already. Reads and tracks only the
    /// new rows.
    pub fn append(&mut self, items: &[TimelineItem], from: usize, on: bool) {
        if on != self.enabled {
            self.sync(items, on);
            return;
        }
        let mut links: Vec<String> = Vec::new();
        for item in items.iter().skip(from) {
            let Some(body) = body_of(item).filter(|body| may_hold_url(body)) else {
                continue;
            };
            let found = links_of(item);
            if !found.is_empty() {
                self.prints.insert(item.id.clone(), body_print(body));
                links.extend(found.iter().cloned());
                self.rows.insert(item.id.clone(), found);
            }
        }
        self.track_links(links.clone());
        self.track_code_links(links);
    }

    /// Sets whether previews are on, and asks the links of the rows that are not asked yet.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.track();
    }

    /// Sets whether code link previews are on, and asks the links not asked yet.
    pub fn set_code_enabled(&mut self, on: bool) {
        self.code_enabled = on;
        if !on {
            self.drop_code_queue();
        }
        self.track();
    }

    /// Forgets the rows and the cards of the previous room, and turns the previews off until the
    /// tiles say otherwise. The answers, the images and the requests in flight are kept.
    pub fn clear_room(&mut self) {
        self.enabled = false;
        self.code_enabled = false;
        self.drop_code_queue();
        self.rows.clear();
        self.prints.clear();
        self.expanded.clear();
        self.closed.clear();
    }

    /// Forgets every cached preview and in-flight request (account switch).
    pub fn clear_account(&mut self) {
        self.enabled = false;
        self.code_enabled = false;
        self.rows.clear();
        self.prints.clear();
        self.entries.clear();
        self.code_entries.clear();
        self.code_queue.clear();
        self.requests.clear();
        self.images.clear();
        self.expanded.clear();
        self.closed.clear();
    }

    /// Drops code links not sent yet, keeping the in-flight requests and the answered links.
    fn drop_code_queue(&mut self) {
        self.code_queue.clear();
        self.code_entries
            .retain(|_, entry| !matches!(entry, CodeEntry::Queued));
    }

    /// Asks each link of the rows once, and fetches the image of each answered preview once.
    /// Nothing is asked while previews are off.
    fn track(&mut self) {
        let links: Vec<String> = self.rows.values().flatten().cloned().collect();
        self.track_links(links.clone());
        self.track_code_links(links);
    }

    /// Asks the `links` not asked yet, and fetches the image of each answered preview once.
    fn track_links(&mut self, links: impl IntoIterator<Item = String>) {
        if !self.enabled {
            return;
        }
        for url in links {
            if !self.entries.contains_key(&url) {
                self.ask(url);
                continue;
            }
            let image = match self.entries.get(&url) {
                Some(Entry::Ready(Some(preview))) => preview
                    .image
                    .clone()
                    .map(|source| (source, preview.image_width.zip(preview.image_height))),
                _ => None,
            };
            let fetch = image.filter(|_| !self.images.contains_key(&url));
            if let Some((source, declared)) = fetch {
                self.fetch_image(url, source, declared);
            }
        }
    }

    /// Queues the code preview of each link of the rows not asked yet, and starts as many as
    /// the in-flight cap allows.
    fn track_code_links(&mut self, links: impl IntoIterator<Item = String>) {
        if !self.code_enabled {
            return;
        }
        for url in links {
            if self.code_entries.contains_key(&url) {
                continue;
            }
            if self.code_entries.len() >= MAX_LINKS {
                let shown: HashSet<String> = self.rows.values().flatten().cloned().collect();
                let stale: Vec<String> = self
                    .code_entries
                    .iter()
                    .filter(|(link, entry)| {
                        !matches!(entry, CodeEntry::Pending | CodeEntry::Queued)
                            && !shown.contains(*link)
                    })
                    .map(|(link, _)| link.clone())
                    .collect();
                for link in stale {
                    self.code_entries.remove(&link);
                }
                if self.code_entries.len() >= MAX_LINKS {
                    break;
                }
            }
            self.code_entries.insert(url.clone(), CodeEntry::Queued);
            self.code_queue.push_back(url);
        }
        self.pump_code_requests();
    }

    /// Sends queued code-preview requests while fewer than [`MAX_CODE_IN_FLIGHT`] are in flight.
    fn pump_code_requests(&mut self) {
        if !self.code_enabled {
            return;
        }
        let in_flight = self
            .requests
            .values()
            .filter(|asked| matches!(asked, Asked::Code(_)))
            .count();
        let mut budget = MAX_CODE_IN_FLIGHT.saturating_sub(in_flight);
        while budget > 0 {
            let Some(url) = self.code_queue.pop_front() else {
                break;
            };
            if !matches!(self.code_entries.get(&url), Some(CodeEntry::Queued)) {
                continue;
            }
            self.code_entries.insert(url.clone(), CodeEntry::Pending);
            let request = RequestId::next();
            self.requests.insert(request, Asked::Code(url.clone()));
            self.outbox
                .push(Command::Extras(ExtrasCmd::GetCodePreview { request, url }));
            budget -= 1;
        }
    }

    /// Asks the core for the preview of `url`, among the links of the rows `shown`.
    fn ask(&mut self, url: String) {
        if self.entries.len() >= MAX_LINKS {
            let shown: HashSet<String> = self.rows.values().flatten().cloned().collect();
            self.forget_answered(&shown);
        }
        self.entries.insert(url.clone(), Entry::Pending);
        let request = RequestId::next();
        self.requests.insert(request, Asked::Preview(url.clone()));
        self.outbox
            .push(Command::Media(MediaCmd::UrlPreview { request, url }));
    }

    /// Forgets the answered links (and their images) of the rows that are not `shown` when the
    /// cache is full. The links asked and not answered yet stay, so their answers are not lost.
    fn forget_answered(&mut self, shown: &HashSet<String>) {
        let answered: Vec<String> = self
            .entries
            .iter()
            .filter(|(url, entry)| !matches!(entry, Entry::Pending) && !shown.contains(*url))
            .map(|(url, _)| url.clone())
            .collect();
        for url in answered {
            self.entries.remove(&url);
            self.images.remove(&url);
        }
    }

    /// Takes the commands to send to the core.
    pub fn take_outbox(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.outbox)
    }

    /// Applies a media event: the answer of a preview, and the bytes of its image.
    pub fn on_evt(&mut self, event: &MediaEvt) -> Task<Message> {
        match event {
            MediaEvt::UrlPreview {
                request, preview, ..
            } => {
                let url = match self.requests.get(request) {
                    Some(Asked::Preview(url)) => url.clone(),
                    _ => return Task::none(),
                };
                self.requests.remove(request);
                self.entries.insert(url, Entry::Ready(preview.clone()));
                // The image is fetched now when previews are on, else once they are.
                self.track();
                Task::none()
            }
            MediaEvt::FetchedBytes { request, bytes } => match self.take_image(request) {
                Some(url) => self.decode(url, bytes.clone()),
                None => Task::none(),
            },
            // Unencrypted media is in the disk cache: read off the UI thread, then decoded.
            MediaEvt::Fetched { request, path } => match self.take_image(request) {
                Some(url) => {
                    let path = path.clone();
                    Task::perform(
                        async move { tokio::fs::read(path).await.unwrap_or_default() },
                        move |bytes| Message::FileRead(url.clone(), Bytes(bytes)),
                    )
                }
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Applies a code preview answer.
    pub fn on_code_answer(&mut self, request: &RequestId, preview: Option<&CodePreview>) {
        let url = match self.requests.get(request) {
            Some(Asked::Code(url)) => url.clone(),
            _ => return,
        };
        self.requests.remove(request);
        self.code_entries
            .insert(url, CodeEntry::Ready(preview.cloned()));
        self.pump_code_requests();
    }

    /// A fetch failed: a preview that failed is `Failed` (no card, not asked again), and an image
    /// shows the failed frame. A request this module does not know is ignored.
    pub fn on_error(&mut self, request: &RequestId) -> Task<Message> {
        match self.requests.remove(request) {
            Some(Asked::Preview(url)) => {
                self.entries.insert(url, Entry::Failed);
                Task::none()
            }
            Some(Asked::Code(url)) => {
                self.code_entries.insert(url, CodeEntry::Failed);
                self.pump_code_requests();
                Task::none()
            }
            Some(Asked::Image(url)) => self.decode(url, Vec::new()),
            None => Task::none(),
        }
    }

    /// Applies a message of the cards.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Close(id) => {
                self.closed.insert(id);
            }
            Message::ShowAll(id) => {
                self.expanded.insert(id);
            }
            Message::Image(url, message) => {
                if let Some(view) = self.images.get_mut(&url) {
                    view.update(message);
                }
            }
            Message::FileRead(url, Bytes(bytes)) => return self.decode(url, bytes),
        }
        Task::none()
    }

    /// The request of an image fetch of the preview of `url`, taken from the requests.
    fn take_image(&mut self, request: &RequestId) -> Option<String> {
        match self.requests.get(request) {
            Some(Asked::Image(url)) => {
                let url = url.clone();
                self.requests.remove(request);
                Some(url)
            }
            _ => None,
        }
    }

    /// Asks the core for the image of the preview of `url`, at the size of the card.
    fn fetch_image(&mut self, url: String, source: MediaRef, declared: Option<(u32, u32)>) {
        let request = RequestId::next();
        self.requests.insert(request, Asked::Image(url.clone()));
        self.images
            .insert(url, ImageView::new(declared, IMAGE_FRAME, None));
        self.outbox.push(Command::Media(MediaCmd::Fetch {
            request,
            source,
            thumbnail: Some(THUMBNAIL),
        }));
    }

    /// Starts the decode of `bytes` for the image of `url`. Empty bytes give the failed frame.
    fn decode(&mut self, url: String, bytes: Vec<u8>) -> Task<Message> {
        let Some(view) = self.images.get_mut(&url) else {
            return Task::none();
        };
        view.start(Arc::new(bytes))
            .map(move |message| Message::Image(url.clone(), message))
    }

    /// The cards of message `id` to draw, and how many more the user can show. Nothing while
    /// previews are off, when the cards are closed, or for a message without a preview.
    pub(super) fn cards<'a>(
        &'a self,
        id: &TimelineItemId,
    ) -> (Vec<(&'a str, &'a UrlPreview)>, usize) {
        if !self.enabled || self.closed.contains(id) {
            return (Vec::new(), 0);
        }
        let Some(links) = self.rows.get(id) else {
            return (Vec::new(), 0);
        };
        let mut shown: Vec<(&'a str, &'a UrlPreview)> = links
            .iter()
            .filter_map(|url| {
                if matches!(self.code_entries.get(url), Some(CodeEntry::Ready(Some(_)))) {
                    return None;
                }
                match self.entries.get(url) {
                    Some(Entry::Ready(Some(preview))) if has_content(preview) => {
                        Some((url.as_str(), preview))
                    }
                    _ => None,
                }
            })
            .collect();
        let limit = if self.expanded.contains(id) {
            shown.len()
        } else {
            VISIBLE_CARDS
        };
        let hidden = shown.len().saturating_sub(limit);
        shown.truncate(limit);
        (shown, hidden)
    }

    /// The cards of message `id`, with the button that shows the others. `None` when there is
    /// no card to draw. The element's messages are the tiles' messages. `blur` is whether the
    /// pictures are blurred: the cards then draw no picture.
    pub fn view<'a>(
        &'a self,
        id: &TimelineItemId,
        tokens: &Tokens,
        blur: bool,
    ) -> Option<Element<'a, super::Message>> {
        let (shown, hidden) = self.cards(id);
        let (code_shown, code_hidden) = self.code_cards(id);
        if shown.is_empty() && code_shown.is_empty() {
            return None;
        }
        let mut stack = Column::new().spacing(tokens.space.x2);
        for (url, preview) in shown {
            stack = stack.push(self.card(id, url, preview, tokens, blur));
        }
        for preview in code_shown {
            stack = stack.push(self.code_card(id, preview, tokens));
        }
        let hidden = hidden + code_hidden;
        if hidden > 0 {
            let show = super::Message::Preview(Message::ShowAll(id.clone()));
            stack = stack.push(button::link(
                &t!("w11-preview-show-more", count = hidden),
                Some(show),
            ));
        }
        Some(stack.into())
    }

    /// The code link cards of message `id` to draw, and how many more the user can show.
    fn code_cards<'a>(&'a self, id: &TimelineItemId) -> (Vec<&'a CodePreview>, usize) {
        if !self.code_enabled || self.closed.contains(id) {
            return (Vec::new(), 0);
        }
        let Some(links) = self.rows.get(id) else {
            return (Vec::new(), 0);
        };
        let mut shown: Vec<&'a CodePreview> = links
            .iter()
            .filter_map(|url| match self.code_entries.get(url) {
                Some(CodeEntry::Ready(Some(preview))) => Some(preview),
                _ => None,
            })
            .collect();
        let limit = if self.expanded.contains(id) {
            shown.len()
        } else {
            VISIBLE_CARDS
        };
        let hidden = shown.len().saturating_sub(limit);
        shown.truncate(limit);
        (shown, hidden)
    }

    /// One compact code link card: the platform, the state for issues and pull requests, the
    /// title as a link, and the details under it.
    fn code_card<'a>(
        &'a self,
        id: &TimelineItemId,
        preview: &'a CodePreview,
        tokens: &Tokens,
    ) -> Element<'a, super::Message> {
        let colours = &tokens.colors;
        let (platform, url, badge, title, details) = match preview {
            CodePreview::Repo(repo) => {
                let details = repo_details(repo, tokens);
                (
                    repo.platform,
                    repo.url.as_str(),
                    None,
                    repo.name.clone(),
                    details,
                )
            }
            CodePreview::Issue(issue) => {
                let details = issue_details(issue, false);
                (
                    issue.platform,
                    issue.url.as_str(),
                    Some(issue.state),
                    issue.title.clone(),
                    details,
                )
            }
            CodePreview::PullRequest(pr) => {
                let details = issue_details(pr, true);
                (
                    pr.platform,
                    pr.url.as_str(),
                    Some(pr.state),
                    pr.title.clone(),
                    details,
                )
            }
            CodePreview::Commit(commit) => {
                let details = commit_details(commit);
                (
                    commit.platform,
                    commit.url.as_str(),
                    None,
                    commit.title.clone(),
                    details,
                )
            }
        };
        let mut header = row![
            emoji::text(&platform_label(platform))
                .size(tokens.font.size_body_xs)
                .color(colours.text_secondary),
        ]
        .spacing(tokens.space.x2)
        .align_y(iced::Alignment::Center);
        if let Some(state) = badge {
            header = header.push(
                emoji::text(&state_label(state))
                    .size(tokens.font.size_body_xs)
                    .color(state_colour(state, colours)),
            );
        }
        header = header.push(iced::widget::Space::new().width(Length::Fill));
        let close = icon_button_labelled(
            Icon::Close,
            ICON_SIZE,
            Some(super::Message::Preview(Message::Close(id.clone()))),
            &t!("w10-code-close"),
        );
        header = header.push(close);
        let mut content = Column::new().spacing(tokens.space.x1);
        content = content.push(header);
        content = content.push(button::user_link(
            &title,
            Some(super::Message::OpenLink(url.to_owned())),
        ));
        if let Some(details) = details {
            content = content.push(
                emoji::text(&details)
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary),
            );
        }
        let surface = colours.bg_subtle_primary;
        let radius = tokens.radius.md;
        container(content)
            .padding(tokens.space.x3)
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(surface)),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }

    /// The picture of the card of `url`: none while the pictures are blurred.
    fn card_image(&self, url: &str, blur: bool) -> Option<&ImageView> {
        if blur {
            return None;
        }
        self.images.get(url)
    }

    /// One card: the image, the site name, the title (a link to the page), the description, and
    /// a close button.
    fn card<'a>(
        &'a self,
        id: &TimelineItemId,
        url: &'a str,
        preview: &'a UrlPreview,
        tokens: &Tokens,
        blur: bool,
    ) -> Element<'a, super::Message> {
        let colours = &tokens.colors;
        let mut content = Column::new().spacing(tokens.space.x1);
        if let Some(view) = self.card_image(url, blur) {
            content = content.push(view.view::<super::Message>(None));
        }
        if let Some(site) = &preview.site_name {
            content = content.push(
                emoji::text(site.as_str())
                    .size(tokens.font.size_body_xs)
                    .color(colours.text_secondary),
            );
        }
        let title = preview.title.clone().unwrap_or_else(|| url.to_owned());
        content = content.push(button::user_link(
            &title,
            Some(super::Message::OpenLink(url.to_owned())),
        ));
        if let Some(description) = &preview.description {
            content = content.push(
                emoji::text(description.as_str())
                    .size(tokens.font.size_body_sm)
                    .color(colours.text_secondary),
            );
        }
        let close = icon_button_labelled(
            Icon::Close,
            ICON_SIZE,
            Some(super::Message::Preview(Message::Close(id.clone()))),
            &t!("w11-preview-close"),
        );
        let line = row![content.width(Length::Fill), close].spacing(tokens.space.x2);
        let surface = colours.bg_subtle_primary;
        let radius = tokens.radius.md;
        container(line)
            .padding(tokens.space.x3)
            .width(Length::Fill)
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(surface)),
                border: Border {
                    radius: radius.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }
}

fn platform_label(platform: CodePlatform) -> String {
    match platform {
        CodePlatform::GitHub => t!("w10-code-platform-github"),
        CodePlatform::GitLab => t!("w10-code-platform-gitlab"),
    }
}

fn state_label(state: CodeState) -> String {
    match state {
        CodeState::Open => t!("w10-code-status-open"),
        CodeState::Closed => t!("w10-code-status-closed"),
        CodeState::Merged => t!("w10-code-status-merged"),
    }
}

fn state_colour(state: CodeState, colours: &crate::theme::tokens::Colors) -> iced::Color {
    match state {
        CodeState::Open => colours.text_success_primary,
        CodeState::Closed => colours.text_critical_primary,
        CodeState::Merged => colours.text_badge_accent,
    }
}

fn repo_details(repo: &RepoPreview, _tokens: &Tokens) -> Option<String> {
    let stars = t!("w10-code-stars", count = repo.stars);
    let mut parts = vec![stars];
    if let Some(language) = &repo.language {
        parts.push(language.clone());
    }
    let mut details = parts.join(" · ");
    if let Some(description) = &repo.description {
        details = format!("{details}\n{description}");
    }
    Some(details)
}

fn issue_details(issue: &IssuePreview, pull: bool) -> Option<String> {
    let number = if pull {
        match issue.platform {
            CodePlatform::GitHub => t!("w10-code-pull", number = issue.number),
            CodePlatform::GitLab => t!("w10-code-merge-request", number = issue.number),
        }
    } else {
        t!("w10-code-issue", number = issue.number)
    };
    let mut parts = vec![number];
    if !issue.author.is_empty() {
        parts.push(t!("w10-code-by", author = issue.author.as_str()));
    }
    if !issue.labels.is_empty() {
        parts.push(issue.labels.join(", "));
    }
    Some(parts.join(" · "))
}

fn commit_details(commit: &CommitPreview) -> Option<String> {
    let mut parts = vec![t!("w10-code-commit", sha = commit.sha.as_str())];
    if !commit.author.is_empty() {
        parts.push(t!("w10-code-by", author = commit.author.as_str()));
    }
    Some(parts.join(" · "))
}

/// Whether a preview has something to show: a title, a description or an image.
fn has_content(preview: &UrlPreview) -> bool {
    preview.title.is_some() || preview.description.is_some() || preview.image.is_some()
}

/// A fingerprint of a body. A row of one id with the same fingerprint has the same links.
pub(super) fn body_print(body: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    body.hash(&mut hasher);
    hasher.finish()
}

/// The body of a text, notice or emote message; `None` for the other rows.
pub(super) fn body_of(item: &TimelineItem) -> Option<&str> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return None;
    };
    match &event.content {
        TimelineContent::Message(message)
            if matches!(
                message.kind,
                MessageKind::Text | MessageKind::Notice | MessageKind::Emote
            ) =>
        {
            Some(message.body.as_str())
        }
        _ => None,
    }
}

/// The links of a text, notice or emote message, in order and without duplicates. Nothing for
/// the other rows, and for a body that holds no link.
fn links_of(item: &TimelineItem) -> Vec<String> {
    let TimelineItemKind::Event(event) = &item.kind else {
        return Vec::new();
    };
    match &event.content {
        TimelineContent::Message(message)
            if matches!(
                message.kind,
                MessageKind::Text | MessageKind::Notice | MessageKind::Emote
            ) =>
        {
            links_in(&message.body)
        }
        _ => Vec::new(),
    }
}

/// The links of a plain body, found with the rules of the body's own links (see
/// [`find_urls`]): a `www.` link gets `https://`, and the punctuation that ends a sentence is
/// left out. Only http or https links with a host are kept, without duplicates. Permalinks are
/// left out (they are pills).
fn links_in(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in find_urls(body) {
        if super::is_permalink(&url) || out.contains(&url) || !is_web_link(&url) {
            continue;
        }
        out.push(url);
    }
    out
}

/// Whether `url` is an http or https URL with a host, which is what a preview is fetched for.
fn is_web_link(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    })
}

#[cfg(test)]
mod tests {
    use core_api::MxcUri;
    use core_api::timeline::{MessageContent, MessageKind, TimelineContent};

    use super::super::testing::item_with_id;
    use super::*;

    fn text_item(id: &str, body: &str) -> TimelineItem {
        item_with_id(
            id,
            "@alice:x",
            None,
            TimelineContent::Message(MessageContent {
                mentions_room: false,
                body: body.to_owned(),
                formatted_html: None,
                kind: MessageKind::Text,
            }),
        )
    }

    fn titled(url: &str, title: &str) -> UrlPreview {
        UrlPreview {
            url: url.to_owned(),
            title: Some(title.to_owned()),
            description: None,
            site_name: None,
            image: None,
            image_width: None,
            image_height: None,
        }
    }

    fn id(name: &str) -> TimelineItemId {
        TimelineItemId(name.to_owned())
    }

    /// The preview requests the previews sent, with their links.
    fn asked(previews: &mut Previews) -> Vec<(RequestId, String)> {
        previews
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Media(MediaCmd::UrlPreview { request, url }) => Some((request, url)),
                _ => None,
            })
            .collect()
    }

    /// The code preview requests the previews sent, with their links.
    fn asked_code(previews: &mut Previews) -> Vec<(RequestId, String)> {
        previews
            .take_outbox()
            .into_iter()
            .filter_map(|command| match command {
                Command::Extras(ExtrasCmd::GetCodePreview { request, url }) => Some((request, url)),
                _ => None,
            })
            .collect()
    }

    type AskedLink = (RequestId, String);

    /// Both preview requests and code requests, taking the outbox once.
    fn asked_both(previews: &mut Previews) -> (Vec<AskedLink>, Vec<AskedLink>) {
        let mut media = Vec::new();
        let mut code = Vec::new();
        for command in previews.take_outbox() {
            match command {
                Command::Media(MediaCmd::UrlPreview { request, url }) => {
                    media.push((request, url));
                }
                Command::Extras(ExtrasCmd::GetCodePreview { request, url }) => {
                    code.push((request, url));
                }
                _ => {}
            }
        }
        (media, code)
    }

    /// A code link message linking several GitHub repositories.
    fn many_code_links(count: usize) -> Vec<TimelineItem> {
        let body = (0..count)
            .map(|n| format!("https://github.com/owner/repo{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        vec![text_item("many", &body)]
    }

    #[test]
    fn code_requests_are_capped_and_pumped_one_by_one() {
        let mut previews = Previews::default();
        previews.set_enabled(true);
        previews.set_code_enabled(true);
        previews.sync(&many_code_links(10), true);
        let first = asked_code(&mut previews);
        assert_eq!(first.len(), MAX_CODE_IN_FLIGHT);
        assert_eq!(previews.code_queue.len(), 10 - MAX_CODE_IN_FLIGHT);
        previews.on_code_answer(&first[0].0, None);
        let next = asked_code(&mut previews);
        assert_eq!(next.len(), 1);
        assert_eq!(previews.code_queue.len(), 10 - MAX_CODE_IN_FLIGHT - 1);
    }

    #[test]
    fn code_answer_none_falls_back_to_the_generic_preview() {
        let mut previews = Previews::default();
        previews.set_enabled(true);
        previews.set_code_enabled(true);
        let url = "https://github.com/rust-lang/rust/issues/42";
        previews.sync(&[text_item("a", url)], true);
        let (media, code) = asked_both(&mut previews);
        assert_eq!(media.len(), 1, "the generic preview is still asked");
        assert_eq!(code.len(), 1);
        previews.on_code_answer(&code[0].0, None);
        let _ = previews.on_evt(&MediaEvt::UrlPreview {
            request: media[0].0,
            url: url.to_owned(),
            preview: Some(titled(url, "Issue page")),
        });
        assert_eq!(previews.cards(&id("a")).0.len(), 1);
        assert_eq!(previews.code_cards(&id("a")).0.len(), 0);
    }

    #[test]
    fn code_card_hides_the_generic_preview_when_present() {
        let mut previews = Previews::default();
        previews.set_enabled(true);
        previews.set_code_enabled(true);
        let url = "https://github.com/rust-lang/rust";
        previews.sync(&[text_item("a", url)], true);
        let (media, code) = asked_both(&mut previews);
        let _ = previews.on_evt(&MediaEvt::UrlPreview {
            request: media[0].0,
            url: url.to_owned(),
            preview: Some(titled(url, "GitHub page")),
        });
        let preview = CodePreview::Repo(RepoPreview {
            platform: CodePlatform::GitHub,
            url: url.to_owned(),
            name: "rust-lang/rust".to_owned(),
            description: None,
            stars: 1,
            language: None,
        });
        previews.on_code_answer(&code[0].0, Some(&preview));
        assert_eq!(previews.cards(&id("a")).0.len(), 0);
        assert_eq!(previews.code_cards(&id("a")).0.len(), 1);
    }

    #[test]
    fn clear_account_drops_code_cache_and_in_flight_requests() {
        let mut previews = Previews::default();
        previews.set_enabled(true);
        previews.set_code_enabled(true);
        let url = "https://github.com/rust-lang/rust";
        previews.sync(&[text_item("a", url)], true);
        let (_media, code) = asked_both(&mut previews);
        previews.clear_account();
        assert!(previews.code_entries.is_empty());
        assert!(previews.requests.is_empty());
        previews.on_code_answer(&code[0].0, None);
        assert!(previews.code_entries.is_empty());
    }

    /// Answers every preview request with `answer(link)`.
    fn answer(previews: &mut Previews, answer: impl Fn(&str) -> Option<UrlPreview>) {
        for (request, url) in asked(previews) {
            let preview = answer(&url);
            let _ = previews.on_evt(&MediaEvt::UrlPreview {
                request,
                url,
                preview,
            });
        }
    }

    #[test]
    fn links_from_plain_body_trimmed_and_deduped() {
        assert_eq!(
            links_in("see https://a.example/x. and https://a.example/x, https://b.example/y!"),
            vec!["https://a.example/x", "https://b.example/y"]
        );
        assert!(links_in("no link here, ftp://x.example/").is_empty());
    }

    #[test]
    fn links_in_uses_the_body_link_rules() {
        // Trailing punctuation is left out.
        assert_eq!(
            links_in("Visit https://a.example/page?!"),
            vec!["https://a.example/page"]
        );
        // A closing parenthesis with no opener in the link is left out.
        assert_eq!(
            links_in("(see https://x.example/a)"),
            vec!["https://x.example/a"]
        );
        // A `www.` link is previewed as https.
        assert_eq!(
            links_in("see www.x.example/page."),
            vec!["https://www.x.example/page"]
        );
        // A link in angle brackets loses the brackets.
        assert_eq!(
            links_in("<https://a.example/b>"),
            vec!["https://a.example/b"]
        );
    }

    #[test]
    fn an_edited_body_is_read_again_and_an_unchanged_one_keeps_its_links() {
        let mut previews = Previews::default();
        previews.sync(&[text_item("a", "see https://a.example/x")], true);
        assert_eq!(
            previews.rows.get(&id("a")),
            Some(&vec!["https://a.example/x".to_owned()])
        );
        // Same id, same body: the links stay.
        previews.sync(&[text_item("a", "see https://a.example/x")], true);
        assert_eq!(
            previews.rows.get(&id("a")),
            Some(&vec!["https://a.example/x".to_owned()])
        );
        // Same id, edited body: the new links.
        previews.sync(&[text_item("a", "now https://b.example/y")], true);
        assert_eq!(
            previews.rows.get(&id("a")),
            Some(&vec!["https://b.example/y".to_owned()])
        );
        // Edited to no link: the row is gone.
        previews.sync(&[text_item("a", "no link")], true);
        assert!(previews.rows.is_empty());
        assert!(previews.prints.is_empty());
    }

    #[test]
    fn permalinks_not_previewed() {
        let mut previews = Previews::default();
        let items = vec![text_item("a", "https://matrix.to/#/!room:example.org")];
        previews.sync(&items, true);
        assert!(asked(&mut previews).is_empty());
    }

    #[test]
    fn preview_fetched_once_per_url() {
        let mut previews = Previews::default();
        let items = vec![
            text_item("a", "https://a.example/x"),
            text_item("b", "again https://a.example/x"),
        ];
        previews.sync(&items, true);
        previews.sync(&items, true);
        assert_eq!(asked(&mut previews).len(), 1);
    }

    #[test]
    fn nothing_asked_while_previews_are_off() {
        let mut previews = Previews::default();
        let items = vec![text_item("a", "https://a.example/x")];
        previews.sync(&items, false);
        assert!(asked(&mut previews).is_empty());
        previews.set_enabled(true);
        assert_eq!(asked(&mut previews).len(), 1);
    }

    #[test]
    fn empty_preview_not_shown() {
        let mut previews = Previews::default();
        previews.sync(&[text_item("a", "https://a.example/x")], true);
        answer(&mut previews, |url| {
            Some(UrlPreview {
                url: url.to_owned(),
                title: None,
                description: None,
                site_name: Some("Example".to_owned()),
                image: None,
                image_width: None,
                image_height: None,
            })
        });
        assert!(previews.cards(&id("a")).0.is_empty());
    }

    #[test]
    fn more_than_two_collapsed() {
        let mut previews = Previews::default();
        let items = vec![text_item(
            "a",
            "https://a.example/1 https://a.example/2 https://a.example/3",
        )];
        previews.sync(&items, true);
        answer(&mut previews, |url| Some(titled(url, "Page")));
        assert_eq!(previews.cards(&id("a")).0.len(), 2);
        assert_eq!(previews.cards(&id("a")).1, 1);
        let _ = previews.update(Message::ShowAll(id("a")));
        assert_eq!(previews.cards(&id("a")).0.len(), 3);
        assert_eq!(previews.cards(&id("a")).1, 0);
    }

    #[test]
    fn balanced_parentheses_kept_closing_one_trimmed() {
        assert_eq!(
            links_in("https://en.wikipedia.org/wiki/Foo_(bar) and (see https://x.org/a)"),
            vec!["https://en.wikipedia.org/wiki/Foo_(bar)", "https://x.org/a"]
        );
    }

    #[test]
    fn failed_fetch_is_not_asked_again() {
        let mut previews = Previews::default();
        let items = vec![text_item("a", "https://a.example/x")];
        previews.sync(&items, true);
        let (request, _) = asked(&mut previews).remove(0);
        let _ = previews.on_error(&request);
        assert!(matches!(
            previews.entries.get("https://a.example/x"),
            Some(Entry::Failed)
        ));
        assert!(previews.cards(&id("a")).0.is_empty());
        previews.sync(&items, true);
        previews.set_enabled(false);
        previews.set_enabled(true);
        assert!(asked(&mut previews).is_empty());
    }

    #[test]
    fn error_of_unknown_request_ignored() {
        let mut previews = Previews::default();
        previews.sync(&[text_item("a", "https://a.example/x")], true);
        let (request, url) = asked(&mut previews).remove(0);
        let _ = previews.on_error(&RequestId::next());
        assert!(matches!(previews.entries.get(&url), Some(Entry::Pending)));
        let _ = previews.on_error(&request);
        assert!(matches!(previews.entries.get(&url), Some(Entry::Failed)));
    }

    #[test]
    fn image_fetched_once_when_previews_come_on_after_the_answer() {
        let mut previews = Previews::default();
        previews.sync(&[text_item("a", "https://a.example/x")], true);
        let (request, url) = asked(&mut previews).remove(0);
        previews.set_enabled(false);
        let image = MediaRef {
            uri: MxcUri::from("mxc://example.org/pic"),
            source_json: "{}".to_owned(),
        };
        let preview = UrlPreview {
            image: Some(image),
            ..titled(&url, "Page")
        };
        let _ = previews.on_evt(&MediaEvt::UrlPreview {
            request,
            url,
            preview: Some(preview),
        });
        assert!(
            previews
                .take_outbox()
                .iter()
                .all(|command| !matches!(command, Command::Media(MediaCmd::Fetch { .. })))
        );
        previews.set_enabled(true);
        let fetches = previews
            .take_outbox()
            .iter()
            .filter(|command| matches!(command, Command::Media(MediaCmd::Fetch { .. })))
            .count();
        assert_eq!(fetches, 1);
        previews.set_enabled(false);
        previews.set_enabled(true);
        assert!(previews.take_outbox().is_empty());
    }

    #[test]
    fn card_draws_no_picture_while_blurred() {
        let mut previews = Previews::default();
        let url = "https://a.example/x";
        previews
            .images
            .insert(url.to_owned(), ImageView::new(None, (100.0, 100.0), None));
        assert!(previews.card_image(url, false).is_some());
        assert!(previews.card_image(url, true).is_none());
    }

    #[test]
    fn cache_kept_across_rooms_until_full() {
        let mut previews = Previews::default();
        let items = vec![text_item("a", "https://a.example/x")];
        previews.sync(&items, true);
        answer(&mut previews, |url| Some(titled(url, "Page")));
        previews.clear_room();
        previews.sync(&items, true);
        assert!(asked(&mut previews).is_empty());
        assert_eq!(previews.cards(&id("a")).0.len(), 1);
    }

    #[test]
    fn cache_forgets_answered_links_when_full() {
        let mut previews = Previews::default();
        let old: Vec<TimelineItem> = (0..MAX_LINKS)
            .map(|n| text_item(&format!("o{n}"), &format!("https://old.example/{n}")))
            .collect();
        previews.sync(&old, true);
        answer(&mut previews, |url| Some(titled(url, "Page")));
        // The old rows left the timeline: their answers go when the cache is full.
        let fresh = text_item("f", "https://new.example/x");
        previews.sync(std::slice::from_ref(&fresh), true);
        assert_eq!(asked(&mut previews).len(), 1);
        assert_eq!(previews.entries.len(), 1);
    }

    #[test]
    fn cache_keeps_the_answers_of_shown_rows_when_full() {
        let mut previews = Previews::default();
        let shown: Vec<TimelineItem> = (0..MAX_LINKS)
            .map(|n| text_item(&format!("s{n}"), &format!("https://shown.example/{n}")))
            .collect();
        previews.sync(&shown, true);
        answer(&mut previews, |url| Some(titled(url, "Page")));
        let mut all = shown.clone();
        all.push(text_item("f", "https://new.example/x"));
        previews.sync(&all, true);
        // Only the new link is asked: the shown ones are not asked again.
        assert_eq!(asked(&mut previews).len(), 1);
        assert_eq!(previews.cards(&id("s0")).0.len(), 1);
    }

    #[test]
    fn close_hides_the_cards_of_a_message() {
        let mut previews = Previews::default();
        previews.sync(&[text_item("a", "https://a.example/x")], true);
        answer(&mut previews, |url| Some(titled(url, "Page")));
        assert_eq!(previews.cards(&id("a")).0.len(), 1);
        let _ = previews.update(Message::Close(id("a")));
        assert!(previews.cards(&id("a")).0.is_empty());
    }
}

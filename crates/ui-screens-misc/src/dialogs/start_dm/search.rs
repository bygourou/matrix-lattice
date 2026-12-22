use super::*;

/// Whether `term` is a full Matrix ID (`@localpart:server`), by the rule the composer uses for
/// the user IDs of its commands.
pub(super) fn is_user_id(term: &str) -> bool {
    term.starts_with('@') && term.contains(':') && !term.contains(char::is_whitespace)
}

/// The row of a person: the display name, with the user ID under it when there is a name.
pub(super) fn user_entry(user: &UserHit) -> Entry {
    let (name, detail) = match &user.display_name {
        Some(name) => (name.clone(), user.id.as_str().to_owned()),
        None => (user.id.as_str().to_owned(), String::new()),
    };
    Entry {
        id: user.id.clone(),
        name,
        detail,
        avatar: user.avatar.clone(),
    }
}

impl State {
    /// The query, without the spaces around it.
    pub(super) fn term(&self) -> &str {
        self.query.trim()
    }

    /// Stores the new query and starts its pause. The results of the previous query go, the
    /// direct-message pick is dropped, and the answers to it are stale. The people picked to
    /// invite stay picked. A term too short to search starts no pause.
    pub(super) fn set_query(&mut self, query: String) -> Task<Message> {
        self.query = query;
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.users.clear();
        self.picked = None;
        self.unknown.clear();
        self.refresh();
        if self.term().chars().count() < MIN_SEARCH_CHARS {
            return Task::none();
        }
        let generation = self.generation;
        // The sleep is built inside the future so that it only needs a runtime when polled.
        Task::perform(
            async move {
                tokio::time::sleep(DEBOUNCE).await;
                generation
            },
            Message::SearchDue,
        )
    }

    /// Asks the core for the people matching the query, when `generation` is still the latest
    /// one and the term is long enough.
    pub(super) fn send_search(&mut self, generation: u64) {
        if generation != self.generation || self.term().chars().count() < MIN_SEARCH_CHARS {
            return;
        }
        let request = RequestId::next();
        self.outbox.push(Command::Rooms(RoomsCmd::SearchUsers {
            request,
            term: self.term().to_owned(),
            limit: SEARCH_LIMIT,
        }));
        self.search = Search::Waiting(request);
        self.search_failed = false;
    }
}

impl State {
    /// Whether `request` is the one the direct message is opened with.
    pub(super) fn is_opening(&self, request: RequestId) -> bool {
        self.opening
            .as_ref()
            .is_some_and(|opening| opening.request == request)
    }

    /// Whether `request` is a profile lookup the dialog waits for.
    pub(super) fn is_looking(&self, request: RequestId) -> bool {
        self.checking
            .as_ref()
            .is_some_and(|lookups| lookups.asked.iter().any(|(pending, _)| *pending == request))
    }

    /// Records the answer to a profile lookup. When the last one is in, the invite or the direct
    /// message goes on if every profile was found; else the warning lists the people not found.
    pub(super) fn answer_lookup(&mut self, request: RequestId, found: bool) {
        let Some(lookups) = self.checking.as_mut() else {
            return;
        };
        let Some(index) = lookups
            .asked
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, user) = lookups.asked.remove(index);
        if !found {
            lookups.missing.push(user);
        }
        if !lookups.asked.is_empty() {
            return;
        }
        let missing = std::mem::take(&mut lookups.missing);
        self.checking = None;
        if missing.is_empty() {
            self.proceed();
        } else {
            self.unknown = missing;
        }
    }

    /// A profile lookup failed for a reason other than "not found": the people's existence is
    /// unknown, so the lookups stop, nothing is sent, and the error line shows.
    pub(super) fn fail_lookup(&mut self) {
        self.checking = None;
        self.check_failed = true;
    }
}

impl Search {
    /// Whether an answer to `request` is the one awaited (or already applied). Answers to
    /// older requests are stale and do not count.
    pub(super) fn accepts(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) | Self::Answered(latest) if latest == request)
    }

    /// Whether the answer, or the failure, to `request` is awaited.
    pub(super) fn awaits(self, request: RequestId) -> bool {
        matches!(self, Self::Waiting(latest) if latest == request)
    }
}

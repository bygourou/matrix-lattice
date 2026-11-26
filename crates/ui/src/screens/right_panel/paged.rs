use super::*;

/// A paginated list from the server: the rows so far, the token of the next page, and the page
/// in flight. The first page replaces the rows, the next ones are appended. An answer for a
/// request that is not the one awaited is ignored. The rows are a virtualised list: the first
/// page is a `Reset`, the next ones are `Append`s.
#[derive(Debug)]
pub struct Paged<T> {
    /// The page whose answer is awaited.
    pending: Option<Pending>,
    /// The rows so far, in the server's order, on the virtualised list.
    list: ListState<T>,
    /// The token of the next page; `None` at the end of the list.
    next: Option<String>,
    /// At least one page was answered, the empty ones included.
    loaded: bool,
    /// The last page asked failed.
    failed: bool,
}

/// The page awaited: its request, and whether it is the first one (it replaces the rows).
#[derive(Debug, Clone, Copy)]
struct Pending {
    request: RequestId,
    first: bool,
}

impl<T> Default for Paged<T> {
    fn default() -> Self {
        Self {
            pending: None,
            list: ListState::new(Vec::new()),
            next: None,
            loaded: false,
            failed: false,
        }
    }
}

impl<T> Paged<T> {
    /// Starts the list again with its first page, sent as `request`. The rows so far go, and the
    /// answer of any previous request is ignored.
    pub fn open(&mut self, request: RequestId) {
        *self = Self {
            pending: Some(Pending {
                request,
                first: true,
            }),
            ..Self::default()
        };
    }

    /// Starts the first page again as `request`, keeping the rows until its answer replaces them.
    /// The token of the next page is forgotten: the answer brings a new one.
    pub fn reopen(&mut self, request: RequestId) {
        self.pending = Some(Pending {
            request,
            first: true,
        });
        self.next = None;
        self.loaded = false;
        self.failed = false;
    }

    /// Forgets the rows and the requests: the room changed, or the page closed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether the next page can be asked: there is one, and no page is in flight.
    pub fn can_load_more(&self) -> bool {
        self.pending.is_none() && self.next.is_some()
    }

    /// Starts the next page as `request`, from the token of the last answer. Returns the token,
    /// or `None` when no page can be asked.
    pub fn load_more(&mut self, request: RequestId) -> Option<String> {
        if !self.can_load_more() {
            return None;
        }
        self.pending = Some(Pending {
            request,
            first: false,
        });
        self.failed = false;
        self.next.clone()
    }

    /// Takes the answer to `request`: its rows and the token of the next page. Returns whether
    /// the answer was the one awaited.
    pub fn answer(&mut self, request: RequestId, rows: Vec<T>, next: Option<String>) -> bool {
        let Some(pending) = self.take_pending(request) else {
            return false;
        };
        let diff = if pending.first {
            ListDiff::Reset(rows)
        } else {
            ListDiff::Append(rows)
        };
        self.list.apply_diff(diff);
        self.next = next;
        self.loaded = true;
        self.failed = false;
        true
    }

    /// Takes the failure of `request` when it is the one awaited. Returns whether it was.
    pub fn fail(&mut self, request: RequestId) -> bool {
        if self.take_pending(request).is_none() {
            return false;
        }
        self.failed = true;
        true
    }

    /// Replaces the rows `edit` changes: it returns the new row, or `None` to keep the row. Each
    /// change is a `Set` on the list, so the other rows stay as they are.
    pub fn update_rows(&mut self, mut edit: impl FnMut(&T) -> Option<T>) {
        let changes: Vec<(usize, T)> = self
            .list
            .items()
            .iter()
            .enumerate()
            .filter_map(|(index, row)| edit(row).map(|value| (index, value)))
            .collect();
        for (index, value) in changes {
            self.list.apply_diff(ListDiff::Set { index, value });
        }
    }

    /// Clears the page in flight when it is `request`.
    fn take_pending(&mut self, request: RequestId) -> Option<Pending> {
        match self.pending {
            Some(pending) if pending.request == request => {
                self.pending = None;
                Some(pending)
            }
            _ => None,
        }
    }

    /// The rows so far.
    pub fn rows(&self) -> &[T] {
        self.list.items()
    }

    /// The virtualised list of the rows, for the view.
    pub fn state(&self) -> &ListState<T> {
        &self.list
    }

    /// Handles a message of the rows' list (scroll, measures).
    pub fn update(&mut self, message: virtual_list::Message) -> Task<virtual_list::Message> {
        self.list.update(message)
    }

    /// Whether a page is in flight.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Whether at least one page was answered.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// Whether the last page asked failed.
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Whether the server has more pages.
    pub fn has_next(&self) -> bool {
        self.next.is_some()
    }
}

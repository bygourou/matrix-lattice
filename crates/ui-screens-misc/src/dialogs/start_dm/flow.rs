use super::search::{is_user_id, user_entry};
use super::*;

impl State {
    /// Go: when allowed, looks up the profiles first if the switch is on, else goes on at once.
    pub(super) fn go(&mut self) {
        if !self.can_go() {
            return;
        }
        self.check_failed = false;
        if !self.prompt_unknown {
            self.proceed();
            return;
        }
        let people: Vec<UserId> = match &self.mode {
            Mode::Direct => self.picked.iter().cloned().collect(),
            Mode::Invite(_) => self.picks.iter().map(|pick| pick.id.clone()).collect(),
        };
        self.look_up(people);
    }

    /// Asks the core for the profile of each person; the answers come back to `on_event`.
    pub(super) fn look_up(&mut self, people: Vec<UserId>) {
        if people.is_empty() {
            return;
        }
        let asked: Vec<(RequestId, UserId)> = people
            .into_iter()
            .map(|user| {
                let request = RequestId::next();
                self.outbox.push(Command::Rooms(RoomsCmd::GetUserProfile {
                    request,
                    user: user.clone(),
                }));
                (request, user)
            })
            .collect();
        let now = Instant::now();
        self.checking = Some(Lookups {
            asked,
            missing: Vec::new(),
            started: now,
            now,
        });
    }

    /// Goes on with the Go: the invites of the people picked, or the direct message with the
    /// person picked.
    pub(super) fn proceed(&mut self) {
        if matches!(self.mode, Mode::Invite(_)) {
            self.send_invites();
            return;
        }
        let Some(user) = self.picked.clone() else {
            return;
        };
        let request = RequestId::next();
        let now = Instant::now();
        self.opening = Some(Opening {
            request,
            started: now,
            now,
        });
        self.failed = false;
        self.outbox
            .push(Command::Rooms(RoomsCmd::CreateDm { request, user }));
    }

    /// Recomputes the rows from the query and the last answer.
    pub(super) fn refresh(&mut self) {
        let mut rows = Vec::new();
        if is_user_id(self.term()) {
            let typed = UserId::from(self.term());
            if !self.users.iter().any(|user| user.id == typed) {
                rows.push(Entry {
                    name: typed.as_str().to_owned(),
                    detail: String::new(),
                    avatar: None,
                    id: typed,
                });
            }
        }
        rows.extend(self.users.iter().map(user_entry));
        self.rows = rows;
    }

    /// Clears the fields and closes the dialog. The outcome is left alone. The generation moves
    /// on, so that the pause of a query typed before is stale. Back to direct-message mode.
    pub(super) fn reset(&mut self) {
        self.open = false;
        self.query.clear();
        self.generation = self.generation.wrapping_add(1);
        self.search = Search::Idle;
        self.search_failed = false;
        self.rows.clear();
        self.users.clear();
        self.picked = None;
        self.picks.clear();
        self.mode = Mode::Direct;
        self.opening = None;
        self.failed = false;
        self.checking = None;
        self.unknown.clear();
        self.check_failed = false;
    }
}

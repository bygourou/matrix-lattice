use super::*;

impl State {
    /// Whether `request` is an invite the dialog waits for.
    pub(super) fn awaits_invite(&self, request: RequestId) -> bool {
        matches!(&self.mode, Mode::Invite(invite)
            if invite.waiting.iter().any(|(pending, _)| *pending == request))
    }

    /// Picks a person: direct mode picks the one person; invite mode toggles the person in the
    /// list of people to invite. The people already in the room cannot be picked.
    pub(super) fn pick(&mut self, user: UserId) {
        match &self.mode {
            Mode::Direct => self.picked = Some(user),
            Mode::Invite(invite) => {
                if invite.presence(&user).is_some() {
                    return;
                }
                match self.picks.iter().position(|pick| pick.id == user) {
                    Some(index) => {
                        self.picks.remove(index);
                    }
                    None => {
                        let Some(entry) = self.rows.iter().find(|entry| entry.id == user) else {
                            return;
                        };
                        self.picks.push(entry.clone());
                    }
                }
            }
        }
    }

    /// Removes the pick of `user` (the × of its chip). Only in invite mode, and not while the
    /// invites are sent.
    pub(super) fn unpick(&mut self, user: &UserId) {
        if self.busy() || !matches!(self.mode, Mode::Invite(_)) {
            return;
        }
        self.picks.retain(|pick| pick.id != *user);
    }

    /// Whether the row of `user` shows it as picked.
    pub(super) fn is_picked(&self, user: &UserId) -> bool {
        match self.mode {
            Mode::Direct => self.picked.as_ref() == Some(user),
            Mode::Invite(_) => self.picks.iter().any(|pick| pick.id == *user),
        }
    }

    /// The status of `user` in the room, in invite mode.
    pub(super) fn presence(&self, user: &UserId) -> Option<Presence> {
        match &self.mode {
            Mode::Direct => None,
            Mode::Invite(invite) => invite.presence(user),
        }
    }

    /// Queues one invite per person picked. The picks stay until their invite is answered.
    pub(super) fn send_invites(&mut self) {
        let Mode::Invite(invite) = &mut self.mode else {
            return;
        };
        invite.refused.clear();
        for pick in &self.picks {
            let request = RequestId::next();
            self.outbox.push(Command::Rooms(RoomsCmd::InviteUser {
                request,
                room: invite.room.clone(),
                user: pick.id.clone(),
                reason: None,
            }));
            invite.waiting.push((request, pick.id.clone()));
        }
    }

    /// Records the answer to an invite: an accepted one leaves the picks, a refused one is
    /// listed. When the last answer of the batch is in, the dialog ends or stays open.
    pub(super) fn answer_invite(&mut self, request: RequestId, accepted: bool) {
        let Mode::Invite(invite) = &mut self.mode else {
            return;
        };
        let Some(index) = invite
            .waiting
            .iter()
            .position(|(pending, _)| *pending == request)
        else {
            return;
        };
        let (_, user) = invite.waiting.remove(index);
        if accepted {
            invite.sent += 1;
            self.picks.retain(|pick| pick.id != user);
        } else {
            invite.refused.push(user);
        }
        if invite.waiting.is_empty() {
            self.end_invites();
        }
    }

    /// Every invite of the batch is answered. Without refusals the dialog ends with the count;
    /// with some, it stays open, the picks left are the refused people.
    pub(super) fn end_invites(&mut self) {
        let Mode::Invite(invite) = &self.mode else {
            return;
        };
        if invite.refused.is_empty() {
            let sent = invite.sent;
            self.reset();
            self.outcome = Some(Outcome::Invited(sent));
        } else {
            self.picks.retain(|pick| invite.refused.contains(&pick.id));
        }
    }

    /// The invites that were not sent (no core connected): they count as refused.
    pub(super) fn refuse_waiting(&mut self) {
        if let Mode::Invite(invite) = &mut self.mode {
            let pending = std::mem::take(&mut invite.waiting);
            invite
                .refused
                .extend(pending.into_iter().map(|(_, user)| user));
        }
        self.end_invites();
    }
}

impl State {
    /// Whether invites are asked and not answered yet.
    pub(super) fn inviting(&self) -> bool {
        matches!(&self.mode, Mode::Invite(invite) if !invite.waiting.is_empty())
    }
}

impl Presence {
    /// The status line of the row.
    pub(super) fn label(self) -> String {
        match self {
            Self::InRoom => t!("w11-invite-in-room"),
            Self::Invited => t!("w11-invite-invited"),
        }
    }
}

impl Invite {
    /// The invite of `room`, with the members already there.
    pub(super) fn new(room: RoomId, room_name: String, members: &[Member]) -> Self {
        let present = members
            .iter()
            .filter_map(|member| match member.state {
                MemberState::Joined => Some((member.id.clone(), Presence::InRoom)),
                MemberState::Invited => Some((member.id.clone(), Presence::Invited)),
                _ => None,
            })
            .collect();
        Self {
            room,
            room_name,
            present,
            waiting: Vec::new(),
            sent: 0,
            refused: Vec::new(),
        }
    }

    /// The status of `user` in the room, if they are there or invited.
    fn presence(&self, user: &UserId) -> Option<Presence> {
        self.present
            .iter()
            .find(|(id, _)| id == user)
            .map(|(_, presence)| *presence)
    }
}

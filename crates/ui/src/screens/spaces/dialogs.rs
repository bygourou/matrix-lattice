use super::*;

/// The step of the create form: the access, then the details, then the first rooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Access,
    Details,
    Rooms,
}

/// The form to create a space, as the user filled it.
#[derive(Debug)]
pub(super) struct CreateSpace {
    /// The step shown.
    pub(super) step: Step,
    /// The name, as typed (trimmed when sent).
    pub(super) name: String,
    /// The description, as typed (trimmed when sent; empty means none).
    pub(super) topic: String,
    /// The access chosen. Private by default.
    pub(super) access: RoomAccess,
    /// The address of a public space, as shown and typed: `#local:server` (see [`address`]). It
    /// follows the name until the user edits it. The local part is what is sent.
    pub(super) alias: String,
    /// The user edited the address by hand: the name no longer changes it.
    pub(super) alias_edited: bool,
    /// The names of the first rooms, as typed (blank names are skipped when sent). Prefilled
    /// with General and Random, as Element does.
    pub(super) rooms: [String; ROOM_COUNT],
    /// Whether the last create failed: the form stays filled.
    pub(super) failed: bool,
    /// Next was pressed on the details with no name: the name field shows why it is missing.
    /// Cleared when the name is typed again.
    pub(super) name_missing: bool,
}

/// How many first rooms the form offers.
pub(super) const ROOM_COUNT: usize = 3;

impl Default for CreateSpace {
    fn default() -> Self {
        Self {
            step: Step::Access,
            name: String::new(),
            topic: String::new(),
            access: RoomAccess::Private,
            alias: String::new(),
            alias_edited: false,
            rooms: [
                t!("w11-spaces-create-room-general"),
                t!("w11-spaces-create-room-random"),
                String::new(),
            ],
            failed: false,
            name_missing: false,
        }
    }
}

impl CreateSpace {
    /// Whether the name is given, and the address too when the space is public.
    pub(super) fn details_valid(&self) -> bool {
        !self.name.trim().is_empty()
            && (self.access == RoomAccess::Private || !address_local(&self.alias).is_empty())
    }
}

/// A room of the picker: a joined room or space that is not in the explored space yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Candidate {
    /// The room.
    pub(super) id: RoomId,
    /// Its display name.
    pub(super) name: String,
    /// The name lowercased: the sort and filter key, computed once.
    pub(super) key: String,
    /// The label of the checkbox (the name, and a Space tag for a space), computed once.
    pub(super) label: String,
    /// The room is a space.
    pub(super) is_space: bool,
    /// The room is a direct message: the picker lists them under their own heading.
    pub(super) is_dm: bool,
}

/// The picker of the rooms to add to the explored space.
#[derive(Debug)]
pub(super) struct AddExisting {
    /// The rooms that can be added, sorted by key.
    pub(super) candidates: Vec<Candidate>,
    /// The indices in `candidates` of the rooms the filter lets through, in their order. Set
    /// again when the filter or the candidates change (see [`AddExisting::refilter`]), so the
    /// view only iterates them.
    pub(super) shown: Vec<usize>,
    /// The text the names are filtered with (case-insensitive).
    pub(super) filter: String,
    /// The rooms ticked.
    pub(super) selected: HashSet<RoomId>,
    /// The add requests sent and not answered yet, with their room.
    pub(super) sending: HashMap<RequestId, RoomId>,
    /// Whether an add of the last batch failed: the failed rooms stay selected.
    pub(super) failed: bool,
    /// Whether an add of the last batch succeeded: the hierarchy is then refreshed.
    pub(super) added: bool,
}

impl AddExisting {
    /// The candidates the filter lets through, in their order.
    pub(super) fn matching(&self) -> impl Iterator<Item = &Candidate> {
        self.shown.iter().filter_map(|&at| self.candidates.get(at))
    }

    /// Sets `shown` from the filter: the candidates whose key contains the lowercased filter.
    pub(super) fn refilter(&mut self) {
        let filter = self.filter.to_lowercase();
        self.shown = self
            .candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.key.contains(&filter))
            .map(|(at, _)| at)
            .collect();
    }
}

impl State {
    /// The leave confirmation of the space whose leave waits, as a dialog for the app to lay
    /// over the window: the rail is too narrow to hold it. `None` when no leave waits.
    pub fn leave_dialog(&self) -> Option<modal::Dialog<'_, app::Message>> {
        let space = self.confirm_leave.as_ref()?;
        let name = self
            .index
            .get(space)
            .and_then(|&at| self.spaces.get(at))
            .map_or_else(|| space.as_str().to_owned(), |space| space.name.clone());
        // Leaving a space leaves only the space (one `Leave`): its rooms stay joined. The
        // dialog says so, as Element's "Don't leave any rooms" choice does.
        let question = iced::widget::column![
            iced::widget::text(t!(
                "w6-spaces-leave-confirm",
                name = streamer::name(&name).into_owned()
            )),
            iced::widget::text(t!("rel-fix-leave-space-keeps-rooms")),
        ]
        .spacing(crate::theme::active().space.x2);
        Some(
            modal::Dialog::new(t!("w6-spaces-leave"), question)
                .secondary(
                    t!("w6-spaces-cancel"),
                    Some(app::Message::Spaces(Message::CancelLeave)),
                )
                .primary(
                    t!("w6-spaces-leave-action"),
                    Some(app::Message::Spaces(Message::ConfirmLeave)),
                )
                .destructive_primary(true),
        )
    }
}

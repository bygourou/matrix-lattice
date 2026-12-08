//! Poll tiles (W11, F33b): the question, the answers with their votes, and the user's own
//! choice. A click on an answer sends the new choice to the core. The choice shows at once
//! (pending), and its counts move with it, until the poll shows it or the core answers with an
//! error. An undisclosed poll
//! shows no count at all until it ends; an ended poll highlights its winner(s).

use crate::theme::fonts::text;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::{column, container, progress_bar, row};
use iced::{Alignment, Background, Border, Element, Length, Padding, Theme};
use lattice_core::api::RequestId;
use lattice_core::api::timeline::{EventKey, Poll, PollAnswer, PollKind};

use crate::t;
use crate::theme::Tokens;
use crate::widgets::button;
use crate::widgets::icon::{Icon, icon};
use crate::widgets::rich_text::emoji;

/// Width of the slot of an answer's count, right-aligned, in logical pixels.
const COUNT_SLOT: f32 = 32.0;

/// A vote sent and not yet shown by the poll.
#[derive(Debug, Clone)]
pub struct Pending {
    /// The request of the `VotePoll` command.
    pub request: RequestId,
    /// The choice sent: the answers the user picked.
    pub answers: Vec<String>,
}

/// Poll messages.
#[derive(Debug, Clone)]
pub enum Message {
    /// The user made the choice `answers` in the poll `poll`.
    Vote {
        /// The poll (`EventKey::Remote`).
        poll: EventKey,
        /// The new choice sent to the core.
        answers: Vec<String>,
    },
}

/// The choice the user makes by clicking the answer `id` while the choice is `current`: with
/// one answer allowed, the clicked answer (none when it is the one already picked); otherwise
/// the answer toggled. `None` when the poll is ended, when `id` is not one of its answers, or
/// when the choice would go over `max_selections`.
pub fn next_selection(poll: &Poll, current: &[String], id: &str) -> Option<Vec<String>> {
    if poll.ended || !poll.answers.iter().any(|answer| answer.id == id) {
        return None;
    }
    if poll.max_selections <= 1 {
        if current.iter().any(|picked| picked == id) {
            return None;
        }
        return Some(vec![id.to_owned()]);
    }
    if current.iter().any(|picked| picked == id) {
        return Some(
            current
                .iter()
                .filter(|picked| picked.as_str() != id)
                .cloned()
                .collect(),
        );
    }
    if (current.len() as u64) < poll.max_selections {
        let mut answers = current.to_vec();
        answers.push(id.to_owned());
        return Some(answers);
    }
    None
}

/// Whether the choices `a` and `b` are the same answers, in any order.
pub fn same_choice(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|answer| b.contains(answer))
}

/// The choice the tile shows: the pending vote if there is one, else the user's own choice in
/// the poll.
pub fn shown_choice<'a>(poll: &'a Poll, pending: Option<&'a Pending>) -> &'a [String] {
    match pending {
        Some(pending) => &pending.answers,
        None => &poll.own_votes,
    }
}

/// The counts the tile shows for `poll` and its number of voters: the server's, moved by the
/// pending vote. The user's own answers leave their counts, the pending answers join theirs, and
/// the user is a voter while they have a choice. Only where the results are shown (a disclosed
/// poll, or an ended one) is anything moved, and an ended poll shows the server's counts. A
/// count never goes below 0.
pub fn shown_counts(poll: &Poll, pending: Option<&Pending>) -> (Vec<u64>, u64) {
    let server: Vec<u64> = poll.answers.iter().map(|answer| answer.votes).collect();
    let counted = poll.kind == PollKind::Disclosed;
    let Some(pending) = pending.filter(|_| counted && !poll.ended) else {
        return (server, poll.total_votes);
    };
    let counts = poll
        .answers
        .iter()
        .zip(server)
        .map(|(answer, votes)| {
            let mut votes = votes;
            if poll.own_votes.contains(&answer.id) {
                votes = votes.saturating_sub(1);
            }
            if pending.answers.contains(&answer.id) {
                votes += 1;
            }
            votes
        })
        .collect();
    let had_vote = u64::from(!poll.own_votes.is_empty());
    let has_vote = u64::from(!pending.answers.is_empty());
    let total = poll.total_votes.saturating_sub(had_vote) + has_vote;
    (counts, total)
}

/// Whether `answer` is a winner of `poll`: the poll has ended with votes, and the answer has the
/// most votes (every answer tied at the top is a winner).
pub fn is_winner(poll: &Poll, answer: &PollAnswer) -> bool {
    let top = poll.answers.iter().map(|a| a.votes).max().unwrap_or(0);
    poll.ended && poll.total_votes > 0 && answer.votes > 0 && answer.votes == top
}

/// The hint under the question: how many answers the user may pick, for a poll that allows more
/// than one. Once `choice` holds the maximum, the hint says why the other answers are off. `None`
/// for a single-choice poll, and once the poll has ended.
pub fn select_many_hint(poll: &Poll, choice: &[String]) -> Option<String> {
    if poll.max_selections <= 1 || poll.ended {
        return None;
    }
    if choice.len() as u64 >= poll.max_selections {
        return Some(t!("w11-poll-max-reached", count = poll.max_selections));
    }
    Some(t!("w11-poll-select-many", count = poll.max_selections))
}

/// A picked answer: a filled accent box with a check mark, so the user's choice reads as chosen
/// (the picked answer of a single-choice poll takes no vote when clicked again, and must not look
/// disabled). `press` is `None` when the click would take nothing.
fn picked_answer<'a>(label: &str, press: Option<Message>, tokens: &Tokens) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let ink = colors.text_primary;
    let surface = colors.bg_accent_subtle;
    let hovered = colors.bg_accent_hovered;
    let edge = colors.border_accent_primary;
    let radius = tokens.radius.md;
    let content = row![
        icon(
            Icon::Check,
            tokens.font.size_body_md,
            colors.icon_accent_primary
        ),
        emoji::text(label).size(tokens.font.size_body_md).color(ink),
    ]
    .spacing(tokens.space.x2)
    .align_y(Alignment::Center);
    let content = container(content)
        .height(Length::Fill)
        .align_y(Vertical::Center);
    iced::widget::button(content)
        .width(Length::Shrink)
        .height(button::MEDIUM)
        .padding([0.0, tokens.space.x4])
        .on_press_maybe(press)
        .style(move |_: &Theme, status| {
            let background = match status {
                iced::widget::button::Status::Hovered => hovered,
                _ => surface,
            };
            iced::widget::button::Style {
                background: Some(Background::Color(background)),
                text_color: ink,
                border: Border {
                    color: edge,
                    width: 1.0,
                    radius: radius.into(),
                },
                ..iced::widget::button::Style::default()
            }
        })
        .into()
}

/// The marker under the question of a poll that was edited after it was sent.
pub fn edited_marker(poll: &Poll) -> Option<String> {
    poll.edited.then(|| t!("w6-deco-edited"))
}

/// Renders the poll `poll` sent as `key`. Each answer is a button: the picked ones are
/// highlighted, and a click sends the new choice. The votes show when the poll is disclosed or
/// ended; before that the footer says how the results come. A local echo, or an ended poll, takes
/// no vote.
pub fn view<'a>(
    poll: &'a Poll,
    key: &'a EventKey,
    pending: Option<&'a Pending>,
    tokens: &Tokens,
) -> Element<'a, Message> {
    let colors = &tokens.colors;
    let choice = shown_choice(poll, pending);
    let counted = poll.kind == PollKind::Disclosed || poll.ended;
    let (counts, total) = shown_counts(poll, pending);

    let mut lines = column![
        emoji::text(&poll.question)
            .size(tokens.font.size_body_md)
            .color(colors.text_primary)
    ]
    .spacing(tokens.space.x2)
    .width(Length::Fill)
    // The counts keep a gap to the edge of the timeline.
    .padding(Padding {
        right: tokens.space.x2,
        ..Padding::ZERO
    });
    if let Some(marker) = edited_marker(poll) {
        lines = lines.push(
            text(marker)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    if let Some(hint) = select_many_hint(poll, choice) {
        lines = lines.push(
            text(hint)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        );
    }
    for (answer, votes) in poll.answers.iter().zip(counts) {
        let picked = choice.contains(&answer.id);
        let press = match key {
            EventKey::Remote(_) => {
                next_selection(poll, choice, &answer.id).map(|answers| Message::Vote {
                    poll: key.clone(),
                    answers,
                })
            }
            EventKey::Local(_) => None,
        };
        let option: Element<'a, Message> = if picked {
            picked_answer(&answer.text, press, tokens)
        } else {
            button::user_secondary(&answer.text, press).into()
        };
        let mut block = column![option].spacing(tokens.space.x1).width(Length::Fill);
        if counted {
            let share = if total == 0 {
                0.0
            } else {
                (votes as f32 / total as f32).min(1.0)
            };
            let bar = progress_bar(0.0..=1.0, share)
                .length(Length::Fill)
                .girth(4.0);
            block = block.push(
                // The count sits in a fixed slot: the bar takes the width left by the slot, so
                // the count stays inside the tile.
                row![
                    bar,
                    container(
                        text(votes.to_string())
                            .size(tokens.font.size_body_sm)
                            .color(colors.text_secondary),
                    )
                    .width(Length::Fixed(COUNT_SLOT))
                    .align_x(Horizontal::Right),
                ]
                .spacing(tokens.space.x2)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            );
        }
        if is_winner(poll, answer) {
            block = block.push(
                text(t!("w11-poll-winner"))
                    .size(tokens.font.size_body_sm)
                    .color(colors.text_success_primary),
            );
            let surface = colors.bg_accent_subtle;
            let radius = tokens.radius.sm;
            let padding = tokens.space.x2;
            lines = lines.push(container(block).padding(padding).width(Length::Fill).style(
                move |_: &Theme| container::Style {
                    background: Some(Background::Color(surface)),
                    border: Border {
                        radius: radius.into(),
                        ..Border::default()
                    },
                    ..container::Style::default()
                },
            ));
        } else {
            lines = lines.push(block);
        }
    }

    let footer = footer_text(poll, total, choice.is_empty());
    lines
        .push(
            text(footer)
                .size(tokens.font.size_body_sm)
                .color(colors.text_secondary),
        )
        .into()
}

/// The line under the answers: the results so far (`votes` voters), or how they will be shown. An
/// undisclosed poll that is not ended shows no count, before or after the user voted.
fn footer_text(poll: &Poll, votes: u64, not_voted: bool) -> String {
    if poll.ended {
        t!("w11-poll-footer-final", count = votes)
    } else if poll.kind == PollKind::Disclosed {
        t!("w11-poll-footer-based", count = votes)
    } else if not_voted {
        t!("w11-poll-footer-choose")
    } else {
        t!("w11-poll-footer-hidden")
    }
}

#[cfg(test)]
mod tests {
    use lattice_core::api::timeline::PollAnswer;

    use super::*;

    fn poll(max_selections: u64, ended: bool) -> Poll {
        let answer = |id: &str| PollAnswer {
            id: id.to_owned(),
            text: format!("answer {id}"),
            votes: 0,
        };
        Poll {
            question: "Lunch?".to_owned(),
            kind: PollKind::Disclosed,
            max_selections,
            answers: vec![answer("a"), answer("b"), answer("c")],
            total_votes: 0,
            own_votes: Vec::new(),
            ended,
            edited: false,
        }
    }

    fn picked(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    /// A poll with answers `a`, `b`, `c` of the given `votes`, and `total` voters.
    fn counted(votes: [u64; 3], total: u64, ended: bool) -> Poll {
        let mut poll = poll(1, ended);
        for (answer, count) in poll.answers.iter_mut().zip(votes) {
            answer.votes = count;
        }
        poll.total_votes = total;
        poll
    }

    #[test]
    fn single_choice_replaces_the_answer() {
        let poll = poll(1, false);
        assert_eq!(
            next_selection(&poll, &picked(&["a"]), "b"),
            Some(picked(&["b"]))
        );
        assert_eq!(next_selection(&poll, &[], "c"), Some(picked(&["c"])));
    }

    #[test]
    fn single_choice_reclick_takes_no_vote() {
        let poll = poll(1, false);
        assert_eq!(next_selection(&poll, &picked(&["a"]), "a"), None);
    }

    #[test]
    fn multiple_choice_toggles_within_the_maximum() {
        let poll = poll(2, false);
        assert_eq!(
            next_selection(&poll, &picked(&["a"]), "b"),
            Some(picked(&["a", "b"]))
        );
        assert_eq!(next_selection(&poll, &picked(&["a", "b"]), "c"), None);
        assert_eq!(
            next_selection(&poll, &picked(&["a", "b"]), "a"),
            Some(picked(&["b"]))
        );
    }

    #[test]
    fn ended_poll_takes_no_vote() {
        let poll = poll(1, true);
        assert_eq!(next_selection(&poll, &[], "a"), None);
    }

    #[test]
    fn unknown_answer_takes_no_vote() {
        let poll = poll(1, false);
        assert_eq!(next_selection(&poll, &[], "zzz"), None);
    }

    #[test]
    fn shown_choice_prefers_the_pending_vote() {
        let mut poll = poll(1, false);
        poll.own_votes = picked(&["a"]);
        assert_eq!(shown_choice(&poll, None), picked(&["a"]).as_slice());
        let pending = Pending {
            request: RequestId::next(),
            answers: picked(&["c"]),
        };
        assert_eq!(
            shown_choice(&poll, Some(&pending)),
            picked(&["c"]).as_slice()
        );
    }

    #[test]
    fn same_choice_ignores_the_order() {
        assert!(same_choice(&picked(&["a", "b"]), &picked(&["b", "a"])));
        assert!(!same_choice(&picked(&["a"]), &picked(&["a", "b"])));
        assert!(!same_choice(&picked(&["a"]), &picked(&["b"])));
        assert!(same_choice(&[], &[]));
    }

    #[test]
    fn ended_poll_highlights_every_tied_winner() {
        let poll = counted([2, 2, 1], 3, true);
        let winners: Vec<bool> = poll
            .answers
            .iter()
            .map(|answer| is_winner(&poll, answer))
            .collect();
        assert_eq!(winners, vec![true, true, false]);
    }

    #[test]
    fn no_winner_while_open_or_without_votes() {
        let open = counted([2, 2, 1], 3, false);
        assert!(open.answers.iter().all(|answer| !is_winner(&open, answer)));
        let empty = counted([0, 0, 0], 0, true);
        assert!(
            empty
                .answers
                .iter()
                .all(|answer| !is_winner(&empty, answer))
        );
    }

    #[test]
    fn edited_poll_shows_the_edited_marker() {
        let mut edited = poll(1, false);
        edited.edited = true;
        assert_eq!(edited_marker(&edited), Some(t!("w6-deco-edited")));
        assert_eq!(edited_marker(&poll(1, false)), None);
    }

    #[test]
    fn select_many_hint_only_for_multi_choice_open_polls() {
        assert_eq!(select_many_hint(&poll(1, false), &[]), None);
        assert_eq!(select_many_hint(&poll(2, true), &[]), None);
        assert_eq!(
            select_many_hint(&poll(3, false), &picked(&["a"])),
            Some(t!("w11-poll-select-many", count = 3u64))
        );
    }

    #[test]
    fn select_many_hint_says_why_the_other_answers_are_off() {
        assert_eq!(
            select_many_hint(&poll(2, false), &picked(&["a", "b"])),
            Some(t!("w11-poll-max-reached", count = 2u64))
        );
        assert_eq!(
            select_many_hint(&poll(2, false), &picked(&["a"])),
            Some(t!("w11-poll-select-many", count = 2u64))
        );
    }

    #[test]
    fn undisclosed_footer_shows_no_count_before_or_after_voting() {
        let mut poll = counted([2, 1, 0], 3, false);
        poll.kind = PollKind::Undisclosed;
        let before = footer_text(&poll, poll.total_votes, true);
        let after = footer_text(&poll, poll.total_votes, false);
        assert_eq!(before, t!("w11-poll-footer-choose"));
        assert_eq!(after, t!("w11-poll-footer-hidden"));
        assert!(!before.chars().any(|c| c.is_ascii_digit()), "{before}");
        assert!(!after.chars().any(|c| c.is_ascii_digit()), "{after}");
    }

    #[test]
    fn disclosed_and_ended_footers_show_the_count() {
        let disclosed = counted([2, 1, 0], 3, false);
        assert_eq!(
            footer_text(&disclosed, 3, true),
            t!("w11-poll-footer-based", count = 3u64)
        );
        let ended = counted([2, 1, 0], 3, true);
        assert_eq!(
            footer_text(&ended, 3, false),
            t!("w11-poll-footer-final", count = 3u64)
        );
    }

    /// The user's pending choice `answers` on `poll`.
    fn pending(answers: &[&str]) -> Pending {
        Pending {
            request: RequestId::next(),
            answers: picked(answers),
        }
    }

    #[test]
    fn pending_vote_moves_count() {
        let mut poll = counted([2, 1, 0], 3, false);
        poll.own_votes = picked(&["a"]);
        let (counts, total) = shown_counts(&poll, Some(&pending(&["b"])));
        assert_eq!(counts, vec![1, 2, 0]);
        assert_eq!(total, 3);
    }

    #[test]
    fn pending_first_vote_adds_a_voter() {
        let poll = counted([2, 1, 0], 3, false);
        let (counts, total) = shown_counts(&poll, Some(&pending(&["c"])));
        assert_eq!(counts, vec![2, 1, 1]);
        assert_eq!(total, 4);
    }

    #[test]
    fn pending_vote_withdraw_lowers_count() {
        let mut poll = counted([2, 1, 0], 3, false);
        poll.own_votes = picked(&["a"]);
        let (counts, total) = shown_counts(&poll, Some(&pending(&[])));
        assert_eq!(counts, vec![1, 1, 0]);
        assert_eq!(total, 2);
    }

    #[test]
    fn shown_counts_never_go_below_zero() {
        let mut poll = counted([0, 0, 0], 0, false);
        poll.own_votes = picked(&["a"]);
        let (counts, total) = shown_counts(&poll, Some(&pending(&[])));
        assert_eq!(counts, vec![0, 0, 0]);
        assert_eq!(total, 0);
    }

    #[test]
    fn shown_counts_keep_the_server_values_when_not_shown() {
        let mut undisclosed = counted([2, 1, 0], 3, false);
        undisclosed.kind = PollKind::Undisclosed;
        undisclosed.own_votes = picked(&["a"]);
        assert_eq!(
            shown_counts(&undisclosed, Some(&pending(&["b"]))),
            (vec![2, 1, 0], 3)
        );
        let mut ended = counted([2, 1, 0], 3, true);
        ended.own_votes = picked(&["a"]);
        assert_eq!(
            shown_counts(&ended, Some(&pending(&["b"]))),
            (vec![2, 1, 0], 3)
        );
    }
}

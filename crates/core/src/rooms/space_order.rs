//! 2.14d Spaces: order. Root spaces sort by their MSC3230 order, the room account data
//! `org.matrix.msc3230.space_order` (`{ "order": "<string>" }`), as element-web does. A move
//! writes the orders of the spaces whose order must change, computed by
//! `reorder_lexicographically`, a port of element-web's `stringOrderField.ts`. An order is a
//! string over the printable ASCII alphabet, read as a number in base 95.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use matrix_sdk::Room;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::events::RoomAccountDataEventType;
use matrix_sdk::ruma::serde::Raw;
use serde_json::Value;
use tokio::sync::watch;

/// Room account data event that holds a root space's order.
pub(super) const SPACE_ORDER_EVENT: &str = "org.matrix.msc3230.space_order";
/// Longest valid order, in characters.
pub(super) const MAX_ORDER_LEN: usize = 50;

/// The first character of the alphabet, the zero digit (0x20, a space).
const FIRST: u8 = 0x20;
/// The last character of the alphabet (0x7E, `~`).
const LAST: u8 = 0x7E;
/// Number of characters in the alphabet, the base of the numbers.
const BASE: u64 = (LAST - FIRST) as u64 + 1;

/// Whether `order` is valid (`validOrder`): at most 50 characters, all printable ASCII.
pub(super) fn is_valid(order: &str) -> bool {
    order.chars().count() <= MAX_ORDER_LEN
        && order.bytes().all(|byte| (FIRST..=LAST).contains(&byte))
}

/// The order in `content` (`{ "order": ... }`), when it is valid.
pub(super) fn order_of(content: &Value) -> Option<String> {
    content
        .get("order")
        .and_then(Value::as_str)
        .filter(|order| is_valid(order))
        .map(str::to_owned)
}

/// The valid order of `room` in our room account data, as the store holds it.
pub(super) async fn stored_order(room: &Room) -> Option<String> {
    let raw = room
        .account_data(RoomAccountDataEventType::from(SPACE_ORDER_EVENT))
        .await
        .ok()??;
    let content = raw.get_field::<Value>("content").ok()??;
    order_of(&content)
}

/// Whether `events` (room account data of a room update) hold a space order event.
pub(super) fn carries_order<T>(events: &[Raw<T>]) -> bool {
    events.iter().any(|raw| {
        raw.get_field::<String>("type").ok().flatten().as_deref() == Some(SPACE_ORDER_EVENT)
    })
}

/// The root space orders this session wrote, shown until the server holds the same value
/// (element-web's `spaceOrderLocalEchoMap`). Every change wakes the spaces list producer.
#[derive(Debug)]
pub struct OrderEcho {
    /// Space -> the order we wrote.
    pending: Mutex<HashMap<OwnedRoomId, String>>,
    /// Bumped on every change, so that the spaces list is sent again.
    changed: watch::Sender<()>,
}

impl Default for OrderEcho {
    fn default() -> Self {
        Self {
            pending: Mutex::new(HashMap::new()),
            changed: watch::Sender::new(()),
        }
    }
}

impl OrderEcho {
    /// Records a local write of `order` for `space`.
    pub(super) fn set(&self, space: &OwnedRoomId, order: &str) {
        self.lock().insert(space.clone(), order.to_owned());
        self.changed.send_replace(());
    }

    /// Drops the echo of `order` for `space` after a failed write; a newer echo stays. Wakes the
    /// producer either way, so that the list is sent again with what the server holds.
    pub(super) fn forget(&self, space: &OwnedRoomId, order: &str) {
        let mut pending = self.lock();
        if pending.get(space).is_some_and(|echo| echo == order) {
            pending.remove(space);
        }
        drop(pending);
        self.changed.send_replace(());
    }

    /// Drops the echo of `space` once the room account data of `space` changed, as element-web
    /// does: from then on the stored order is shown, whoever wrote it.
    pub(super) fn clear(&self, space: &OwnedRoomId) {
        let removed = self.lock().remove(space).is_some();
        if removed {
            self.changed.send_replace(());
        }
    }

    /// Drops the echoes of the spaces not in `joined`: they are no longer shown.
    pub(super) fn keep_only(&self, joined: &HashSet<OwnedRoomId>) {
        self.lock().retain(|space, _| joined.contains(space));
    }

    /// The order to show for `space`: our pending write, until the stored order equals it
    /// (then the echo is dropped), otherwise the stored order.
    pub(super) fn resolve(&self, space: &OwnedRoomId, stored: Option<String>) -> Option<String> {
        let mut pending = self.lock();
        match pending.get(space).cloned() {
            Some(echo) if stored.as_deref() == Some(echo.as_str()) => {
                pending.remove(space);
                Some(echo)
            }
            Some(echo) => Some(echo),
            None => stored,
        }
    }

    /// A receiver woken by every change.
    pub(super) fn subscribe(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// The map, even after a panic elsewhere: it only holds plain strings.
    fn lock(&self) -> MutexGuard<'_, HashMap<OwnedRoomId, String>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A non-negative integer in base `BASE`, most significant digit first, without leading zeros
/// (zero is empty). A 50-character order is about 10^99, too big for `u128`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Number(Vec<u64>);

impl Ord for Number {
    fn cmp(&self, other: &Self) -> Ordering {
        // Without leading zeros, the longer number is the bigger one.
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.cmp(&other.0))
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Number {
    /// `value` as a number.
    fn from_u64(mut value: u64) -> Self {
        let mut digits = Vec::new();
        while value > 0 {
            digits.push(value % BASE);
            value /= BASE;
        }
        digits.reverse();
        Self(digits)
    }

    /// `stringToBase`: the number an order stands for.
    fn of_order(order: &str) -> Self {
        let digits = order
            .bytes()
            .map(|byte| u64::from(byte.saturating_sub(FIRST)))
            .collect();
        Self(digits).normalized()
    }

    /// `baseToString` at `width` characters, left-padded with the zero digit. `None` when the
    /// number does not fit in `width` characters.
    fn to_order(&self, width: usize) -> Option<String> {
        if self.0.len() > width {
            return None;
        }
        let mut order = String::with_capacity(width);
        for _ in self.0.len()..width {
            order.push(char::from(FIRST));
        }
        for digit in &self.0 {
            order.push(char::from(FIRST + u8::try_from(*digit).ok()?));
        }
        Some(order)
    }

    /// The digit `index` places from the least significant one, zero beyond the top.
    fn digit_from_end(&self, index: usize) -> u64 {
        self.0
            .len()
            .checked_sub(index + 1)
            .and_then(|at| self.0.get(at))
            .copied()
            .unwrap_or(0)
    }

    /// Drops the leading zero digits.
    fn normalized(mut self) -> Self {
        let zeros = self.0.iter().take_while(|digit| **digit == 0).count();
        self.0.drain(..zeros);
        self
    }

    /// `self + other`.
    fn add(&self, other: &Self) -> Self {
        let len = self.0.len().max(other.0.len());
        let mut digits = Vec::with_capacity(len + 1);
        let mut carry = 0;
        for index in 0..len {
            let sum = self.digit_from_end(index) + other.digit_from_end(index) + carry;
            digits.push(sum % BASE);
            carry = sum / BASE;
        }
        if carry > 0 {
            digits.push(carry);
        }
        digits.reverse();
        Self(digits).normalized()
    }

    /// `self - other`, zero when `other` is the bigger one.
    fn sub(&self, other: &Self) -> Self {
        if self <= other {
            return Self::default();
        }
        let mut digits = Vec::with_capacity(self.0.len());
        let mut borrow = 0;
        for index in 0..self.0.len() {
            let minuend = self.digit_from_end(index);
            let subtrahend = other.digit_from_end(index) + borrow;
            if minuend >= subtrahend {
                digits.push(minuend - subtrahend);
                borrow = 0;
            } else {
                digits.push(minuend + BASE - subtrahend);
                borrow = 1;
            }
        }
        digits.reverse();
        Self(digits).normalized()
    }

    /// `self * factor`.
    fn mul(&self, factor: u64) -> Self {
        let mut digits = Vec::with_capacity(self.0.len() + 2);
        let mut carry = 0;
        for index in 0..self.0.len() {
            let value = self.digit_from_end(index) * factor + carry;
            digits.push(value % BASE);
            carry = value / BASE;
        }
        while carry > 0 {
            digits.push(carry % BASE);
            carry /= BASE;
        }
        digits.reverse();
        Self(digits).normalized()
    }

    /// `self / divisor`, rounded down. `divisor` is never zero here.
    fn div(&self, divisor: u64) -> Self {
        let mut rest = 0;
        let mut digits = Vec::with_capacity(self.0.len());
        for digit in &self.0 {
            let current = rest * BASE + digit;
            digits.push(current / divisor);
            rest = current % divisor;
        }
        Self(digits).normalized()
    }
}

/// `alphabetPad`: `order` extended with zero digits on the right to `width` characters.
fn pad(order: &str, width: usize) -> String {
    let mut padded = order.to_owned();
    while padded.len() < width {
        padded.push(char::from(FIRST));
    }
    padded
}

/// Whether `value` is at most `bound`; no value (unbounded) is never at most a bound.
fn at_most(value: &Option<Number>, bound: &Number) -> bool {
    value.as_ref().is_some_and(|value| value <= bound)
}

/// Whether `next - base > step` in the unbounded case of `None` (`Number.MAX_VALUE`).
fn exceeds(next: &Option<Number>, base: &Number, step: isize) -> bool {
    match next {
        None => true,
        Some(next) => {
            let step = Number::from_u64(u64::try_from(step).unwrap_or(0));
            *next > base.add(&step)
        }
    }
}

/// Up to `count` orders strictly between `a` and `b`, evenly spread and at most `max_len`
/// characters long (`midPointsBetweenStrings`). Empty when they do not fit.
pub(super) fn midpoints_between(a: &str, b: &str, count: usize, max_len: usize) -> Vec<String> {
    let Ok(count_u64) = u64::try_from(count) else {
        return Vec::new();
    };
    let Some(parts) = count_u64.checked_add(1) else {
        return Vec::new();
    };
    let width = a.len().max(b.len()).min(max_len);
    let low = Number::of_order(&pad(a, width));
    let high = Number::of_order(&pad(b, width));
    let gap = high.sub(&low);
    // Not enough room between the two: one more character, once at most.
    if gap <= Number::from_u64(count_u64) {
        if width < max_len {
            return midpoints_between(&pad(a, width + 1), &pad(b, width + 1), count, width + 1);
        }
        return Vec::new();
    }
    let step = gap.div(parts);
    let start = low.add(&step);
    (0..count_u64)
        .map(|index| start.add(&step.mul(index)).to_order(width))
        .collect::<Option<Vec<String>>>()
        .unwrap_or_default()
}

/// The orders to write so that the item at `from` moves to index `to`, the other items keeping
/// their place (`reorderLexicographically`). Returns `(index, order)` for each item whose order
/// changes, `index` being its position in `orders`. Empty when nothing has to change. Orders
/// are `None` when unset; `max_len` bounds the new orders.
pub(super) fn reorder_lexicographically(
    orders: &[Option<String>],
    from: usize,
    to: usize,
    max_len: usize,
) -> Vec<(usize, String)> {
    let len = orders.len();
    if from == to || from >= len || to >= len {
        return Vec::new();
    }
    // The items as (position before the move, order), in their new places.
    let mut moved: Vec<(usize, Option<String>)> = orders.iter().cloned().enumerate().collect();
    let item = moved.remove(from);
    moved.insert(to, item);

    let order_at = |index: isize| -> Option<&str> {
        usize::try_from(index)
            .ok()
            .and_then(|at| moved.get(at))
            .and_then(|(_, order)| order.as_deref())
    };
    let to = isize::try_from(to).unwrap_or(isize::MAX);
    let len = isize::try_from(len).unwrap_or(isize::MAX);

    let order_to_left_undefined = order_at(to - 1).is_none();
    // The order after the target; `None` when unbounded.
    let next_base = order_at(to + 1).map(Number::of_order);

    // How far left the items must move to leave room for the target.
    let mut left = to;
    let mut right = to;
    for index in (0..to).rev() {
        let step = to - index;
        if let Some(order) = order_at(index)
            && exceeds(&next_base, &Number::of_order(order), step)
        {
            break;
        }
        left = index;
    }
    let mut can_move_left = true;
    let first = order_at(0).map(Number::of_order);
    let to_number = Number::from_u64(u64::try_from(to).unwrap_or(0));
    if let Some(first) = &first
        && left == 0
        && at_most(&next_base, &first.add(&to_number))
        && *first <= to_number
    {
        can_move_left = false;
    }

    // How far right the items must move, when the target is not first.
    let can_displace_right = !order_to_left_undefined;
    let mut can_move_right = can_displace_right;
    if can_displace_right {
        let prev_base = order_at(to - 1).map(Number::of_order).unwrap_or_default();
        for index in (to + 1)..len {
            let Some(order) = order_at(index) else {
                break;
            };
            if Number::of_order(order)
                > prev_base.add(&Number::from_u64(u64::try_from(index - to).unwrap_or(0)))
            {
                break;
            }
            right = index;
        }
        if right == len - 1 {
            let last = order_at(right)
                .filter(|order| !order.is_empty())
                .map(Number::of_order);
            let room = Number::from_u64(u64::try_from(right - to).unwrap_or(0));
            if at_most(&last, &prev_base.add(&room)) {
                can_move_right = false;
            }
        }
    }

    // The cheaper direction wins; the target takes the other side's bound.
    let left_diff = if can_move_left { to - left } else { isize::MAX };
    let right_diff = if can_move_right {
        right - to
    } else {
        isize::MAX
    };
    if order_to_left_undefined || left_diff < right_diff {
        right = to;
    } else {
        left = to;
    }

    let prev_order = order_at(left - 1).unwrap_or("").to_owned();
    let next_order = order_at(right + 1).map_or_else(
        || char::from(LAST).to_string().repeat(prev_order.len().max(1)),
        str::to_owned,
    );
    let count = usize::try_from(1 + right - left).unwrap_or(0);
    let start = usize::try_from(left).unwrap_or(0);
    midpoints_between(&prev_order, &next_order, count, max_len)
        .into_iter()
        .enumerate()
        .filter_map(|(offset, order)| moved.get(start + offset).map(|(index, _)| (*index, order)))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Orders of `values`, all set.
    fn some(values: &[&str]) -> Vec<Option<String>> {
        values
            .iter()
            .map(|value| Some((*value).to_owned()))
            .collect()
    }

    /// `orders` with the `changes` written.
    fn apply(orders: &[Option<String>], changes: &[(usize, String)]) -> Vec<Option<String>> {
        let mut next = orders.to_vec();
        for (index, order) in changes {
            next[*index] = Some(order.clone());
        }
        next
    }

    /// The item indices in the order of their orders.
    fn sequence(orders: &[Option<String>]) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..orders.len()).collect();
        indices.sort_by(|a, b| orders[*a].cmp(&orders[*b]));
        indices
    }

    #[test]
    fn midpoints_are_between_and_sorted() {
        let got = midpoints_between("a", "c", 3, MAX_ORDER_LEN);

        assert_eq!(got.len(), 3);
        assert!(got.windows(2).all(|pair| pair[0] < pair[1]), "{got:?}");
        assert!(
            got.iter()
                .all(|order| "a" < order.as_str() && order.as_str() < "c"),
            "{got:?}"
        );
        // One character is too little room between "a" and "b": the orders get longer.
        assert_eq!(midpoints_between("a", "b", 1, MAX_ORDER_LEN), ["aO"]);
        // Without room even at the maximum length, there is nothing.
        assert!(midpoints_between("a", "b", 1, 1).is_empty());
    }

    #[test]
    fn midpoints_between_a_and_a_space_is_empty() {
        // "a " is "a" followed by the zero digit: no printable order lies between them.
        assert!(midpoints_between("a", "a ", 1, MAX_ORDER_LEN).is_empty());
    }

    #[test]
    fn midpoints_from_an_empty_neighbour_start_at_the_bottom() {
        // "" stands for zero; "b" is 66 steps up from it, so two orders split it in thirds.
        assert_eq!(midpoints_between("", "b", 2, MAX_ORDER_LEN), ["6", "L"]);
        assert_eq!(
            midpoints_between("", "", 1, MAX_ORDER_LEN),
            Vec::<String>::new()
        );
    }

    #[test]
    fn reorder_moves_down_writes_few_orders() {
        let orders = some(&["b", "f", "j", "n"]);

        // Moving "b" to index 2 only needs an order between "j" and "n".
        let changes = reorder_lexicographically(&orders, 0, 2, MAX_ORDER_LEN);

        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!(changes[0].0, 0);
        assert!(
            "j" < changes[0].1.as_str() && changes[0].1.as_str() < "n",
            "{changes:?}"
        );
        assert_eq!(sequence(&apply(&orders, &changes)), [1, 2, 0, 3]);
    }

    #[test]
    fn reorder_moves_up_to_first() {
        let orders = some(&["b", "f", "j", "n"]);

        let changes = reorder_lexicographically(&orders, 3, 0, MAX_ORDER_LEN);

        assert_eq!(changes, [(3, "A".to_owned())]);
        assert_eq!(sequence(&apply(&orders, &changes)), [3, 0, 1, 2]);
    }

    #[test]
    fn reorder_without_orders_assigns_orders() {
        let orders = vec![None, None, None];

        let changes = reorder_lexicographically(&orders, 0, 2, MAX_ORDER_LEN);

        assert_eq!(changes.len(), 3, "{changes:?}");
        let next = apply(&orders, &changes);
        assert!(next.iter().all(Option::is_some), "{next:?}");
        assert_eq!(sequence(&next), [1, 2, 0]);
    }

    #[test]
    fn order_is_valid_only_when_printable_and_short() {
        assert_eq!(order_of(&json!({ "order": "a b" })), Some("a b".to_owned()));
        assert_eq!(order_of(&json!({ "order": "a\tb" })), None);
        assert_eq!(order_of(&json!({ "order": "é" })), None);
        assert_eq!(order_of(&json!({ "order": "x".repeat(51) })), None);
        assert!(order_of(&json!({ "order": "x".repeat(50) })).is_some());
        assert_eq!(order_of(&json!({ "order": 3 })), None);
        assert_eq!(order_of(&json!({})), None);
    }

    #[test]
    fn echo_holds_until_the_server_has_the_same_order() {
        let echo = OrderEcho::default();
        let space = OwnedRoomId::try_from("!space:localhost").unwrap_or_else(|_| unreachable!());

        echo.set(&space, "m");
        assert_eq!(
            echo.resolve(&space, Some("a".to_owned())),
            Some("m".to_owned())
        );
        assert_eq!(
            echo.resolve(&space, Some("m".to_owned())),
            Some("m".to_owned())
        );
        // The echo is gone: a later change from another device shows.
        assert_eq!(
            echo.resolve(&space, Some("z".to_owned())),
            Some("z".to_owned())
        );
    }

    #[test]
    fn clear_drops_the_echo_whatever_the_stored_order() {
        let echo = OrderEcho::default();
        let space = OwnedRoomId::try_from("!space:localhost").unwrap_or_else(|_| unreachable!());

        echo.set(&space, "m");
        // Another device wrote "z" before our "m" reached the server: the stored order shows.
        echo.clear(&space);

        assert_eq!(
            echo.resolve(&space, Some("z".to_owned())),
            Some("z".to_owned())
        );
    }

    #[test]
    fn keep_only_drops_the_echoes_of_other_spaces() {
        let echo = OrderEcho::default();
        let kept = OwnedRoomId::try_from("!kept:localhost").unwrap_or_else(|_| unreachable!());
        let left = OwnedRoomId::try_from("!left:localhost").unwrap_or_else(|_| unreachable!());
        echo.set(&kept, "m");
        echo.set(&left, "n");

        echo.keep_only(&HashSet::from([kept.clone()]));

        assert_eq!(echo.resolve(&kept, None), Some("m".to_owned()));
        assert_eq!(echo.resolve(&left, None), None);
    }

    #[test]
    fn forget_drops_only_the_matching_echo() {
        let echo = OrderEcho::default();
        let space = OwnedRoomId::try_from("!space:localhost").unwrap_or_else(|_| unreachable!());
        echo.set(&space, "n");

        // A failed write of an older order does not drop the newer echo.
        echo.forget(&space, "m");
        assert_eq!(echo.resolve(&space, None), Some("n".to_owned()));

        echo.forget(&space, "n");
        assert_eq!(echo.resolve(&space, None), None);
    }
}

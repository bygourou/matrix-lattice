//! List contract: each list (room list, timeline, members…) travels as its own bounded
//! stream of [`ListDiff`] (D6). A full stream makes the producer send a `Reset`.

use std::any::Any;
use std::fmt;
use std::pin::Pin;
use std::task::{Context, Poll};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{self, error::TrySendError};

use super::{EventId, RoomId};

/// Capacity of each list stream. A producer that fills it gets a [`SinkState::NeedsReset`].
pub const LIST_CAPACITY: usize = 256;

/// A change to a list. Mirrors `matrix-sdk-ui`'s `VectorDiff`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ListDiff<T> {
    /// Add items at the end.
    Append(Vec<T>),
    /// Remove every item.
    Clear,
    /// Add one item at the front.
    PushFront(T),
    /// Add one item at the back.
    PushBack(T),
    /// Remove the first item.
    PopFront,
    /// Remove the last item.
    PopBack,
    /// Insert one item at `index` (`index == len` appends).
    Insert {
        /// Position of the new item.
        index: usize,
        /// The new item.
        value: T,
    },
    /// Replace the item at `index`.
    Set {
        /// Position of the replaced item.
        index: usize,
        /// The new item.
        value: T,
    },
    /// Remove the item at `index`.
    Remove {
        /// Position of the removed item.
        index: usize,
    },
    /// Keep only the first `length` items.
    Truncate {
        /// Number of items kept.
        length: usize,
    },
    /// Replace the whole list.
    Reset(Vec<T>),
}

/// Why a [`ListDiff`] could not be applied. The list is left unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListDiffError {
    /// An index or length is past the end of the list.
    #[error("index {index} is out of bounds for a list of length {len}")]
    OutOfBounds {
        /// The index or length asked for.
        index: usize,
        /// The length of the list.
        len: usize,
    },
    /// A pop was applied to an empty list.
    #[error("cannot pop from an empty list")]
    Empty,
}

impl<T> ListDiff<T> {
    /// Applies the diff to `list`. Never panics; on error the list is unchanged.
    pub fn apply(self, list: &mut Vec<T>) -> Result<(), ListDiffError> {
        let len = list.len();
        match self {
            Self::Append(items) => list.extend(items),
            Self::Clear => list.clear(),
            Self::PushFront(item) => list.insert(0, item),
            Self::PushBack(item) => list.push(item),
            Self::PopFront => {
                if list.is_empty() {
                    return Err(ListDiffError::Empty);
                }
                list.remove(0);
            }
            Self::PopBack => {
                list.pop().ok_or(ListDiffError::Empty)?;
            }
            Self::Insert { index, value } => {
                if index > len {
                    return Err(ListDiffError::OutOfBounds { index, len });
                }
                list.insert(index, value);
            }
            Self::Set { index, value } => {
                let slot = list
                    .get_mut(index)
                    .ok_or(ListDiffError::OutOfBounds { index, len })?;
                *slot = value;
            }
            Self::Remove { index } => {
                if index >= len {
                    return Err(ListDiffError::OutOfBounds { index, len });
                }
                list.remove(index);
            }
            Self::Truncate { length } => {
                if length > len {
                    return Err(ListDiffError::OutOfBounds { index: length, len });
                }
                list.truncate(length);
            }
            Self::Reset(items) => *list = items,
        }
        Ok(())
    }

    /// Maps every item of the diff with `f`, keeping the positions.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> ListDiff<U> {
        match self {
            Self::Append(items) => ListDiff::Append(items.into_iter().map(&mut f).collect()),
            Self::Clear => ListDiff::Clear,
            Self::PushFront(item) => ListDiff::PushFront(f(item)),
            Self::PushBack(item) => ListDiff::PushBack(f(item)),
            Self::PopFront => ListDiff::PopFront,
            Self::PopBack => ListDiff::PopBack,
            Self::Insert { index, value } => ListDiff::Insert {
                index,
                value: f(value),
            },
            Self::Set { index, value } => ListDiff::Set {
                index,
                value: f(value),
            },
            Self::Remove { index } => ListDiff::Remove { index },
            Self::Truncate { length } => ListDiff::Truncate { length },
            Self::Reset(items) => ListDiff::Reset(items.into_iter().map(f).collect()),
        }
    }
}

/// Identifies a list the UI subscribes to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ListKey {
    /// The room list.
    RoomList,
    /// The timeline of a room.
    Timeline(RoomId),
    /// The members of a room.
    Members(RoomId),
    /// The joined spaces, for the space bar (items: `SpaceSummary`).
    Spaces,
    /// The children of a space from its hierarchy, paginated (items: `SpaceChild`).
    SpaceChildren(RoomId),
    /// The rooms with unread threads, for the threads activity centre (items: `UnreadThreadRoom`).
    UnreadThreads,
    /// The events of one thread, its root first.
    Thread {
        /// The room the thread is in.
        room: RoomId,
        /// The thread's root event.
        root: EventId,
    },
    /// The scheduled messages of the account, every room (items: `ScheduledMessage`).
    Scheduled,
}

/// The receiving end of one list. Dropping it unsubscribes: the sink then sees `Closed`.
#[derive(Debug)]
pub struct ListStream<T> {
    rx: mpsc::Receiver<ListDiff<T>>,
}

impl<T> ListStream<T> {
    /// Waits for the next diff. `None` once the producer is gone.
    pub async fn next(&mut self) -> Option<ListDiff<T>> {
        self.rx.recv().await
    }

    /// The next diff if one is already queued. Never waits; `None` when empty or closed
    /// (use [`Self::next`] or the `Stream` impl to see the end of the list).
    pub fn try_next(&mut self) -> Option<ListDiff<T>> {
        self.rx.try_recv().ok()
    }
}

impl<T> futures_util::Stream for ListStream<T> {
    type Item = ListDiff<T>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

/// What happened to a diff handed to [`ListSink::send`] or [`ListSink::reset`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkState {
    /// The diff was queued.
    Sent,
    /// The list must be re-sent in full with [`ListSink::reset`]; the diff was dropped.
    NeedsReset,
    /// The stream was dropped; stop producing.
    Closed,
}

/// The producing end of one list.
///
/// Producer protocol: call [`ListSink::reset`] with the initial items first, then
/// [`ListSink::send`] each diff. On [`SinkState::NeedsReset`], call `reset` with the
/// current snapshot. Stop when [`SinkState::Closed`] is returned.
#[derive(Debug)]
pub struct ListSink<T> {
    tx: mpsc::Sender<ListDiff<T>>,
    needs_reset: bool,
}

/// A bounded list channel with `capacity` slots (at least one). The sink starts in the
/// needs-reset state: the producer must send a reset before any diff.
pub fn list_channel<T>(capacity: usize) -> (ListSink<T>, ListStream<T>) {
    let (tx, rx) = mpsc::channel(capacity.max(1));
    (
        ListSink {
            tx,
            needs_reset: true,
        },
        ListStream { rx },
    )
}

impl<T> ListSink<T> {
    /// Queues a diff without waiting. Never blocks.
    pub fn send(&mut self, diff: ListDiff<T>) -> SinkState {
        if self.tx.is_closed() {
            return SinkState::Closed;
        }
        if self.needs_reset {
            return SinkState::NeedsReset;
        }
        match self.tx.try_send(diff) {
            Ok(()) => SinkState::Sent,
            Err(TrySendError::Full(_)) => {
                self.needs_reset = true;
                SinkState::NeedsReset
            }
            Err(TrySendError::Closed(_)) => SinkState::Closed,
        }
    }

    /// Replaces the whole list with `items`. Waits for a free slot, then clears the
    /// needs-reset state. Call it only from the list's own task: a slow UI stalls it.
    pub async fn reset(&mut self, items: Vec<T>) -> SinkState {
        match self.tx.reserve().await {
            Ok(permit) => {
                permit.send(ListDiff::Reset(items));
                self.needs_reset = false;
                SinkState::Sent
            }
            Err(_) => SinkState::Closed,
        }
    }

    /// Whether the next diff must be replaced by a reset.
    pub fn needs_reset(&self) -> bool {
        self.needs_reset
    }

    /// Whether the stream was dropped.
    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    /// Resolves when the stream is dropped.
    pub async fn closed(&self) {
        self.tx.closed().await;
    }
}

/// A list subscription as the core receives it: the key plus a type-erased sink.
pub struct ListSubscription {
    /// The list the UI wants.
    pub key: ListKey,
    sink: Box<dyn Any + Send>,
}

impl fmt::Debug for ListSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListSubscription")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl ListSubscription {
    /// Wraps a sink for `key`.
    pub fn new<T: Send + 'static>(key: ListKey, sink: ListSink<T>) -> Self {
        Self {
            key,
            sink: Box::new(sink),
        }
    }

    /// Unwraps the sink if its item type is `T`; otherwise gives the subscription back.
    pub fn into_sink<T: Send + 'static>(self) -> Result<ListSink<T>, Self> {
        match self.sink.downcast::<ListSink<T>>() {
            Ok(sink) => Ok(*sink),
            Err(sink) => Err(Self {
                key: self.key,
                sink,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn apply_all(diff: ListDiff<u32>, list: &mut Vec<u32>) -> Result<(), ListDiffError> {
        diff.apply(list)
    }

    #[test]
    fn apply_append_adds_items_at_end() {
        let mut list = vec![1];
        apply_all(ListDiff::Append(vec![2, 3]), &mut list).unwrap();
        assert_eq!(list, [1, 2, 3]);
    }

    #[test]
    fn apply_clear_empties_list() {
        let mut list = vec![1, 2];
        apply_all(ListDiff::Clear, &mut list).unwrap();
        assert!(list.is_empty());
    }

    #[test]
    fn apply_push_front_and_back() {
        let mut list = vec![2];
        apply_all(ListDiff::PushFront(1), &mut list).unwrap();
        apply_all(ListDiff::PushBack(3), &mut list).unwrap();
        assert_eq!(list, [1, 2, 3]);
    }

    #[test]
    fn apply_pop_front_and_back() {
        let mut list = vec![1, 2, 3];
        apply_all(ListDiff::PopFront, &mut list).unwrap();
        apply_all(ListDiff::PopBack, &mut list).unwrap();
        assert_eq!(list, [2]);
    }

    #[test]
    fn apply_insert_allows_index_equal_to_len() {
        let mut list = vec![1, 3];
        apply_all(ListDiff::Insert { index: 1, value: 2 }, &mut list).unwrap();
        apply_all(ListDiff::Insert { index: 3, value: 4 }, &mut list).unwrap();
        assert_eq!(list, [1, 2, 3, 4]);
    }

    #[test]
    fn apply_set_replaces_item() {
        let mut list = vec![1, 2];
        apply_all(ListDiff::Set { index: 1, value: 9 }, &mut list).unwrap();
        assert_eq!(list, [1, 9]);
    }

    #[test]
    fn apply_remove_drops_item() {
        let mut list = vec![1, 2, 3];
        apply_all(ListDiff::Remove { index: 0 }, &mut list).unwrap();
        assert_eq!(list, [2, 3]);
    }

    #[test]
    fn apply_truncate_keeps_prefix() {
        let mut list = vec![1, 2, 3];
        apply_all(ListDiff::Truncate { length: 1 }, &mut list).unwrap();
        assert_eq!(list, [1]);
    }

    #[test]
    fn apply_reset_replaces_whole_list() {
        let mut list = vec![1, 2];
        apply_all(ListDiff::Reset(vec![7]), &mut list).unwrap();
        assert_eq!(list, [7]);
    }

    #[test]
    fn apply_insert_fails_past_len_and_keeps_list() {
        let mut list = vec![1];
        let err = apply_all(ListDiff::Insert { index: 2, value: 5 }, &mut list);
        assert_eq!(err, Err(ListDiffError::OutOfBounds { index: 2, len: 1 }));
        assert_eq!(list, [1]);
    }

    #[test]
    fn apply_set_fails_at_len_and_keeps_list() {
        let mut list = vec![1];
        let err = apply_all(ListDiff::Set { index: 1, value: 5 }, &mut list);
        assert_eq!(err, Err(ListDiffError::OutOfBounds { index: 1, len: 1 }));
        assert_eq!(list, [1]);
    }

    #[test]
    fn apply_remove_fails_at_len_and_keeps_list() {
        let mut list = vec![1];
        let err = apply_all(ListDiff::Remove { index: 1 }, &mut list);
        assert_eq!(err, Err(ListDiffError::OutOfBounds { index: 1, len: 1 }));
        assert_eq!(list, [1]);
    }

    #[test]
    fn apply_truncate_fails_past_len_and_keeps_list() {
        let mut list = vec![1];
        let err = apply_all(ListDiff::Truncate { length: 2 }, &mut list);
        assert_eq!(err, Err(ListDiffError::OutOfBounds { index: 2, len: 1 }));
        assert_eq!(list, [1]);
    }

    #[test]
    fn apply_pops_fail_on_empty_list() {
        let mut list: Vec<u32> = Vec::new();
        assert_eq!(
            apply_all(ListDiff::PopFront, &mut list),
            Err(ListDiffError::Empty)
        );
        assert_eq!(
            apply_all(ListDiff::PopBack, &mut list),
            Err(ListDiffError::Empty)
        );
        assert!(list.is_empty());
    }

    #[test]
    fn map_converts_every_item_and_keeps_positions() {
        let diff = ListDiff::Insert {
            index: 1,
            value: 2u32,
        }
        .map(|n| n.to_string());
        assert_eq!(
            diff,
            ListDiff::Insert {
                index: 1,
                value: "2".to_owned()
            }
        );
        let reset = ListDiff::Reset(vec![1u32, 2]).map(|n| n * 10);
        assert_eq!(reset, ListDiff::Reset(vec![10, 20]));
        assert_eq!(
            ListDiff::<u32>::Remove { index: 3 }.map(|n| n + 1),
            ListDiff::Remove { index: 3 }
        );
    }

    #[tokio::test]
    async fn send_before_reset_needs_reset() {
        let (mut sink, _stream) = list_channel::<u32>(4);
        assert!(sink.needs_reset());
        assert_eq!(sink.send(ListDiff::PushBack(1)), SinkState::NeedsReset);
    }

    #[tokio::test]
    async fn reset_then_sends_arrive_in_order() {
        let (mut sink, mut stream) = list_channel::<u32>(4);
        assert_eq!(sink.reset(vec![1]).await, SinkState::Sent);
        assert_eq!(sink.send(ListDiff::PushBack(2)), SinkState::Sent);
        assert_eq!(sink.send(ListDiff::PushBack(3)), SinkState::Sent);

        let timeout = Duration::from_secs(1);
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::Reset(vec![1]))
        );
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::PushBack(2))
        );
        assert_eq!(stream.try_next(), Some(ListDiff::PushBack(3)));
        assert_eq!(stream.try_next(), None);
    }

    #[tokio::test]
    async fn overflow_needs_reset_then_reset_recovers() {
        let (mut sink, mut stream) = list_channel::<u32>(1);
        assert_eq!(sink.reset(vec![]).await, SinkState::Sent);
        assert_eq!(sink.send(ListDiff::PushBack(1)), SinkState::NeedsReset);
        assert!(sink.needs_reset());
        assert_eq!(sink.send(ListDiff::PushBack(2)), SinkState::NeedsReset);

        let timeout = Duration::from_secs(1);
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::Reset(vec![]))
        );
        assert_eq!(sink.reset(vec![9]).await, SinkState::Sent);
        assert!(!sink.needs_reset());
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::Reset(vec![9]))
        );
        assert_eq!(sink.send(ListDiff::PushBack(10)), SinkState::Sent);
        assert_eq!(stream.try_next(), Some(ListDiff::PushBack(10)));
    }

    #[tokio::test]
    async fn dropped_stream_closes_sink() {
        let (mut sink, stream) = list_channel::<u32>(4);
        drop(stream);
        assert!(sink.is_closed());
        assert_eq!(sink.send(ListDiff::PushBack(1)), SinkState::Closed);
        assert_eq!(sink.reset(vec![1]).await, SinkState::Closed);
        tokio::time::timeout(Duration::from_secs(1), sink.closed())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn into_sink_with_wrong_type_gives_subscription_back() {
        let (sink, _stream) = list_channel::<String>(1);
        let sub = ListSubscription::new(ListKey::RoomList, sink);
        let sub = match sub.into_sink::<u32>() {
            Ok(_) => panic!("a String sink must not downcast to u32"),
            Err(sub) => sub,
        };
        assert_eq!(sub.key, ListKey::RoomList);
        assert!(sub.into_sink::<String>().is_ok());
    }
}

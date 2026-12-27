//! Turns by key: the commands of one key run one after another, in the order the dispatch loop took
//! them, though each has a task of its own. The commands of other keys do not wait.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};

use tokio::sync::oneshot::{self, error::TryRecvError};

/// The last turn given for each key, while it is not over.
#[derive(Debug)]
pub struct Turns<K>(Mutex<HashMap<K, oneshot::Receiver<()>>>);

impl<K> Default for Turns<K> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash> Turns<K> {
    /// The turn after the last one given for `key`.
    pub fn take(&self, key: K) -> Turn {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.retain(|_, over| matches!(over.try_recv(), Err(TryRecvError::Empty)));
        let (running, over) = oneshot::channel();
        Turn {
            before: last.insert(key, over),
            _running: running,
        }
    }
}

/// A place among the commands of one key. It is over when dropped.
#[derive(Debug)]
pub struct Turn {
    before: Option<oneshot::Receiver<()>>,
    /// Closes the receiver the next turn waits on.
    _running: oneshot::Sender<()>,
}

impl Turn {
    /// Waits until the turn before is over.
    pub async fn come(&mut self) {
        if let Some(before) = self.before.take() {
            // Nothing is sent: it ends when the sender is dropped.
            let _ = before.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[test]
    fn a_turn_comes_when_the_one_before_is_over() {
        let turns = Turns::default();
        let mut first = turns.take("a");
        let mut second = turns.take("a");
        let mut third = turns.take("a");
        let mut other = turns.take("b");
        assert!(first.come().now_or_never().is_some());
        assert!(other.come().now_or_never().is_some(), "another key");
        let mut waits = Box::pin(second.come());
        assert!(waits.as_mut().now_or_never().is_none());
        drop(first);
        assert!(waits.now_or_never().is_some());
        assert!(third.before.is_some());
        drop(second);
        assert!(third.come().now_or_never().is_some());
    }

    #[test]
    fn the_keys_of_the_turns_over_are_forgotten() {
        let turns = Turns::default();
        drop(turns.take("a"));
        let _kept = turns.take("b");
        assert_eq!(turns.0.lock().expect("the turns").len(), 1);
    }
}

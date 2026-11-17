//! The UI's entry point to the core: commands out, small events and list streams in.

use tokio::sync::{broadcast, mpsc};

use super::list::{LIST_CAPACITY, list_channel};
use super::{Command, Event, ListKey, ListStream, ListSubscription};

/// Capacity of the global event broadcast. A slow subscriber lags instead of blocking.
pub const EVENT_CAPACITY: usize = 1024;

/// The UI side of the core. Cheap to clone; every clone talks to the same core.
#[derive(Clone, Debug)]
pub struct CoreHandle {
    commands: mpsc::UnboundedSender<Command>,
    events: broadcast::Sender<Event>,
    lists: mpsc::UnboundedSender<ListSubscription>,
}

/// The core side of the channels, consumed by `Core::start` or by a test stub.
#[derive(Debug)]
pub struct CoreEndpoint {
    /// Commands sent by the UI.
    pub commands: mpsc::UnboundedReceiver<Command>,
    /// Broadcast for small events.
    pub events: broadcast::Sender<Event>,
    /// List subscriptions requested by the UI.
    pub lists: mpsc::UnboundedReceiver<ListSubscription>,
}

/// The core has stopped; nothing sent to it will be handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the core has stopped")]
pub struct CoreClosed;

impl CoreHandle {
    /// A connected handle and endpoint.
    pub fn channel() -> (CoreHandle, CoreEndpoint) {
        let (commands, command_rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (lists, list_rx) = mpsc::unbounded_channel();
        let handle = CoreHandle {
            commands,
            events: events.clone(),
            lists,
        };
        let endpoint = CoreEndpoint {
            commands: command_rx,
            events,
            lists: list_rx,
        };
        (handle, endpoint)
    }

    /// Sends a command to the core. Never blocks.
    pub fn send(&self, cmd: Command) -> Result<(), CoreClosed> {
        self.commands.send(cmd).map_err(|_| CoreClosed)
    }

    /// A receiver for the global events, from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Asks the core for the list `key`. If the core is gone, the stream ends at once.
    pub fn subscribe_list<T: Send + 'static>(&self, key: ListKey) -> ListStream<T> {
        let (sink, stream) = list_channel(LIST_CAPACITY);
        // On failure the subscription (and its sink) is dropped here: the stream yields None.
        let _ = self.lists.send(ListSubscription::new(key, sink));
        stream
    }

    /// Resolves once the core has stopped, or once a drain starts: the command channel
    /// closes at that point, so the UI should stop sending. The event broadcast never closes
    /// (this handle keeps a sender), so the UI watches this instead.
    pub async fn closed(&self) {
        self.commands.closed().await;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::api::{ListDiff, RequestId, SessionCmd, SessionEvt, SinkState};

    #[tokio::test]
    async fn command_round_trips_through_stub_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let events = endpoint.events.clone();
        tokio::spawn(async move {
            while let Some(cmd) = endpoint.commands.recv().await {
                if let Command::Session(SessionCmd::Ping { request }) = cmd {
                    let _ = events.send(Event::Session(SessionEvt::Pong { request }));
                }
            }
        });

        let mut rx = handle.subscribe();
        let request = RequestId::next();
        handle
            .send(Command::Session(SessionCmd::Ping { request }))
            .unwrap();

        let evt = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(evt, Event::Session(SessionEvt::Pong { request }));
    }

    #[tokio::test]
    async fn list_subscription_reaches_core() {
        let (handle, mut endpoint) = CoreHandle::channel();
        let mut stream = handle.subscribe_list::<u32>(ListKey::RoomList);

        let sub = tokio::time::timeout(Duration::from_secs(1), endpoint.lists.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sub.key, ListKey::RoomList);
        let mut sink = match sub.into_sink::<u32>() {
            Ok(sink) => sink,
            Err(_) => panic!("the subscription must carry a u32 sink"),
        };

        assert_eq!(sink.reset(vec![1]).await, SinkState::Sent);
        assert_eq!(sink.send(ListDiff::PushBack(2)), SinkState::Sent);

        let timeout = Duration::from_secs(1);
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::Reset(vec![1]))
        );
        assert_eq!(
            tokio::time::timeout(timeout, stream.next()).await.unwrap(),
            Some(ListDiff::PushBack(2))
        );
    }

    #[tokio::test]
    async fn send_fails_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);

        let request = RequestId::next();
        assert_eq!(
            handle.send(Command::Session(SessionCmd::Ping { request })),
            Err(CoreClosed)
        );
    }

    #[tokio::test]
    async fn subscribe_list_ends_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);

        let mut stream = handle.subscribe_list::<u32>(ListKey::RoomList);
        let next = tokio::time::timeout(Duration::from_secs(1), stream.next())
            .await
            .unwrap();
        assert_eq!(next, None);
    }

    #[tokio::test]
    async fn closed_resolves_when_core_dropped() {
        let (handle, endpoint) = CoreHandle::channel();
        drop(endpoint);
        tokio::time::timeout(Duration::from_secs(1), handle.closed())
            .await
            .unwrap();
    }
}

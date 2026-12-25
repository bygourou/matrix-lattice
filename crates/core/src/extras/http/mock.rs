//! Answers the requests of the mods in tests: [`MockApi`] stands for a host of the internet.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Deref;

use wiremock::MockServer;

thread_local! {
    /// The mock server that answers for each host, in the tests of this thread.
    static MOCKED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// A mock server that answers for a host, until it is dropped. Mount `wiremock` mocks on it.
///
/// Every request sent with [`send`](super::send) or [`fetch`](super::fetch) to the host goes there,
/// with its path, query, headers and body unchanged. The mod builds its real URL, so its host and
/// scheme checks are tested too. A redirect is not mocked. It works per thread: use the default
/// `#[tokio::test]` (one thread).
pub(in crate::extras) struct MockApi {
    server: MockServer,
    host: String,
}

impl MockApi {
    /// Starts a server that answers for `host`.
    pub(in crate::extras) async fn for_host(host: &str) -> Self {
        let server = MockServer::start().await;
        MOCKED.with_borrow_mut(|hosts| hosts.insert(host.to_owned(), server.uri()));
        Self {
            server,
            host: host.to_owned(),
        }
    }
}

impl Deref for MockApi {
    type Target = MockServer;

    fn deref(&self) -> &MockServer {
        &self.server
    }
}

impl Drop for MockApi {
    fn drop(&mut self) {
        MOCKED.with_borrow_mut(|hosts| hosts.remove(&self.host));
    }
}

/// `request`, sent to the mock server of its host. A host without one panics unless it is this
/// machine or a reserved test name: a test never reaches the internet.
pub(super) fn rerouted(mut request: reqwest::Request) -> reqwest::Request {
    let url = request.url_mut();
    let host = url.host_str().unwrap_or_default().to_owned();
    match MOCKED.with_borrow(|hosts| hosts.get(&host).cloned()) {
        Some(server) => {
            let mut mocked = url::Url::parse(&server).expect("the address of the mock server");
            mocked.set_path(url.path());
            mocked.set_query(url.query());
            *url = mocked;
        }
        None => assert!(
            super::is_loopback(url) || host.ends_with(".invalid"),
            "a test sent a request to {host}: start a MockApi for it"
        ),
    }
    request
}

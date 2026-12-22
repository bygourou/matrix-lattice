# Rules — crates/core

**Reference slice (copy it):** the "server info" feature built in W0.9 —
`core-api/src/session.rs` (`SessionCmd::FetchServerInfo`, `ServerInfo`),
`core/src/session/server_info.rs` (handler + conversion + tests),
`core/src/session/error.rs` (area error → `ErrorKind`), `core/src/session/mod.rs`
(dispatch only). Every new feature follows the same shape.

## Shape of a feature

- Contract in `core-api/src/<area>.rs`: a `Cmd` variant (with a `RequestId` when the UI waits for
  an answer), an `Evt` variant, plain-data view-models (`Clone, Debug, PartialEq, serde`).
  Doc comment on every public item, one line is enough.
- Logic in `<area>/<feature>.rs`; the area's `AreaHandler` only dispatches.
- SDK → view-model conversion in one `fn to_vm(..)` per type, next to the feature, tested.
- Errors: one `thiserror` enum per area; the UI receives
  `Event::Error { area, request: Option<RequestId>, kind: ErrorKind }` with a kind it
  can show (network, auth, forbidden, not_found, rate_limited, crypto, other).

## Async

- Every command runs in its own tokio task; never block the dispatch loop.
- Long-lived subscriptions (room list, timeline, members) hand the UI a bounded stream
  of `ListDiff` (see `docs/decisions.md` D6); dropping the subscription stops the task.
- Keep the 3 most recent timelines warm for fast room switching (W3.1).
- Cancellation: commands carrying a `RequestId` can be cancelled; ignore late results.
- A command carrying a `RequestId` always gets exactly one answer (its `Evt` or
  `Event::Error`), even when it changes nothing: the UI may be waiting on it.
  Only exception: `CreateSpace` may send `SpaceRoomFailed` before its final `RoomCreated`
  (documented on the event); the final answer still comes exactly once.

## Tests

- Unit tests next to the code; SDK-backed tests use `matrix_sdk::test_utils`
  `MatrixMockServer` (mock only the endpoints the test needs). An endpoint it has no
  `mock_*` for: mount a `wiremock::Mock` on `server.server()` (see
  `fetch_lists_versions_and_login_flows`).
- Name tests `<behaviour>_<condition>` (e.g. `login_fails_on_wrong_password`).
- No sleeps: await events with `core::test_util::await_event` and a 5 s timeout (enough
  for a cold CI runner; a passing test never waits that long).
- No network, no real keyring in unit tests (use `core::test_util::MemorySecrets`).
- OS access only through the ports in `core-api/src/ports.rs` (re-exported by
  `core/src/ports.rs`); `core` never depends on `platform`.

# ls-c4-1: ServerCapabilities in the session contract

- From: ls-c4 (classic-sync lane C4) → Owner: session contract (`crates/core/src/api/session.rs`)
- Status: done (6ec1172a, 080cd76c on ws/ls-c4; implemented directly as authorised in the lane brief)
- Breaking: additive only (new type, one new field on `ServerInfo`, one new `SessionEvt` variant)

## What

`ServerCapabilities` (plain data, one bool per server feature: sliding sync, thread
subscriptions, delayed events, authenticated media, LiveKit focus, QR login, OIDC).
Carried by `ServerInfo::capabilities` (probed before login; the LiveKit focus is not
probed then and stays `true`) and announced after login/restore as the unsolicited
`SessionEvt::Capabilities`, probed in core from `/versions` (versions +
`unstable_features`), the authorization server metadata and the RTC transports.
`Default` assumes every feature supported, so an unknown server hides nothing.

## Why

Em's decision 4 in `plan/legacy-sync.md`: compatibility mode stays invisible; instead
the features an old server (Synapse 1.88) cannot provide are hidden in the UI — QR
sign-in and QR device linking without MSC4108, MatrixRTC group-call buttons without a
LiveKit focus. The capabilities are the one place the UI learns this from; each flag
also serves later lanes (thread subscriptions when MSC4306 is wired).

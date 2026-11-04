# Contract requests

A workstream that needs a type, command, event or extension hook owned by another
workstream asks for it here instead of editing the owner's file (`plan/ownership.txt`).
Every workstream may write in this folder.

## One request = one file

`plan/contract-requests/<your-ws>-<n>.md` (e.g. `w6-3.md`), so parallel branches never
conflict. Number your own requests 1, 2, 3…; never edit another workstream's file.

~~~markdown
# w6-3: Room topic in RoomSummary

- From: W6 (task 6.2) → Owner: W2 (`crates/core/src/api/rooms.rs`)
- Status: open | accepted | done (<commit>) | rejected (<why>)
- Breaking: no   (yes → W9 arbitrates and updates consumers in the same change)

## What
`RoomSummary.topic: Option<String>`, filled from the room's `m.room.topic`.

## Why
Room list tooltip and room header (6.2, 6.4a) show the topic.

## Proposed Rust
```rust
pub struct RoomSummary { /* … */ pub topic: Option<String> }
```
~~~

## Rules

- Additions are append-only (new variants, new fields with a default meaning, new
  extension registries). A rename/removal is breaking: mark it and let W9 decide.
- Meanwhile, build against a local stub (a fixture or a placeholder value) and say so in
  your W file under the task.
- The owner sets `Status`, implements the request on its own `ws/` branch and writes the
  commit in `done (<commit>)`. W9 deletes `done`/`rejected` files after each merge round.
- Decisions (`docs/decisions.md`) are proposed the same way, with Owner: W9.

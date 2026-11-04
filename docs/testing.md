# Testing — cheapest first

Go down this ladder only as far as the task needs. Every tool prints one line when green
and a short excerpt when red; the full output is in a log file you grep, never cat.

| Step | Command | Cost | Use for |
|---|---|---|---|
| 1 | `tools/check -p <crate> [filter]` | ~1 line | always: fmt check, clippy `-D warnings`, tests (fails if the filter matches no test; the filter is a substring of the full test path, e.g. `rooms::` or `ping_is_answered`). Log: `target/check/<crate>.log` |
| 2 | `tools/check -p platform --target <triple>` | ~1 line | OS code you can't run (clippy only) |
| 3 | `tools/ui-dump <page> [--state <fixture>]` | ~20–80 lines | UI: text tree of the rendered gallery page (widgets, labels, values, focus) |
| 4 | `tools/ui-dump <page> --script <file>` | same | UI interaction: scripted clicks/keys via `iced_test`, dump after each step |
| 5 | `tools/shot <page> [--dark]` | ~1k tokens | only when the task is about looks; 800 px PNG, look once |
| 6 | `tools/e2e <test>` | minutes | orchestrators/W9 only: real Synapse in docker (`testing/`) |

Never run the app by hand, `cargo build --workspace`, or bare `cargo test` (W9 and CI
do the full runs). Heavy commands share one machine-wide build lock (`tools/cargo`):
use a 600000 ms Bash timeout, and on `BUSY` (exit 75) just run the command again.

## What to test where

- **core**: behaviour against `MatrixMockServer` (mock only the endpoints used); one
  test per behaviour, plus the failure case (HTTP error, missing data, timeout).
- **ui**: `update` logic as plain unit tests (Message in → state/command out); the view
  through `tools/ui-dump` against fixtures (empty, loading, error, long content).
- **platform**: the trait through its `Memory`/`Noop` impl; the real impl on CI.
- **W10 mods**: port the elements-modding `test.js` cases when they exist
  (autocorrect, message-subscriptions).

## Tools status (delete this section once W5.1 and W9.3 are done)

`tools/check` exists. `tools/ui-dump` and `tools/shot` are built by W5.1, `tools/e2e` by
W9.3 on top of W0.6. Until then, UI tasks verify with step 1 only and say so.

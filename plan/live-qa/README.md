# Live QA: how to drive Lattice from bash

You test one area of the real app (headless, against the local test homeserver) with `tools/drive`.
Run everything from the repo root. Each command prints a short reply (at most 20 lines).

## Sessions
- Build once if `tools/drive ls` fails with "no binary": `tools/drive build` (slow, 600000 ms timeout).
- Start: `tools/drive start <area>-alice --user alice` (signs in by itself, ~10 s), and
  `tools/drive start <area>-bob --user bob` for a second person. Without `--user` you get a signed-out app.
- Stop: `tools/drive stop <area>-alice` (and `-bob`) (only your own; never `stop --all`, other lanes share the machine). `tools/drive ls` lists running ones.
- Restart: `tools/drive restart <area>-alice` (stop, then start again with the data kept), for reconnect checks.
  A restored session needs no sign-in: the reply says `already signed in as alice (session restored, ...)`.
  The device is the same, so the history from before the restart still decrypts.
- Data persists per name: `target/drive/<name>/` keeps its profile, secrets and shots across stop and start.
  Starting with `--user <other>` on another account's data is refused: add `--fresh`.
- `--fresh`: `tools/drive start <name> --user alice --fresh` wipes the instance first (a new device, a sign-in).
  `tools/drive stop <name> --fresh` stops and wipes it: use it to clean up at the end.
- Location: the headless app has no position by default. Start with
  `LATTICE_DRIVE_POSITION_FILE=/tmp/<name>.pos tools/drive start <name> ...` and write `lat,lon` to that file
  (read at each update, so rewriting it moves you), or `LATTICE_DRIVE_POSITION=48.85,2.35` for a fixed one.
- Always stop your sessions at the end, even after a failure (`stop --fresh` when the data is not needed).

## Commands (`tools/drive <name> <cmd>`)
- `tree [N]`: on-screen texts, inputs, scrollables, and icon buttons with no text as `button (icon) @x,y WxH`. Example: `tools/drive x-alice tree 20`
- `find "text"`: count of matches with bounds. Example: `... find "Welcome"`
- `click "text" [nth]`: click a text (exact, else containing). While a modal or menu is open, only its texts
  count: a text behind it is `ERR ... (behind overlay)`, so the click cannot close the overlay by accident.
  Example: `... click "Continue"`
- `click X Y`: click a point. Example: `... click 906 180`
- `rclick "text" [nth]` / `rclick X Y`: right-click (opens context menus, e.g. a room row). Example: `... rclick "General"`
- `hover "text" [nth]` / `hover X Y`: rest the pointer there, then list what appeared (hover-only buttons on timeline rows). Example: `... hover "hello" 2`
- `drag X1 Y1 X2 Y2`: left press at the first point, move in 5 steps, release. Example: `... drag 200 400 200 300`
- `click "#input" [nth]`: focus a text input. Example: `... click "#input" 1`
- `type "text"`: type into the focused input. With no focused input it is `ERR` and lists the visible inputs.
  Example: `... type "polish ok"`
- `key <name> [ctrl|shift|alt|cmd]...`: Example: `... key enter`, `... key a ctrl`
- `wait "text" [secs]`: until on screen (default 10 s). Example: `... wait "Welcome" 20`
- `gone "text" [secs]`: until no longer on screen. Example: `... gone "Checking the server" 10`
- `scroll DY [X Y]`: positive DY up, negative down. Example: `... scroll -5`
- `shot [label]`: PNG of the window, prints its path. Example: `... shot login-form`
- `pick <path>...`: the next file dialog answers with these files. Example: `... pick /abs/a.png`
- `drop <path>`: drop a file on the window. Example: `... drop /abs/a.png`
- `notifications`: desktop notifications since the last call, then cleared. Example: `... notifications`
- `clipboard [text]`: read, or set. Example: `... clipboard hello`
- `resize W H`: Example: `... resize 900 700`
- `sleep MS`: let the app run (max 30000). Example: `... sleep 1500`
- `login [user [password]]`: finish a browser sign-in. Example: `... login bob`
- `quit`: the app exits (prefer `tools/drive stop`).

Every reply also lists new toasts as `toast: "..."` (the bottom-right notices).

## Bad network (faultproxy)
`tools/faultproxy` (stdlib Python) sits between the app and the homeserver and makes the network bad: latency, 5xx
errors, TCP resets, stalls, bandwidth caps. The app uses sliding sync (`POST .../org.matrix.simplified_msc3575/sync`).
- Start: `tools/faultproxy start` (background, port 8018 -> http://localhost:8008, idempotent; `--port`, `--upstream`).
  Then `tools/drive start <name> --user <area>a --fresh --hs http://localhost:8018`: the sign-in types the proxy as the
  server (checks and seeding still use localhost:8008). `.well-known`, `/versions` and `auth_metadata` are rewritten
  so all later homeserver traffic (sync, send, media, livekit jwt) comes back through the proxy.
- Presets: `tools/faultproxy set <preset>`, takes effect at once, no restart of the app or proxy:
  `ok` (nothing), `slow` (2-5 s per request), `flaky` (20% 502/503/504, 3% reset), `timeout` (both sync endpoints
  accept and never answer, the rest is normal), `down` (every connection reset), `slow-media` (20 KB/s on
  `/_matrix/media` and `/_matrix/client/v1/media`, up and down). `set <file.json>` uses your own rules.
  `tools/faultproxy show` prints the active rules, `status` the daemon, log: `target/faultproxy/log.txt`.
- `target/faultproxy/rules.json` (re-read when its mtime changes; longest matching prefix wins, `""` = all paths,
  every key of a rule is optional; `"down": true` resets everything):
  `{"down":false,"rules":[{"prefix":"/_matrix/client/v3/sync","latency_ms":[min,max],"error_rate":0.2,`
  `"error_status":[502,503,504],"reset_rate":0.0,"stall":false,"bandwidth_kbps":20}]}`
  `stall` holds the request until the client closes it or the rules change (then it is handled by the new rules).
- Bypasses the proxy: MAS (http://localhost:18080: OIDC sign-in, token refresh, account page) and the browser step
  (`login`). The issuer in `auth_metadata` is `http://localhost:18080/` and is also baked into the tokens and
  the registered client, so proxying MAS means an issuer rewrite (OIDC mismatch risk): not done. `down` therefore does not stop token refresh.
  Livekit media (UDP/7880) is not proxied either; only the `/livekit/jwt` call is.
- Several testers at once: each uses its own proxy, `export FAULTPROXY_NAME=<name>` (state in `target/faultproxy/<name>/`)
  and `--port <own port>` on `start` (the rules are per proxy, so presets do not collide). Use the same env var for `set`/`stop`.
- Stop: `tools/faultproxy stop` at the end, and `tools/drive stop <name> --fresh` (only your own sessions).
  A restarted app (`tools/drive restart <name>`) keeps the proxy URL it signed in with.

## Tips
- Run `tree` before you click, to get the exact texts and bounds.
- Icon buttons have no text: click their centre, from the tree bounds `@x,y WxH` (centre = x+W/2, y+H/2). Labelled ones show as `label "…"`, unlabelled ones as `button (icon)`.
- Use `wait "text"` or `gone "text"` instead of `sleep`. `sleep` is for "nothing happens" checks.
- `shot` only when it helps: a bug, a layout question, or a result you must show. Note the path.
  Numbering goes on across restarts (`shots/` is kept), so no shot is overwritten.
- The composer has no text in `tree`: click its position (the bar at the bottom of the timeline) or the `Send message` button.
- A banner ("Verify this device") can cover rows: click its `Later` first.
- Text in `find` may come from the room list, not the timeline: check the pane you mean.

## Isolation (wave 2+)
- Each area uses fresh users: `tools/drive start <area>-a --user <area>a --fresh` (registered automatically),
  not the shared alice/bob. Only checks that need the seeded rooms use alice and bob.
- Other testers run at the same time. Do not use General unless a check needs a public room: `<area>a` creates
  `<area>-qa` (private), invites `<area>b`, which accepts. Prefix every message with `<area>-<n>`.
- The room list preview also matches `find`/`wait`: check the x of the match (room list x < 390, timeline > 390).
- Dismiss the "Verify this device" banner with `click "Later"` right after start.
- The DM alice↔bob is a real DM (People filter) since `m.direct` is seeded.

## Rules
- One area per tester. At most two sessions, named `<area>-a` and `<area>-b` (fresh users; alice/bob only for seeded-room checks).
- Never edit code, plan files or config. Only write your report file.
- Use only the test accounts: fresh `<area>a`/`<area>b` (password `<user>-password`), and alice/bob only for seeded-room checks. Never the real accounts of anyone.
- Keep your screenshots under `target/drive/<session>/shots/` (the tool puts them there).

## Report: `plan/live-qa/<area>.md`
Line 1-3 header, then one line per check, in the order listed:

```
Date: 2026-11-28   Commit: <short sha>   Tester: <your label>
Sessions: <area>-alice, <area>-bob
C1 | ok | steps: ... | expected: ... | got: ... | shot: -
C2 | BUG(med) | steps: ... | expected: ... | got: ... | shot: target/drive/x-alice/shots/002-x.png
C3 | SKIP | steps: ... | expected: ... | got: why it was skipped | shot: -
```
- Status: `ok`, `BUG(high|med|low)` (high = data loss, crash, cannot sign in or send; med = wrong result with a workaround; low = cosmetic), or `SKIP` (with the reason).
- Fill in the `TODO` lines you are given: replace `TODO` with the status, and fill `got` and `shot`.
- Keep each line to one line. Put longer detail in a bug note below the table, not in the line.

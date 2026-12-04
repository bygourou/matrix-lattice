# Numbers in the README: how they were measured

Date: 2026-11-29. Code: `main` at `e16b4fc` (the README branch adds a one-line room header fix, see its
log). **These numbers were measured at `e16b4fc`, before the memory reduction in `01068be8` (ws/rel-mem); re-measure pending.** Machine: AMD Ryzen 7 7735HS (16 threads), 14 GB RAM, Linux 7.0 (Ubuntu). Other builds ran on it
at times (load 0.7 to 8 during the session, 1 to 2 for the readings).
This is not a benchmark suite: one machine, few runs, honest rounding.

## Lattice

Build: `tools/cargo build -p app --release --features drive` (Rust 1.99, the workspace's default
release profile: no LTO, no strip; default features: tray, audio, video, calls, search-index).
`drive` only adds the headless control socket the screenshots use; the code is otherwise the same.

Run: `LATTICE_DRIVE_BIN=target/release/lattice tools/drive start rel --user show-ana`, against the local
test homeserver (`testing/`), on the demo account made by `testing/seed-demo.sh` (`DEMO_PREFIX=show`):
9 rooms in 3 spaces plus 2 direct chats, a few messages each, no encryption, avatars.
The drive harness renders with the **software** renderer (`ICED_BACKEND=tiny-skia`, no window shown).
A normal run draws on the GPU (wgpu), which adds some driver memory that these figures do not include.

| Measure | How | Result |
|---|---|---|
| Idle memory | `VmRSS` and `Pss` of the process from `/proc/<pid>`, 60 s after the session was restored and the room list showed | 208 MB RSS (193 MB PSS) |
| Same, rooms opened | after opening Engineering then Design review, 30 s idle | 221 MB RSS (206 MB PSS), peak (`VmHWM`) 227 MB |
| Right after a first sign-in | fresh device, same reading | 255 MB RSS |
| Cold start | process spawn until the room list rows are on screen (polling `find "Chloé Martin"` every ~50 ms); session restored, store on disk; 6 runs | 0.50 to 0.60 s (window up at ~0.16 s) |
| Binary | `ls -l target/release/lattice`, and `strip` on a copy | 267 MB, 187 MB stripped |

Also run: `tools/perf core` (a device with **500 rooms**, headless core only, no UI, in the dev test
profile): cold start 183 ms (budget 1000), idle RSS 137.9 MB (budget 200), A to Z sort 1 ms.
The core is the part that grows with the account; the UI adds the window, fonts and images.

## Element Desktop (Nightly), Em's own running instance

`/opt/Element-Nightly/element-desktop-nightly*`: 9 processes (main, 3 zygotes, GPU, network and audio
utilities, renderer), started 09:23, measured between 09:46 and 10:06 without touching the window.
Memory summed over all its processes from `/proc/<pid>/smaps_rollup`:

| When | RSS (sum) | PSS (sum) | Swapped out |
|---|---|---|---|
| 2 minutes after start, still loading | 979 MB | 541 MB | not read |
| 23 minutes, idle | 505 MB | 215 MB | not read |
| 42 to 43 minutes, idle (the system had swapped it out) | 224 to 272 MB | 106 to 152 MB | 329 to 373 MB |

RSS adds the pages the processes share once per process and drops what the kernel swapped out, so
neither the RSS sum nor the PSS alone is the footprint. The fair figure is PSS plus swap: about
480 to 490 MB in the idle readings (106 + 373, 121 + 371, 152 + 329). Lattice had no swap, so its
PSS is its footprint (193 to 206 MB).

Install size: `du -sh /opt/Element-Nightly` = 765 MB (Electron, unpacked).

### What does not compare

- The account. Element holds Em's real account (its profile directory is 1.1 GB; the room count was not
  inspected and nobody's messages were read). The Lattice figure is an 11-chat demo account. A large
  account grows both clients (Lattice's core alone with 500 rooms is above), so the memory comparison
  favours Lattice on data volume.
- The renderer. Lattice was measured with software rendering, Element draws on the GPU.
- Nightly is a development build of Element Desktop, not the stable release.
- Cold start was **not** measured for Element (its window is Em's and must not be restarted). The
  README makes no start-time comparison.
- Element Web in headless Chromium was not run: Element Desktop is the real thing.

## Reproduce

```bash
cd testing && DEMO_PREFIX=show ./seed-demo.sh          # the demo account
tools/cargo build -p app --release --features drive
export LATTICE_DRIVE_BIN=$PWD/target/release/lattice
tools/drive start rel --user show-ana                  # then idle 60 s
pid=$(cat target/drive/rel/pid); grep VmRSS /proc/$pid/status; grep Pss: /proc/$pid/smaps_rollup
tools/perf core                                        # 500-room core budgets
```

Element: `for p in $(pgrep -f element-desktop-nightly); do grep -E '^(Rss|Pss|Swap):' /proc/$p/smaps_rollup; done`,
then sum each column.

# Test homeserver

Synapse (simplified sliding sync, built in) with authentication delegated to MAS
(Matrix Authentication Service, OIDC), for end-to-end tests (`tools/e2e`, W9.3) and
manual runs. Needs Docker with Compose v2, `python3` with PyYAML, `curl` and `jq`.

```bash
testing/up.sh && testing/seed.sh
```

| What | Where |
|---|---|
| Homeserver URL (give this to the client) | `http://localhost:8008` (server name `localhost`) |
| MAS (OIDC issuer, login pages) | `http://localhost:18080` |
| Users | `@alice:localhost` / `alice-password`, `@bob:localhost` / `bob-password` |
| Rooms | `#general:localhost` (public, both joined, 2 messages), "Random" (bob invited), encrypted DM alice ↔ bob |

## How it fits together

- `proxy` (nginx, port 8008) is the client-facing URL: `/_matrix/client/*/login`,
  `logout` and `refresh` go to MAS (its compatibility layer, so password login works),
  everything else to Synapse.
- Synapse delegates auth to MAS (`matrix_authentication_service` in its config) and
  advertises it through `/_matrix/client/unstable/org.matrix.msc2965/auth_metadata`, so
  OIDC login with dynamic client registration works (W1.5).
- One server per machine, shared by every worktree. Always start it with `testing/up.sh`: it runs
  in the worktree that owns the containers. A bare `docker compose up` from another worktree
  recreates them on that worktree's empty `data/`.
- `setup.sh` generates the keys and secrets once into `data/` (git-ignored), then
  applies the overrides: `mas-overrides.yaml` is merged into `data/mas/config.yaml` on
  every run, Synapse's `homeserver.yaml` is patched once (MAS, public URL, relaxed rate
  limits).
- The shared secret `lattice-dev-shared-secret` is for this local setup only.

## Calls (W8)

- `livekit` (SFU) is reached through `proxy` on `http://localhost:7880`. Media uses
  `7881/tcp` and `50100-50109/udp` on the host.
- `lk-jwt` (LiveKit JWT from a Matrix OpenID token) runs in the proxy's network
  namespace and is served at `http://localhost:8008/livekit/jwt`. It checks tokens
  over federation on `localhost:8448` (self-signed cert in `data/certs`).
- `lk-jwt` is also a Synapse appservice (`data/synapse/lk-jwt-registration.yaml`,
  generated): Synapse proxies `/_matrix/client/*/rtc/livekit/*` (MSC4195 `get_token`,
  `delegate_delayed_leave`) to it, which Element Call requires.
- New rooms put `org.matrix.msc3401.call.member` at power level 0, so every member can
  join a call (Synapse `default_power_level_content_override`). Rooms created before
  that keep their power levels.
- Element Web is at `http://localhost:18081`, with Element Call as the only call
  provider (`element-web/config.json`).
- Existing installs: rerun `./setup.sh` (it patches Synapse's config), then
  `docker compose up -d && docker compose restart synapse`.
- Interop test: open `http://localhost:18081`, log in as bob, start a call in a room
  shared with alice.

## Day to day

- Stop: `docker compose down` (data kept). Reset everything:
  `docker compose down -v && rm -rf data && ./setup.sh`.
- After editing `mas-overrides.yaml`: `./setup.sh && docker compose up -d --force-recreate mas`,
  then `docker compose restart synapse` (Synapse caches MAS's metadata at start).
- Logs: `docker compose logs -f synapse mas`.
- Versions are pinned in `docker-compose.yml` (`SYNAPSE_TAG`, `MAS_TAG` override them).

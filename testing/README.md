# Test homeserver

Synapse (simplified sliding sync, built in) with authentication delegated to MAS
(Matrix Authentication Service, OIDC), for end-to-end tests (`tools/e2e`, W9.3) and
manual runs. Needs Docker with Compose v2, `python3` with PyYAML, `curl` and `jq`.

```bash
cd testing && ./setup.sh && docker compose up -d && ./seed.sh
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
- `setup.sh` generates the keys and secrets once into `data/` (git-ignored), then
  applies the overrides: `mas-overrides.yaml` is merged into `data/mas/config.yaml` on
  every run, Synapse's `homeserver.yaml` is patched once (MAS, public URL, relaxed rate
  limits).
- The shared secret `lattice-dev-shared-secret` is for this local setup only.

## Day to day

- Stop: `docker compose down` (data kept). Reset everything:
  `docker compose down -v && rm -rf data && ./setup.sh`.
- After editing `mas-overrides.yaml`: `./setup.sh && docker compose up -d --force-recreate mas`,
  then `docker compose restart synapse` (Synapse caches MAS's metadata at start).
- Logs: `docker compose logs -f synapse mas`.
- Versions are pinned in `docker-compose.yml` (`SYNAPSE_TAG`, `MAS_TAG` override them).

#!/usr/bin/env bash
# Legacy test homeserver (classic /sync): Synapse 1.88 on SQLite, no MAS, no simplified
# sliding sync. Brings the `legacy` compose profile up on http://localhost:8018 (server
# name legacy.localhost), generates the config into data/legacy once (git-ignored), and
# registers legacy-alice / legacy-bob through the shared-secret admin endpoint.
# Safe to rerun: an existing config and user are kept. Then ./seed-legacy.sh.
# Stop: docker compose --profile legacy stop synapse-legacy (name the service: a bare
# `--profile legacy stop` stops the whole testing project, main stack included).
set -euo pipefail
cd "$(dirname "$0")"
HS=http://localhost:8018
SERVER_NAME=legacy.localhost
SHARED_SECRET=lattice-legacy-dev-shared-secret # local test homeserver only
export LATTICE_UID LATTICE_GID
LATTICE_UID=$(id -u)
LATTICE_GID=$(id -g)
command -v jq >/dev/null || { echo "setup-legacy.sh: jq is required" >&2; exit 2; }
mkdir -p data/legacy

if [ ! -f data/legacy/homeserver.yaml ]; then
  docker compose --profile legacy run --rm --no-deps \
    -e SYNAPSE_SERVER_NAME="$SERVER_NAME" -e SYNAPSE_REPORT_STATS=no synapse-legacy generate
  echo "legacy synapse config generated"
fi
# The 1.88 image's `generate` mode writes its files as root (setup.sh's element-hq image does
# not): give them back so the patch below (and the server, running as your uid) can write.
docker compose --profile legacy run --rm --no-deps --entrypoint chown synapse-legacy \
  -R "$LATTICE_UID:$LATTICE_GID" /data

# Patched on every run so existing installs get it too (idempotent, like setup.sh).
# Only keys Synapse 1.88 knows: no rc_room_creation or MAS/MSC4143 settings from setup.sh.
python3 - data/legacy/homeserver.yaml "$SHARED_SECRET" <<'EOF'
import sys, yaml
path, secret = sys.argv[1], sys.argv[2]
cfg = yaml.safe_load(open(path))
fast = {"per_second": 1000, "burst_count": 1000}
cfg.update({
    "public_baseurl": "http://localhost:8018/",
    # Shared-secret registration (register_new_matrix_user) plus password login. Open
    # registration must be opted into explicitly on 1.88 or Synapse refuses to start.
    "registration_shared_secret": secret,
    "enable_registration": True,
    "enable_registration_without_verification": True,
    "allow_guest_access": False,
    # Local-only server name: never try to federate.
    "suppress_federation_dns_failure": True,
    "trusted_key_servers": [],
    # Tests send fast; production limits would make them flaky.
    "rc_message": fast,
    "rc_joins": {"local": fast, "remote": fast},
    "rc_invites": {"per_room": fast, "per_user": fast, "per_issuer": fast},
    "rc_login": {"address": fast, "account": fast, "failed_attempts": fast},
})
yaml.safe_dump(cfg, open(path, "w"), sort_keys=False)
EOF

docker compose --profile legacy up -d --force-recreate synapse-legacy

echo "waiting for the legacy homeserver at $HS"
for _ in $(seq 1 90); do
  curl -fsS "$HS/_matrix/client/versions" >/dev/null 2>&1 && break
  sleep 1
done
versions=$(curl -fsS "$HS/_matrix/client/versions") || {
  echo "setup-legacy.sh: legacy homeserver not up at $HS: docker compose --profile legacy logs synapse-legacy" >&2
  exit 1
}
echo "versions: $versions"
if echo "$versions" | jq -e '.unstable_features | has("org.matrix.simplified_msc3575")' >/dev/null; then
  echo "setup-legacy.sh: FAIL: $HS advertises org.matrix.simplified_msc3575" \
    "(simplified sliding sync): this is not a classic /sync server" >&2
  exit 1
fi
echo "versions check: org.matrix.simplified_msc3575 absent (classic /sync only)"

register() { # localpart password (an existing user is kept; its password must match)
  if docker compose --profile legacy exec -T synapse-legacy \
      register_new_matrix_user -c /data/homeserver.yaml \
      -u "$1" -p "$2" --no-admin http://localhost:8008 >/dev/null 2>&1; then
    return 0
  fi
  curl -fsS -X POST "$HS/_matrix/client/v3/login" -H 'Content-Type: application/json' \
    -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$1\"},\"password\":\"$2\"}" \
    >/dev/null || {
      echo "setup-legacy.sh: user $1 exists but the password does not match (reset data/legacy)" >&2
      exit 1
    }
}

register legacy-alice alice-password
register legacy-bob bob-password
echo "users: @legacy-alice:$SERVER_NAME / alice-password, @legacy-bob:$SERVER_NAME / bob-password"
echo "setup-legacy done: ./seed-legacy.sh"

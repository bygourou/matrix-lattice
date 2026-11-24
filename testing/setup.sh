#!/usr/bin/env bash
# One-time setup of the test homeserver: generates Synapse and MAS configs (keys and
# secrets) into testing/data/ (git-ignored), then applies the Lattice test overrides.
# Safe to rerun: existing configs are kept. Reset: docker compose down -v && rm -rf data
set -euo pipefail
cd "$(dirname "$0")"
export LATTICE_UID LATTICE_GID
LATTICE_UID=$(id -u)
LATTICE_GID=$(id -g)
mkdir -p data/synapse data/mas

if [ ! -f data/synapse/homeserver.yaml ]; then
  docker compose run --rm --no-deps \
    -e SYNAPSE_SERVER_NAME=localhost -e SYNAPSE_REPORT_STATS=no synapse generate
  python3 - data/synapse/homeserver.yaml <<'EOF'
import sys, yaml
path = sys.argv[1]
cfg = yaml.safe_load(open(path))
cfg.pop("registration_shared_secret", None)  # MAS owns registration
fast = {"per_second": 1000, "burst_count": 1000}
cfg.update({
    "public_baseurl": "http://localhost:8008/",
    "serve_server_wellknown": True,
    "matrix_authentication_service": {
        "enabled": True,
        "endpoint": "http://mas:8080/",
        "secret": "lattice-dev-shared-secret",
    },
    # Tests send fast; production limits would make them flaky.
    "rc_message": fast,
    "rc_joins": {"local": fast, "remote": fast},
    "rc_invites": {"per_room": fast, "per_user": fast, "per_issuer": fast},
    "rc_room_creation": fast,
    "rc_login": {"address": fast, "account": fast, "failed_attempts": fast},
    # Synapse denies room directory publication by default since 1.164 (F44 e2e).
    "room_list_publication_rules": [{"action": "allow"}],
    # QR login (MSC4108 rendezvous) and dehydrated devices (MSC3814), F67; QR needs MAS (above).
    "experimental_features": {"msc4108_enabled": True, "msc3814_enabled": True},
})
yaml.safe_dump(cfg, open(path, "w"), sort_keys=False)
EOF
  echo "synapse config generated"
fi

# Calls (W8) patch, on every run so existing installs get it too. Idempotent.
python3 - data/synapse/homeserver.yaml <<'EOF'
import sys, yaml
path = sys.argv[1]
cfg = yaml.safe_load(open(path))
# Tells clients where the LiveKit JWT service is (MatrixRTC foci), via nginx on :8008.
cfg["extra_well_known_client_content"] = {
    "org.matrix.msc4143.rtc_foci": [
        {"type": "livekit", "livekit_service_url": "http://localhost:8008/livekit/jwt"},
    ],
}
exp = cfg.get("experimental_features") or {}
exp.update({
    # Room summary, used by Element Call.
    "msc3266_enabled": True,
    # Delayed events, so a call member leaves when the client disconnects.
    "msc4140_enabled": True,
    # state_after in sync, needed by Element Call.
    "msc4222_enabled": True,
})
cfg["experimental_features"] = exp
# Delayed events (MSC4140) limits, with the same relaxed rate limits as the tests.
cfg["max_event_delay_duration"] = "24h"
cfg["rc_delayed_event_mgmt"] = {"per_second": 1000, "burst_count": 1000}
yaml.safe_dump(cfg, open(path, "w"), sort_keys=False)
EOF

# Self-signed cert for nginx's federation listener (:8448), which lk-jwt-service
# uses to check OpenID tokens for `localhost`.
mkdir -p data/certs
if [ ! -f data/certs/cert.pem ]; then
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj /CN=localhost \
    -addext subjectAltName=DNS:localhost \
    -keyout data/certs/key.pem -out data/certs/cert.pem 2>/dev/null
  echo "tls cert generated (data/certs)"
fi

if [ ! -s data/mas/generated.yaml ]; then
  docker compose run --rm --no-deps -T mas config generate > data/mas/generated.yaml
  echo "mas config generated"
fi

# config.yaml = generated (keys, secrets) + mas-overrides.yaml (dicts merged, lists
# replaced). Rebuilt on every run, so edits to the overrides apply after a restart.
python3 - data/mas/generated.yaml mas-overrides.yaml data/mas/config.yaml <<'EOF'
import sys, yaml
def merge(base, over):
    for k, v in over.items():
        both_dicts = isinstance(v, dict) and isinstance(base.get(k), dict)
        base[k] = merge(base[k], v) if both_dicts else v
    return base
gen, over, out = sys.argv[1:]
cfg = merge(yaml.safe_load(open(gen)), yaml.safe_load(open(over)))
yaml.safe_dump(cfg, open(out, "w"), sort_keys=False)
EOF
echo "setup done: docker compose up -d && ./seed.sh"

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
    # Appservice scopes + /rtc/livekit proxying to lk-jwt-service: Element Call calls
    # /_matrix/client/*/rtc/livekit/* (MSC4195) on the homeserver and gives up on 404.
    "msc4502_enabled": True,
    "msc4512_enabled": True,
    # GET /_matrix/client/unstable/org.matrix.msc4143/rtc/transports, where current
    # Element Call discovers the SFU (it ignores the well-known rtc_foci).
    "msc4143_enabled": True,
})
cfg["experimental_features"] = exp
# Transports for that endpoint (synapse/config/matrixrtc.py): `url` = the SFU, used
# with the homeserver get_token (MSC4195); `livekit_service_url` = lk-jwt, older flow.
cfg["matrix_rtc"] = {"transports": [{
    "type": "livekit",
    "url": "ws://localhost:7880",
    "livekit_service_url": "http://localhost:8008/livekit/jwt",
}]}
# Delayed events (MSC4140) limits, with the same relaxed rate limits as the tests.
cfg["max_event_delay_duration"] = "24h"
cfg["rc_delayed_event_mgmt"] = {"per_second": 1000, "burst_count": 1000}
# lk-jwt-service registered as an appservice (file written below, /data = data/synapse).
cfg["app_service_config_files"] = ["/data/lk-jwt-registration.yaml"]
# New rooms let every member join calls (call.member at PL 0), like Element Web does;
# the other values are Synapse's defaults (the override replaces the whole dict).
events = {
    "m.room.avatar": 50, "m.room.canonical_alias": 50, "m.room.encryption": 100,
    "m.room.history_visibility": 100, "m.room.name": 50, "m.room.power_levels": 100,
    "m.room.server_acl": 100, "m.room.tombstone": 150,
    "org.matrix.msc3401.call.member": 0,
}
cfg["default_power_level_content_override"] = {
    p: {"events": events} for p in ("private_chat", "trusted_private_chat", "public_chat")
}
yaml.safe_dump(cfg, open(path, "w"), sort_keys=False)
EOF

# lk-jwt-service appservice registration (random dev tokens), read by Synapse and lk-jwt.
if [ ! -f data/synapse/lk-jwt-registration.yaml ]; then
  python3 - data/synapse/lk-jwt-registration.yaml <<'EOF'
import sys, yaml, secrets
reg = {
    "id": "lk-jwt-service",
    "as_token": secrets.token_hex(24),
    "hs_token": secrets.token_hex(24),
    "sender_localpart": "_lk_jwt_service",
    "namespaces": {"users": [{"exclusive": False, "regex": ".*"}]},
    "url": None,
    "io.element.msc4502.scopes": ["urn:matrix:client:io.element.msc4502:rooms:is_joined"],
    "io.element.msc4512.proxy_prefix": "rtc/livekit",
    # lk-jwt listens on :8080 in the proxy container's network namespace.
    "io.element.msc4512.proxy_url": "http://proxy:8080",
}
yaml.safe_dump(reg, open(sys.argv[1], "w"), sort_keys=False)
EOF
  echo "lk-jwt appservice registration generated"
fi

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

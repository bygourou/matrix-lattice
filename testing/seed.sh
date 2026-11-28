#!/usr/bin/env bash
# Seeds the running test homeserver: users alice and bob, a public room, a pending
# invite and an encrypted DM. Run once after `docker compose up -d`. An existing user is kept (its
# password must be the one above: the login step fails otherwise). Reset everything with
# `docker compose down -v && rm -rf data && ./setup.sh`.
set -euo pipefail
cd "$(dirname "$0")"
HS=http://localhost:8008
command -v jq >/dev/null || { echo "seed.sh: jq is required" >&2; exit 2; }

echo "waiting for the homeserver"
for _ in $(seq 1 90); do
  curl -fsS "$HS/_matrix/client/versions" >/dev/null 2>&1 && break
  sleep 1
done
curl -fsS "$HS/_matrix/client/versions" >/dev/null

register() { # user password (an existing user is kept)
  docker compose exec -T mas mas-cli manage register-user --yes \
    --ignore-password-complexity --password "$2" "$1" >/dev/null 2>&1 || true
}
login() { # user password -> access token
  curl -fsS -X POST "$HS/_matrix/client/v3/login" -H 'Content-Type: application/json' \
    -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$1\"},\"password\":\"$2\"}" \
    | jq -er .access_token
}
api() { # method token path [json]
  curl -fsS -X "$1" -H "Authorization: Bearer $2" -H 'Content-Type: application/json' \
    "$HS/_matrix/client/v3$3" -d "${4:-{\}}"
}
txn=0
say() { # token room text
  txn=$((txn + 1))
  api PUT "$1" "/rooms/$2/send/m.room.message/seed$txn$RANDOM" \
    "{\"msgtype\":\"m.text\",\"body\":\"$3\"}" >/dev/null
}

register alice alice-password
register bob bob-password
alice=$(login alice alice-password)
bob=$(login bob bob-password)
echo "users: @alice:localhost / alice-password, @bob:localhost / bob-password"

general=$(api POST "$alice" /createRoom \
  '{"name":"General","room_alias_name":"general","preset":"public_chat","topic":"Lattice test room"}' \
  | jq -er .room_id)
api POST "$bob" "/join/$general" >/dev/null
say "$alice" "$general" "Hello from alice"
say "$bob" "$general" "Hi alice, bob here"

random=$(api POST "$alice" /createRoom \
  '{"name":"Random","preset":"private_chat","invite":["@bob:localhost"]}' | jq -er .room_id)

dm=$(api POST "$alice" /createRoom \
  '{"preset":"trusted_private_chat","is_direct":true,"invite":["@bob:localhost"],
    "initial_state":[{"type":"m.room.encryption","state_key":"",
      "content":{"algorithm":"m.megolm.v1.aes-sha2"}}]}' | jq -er .room_id)
api POST "$bob" "/join/$dm" >/dev/null
# `is_direct` only marks the invite: clients (Element, Lattice) read DMs from `m.direct`.
api PUT "$alice" "/user/@alice:localhost/account_data/m.direct" "{\"@bob:localhost\":[\"$dm\"]}" >/dev/null
api PUT "$bob" "/user/@bob:localhost/account_data/m.direct" "{\"@alice:localhost\":[\"$dm\"]}" >/dev/null

echo "rooms: General $general (#general:localhost, joined by both), Random $random (bob invited), encrypted DM $dm"

#!/usr/bin/env bash
# Seeds the legacy homeserver (setup-legacy.sh): a public room with 60 messages, an
# encrypted DM with bob, a space with one child room, an encrypted room, a pending
# invite for bob, and 55 small rooms for paging. Idempotent: rooms are found by alias
# (or m.direct for the DM), bob's joins/invite are re-asserted, and the 60 messages are
# only sent when fewer than 60 are already there. Safe to run twice.
set -euo pipefail
cd "$(dirname "$0")"
HS=http://localhost:8018
SERVER_NAME=legacy.localhost
ALICE="@legacy-alice:$SERVER_NAME"
BOB="@legacy-bob:$SERVER_NAME"
command -v jq >/dev/null || { echo "seed-legacy.sh: jq is required" >&2; exit 2; }

echo "waiting for the legacy homeserver"
for _ in $(seq 1 90); do
  curl -fsS "$HS/_matrix/client/versions" >/dev/null 2>&1 && break
  sleep 1
done
curl -fsS "$HS/_matrix/client/versions" >/dev/null

login() { # user password -> access token
  curl -fsS -X POST "$HS/_matrix/client/v3/login" -H 'Content-Type: application/json' \
    -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$1\"},\"password\":\"$2\"}" \
    | jq -er .access_token
}
api() { # method token path [json]
  curl -fsS -X "$1" -H "Authorization: Bearer $2" -H 'Content-Type: application/json' \
    "$HS/_matrix/client/v3$3" -d "${4:-{\}}"
}
api_get() { # token path
  curl -fsS -H "Authorization: Bearer $1" "$HS/_matrix/client/v3$2"
}
room_by_alias() { # alias -> room_id, or empty when the alias does not exist yet
  local encoded
  encoded=$(printf '%s' "$1" | jq -sRr @uri)
  curl -fsS "$HS/_matrix/client/v3/directory/room/$encoded" 2>/dev/null \
    | jq -r '.room_id // empty' || true
}
# room_by_alias_or_create alias json-create-body -> room_id
room_by_alias_or_create() {
  local room_id
  room_id=$(room_by_alias "$1")
  if [ -z "$room_id" ]; then
    room_id=$(api POST "$alice" /createRoom "$2" | jq -er .room_id)
  fi
  printf '%s' "$room_id"
}
join() { # token room_id (joining an already-joined room is a no-op)
  api POST "$1" "/join/$2" >/dev/null
}
invite() { # token room_id user_id (re-inviting, or inviting a joined user, is a no-op)
  api POST "$1" "/rooms/$2/invite" "{\"user_id\":\"$3\"}" >/dev/null 2>&1 || true
}
say() { # token room txn text
  api PUT "$1" "/rooms/$2/send/m.room.message/$3" \
    "{\"msgtype\":\"m.text\",\"body\":\"$4\"}" >/dev/null
}

alice=$(login legacy-alice alice-password) || {
  echo "seed-legacy.sh: cannot log in as legacy-alice: run ./setup-legacy.sh first" >&2
  exit 1
}
bob=$(login legacy-bob bob-password) || {
  echo "seed-legacy.sh: cannot log in as legacy-bob: run ./setup-legacy.sh first" >&2
  exit 1
}
echo "users: $ALICE / alice-password, $BOB / bob-password"

# Public room, shared by both, with ~60 messages for timeline paging.
general=$(room_by_alias_or_create "#general:$SERVER_NAME" \
  "{\"name\":\"General (legacy)\",\"room_alias_name\":\"general\",\"preset\":\"public_chat\",\"topic\":\"Legacy test room\"}")
join "$bob" "$general"
have=$(api_get "$alice" "/rooms/$general/messages?dir=b&limit=100" \
  | jq '[.chunk[] | select(.type == "m.room.message" and (.content.body // "" | test("^Legacy seed message [0-9]+$")))] | length')
if [ "$have" -lt 60 ]; then
  for i in $(seq $((have + 1)) 60); do
    say "$alice" "$general" "legacy-seed-$i" "Legacy seed message $i"
  done
fi
echo "general: $general (#general:$SERVER_NAME, joined by both, 60 messages)"

# Encrypted DM alice <-> bob: reused through m.direct when it already exists.
dm=$(api_get "$alice" "/user/$ALICE/account_data/m.direct" 2>/dev/null \
  | jq -r --arg bob "$BOB" '.[$bob][0] // empty' || true)
if [ -z "$dm" ]; then
  dm=$(api POST "$alice" /createRoom \
    "{\"preset\":\"trusted_private_chat\",\"is_direct\":true,\"invite\":[\"$BOB\"],
      \"initial_state\":[{\"type\":\"m.room.encryption\",\"state_key\":\"\",
        \"content\":{\"algorithm\":\"m.megolm.v1.aes-sha2\"}}]}" | jq -er .room_id)
fi
join "$bob" "$dm"
api PUT "$alice" "/user/$ALICE/account_data/m.direct" "{\"$BOB\":[\"$dm\"]}" >/dev/null
api PUT "$bob" "/user/$BOB/account_data/m.direct" "{\"$ALICE\":[\"$dm\"]}" >/dev/null
echo "encrypted DM: $dm"

# Space with one child room.
space=$(room_by_alias_or_create "#legacy-space:$SERVER_NAME" \
  "{\"name\":\"Legacy Space\",\"room_alias_name\":\"legacy-space\",\"preset\":\"private_chat\",\"type\":\"m.space\"}")
child=$(room_by_alias_or_create "#legacy-space-child:$SERVER_NAME" \
  "{\"name\":\"Space Child (legacy)\",\"room_alias_name\":\"legacy-space-child\",\"preset\":\"private_chat\"}")
api PUT "$alice" "/rooms/$space/state/m.space.child/$child" \
  "{\"via\":[\"$SERVER_NAME\"]}" >/dev/null
api PUT "$alice" "/rooms/$child/state/m.space.parent/$space" \
  "{\"via\":[\"$SERVER_NAME\"],\"canonical\":true}" >/dev/null
echo "space: $space (#legacy-space:$SERVER_NAME) with child $child"

# Encrypted (non-DM) room.
encrypted=$(room_by_alias_or_create "#legacy-encrypted:$SERVER_NAME" \
  "{\"name\":\"Encrypted (legacy)\",\"room_alias_name\":\"legacy-encrypted\",\"preset\":\"private_chat\",\"invite\":[\"$BOB\"],
    \"initial_state\":[{\"type\":\"m.room.encryption\",\"state_key\":\"\",
      \"content\":{\"algorithm\":\"m.megolm.v1.aes-sha2\"}}]}")
invite "$alice" "$encrypted" "$BOB"
join "$bob" "$encrypted"
echo "encrypted room: $encrypted (#legacy-encrypted:$SERVER_NAME, joined by both)"

# Pending invite for bob (bob never joins this one).
pending=$(room_by_alias_or_create "#legacy-invite:$SERVER_NAME" \
  "{\"name\":\"Invite pending (legacy)\",\"room_alias_name\":\"legacy-invite\",\"preset\":\"private_chat\",\"invite\":[\"$BOB\"]}")
invite "$alice" "$pending" "$BOB"
echo "pending invite for bob: $pending (#legacy-invite:$SERVER_NAME)"

# 55 extra small rooms for room-list paging (>50).
for i in $(seq -w 1 55); do
  room_by_alias_or_create "#paging-$i:$SERVER_NAME" \
    "{\"name\":\"Paging room $i\",\"room_alias_name\":\"paging-$i\",\"preset\":\"private_chat\"}" >/dev/null
done
echo "paging rooms: 55 (#paging-01:$SERVER_NAME .. #paging-55:$SERVER_NAME)"

#!/usr/bin/env bash
# Seeds a clean, presentable demo on the running test homeserver (README screenshots):
# users demo-ana, demo-ben, demo-chloe (password <user>-password), three spaces (a project team,
# friends, a public community), rooms with realistic conversation (replies, reactions, an image,
# a poll (sent in the unstable MSC3381 form: the app did not show the stable m.poll.start), a thread, a code block) and avatars. Idempotent: a marker in demo-ana's account data
# makes a second run do nothing. Needs the stack from seed.sh (docker compose up), jq, curl and
# python3 with Pillow (avatars and the image; without Pillow the avatars and image are skipped).
# Sign in with `tools/drive start demo --user demo-ana`.
set -euo pipefail
cd "$(dirname "$0")"
HS=http://localhost:8008
# DEMO_PREFIX (default demo) names the users: <prefix>-ana, <prefix>-ben, <prefix>-chloe. A second
# prefix makes a second, independent demo (public room aliases get a "-<prefix>" suffix).
P=${DEMO_PREFIX:-demo}
SUF=; [ "$P" = demo ] || SUF="-$P"
command -v jq >/dev/null || { echo "seed-demo.sh: jq is required" >&2; exit 2; }
curl -fsS "$HS/_matrix/client/versions" >/dev/null || { echo "seed-demo.sh: homeserver not running" >&2; exit 2; }

register() { # user password
  docker compose exec -T mas mas-cli manage register-user --yes \
    --ignore-password-complexity --password "$2" "$1" >/dev/null 2>&1 || true
}
login() {
  curl -fsS -X POST "$HS/_matrix/client/v3/login" -H 'Content-Type: application/json' \
    -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$1\"},\"password\":\"$2\"}" \
    | jq -er .access_token
}
api() { # method token path [json]
  curl -fsS -X "$1" -H "Authorization: Bearer $2" -H 'Content-Type: application/json' \
    "$HS/_matrix/client/v3$3" -d "${4:-{\}}"
}
for u in ana ben chloe; do register "$P-$u" "$P-$u-password"; done
ANA=$(login $P-ana $P-ana-password)
BEN=$(login $P-ben $P-ben-password)
CHLOE=$(login $P-chloe $P-chloe-password)

if api GET "$ANA" "/user/@$P-ana:localhost/account_data/dev.lattice.demo_seeded" >/dev/null 2>&1; then
  echo "demo already seeded (@$P-ana:localhost / $P-ana-password)"
  exit 0
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# --- pictures (Pillow) -----------------------------------------------------------------------
have_pil=0
if python3 -c 'import PIL' 2>/dev/null; then have_pil=1; fi
make_avatar() { # file letter hex-colour
  python3 - "$1" "$2" "$3" <<'PY'
import sys
from PIL import Image, ImageDraw, ImageFont
path, letter, colour = sys.argv[1:4]
img = Image.new("RGB", (256, 256), "#" + colour)
d = ImageDraw.Draw(img)
try:
    font = ImageFont.load_default(size=140)
except TypeError:
    font = ImageFont.load_default()
d.text((128, 128), letter, fill="white", font=font, anchor="mm")
img.save(path)
PY
}
make_photo() { # file: a soft landscape-like illustration used as the shared image
  python3 - "$1" <<'PY'
import sys
from PIL import Image, ImageDraw
w, h = 960, 540
img = Image.new("RGB", (w, h))
d = ImageDraw.Draw(img)
for y in range(h):  # sky gradient
    t = y / h
    d.line([(0, y), (w, y)], fill=(int(250 - 90 * t), int(170 + 20 * t), int(120 + 100 * t)))
d.ellipse((650, 70, 770, 190), fill=(255, 236, 190))
for i, (col, base, amp) in enumerate([((90, 90, 150), 330, 90), ((60, 70, 120), 390, 70), ((35, 45, 85), 450, 50)]):
    pts = [(0, h)]
    for x in range(0, w + 1, 20):
        pts.append((x, base - amp * abs(((x / 160 + i * 0.7) % 2) - 1)))
    pts.append((w, h))
    d.polygon(pts, fill=col)
img.save(sys.argv[1])
PY
}
upload() { # token file mime -> mxc uri
  curl -fsS -X POST -H "Authorization: Bearer $1" -H "Content-Type: $3" --data-binary "@$2" \
    "$HS/_matrix/media/v3/upload?filename=$(basename "$2")" | jq -er .content_uri
}
set_profile() { # token user display-name colour
  api PUT "$1" "/profile/@$2:localhost/displayname" "{\"displayname\":\"$3\"}" >/dev/null
  if [ "$have_pil" = 1 ]; then
    make_avatar "$tmp/$2.png" "${3:0:1}" "$4"
    mxc=$(upload "$1" "$tmp/$2.png" image/png)
    api PUT "$1" "/profile/@$2:localhost/avatar_url" "{\"avatar_url\":\"$mxc\"}" >/dev/null
  fi
}
set_profile "$ANA" $P-ana "Ana Duval" 7c5cff
set_profile "$BEN" $P-ben "Ben Okafor" e07a3f
set_profile "$CHLOE" $P-chloe "Chloé Martin" 2fa58a

# --- helpers ---------------------------------------------------------------------------------
txn=0
tid() { txn=$((txn + 1)); echo "demo$txn$RANDOM"; }
send() { # token room content-json -> event id
  api PUT "$1" "/rooms/$2/send/${4:-m.room.message}/$(tid)" "$3" | jq -er .event_id
}
say() { send "$1" "$2" "$(jq -nc --arg b "$3" '{msgtype:"m.text",body:$b}')"; }
reply() { # token room event body
  send "$1" "$2" "$(jq -nc --arg b "$4" --arg e "$3" \
    '{msgtype:"m.text",body:$b,"m.relates_to":{"m.in_reply_to":{event_id:$e}}}')"
}
thread() { # token room root-event body
  send "$1" "$2" "$(jq -nc --arg b "$4" --arg e "$3" \
    '{msgtype:"m.text",body:$b,"m.relates_to":{rel_type:"m.thread",event_id:$e,is_falling_back:true,"m.in_reply_to":{event_id:$e}}}')"
}
react() { # token room event emoji
  send "$1" "$2" "$(jq -nc --arg k "$4" --arg e "$3" \
    '{"m.relates_to":{rel_type:"m.annotation",event_id:$e,key:$k}}')" m.reaction >/dev/null
}
mkroom() { # token json -> room id
  api POST "$1" /createRoom "$2" | jq -er .room_id
}
state() { # token room type state-key json
  api PUT "$1" "/rooms/$2/state/$3/$4" "$5" >/dev/null
}
room_avatar() { # token room letter colour
  [ "$have_pil" = 1 ] || return 0
  make_avatar "$tmp/room-$2.png" "$3" "$4"
  mxc=$(upload "$1" "$tmp/room-$2.png" image/png)
  state "$1" "$2" m.room.avatar "" "{\"url\":\"$mxc\"}"
}
join() { api POST "$1" "/join/$2" >/dev/null; }
invite() { api POST "$1" "/rooms/$2/invite" "{\"user_id\":\"$3\"}" >/dev/null; }
child() { # token space room
  state "$1" "$2" m.space.child "$3" '{"via":["localhost"]}'
}
BENID=@$P-ben:localhost CHLOEID=@$P-chloe:localhost ANAID=@$P-ana:localhost
newroom() { # name topic preset [alias]; creator ana, ben and chloe join -> room id
  local body
  body=$(jq -nc --arg n "$1" --arg t "$2" --arg p "$3" --arg a "${4:-}" \
    '{name:$n,topic:$t,preset:$p} + (if $a != "" then {room_alias_name:$a,visibility:"public"} else {} end)')
  local id
  id=$(mkroom "$ANA" "$body")
  if [ "$3" = public_chat ]; then join "$BEN" "$id"; join "$CHLOE" "$id"
  else invite "$ANA" "$id" $BENID; invite "$ANA" "$id" $CHLOEID; join "$BEN" "$id"; join "$CHLOE" "$id"; fi
  echo "$id"
}
newspace() { # name topic preset [alias] -> space id
  local body id
  body=$(jq -nc --arg n "$1" --arg t "$2" --arg p "$3" --arg a "${4:-}" \
    '{name:$n,topic:$t,preset:$p,creation_content:{type:"m.space"},power_level_content_override:{events_default:100,invite:0}}
     + (if $a != "" then {room_alias_name:$a,visibility:"public"} else {} end)')
  id=$(mkroom "$ANA" "$body")
  if [ "$3" = public_chat ]; then join "$BEN" "$id"; join "$CHLOE" "$id"
  else invite "$ANA" "$id" $BENID; invite "$ANA" "$id" $CHLOEID; join "$BEN" "$id"; join "$CHLOE" "$id"; fi
  echo "$id"
}

# --- Northwind: a project team ---------------------------------------------------------------
NW=$(newspace "Northwind" "Product team" private_chat)
room_avatar "$ANA" "$NW" N 3b6fd6
ENG=$(newroom "Engineering" "Builds, reviews and the odd war story" private_chat)
DES=$(newroom "Design review" "Screens, flows and feedback" private_chat)
ROAD=$(newroom "Roadmap" "What ships next quarter" private_chat)
ANN=$(newroom "Announcements" "Read-only news for the whole team" private_chat)
room_avatar "$ANA" "$ENG" E 3b6fd6; room_avatar "$ANA" "$DES" D b04fb0
room_avatar "$ANA" "$ROAD" R 2c9a8a; room_avatar "$ANA" "$ANN" A d9822b
for r in $ENG $DES $ROAD $ANN; do child "$ANA" "$NW" "$r"; done

m1=$(say "$BEN" "$ENG" "Morning! The new sync profile is merged: the room list is ready in under two seconds on my laptop.")
react "$ANA" "$ENG" "$m1" "🎉"; react "$CHLOE" "$ENG" "$m1" "🎉"; react "$CHLOE" "$ENG" "$m1" "🚀"
r1=$(reply "$CHLOE" "$ENG" "$m1" "Nice. Did you try it on the big account?")
m2=$(reply "$BEN" "$ENG" "$r1" "Yes, 600 rooms. It was there before I finished pouring my coffee.")
react "$ANA" "$ENG" "$m2" "☕"
code=$(send "$ANA" "$ENG" "$(jq -nc '{msgtype:"m.text",
  body:"Here is the snippet I used to time it:\n```rust\nlet started = Instant::now();\nlet rooms = client.room_list().await?;\nprintln!(\"ready in {:?}\", started.elapsed());\n```",
  format:"org.matrix.custom.html",
  formatted_body:"Here is the snippet I used to time it:<pre><code class=\"language-rust\">let started = Instant::now();\nlet rooms = client.room_list().await?;\nprintln!(\"ready in {:?}\", started.elapsed());\n</code></pre>"}')")
thread "$CHLOE" "$ENG" "$code" "Could we also log the p95 over a week of launches?" >/dev/null
thread "$ANA" "$ENG" "$code" "Good idea, adding it to the dashboard now." >/dev/null
thread "$BEN" "$ENG" "$code" "+1, and keep the raw numbers for the release notes." >/dev/null
react "$BEN" "$ENG" "$code" "👍"
poll=$(send "$CHLOE" "$ENG" "$(jq -nc '{"org.matrix.msc1767.text":"Where should we hold the team lunch on Friday?\n1. Ramen place\n2. Taco truck\n3. Picnic by the river",
  "org.matrix.msc3381.poll.start":{kind:"org.matrix.msc3381.poll.disclosed",max_selections:1,
    question:{"org.matrix.msc1767.text":"Where should we hold the team lunch on Friday?"},
    answers:[{id:"ramen","org.matrix.msc1767.text":"Ramen place"},{id:"tacos","org.matrix.msc1767.text":"Taco truck"},{id:"picnic","org.matrix.msc1767.text":"Picnic by the river"}]}}')" org.matrix.msc3381.poll.start)
vote() { send "$1" "$ENG" "$(jq -nc --arg e "$poll" --arg a "$2" \
  '{"m.relates_to":{rel_type:"m.reference",event_id:$e},"org.matrix.msc3381.poll.response":{answers:[$a]}}')" org.matrix.msc3381.poll.response >/dev/null; }
vote "$ANA" picnic; vote "$BEN" tacos; vote "$CHLOE" picnic
say "$BEN" "$ENG" "Picnic it is, then. I'll bring the lemonade." >/dev/null

if [ "$have_pil" = 1 ]; then
  make_photo "$tmp/mockup.png"
  mxc=$(upload "$CHLOE" "$tmp/mockup.png" image/png)
  say "$CHLOE" "$DES" "New onboarding illustration, first pass. Warmer palette than the old one." >/dev/null
  img=$(send "$CHLOE" "$DES" "$(jq -nc --arg u "$mxc" \
    '{msgtype:"m.image",body:"onboarding-illustration.png",url:$u,info:{mimetype:"image/png",w:960,h:540,size:1}}')")
  react "$ANA" "$DES" "$img" "😍"; react "$BEN" "$DES" "$img" "👏"
fi
d1=$(say "$ANA" "$DES" "Love the sky. Can the hills be a touch darker so the text stays readable on top?")
reply "$CHLOE" "$DES" "$d1" "Sure, I'll push a darker variant this afternoon." >/dev/null
say "$BEN" "$DES" "Once it is final I'll wire it into the welcome screen." >/dev/null

say "$ANA" "$ROAD" "Q1 themes: faster startup, calmer notifications, shared spaces." >/dev/null
say "$BEN" "$ROAD" "Calls are the risky one. I'd start the prototype in week two." >/dev/null
say "$CHLOE" "$ROAD" "Agreed. I can have design ready by then." >/dev/null

say "$ANA" "$ANN" "Release 2.4 went out this morning. Thanks everyone for the quick reviews." >/dev/null
say "$ANA" "$ANN" "Reminder: the office is closed on Monday." >/dev/null

# --- Friends -----------------------------------------------------------------------------------
FR=$(newspace "Friends" "The good people" private_chat)
room_avatar "$ANA" "$FR" F e0573a
HIKE=$(newroom "Weekend hikes" "Boots, snacks, weather" private_chat)
GAMES=$(newroom "Board game night" "Thursdays at 8" private_chat)
FOOD=$(newroom "Recipes" "Things worth cooking twice" private_chat)
room_avatar "$ANA" "$HIKE" H 4a9a4a; room_avatar "$ANA" "$GAMES" B 7a58c9; room_avatar "$ANA" "$FOOD" R cf4b6a
for r in $HIKE $GAMES $FOOD; do child "$ANA" "$FR" "$r"; done
h1=$(say "$CHLOE" "$HIKE" "Forecast says sun on Saturday. Ridge trail again?")
react "$ANA" "$HIKE" "$h1" "☀️"; react "$BEN" "$HIKE" "$h1" "🥾"
say "$ANA" "$HIKE" "I'm in. Meet at the trailhead at 9?" >/dev/null
say "$BEN" "$HIKE" "9 works. I'll bring the thermos." >/dev/null
say "$CHLOE" "$HIKE" "I'll pack sandwiches for everyone." >/dev/null
g1=$(say "$BEN" "$GAMES" "Thursday: Wingspan or the new cooperative one?")
reply "$ANA" "$GAMES" "$g1" "Wingspan, I want a rematch." >/dev/null
say "$CHLOE" "$GAMES" "Rematch accepted. Snacks are on me." >/dev/null
f1=$(say "$CHLOE" "$FOOD" "Made the lemon ricotta pasta last night. Ten minutes, zero stress.")
react "$ANA" "$FOOD" "$f1" "😋"
say "$ANA" "$FOOD" "Recipe please!" >/dev/null

# --- Open Source Hub: a public community -----------------------------------------------------
OS=$(newspace "Open Source Hub" "A friendly community for people who build and use open software" public_chat "open-source-hub$SUF")
room_avatar "$ANA" "$OS" O 1f7a8c
CAFE=$(newroom "Rust Café" "Questions, tips and gentle code review" public_chat "rust-cafe$SUF")
SHOW=$(newroom "Show and tell" "Share what you are working on" public_chat "show-and-tell$SUF")
room_avatar "$ANA" "$CAFE" C c2693a; room_avatar "$ANA" "$SHOW" S 3f7fd0
for r in $CAFE $SHOW; do child "$ANA" "$OS" "$r"; done
c1=$(say "$BEN" "$CAFE" "Is there a nicer way to share state between two async tasks than a Mutex around everything?")
reply "$CHLOE" "$CAFE" "$c1" "Channels for ownership transfer, and keep the mutex for small, short critical sections." >/dev/null
say "$ANA" "$CAFE" "A watch channel is great when readers only need the latest value." >/dev/null
react "$BEN" "$CAFE" "$c1" "🤔"
s1=$(say "$CHLOE" "$SHOW" "Weekend project: a tiny pomodoro timer for the terminal. Feedback welcome!")
react "$ANA" "$SHOW" "$s1" "🍅"; react "$BEN" "$SHOW" "$s1" "🔥"

# --- Direct messages ---------------------------------------------------------------------------
dm() { # other-token other-id greeting-from-other
  local id
  id=$(mkroom "$ANA" "$(jq -nc --arg u "$2" '{preset:"trusted_private_chat",is_direct:true,invite:[$u]}')")
  join "$1" "$id"; echo "$id"
}
DMB=$(dm "$BEN" $BENID)
DMC=$(dm "$CHLOE" $CHLOEID)
api PUT "$ANA" "/user/$ANAID/account_data/m.direct" "{\"$BENID\":[\"$DMB\"],\"$CHLOEID\":[\"$DMC\"]}" >/dev/null
say "$BEN" "$DMB" "Got a minute to look at my pull request later?" >/dev/null
say "$ANA" "$DMB" "Sure, after lunch." >/dev/null
say "$BEN" "$DMB" "Thanks, no rush." >/dev/null
say "$CHLOE" "$DMC" "Saw your note on the illustration. Darker hills coming up." >/dev/null

api PUT "$ANA" "/user/$ANAID/account_data/dev.lattice.demo_seeded" '{"seeded":true}' >/dev/null
echo "demo seeded: sign in as @$P-ana:localhost / $P-ana-password (also $P-ben, $P-chloe)"

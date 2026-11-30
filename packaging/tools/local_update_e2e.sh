#!/usr/bin/env bash
# Local end-to-end run of the update path, no GitHub: a throw-away cargo-packager key signs dummy
# packages (sign_packages.py), make_update_manifest.py writes latest.json, a loopback HTTP server
# serves the layout of a GitHub release, and the real updater check -> download -> signature check
# -> install (platform::updater, ignored test `local_update_e2e`) runs against it, then against a
# tampered payload, which must be refused with the installed file untouched.
#
#   packaging/tools/local_update_e2e.sh        (from the repository root, Linux, cargo-packager installed)
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
work="$(mktemp -d)"
trap 'kill "${server:-}" 2>/dev/null || true; rm -rf "$work"' EXIT
version=9.9.9
mkdir -p "$work/key" "$work/packages" "$work/serve" "$work/run"

# Never the real key: a fresh one, with a password, only for this run.
export CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD="e2e-throwaway"
cargo packager signer generate --ci --path "$work/key/e2e.key" >/dev/null
export CARGO_PACKAGER_SIGN_PRIVATE_KEY="$work/key/e2e.key"   # cargo-packager reads a path too
pubkey="$(tr -d '\n' < "$work/key/e2e.key.pub")"

head -c 300000 /dev/urandom > "$work/packages/lattice_${version}_amd64.AppImage"
echo setup > "$work/packages/lattice_${version}_x64-setup.exe"
mkdir -p "$work/packages/Lattice.app/Contents/MacOS" && echo bin > "$work/packages/Lattice.app/Contents/MacOS/lattice"
python3 -I "$root/packaging/tools/sign_packages.py" "$work/packages"

port="$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
repo="http://127.0.0.1:$port"
assets="$work/serve/releases/download/v$version"
mkdir -p "$assets" "$work/serve/releases/latest/download"
cp "$work/packages"/*.AppImage "$work/packages"/*.AppImage.sig "$work/packages"/*-setup.exe "$work/packages"/*.tar.gz "$assets/"
python3 -I "$root/packaging/tools/make_update_manifest.py" --tag "v$version" --repo-url "$repo" \
  --pubkey "$pubkey" --out "$work/serve/releases/latest/download/latest.json" "$work/packages"
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$work/serve" >/dev/null 2>&1 &
server=$!
sleep 1

run() { # run <expect>: the real updater against the server, APPIMAGE = the file to replace
  echo old > "$work/run/Lattice.AppImage"
  local code=0 out
  out="$(APPIMAGE="$work/run/Lattice.AppImage" \
  LATTICE_E2E_MANIFEST_URL="$repo/releases/latest/download/latest.json" \
  LATTICE_E2E_PUBKEY="$pubkey" LATTICE_E2E_VERSION="$version" LATTICE_E2E_EXPECT="$1" \
  LATTICE_E2E_PAYLOAD="$work/packages/lattice_${version}_amd64.AppImage" \
    "$root/tools/cargo" test -p platform --features updater local_update_e2e -- --ignored --nocapture --test-threads=1 2>&1)" || code=$?
  echo "$out" | grep -E "^(check|download|tampered)|test result|panicked" || true
  [ "$code" -eq 0 ] || { echo "FAILED (exit $code), full output:"; echo "$out" | tail -40; exit 1; }
}
echo "== signed payload"; run installed
echo "== tampered payload (one byte flipped after signing)"
printf 'X' | dd of="$assets/lattice_${version}_amd64.AppImage" bs=1 seek=100 conv=notrunc status=none
run rejected

#!/usr/bin/env python3
"""Write latest.json, the update manifest of a release (read by cargo-packager-updater).

    python3 -I packaging/tools/make_update_manifest.py --tag v1.0.0 \\
        --repo-url https://github.com/bygourou/matrix-lattice --pubkey "$LATTICE_UPDATE_PUBKEY" \\
        --out packages/latest.json packages/

PACKAGES is the folder holding the release assets and the `.sig` file next to each updatable one
(made by sign_packages.py). Format (the "static" shape of `RemoteRelease`):

    {"version": "1.0.0", "notes": "...", "pub_date": "2026-12-01T10:00:00Z",
     "platforms": {"linux-x86_64":   {"url": ..., "signature": <.sig content>, "format": "appimage"},
                   "windows-x86_64": {"url": ..., "signature": ..., "format": "nsis"},
                   "macos-aarch64":  {"url": ..., "signature": ..., "format": "app"}}}

The URL is the release download URL of the asset under the tag. The signature is the `.sig` file as
written (base64 of the minisign file), which is what the updater verifies. With --pubkey, every
signature must carry that key's id: a wrong key in the repository variable fails here, not in the
field. A platform with no asset is left out: its build was skipped (Windows and macOS run only with the
`all_platforms` input, D38). Fails if a platform has two assets, no signature, an asset name GitHub
would rename, or if no platform was built at all.
"""
import argparse
import datetime
import json
import re
import sys
from pathlib import Path
from urllib.parse import quote

sys.path.insert(0, str(Path(__file__).resolve().parent))
import minisign_ids  # noqa: E402

# (updater target, updater format, asset suffix). One asset per platform: the AppImage, the NSIS
# setup (per user, like the app), and the tar.gz of the .app bundle (macOS is arm64 only).
PLATFORMS = [
    ("linux-x86_64", "appimage", ".AppImage"),
    ("windows-x86_64", "nsis", "-setup.exe"),
    ("macos-aarch64", "app", ".app.tar.gz"),
]
# GitHub keeps these characters in an asset name and replaces the others.
ASSET_NAME = re.compile(r"^[A-Za-z0-9._-]+$")
TAG = re.compile(r"^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)$")


def build(folder, tag, repo_url, notes, pub_date, pubkey=None):
    match = TAG.match(tag)
    if not match:
        raise SystemExit(f"tag {tag!r} is not v<major>.<minor>.<patch>")
    expected_id = minisign_ids.pubkey_id(pubkey) if pubkey else None
    platforms = {}
    for target, fmt, suffix in PLATFORMS:
        assets = sorted(p for p in folder.iterdir() if p.is_file() and p.name.endswith(suffix))
        if not assets:
            continue
        if len(assets) != 1:
            raise SystemExit(f"{target}: expected one *{suffix} in {folder}, found {len(assets)}")
        asset = assets[0]
        if not ASSET_NAME.match(asset.name):
            raise SystemExit(f"{asset.name}: GitHub would rename this asset; the URL would break")
        sig_file = asset.with_name(asset.name + ".sig")
        if not sig_file.is_file():
            raise SystemExit(f"{asset.name}: no {sig_file.name} next to it")
        signature = sig_file.read_text("utf-8").strip()
        try:
            sig_id = minisign_ids.signature_id(signature)
        except minisign_ids.KeyError_ as err:
            raise SystemExit(f"{sig_file.name}: {err}") from None
        if expected_id and sig_id != expected_id:
            raise SystemExit(f"{sig_file.name}: signed by key {sig_id}, not by the public key {expected_id}")
        platforms[target] = {
            "url": f"{repo_url.rstrip('/')}/releases/download/{tag}/{quote(asset.name)}",
            "signature": signature,
            "format": fmt,
        }
    if not platforms:
        raise SystemExit(f"no update package in {folder}: nothing to offer")
    return {"version": match.group(1), "notes": notes, "pub_date": pub_date, "platforms": platforms}


def now_rfc3339():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("packages", type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--repo-url", required=True)
    parser.add_argument("--notes", default="")
    parser.add_argument("--pub-date", default=None, help="RFC 3339; default: now (UTC)")
    parser.add_argument("--pubkey", default=None, help="base64 minisign public key to check the signatures against")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv[1:])
    try:
        manifest = build(args.packages, args.tag, args.repo_url, args.notes, args.pub_date or now_rfc3339(), args.pubkey or None)
    except minisign_ids.KeyError_ as err:
        raise SystemExit(str(err)) from None
    args.out.write_text(json.dumps(manifest, indent=2) + "\n", "utf-8")
    print(f"wrote {args.out}: {manifest['version']}, {', '.join(manifest['platforms'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

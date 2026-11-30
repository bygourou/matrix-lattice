#!/usr/bin/env python3
"""Sign the packages that the updater installs, after packaging.

    python3 -I packaging/tools/sign_packages.py target/packages

Signs the AppImage, the NSIS setup and the macOS app (tarred first, `<name>.app.tar.gz`, as the
updater expects it) with `cargo packager signer sign`, which writes `<file>.sig`. deb, pacman, msi
and dmg are not updated by the app and get no signature.

The private key and its password come from CARGO_PACKAGER_SIGN_PRIVATE_KEY and
CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD, which `cargo packager` reads itself: they never appear
on a command line and are never printed. This runs as its own step so that only cargo-packager, not
the build or the packaging tools (linuxdeploy, NSIS), sees them. A missing key is an error: the
release workflow runs this on a tag only.
"""
import gzip
import os
import subprocess
import sys
import tarfile
from pathlib import Path

KEY = "CARGO_PACKAGER_SIGN_PRIVATE_KEY"
PASSWORD = "CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD"


def scrub(text):
    """`text` without the key and the password, in case an error message repeats them."""
    for name in (KEY, PASSWORD):
        secret = os.environ.get(name)
        if secret:
            text = text.replace(secret, "***")
    return text


def tar_app(app):
    """`Lattice.app` -> `Lattice.app.tar.gz` with `Lattice.app/` as the top folder; links kept."""
    target = app.with_name(app.name + ".tar.gz")
    with open(target, "wb") as raw, gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.PAX_FORMAT) as tar:
            tar.add(app, arcname=app.name, recursive=True)
    return target


def artifacts(folder):
    """The files to sign, creating the app tarballs. Sorted, so the log is stable."""
    found = []
    for item in sorted(folder.iterdir()):
        if item.is_dir() and item.name.endswith(".app"):
            found.append(tar_app(item))
        elif item.is_file() and (item.name.endswith(".AppImage") or item.name.endswith("-setup.exe")):
            found.append(item)
    return found


def main(argv):
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    folder = Path(argv[1])
    if not os.environ.get(KEY):
        print(f"{KEY} is not set: nothing to sign with", file=sys.stderr)
        return 1
    if PASSWORD not in os.environ:
        print(f"{PASSWORD} is not set", file=sys.stderr)
        return 1
    files = artifacts(folder)
    if not files:
        print(f"no AppImage, setup.exe or .app in {folder}", file=sys.stderr)
        return 1
    for file in files:
        done = subprocess.run(["cargo", "packager", "signer", "sign", str(file)], capture_output=True, text=True)
        if done.returncode != 0 or not file.with_name(file.name + ".sig").is_file():
            print(f"signing {file.name} failed (exit {done.returncode})", file=sys.stderr)
            print(scrub(done.stderr)[-2000:], file=sys.stderr)
            return 1
        print(f"signed {file.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

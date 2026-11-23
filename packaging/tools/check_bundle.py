#!/usr/bin/env python3
"""Fail if a packaged installer does not contain the GStreamer runtime (CI, after packaging).

    check_bundle.py windows target/packages     lists every *-setup.exe and *.msi with 7z
    check_bundle.py macos   target/packages     inspects Lattice.app (the `app` format output)

Windows entries must include libgstreamer-1.0-0.dll next to the exe, a plugin folder
lib/gstreamer-1.0 and at least one plugin. macOS: GStreamer.framework in Contents/Frameworks,
no dependency on /Library/Frameworks left in the binary, and (with --signed) `codesign --verify
--deep --strict`.
"""
import subprocess
import sys
from pathlib import Path


def windows(folder):
    packages = sorted(folder.glob("*-setup.exe")) + sorted(folder.glob("*.msi"))
    if not packages:
        sys.exit(f"no installer in {folder}")
    for package in packages:
        listing = subprocess.run(["7z", "l", "-slt", str(package)], check=True, capture_output=True, text=True).stdout.lower().replace("\\", "/")
        for needle in ("libgstreamer-1.0-0.dll", "lib/gstreamer-1.0/", "gstcoreelements.dll", "gstplayback.dll"):
            if needle not in listing:
                sys.exit(f"{package.name}: '{needle}' not in the installer")
        print(f"ok {package.name}")


def macos(folder):
    apps = sorted(folder.glob("*.app"))
    if not apps:
        sys.exit(f"no .app in {folder}")
    app = apps[0]
    fw = app / "Contents" / "Frameworks" / "GStreamer.framework"
    if not fw.is_dir():
        sys.exit(f"{fw} is missing")
    binaries = [p for p in (app / "Contents" / "MacOS").iterdir() if p.is_file()]
    for binary in binaries:
        deps = subprocess.run(["otool", "-L", str(binary)], check=True, capture_output=True, text=True).stdout
        if "/Library/Frameworks/GStreamer.framework" in deps:
            sys.exit(f"{binary.name} still links /Library/Frameworks/GStreamer.framework")
    if "--signed" in sys.argv:
        subprocess.run(["codesign", "--verify", "--deep", "--strict", "--verbose=2", str(app)], check=True)
    print(f"ok {app.name}")


def main(argv):
    args = [a for a in argv if a != "--signed"]
    if len(args) == 3 and args[1] == "windows":
        windows(Path(args[2]))
    elif len(args) == 3 and args[1] == "macos":
        macos(Path(args[2]))
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

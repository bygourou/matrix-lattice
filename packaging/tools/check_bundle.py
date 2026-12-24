#!/usr/bin/env python3
"""Fail if a packaged installer does not contain the GStreamer runtime (CI, after packaging).

    check_bundle.py windows target/packages     lists every *-setup.exe with 7z, extracts every *.msi
                                                with an administrative install (msiexec /a)
    check_bundle.py macos   target/packages     inspects Lattice.app (the `app` format output)

Windows entries must include gstreamer-1.0-0.dll (the MSVC build's name, no lib prefix) next to the exe, a plugin folder
lib/gstreamer-1.0 and at least one plugin. macOS: GStreamer.framework in Contents/Frameworks,
no dependency on /Library/Frameworks left in the binary, and (with --signed) `codesign --verify
--deep --strict`.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

# D36: plugins that must not ship (gst-libav, ugly, GPL or patent-encumbered), and their libraries.
FORBIDDEN = ("gstlibav", "gstx264", "gstmpeg2dec", "gsta52dec", "gstasf", "gstrealmedia", "gstcdio",
             "gstdvdlpcmdec", "gstdvdsub", "gstdvdread", "gstsid", "gstopenh264")
FORBIDDEN_LIBS = re.compile(r"(lib)?(avcodec|avformat|avutil|avfilter|avdevice|swresample|swscale|x264|x265|openh264)[-.]\d")


def windows(folder):
    packages = sorted(folder.glob("*-setup.exe")) + sorted(folder.glob("*.msi"))
    if not packages:
        sys.exit(f"no installer in {folder}")
    for package in packages:
        paths = msi_paths(package) if package.suffix == ".msi" else nsis_paths(package)
        listing = "\n".join(paths)
        for needle in ("gstreamer-1.0-0.dll", "lib/gstreamer-1.0/", "gstcoreelements.dll", "gstplayback.dll"):
            if needle not in listing:
                print(f"{package.name}: {len(paths)} entries, first ones:", *paths[:40], sep="\n  ")
                sys.exit(f"{package.name}: '{needle}' not in the installer")
        for name in FORBIDDEN:
            if f"{name}.dll" in listing:
                sys.exit(f"{package.name}: forbidden plugin {name}.dll is in the installer (D36)")
        if FORBIDDEN_LIBS.search(listing):
            sys.exit(f"{package.name}: a forbidden codec library (ffmpeg, x264/x265, openh264) is in the installer (D36)")
        print(f"ok {package.name} ({len(paths)} entries)")


def nsis_paths(package):
    out = subprocess.run(["7z", "l", "-slt", str(package)], check=True, capture_output=True, text=True).stdout
    return [line[7:].lower().replace("\\", "/") for line in out.splitlines() if line.startswith("Path = ")]


def msi_paths(package):
    # 7z shows only the cabinet's file ids for an msi: an administrative install unpacks the real tree.
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["msiexec", "/a", str(package.resolve()), "/qn", f"TARGETDIR={tmp}"], check=True)
        return [
            Path(root, name).relative_to(tmp).as_posix().lower()
            for root, _, names in os.walk(tmp)
            for name in names
        ]


def macos(folder):
    apps = sorted(folder.glob("*.app"))
    if not apps:
        sys.exit(f"no .app in {folder}")
    app = apps[0]
    fw = app / "Contents" / "Frameworks" / "GStreamer.framework"
    if not fw.is_dir():
        sys.exit(f"{fw} is missing")
    for item in fw.rglob("*"):
        if any(f"{name}." in item.name for name in FORBIDDEN) or FORBIDDEN_LIBS.search(item.name):
            sys.exit(f"{item.name} is in the app (D36: forbidden plugin or codec library)")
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

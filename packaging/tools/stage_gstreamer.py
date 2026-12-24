#!/usr/bin/env python3
"""Copy the installed GStreamer runtime into packaging/stage/gstreamer for the installer.

    stage_gstreamer.py windows   [OUT]
    stage_gstreamer.py macos EXE [OUT]     (EXE: the release binary, e.g. target/release/lattice)

OUT defaults to packaging/stage/gstreamer (git-ignored). The overlays in packaging/overlay/ point
cargo-packager at it. Only the plugins and shared libraries listed under "plugins" in gstreamer.json
are copied (D36: base, good, core and the OS decoders; no gst-libav, ugly or GPL plugins).

Windows layout (matches overlay/windows.json): dll/*.dll go next to the exe, plugins/*.dll to
lib/gstreamer-1.0, scanner/*.exe to libexec/gstreamer-1.0. GLib treats the folder of
gstreamer-1.0-0.dll (MSVC name, no lib prefix) as the prefix unless it is called bin or lib, so plugins are found at
<install dir>/lib/gstreamer-1.0.

macOS: copies the framework and rewrites every install name from the absolute
/Library/Frameworks/GStreamer.framework/Versions/1.0/ to @rpath/GStreamer.framework/Versions/1.0/,
adds the rpath @executable_path/../Frameworks to EXE, and ad-hoc signs what it touched
(arm64 refuses unsigned modified binaries; cargo-packager signs again with the real identity).

Not run anywhere yet (Linux development machine): see packaging/README.md ("Not verified").
"""
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

PACKAGING = Path(__file__).resolve().parent.parent
CONFIG = json.loads((PACKAGING / "gstreamer.json").read_text("utf-8"))
MAC_PREFIX = "/Library/Frameworks/GStreamer.framework/Versions/1.0/"
MAC_NEW = "@rpath/GStreamer.framework/Versions/1.0/"
PLUGINS = CONFIG["plugins"]
DENY_LIBS = re.compile(r"^(lib)?(" + "|".join(PLUGINS["deny_libs"]) + r")[-.]")


def plugin_wanted(filename, platform):
    # gstfoo.dll (Windows) and libgstfoo.dylib (macOS) -> foo
    name = filename.split(".", 1)[0].removeprefix("libgst").removeprefix("gst")
    allowed = PLUGINS["core"] + PLUGINS["base"] + PLUGINS["good"] + PLUGINS["videoparsers"] + PLUGINS[platform]
    return name in allowed


def copy_all(src_dir, pattern, dest_dir, keep=lambda name: True):
    dest_dir.mkdir(parents=True, exist_ok=True)
    files = sorted(item for item in src_dir.glob(pattern) if keep(item.name))
    if not files:
        sys.exit(f"no {pattern} in {src_dir} after the plugin filter: GStreamer is not installed there")
    for item in files:
        shutil.copy2(item, dest_dir / item.name)
    return len(files)


def stage_windows(out):
    root = Path(os.environ.get("GSTREAMER_1_0_ROOT_MSVC_X86_64", CONFIG["windows"]["root"]))
    shutil.rmtree(out, ignore_errors=True)
    n = copy_all(root / "bin", "*.dll", out / "dll", keep=lambda name: not DENY_LIBS.match(name))
    n += copy_all(root / "lib" / "gstreamer-1.0", "*.dll", out / "plugins", keep=lambda name: plugin_wanted(name, "windows"))
    n += copy_all(root / "libexec" / "gstreamer-1.0", "gst-plugin-scanner.exe", out / "scanner")
    print(f"staged {n} files from {root}")


def run(*args):
    subprocess.run(args, check=True)


def macho_deps(path):
    text = subprocess.run(["otool", "-L", str(path)], check=True, capture_output=True, text=True).stdout
    return [line.split()[0] for line in text.splitlines()[1:] if line.strip()]


def is_macho(path):
    if path.is_symlink() or not path.is_file():
        return False
    with open(path, "rb") as f:
        return f.read(4) in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xfe\xed\xfa\xcf")


def retarget(path):
    changes = []
    for dep in macho_deps(path):
        if dep.startswith(MAC_PREFIX):
            changes += ["-change", dep, MAC_NEW + dep[len(MAC_PREFIX):]]
    if changes:
        run("install_name_tool", *changes, str(path))


def remove(item):
    # The framework's lib/gstreamer-1.0 also holds directories (include/), which unlink() refuses.
    if item.is_dir() and not item.is_symlink():
        shutil.rmtree(item)
    else:
        item.unlink()


def stage_macos(out, exe):
    root = Path(CONFIG["macos"]["root"])
    target = out / "GStreamer.framework" / "Versions" / "1.0"
    shutil.rmtree(out, ignore_errors=True)
    target.mkdir(parents=True)
    for sub in ("lib", "libexec"):
        shutil.copytree(root / sub, target / sub, symlinks=True, ignore=shutil.ignore_patterns("pkgconfig", "*.a", "*.la", "cmake", "*.h"))
    # D36: drop the plugins and libraries that are not in the allow-list (gstreamer.json).
    for item in (target / "lib").iterdir():
        if DENY_LIBS.match(item.name):
            remove(item)
    for item in (target / "lib" / "gstreamer-1.0").iterdir():
        if not plugin_wanted(item.name, "macos"):
            remove(item)
    (out / "GStreamer.framework" / "Versions" / "Current").symlink_to("1.0")
    touched = []
    for item in sorted(target.rglob("*")):
        if is_macho(item):
            is_lib = item.suffix in (".dylib", ".so")
            if is_lib:
                rel = item.relative_to(out)
                run("install_name_tool", "-id", "@rpath/" + rel.as_posix(), str(item))
            retarget(item)
            touched.append(item)
    scanner = target / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner"
    if scanner.exists():
        # <fw>/Versions/1.0/libexec/gstreamer-1.0 -> Contents/Frameworks is five levels up.
        subprocess.run(["install_name_tool", "-add_rpath", "@loader_path/../../../../..", str(scanner)], check=False)
    retarget(exe)
    subprocess.run(["install_name_tool", "-add_rpath", "@executable_path/../Frameworks", str(exe)], check=False)
    touched.append(exe)
    for item in touched:
        run("codesign", "--force", "--sign", "-", str(item))
    print(f"staged {len(touched)} Mach-O files from {root}")


def main(argv):
    if len(argv) >= 2 and argv[1] == "windows":
        stage_windows(Path(argv[2]) if len(argv) > 2 else PACKAGING / "stage" / "gstreamer")
        return 0
    if len(argv) >= 3 and argv[1] == "macos":
        stage_macos(Path(argv[3]) if len(argv) > 3 else PACKAGING / "stage" / "gstreamer", Path(argv[2]))
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))

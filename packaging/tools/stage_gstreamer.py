#!/usr/bin/env python3
"""Copy the installed GStreamer runtime into packaging/stage/gstreamer for the installer.

    stage_gstreamer.py windows   [EXE [OUT]]   (EXE: the release exe, default target/release/lattice.exe)
    stage_gstreamer.py macos EXE [OUT]         (EXE: the release binary, e.g. target/release/lattice)

OUT defaults to packaging/stage/gstreamer (git-ignored). The overlays in packaging/overlay/ point
cargo-packager at it. Only the plugins listed under "plugins" in gstreamer.json are copied (D36:
base, good, core and the OS decoders; no gst-libav, ugly or GPL plugins), and of the runtime's
shared libraries only those the app, the plugin scanner and the kept plugins load: the closure of
their import tables (PE imports and delay imports on Windows, `otool -L` on macOS; on macOS the
GIO modules are roots too, as GIO loads them at run time). The full runtime holds about a
hundred libraries the player never loads (libsoup, gnutls, cairo, pango, rsvg, the AV1 and
Vulkan stacks...).

Windows layout (matches overlay/windows.json): dll/*.dll go next to the exe, plugins/*.dll to
lib/gstreamer-1.0, scanner/*.exe to libexec/gstreamer-1.0. GLib treats the folder of
gstreamer-1.0-0.dll (MSVC name, no lib prefix) as the prefix unless it is called bin or lib, so plugins are found at
<install dir>/lib/gstreamer-1.0.

macOS: copies the framework and rewrites every install name from the absolute
/Library/Frameworks/GStreamer.framework/Versions/1.0/ to @rpath/GStreamer.framework/Versions/1.0/,
keeps only the architecture of EXE in each universal file,
adds the rpath @executable_path/../Frameworks to EXE, and ad-hoc signs what it touched
(arm64 refuses unsigned modified binaries; cargo-packager signs again with the real identity).

Not run anywhere yet (Linux development machine): see packaging/README.md ("Not verified").
"""
import json
import os
import re
import shutil
import struct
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


def closure(roots, deps_of, available):
    """Names (keys of `available`) reachable from `roots` through `deps_of`. A dependency that is
    not in `available` (a system library) is not followed."""
    seen = set()
    todo = list(roots)
    while todo:
        path = todo.pop()
        for dep in deps_of(path):
            name = dep.lower()
            if name in available and name not in seen:
                seen.add(name)
                todo.append(available[name])
    return seen


def pe_imports(path):
    """DLL names in the import and delay-import tables of a PE file (32 or 64 bit)."""
    data = Path(path).read_bytes()

    def u16(at):
        return struct.unpack_from("<H", data, at)[0]

    def u32(at):
        return struct.unpack_from("<I", data, at)[0]

    if data[:2] != b"MZ":
        raise ValueError(f"{path}: not a PE file")
    pe = u32(0x3C)
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError(f"{path}: not a PE file")
    sections_count = u16(pe + 6)
    optional_size = u16(pe + 20)
    optional = pe + 24
    magic = u16(optional)
    if magic == 0x20B:  # PE32+
        image_base = struct.unpack_from("<Q", data, optional + 24)[0]
        directories = optional + 112
    elif magic == 0x10B:  # PE32
        image_base = u32(optional + 28)
        directories = optional + 96
    else:
        raise ValueError(f"{path}: unknown optional header {magic:#x}")
    directory_count = u32(directories - 4)
    sections = []
    for i in range(sections_count):
        at = optional + optional_size + 40 * i
        virtual_size, virtual_address, raw_size, raw_at = struct.unpack_from("<IIII", data, at + 8)
        sections.append((virtual_address, max(virtual_size, raw_size), raw_at))

    def offset(rva):
        for start, size, raw_at in sections:
            if start <= rva < start + size:
                return rva - start + raw_at
        raise ValueError(f"{path}: RVA {rva:#x} is outside every section")

    def name_at(rva):
        at = offset(rva)
        return data[at:data.index(b"\0", at)].decode("ascii", "replace")

    names = []
    if directory_count > 1 and u32(directories + 8):
        at = offset(u32(directories + 8))
        while any(data[at:at + 20]):
            names.append(name_at(u32(at + 12)))
            at += 20
    if directory_count > 13 and u32(directories + 13 * 8):
        at = offset(u32(directories + 13 * 8))
        while any(data[at:at + 32]):
            attributes, name = u32(at), u32(at + 4)
            # Bit 0 set: the fields are RVAs; clear (old linkers): virtual addresses.
            names.append(name_at(name if attributes & 1 else name - image_base))
            at += 32
    return names


def copy_files(files, dest_dir):
    dest_dir.mkdir(parents=True, exist_ok=True)
    for item in files:
        shutil.copy2(item, dest_dir / item.name)
    return len(files)


def stage_windows(out, exe):
    root = Path(os.environ.get("GSTREAMER_1_0_ROOT_MSVC_X86_64", CONFIG["windows"]["root"]))
    shutil.rmtree(out, ignore_errors=True)
    plugins = sorted(p for p in (root / "lib" / "gstreamer-1.0").glob("*.dll") if plugin_wanted(p.name, "windows"))
    scanner = root / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe"
    if not plugins or not scanner.is_file():
        sys.exit(f"no plugins or no gst-plugin-scanner.exe under {root}: GStreamer is not installed there")
    available = {p.name.lower(): p for p in (root / "bin").glob("*.dll") if not DENY_LIBS.match(p.name)}
    if not exe.is_file():
        sys.exit(f"{exe} is not built: stage after the release build")
    roots = plugins + [scanner, exe]
    named = [n.lower() for n in CONFIG["windows"]["app_libs"]]
    missing = [n for n in named if n not in available]
    if missing:
        sys.exit(f"not in {root / 'bin'}: {', '.join(missing)}")
    libs = closure(roots + [available[n] for n in named], pe_imports, available) | set(named)
    n = copy_files([available[name] for name in sorted(libs)], out / "dll")
    n += copy_files(plugins, out / "plugins")
    n += copy_files([scanner], out / "scanner")
    print(f"staged {n} files from {root} ({len(libs)} of {len(available)} libraries)")


def run(*args):
    subprocess.run(args, check=True)


def macho_deps(path):
    text = subprocess.run(["otool", "-L", str(path)], check=True, capture_output=True, text=True).stdout
    # A universal file has one "<path> (architecture x):" header line per slice.
    return [line.split()[0] for line in text.splitlines()[1:] if line.strip() and not line.rstrip().endswith(":")]


def is_macho(path):
    if path.is_symlink() or not path.is_file():
        return False
    with open(path, "rb") as f:
        return f.read(4) in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xfe\xed\xfa\xcf")


def is_fat(path):
    if path.is_symlink() or not path.is_file():
        return False
    with open(path, "rb") as f:
        return f.read(4) == b"\xca\xfe\xba\xbe"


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


def prune_macos_libs(lib, roots, deps_of):
    """Removes from `lib` every dylib (file or symlink) that `roots` do not load. A symlink stays
    when its target stays. Directories are left alone."""
    entries = [item for item in lib.iterdir() if item.is_symlink() or item.is_file()]
    # Install names may name a symlink (libglib-2.0.0.dylib -> libglib-2.0.0.dylib.x): key both.
    available = {item.name.lower(): item.resolve() if item.is_symlink() else item for item in entries}
    available = {name: path for name, path in available.items() if path.exists()}

    def basenames(path):
        return [dep.rsplit("/", 1)[-1] for dep in deps_of(path)]

    keep = closure(roots, basenames, available)
    keep_files = {available[name].resolve() for name in keep}
    removed = 0
    for item in entries:
        target = item.resolve() if item.is_symlink() else item
        if item.name.lower() in keep or target.resolve() in keep_files:
            continue
        remove(item)
        removed += 1
    return removed


def stage_macos(out, exe):
    root = Path(CONFIG["macos"]["root"])
    target = out / "GStreamer.framework" / "Versions" / "1.0"
    shutil.rmtree(out, ignore_errors=True)
    target.mkdir(parents=True)
    shutil.copytree(root / "lib", target / "lib", symlinks=True, ignore=shutil.ignore_patterns("pkgconfig", "*.a", "*.la", "cmake", "*.h"))
    scanner_dir = target / "libexec" / "gstreamer-1.0"
    scanner_dir.mkdir(parents=True)
    scanner = scanner_dir / "gst-plugin-scanner"
    shutil.copy2(root / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner", scanner)
    # D36: drop the plugins and libraries that are not in the allow-list (gstreamer.json).
    for item in (target / "lib").iterdir():
        if DENY_LIBS.match(item.name):
            remove(item)
    plugins = []
    for item in (target / "lib" / "gstreamer-1.0").iterdir():
        if not plugin_wanted(item.name, "macos"):
            remove(item)
        elif is_macho(item):
            plugins.append(item)
    # GIO loads its modules (lib/gio/modules) at run time: they are roots too, so their libraries stay.
    modules = [item for item in (target / "lib").rglob("*") if item.parent.name != "gstreamer-1.0" and item.parent != target / "lib" and is_macho(item)]
    removed = prune_macos_libs(target / "lib", [exe, scanner] + plugins + modules, macho_deps)
    print(f"dropped {removed} libraries no kept plugin, the scanner or the app loads")
    (out / "GStreamer.framework" / "Versions" / "Current").symlink_to("1.0")
    # The official framework is universal (x86_64 + arm64); the app is built for one arch, so the
    # other slice of every library and plugin is dead weight (about half of the framework).
    arch = subprocess.run(["lipo", "-archs", str(exe)], check=True, capture_output=True, text=True).stdout.split()
    if len(arch) == 1:
        thinned = 0
        for item in sorted(target.rglob("*")):
            if is_fat(item):
                # lipo refuses to write over its input: thin to a sibling, keep the mode, swap.
                thin = item.with_name(item.name + ".thin")
                run("lipo", str(item), "-thin", arch[0], "-output", str(thin))
                shutil.copymode(item, thin)
                os.replace(thin, item)
                thinned += 1
        print(f"kept only the {arch[0]} slice of {thinned} universal files")
    touched = []
    for item in sorted(target.rglob("*")):
        if is_macho(item):
            is_lib = item.suffix in (".dylib", ".so")
            if is_lib:
                rel = item.relative_to(out)
                run("install_name_tool", "-id", "@rpath/" + rel.as_posix(), str(item))
            retarget(item)
            touched.append(item)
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
        exe = Path(argv[2]) if len(argv) > 2 else PACKAGING.parent / "target" / "release" / "lattice.exe"
        stage_windows(Path(argv[3]) if len(argv) > 3 else PACKAGING / "stage" / "gstreamer", exe)
        return 0
    if len(argv) >= 3 and argv[1] == "macos":
        stage_macos(Path(argv[3]) if len(argv) > 3 else PACKAGING / "stage" / "gstreamer", Path(argv[2]))
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))

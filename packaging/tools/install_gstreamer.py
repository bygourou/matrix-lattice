#!/usr/bin/env python3
"""Download, verify and install the official GStreamer runtime + development packages (CI).

Versions and sha256 pins are in packaging/gstreamer.json. A hash mismatch stops the run.
Windows: silent install of the MSVC x86_64 installer. macOS: the runtime and devel .pkg.
With --env-file F (CI: $GITHUB_ENV) the variables the build needs are appended to F.
Not run anywhere yet: see packaging/README.md ("Not verified").
"""
import hashlib
import json
import os
import subprocess
import sys
import urllib.request
from pathlib import Path

CONFIG = Path(__file__).resolve().parent.parent / "gstreamer.json"


def fetch(url, sha256, dest):
    print(f"download {url}", flush=True)
    digest = hashlib.sha256()
    with urllib.request.urlopen(url) as src, open(dest, "wb") as out:
        while chunk := src.read(1 << 20):
            digest.update(chunk)
            out.write(chunk)
    if digest.hexdigest() != sha256:
        sys.exit(f"sha256 mismatch for {url}: got {digest.hexdigest()}, pinned {sha256}")


def main(argv):
    cfg = json.loads(CONFIG.read_text("utf-8"))
    version, base = cfg["version"], cfg["baseUrl"]
    kind = argv[1] if len(argv) > 1 else ""
    env_file = argv[argv.index("--env-file") + 1] if "--env-file" in argv else None
    tmp = Path(os.environ.get("RUNNER_TEMP", ".")).resolve()
    env = {}
    if kind == "windows":
        entry = cfg["windows"]
        exe = tmp / "gstreamer-setup.exe"
        fetch(f"{base}/{entry['installer'].format(version=version)}", entry["sha256"], exe)
        # The installer is Inno Setup: /quiet would be ignored and wait on a dialog.
        subprocess.run([str(exe), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/DIR=" + entry["root"]], check=True)
        root = entry["root"]
        env = {"GSTREAMER_1_0_ROOT_MSVC_X86_64": root + "\\"}
        pkgconfig = root + "\\lib\\pkgconfig"
        env["PKG_CONFIG_PATH"] = pkgconfig
        path_extra = root + "\\bin"
    elif kind == "macos":
        for entry in cfg["macos"]["installers"]:
            pkg = tmp / Path(entry["path"]).name.format(version=version)
            fetch(f"{base}/{entry['path'].format(version=version)}", entry["sha256"], pkg)
            subprocess.run(["sudo", "installer", "-pkg", str(pkg), "-target", "/"], check=True)
        root = cfg["macos"]["root"]
        env = {"PKG_CONFIG_PATH": root + "/lib/pkgconfig"}
        path_extra = root + "/bin"
    else:
        print(__doc__, file=sys.stderr)
        return 2
    if not Path(root).is_dir():
        sys.exit(f"installed, but {root} does not exist: fix gstreamer.json 'root'")
    if env_file:
        with open(env_file, "a", encoding="utf-8") as out:
            out.writelines(f"{k}={v}\n" for k, v in env.items())
        path_file = os.environ.get("GITHUB_PATH")
        if path_file:
            with open(path_file, "a", encoding="utf-8") as out:
                out.write(path_extra + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

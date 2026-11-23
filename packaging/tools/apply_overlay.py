#!/usr/bin/env python3
"""Merge an OS overlay (packaging/overlay/<os>.json) into packager.json, in place.

Run on a release runner only: the edit is never committed. Objects are merged key by key, lists
are concatenated, `{{ROOT}}` becomes the absolute path of packaging/ (cargo-packager resolves
relative paths from different bases for different keys, an absolute path is safe for all).

    python3 -I packaging/tools/apply_overlay.py packaging/packager.json packaging/overlay/windows.json
"""
import json
import sys
from pathlib import Path


def merge(base, extra):
    if isinstance(base, dict) and isinstance(extra, dict):
        out = dict(base)
        for key, value in extra.items():
            out[key] = merge(base[key], value) if key in base else value
        return out
    if isinstance(base, list) and isinstance(extra, list):
        return base + extra
    return extra


def substitute(value, root):
    if isinstance(value, str):
        return value.replace("{{ROOT}}", root)
    if isinstance(value, list):
        return [substitute(v, root) for v in value]
    if isinstance(value, dict):
        return {k: substitute(v, root) for k, v in value.items()}
    return value


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    config, overlay = Path(argv[1]), Path(argv[2])
    root = config.resolve().parent.as_posix()
    merged = merge(json.loads(config.read_text("utf-8")), substitute(json.loads(overlay.read_text("utf-8")), root))
    config.write_text(json.dumps(merged, indent=2) + "\n", "utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

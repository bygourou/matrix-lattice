"""One round of tools/gen-hack: merges the feature differences found by `cargo tree` into
crates/hack/Cargo.toml. Exit 0 = nothing changed, 3 = file rewritten (run another round)."""
import collections
import re
import sys

tmp, hack, members = sys.argv[1], sys.argv[2], sys.argv[3:]
text = open(hack).read()
locked = set(re.findall(r'name = "([^"]+)"\nversion = "([^"]+)"', open("Cargo.lock").read()))

# Existing entries: (name, version, section) -> features, minus versions no longer locked.
old = {}
section = None
for line in text.splitlines():
    if line.startswith("["):
        section = "host" if "build-dependencies" in line else "tgt" if "dependencies" in line else None
    m = re.match(r'(\S+) = \{ (?:package = "([^"]+)", )?version = "=([^"]+)".*features = \[(.*)\] \}', line)
    if section and m and ((m.group(2) or m.group(1)), m.group(3)) in locked:
        old[((m.group(2) or m.group(1)), m.group(3), section)] = set(re.findall(r'"([^"]+)"', m.group(4)))


def load(kind):
    seen = collections.defaultdict(dict)
    for p in members:
        for line in open(f"{tmp}/{kind}-{p}.txt"):
            line = line.strip()
            if not line:
                continue
            pkgver, feats = line.split("|", 1)
            name, ver = pkgver.replace(" (proc-macro)", "").split()[:2]
            seen[(name, ver[1:])].setdefault(p, set()).update(f for f in feats.split(",") if f)
    out = {k: set().union(*v.values()) for k, v in seen.items()
           if len(v) >= 2 and len({frozenset(f) for f in v.values()}) > 1}
    for (name, ver, sec), feats in old.items():
        if sec == kind:
            out[(name, ver)] = out.get((name, ver), set()) | feats
    return out


tgt, host = load("tgt"), load("host")
changed = sum(1 for k, f in tgt.items() if f != old.get((*k, "tgt")))
changed += sum(1 for k, f in host.items() if f != old.get((*k, "host")))
if changed == 0:
    print(f"gen-hack: stable ({len(tgt)} target, {len(host)} host crates)")
    sys.exit(0)

# Crates core or platform use are always unified; the rest only with the `ui` feature.
core_names = set()
for p in ("core", "platform"):
    for kind in ("tgt", "host"):
        core_names |= {l.split("|")[0].split()[0] for l in open(f"{tmp}/{kind}-{p}.txt") if l.strip()}
versions = collections.defaultdict(set)
for name, ver in list(tgt) + list(host):
    versions[name].add(ver)


def entry(name, ver, feats, optional):
    key = name if len(versions[name]) == 1 else f"{name}_{'_'.join(ver.split('.')[:2])}"
    pkg = "" if key == name else f'package = "{name}", '
    opt = "optional = true, " if optional else ""
    fs = ", ".join(f'"{f}"' for f in sorted(feats))
    return key, f'{key} = {{ {pkg}version = "={ver}", default-features = false, {opt}features = [{fs}] }}'


shared, ui = [], []
for (name, ver), feats in sorted(tgt.items()):
    (shared if name in core_names else ui).append(entry(name, ver, feats, name not in core_names))
build = [entry(n, v, f, False)[1] for (n, v), f in sorted(host.items())]
head = text.split("\n[target")[0].rstrip("\n")
head = re.sub(r"(?m)^ui = \[.*\]$", "ui = [" + ", ".join(f'"dep:{k}"' for k, _ in ui) + "]", head)
body = ["", "[target.'cfg(target_os = \"linux\")'.dependencies]", *[l for _, l in shared], *[l for _, l in ui],
        "", "[target.'cfg(target_os = \"linux\")'.build-dependencies]", *build, ""]
open(hack, "w").write(head + "\n" + "\n".join(body))
print(f"gen-hack: {changed} crates changed ({len(shared)} shared, {len(ui)} ui-only, {len(build)} host)")
sys.exit(3)

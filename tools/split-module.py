#!/usr/bin/env python3
"""Move line ranges from one source file to another, without retyping code.

Usage:
  tools/split-module.py SRC DEST A-B [C-D ...] [--header TEXT] [--wrap "impl App {"]
                        [--dedent N] [--dry-run]

  A-B        1-indexed inclusive line ranges, all taken from the ORIGINAL SRC numbering
             (ranges may be given in any order; they must not overlap).
  DEST       created if missing, appended to otherwise (a blank line separates chunks).
  --header   text written once at the top when DEST is created (e.g. "use super::*;").
             "\\n" in TEXT becomes a newline.
  --wrap     wrap the moved block in `<TEXT>\\n ... }\\n` (e.g. "impl App {").
  --dedent N remove up to N leading spaces from each moved line (e.g. 4 when moving
             the body of `mod tests { ... }` to its own file).
  --vis V    prefix V (e.g. "pub(super)") to moved private items at the block's outer
             indent (fn/struct/enum/const/static/type/trait/mod), so the parent still sees them.
  --dry-run  print what would move, change nothing.

  tools/split-module.py --outline SRC [INDENT]
             list items at INDENT spaces (default 0) as "start-end name", where start
             includes the doc comments/attributes above the item. Use these as ranges.

Moved lines are removed from SRC; one blank line is left where a removed range was
surrounded by blank lines doubled up. Prints the moved line count and new SRC size.
"""
import argparse
import os
import re
import sys


def parse_range(text):
    a, _, b = text.partition("-")
    a, b = int(a), int(b or a)
    if a < 1 or b < a:
        sys.exit(f"bad range {text}")
    return a, b


ITEM = re.compile(r"^(pub(\([a-z:]+\))? )?(async |const |unsafe )*(fn|struct|enum|const|static|type|trait|mod|impl|use)\b")


def outline(src, indent):
    lines = open(src).readlines()
    pad = " " * indent
    starts = []
    for i, l in enumerate(lines):
        if l.startswith(pad) and not l[indent:indent + 1].isspace() and ITEM.match(l[indent:]):
            s = i
            while s > 0 and lines[s - 1].strip().startswith(("///", "#[", "//")) and \
                    lines[s - 1].startswith(pad) and not lines[s - 1][indent].isspace():
                s -= 1
            starts.append((s, i))
    for n, (s, i) in enumerate(starts):
        end = starts[n + 1][0] if n + 1 < len(starts) else len(lines)
        # stop at the closing brace of an enclosing block
        for j in range(i + 1, end):
            if lines[j].strip() and len(lines[j]) - len(lines[j].lstrip()) < indent:
                end = j
                break
        print(f"{s + 1}-{end} {lines[i].strip()[:60]}")


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "--outline":
        outline(sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 0)
        return
    p = argparse.ArgumentParser()
    p.add_argument("src")
    p.add_argument("dest")
    p.add_argument("ranges", nargs="+", type=parse_range)
    p.add_argument("--header", default=None)
    p.add_argument("--wrap", default=None)
    p.add_argument("--dedent", type=int, default=0)
    p.add_argument("--vis", default=None)
    p.add_argument("--dry-run", action="store_true")
    args = p.parse_args()

    with open(args.src) as f:
        lines = f.readlines()
    ranges = sorted(args.ranges)
    for (a1, b1), (a2, _) in zip(ranges, ranges[1:]):
        if a2 <= b1:
            sys.exit(f"overlapping ranges {a1}-{b1} and {a2}")
    if ranges[-1][1] > len(lines):
        sys.exit(f"range {ranges[-1]} past end of {args.src} ({len(lines)} lines)")

    moved = []
    for a, b in ranges:
        chunk = lines[a - 1:b]
        if args.dedent:
            chunk = [l[min(args.dedent, len(l) - len(l.lstrip(" "))):] if l.strip() else "\n"
                     for l in chunk]
        if moved and moved[-1].strip() and chunk and chunk[0].strip():
            moved.append("\n")
        moved.extend(chunk)
    if args.vis:
        ind = min(len(l) - len(l.lstrip(" ")) for l in moved if l.strip())
        attrs = ""  # attributes seen since the last item: #[test] fns stay private
        for i, l in enumerate(moved):
            if l.strip().startswith("#["):
                attrs += l
            elif l.strip() and len(l) - len(l.lstrip(" ")) == ind and ITEM.match(l[ind:]):
                if "test]" not in attrs and not l[ind:].startswith(("pub", "impl", "use", "mod")):
                    moved[i] = l[:ind] + args.vis + " " + l[ind:]
                attrs = ""
            elif l.strip() and not l.strip().startswith("//"):
                attrs = ""
    if args.wrap:
        moved = [args.wrap + "\n"] + moved + ["}\n"]

    drop = set()
    for a, b in ranges:
        drop.update(range(a - 1, b))
    kept = [l for i, l in enumerate(lines) if i not in drop]
    # collapse runs of blank lines created by the removal
    out = []
    for l in kept:
        if not l.strip() and out and not out[-1].strip():
            continue
        out.append(l)

    if args.dry_run:
        for a, b in ranges:
            print(f"{a}-{b}: {lines[a - 1].rstrip()[:70]} ... {lines[b - 1].rstrip()[:40]}")
        print(f"would move {len(moved)} lines; {args.src} {len(lines)} -> {len(out)}")
        return

    exists = os.path.exists(args.dest)
    os.makedirs(os.path.dirname(args.dest) or ".", exist_ok=True)
    with open(args.dest, "a") as f:
        if not exists and args.header:
            f.write(args.header.replace("\\n", "\n") + "\n\n")
        elif exists and os.path.getsize(args.dest):
            f.write("\n")
        f.writelines(moved)
    with open(args.src, "w") as f:
        f.writelines(out)
    print(f"moved {len(moved)} lines to {args.dest}; {args.src} {len(lines)} -> {len(out)}")


if __name__ == "__main__":
    main()

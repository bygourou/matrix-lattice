#!/usr/bin/env python3
"""Generates crates/ui-kit/src/theme/tokens/*.rs from Compound's CSS (W5.2, D11).

Usage (from the repo root):
    python3 -I tools/gen_tokens.py            # regenerate the token files
    python3 -I tools/gen_tokens.py --check    # exit 1 if they differ from what would be generated
    python3 -I tools/gen_tokens.py <css_dir> <out_dir>

Writes generated.rs (Colors / Space / Font) and light.rs, dark.rs, light_hc.rs, dark_hc.rs
(one palette fn each). mod.rs is hand-written and this script never writes it. The output is run
through rustfmt (edition 2024) so that `--check` compares exact text.

To bump Compound: copy its `assets/web/css/` into reference/compound-tokens (tools/fetch-reference),
update VERSION below, then regenerate. The script checks the token counts and fails if they moved.
"""
import argparse
import math
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_CSS_DIR = ROOT / "reference/compound-tokens/package/assets/web/css"
DEFAULT_OUT_DIR = ROOT / "crates/ui-kit/src/theme/tokens"

VERSION = "11.3.1"
PALETTES = [
    ("light", "cpd-theme-light-base.css", "Compound light palette."),
    ("dark", "cpd-theme-dark-base.css", "Compound dark palette."),
    ("light_hc", "cpd-theme-light-hc-base.css", "Compound light high-contrast palette."),
    ("dark_hc", "cpd-theme-dark-hc-base.css", "Compound dark high-contrast palette."),
]
PALETTES_KEYS = [key for key, _, _ in PALETTES]
WEIGHTS = {"400": "Normal", "500": "Medium", "600": "Semibold"}
RUST_KEYWORDS = {
    "as", "async", "await", "box", "break", "const", "continue", "crate", "dyn", "else",
    "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
    "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super",
    "trait", "true", "type", "unsafe", "use", "where", "while", "yield", "abstract",
    "become", "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual",
    "gen", "try",
}
# Explicit-set flags in Colors: one bit per colour slot.
EXPLICIT_WORDS = 7


def hsl_to_rgb(h, s, l):
    c = (1 - abs(2 * l - 1)) * s
    hp = (h % 360) / 60
    x = c * (1 - abs(hp % 2 - 1))
    if hp < 1:
        r1, g1, b1 = c, x, 0
    elif hp < 2:
        r1, g1, b1 = x, c, 0
    elif hp < 3:
        r1, g1, b1 = 0, c, x
    elif hp < 4:
        r1, g1, b1 = 0, x, c
    elif hp < 5:
        r1, g1, b1 = x, 0, c
    else:
        r1, g1, b1 = c, 0, x
    m = l - c / 2

    def to8(t):
        # Ties round half up; the epsilon absorbs float error on exact .5 values.
        return int(math.floor((t + m) * 255 + 0.5 + 1e-9))

    return to8(r1), to8(g1), to8(b1)


def parse_color(value):
    """Return (r, g, b, alpha) for #hex, hsl()/hsla(), rgb()/rgba() values."""
    v = value.strip()
    if v.startswith("#"):
        h = v[1:]
        if len(h) in (3, 4):
            h = "".join(ch * 2 for ch in h)
        r, g, b = int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)
        a = int(h[6:8], 16) / 255 if len(h) == 8 else 1.0
        return r, g, b, a
    m = re.fullmatch(r"hsla?\((.*)\)", v)
    if m:
        p = [x.strip() for x in m.group(1).split(",")]
        r, g, b = hsl_to_rgb(float(p[0]), float(p[1].rstrip("%")) / 100,
                             float(p[2].rstrip("%")) / 100)
        return r, g, b, float(p[3]) if len(p) > 3 else 1.0
    m = re.fullmatch(r"rgba?\((.*)\)", v)
    if m:
        p = [x.strip() for x in m.group(1).split(",")]
        return int(p[0]), int(p[1]), int(p[2]), float(p[3]) if len(p) > 3 else 1.0
    raise SystemExit(f"unknown colour value: {value!r}")


def rust_float(x):
    s = repr(float(x))
    return s if ("." in s or "e" in s) else s + ".0"


VAR_RE = re.compile(r"var\(--cpd-color-([a-z0-9-]+)\)")


def read_decls(path):
    text = path.read_text()
    return [(m.group(1), m.group(2)) for m in
            re.finditer(r"^\s*--cpd-color-([a-z0-9-]+):\s*(.+?);\s*$", text, re.M)]


def resolve(name, prim, common_sem, over, depth=0):
    """Final (r, g, b, a) of a colour token in one palette, or None for non-colours."""
    if depth > 8:
        raise SystemExit(f"alias cycle at {name}")
    if name in over:
        v = over[name]
    elif name in common_sem:
        v = common_sem[name]
    elif name in prim:
        v = prim[name]
    else:
        raise SystemExit(f"undefined colour token {name}")
    m = VAR_RE.fullmatch(v)
    if m:
        return resolve(m.group(1), prim, common_sem, over, depth + 1)
    if v.startswith(("#", "hsl", "rgb")):
        return parse_color(v)
    return None


def primitive_of(name, prim, common_sem, over):
    """The primitive a semantic alias points at in one palette, or None for a literal.

    The cascade table only supports one var() hop from a semantic to a primitive. A semantic
    that points at another semantic would need a chain, so it is an error here.
    """
    if name in over:
        v = over[name]
    elif name in common_sem:
        v = common_sem[name]
    else:
        raise SystemExit(f"semantic {name} is not defined")
    m = VAR_RE.fullmatch(v)
    if not m:
        return None
    target = m.group(1)
    if target not in prim:
        raise SystemExit(f"{name} points at {target}, a semantic: cascade chains are not supported")
    return target


def color_expr(value):
    return rgba_expr(parse_color(value))


def rgba_expr(rgba):
    r, g, b, a = rgba
    if a == 1.0:
        return f"Color::from_rgb8({r}, {g}, {b})"
    return f"Color::from_rgba8({r}, {g}, {b}, {rust_float(a)})"


def field(css_suffix):
    name = css_suffix.replace("-", "_")
    return name + "_" if name in RUST_KEYWORDS else name


def format_rust(text):
    """Runs rustfmt (edition 2024, default config) on generated text."""
    try:
        done = subprocess.run(["rustfmt", "--edition", "2024"], input=text, capture_output=True,
                              text=True, cwd=ROOT, check=False)
    except FileNotFoundError:
        raise SystemExit("rustfmt not found on PATH")
    if done.returncode != 0:
        raise SystemExit(f"rustfmt failed on generated code:\n{done.stderr}")
    return done.stdout


def generate(css_dir, out_dir):
    """Returns {path: text} for every generated file, without touching the disk."""
    # Primitive colour tokens: same names in every palette, order from the light file.
    palettes = {}
    for key, css, _ in PALETTES:
        palettes[key] = read_decls(css_dir / css)
    prim_names = [n for n, _ in palettes["light"]]
    for key in palettes:
        if [n for n, _ in palettes[key]] != prim_names:
            raise SystemExit(f"palette {key} has different colour names")
    if len(prim_names) != 310:
        raise SystemExit(f"expected 310 colour tokens, got {len(prim_names)}")
    prim = {key: dict(palettes[key]) for key in palettes}

    # Semantic aliases: cpd-common-semantic.css, plus the per-theme override file of each
    # palette. Each alias is resolved per palette (var() chains followed).
    common_sem = dict(read_decls(css_dir / "cpd-common-semantic.css"))
    if len(common_sem) != 106:
        raise SystemExit(f"expected 106 common semantic aliases, got {len(common_sem)}")
    overrides = {}
    for key, css, _ in PALETTES:
        sem_css = css.replace("-base.css", "-semantic.css")
        overrides[key] = dict(read_decls(css_dir / sem_css))
        if len(overrides[key]) != 7:
            raise SystemExit(f"{sem_css}: expected 7 overrides, got {len(overrides[key])}")
    if len({frozenset(o) for o in overrides.values()}) != 1:
        raise SystemExit("theme override files define different names")
    sem_all = list(common_sem) + [n for n in overrides["light"] if n not in common_sem]
    sem_names, unresolved, sem_rgba = [], [], {}
    for name in sem_all:
        got = {key: resolve(name, prim[key], common_sem, overrides[key]) for key in PALETTES_KEYS}
        if all(v is None for v in got.values()):
            unresolved.append(name)
        elif any(v is None for v in got.values()):
            raise SystemExit(f"{name} is a colour in some palettes only")
        else:
            sem_names.append(name)
            sem_rgba[name] = got
    clash = set(prim_names) & set(sem_names)
    if clash:
        raise SystemExit(f"semantic names clash with primitives: {sorted(clash)}")
    print("unresolvable (not colours):", unresolved)

    # Cascade table, per theme: which primitive each semantic alias resolves to.
    alias_pairs = {}
    for key in PALETTES_KEYS:
        pairs = []
        for n in sem_names:
            target = primitive_of(n, prim[key], common_sem, overrides[key])
            if target is not None:
                pairs.append((n, target))
        alias_pairs[key] = pairs

    names = prim_names + sem_names
    if len(names) > EXPLICIT_WORDS * 64:
        raise SystemExit(f"{len(names)} colours do not fit in {EXPLICIT_WORDS} explicit words")
    fields = [field(n) for n in names]
    if len(set(fields)) != len(fields):
        raise SystemExit("colour field names collide")
    entries = {
        key: [color_expr(v) for _, v in palettes[key]]
        + [rgba_expr(sem_rgba[n][key]) for n in sem_names]
        for key in PALETTES_KEYS
    }

    # Space (cpd-common-base.css, px).
    common = (css_dir / "cpd-common-base.css").read_text()
    space_raw = re.findall(r"--cpd-space-([a-z0-9-]+):\s*([^;]+);", common)
    space_vals = {}
    scale = None
    for n, v in space_raw:
        if n == "scale":
            scale = float(v.strip().removesuffix("px"))
    for n, v in space_raw:
        v = v.strip()
        if v == "var(--cpd-space-scale)":
            px = scale
        elif v == "0":
            px = 0.0
        else:
            px = float(v.removesuffix("px"))
        key = "scale" if n == "scale" else "x" + n[:-1].replace("-", "_")
        space_vals[key] = px
    if len(space_vals) != 29:
        raise SystemExit(f"expected 29 space tokens, got {len(space_vals)}")

    # Font (cpd-common-base.css): sizes in px (rem * 16), line heights, weights, spacing in em.
    sizes = re.findall(r"--cpd-font-size-([a-z0-9-]+):\s*([0-9.]+)rem;", common)
    lheights = re.findall(r"--cpd-font-line-height-([a-z0-9-]+):\s*([0-9.]+);", common)
    weights = re.findall(r"--cpd-font-weight-([a-z]+):\s*(\d+);", common)
    spacing = re.findall(r"--cpd-font-letter-spacing-([a-z0-9-]+):\s*(-?[0-9.]+)em;", common)
    for label, got, want in [("sizes", sizes, 9), ("line heights", lheights, 3),
                             ("weights", weights, 3), ("letter spacing", spacing, 8)]:
        if len(got) != want:
            raise SystemExit(f"expected {want} font {label}, got {len(got)}")

    files = {}

    # Palette files.
    for key, css, doc in PALETTES:
        lines = [
            f"//! Generated from @vector-im/compound-design-tokens {VERSION} ({css})",
            "//! by tools/gen_tokens.py. Do not edit: run `python3 -I tools/gen_tokens.py`.",
            "",
            "use iced::Color;",
            "",
            "use super::Colors;",
            "",
            f"/// {doc}",
            "pub(super) const fn palette() -> Colors {",
            "    Colors {",
        ]
        for f, expr in zip(fields, entries[key]):
            lines.append(f"        {f}: {expr},")
        lines.append("        explicit: [0; 7],")
        lines.append("        aliases: &[")
        for n, target in alias_pairs[key]:
            lines.append(f'            ("--cpd-color-{n}", "--cpd-color-{target}"),')
        lines += ["        ],", "    }", "}", ""]
        files[out_dir / f"{key}.rs"] = "\n".join(lines)

    # generated.rs: Colors / Space / Font. The hand-written mod.rs re-exports them.
    out = []
    out.append(
        f"//! Generated from @vector-im/compound-design-tokens {VERSION} by tools/gen_tokens.py.\n"
        "//! Do not edit: run `python3 -I tools/gen_tokens.py`. Hand-written code lives in mod.rs.\n"
        "\n"
        "use iced::Color;\nuse iced::font::Weight;\n\n"
    )
    out.append(
        f"/// Slots below this index are primitives; the rest are semantic aliases.\n"
        f"pub(super) const PRIMITIVES: usize = {len(prim_names)};\n\n"
        "/// Every Compound colour token, one field per `--cpd-color-*` name (prefix dropped,\n"
        "/// `-` replaced by `_`): the primitives, and the semantic aliases resolved for the\n"
        "/// palette (`cpd-common-semantic.css` plus the theme overrides). Themes override a\n"
        "/// token by its full Compound name with [`Colors::set`], which also updates the\n"
        "/// semantic aliases of a primitive.\n"
        "#[derive(Clone)]\npub struct Colors {\n"
    )
    for f, n in zip(fields, names):
        out.append(f"    /// `--cpd-color-{n}`\n    pub {f}: Color,\n")
    out.append(
        "    /// Bit `i` is set when slot `i` (a semantic alias) was set by name.\n"
        f"    pub(super) explicit: [u64; {EXPLICIT_WORDS}],\n"
        "    /// The theme's cascade: `(semantic, primitive)` for each semantic alias that\n"
        "    /// resolves to a primitive in this theme.\n"
        "    pub(super) aliases: &'static [(&'static str, &'static str)],\n"
        "}\n\n"
        "/// Equality and Debug look at the colour values only: the cascade table and the\n"
        "/// explicit flags record how the colours were set, not what they are.\n"
        "impl PartialEq for Colors {\n"
        "    fn eq(&self, other: &Self) -> bool {\n"
        "        true\n"
        + "".join(f"            && self.{f} == other.{f}\n" for f in fields)
        + "    }\n}\n\n"
        "impl std::fmt::Debug for Colors {\n"
        "    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n"
        "        f.debug_struct(\"Colors\")\n"
        + "".join(f'            .field("{f}", &self.{f})\n' for f in fields)
        + "            .finish_non_exhaustive()\n    }\n}\n\n"
        "impl Colors {\n"
        "    /// The colour of a token by its full CSS name (`--cpd-color-theme-bg`),\n"
        "    /// or `None` for an unknown name.\n"
        "    pub fn get(&self, css_name: &str) -> Option<Color> {\n"
        "        Some(match css_name {\n"
    )
    for f, n in zip(fields, names):
        out.append(f'            "--cpd-color-{n}" => self.{f},\n')
    out.append(
        "            _ => return None,\n        })\n    }\n\n"
        "    /// The slot of a token by its full CSS name, with its index (primitives first).\n"
        "    pub(super) fn slot(&mut self, css_name: &str) -> Option<(usize, &mut Color)> {\n"
        "        Some(match css_name {\n"
    )
    for i, (f, n) in enumerate(zip(fields, names)):
        out.append(f'            "--cpd-color-{n}" => ({i}, &mut self.{f}),\n')
    out.append(
        "            _ => return None,\n        })\n    }\n\n"
        "    /// Overrides a token by its full CSS name. Returns `false` and changes nothing for an\n"
        "    /// unknown name.\n"
        "    ///\n"
        "    /// Cascade, as CSS `var()` does: setting a primitive also sets every semantic alias\n"
        "    /// that resolves to it in this theme, except the aliases already set by name. Setting\n"
        "    /// a semantic name sets that token only, and it is left alone by later primitive\n"
        "    /// overrides.\n"
        "    pub fn set(&mut self, css_name: &str, color: Color) -> bool {\n"
        "        let Some((index, slot)) = self.slot(css_name) else {\n"
        "            return false;\n"
        "        };\n"
        "        *slot = color;\n"
        "        if index >= PRIMITIVES {\n"
        "            self.explicit[index / 64] |= 1u64 << (index % 64);\n"
        "            return true;\n"
        "        }\n"
        "        let aliases = self.aliases;\n"
        "        let explicit = self.explicit;\n"
        "        for &(semantic, primitive) in aliases {\n"
        "            if primitive != css_name {\n"
        "                continue;\n"
        "            }\n"
        "            if let Some((index, slot)) = self.slot(semantic)\n"
        "                && explicit[index / 64] & (1u64 << (index % 64)) == 0\n"
        "            {\n"
        "                *slot = color;\n"
        "            }\n"
        "        }\n"
        "        true\n"
        "    }\n}\n\n"
    )

    # Space
    order = ["scale"] + [k for k in space_vals if k != "scale"]
    out.append("/// Spacing in px (`--cpd-space-*`, `cpd-common-base.css`). `x1` is `scale` (4px).\n"
               "#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Space {\n")
    for k in order:
        css = "scale" if k == "scale" else k[1:].replace("_", "-") + "x"
        out.append(f"    /// `--cpd-space-{css}`\n    pub {k}: f32,\n")
    out.append("}\n\nimpl Space {\n    /// Compound's spacing scale.\n"
               "    pub const COMPOUND: Self = Self {\n")
    for k in order:
        out.append(f"        {k}: {rust_float(space_vals[k])},\n")
    out.append("    };\n}\n\n")

    # Font
    font_fields = []
    for n, v in sizes:
        font_fields.append(("size_" + n.replace("-", "_"), f"--cpd-font-size-{n}", "px",
                            rust_float(float(v) * 16)))
    for n, v in lheights:
        font_fields.append(("line_height_" + n.replace("-", "_"), f"--cpd-font-line-height-{n}",
                            "unitless", rust_float(float(v))))
    for n, v in weights:
        font_fields.append(("weight_" + n.replace("-", "_"), f"--cpd-font-weight-{n}", "weight",
                            f"Weight::{WEIGHTS[v]}"))
    for n, v in spacing:
        font_fields.append(("letter_spacing_" + n.replace("-", "_"),
                            f"--cpd-font-letter-spacing-{n}", "em", rust_float(float(v))))
    out.append("/// Type scale: sizes in px, line heights (unitless), weights, letter spacing in em\n"
               "/// (multiply by the font size). From `cpd-common-base.css`.\n"
               "#[derive(Clone, Copy, Debug, PartialEq)]\npub struct Font {\n")
    for name, css, unit, _ in font_fields:
        t = "Weight" if unit == "weight" else "f32"
        out.append(f"    /// `{css}`{'' if unit == 'weight' else ', ' + unit}\n    pub {name}: {t},\n")
    out.append("}\n\nimpl Font {\n    /// Compound's type scale.\n    pub const COMPOUND: Self = Self {\n")
    for name, _, _, val in font_fields:
        out.append(f"        {name}: {val},\n")
    out.append("    };\n}\n\n")

    files[out_dir / "generated.rs"] = "".join(out)

    print(f"colours={len(names)} (primitives {len(prim_names)}, semantic {len(sem_names)}) "
          f"aliases={[len(alias_pairs[k]) for k in PALETTES_KEYS]} "
          f"space={len(space_vals)} font={len(font_fields)}")
    return {path: format_rust(text) for path, text in files.items()}


def main():
    parser = argparse.ArgumentParser(description="Generate the Lattice colour/space/font tokens.")
    parser.add_argument("css_dir", nargs="?", type=pathlib.Path, default=DEFAULT_CSS_DIR)
    parser.add_argument("out_dir", nargs="?", type=pathlib.Path, default=DEFAULT_OUT_DIR)
    parser.add_argument("--check", action="store_true",
                        help="exit 1 if the files on disk differ from the generated ones")
    args = parser.parse_args()

    files = generate(args.css_dir, args.out_dir)
    if args.check:
        stale = [p for p, text in files.items() if not p.exists() or p.read_text() != text]
        if stale:
            names = ", ".join(str(p.relative_to(ROOT)) if p.is_relative_to(ROOT) else str(p)
                              for p in stale)
            print(f"stale: {names} (run python3 -I tools/gen_tokens.py)")
            return 1
        print("tokens up to date")
        return 0
    args.out_dir.mkdir(parents=True, exist_ok=True)
    for path, text in files.items():
        path.write_text(text)
    print(f"wrote {len(files)} files to {args.out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

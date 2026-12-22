#!/usr/bin/env python3
"""Generate the PLACEHOLDER Lattice icon set in packaging/icons/.

Placeholder only: there is no logo yet (design decision pending for Em). Running it
again overwrites the files with identical bytes, so the output is committed.

Design: a rounded square in the Lattice accent colour (the `bg_accent_rest` token of
the dark theme, crates/ui-kit/src/theme/tokens/dark.rs) with a white letter L drawn as two
rectangles (no font file, so the result does not depend on the system fonts).

Usage (from the repository root):
    python3 -I packaging/tools/make_icons.py

Requires Pillow.
"""

from pathlib import Path

from PIL import Image, ImageDraw

ACCENT = (18, 154, 120, 255)
LETTER = (255, 255, 255, 255)
MASTER = 1024
PNG_SIZES = [16, 32, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 32, 48, 64, 128, 256]

OUT_DIR = Path(__file__).resolve().parent.parent / "icons"


def master_image() -> Image.Image:
    s = MASTER
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    draw.rounded_rectangle((0, 0, s - 1, s - 1), radius=round(0.22 * s), fill=ACCENT)

    left = round(0.36 * s)
    stem_w = round(0.13 * s)
    top = round(0.24 * s)
    bottom = round(0.76 * s)
    foot_h = round(0.13 * s)
    foot_right = round(0.66 * s)
    draw.rectangle((left, top, left + stem_w - 1, bottom - 1), fill=LETTER)
    draw.rectangle((left, bottom - foot_h, foot_right - 1, bottom - 1), fill=LETTER)
    return img


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    master = master_image()

    for size in PNG_SIZES:
        path = OUT_DIR / f"{size}x{size}.png"
        resized = master.resize((size, size), Image.Resampling.LANCZOS)
        resized.save(path, format="PNG", optimize=True)
        print(path)

    ico_path = OUT_DIR / "icon.ico"
    master.save(ico_path, format="ICO", sizes=[(s, s) for s in ICO_SIZES])
    print(ico_path)

    icns_path = OUT_DIR / "icon.icns"
    master.save(icns_path, format="ICNS")
    print(icns_path)


if __name__ == "__main__":
    main()

"""Compares our fonts with the reference, as fontTools reads them (M2 gate G7).

    python tests/differential/compare_tables.py <ours> <reference>

Every font below <reference> must have the same glyph order, character map, advance widths,
`head`, `hhea` and `OS/2` values and names 1, 2, 4 and 6 as the font with the same path below
<ours>. Exits 1 when one differs.
"""

import sys
from pathlib import Path

from fontTools.ttLib import TTFont

# When the file was made and how it is packed, not what the font is.
IGNORED = {
    *("tableTag", "checkSumAdjustment", "created", "modified"),
    *("indexToLocFormat", "numberOfHMetrics"),
}


def values(font: TTFont) -> dict:
    """What is compared, by a name for the message."""
    found = {("glyph order", i): name for i, name in enumerate(font.getGlyphOrder())}
    found |= {("cmap", f"U+{code:04X}"): name for code, name in font.getBestCmap().items()}
    found |= {("advance", name): width for name, (width, _) in font["hmtx"].metrics.items()}
    found |= {("name", i): font["name"].getDebugName(i) for i in (1, 2, 4, 6)}
    for tag in ("head", "hhea", "OS/2"):
        for field, value in vars(font[tag]).items():
            if field not in IGNORED:
                # Panose is an object.
                found[tag, field] = getattr(value, "__dict__", value)
    return found


def differences(ours: dict, reference: dict) -> list[str]:
    """One line for each value that differs or that only one font has."""
    keys = [*ours, *(key for key in reference if key not in ours)]
    return [
        f"{key[0]} {key[1]}: ours {ours.get(key)!r}, reference {reference.get(key)!r}"
        for key in keys
        if ours.get(key) != reference.get(key)
    ]


def main() -> int:
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    ours, reference = map(Path, sys.argv[1:])
    fonts = sorted(p.relative_to(reference) for p in reference.rglob("*.[ot]tf"))
    if not fonts:
        sys.exit(f"no fonts in {reference}")
    count = 0
    for font in fonts:
        found = differences(values(TTFont(ours / font)), values(TTFont(reference / font)))
        print(f"{font}: {len(found)} differences")
        for line in found[:20]:
            print(f"  {line}")
        count += len(found)
    return 1 if count else 0


if __name__ == "__main__":
    sys.exit(main())

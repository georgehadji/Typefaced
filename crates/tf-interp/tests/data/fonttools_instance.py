"""Writes source-sans-light.txt, the reference that tests/corpus.rs compares with.

Builds a small CFF2 variable font from three glyphs of the Source Sans 3 masters with fontTools
and instances it at wght 300 with varLib.instancer. Run by hand after `cargo xtask corpus fetch`,
from the repository root (fontTools 4.69.1):

    python crates/tf-interp/tests/data/fonttools_instance.py
"""

from pathlib import Path

import fontTools
from fontTools.designspaceLib import DesignSpaceDocument
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.recordingPen import RecordingPen
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.ufoLib import UFOReader
from fontTools.varLib import build
from fontTools.varLib.instancer import instantiateVariableFont

# In all three masters; the middle one is sparse.
GLYPHS = ["at", "oe", "Euro"]
SOURCE = Path("tests/corpus/.cache/source-sans-upright/Upright/SourceSans3VF-Upright.designspace")
WEIGHT = 300


def master(path):
    glyphs = UFOReader(path).getGlyphSet()
    builder = FontBuilder(1000, isTTF=False)
    builder.setupGlyphOrder([".notdef", *GLYPHS])
    builder.setupCharacterMap({})
    strings, metrics = {".notdef": T2CharStringPen(500, {}).getCharString()}, {".notdef": (500, 0)}
    for name in GLYPHS:
        glyph = glyphs[name]
        recording = RecordingPen()
        glyph.draw(recording)
        pen = T2CharStringPen(glyph.width, {})
        recording.replay(pen)
        strings[name], metrics[name] = pen.getCharString(), (glyph.width, 0)
    builder.setupCFF("Reference", {}, strings, {})
    builder.setupHorizontalMetrics(metrics)
    builder.setupHorizontalHeader(ascent=750, descent=-250)
    builder.setupNameTable({"familyName": "Reference", "styleName": "Regular"})
    builder.setupOS2()
    builder.setupPost()
    return builder.font


designspace = DesignSpaceDocument.fromfile(SOURCE)
designspace.instances, designspace.rules = [], []
for source in designspace.sources:
    source.font = master(source.path)
font = instantiateVariableFont(build(designspace)[0], {"wght": WEIGHT})

lines = [f"# fontTools {fontTools.version}: {SOURCE.name} at wght {WEIGHT}"]
for name in GLYPHS:
    pen = RecordingPen()
    font.getGlyphSet()[name].draw(pen)
    lines.append(f"glyph {name} {font['hmtx'][name][0]}")
    contour = []
    for operator, points in pen.value:
        if operator == "closePath":
            # A curve back to the start repeats it.
            if contour[-1] == contour[0]:
                contour.pop()
            lines.append(" ".join(f"{x:g},{y:g}" for x, y in contour))
            contour = []
        contour.extend(points)
Path(__file__).with_name("source-sans-light.txt").write_text("\n".join(lines) + "\n", newline="\n")

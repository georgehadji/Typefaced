"""Builds three corpus sources with fontmake, the reference for our fonts (M2 gate G7).

    python tests/differential/build_reference.py <folder>

The fonts get the names and folders of `crates/tf-build/tests/corpus.rs`, so that both builds
can be compared file by file.
"""

import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

CORPUS = Path(__file__).parents[1] / "corpus" / ".cache"
INRIA = ["-u", CORPUS / "inria-sans/InriaSans-Regular.ufo"]
# The instance's own features include files that fontmake looks for next to the instance.
SOURCE_SANS = [
    *("-m", CORPUS / "source-sans-upright/Upright/SourceSans3VF-Upright.designspace"),
    *("-i", ".*Regular", "--expand-features-to-instances"),
]
EXO = ["-m", CORPUS / "exo-2/Exo2-Italic.designspace"]
FONTS = {
    "inria-sans-desktop/InriaSans-Regular.ttf": [*INRIA, "-o", "ttf"],
    "inria-sans-desktop/InriaSans-Regular.otf": [*INRIA, "-o", "otf"],
    "source-sans-desktop/SourceSans3VF-Regular.ttf": [*SOURCE_SANS, "-o", "ttf"],
    "source-sans-desktop/SourceSans3VF-Regular.otf": [*SOURCE_SANS, "-o", "otf"],
    "exo-2-italic-variable/Exo2-Italic[wght].ttf": [*EXO, "-o", "variable"],
}


def build(out: Path, arguments: list) -> None:
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as scratch:
        command = [sys.executable, "-m", "fontmake", "--verbose", "ERROR", *arguments]
        subprocess.run([*command, "--output-dir", scratch], check=True)
        # fontmake names the file after the font.
        [font] = Path(scratch).iterdir()
        shutil.move(font, out)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1]).resolve()
    with ThreadPoolExecutor() as pool:
        # `list` raises the error of a build that failed.
        list(pool.map(lambda font: build(folder / font[0], font[1]), FONTS.items()))
    print(f"fontmake: {len(FONTS)} fonts in {folder}")


if __name__ == "__main__":
    main()

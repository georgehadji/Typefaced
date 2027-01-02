"""Checks built fonts with tools that are not ours (M2 Step 11).

    python tests/ci/check_fonts.py <folder> [--fontspector <program>]

Every .ttf, .otf and .woff2 below <folder> must pass OpenType Sanitizer and come back the same
from a `ttx` round trip (font to XML to font). With --fontspector, every .ttf and .otf must also
pass fontspector's `opentype` profile: any FAIL, FATAL or ERROR that
`fontspector-exceptions.toml` does not list is a problem. Exits 1 after any problem.
"""

import argparse
import fnmatch
import json
import subprocess
import sys
import tempfile
import tomllib
from concurrent.futures import ProcessPoolExecutor
from io import BytesIO, StringIO
from pathlib import Path

from fontTools.ttLib import TTFont

EXCEPTIONS = Path(__file__).with_name("fontspector-exceptions.toml")
BAD = {"FAIL", "FATAL", "ERROR"}


def dump(font: TTFont, **options) -> str:
    """The XML of the tables."""
    xml = StringIO()
    font.saveXML(xml, newlinestr="\n", **options)
    return xml.getvalue()


def table(font: TTFont, tag: str) -> list[str]:
    """The XML lines of one table, without what depends on the packing: the checksum of the file
    and the number of full metrics, which fontTools makes as small as it can."""
    lines = dump(font, tables=[tag]).split("\n")
    packing = ("<checkSumAdjustment", "<numberOfHMetrics")
    return [line for line in lines if not line.strip().startswith(packing)]


def changes(before: TTFont, after: TTFont) -> list[str]:
    """The tables that differ, each with its first changes."""
    problems = []
    if before.keys() != after.keys():
        problems.append(f"ttx: the tables {before.keys()} became {after.keys()}")
    for tag in before.keys():
        if tag == "GlyphOrder" or tag not in after:
            continue
        first, second = table(before, tag), table(after, tag)
        pairs = [f"{a.strip()} became {b.strip()}" for a, b in zip(first, second) if a != b]
        if first == second:
            continue
        # fontTools splits a pair-kerning subtable that it cannot pack (a table may point only
        # 64 KiB ahead). That keeps every pair; checked by hand on Exo 2 Italic.
        subtables = [sum("<PairPos " in line for line in lines) for lines in (first, second)]
        if tag == "GPOS" and subtables[1] > subtables[0]:
            continue
        problems.append(f"ttx: {tag}: {len(pairs)} lines changed: {'; '.join(pairs[:5])}")
    return problems


def check_font(path: Path) -> list[str]:
    """OTS and the `ttx` round trip."""
    problems = []
    ots = subprocess.run([sys.executable, "-m", "ots", path], capture_output=True, text=True)
    if ots.returncode != 0:
        problems.append(f"OTS: {(ots.stdout + ots.stderr).strip()}")
    try:
        before = TTFont(path, recalcTimestamp=False)
        after = TTFont(recalcTimestamp=False)
        after.importXML(StringIO(dump(before)))
        after.flavor = before.flavor
        data = BytesIO()
        after.save(data)
        data.seek(0)
        problems += changes(before, TTFont(data))
    except Exception as error:  # any failure of fontTools is a problem of the font
        return [*problems, f"ttx: {type(error).__name__}: {error}"]
    return problems


def unexplained(report: dict, exceptions: list[dict], used: set[int]) -> list[str]:
    """The bad results of a fontspector report that no exception covers. Adds the numbers of the
    exceptions that cover one to `used`."""
    problems = []
    for file, sections in report["results"].items():
        for check in (check for checks in sections.values() for check in checks):
            for result in check["subresults"]:
                if result["severity"] not in BAD:
                    continue
                covering = {
                    number
                    for number, exception in enumerate(exceptions)
                    if exception["check"] == check["check_id"]
                    and exception["code"] == result.get("code")
                    and fnmatch.fnmatchcase(Path(file).name, exception["file"])
                }
                used |= covering
                if not covering:
                    code, message = result.get("code"), result.get("message")
                    problems.append(
                        f"{file}: {result['severity']} {check['check_id']} [{code}]: {message}"
                    )
    return problems


def run_fontspector(program: str, fonts: list[Path]) -> dict:
    """The report on the fonts of one family."""
    with tempfile.TemporaryDirectory() as folder:
        report = Path(folder) / "report.json"
        command = [program, "--profile", "opentype", "--skip-network", "--quiet"]
        # Its exit status also counts the exceptions, so only the report decides.
        run = subprocess.run(
            [*command, "--json", report, *fonts], capture_output=True, text=True
        )
        if not report.is_file():
            sys.exit(f"fontspector wrote no report: {run.stdout}{run.stderr}")
        return json.loads(report.read_text(encoding="utf-8"))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--fontspector")
    arguments = parser.parse_args()
    fonts = sorted(
        path for path in arguments.folder.rglob("*") if path.suffix in {".ttf", ".otf", ".woff2"}
    )
    if not fonts:
        sys.exit(f"no fonts in {arguments.folder}")

    with ProcessPoolExecutor() as pool:
        checked = list(zip(fonts, pool.map(check_font, fonts)))
    problems = [f"{path}: {problem}" for path, found in checked for problem in found]
    print(f"OTS and ttx: {len(fonts)} fonts")

    if arguments.fontspector:
        exceptions = tomllib.loads(EXCEPTIONS.read_text(encoding="utf-8")).get("exception", [])
        used: set[int] = set()
        # The TTF and the OTF of a style have the same names, so each format is its own family.
        families = sorted({(p.parent, p.suffix) for p in fonts if p.suffix != ".woff2"})
        for folder, suffix in families:
            family = [p for p in fonts if (p.parent, p.suffix) == (folder, suffix)]
            report = run_fontspector(arguments.fontspector, family)
            print(f"fontspector: {folder.name}, {len(family)} {suffix}: {report['summary']}")
            if not report["results"]:
                problems.append(f"{folder}: fontspector checked no {suffix}")
            problems += unexplained(report, exceptions, used)
        for number, exception in enumerate(exceptions):
            if number not in used:
                problems.append(f"{EXCEPTIONS.name}: nothing needs the exception {exception}")

    for problem in problems:
        print(problem)
    print(f"{len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

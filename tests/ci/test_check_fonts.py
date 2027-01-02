"""Tests of the rules in `check_fonts.py`: `python -m unittest discover tests/ci`."""

import unittest

from check_fonts import unexplained

REPORT = {
    "summary": {},
    "results": {
        "out/A-Bold.ttf": {
            "Checks": [
                {"check_id": "x/good", "subresults": [{"severity": "PASS"}]},
                {"check_id": "x/meh", "subresults": [{"severity": "WARN", "code": "c"}]},
                {
                    "check_id": "x/bad",
                    "subresults": [
                        {"severity": "FAIL", "code": "one", "message": "m"},
                        {"severity": "ERROR"},
                    ],
                },
            ]
        }
    },
}
EXCEPTION = {"check": "x/bad", "code": "one", "file": "A-*.ttf", "reason": "r"}


class Unexplained(unittest.TestCase):
    def test_every_bad_result_is_a_problem(self):
        problems = unexplained(REPORT, [], set())
        self.assertEqual(len(problems), 2)
        self.assertIn("out/A-Bold.ttf: FAIL x/bad [one]: m", problems)

    def test_an_exception_covers_its_own_result_only(self):
        used = set()
        others = [EXCEPTION | change for change in ({"code": "two"}, {"file": "B-*.ttf"})]
        problems = unexplained(REPORT, [*others, EXCEPTION], used)
        self.assertEqual(problems, ["out/A-Bold.ttf: ERROR x/bad [None]: None"])
        self.assertEqual(used, {2})


if __name__ == "__main__":
    unittest.main()

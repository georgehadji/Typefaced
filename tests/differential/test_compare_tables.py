"""Test of `compare_tables.py`: `python -m unittest discover tests/differential`."""

import unittest

from compare_tables import differences


class Differences(unittest.TestCase):
    def test_changed_missing_and_added_values_are_found(self):
        ours = {("advance", "a"): 1, ("advance", "b"): 2, ("name", 1): "N"}
        reference = {("advance", "a"): 3, ("cmap", "U+0041"): "A", ("name", 1): "N"}
        self.assertEqual(
            differences(ours, reference),
            [
                "advance a: ours 1, reference 3",
                "advance b: ours 2, reference None",
                "cmap U+0041: ours None, reference 'A'",
            ],
        )


if __name__ == "__main__":
    unittest.main()

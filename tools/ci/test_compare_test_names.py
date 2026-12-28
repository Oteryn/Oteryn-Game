import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from compare_test_names import compare, test_names


class CompareTestNames(unittest.TestCase):
    def problems(self, old: str, new: str) -> list[str]:
        return compare(test_names(old), test_names(new))

    def test_order_and_summary_lines_do_not_matter(self) -> None:
        self.assertEqual(
            self.problems("a::b: test\nc: test\n\n2 tests, 0 benchmarks\n", "c: test\na::b: test\n"),
            [],
        )

    def test_lost_new_and_doubled_names_are_reported(self) -> None:
        self.assertEqual(
            self.problems("a: test\nb: test\n", "b: test\nb: test\nc: test\n"),
            ["lost: a", "listed 1 times, now 2: b", "new: c"],
        )
        self.assertEqual(
            self.problems("a: test\na: test\n", "a: test\na: test\n"),
            ["doubled in both lists: a"],
        )

    def test_an_empty_list_is_no_proof(self) -> None:
        self.assertEqual(
            self.problems("0 tests\n", ""), ["old list has no test", "new list has no test"]
        )


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Tests for benchmark.py that need no Mac and no other cleaner.

    python3 scripts/test_benchmark.py
"""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import benchmark  # noqa: E402


class MoleSummary(unittest.TestCase):
    def test_dry_run_summary(self):
        text = ("\x1b[1;33mDry run complete - no changes made\x1b[0m\n"
                "Potential space: \x1b[0;32m12.34GB\x1b[0m | Items: 1,234 | Categories: 17\n")
        self.assertEqual(benchmark.parse_mole(text),
                         {"found_bytes": 12_340_000_000, "items": 1234, "categories": 17})

    def test_newer_summary(self):
        text = "Dry run complete - no changes made\nPotential space: 38.84GB \u00b7 189 items\n"
        parsed = benchmark.parse_mole(text)
        self.assertEqual((parsed["found_bytes"], parsed["items"]), (38_840_000_000, 189))

    def test_megabytes_and_no_items(self):
        self.assertEqual(benchmark.parse_mole("Potential space: 512.5MB")["found_bytes"], 512_500_000)

    def test_already_clean(self):
        parsed = benchmark.parse_mole("No significant reclaimable space detected, system already clean.")
        self.assertEqual((parsed["found_bytes"], parsed["items"]), (0, 0))

    def test_unknown_wording_is_not_zero(self):
        self.assertIsNone(benchmark.parse_mole("Something else entirely")["found_bytes"])


class Fixtures(unittest.TestCase):
    def test_own_parser_reads_every_fixture_like_pyyaml(self):
        try:
            import yaml
        except ImportError:
            self.skipTest("PyYAML is not installed")
        paths = sorted((benchmark.REPO / "rules/fixtures").glob("*.yaml"))
        self.assertGreater(len(paths), 100)
        for path in paths:
            text = path.read_text()
            want = yaml.safe_load(text)
            want["expect"] = {k: v for k, v in want["expect"].items()}
            self.assertEqual(benchmark.parse_fixture(text, use_pyyaml=False), want, path.name)

    def test_quoted_commas(self):
        text = 'files:\n  - {path: "a, b/c", size: 5}\nexpect:\n  tier: 2\n  items: ["a, b"]\n'
        self.assertEqual(benchmark.parse_fixture(text, use_pyyaml=False),
                         {"files": [{"path": "a, b/c", "size": 5}], "expect": {"tier": 2, "items": ["a, b"]}})

    def report(self, logical):
        return {
            "root": "/h",
            "findings": [{"tier": 2, "items": [{"path": "/h/Library/Caches/x", "logical_bytes": logical}]}],
            "tiers": [{"tier": 2, "logical_bytes": logical}],
        }

    def test_check_accepts_the_right_sizes(self):
        files = {"Library/Caches/x/a": (300, 0), "Library/Caches/x/b": (700, 0), "Library/keep": (5, 0)}
        expected = {"Library/Caches/x": {2}}
        *_, problems = benchmark.check_fixture_scan(self.report(1000), files, expected)
        self.assertEqual(problems, [])

    def test_check_catches_a_wrong_size_a_wrong_tier_and_a_stray_item(self):
        files = {"Library/Caches/x/a": (300, 0), "Library/Caches/x/b": (700, 0)}
        *_, problems = benchmark.check_fixture_scan(self.report(999), files, {"Library/Caches/x": {1}})
        text = " ".join(why for _, why in problems)
        self.assertIn("999 bytes, the files in it are 1000", text)
        self.assertIn("tier 2, the fixture says [1]", text)
        self.assertIn("total 999 bytes", text)
        *_, problems = benchmark.check_fixture_scan(self.report(1000), files, {})
        self.assertIn("found but in no fixture's items", problems[0][1])


class Output(unittest.TestCase):
    def test_markdown_names_no_path(self):
        results = {
            "started_utc": "2027-01-01 00:00", "runs": 1, "machine": {"os": "Darwin"},
            "tools": [
                {"tool": "undust", "version": "undust 0.1.1", "found_bytes": 2_500_000_000,
                 "would_free_bytes": 1_000_000_000, "review_only_bytes": 1_500_000_000,
                 "items": 10, "seconds": 20.0, "undo": "moves to the Trash"},
                {"tool": "mo", "skipped": True},
            ],
        }
        text = benchmark.markdown(results)
        self.assertIn("| undust | undust 0.1.1 | 2.50 | 1.00 | 1.50 | 10 | 20.0 |", text)
        self.assertIn("| mo | not installed |", text)
        self.assertNotIn("/Users/", text)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Self-tests for scripts/benchmark_table.py and the checked-in snapshot."""
from __future__ import annotations

import copy
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "benchmark_table.py"
spec = importlib.util.spec_from_file_location("benchmark_table", SCRIPT)
benchmark_table = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = benchmark_table
spec.loader.exec_module(benchmark_table)


class BenchmarkTableTests(unittest.TestCase):
    def test_checked_in_data_and_generated_tables_are_current(self):
        data = benchmark_table.load()
        self.assertGreaterEqual(len(data["rows"]), 50)
        self.assertTrue(any(row["featured"] for row in data["rows"]))
        self.assertTrue(any(not row["featured"] for row in data["rows"]))
        self.assertTrue(any(row["ratio"].endswith("x") and float(row["ratio"][:-1]) < 1 for row in data["rows"]))
        self.assertTrue(all(row["baseline"].strip() and row["result"].strip() for row in data["rows"]))
        self.assertTrue(all(row["baseline"] != row["result"] for row in data["rows"]))
        for path, expected in benchmark_table.expected(data).items():
            self.assertEqual(path.read_text(encoding="utf-8"), expected, path)

    def test_update_and_check_traverse_stale_blocks(self):
        data = benchmark_table.load()
        with tempfile.TemporaryDirectory(prefix="latech-benchmark-table-") as temporary:
            root = Path(temporary)
            data_path = root / "verified.json"
            data_path.write_text(json.dumps(data), encoding="utf-8")
            readme = root / "README.md"
            catalog = root / "docs" / "BENCHMARKS.md"
            catalog.parent.mkdir(parents=True)
            readme.write_text(
                f"intro\n{benchmark_table.README_START}\nold\n{benchmark_table.README_END}\noutro\n",
                encoding="utf-8",
            )
            catalog.write_text(
                f"intro\n{benchmark_table.CATALOG_START}\nold\n{benchmark_table.CATALOG_END}\noutro\n",
                encoding="utf-8",
            )
            original = (benchmark_table.README, benchmark_table.CATALOG)
            benchmark_table.README, benchmark_table.CATALOG = readme, catalog
            try:
                rendered = benchmark_table.expected(data)
                self.assertIn("| Area | Benchmark |", rendered[readme])
                self.assertIn("../benchmarks/verified.json", rendered[catalog])
                self.assertNotIn("old", rendered[readme])
                for path, text in rendered.items():
                    path.write_text(text, encoding="utf-8")
                self.assertEqual(benchmark_table.expected(data), rendered)
            finally:
                benchmark_table.README, benchmark_table.CATALOG = original

    def test_validation_rejects_bad_rows(self):
        data = benchmark_table.load()
        cases = []
        missing = copy.deepcopy(data)
        del missing["rows"]
        cases.append(missing)
        duplicate = copy.deepcopy(data)
        duplicate["rows"][1]["area"] = duplicate["rows"][0]["area"]
        duplicate["rows"][1]["benchmark"] = duplicate["rows"][0]["benchmark"]
        cases.append(duplicate)
        ratio = copy.deepcopy(data)
        ratio["rows"][0]["ratio"] = "fast"
        cases.append(ratio)
        href = copy.deepcopy(data)
        href["rows"][0]["href"] = "../outside"
        cases.append(href)
        for index, case in enumerate(cases):
            with self.subTest(case=index):
                with self.assertRaises(benchmark_table.BenchmarkError):
                    benchmark_table.validate(case)

    def test_ratio_direction_is_explicit_and_negative_results_are_kept(self):
        data = benchmark_table.load()
        self.assertIn("above 1.00x", data["ratioMeaning"])
        self.assertTrue(any(float(row["ratio"][:-1]) < 1 for row in data["rows"]))
        featured = [row for row in data["rows"] if row["featured"]]
        self.assertGreater(len(featured), 0)
        self.assertGreater(len(data["rows"]), len(featured))


if __name__ == "__main__":
    unittest.main()

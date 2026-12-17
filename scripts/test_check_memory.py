#!/usr/bin/env python3
"""Checks memory-budget defaults and checker pass/fail behavior."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("check_memory", Path(__file__).with_name("check-memory.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


class MemoryBudgetContracts(unittest.TestCase):
    def test_linux_defaults_and_override(self):
        self.assertEqual(checker.selected_limits("linux", False, None, None),
                         {"peakRssBytes": 12 * checker.MIB})
        self.assertEqual(checker.selected_limits("linux", True, None, None),
                         {"peakRssBytes": 101 * checker.MIB})
        self.assertEqual(checker.selected_limits("linux", False, 7, None),
                         {"peakRssBytes": 7 * checker.MIB})

    def test_windows_defaults_and_overrides_preserved(self):
        self.assertEqual(checker.selected_limits("win32", False, None, None),
                         {"peakWorkingSetBytes": 10 * checker.MIB,
                          "peakPrivateCommitBytes": 3 * checker.MIB})
        self.assertEqual(checker.selected_limits("win32", True, None, None),
                         {"peakWorkingSetBytes": 264 * checker.MIB,
                          "peakPrivateCommitBytes": 264 * checker.MIB})
        self.assertEqual(checker.selected_limits("win32", True, 100, 200),
                         {"peakWorkingSetBytes": 100 * checker.MIB,
                          "peakPrivateCommitBytes": 200 * checker.MIB})

    def test_macos_requires_explicit_rss_and_rejects_commit(self):
        self.assertEqual(checker.selected_limits("darwin", False, 10, None),
                         {"peakRssBytes": 10 * checker.MIB})
        for os_name in ("linux", "darwin"):
            with self.subTest(os_name=os_name), self.assertRaisesRegex(
                    ValueError, "supply --rss-mib only, private commit is unavailable on this OS"):
                checker.selected_limits(os_name, False, None, 3)
        with self.assertRaisesRegex(ValueError, "supply --rss-mib only"):
            checker.selected_limits("darwin", False, None, None)

    def run_checker(self, peak_bytes, explicit_budget=True, pdf_for_run=None):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "memory"

            def fake_measure(command, directory, timeout, sample):
                pages = checker.COMPILE[sample["job"]]
                (directory / "stdout.log").write_bytes(
                    f"Compiled {pages} page(s) to result.pdf (".encode())
                pdf = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n"
                if pdf_for_run is not None:
                    pdf = b"%PDF-1.7\n" + str(pdf_for_run(sample["run"])).encode() + b"\n%%EOF\n"
                (directory / "result.pdf").write_bytes(pdf)
                if sample["job"] in checker.STREAMS:
                    path, content = checker.STREAMS[sample["job"]]
                    (directory / "target" / path).write_bytes(content)
                sample["exit"] = 0
                for key in ("peakRssBytes", "peakWorkingSetBytes", "peakPrivateCommitBytes"):
                    sample[key] = peak_bytes

            args = ["--binary", sys.executable, "--runs", "2", "--output", str(output)]
            if explicit_budget:
                args += ["--rss-mib", "64"]
                if sys.platform == "win32":
                    args += ["--commit-mib", "64"]
            with patch.object(checker, "measure", fake_measure), \
                    contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()):
                code = checker.main(args)
            reports = list(output.glob("*/report.json"))
            self.assertEqual(len(reports), 1)
            return code, json.loads(reports[0].read_text(encoding="utf-8"))

    def test_passing_budget_reports_complete_success(self):
        code, report = self.run_checker(5 * checker.MIB)
        self.assertEqual(code, 0)
        self.assertTrue(report["complete"])
        self.assertTrue(report["passed"])
        self.assertEqual(len(report["samples"]), 2 * len(checker.COMPILE))
        self.assertTrue(all(not sample["errors"] for sample in report["samples"]))

    def test_over_budget_fails_every_sample(self):
        code, report = self.run_checker(65 * checker.MIB)
        self.assertEqual(code, 1)
        self.assertTrue(report["complete"])
        self.assertFalse(report["passed"])
        for sample in report["samples"]:
            self.assertTrue(any("outside 1.." in error for error in sample["errors"]),
                            sample)
        self.assertTrue(any("outside 1.." in error
                            for sample in report["samples"] for error in sample["errors"]))

    def test_changed_pdf_between_runs_fails(self):
        code, report = self.run_checker(5 * checker.MIB, pdf_for_run=lambda run: run)
        self.assertEqual(code, 1)
        self.assertFalse(report["passed"])
        self.assertTrue(any("input or PDF differs from the first run" in error
                            for sample in report["samples"] for error in sample["errors"]))

    @unittest.skipUnless(sys.platform == "linux", "Linux has calibrated default budgets")
    def test_linux_default_budget_passes_end_to_end(self):
        code, report = self.run_checker(5 * checker.MIB, explicit_budget=False)
        self.assertEqual(code, 0)
        self.assertTrue(report["passed"])
        self.assertEqual(report["limits"], {"peakRssBytes": 12 * checker.MIB})

    def test_cli_validation_errors_preserved(self):
        cases = [
            (["--format", "saved.ltf"], "supply --format and --texlive-root together"),
            (["--runs", "1"], "at least two runs and a finite positive timeout are required"),
            (["--rss-mib", "0"], "budgets must be positive MiB"),
        ]
        if sys.platform != "win32":
            cases.append((["--commit-mib", "3"], "supply --rss-mib only"))
        for argv, message in cases:
            with self.subTest(argv=argv), contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()) as stderr:
                with self.assertRaises(SystemExit) as raised:
                    checker.main(argv)
            self.assertEqual(raised.exception.code, 2)
            self.assertIn(message, stderr.getvalue())


if __name__ == "__main__":
    unittest.main()

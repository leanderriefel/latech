#!/usr/bin/env python3
"""Checks allocation-budget defaults, report contracts and checker behavior."""
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("check_allocations", Path(__file__).with_name("check-allocations.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


class AllocationBudgetContracts(unittest.TestCase):
    def test_linux_defaults_and_overrides(self):
        self.assertEqual(checker.selected_limits("linux", False, "project", None, None),
                         {"allocation_requests": 8600, "requested_bytes": 3145728})
        self.assertEqual(checker.selected_limits("linux", False, "boxes", None, None),
                         {"allocation_requests": 7400, "requested_bytes": 3801088})
        self.assertEqual(checker.selected_limits("linux", True, "main", None, None),
                         {"allocation_requests": 333600, "requested_bytes": 157548544})
        self.assertEqual(checker.selected_limits("linux", True, "book", None, None),
                         {"allocation_requests": 534300, "requested_bytes": 235274240})
        self.assertEqual(checker.selected_limits("linux", False, "project", 7, 11),
                         {"allocation_requests": 7, "requested_bytes": 11})
        self.assertEqual(checker.selected_limits("linux", True, "main", 9, None),
                         {"allocation_requests": 9, "requested_bytes": 157548544})
        self.assertEqual(checker.selected_limits("linux", True, "main", None, 13),
                         {"allocation_requests": 333600, "requested_bytes": 13})

    def test_other_platforms_require_explicit_budgets(self):
        self.assertEqual(checker.selected_limits("win32", False, "project", 10, 20),
                         {"allocation_requests": 10, "requested_bytes": 20})
        self.assertEqual(checker.selected_limits("darwin", True, "main", 10, 20),
                         {"allocation_requests": 10, "requested_bytes": 20})
        for os_name, restored, job, requests, bytes_limit in [
            ("win32", False, "project", None, None),
            ("darwin", False, "project", 10, None),
            ("win32", True, "book", None, 20),
        ]:
            with self.subTest(os_name=os_name, restored=restored), self.assertRaisesRegex(
                    ValueError, "supply both --requests and --bytes"):
                checker.selected_limits(os_name, restored, job, requests, bytes_limit)

    def test_parse_report_accepts_stable_format_and_rejects_malformed(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "report.txt"
            path.write_text("allocation_requests=1234\nrequested_bytes=567890\n", encoding="utf-8")
            self.assertEqual(checker.parse_report(path),
                             {"allocation_requests": 1234, "requested_bytes": 567890})
            missing = Path(temporary) / "missing.txt"
            with self.assertRaisesRegex(ValueError, "missing allocation report"):
                checker.parse_report(missing)
            malformed = {
                "no final newline": "allocation_requests=1\nrequested_bytes=2",
                "missing field": "allocation_requests=1\n",
                "extra field": "allocation_requests=1\nrequested_bytes=2\nextra=3\n",
                "duplicate field": "allocation_requests=1\nallocation_requests=2\nrequested_bytes=3\n",
                "negative": "allocation_requests=-1\nrequested_bytes=2\n",
                "space": "allocation_requests= 1\nrequested_bytes=2\n",
                "non-digit": "allocation_requests=1x\nrequested_bytes=2\n",
            }
            for label, text in malformed.items():
                with self.subTest(label=label):
                    path.write_text(text, encoding="utf-8")
                    with self.assertRaises(ValueError):
                        checker.parse_report(path)

    def test_job_environment_disables_cache_and_sets_report(self):
        with patch.dict(os.environ, {
            "LATECH_BUILD_CACHE": "1",
            "LATECH_TIMINGS": "1",
            "LATECH_TEXLIVE_ROOT": "/tmp/texlive",
            "LATECH_CACHE_DIR": "/tmp/cache",
        }, clear=False):
            env = checker.job_environment(Path("/tmp/report.txt"))
        self.assertEqual(env["LC_ALL"], "C")
        self.assertEqual(env["LATECH_CACHE_DIR"], "")
        self.assertEqual(env["LATECH_ALLOCATION_REPORT"], "/tmp/report.txt")
        self.assertNotIn("LATECH_BUILD_CACHE", env)
        self.assertNotIn("LATECH_TIMINGS", env)
        self.assertNotIn("LATECH_TEXLIVE_ROOT", env)

    def run_checker(self, peak=(1000, 100000), explicit_budget=True, pdf_for_run=None,
                    counts_for_run=None, report_for_run=None, exit_code=0, extra_args=()):
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "allocations"

            def fake_measure(command, directory, timeout, sample):
                job = sample["job"]
                pages = (checker.RESTORE if job in checker.RESTORE else checker.COMPILE)[job]
                expected = (f"Wrote result.pdf ({pages} {'page' if pages == 1 else 'pages'}, 2 passes)."
                            if job in checker.RESTORE
                            else f"Compiled {pages} page(s) to result.pdf (")
                (directory / "stdout.log").write_bytes(expected.encode())
                pdf = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n"
                if pdf_for_run is not None:
                    pdf = b"%PDF-1.7\n" + str(pdf_for_run(sample["run"])).encode() + b"\n%%EOF\n"
                (directory / "result.pdf").write_bytes(pdf)
                if job in checker.STREAMS:
                    path, content = checker.STREAMS[job]
                    (directory / "target" / path).write_bytes(content)
                counts = counts_for_run(sample["run"], job) if counts_for_run else peak
                if report_for_run is not None:
                    text = report_for_run(sample["run"], job)
                else:
                    text = f"allocation_requests={counts[0]}\nrequested_bytes={counts[1]}\n"
                if text is not None:
                    (directory / checker.REPORT_NAME).write_text(text, encoding="utf-8")
                sample["exit"] = exit_code

            args = ["--binary", sys.executable, "--runs", "2", "--output", str(output), *extra_args]
            if explicit_budget:
                args += ["--requests", "100000", "--bytes", "1000000"]
            with patch.object(checker, "measure", fake_measure), \
                    contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()):
                code = checker.main(args)
            reports = list(output.glob("*/report.json"))
            self.assertEqual(len(reports), 1)
            return code, json.loads(reports[0].read_text(encoding="utf-8"))

    def test_passing_budget_reports_complete_success(self):
        code, report = self.run_checker()
        self.assertEqual(code, 0)
        self.assertTrue(report["complete"])
        self.assertTrue(report["passed"])
        self.assertEqual(len(report["samples"]), 2 * len(checker.COMPILE))
        self.assertTrue(all(not sample["errors"] for sample in report["samples"]))
        self.assertTrue(all(sample["allocation_requests"] == 1000 for sample in report["samples"]))
        self.assertEqual(report["limits"], {job: {"allocation_requests": 100000, "requested_bytes": 1000000}
                                             for job in checker.COMPILE})

    def test_over_budget_requests_and_bytes_fail_every_sample(self):
        for budget, key, value, limit in [
            (["--requests", "100", "--bytes", "1000000"], "allocation_requests", 1000, 100),
            (["--requests", "100000", "--bytes", "10"], "requested_bytes", 100000, 10),
        ]:
            with self.subTest(key=key):
                code, report = self.run_checker(explicit_budget=False, extra_args=budget)
                self.assertEqual(code, 1)
                self.assertTrue(report["complete"])
                self.assertFalse(report["passed"])
                for sample in report["samples"]:
                    self.assertTrue(any(f"{key}={value} outside 1..{limit}" in error
                                        for error in sample["errors"]), sample)

    def test_changed_pdf_between_runs_fails(self):
        code, report = self.run_checker(pdf_for_run=lambda run: run)
        self.assertEqual(code, 1)
        self.assertFalse(report["passed"])
        self.assertTrue(any("input or PDF differs from the first run" in error
                            for sample in report["samples"] for error in sample["errors"]))

    def test_changed_allocation_counts_between_runs_fail(self):
        code, report = self.run_checker(counts_for_run=lambda run, job: (run, run))
        self.assertEqual(code, 1)
        self.assertFalse(report["passed"])
        self.assertTrue(any("allocation counts differ from the first run" in error
                            for sample in report["samples"] for error in sample["errors"]))

    def test_missing_or_malformed_report_fails(self):
        for label, builder, expected in [
            ("missing", lambda run, job: None, "missing allocation report"),
            ("malformed", lambda run, job: "allocation_requests=oops\nrequested_bytes=2\n",
             "malformed allocation report"),
        ]:
            with self.subTest(label=label):
                code, report = self.run_checker(report_for_run=builder)
                self.assertEqual(code, 1)
                self.assertFalse(report["passed"])
                self.assertTrue(any(expected in error for sample in report["samples"]
                                    for error in sample["errors"]))

    def test_nonzero_exit_fails(self):
        code, report = self.run_checker(exit_code=1)
        self.assertEqual(code, 1)
        self.assertFalse(report["passed"])
        self.assertTrue(all(any("compiler or measurement failed with exit 1" in error
                                for error in sample["errors"]) for sample in report["samples"]))

    @unittest.skipUnless(sys.platform == "linux", "Linux has calibrated default budgets")
    def test_linux_default_budget_passes_end_to_end(self):
        code, report = self.run_checker(peak=(1000, 100000), explicit_budget=False)
        self.assertEqual(code, 0)
        self.assertTrue(report["passed"])
        self.assertEqual(report["limits"], checker.DEFAULT_BUDGETS["linux"]["compile"])

    def test_restored_profile_checks_article_and_book(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            format_path = root / "stock.ltf"
            format_path.write_bytes(b"format")
            texlive = root / "texlive"
            for name in ("texmf-var", "texmf-dist"):
                tree = texlive / name
                tree.mkdir(parents=True)
                (tree / "ls-R").write_bytes(b"index")
            code, report = self.run_checker(extra_args=[
                "--format", str(format_path), "--texlive-root", str(texlive)])
            self.assertEqual(code, 0)
            self.assertTrue(report["complete"])
            self.assertTrue(report["passed"])
            self.assertEqual(report["profile"], "build --format")
            self.assertEqual(len(report["samples"]), 2 * len(checker.RESTORE))
            self.assertEqual({sample["job"] for sample in report["samples"]}, set(checker.RESTORE))
            self.assertEqual(report["formatSha256"], hashlib.sha256(b"format").hexdigest())
            self.assertEqual(report["indexes"], {"texmf-var": hashlib.sha256(b"index").hexdigest(),
                                                 "texmf-dist": hashlib.sha256(b"index").hexdigest()})

    def test_cli_validation_errors_preserved(self):
        cases = [
            (["--format", "saved.ltf"], "supply --format and --texlive-root together"),
            (["--runs", "1"], "at least two runs and a finite positive timeout are required"),
            (["--timeout", "0"], "at least two runs and a finite positive timeout are required"),
            (["--requests", "0"], "budgets must be positive integers"),
            (["--bytes", "-1"], "budgets must be positive integers"),
        ]
        for argv, message in cases:
            with self.subTest(argv=argv), contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()) as stderr:
                with self.assertRaises(SystemExit) as raised:
                    checker.main(argv)
            self.assertEqual(raised.exception.code, 2)
            self.assertIn(message, stderr.getvalue())


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Self-checks for the local document and package matrix runner."""

import contextlib
import copy
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "document_matrix", Path(__file__).with_name("check-document-matrix.py"))
runner = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(runner)


def observation(**overrides):
    pages_detail = [
        {
            "width": 612.0,
            "height": 792.0,
            "rotation": 0,
            "boxes": {
                "mediabox": [0.0, 0.0, 612.0, 792.0],
                "cropbox": [0.0, 0.0, 612.0, 792.0],
                "bleedbox": [0.0, 0.0, 612.0, 792.0],
                "trimbox": [0.0, 0.0, 612.0, 792.0],
                "artbox": [0.0, 0.0, 612.0, 792.0],
            },
            "text_length": 11,
            "text_sha256": "page-hash",
            "text_excerpt": "Hello world",
            "link_count": 0,
            "fonts": [{"name": "CMR10", "type": "Type1", "embedded": True}],
        },
        {
            "width": 612.0,
            "height": 792.0,
            "rotation": 0,
            "boxes": {
                "mediabox": [0.0, 0.0, 612.0, 792.0],
                "cropbox": [0.0, 0.0, 612.0, 792.0],
                "bleedbox": [0.0, 0.0, 612.0, 792.0],
                "trimbox": [0.0, 0.0, 612.0, 792.0],
                "artbox": [0.0, 0.0, 612.0, 792.0],
            },
            "text_length": 8,
            "text_sha256": "page-two-hash",
            "text_excerpt": "Page two",
            "link_count": 0,
            "fonts": [{"name": "CMR10", "type": "Type1", "embedded": True}],
        },
    ]
    value = {
        "sha256": "0" * 64,
        "bytes": 100,
        "pages": 2,
        "page_sizes": [[612.0, 792.0], [612.0, 792.0]],
        "rotations": [0, 0],
        "pages_detail": pages_detail,
        "text_pages": ["Hello world", "Page two"],
        "text_normalized": "Hello world Page two",
        "text_sha256": "text-hash",
        "links_pages": [[], []],
        "link_count": 0,
        "outline": [],
        "bookmark_count": 0,
        "fonts": [{"name": "CMR10", "type": "Type1", "embedded": True}],
        "fonts_embedded": True,
        "render_dpi": 72,
        "renders": [
            {"width": 612, "height": 792, "sha256": "render-one"},
            {"width": 612, "height": 792, "sha256": "render-two"},
        ],
    }
    value.update(overrides)
    return value


class DocumentMatrixSelfChecks(unittest.TestCase):
    def make_repo(self, temporary):
        root = Path(temporary) / "repo"
        (root / "proj").mkdir(parents=True)
        (root / "proj/main.tex").write_text("\\documentclass{article}\n\\begin{document}Hello\n\\end{document}\n")
        return root

    def base_case(self, **overrides):
        case = {
            "id": "case-one",
            "group": "document",
            "profile": "compile",
            "path": "proj/main.tex",
            "workspace": "proj",
            "expect": {"exit": 0, "pages": 1, "text": ["Hello"]},
        }
        case.update(overrides)
        return case

    def write_manifest(self, path, cases, **extra):
        data = {"version": 1, "cases": cases}
        data.update(extra)
        path.write_text(json.dumps(data, indent=2))

    def assert_manifest_error(self, data, root, pattern):
        with self.assertRaisesRegex(runner.ManifestError, pattern):
            runner.validate_manifest(data, root)

    def test_repository_manifest_is_valid_and_complete(self):
        manifest = runner.load_manifest(ROOT / "conformance/document-matrix.json", root=ROOT)
        ids = [case["id"] for case in manifest["cases"]]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertGreaterEqual(len(ids), 25)
        groups = {case["group"] for case in manifest["cases"]}
        self.assertTrue({"real-document", "base-class", "package", "native-document", "rejection"} <= groups)
        base_classes = {
            case["id"] for case in manifest["cases"] if case["group"] == "base-class"
        }
        self.assertTrue({
            "class-article", "class-report", "class-book", "class-letter",
            "class-proc", "class-minimal", "class-slides", "class-ltxdoc",
            "class-ltxguide", "class-ltnews", "class-article-options",
            "class-amsart", "class-amsbook", "class-amsproc",
            "class-extarticle", "class-extreport", "class-scrartcl",
            "class-memoir", "class-standalone", "class-IEEEtran",
            "class-llncs",
        } <= base_classes)
        for case in manifest["cases"]:
            if case["group"] == "base-class":
                self.assertEqual(case["profile"], "build")
                self.assertEqual(case["reference"], {"engine": "pdflatex", "passes": 2})
        packages = {
            case["id"] for case in manifest["cases"] if case["group"] == "package"
        }
        self.assertTrue({
            "package-amsmath", "package-array", "package-babel",
            "package-booktabs-siunitx", "package-booktabs-siunitx-ls",
            "package-caption", "package-enumitem", "package-fancyhdr",
            "package-geometry", "package-graphicx", "package-hyperref",
            "package-longtable", "package-multicol", "package-tabularx",
            "package-url", "package-verbatim", "package-xcolor",
            "package-afterpage", "package-calc", "package-color",
            "package-hhline", "package-latex-lab-metadata",
            "package-latex-lab-table", "package-rotating", "package-varioref",
            "package-alltt", "package-amsthm", "package-bm", "package-colortbl",
            "package-dcolumn", "package-enumerate", "package-float",
            "package-indentfirst", "package-lscape", "package-makecell",
            "package-multirow", "package-shortvrb", "package-trig",
            "package-theorem", "package-xspace", "package-fix-cm",
            "package-ifthen", "package-upref", "package-etoolbox",
            "package-parskip", "package-setspace", "package-fancyvrb",
            "package-listings", "package-titlesec", "package-tocloft",
            "package-subcaption", "package-cleveref",
            "package-threeparttable", "package-xurl", "package-braket",
            "package-appendix", "package-acronym", "package-adjustbox",
            "package-arydshln", "package-blindtext", "package-cellspace",
            "package-chngcntr", "package-cite", "package-comment",
            "package-csquotes", "package-dashrule", "package-datetime",
            "package-doi", "package-emptypage", "package-endnotes",
            "package-epigraph", "package-fancybox", "package-flafter",
            "package-footmisc", "package-framed", "package-ifthenx",
            "package-lastpage", "package-lipsum", "package-mdframed",
            "package-natbib", "package-needspace", "package-paralist",
            "package-ragged2e", "package-subfig", "package-supertabular",
            "package-tabulary", "package-tcolorbox", "package-textcase",
            "package-titletoc", "package-titling", "package-tocbibind",
            "package-wrapfig", "package-xstring", "package-xtab",
        } <= packages)
        for package_id in (
            "package-multicol", "package-tabularx", "package-verbatim",
            "package-caption", "package-enumitem", "package-fancyhdr", "package-url",
            "package-afterpage", "package-calc", "package-color", "package-hhline",
            "package-latex-lab-metadata", "package-latex-lab-table",
            "package-rotating", "package-varioref", "package-alltt",
            "package-amsthm", "package-bm", "package-colortbl",
            "package-dcolumn", "package-enumerate", "package-float",
            "package-indentfirst", "package-lscape", "package-makecell",
            "package-multirow", "package-shortvrb", "package-trig",
            "package-theorem", "package-xspace", "package-fix-cm",
            "package-ifthen", "package-upref", "package-etoolbox",
            "package-parskip", "package-setspace", "package-fancyvrb",
            "package-listings", "package-titlesec", "package-tocloft",
            "package-subcaption", "package-cleveref",
            "package-threeparttable", "package-xurl", "package-braket",
            "package-appendix", "package-acronym", "package-adjustbox",
            "package-arydshln", "package-blindtext", "package-cellspace",
            "package-chngcntr", "package-cite", "package-comment",
            "package-csquotes", "package-dashrule", "package-datetime",
            "package-doi", "package-emptypage", "package-endnotes",
            "package-epigraph", "package-fancybox", "package-flafter",
            "package-footmisc", "package-framed", "package-ifthenx",
            "package-lastpage", "package-lipsum", "package-mdframed",
            "package-natbib", "package-needspace", "package-paralist",
            "package-ragged2e", "package-subfig", "package-supertabular",
            "package-tabulary", "package-tcolorbox", "package-textcase",
            "package-titletoc", "package-titling", "package-tocbibind",
            "package-wrapfig", "package-xstring", "package-xtab",
        ):
            case = next(case for case in manifest["cases"] if case["id"] == package_id)
            self.assertEqual(case["profile"], "build")
            self.assertEqual(case["reference"], {"engine": "pdflatex", "passes": 2})
        thermal = next(case for case in manifest["cases"] if case["id"] == "document-thermal-ring")
        self.assertIn("text", thermal["reference"]["ignore"])
        self.assertTrue(thermal["reference"]["ignore"]["text"].strip())
        self.assertTrue(all(case["expect"] for case in manifest["cases"]))

    def test_duplicate_ids_and_missing_inputs(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            duplicate = [self.base_case(), self.base_case()]
            self.assert_manifest_error({"version": 1, "cases": duplicate}, root, "duplicate case id")
            missing_source = self.base_case(path="proj/missing.tex")
            self.assert_manifest_error({"version": 1, "cases": [missing_source]}, root, "missing input file")
            missing_workspace = self.base_case(workspace="missing")
            self.assert_manifest_error({"version": 1, "cases": [missing_workspace]}, root, "missing directory")
            escaping = self.base_case(path="../outside.tex")
            self.assert_manifest_error({"version": 1, "cases": [escaping]}, root, "escapes the repository")
            manifest_path = Path(temporary) / "missing-manifest.json"
            with self.assertRaisesRegex(runner.ManifestError, "missing manifest"):
                runner.load_manifest(manifest_path, root=root)

    def test_missing_catalog_and_unknown_case_fail_before_execution(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            manifest_path = Path(temporary) / "matrix.json"
            self.write_manifest(manifest_path, [self.base_case()])
            output = Path(temporary) / "out"
            with contextlib.redirect_stderr(io.StringIO()) as stderr, patch.object(
                    runner, "execute_case") as execute:
                code = runner.main([
                    "--manifest", str(Path(temporary) / "absent.json"),
                    "--binary", sys.executable, "--output", str(output),
                ], root=root)
            self.assertEqual(code, 2)
            self.assertIn("missing manifest", stderr.getvalue())
            execute.assert_not_called()
            self.assertFalse(output.exists())
            with contextlib.redirect_stderr(io.StringIO()) as stderr, patch.object(
                    runner, "execute_case") as execute:
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--case", "unknown-case", "--output", str(output),
                ], root=root)
            self.assertEqual(code, 2)
            self.assertIn("unknown case id", stderr.getvalue())
            execute.assert_not_called()
            with contextlib.redirect_stderr(io.StringIO()) as stderr, patch.object(
                    runner, "execute_case") as execute:
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--filter", "does-not-match", "--output", str(output),
                ], root=root)
            self.assertEqual(code, 2)
            self.assertIn("no cases selected", stderr.getvalue())
            execute.assert_not_called()

    def test_manifest_validation_catches_malformed_fields(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            self.assert_manifest_error({"version": 2, "cases": [self.base_case()]}, root, "version")
            self.assert_manifest_error({"version": 1, "extra": 1, "cases": [self.base_case()]}, root, "unknown manifest keys")
            self.assert_manifest_error({"version": 1, "cases": []}, root, "nonempty list")
            case = self.base_case()
            del case["workspace"]
            self.assert_manifest_error({"version": 1, "cases": [case]}, root, "missing required key")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(id="bad id")]}, root, "must match")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(group="Bad")]}, root, "group must match")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(profile="fly")]}, root, "profile")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(expect={"pages": 1})]}, root, r"\.text")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(expect={"pages": 0, "text": ["x"]})]}, root, "pages")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(expect={"pages": 1, "text": ["x"], "patterns": [".*"]})]}, root, "empty input")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(options=["-o", "other.pdf"])]}, root, "runner flag")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(timeout=0)]}, root, "timeout")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(expect={"exit": "nonzero"})]}, root, "patterns")
            self.assert_manifest_error({
                "version": 1,
                "cases": [self.base_case(expect={"exit": "nonzero", "patterns": ["bad"], "pages": 1})],
            }, root, "only declare exit and patterns")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(expect={"pages": 1, "text": ["x"], "sha256": "abc"})]}, root, "sha256")
            reference = {"engine": "pdftex", "passes": 1}
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(reference=reference)]}, root, "engine")
            reference = {"engine": "pdflatex", "passes": 1, "ignore": {"unknown": "why"}}
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(reference=reference)]}, root, "unknown check")
            reference = {"engine": "pdflatex", "passes": 1, "ignore": {"text": ""}}
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(reference=reference)]}, root, "documented reason")
            reference = {"engine": "pdflatex", "passes": 9}
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(reference=reference)]}, root, "passes")
            reference = {"engine": "pdflatex", "expect_exit": "nonzero", "patterns": ["bad"]}
            self.assert_manifest_error({"version": 1, "cases": [self.base_case(reference=reference)]}, root, "expect_exit")
            reference = {"engine": "pdflatex", "expect_exit": "nonzero", "patterns": ["bad"]}
            reject_case = self.base_case(expect={"exit": "nonzero", "patterns": ["bad"]}, reference=reference)
            reject_case["reference"]["passes"] = 2
            self.assert_manifest_error({"version": 1, "cases": [reject_case]}, root, "single reference pass")

    def test_symlink_workspace_is_rejected(self):
        if not hasattr(Path, "symlink_to"):
            self.skipTest("symlinks unavailable")
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            try:
                (root / "proj/link.tex").symlink_to(root / "proj/main.tex")
            except OSError:
                self.skipTest("symlinks unavailable")
            self.assert_manifest_error({"version": 1, "cases": [self.base_case()]}, root, "symlink")

    def test_expected_observation_checks(self):
        obs = observation()
        expect = {
            "exit": 0,
            "pages": 2,
            "text": ["Hello world", "Page two"],
            "geometry": {"page_size_pt": [612.0, 792.0], "rotations": [0, 0]},
            "links": 0,
            "bookmarks": 0,
            "fonts_embedded": True,
            "sha256": "0" * 64,
        }
        self.assertEqual(runner.compare_expected(obs, expect), [])
        errors = runner.compare_expected(obs, dict(expect, pages=1))
        self.assertTrue(any("expected 1 pages" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, text=["Missing fragment"]))
        self.assertTrue(any("missing expected PDF text" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, sha256="f" * 64))
        self.assertTrue(any("PDF sha256" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, geometry={"page_size_pt": [595.0, 842.0]}))
        self.assertTrue(any("page 1 size" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, geometry={"rotations": [0, 90]}))
        self.assertTrue(any("page rotations" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, links=1))
        self.assertTrue(any("link count" in error for error in errors))
        errors = runner.compare_expected(obs, dict(expect, bookmarks=2))
        self.assertTrue(any("bookmark count" in error for error in errors))
        errors = runner.compare_expected(observation(fonts_embedded=False), expect)
        self.assertTrue(any("fonts" in error and "embedded" in error for error in errors))
        self.assertEqual(runner.matches_patterns("error: obsolete package", ["obsolete"]), [])
        self.assertEqual(runner.matches_patterns("error: unknown command", ["obsolete"]), ["obsolete"])

    def test_reference_comparison_detects_mismatches_and_explicit_ignore(self):
        actual = observation()
        reference = observation()
        diffs, ignored, errors = runner.compare_reference(actual, reference, {})
        self.assertEqual((diffs, ignored, errors), ({}, {}, []))
        reference["pages"] = 1
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("pages", diffs)
        self.assertTrue(any("reference pages differs" in error for error in errors))
        reference = observation(text_pages=["Hello world", "Different text"])
        diffs, ignored, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("text", diffs)
        self.assertTrue(any("reference text differs" in error for error in errors))
        diffs, ignored, errors = runner.compare_reference(
            actual, reference, {"ignore": {"text": "documented extraction difference"}})
        self.assertIn("text", diffs)
        self.assertEqual(errors, [])
        self.assertEqual(ignored["text"]["reason"], "documented extraction difference")
        self.assertIn("difference", ignored["text"])
        reference = observation(renders=[
            {"width": 612, "height": 792, "sha256": "render-one"},
            {"width": 612, "height": 792, "sha256": "different"},
        ])
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("render", diffs)
        self.assertTrue(any("reference render differs" in error for error in errors))
        reference = observation(fonts=[{"name": "CMR10", "type": "Type1", "embedded": False}])
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("fonts", diffs)
        reference = observation(outline=[{"level": 1, "title": "Section", "page": 1, "dest": {"kind": 4, "nameddest": "section.1"}}])
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("toc", diffs)
        reference = observation(page_sizes=[[612.0, 792.0], [595.0, 842.0]])
        reference["pages_detail"][1]["width"] = 595.0
        reference["pages_detail"][1]["height"] = 842.0
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("geometry", diffs)
        reference = observation()
        reference["links_pages"] = [[{"kind": 4, "from": [0.0, 0.0, 10.0, 10.0], "to": [20.0, 30.0], "page": 1}], []]
        reference["link_count"] = 1
        diffs, _, errors = runner.compare_reference(actual, reference, {})
        self.assertIn("links", diffs)
        actual_links = observation()
        actual_links["links_pages"] = [[{"kind": 4, "from": [0.0, 0.0, 10.0, 10.0], "to": [20.0, 30.0], "page": 1}], []]
        tolerance = copy.deepcopy(reference)
        tolerance["links_pages"][0][0]["from"] = [0.05, 0.0, 10.0, 10.0]
        diffs, _, errors = runner.compare_reference(actual_links, tolerance, {})
        self.assertNotIn("links", diffs)

    def test_report_counts_and_status_classification(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            (root / "proj/second.tex").write_text("second\n")
            (root / "proj/third.tex").write_text("third\n")
            cases = [
                self.base_case(id="pass-case", path="proj/main.tex",
                               reference={"engine": "pdflatex", "passes": 1}),
                self.base_case(id="reject-case", path="proj/main.tex",
                               expect={"exit": "nonzero", "patterns": ["bad"]}),
                self.base_case(id="skip-case", path="proj/second.tex", skip="manual skip"),
            ]
            manifest_path = Path(temporary) / "matrix.json"
            self.write_manifest(manifest_path, cases)
            results = {
                "pass-case": {
                    "id": "pass-case", "group": "document", "profile": "compile",
                    "status": "PASS", "reason": None, "errors": [],
                    "compile": None, "observed": None,
                    "reference": {"requested": True, "status": "matched-ignoring",
                                  "ignored": {"text": {"reason": "why", "difference": "text"}}},
                    "artifacts": {},
                },
                "reject-case": {
                    "id": "reject-case", "group": "document", "profile": "compile",
                    "status": "REJECTED", "reason": None, "errors": [],
                    "compile": None, "observed": None, "reference": None, "artifacts": {},
                },
                "skip-case": {
                    "id": "skip-case", "group": "document", "profile": "compile",
                    "status": "SKIP", "reason": "manifest skip: manual skip", "errors": [],
                    "compile": None, "observed": None, "reference": None, "artifacts": {},
                },
            }
            output = Path(temporary) / "out"
            with contextlib.redirect_stdout(io.StringIO()), patch.object(
                    runner, "execute_case", side_effect=lambda case, context: results[case["id"]]):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--output", str(output),
                ], root=root)
            self.assertEqual(code, 0)
            report = json.loads((output / "report.json").read_text())
            self.assertEqual(report["counts"], {
                "total": 3, "passed": 1, "rejected": 1, "skipped": 1, "failed": 0})
            self.assertEqual(report["referenceCounts"]["matchedWithIgnored"], 1)
            self.assertEqual(report["referenceCounts"]["ignoredChecks"], 1)
            self.assertEqual(report["groups"]["document"], {
                "total": 3, "passed": 1, "rejected": 1, "skipped": 1, "failed": 0})
            summary = (output / "summary.txt").read_text()
            self.assertIn("Counts: total=3 pass=1 reject=1 skip=1 fail=0", summary)
            self.assertIn("matched-with-ignored=1", summary)
            self.assertIn("SKIP skip-case: manifest skip: manual skip", summary)
            self.assertIn("PASS pass-case (reference ignored: text)", summary)
            strict_output = Path(temporary) / "strict-out"
            with contextlib.redirect_stdout(io.StringIO()), patch.object(
                    runner, "execute_case", side_effect=lambda case, context: results[case["id"]]):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--strict", "--output", str(strict_output),
                ], root=root)
            self.assertEqual(code, 1)

    def test_cli_failure_reporting(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            manifest_path = Path(temporary) / "matrix.json"
            self.write_manifest(manifest_path, [self.base_case(id="failure-case")])
            output = Path(temporary) / "out"
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--output", str(output),
                ], root=root)
            self.assertEqual(code, 1)
            report = json.loads((output / "report.json").read_text())
            self.assertEqual(report["counts"]["failed"], 1)
            self.assertEqual(report["cases"][0]["status"], "FAIL")
            self.assertIn("latech exited with status", report["cases"][0]["reason"])
            summary = (output / "summary.txt").read_text()
            self.assertIn("Counts: total=1 pass=0 reject=0 skip=0 fail=1", summary)
            self.assertIn("FAIL failure-case:", summary)
            self.assertIn("Counts: total=1", stdout.getvalue())

    def test_expected_mismatch_is_reported(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            manifest_path = Path(temporary) / "matrix.json"
            self.write_manifest(manifest_path, [self.base_case(id="mismatch-case")])

            def fake_run(command, cwd, timeout, stdout_path, stderr_path, env=None):
                (Path(cwd) / "latech.pdf").write_bytes(b"%PDF-1.7\n%%EOF\n")
                Path(stdout_path).parent.mkdir(parents=True, exist_ok=True)
                Path(stdout_path).write_text("compiled\n")
                Path(stderr_path).write_text("")
                return {"exit": 0, "timedOut": False, "logLimit": False}

            output = Path(temporary) / "out"
            with patch.object(runner, "run_command", side_effect=fake_run), \
                    patch.object(runner, "observe_pdf", return_value=observation()), \
                    contextlib.redirect_stdout(io.StringIO()):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--output", str(output),
                ], root=root)
            self.assertEqual(code, 1)
            report = json.loads((output / "report.json").read_text())
            self.assertEqual(report["counts"]["failed"], 1)
            result = report["cases"][0]
            self.assertEqual(result["status"], "FAIL")
            self.assertEqual(result["reason"], "output expectation mismatch")
            self.assertTrue(any("expected 1 pages" in error for error in result["errors"]))
            summary = (output / "summary.txt").read_text()
            self.assertIn("FAIL mismatch-case: output expectation mismatch", summary)
            self.assertIn("expected 1 pages, observed 2", summary)

    def test_reference_unavailable_skips_reference_cases(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = self.make_repo(temporary)
            manifest_path = Path(temporary) / "matrix.json"
            case = self.base_case(profile="build", reference={"engine": "pdflatex", "passes": 1})
            self.write_manifest(manifest_path, [case])
            output = Path(temporary) / "out"
            with patch.object(runner, "resolve_reference", return_value=None), \
                    contextlib.redirect_stdout(io.StringIO()):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--output", str(output),
                ], root=root)
            self.assertEqual(code, 0)
            report = json.loads((output / "report.json").read_text())
            self.assertEqual(report["counts"], {
                "total": 1, "passed": 0, "rejected": 0, "skipped": 1, "failed": 0})
            self.assertEqual(report["referenceCounts"]["skipped"], 1)
            result = report["cases"][0]
            self.assertEqual(result["status"], "SKIP")
            self.assertIn("reference tool unavailable", result["reason"])
            strict_output = Path(temporary) / "strict-out"
            with patch.object(runner, "resolve_reference", return_value=None), \
                    contextlib.redirect_stdout(io.StringIO()):
                code = runner.main([
                    "--manifest", str(manifest_path), "--binary", sys.executable,
                    "--strict", "--output", str(strict_output),
                ], root=root)
            self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main(verbosity=2)

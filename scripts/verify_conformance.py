#!/usr/bin/env python3
"""Checks for false compatibility passes and owned-process termination."""
import argparse
import contextlib
import copy
import importlib.util
import io
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import types
import unittest
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("conformance", Path(__file__).with_name("conformance.py"))
runner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(runner)


class RunnerContracts(unittest.TestCase):
    def source_case(self):
        return {"id": "source-case", "adapted": True, "profile": "source-initex", "path": "conformance/fixtures/scopes.tex", "workspace": "conformance/fixtures", "expect": {"messages": ["observed-semantic-event"]}}

    def arguments(self, reference=False):
        return argparse.Namespace(binary=Path(sys.executable), include_dir=[], timeout=1, reference=reference, reference_bin=None, renderer=None)

    def assert_owned_child_stopped(self, pid):
        if os.name == "nt":
            import ctypes
            from ctypes import wintypes
            api = ctypes.WinDLL("kernel32", use_last_error=True)
            api.OpenProcess.argtypes, api.OpenProcess.restype = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD], wintypes.HANDLE
            api.WaitForSingleObject.argtypes, api.WaitForSingleObject.restype = [wintypes.HANDLE, wintypes.DWORD], wintypes.DWORD
            api.CloseHandle.argtypes, api.CloseHandle.restype = [wintypes.HANDLE], wintypes.BOOL
            handle = api.OpenProcess(0x100000, False, pid)  # SYNCHRONIZE
            try:
                live = bool(handle) and api.WaitForSingleObject(handle, 0) == 258
            finally:
                if handle:
                    api.CloseHandle(handle)
        else:
            try:
                os.kill(pid, 0)
                state = Path(f"/proc/{pid}/stat")
                live = not (state.exists() and state.read_text().rsplit(")", 1)[1].split()[0] in {"Z", "X"})
            except ProcessLookupError:
                live = False
        if live:
            # A failing ownership regression must not itself leave a sleeper.
            if os.name == "nt":
                subprocess.run(["taskkill.exe", "/PID", str(pid), "/T", "/F"], capture_output=True, timeout=10, creationflags=subprocess.CREATE_NO_WINDOW)
            else:
                os.kill(pid, signal.SIGKILL)
        self.assertFalse(live, f"owned descendant {pid} remained alive")

    def test_trip_protocol_harness_self_test(self):
        spec = importlib.util.spec_from_file_location("check_trip", Path(__file__).with_name("check-trip.py"))
        harness = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = harness
        self.addCleanup(sys.modules.pop, spec.name, None)
        spec.loader.exec_module(harness)
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(harness.self_test(), 0)
        self.assertIn("check-trip self-test: PASS", output.getvalue())

    def test_expl3_loader_path_matches_resolved_symlink_alias(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            real_dir = root / "real"
            real_dir.mkdir()
            loader = real_dir / "expl3-generic.tex"
            loader.write_text("x", encoding="utf-8")
            alias = root / "alias"
            try:
                alias.symlink_to(real_dir, target_is_directory=True)
            except (OSError, NotImplementedError):
                alias = None
            if alias is not None:
                self.assertTrue(runner.same_loader_path(str(alias / "expl3-generic.tex"), loader))
                self.assertFalse(runner.same_loader_path(str(alias / "other.tex"), loader))
            nested = real_dir / "nested"
            nested.mkdir()
            self.assertTrue(runner.same_loader_path(str(nested / ".." / "expl3-generic.tex"), loader))
            self.assertFalse(runner.same_loader_path(str(root / "missing.tex"), loader))

    def test_l3build_event_channel_preserves_input_markers_and_recovered_errors(self):
        stderr = (
            "job.lvt:1:1: warning: TeX input: (./article.cls\n"
            "article.cls:2:1: warning: TeX write (log): File: article.cls\n"
            "job.lvt:4:1: error: TeX diagnostic: ! LaTeX Error: Bad.\n"
            "For immediate help type H <return>.\n"
            "l.4 \\bad\n"
            "job.lvt:5:1: note: macro defined here\n"
            "job.lvt:6:1: warning: TeX message: END\n"
        )
        self.assertEqual(runner.tex_event_transcript(stderr).splitlines(),
                         ["File: article.cls", "END"])
        self.assertEqual(runner.tex_event_transcript(stderr, include_input=True).splitlines(),
                         ["(./article.cls", "File: article.cls", "END"])
        self.assertEqual(
            runner.tex_event_transcript(stderr, include_input=True, include_diagnostic_errors=True).splitlines(),
            ["(./article.cls", "File: article.cls", "! LaTeX Error: Bad.",
             "For immediate help type H <return>.", "l.4 \\bad", "END"])

    def test_l3build_support_staging_copies_reviewed_install_files_only(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            runtime, workspace = root / "runtime", root / "workspace"
            for directory, files in {
                "base": {"article.cls": "base-class", "hyphen.cfg": "patterns",
                         "article.dtx": "source", "notes.txt": "skip"},
                "firstaid": {"latex2e-first-aid-for-external-files.ltx": "firstaid",
                             "firstaid.dtx": "skip"},
                "expl3": {"expl3.sty": "expl3", "l3names.def": "names",
                          "l3backend-pdftex.def": "backend", "l3doc.cls": "docclass",
                          "expl3.dtx": "skip"},
            }.items():
                (runtime / directory).mkdir(parents=True)
                for name, content in files.items():
                    (runtime / directory / name).write_text(content)
            workspace.mkdir()
            (workspace / "hyphen.cfg").write_text("preserved support")
            base = types.SimpleNamespace(suite=runner.Latex2eSuite("base", {}), runtime=runtime)
            runner.Latex2eRuntime.stage_workspace(base, workspace)
            self.assertEqual((workspace / "hyphen.cfg").read_text(), "preserved support")
            self.assertEqual((workspace / "article.cls").read_text(), "base-class")
            self.assertEqual((workspace / "latex2e-first-aid-for-external-files.ltx").read_text(), "firstaid")
            self.assertFalse((workspace / "article.dtx").exists())
            self.assertFalse((workspace / "notes.txt").exists())
            l3_workspace = root / "l3workspace"
            l3_workspace.mkdir()
            l3 = types.SimpleNamespace(
                suite=runner.Latex2eSuite("l3kernel", {}, upstream="latex3", checkruns=1), runtime=runtime)
            runner.Latex2eRuntime.stage_workspace(l3, l3_workspace)
            for name in ("expl3.sty", "l3names.def", "l3backend-pdftex.def", "l3doc.cls"):
                self.assertTrue((l3_workspace / name).is_file())
            self.assertFalse((l3_workspace / "expl3.dtx").exists())
            self.assertFalse((l3_workspace / "article.cls").exists())

    def test_l3build_diagnostic_exit_modes_are_explicit(self):
        for diagnostics, exit_code, matches in [
            (False, 0, True), (False, 1, False), (True, 1, True), (True, 0, False),
        ]:
            with self.subTest(diagnostics=diagnostics, exit_code=exit_code):
                self.assertEqual(runner.l3build_exit_matches(exit_code, diagnostics), matches)

    def test_l3build_review_rejects_unreviewed_protocol_modes_and_outputs(self):
        profile = "l3build-latex3-format"
        suite = runner.LATEX2E_SUITES[profile]
        source = "l3kernel/testfiles/m3clist006.lvt"
        review = suite.cases["m3clist006.lvt"]
        base = {
            "id": "reviewed-case", "profile": profile, "upstream": suite.upstream,
            "catalogEntry": True, "adapted": True, "sourcePath": source,
            "path": "target/conformance/upstream/latex3/" + source,
            "expectedfile": "target/conformance/upstream/latex3/l3kernel/testfiles/m3clist006.tlg",
            "expectedSha256": "0" * 64,
            "l3build": {"checkruns": suite.checkruns, "configuration": suite.configuration},
            "managed_outputs": list(review.managed_outputs),
        }
        args = argparse.Namespace(binary=Path(sys.executable), include_dir=[], timeout=1,
                                  reference=True, texmf_root=Path("."))
        result = {"id": base["id"]}
        for field, value, message in [
            ("typeset", True, "replay mode"),
            ("diagnostics", True, "diagnostic-exit mode"),
        ]:
            case = copy.deepcopy(base)
            case["l3build"][field] = value
            with self.subTest(field=field), tempfile.TemporaryDirectory() as temporary, self.assertRaisesRegex(runner.ContractError, message):
                runner.execute_l3build_latex2e(case, args, Path(temporary), result, {})
        case = copy.deepcopy(base)
        case["l3build"]["compare_final_pass"] = True
        with self.subTest(field="compare_final_pass"), tempfile.TemporaryDirectory() as temporary, self.assertRaisesRegex(runner.ContractError, "pass-comparison mode"):
            runner.execute_l3build_latex2e(case, args, Path(temporary), result, {})
        case = copy.deepcopy(base)
        case["l3build"]["pdf_output"] = True
        with self.subTest(field="pdf_output"), tempfile.TemporaryDirectory() as temporary, self.assertRaisesRegex(runner.ContractError, "PDF output mode"):
            runner.execute_l3build_latex2e(case, args, Path(temporary), result, {})
        case = copy.deepcopy(base)
        case["managed_outputs"] = []
        with tempfile.TemporaryDirectory() as temporary, self.assertRaisesRegex(runner.ContractError, "managed output grants"):
            runner.execute_l3build_latex2e(case, args, Path(temporary), result, {})

    def test_l3build_review_only_accepts_its_reviewed_testfiles_directory(self):
        suite = runner.LATEX2E_SUITES["l3build-latex2e-base"]
        for source in ("base/testfiles-1run/github-0569.lvt",
                       "base/testfiles/sub/github-0043.lvt",
                       "required/amsmath/testfiles/github-0216.lvt"):
            with self.subTest(source=source):
                self.assertIsNone(suite.review(Path(source)))
        cases = [
            ("l3build-latex2e-1run", "base/testfiles-1run/github-1238.lvt", "github-1238.lvt"),
            ("l3build-latex2e-base", "base/testfiles/github-0415.lvt", "github-0415.lvt"),
            ("l3build-latex2e-amsmath", "required/amsmath/testfiles/github-amsmath-0049.lvt", "github-amsmath-0049.lvt"),
            ("l3build-latex2e-lthooks", "base/testfiles-lthooks/github-0675.lvt", "github-0675.lvt"),
            ("l3build-latex2e-lthooks2", "base/testfiles-lthooks2/lthooks2-004.lvt", "lthooks2-004.lvt"),
            ("l3build-latex2e-ltcmd", "base/testfiles-ltcmd/ltcmd002.lvt", "ltcmd002.lvt"),
            ("l3build-latex2e-ltcmd-xparse", "base/testfiles-ltcmd/ltcmd006.lvt", "ltcmd006.lvt"),
            ("l3build-latex2e-ltcmd-xparse", "base/testfiles-ltcmd/ltcmd007.lvt", "ltcmd007.lvt"),
            ("l3build-latex2e-lttemplates", "base/testfiles-lttemplates/lttemplates005.lvt", "lttemplates005.lvt"),
            ("l3build-latex2e-base-xparse", "base/testfiles/github-1022.lvt", "github-1022.lvt"),
            ("l3build-latex2e-tools", "required/tools/testfiles/github-0822.lvt", "github-0822.lvt"),
            ("l3build-latex2e-tools-search", "required/tools/testfiles-search/xr-properties-6.lvt", "xr-properties-6.lvt"),
            ("l3build-latex2e-tools-search", "required/tools/testfiles-search/tlb2563.lvt", "tlb2563.lvt"),
            ("l3build-latex2e-tools-legacy", "required/tools/testfiles-legacy/github-0212.lvt", "github-0212.lvt"),
            ("l3build-latex2e-cyrillic", "required/cyrillic/testfiles/tlb2888.lvt", "tlb2888.lvt"),
            ("l3build-latex2e-graphics", "required/graphics/testfiles/mathcolor-01.lvt", "mathcolor-01.lvt"),
            ("l3build-latex2e-graphics", "required/graphics/testfiles/github-0178.lvt", "github-0178.lvt"),
            ("l3build-latex3-xparse", "l3packages/xparse/testfiles/xparse000.lvt", "xparse000.lvt"),
            ("l3build-latex3-xtemplate", "l3packages/xtemplate/testfiles/xtemplate006.lvt", "xtemplate006.lvt"),
            ("l3build-latex3-xfp", "l3packages/xfp/testfiles/xfp000.lvt", "xfp000.lvt"),
            ("l3build-latex3-l3keys2e", "l3packages/l3keys2e/testfiles/m3keys2e000.lvt", "m3keys2e000.lvt"),
            ("l3build-latex3-xcoffins", "l3experimental/xcoffins/testfiles/xcoffins000.lvt", "xcoffins000.lvt"),
            ("l3build-latex3-backend", "l3kernel/testfiles-backend/d3dvips.lvt", "d3dvips.lvt"),
            ("l3build-latex2e-doc", "base/testfiles-doc/github-0750.lvt", "github-0750.lvt"),
            ("l3build-latex2e-legacy", "base/testfiles-legacy/github-0069.lvt", "github-0069.lvt"),
            ("l3build-latex2e-search", "base/testfiles-search/github-0277b.lvt", "github-0277b.lvt"),
            ("l3build-latex2e-firstaid", "required/firstaid/testfiles/firstaid-000.lvt", "firstaid-000.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles/documentmetadata-support-002-language.lvt", "documentmetadata-support-002-language.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles/gh-tagging998.lvt", "gh-tagging998.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles/tlb-context-002.lvt", "tlb-context-002.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles/gh-tagging994.lvt", "gh-tagging994.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles/tagging-gh34.lvt", "tagging-gh34.lvt"),
            ("l3build-latex2e-latex-lab-footnote", "required/latex-lab/testfiles-footnote/check-declarations.lvt", "check-declarations.lvt"),
            ("l3build-latex2e-latex-lab-footnote", "required/latex-lab/testfiles-footnote/footnote-float-above.lvt", "footnote-float-above.lvt"),
            ("l3build-latex2e-latex-lab-footnote", "required/latex-lab/testfiles-footnote/footmisc-000.lvt", "footmisc-000.lvt"),
            ("l3build-latex2e-latex-lab-footnote-xparse", "required/latex-lab/testfiles-footnote/footmisc-012-side.lvt", "footmisc-012-side.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/mathcapture-003.lvt", "mathcapture-003.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/mathcapture-015.lvt", "mathcapture-015.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/mathcapture-016.lvt", "mathcapture-016.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/mtag-005-intertext.lvt", "mtag-005-intertext.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-gh2015.lvt", "blocks-gh2015.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-quote-03.lvt", "blocks-quote-03.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-verse-01.lvt", "blocks-verse-01.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/tagging-0996.lvt", "tagging-0996.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/tagging-1276.lvt", "tagging-1276.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/tagging-1279.lvt", "tagging-1279.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/tagging-1328.lvt", "tagging-1328.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-alltt.lvt", "blocks-alltt.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-item-02.lvt", "blocks-item-02.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-item-03.lvt", "blocks-item-03.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/blocks-verbatim-02.lvt", "blocks-verbatim-02.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/problem-blocks-tabbing.lvt", "problem-blocks-tabbing.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-block/tagging-0730.lvt", "tagging-0730.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/tagging-1521.lvt", "tagging-1521.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-gh725-opt-arg.lvt", "test-gh725-opt-arg.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-gh830-comma.lvt", "test-gh830-comma.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-prefix.lvt", "test-prefix.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-report-gh1984.lvt", "test-report-gh1984.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-runin.lvt", "test-runin.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-sec-running.lvt", "test-sec-running.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-sec/test-startsection-def.lvt", "test-startsection-def.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-001.lvt", "table-001.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-002.lvt", "table-002.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-003.lvt", "table-003.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-004-tabularx.lvt", "table-004-tabularx.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-005.lvt", "table-005.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-006-longtable.lvt", "table-006-longtable.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-007-longtable.lvt", "table-007-longtable.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-008-disable.lvt", "table-008-disable.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-008-multi.lvt", "table-008-multi.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-009.lvt", "table-009.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-012-caption.lvt", "table-012-caption.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-016-math.lvt", "table-016-math.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-table-pdftex/table-026-multirow.lvt", "table-026-multirow.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-float/float-001.lvt", "float-001.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-float/float-002.lvt", "float-002.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-float/float-003.lvt", "float-003.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-float/float-007-gh55.lvt", "float-007-gh55.lvt"),
            ("l3build-latex2e-latex-lab-float-xparse", "required/latex-lab/testfiles-float/float-005-double.lvt", "float-005-double.lvt"),
            ("l3build-latex2e-latex-lab-bib", "required/latex-lab/testfiles-bib/bib-001.lvt", "bib-001.lvt"),
            ("l3build-latex2e-latex-lab-bib", "required/latex-lab/testfiles-bib/bib-003.lvt", "bib-003.lvt"),
            ("l3build-latex2e-latex-lab-minipage", "required/latex-lab/testfiles-minipage/minipage-005-footnote.lvt", "minipage-005-footnote.lvt"),
            ("l3build-latex2e-latex-lab-minipage", "required/latex-lab/testfiles-minipage/text-phantom.lvt", "text-phantom.lvt"),
            ("l3build-latex2e-latex-lab-toc", "required/latex-lab/testfiles-toc/toc-math-leaders.lvt", "toc-math-leaders.lvt"),
            ("l3build-latex2e-latex-lab-OR", "required/latex-lab/testfiles-OR/footmisc-005.lvt", "footmisc-005.lvt"),
            ("l3build-latex2e-latex-lab-firstaid", "required/latex-lab/testfiles-firstaid/test-amsthm-835.lvt", "test-amsthm-835.lvt"),
            ("l3build-testfiles", "testfiles/02-OMIT.lvt", "02-OMIT.lvt"),
            ("l3build-example-simple-flat", "examples/Simple-Flat/testfiles/simple-flat-001.lvt", "simple-flat-001.lvt"),
            ("l3build-example-simple-tree", "examples/Simple-Tree/testfiles/simple-tree-001.lvt", "simple-tree-001.lvt"),
            ("l3build-example-bundle-flat-module-one", "examples/Bundle-Flat/Module-One/testfiles/module-one-001.lvt", "module-one-001.lvt"),
            ("l3build-example-bundle-flat-module-two", "examples/Bundle-Flat/Module-Two/testfiles/module-two-001.lvt", "module-two-001.lvt"),
            ("l3build-example-bundle-tree-module-one", "examples/Bundle-Tree/Module-One/testfiles/module-one-001.lvt", "module-one-001.lvt"),
            ("l3build-example-bundle-tree-module-two", "examples/Bundle-Tree/Module-Two/testfiles/module-two-001.lvt", "module-two-001.lvt"),
        ]
        for profile, source, name in cases:
            with self.subTest(profile=profile, source=source):
                self.assertEqual(runner.LATEX2E_SUITES[profile].review(Path(source)), runner.LATEX2E_SUITES[profile].cases[name])
        for profile, source in [
            ("l3build-latex2e-ltcmd", "base/testfiles/lttemplates001.lvt"),
            ("l3build-latex2e-ltcmd", "base/testfiles-ltcmd/ltcmd006.lvt"),
            ("l3build-latex2e-ltcmd-xparse", "base/testfiles-ltcmd/ltcmd002.lvt"),
            ("l3build-latex2e-base", "base/testfiles/github-1022.lvt"),
            ("l3build-latex2e-base-xparse", "base/testfiles/github-0415.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-float/float-005-double.lvt"),
            ("l3build-latex2e-latex-lab-float-xparse", "required/latex-lab/testfiles-float/float-001.lvt"),
            ("l3build-latex2e-latex-lab-footnote", "required/latex-lab/testfiles-footnote/footmisc-012-side.lvt"),
            ("l3build-latex2e-latex-lab-footnote-xparse", "required/latex-lab/testfiles-footnote/footmisc-000.lvt"),
            ("l3build-latex2e-lthooks", "base/testfiles-ltcmd/ltcmd002.lvt"),
            ("l3build-latex2e-lthooks", "base/testfiles-lthooks2/lthooks2-004.lvt"),
            ("l3build-latex2e-lthooks2", "base/testfiles-lthooks/lthooks-001.lvt"),
            ("l3build-latex2e-lttemplates", "base/testfiles-lthooks/github-0675.lvt"),
            ("l3build-latex2e-amsmath", "base/testfiles-ltcmd/ltcmd002.lvt"),
            ("l3build-latex2e-tools", "base/testfiles/github-0042.lvt"),
            ("l3build-latex2e-tools-search", "required/tools/testfiles/github-0042.lvt"),
            ("l3build-latex2e-tools-legacy", "required/tools/testfiles-search/xr-properties-6.lvt"),
            ("l3build-latex2e-cyrillic", "base/testfiles/github-0042.lvt"),
            ("l3build-latex2e-graphics", "required/tools/testfiles/github-0042.lvt"),
            ("l3build-latex3-xparse", "l3packages/xtemplate/testfiles/xtemplate000.lvt"),
            ("l3build-latex3-backend", "l3kernel/testfiles/d3dvips.lvt"),
            ("l3build-latex3-format", "l3kernel/testfiles-backend/d3dvips.lvt"),
            ("l3build-latex2e-doc", "base/testfiles/github-0042.lvt"),
            ("l3build-latex2e-legacy", "base/testfiles-doc/github-0750.lvt"),
            ("l3build-latex2e-search", "base/testfiles-lthooks/github-0675.lvt"),
            ("l3build-latex2e-firstaid", "base/testfiles/github-0042.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles-block/blocks-gh2015.lvt"),
            ("l3build-latex2e-latex-lab", "required/latex-lab/testfiles-block/blocks-alltt.lvt"),
            ("l3build-latex2e-latex-lab-footnote", "required/latex-lab/testfiles/documentmetadata-support-002-language.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/BROKEN/mathcapture-007.lvt"),
            ("l3build-latex2e-latex-lab-math", "required/latex-lab/testfiles-math/mathcapture-001.lvt"),
            ("l3build-latex2e-latex-lab-block", "required/latex-lab/testfiles-footnote/check-declarations.lvt"),
            ("l3build-latex2e-latex-lab-sec", "required/latex-lab/testfiles-table-pdftex/table-001.lvt"),
            ("l3build-latex2e-latex-lab-table-pdftex", "required/latex-lab/testfiles-sec/tagging-1521.lvt"),
            ("l3build-latex2e-latex-lab-float", "required/latex-lab/testfiles-bib/bib-001.lvt"),
            ("l3build-latex2e-latex-lab-bib", "required/latex-lab/testfiles-float/float-001.lvt"),
            ("l3build-latex2e-latex-lab-minipage", "required/latex-lab/testfiles-toc/toc-math-leaders.lvt"),
            ("l3build-latex2e-latex-lab-toc", "required/latex-lab/testfiles-minipage/minipage-005-footnote.lvt"),
            ("l3build-latex2e-latex-lab-OR", "required/latex-lab/testfiles-firstaid/test-amsthm-835.lvt"),
            ("l3build-latex2e-latex-lab-firstaid", "required/latex-lab/testfiles-OR/footmisc-005.lvt"),
            ("l3build-testfiles", "testfiles-plain/plain-pdftex.lvt"),
            ("l3build-example-simple-flat", "examples/Simple-Tree/testfiles/simple-tree-001.lvt"),
        ]:
            with self.subTest(profile=profile, source=source):
                self.assertIsNone(runner.LATEX2E_SUITES[profile].review(Path(source)))

    def test_alternate_base_l3build_configurations_are_exact(self):
        support_patterns = runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS
        self.assertNotIn("*.cfg", support_patterns)
        self.assertIn("regression-test.tex", support_patterns)
        self.assertIn("test2e.tex", support_patterns)
        expected = {
            "l3build-latex2e-base": (None, "base/build.lua + build-config.lua", 2, "testfiles", (("support", support_patterns), ("base/testfiles/helpers", ("*",)))),
            "l3build-latex2e-1run": ("config-1run.lua", "base/build.lua + build-config.lua + base/config-1run.lua", 1, "testfiles-1run", None),
            "l3build-latex2e-lthooks": ("config-lthooks.lua", "base/build.lua + build-config.lua + base/config-lthooks.lua", 1, "testfiles-lthooks", (("support", support_patterns), ("base/testfiles-lthooks/helpers", ("**/*",)))),
            "l3build-latex2e-lthooks2": ("config-lthooks2.lua", "base/build.lua + build-config.lua + base/config-lthooks2.lua", 2, "testfiles-lthooks2", (("support", support_patterns), ("base/testfiles-lthooks2/helpers", ("**/*",)))),
            "l3build-latex2e-ltcmd": ("config-ltcmd.lua", "base/build.lua + build-config.lua + base/config-ltcmd.lua", 1, "testfiles-ltcmd", (("support", ("*",)),)),
            "l3build-latex2e-lttemplates": ("config-lttemplates.lua", "base/build.lua + build-config.lua + base/config-lttemplates.lua", 1, "testfiles-lttemplates", (("support", ("*",)),)),
            "l3build-latex2e-doc": ("config-doc.lua", "base/build.lua + build-config.lua + base/config-doc.lua", 2, "testfiles-doc", (("support", support_patterns), ("base/testfiles/helpers", ("*",)))),
            "l3build-latex2e-legacy": ("config-legacy.lua", "base/build.lua + build-config.lua + base/config-legacy.lua", 2, "testfiles-legacy", (("support", support_patterns), ("base/testfiles/helpers", ("*",)))),
            "l3build-latex2e-search": ("config-search.lua", "base/build.lua + build-config.lua + base/config-search.lua", 2, "testfiles-search", (("support", support_patterns),)),
            "l3build-latex2e-base-TU": ("config-TU.lua", "base/build.lua + build-config.lua + base/config-TU.lua", 2, "testfiles-TU", (("support", support_patterns), ("base/testfiles/helpers", ("*",)))),
            "l3build-latex2e-base-xparse": (None, "base/build.lua + build-config.lua", 2, "testfiles", (("support", support_patterns), ("base/testfiles/helpers", ("*",)), runner.LATEX2E_XPARSE_TREE, runner.LATEX2E_GRAPHICS_DEF_TREE)),
            "l3build-latex2e-ltcmd-xparse": ("config-ltcmd.lua", "base/build.lua + build-config.lua + base/config-ltcmd.lua", 1, "testfiles-ltcmd", (("support", ("*",)), runner.LATEX2E_XPARSE_TREE)),
        }
        for profile, (config, configuration, checkruns, testfiles, support) in expected.items():
            suite = runner.LATEX2E_SUITES[profile]
            with self.subTest(profile=profile):
                self.assertEqual((suite.module, suite.upstream, suite.config, suite.configuration, suite.checkruns, suite.testfiles, suite.support_trees),
                                 ("base", "latex2e", config, configuration, checkruns, testfiles, support))

    def test_package_backed_l3build_profiles_are_exact(self):
        sets = {
            "l3build-latex2e-tools": (
                "required/tools", "latex2e", "testfiles", None, 3,
                "required/tools/build.lua + build-config.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                 ("required/tools/testfiles/support", ("**/*",))),
            ),
            "l3build-latex2e-tools-search": (
                "required/tools", "latex2e", "testfiles-search", "config-search.lua", 3,
                "required/tools/build.lua + build-config.lua + required/tools/config-search.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-tools-legacy": (
                "required/tools", "latex2e", "testfiles-legacy", "config-legacy.lua", 3,
                "required/tools/build.lua + build-config.lua + required/tools/config-legacy.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-cyrillic": (
                "required/cyrillic", "latex2e", "testfiles", None, 2,
                "required/cyrillic/build.lua + build-config.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-graphics": (
                "required/graphics", "latex2e", "testfiles", None, 2,
                "required/graphics/build.lua + build-config.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                 ("required/graphics/testfiles/support", ("**/*",))),
            ),
            "l3build-latex3-xparse": ("l3packages/xparse", "latex3", "testfiles", None, 1, "l3packages/xparse/build.lua + build-config.lua (DVI source-format replay)", None),
            "l3build-latex3-xtemplate": ("l3packages/xtemplate", "latex3", "testfiles", None, 1, "l3packages/xtemplate/build.lua + build-config.lua (DVI source-format replay)", None),
            "l3build-latex3-xfp": ("l3packages/xfp", "latex3", "testfiles", None, 1, "l3packages/xfp/build.lua + build-config.lua (DVI source-format replay)", None),
            "l3build-latex3-l3keys2e": ("l3packages/l3keys2e", "latex3", "testfiles", None, 1, "l3packages/l3keys2e/build.lua + build-config.lua (DVI source-format replay)", None),
            "l3build-latex3-xcoffins": ("l3experimental/xcoffins", "latex3", "testfiles", None, 1, "l3experimental/xcoffins/build.lua + build-config.lua (DVI source-format replay)", None),
            "l3build-latex3-backend": (
                "l3kernel", "latex3", "testfiles-backend", "config-backend.lua", 1,
                "l3kernel/build.lua + build-config.lua + l3kernel/config-backend.lua (DVI source-format replay)",
                (("l3kernel/testfiles-backend/support", ("**/*",)),),
            ),
            "l3build-latex2e-doc": (
                "base", "latex2e", "testfiles-doc", "config-doc.lua", 2,
                "base/build.lua + build-config.lua + base/config-doc.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                 ("base/testfiles/helpers", ("*",))),
            ),
            "l3build-latex2e-legacy": (
                "base", "latex2e", "testfiles-legacy", "config-legacy.lua", 2,
                "base/build.lua + build-config.lua + base/config-legacy.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),
                 ("base/testfiles/helpers", ("*",))),
            ),
            "l3build-latex2e-search": (
                "base", "latex2e", "testfiles-search", "config-search.lua", 2,
                "base/build.lua + build-config.lua + base/config-search.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-amsmath-TU": (
                "required/amsmath", "latex2e", "testfiles-TU", "config-TU.lua", 2,
                "required/amsmath/build.lua + build-config.lua + required/amsmath/config-TU.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-firstaid": (
                "required/firstaid", "latex2e", "testfiles", None, 2,
                "required/firstaid/build.lua + build-config.lua",
                (("support", runner.LATEX2E_ALTERNATE_SUPPORT_PATTERNS),),
            ),
            "l3build-latex2e-latex-lab": (
                "required/latex-lab", "latex2e", "testfiles", None, 4,
                "required/latex-lab/build.lua + build-config.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-footnote": (
                "required/latex-lab", "latex2e", "testfiles-footnote", "config-footnote.lua", 2,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-footnote.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-footnote-xparse": (
                "required/latex-lab", "latex2e", "testfiles-footnote", "config-footnote.lua", 2,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-footnote.lua",
                (*runner.LATEXLAB_SUPPORT_TREES,
                 runner.LATEX2E_XPARSE_TREE, runner.LATEX2E_GRAPHICS_DEF_TREE),
            ),
            "l3build-latex2e-latex-lab-float-xparse": (
                "required/latex-lab", "latex2e", "testfiles-float", "config-float.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-float.lua",
                (*runner.LATEXLAB_SUPPORT_TREES,
                 runner.LATEX2E_XPARSE_TREE, runner.LATEX2E_GRAPHICS_DEF_TREE),
            ),
            "l3build-latex2e-latex-lab-math": (
                "required/latex-lab", "latex2e", "testfiles-math", "config-math.lua", 2,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-math.lua",
                (*runner.LATEXLAB_SUPPORT_TREES,
                 ("required/latex-lab/testfiles-math/support", ("*",))),
            ),
            "l3build-latex2e-latex-lab-block": (
                "required/latex-lab", "latex2e", "testfiles-block", "config-block.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-block.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-sec": (
                "required/latex-lab", "latex2e", "testfiles-sec", "config-sec.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-sec.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-table-pdftex": (
                "required/latex-lab", "latex2e", "testfiles-table-pdftex", "config-table-pdftex.lua", 2,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-table-pdftex.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-float": (
                "required/latex-lab", "latex2e", "testfiles-float", "config-float.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-float.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-bib": (
                "required/latex-lab", "latex2e", "testfiles-bib", "config-bib.lua", 4,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-bib.lua",
                (*runner.LATEXLAB_SUPPORT_TREES,
                 ("required/latex-lab/testfiles-bib/support", ("*",))),
            ),
            "l3build-latex2e-latex-lab-minipage": (
                "required/latex-lab", "latex2e", "testfiles-minipage", "config-minipage.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-minipage.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-toc": (
                "required/latex-lab", "latex2e", "testfiles-toc", "config-toc.lua", 3,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-toc.lua",
                (*runner.LATEXLAB_SUPPORT_TREES,
                 ("required/latex-lab/testfiles-toc/support", ("*",))),
            ),
            "l3build-latex2e-latex-lab-OR": (
                "required/latex-lab", "latex2e", "testfiles-OR", "config-OR.lua", 2,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-OR.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-latex2e-latex-lab-firstaid": (
                "required/latex-lab", "latex2e", "testfiles-firstaid", "config-firstaid.lua", 4,
                "required/latex-lab/build.lua + build-config.lua + required/latex-lab/config-firstaid.lua",
                runner.LATEXLAB_SUPPORT_TREES,
            ),
            "l3build-testfiles": ("", "l3build", "testfiles", None, 1, "build.lua",
                                  (("testfiles/support", ("regression-test.cfg",)),)),
            "l3build-example-simple-flat": ("examples/Simple-Flat", "l3build", "testfiles", None, 1,
                                            "examples/Simple-Flat/build.lua", ()),
            "l3build-example-simple-tree": ("examples/Simple-Tree", "l3build", "testfiles", None, 1,
                                            "examples/Simple-Tree/build.lua", ()),
            "l3build-example-bundle-flat-module-one": (
                "examples/Bundle-Flat/Module-One", "l3build", "testfiles", None, 1,
                "examples/Bundle-Flat/Module-One/build.lua", ()),
            "l3build-example-bundle-flat-module-two": (
                "examples/Bundle-Flat/Module-Two", "l3build", "testfiles", None, 1,
                "examples/Bundle-Flat/Module-Two/build.lua", ()),
            "l3build-example-bundle-tree-module-one": (
                "examples/Bundle-Tree/Module-One", "l3build", "testfiles", None, 1,
                "examples/Bundle-Tree/Module-One/build.lua", ()),
            "l3build-example-bundle-tree-module-two": (
                "examples/Bundle-Tree/Module-Two", "l3build", "testfiles", None, 1,
                "examples/Bundle-Tree/Module-Two/build.lua", ()),
        }
        for profile, expected in sets.items():
            suite = runner.LATEX2E_SUITES[profile]
            with self.subTest(profile=profile):
                self.assertEqual((suite.module, suite.upstream, suite.testfiles, suite.config,
                                  suite.checkruns, suite.configuration, suite.support_trees), expected)
        tools = runner.LATEX2E_SUITES["l3build-latex2e-tools"].package
        self.assertEqual((tools.drivers, tools.source_patterns), (("tools.ins",), ("*.dtx", "*.ins", "*.tex", "*-????-??-??.sty")))
        self.assertTrue({"array.sty", "showkeys.sty", "thm.sty", "verbtest.tex"} <= set(tools.generated_files))
        graphics = runner.LATEX2E_SUITES["l3build-latex2e-graphics"].package
        self.assertIs(graphics, runner.GRAPHICS_PACKAGE)
        self.assertEqual(graphics.drivers, ("graphics.ins", "graphics-drivers.ins"))
        self.assertTrue({"graphics.sty", "color.sty", "mathcolor.ltx", "dvipsnam.def"} <= set(graphics.generated_files))
        xparse = runner.LATEX2E_SUITES["l3build-latex3-xparse"].package
        self.assertIn("xparse-generic.tex", xparse.generated_files)
        self.assertIsNone(runner.LATEX2E_SUITES["l3build-latex3-backend"].package)
        self.assertIs(runner.LATEX2E_SUITES["l3build-latex2e-doc"].package, runner.TOOLS_PACKAGE)
        self.assertIs(runner.LATEX2E_SUITES["l3build-latex2e-tools"].package, runner.TOOLS_PACKAGE)
        search = runner.LATEX2E_SUITES["l3build-latex2e-tools-search"].package
        self.assertIs(search, runner.TOOLS_SEARCH_PACKAGE)
        self.assertEqual(search.module, "required/tools")
        self.assertEqual(search.drivers, (*runner.TOOLS_PACKAGE.drivers, *runner.AMSMATH_PACKAGE.drivers,
                                          *runner.GRAPHICS_PACKAGE.drivers))
        self.assertTrue({("required/amsmath", runner.AMSMATH_PACKAGE.source_patterns),
                         ("required/graphics", runner.GRAPHICS_PACKAGE.source_patterns)} <= set(search.extra_sources))
        self.assertTrue({"array.sty", "amsmath.sty", "graphics.sty"} <= set(search.generated_files))
        tools_legacy = runner.LATEX2E_SUITES["l3build-latex2e-tools-legacy"].package
        self.assertIs(tools_legacy, runner.TOOLS_LEGACY_PACKAGE)
        self.assertEqual(tools_legacy.module, "required/tools")
        self.assertEqual(tools_legacy.drivers, ("tools.ins", "cyrlatex.ins"))
        self.assertEqual(tools_legacy.extra_sources, (("required/cyrillic", runner.CYRILLIC_PACKAGE.source_patterns),))
        self.assertIs(runner.LATEX2E_SUITES["l3build-latex2e-cyrillic"].package, runner.CYRILLIC_PACKAGE)
        legacy = runner.LATEX2E_SUITES["l3build-latex2e-legacy"].package
        self.assertEqual((legacy.module, legacy.drivers, legacy.generated_patterns),
                         ("required/cyrillic", ("cyrlatex.ins",), ("*.def", "*.fd", "*.sty", "*.tex")))
        firstaid = runner.LATEX2E_SUITES["l3build-latex2e-firstaid"].package
        self.assertEqual((firstaid.module, firstaid.extra_sources),
                         ("required/amsmath", (("required/tools", runner.TOOLS_PACKAGE.source_patterns),)))
        self.assertEqual(firstaid.drivers, (*runner.AMSMATH_PACKAGE.drivers, *runner.TOOLS_PACKAGE.drivers))
        self.assertIs(runner.LATEX2E_SUITES["l3build-latex2e-amsmath-TU"].package, runner.AMSMATH_PACKAGE)
        latexlab = runner.LATEX2E_SUITES["l3build-latex2e-latex-lab"].package
        self.assertIs(latexlab, runner.LATEXLAB_DEPENDENCY_PACKAGE)
        self.assertEqual((latexlab.module, latexlab.source_patterns, latexlab.generated_patterns),
                         ("required/latex-lab",
                          ("*.dtx", "*.ins", "*-????-??-??.sty", "glyphtounicode-cmex.tex"),
                          ("*.sty", "*.ltx", "*.def")))
        self.assertEqual(latexlab.drivers, (
            "latex-lab.ins", *runner.AMSMATH_PACKAGE.drivers,
            *runner.TOOLS_PACKAGE.drivers, *runner.GRAPHICS_PACKAGE.drivers))
        self.assertEqual(latexlab.extra_sources, (
            ("required/amsmath", runner.AMSMATH_PACKAGE.source_patterns),
            ("required/tools", runner.TOOLS_PACKAGE.source_patterns),
            ("required/graphics", runner.GRAPHICS_PACKAGE.source_patterns),
        ))
        self.assertTrue({"amsmath.sty", "array.sty", "graphics.sty"} <= set(latexlab.generated_files))
        for profile in ("l3build-latex2e-latex-lab-footnote",
                        "l3build-latex2e-latex-lab-footnote-xparse",
                        "l3build-latex2e-latex-lab-math",
                        "l3build-latex2e-latex-lab-block",
                        "l3build-latex2e-latex-lab-sec",
                        "l3build-latex2e-latex-lab-table-pdftex",
                        "l3build-latex2e-latex-lab-float",
                        "l3build-latex2e-latex-lab-float-xparse",
                        "l3build-latex2e-latex-lab-bib",
                        "l3build-latex2e-latex-lab-minipage",
                        "l3build-latex2e-latex-lab-toc",
                        "l3build-latex2e-latex-lab-OR",
                        "l3build-latex2e-latex-lab-firstaid"):
            self.assertIs(runner.LATEX2E_SUITES[profile].package, latexlab)
        root = runner.LATEX2E_SUITES["l3build-testfiles"].package
        self.assertEqual((root.module, root.drivers, root.generated_files),
                         ("", ("l3build.ins",), ("regression-test.tex",)))
        simple = runner.LATEX2E_SUITES["l3build-example-simple-flat"].package
        self.assertEqual((simple.module, simple.drivers, simple.generated_files, simple.extra_sources),
                         ("examples/Simple-Flat", ("l3build.ins", "simple-flat.ins"),
                          ("regression-test.tex", "simple-flat.sty"),
                          (("", ("l3build.ins", "l3build.dtx")),)))
        tree = runner.LATEX2E_SUITES["l3build-example-simple-tree"].package
        self.assertEqual((tree.module, tree.drivers, tree.generated_files),
                         ("examples/Simple-Tree/code", ("l3build.ins", "simple-tree.ins"),
                          ("regression-test.tex", "simple-tree.sty")))

    def test_reviewed_l3build_cases_match_catalog_modes_and_new_batch(self):
        catalog = json.loads((runner.ROOT / "conformance/upstream.json").read_text(encoding="utf-8"))
        adapted = {case["sourcePath"]: case for case in catalog["cases"] if isinstance(case.get("adapter"), dict)}
        reviewed = 0
        for profile, suite in runner.LATEX2E_SUITES.items():
            prefix = f"{suite.module}/" if suite.module else ""
            for filename, review in suite.cases.items():
                source = f"{prefix}{suite.testfiles}/{filename}"
                with self.subTest(profile=profile, source=source):
                    adapter = adapted[source]["adapter"]
                    self.assertEqual(adapter["profile"], profile)
                    self.assertEqual(adapter["l3build"]["configuration"], suite.configuration)
                    self.assertEqual(adapter["l3build"]["checkruns"], suite.checkruns)
                    self.assertEqual(adapter.get("managed_outputs", []), list(review.managed_outputs))
                    self.assertEqual(adapter["l3build"].get("typeset", False), review.typeset)
                    self.assertEqual(adapter["l3build"].get("diagnostics", False), review.diagnostics)
                    self.assertEqual(adapter["l3build"].get("compare_final_pass", False), review.compare_final_pass)
                    self.assertEqual(adapter["l3build"].get("pdf_output", False), review.pdf_output)
                    trees = adapter["l3build"]["runtime_trees"]
                    pdf_config_root = "target/conformance/upstream/latex2e/texmf/tex/generic/tex-ini-files"
                    pdf_config_trees = [tree for tree in trees
                                        if tree.get("stage") == "pdftex-config"
                                        and tree.get("path") == pdf_config_root]
                    self.assertEqual(bool(pdf_config_trees), review.pdf_output)
                    if review.pdf_output:
                        self.assertEqual(len(pdf_config_trees), 1)
                        self.assertEqual(pdf_config_trees[0].get("patterns"), ["pdftexconfig.tex"])
                        self.assertEqual(pdf_config_trees[0].get("files"), 1)
                    reviewed += 1
        self.assertGreaterEqual(reviewed, 822)
        new_latexlab_cases = {
            "required/latex-lab/testfiles/tagging-gh34.lvt": (False, ["tagging-gh34.aux"]),
            "required/latex-lab/testfiles-footnote/footnote-float-above.lvt": (False, ["footnote-float-above.aux"]),
            "required/latex-lab/testfiles-math/mtag-005-intertext.lvt": (False, ["mtag-005-intertext.aux"]),
            "required/latex-lab/testfiles-block/blocks-alltt.lvt": (False, ["blocks-alltt.aux"]),
            "required/latex-lab/testfiles-block/blocks-item-02.lvt": (True, ["blocks-item-02.aux"]),
            "required/latex-lab/testfiles-block/blocks-item-03.lvt": (True, ["blocks-item-03.aux"]),
            "required/latex-lab/testfiles-block/blocks-verbatim-02.lvt": (False, ["blocks-verbatim-02.aux"]),
            "required/latex-lab/testfiles-block/problem-blocks-tabbing.lvt": (False, ["problem-blocks-tabbing.aux"]),
            "required/latex-lab/testfiles-block/tagging-0730.lvt": (False, ["tagging-0730.aux"]),
            "required/latex-lab/testfiles-sec/tagging-1521.lvt": (True, ["tagging-1521.aux"]),
            "required/latex-lab/testfiles-sec/test-gh725-opt-arg.lvt": (False, ["test-gh725-opt-arg.aux"]),
            "required/latex-lab/testfiles-sec/test-gh830-comma.lvt": (False, ["test-gh830-comma.aux"]),
            "required/latex-lab/testfiles-sec/test-prefix.lvt": (True, ["test-prefix.aux"]),
            "required/latex-lab/testfiles-sec/test-report-gh1984.lvt": (False, ["test-report-gh1984.aux"]),
            "required/latex-lab/testfiles-sec/test-runin.lvt": (False, ["test-runin.aux"]),
            "required/latex-lab/testfiles-sec/test-sec-running.lvt": (False, ["test-sec-running.aux"]),
            "required/latex-lab/testfiles-sec/test-startsection-def.lvt": (False, ["test-startsection-def.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-001.lvt": (False, ["table-001.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-002.lvt": (False, ["table-002.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-003.lvt": (False, ["table-003.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-004-tabularx.lvt": (False, ["table-004-tabularx.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-005.lvt": (False, ["table-005.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-006-longtable.lvt": (False, ["table-006-longtable.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-007-longtable.lvt": (False, ["table-007-longtable.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-008-disable.lvt": (False, ["table-008-disable.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-008-multi.lvt": (False, ["table-008-multi.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-009.lvt": (False, ["table-009.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-012-caption.lvt": (False, ["table-012-caption.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-016-math.lvt": (False, ["table-016-math.aux"]),
            "required/latex-lab/testfiles-table-pdftex/table-026-multirow.lvt": (False, ["table-026-multirow.aux"]),
            "required/latex-lab/testfiles-float/float-001.lvt": (False, ["float-001.aux"]),
            "required/latex-lab/testfiles-float/float-002.lvt": (False, ["float-002.aux"]),
            "required/latex-lab/testfiles-float/float-003.lvt": (False, ["float-003.aux"]),
            "required/latex-lab/testfiles-float/float-007-gh55.lvt": (False, ["float-007-gh55.aux", "float-007-gh55.lof"]),
            "required/latex-lab/testfiles-bib/bib-001.lvt": (False, ["bib-001.aux"]),
            "required/latex-lab/testfiles-bib/bib-003.lvt": (False, ["bib-003.aux"]),
            "required/latex-lab/testfiles-minipage/minipage-005-footnote.lvt": (False, ["minipage-005-footnote.aux"]),
            "required/latex-lab/testfiles-toc/toc-math-leaders.lvt": (False, ["toc-math-leaders.aux", "toc-math-leaders.toc"]),
        }
        new_l3format_cases = {
            "l3kernel/testfiles/m3basics002.lvt": (False, True, []),
            "l3kernel/testfiles/m3cctab003.lvt": (False, True, []),
            "l3kernel/testfiles/m3clist002.lvt": (False, True, []),
            "l3kernel/testfiles/m3expan001.lvt": (False, True, []),
            "l3kernel/testfiles/m3expan002.lvt": (False, True, []),
            "l3kernel/testfiles/m3expan004.lvt": (False, True, []),
            "l3kernel/testfiles/m3flag001.lvt": (False, True, []),
            "l3kernel/testfiles/m3flag002.lvt": (False, True, []),
            "l3kernel/testfiles/m3fp-assign001.lvt": (False, True, []),
            "l3kernel/testfiles/m3fp-convert003.lvt": (False, True, []),
            "l3kernel/testfiles/m3fp-traps001.lvt": (False, True, []),
            "l3kernel/testfiles/m3fp001.lvt": (False, True, []),
            "l3kernel/testfiles/m3fparray001.lvt": (False, True, []),
            "l3kernel/testfiles/m3intarray001.lvt": (False, True, []),
            "l3kernel/testfiles/m3ior001.lvt": (False, True, []),
            "l3kernel/testfiles/m3ior002.lvt": (False, True, []),
            "l3kernel/testfiles/m3keys001.lvt": (False, True, []),
            "l3kernel/testfiles/m3keys003.lvt": (False, True, []),
            "l3kernel/testfiles/m3keys007.lvt": (False, True, []),
            "l3kernel/testfiles/m3msg003.lvt": (False, True, []),
            "l3kernel/testfiles/m3prg002.lvt": (False, True, []),
            "l3kernel/testfiles/m3prop007.lvt": (False, True, []),
            "l3kernel/testfiles/m3prop008.lvt": (False, True, []),
            "l3kernel/testfiles/m3quark001.lvt": (False, True, []),
            "l3kernel/testfiles/m3quark002.lvt": (False, True, []),
            "l3kernel/testfiles/m3regex006.lvt": (False, True, []),
            "l3kernel/testfiles/m3regex007.lvt": (False, True, []),
            "l3kernel/testfiles/m3regex009.lvt": (False, True, []),
            "l3kernel/testfiles/m3regex012.lvt": (False, True, []),
            "l3kernel/testfiles/m3seq005.lvt": (False, True, []),
            "l3kernel/testfiles/m3skip005.lvt": (True, True, []),
            "l3kernel/testfiles/m3str-convert002.lvt": (False, True, []),
        }
        final_pass_sources = {
            "required/amsmath/testfiles/tlb-amsmath-load.lvt",
            "required/amsmath/testfiles/github-0423.lvt",
            "required/amsmath/testfiles/tlb-utex-001.lvt",
            "required/amsmath/testfiles/amsldoc-1.lvt",
            "required/amsmath/testfiles/amsldoc-2.lvt",
            "required/amsmath/testfiles/amsldoc-4.lvt",
            "required/amsmath/testfiles/amsldoc-4-fleqn.lvt",
            "base/testfiles-search/github-0621.lvt",
            "base/testfiles/github-0198.lvt",
            "base/testfiles/github-0385.lvt",
            "base/testfiles/github-0418.lvt",
            "base/testfiles/github-0504.lvt",
            "base/testfiles/github-0938.lvt",
            "base/testfiles/github-1099.lvt",
            "base/testfiles/tlb-ealloc-002.lvt",
            "base/testfiles/tlb-filename-01.lvt",
            "base/testfiles/tlb-footref-001.lvt",
            "base/testfiles/tlb-latexrelease-rollback-001.lvt",
            "base/testfiles/tlb-latexrelease-rollback-2020-10-01.lvt",
            "base/testfiles/tlb-latexrelease-rollback-2026-11-01.lvt",
            "base/testfiles/tlb00009-fleqn.lvt",
            "base/testfiles/tlb0009.lvt",
            "base/testfiles/tlb0024.lvt",
            "base/testfiles/tlb0084-2015.lvt",
            "base/testfiles/tlb0202.lvt",
            "base/testfiles/tlb0613.lvt",
            "base/testfiles/tlb1573.lvt",
            "base/testfiles/tlb1638.lvt",
            "base/testfiles/tlb1683.lvt",
            "base/testfiles/tlb1944.lvt",
            "base/testfiles/tlb2133.lvt",
            "base/testfiles/tlb2138.lvt",
            "base/testfiles/tlb2153.lvt",
            "base/testfiles/tlb2153a.lvt",
            "base/testfiles/tlb2153b.lvt",
            "base/testfiles/tlb2153c.lvt",
            "base/testfiles/tlb2203.lvt",
            "base/testfiles/tlb2499.lvt",
            "base/testfiles/tlb2558.lvt",
            "base/testfiles/tlb2583-2015.lvt",
            "base/testfiles/tlb2583.lvt",
            "base/testfiles/tlb3752.lvt",
            "base/testfiles/tlb3752e.lvt",
            "base/testfiles/tlb4169.lvt",
            "base/testfiles/tlb4179.lvt",
            "base/testfiles/tlxs09.lvt",
            "required/tools/testfiles/tlb-multicol-002.lvt",
            "required/tools/testfiles/tlb-multicol-004.lvt",
            "required/tools/testfiles/tlb2131.lvt",
            "required/tools/testfiles/tlb4173.lvt",
            "required/latex-lab/testfiles/gh-tagging998.lvt",
            "required/latex-lab/testfiles/tlb-context-002.lvt",
            "required/latex-lab/testfiles/gh-tagging994.lvt",
            "required/latex-lab/testfiles-math/mathcapture-016.lvt",
            "required/latex-lab/testfiles-block/blocks-quote-03.lvt",
            "required/latex-lab/testfiles-block/blocks-verse-01.lvt",
            "required/latex-lab/testfiles-block/tagging-0996.lvt",
            "required/latex-lab/testfiles-block/tagging-1276.lvt",
            "required/latex-lab/testfiles-block/tagging-1279.lvt",
            "required/latex-lab/testfiles-block/tagging-1328.lvt",
        }
        pdf_output_sources = {
            "required/latex-lab/testfiles/gh-tagging994.lvt",
            "required/latex-lab/testfiles-math/mathcapture-016.lvt",
            "required/latex-lab/testfiles-block/blocks-quote-03.lvt",
            "required/latex-lab/testfiles-block/blocks-verse-01.lvt",
            "required/latex-lab/testfiles-block/tagging-0996.lvt",
            "required/latex-lab/testfiles-block/tagging-1276.lvt",
            "required/latex-lab/testfiles-block/tagging-1279.lvt",
            "required/latex-lab/testfiles-block/tagging-1328.lvt",
        }
        final_pass_sources.update(new_latexlab_cases)
        pdf_output_sources.update(new_latexlab_cases)
        for source, expected in {
            "base/testfiles/github-0102.lvt": (True, False, ["github-0102.aux"]),
            "base/testfiles/github-0199.lvt": (False, True, []),
            "base/testfiles/tlb0002a.lvt": (True, True, ["tlb0002a.aux"]),
            "base/testfiles/github-0626.lvt": (False, False, ["github-0626-1.tex", "github-0626-2.tex", "github-0626.aux", "github-0626-2.aux"]),
            "base/testfiles/github-0735.lvt": (False, True, ["github-0735.aux"]),
            "base/testfiles/github-1641.lvt": (True, True, ["github-1641.aux"]),
            "base/testfiles/tlb0438.lvt": (True, True, ["tlb0438.aux"]),
            "base/testfiles/tlb2004.lvt": (False, False, []),
            "base/testfiles-1run/github-1238.lvt": (False, False, []),
            "base/testfiles-lthooks/github-0675.lvt": (False, False, []),
            "base/testfiles-lthooks/lthooks-001.lvt": (False, False, []),
            "base/testfiles-lthooks/lthooks-005.lvt": (False, True, []),
            "base/testfiles-lthooks/github-0818.lvt": (False, True, []),
            "base/testfiles-lthooks/filehook-012.lvt": (False, True, []),
            "base/testfiles-lthooks/lthooks-018.lvt": (False, False, []),
            "base/testfiles-lthooks/shipout-006.lvt": (True, False, []),
            "base/testfiles-lthooks/github-1459.lvt": (True, False, []),
            "base/testfiles-lthooks2/lthooks2-005.lvt": (False, False, []),
            "base/testfiles-lthooks2/ltpara-004.lvt": (False, True, ["ltpara-004.aux"]),
            "base/testfiles-ltcmd/github-0569.lvt": (False, True, []),
            "base/testfiles-ltcmd/ltcmd002.lvt": (True, True, []),
            "base/testfiles-lttemplates/lttemplates005.lvt": (True, True, []),
            "required/amsmath/testfiles/github-0216.lvt": (False, False, []),
            "required/amsmath/testfiles/tlb-intertext-001.lvt": (False, True, ["tlb-intertext-001.aux"]),
            "required/amsmath/testfiles/tlb-amsmath-load.lvt": (False, False, ["tlb-amsmath-load.aux"]),
            "required/amsmath/testfiles/github-0423.lvt": (False, False, ["github-0423.aux"]),
            "required/amsmath/testfiles/tlb-utex-001.lvt": (False, False, ["tlb-utex-001.aux"]),
            "required/amsmath/testfiles/amsldoc-1.lvt": (True, False, ["amsldoc-1.aux"]),
            "required/amsmath/testfiles/amsldoc-2.lvt": (True, False, ["amsldoc-2.aux"]),
            "required/amsmath/testfiles/amsldoc-4.lvt": (True, False, ["amsldoc-4.aux"]),
            "required/amsmath/testfiles/amsldoc-4-fleqn.lvt": (True, False, ["amsldoc-4-fleqn.aux"]),
            "l3kernel/testfiles/m3file002.lvt": (False, True, []),
            "l3kernel/testfiles/m3tl001.lvt": (False, False, []),
            "l3kernel/testfiles/m3box002.lvt": (True, True, []),
            "l3kernel/testfiles/m3prg001.lvt": (True, True, []),
            "l3kernel/testfiles/m3basics001.lvt": (True, True, []),
            "l3kernel/testfiles/m3prg005.lvt": (True, True, []),
            "l3kernel/testfiles/m3peek002.lvt": (True, True, []),
            "required/tools/testfiles/github-0822.lvt": (False, False, []),
            "required/tools/testfiles/github-1378.lvt": (True, True, ["github-1378.aux"]),
            "required/tools/testfiles/tlb-xr-001.lvt": (True, False, []),
            "required/tools/testfiles/tlb-trace-001.lvt": (True, True, ["tlb-trace-001.aux"]),
            "required/tools/testfiles/tlb3572.lvt": (False, True, []),
            "required/tools/testfiles/github-0766.lvt": (True, True, ["github-0766.aux"]),
            "required/tools/testfiles/sx197130.lvt": (True, True, ["sx197130.aux"]),
            "required/graphics/testfiles/mathcolor-01.lvt": (True, False, ["mathcolor-01.aux"]),
            "required/graphics/testfiles/mathcolor-04.lvt": (True, True, ["mathcolor-04.aux"]),
            "required/graphics/testfiles/tlb3635.lvt": (False, False, []),
            "required/graphics/testfiles/tlb-clubpenalty-001.lvt": (True, True, ["tlb-clubpenalty-001.aux"]),
            "required/graphics/testfiles/github-0516.lvt": (False, True, ["graph-test.1"]),
            "l3packages/xparse/testfiles/xparse000.lvt": (False, False, []),
            "l3packages/xparse/testfiles/xparse002.lvt": (True, True, []),
            "l3packages/xtemplate/testfiles/xtemplate006.lvt": (False, True, []),
            "l3packages/xfp/testfiles/xfp000.lvt": (False, False, []),
            "l3packages/l3keys2e/testfiles/m3keys2e000.lvt": (False, False, []),
            "l3experimental/xcoffins/testfiles/xcoffins000.lvt": (False, False, []),
            "l3kernel/testfiles-backend/d3dvips.lvt": (False, True, []),
            "base/testfiles-legacy/github-1333-rollback.lvt": (False, False, []),
            "base/testfiles-legacy/github-0069.lvt": (True, False, ["github-0069.aux"]),
            "base/testfiles-legacy/tlb-textcomp-005.lvt": (True, False, ["tlb-textcomp-005.aux"]),
            "base/testfiles-legacy/github-0663.lvt": (False, False, ["github-0663.aux"]),
            "base/testfiles-legacy/github-0255.lvt": (True, False, ["github-0255.aux"]),
            "base/testfiles-legacy/github-0255-2019.lvt": (True, False, ["github-0255-2019.aux"]),
            "base/testfiles-doc/github-0750.lvt": (False, True, []),
            "base/testfiles-doc/github-0205.lvt": (True, True, ["github-0205.aux"]),
            "base/testfiles-doc/github-0023.lvt": (True, False, ["github-0023.aux"]),
            "base/testfiles-doc/github-0075.lvt": (True, False, ["github-0075.aux"]),
            "base/testfiles-search/tlb-nfssaxes-003.lvt": (False, False, ["tlb-nfssaxes-003.aux"]),
            "base/testfiles-search/github-0277b.lvt": (True, False, ["github-0277b.aux"]),
            "required/tools/testfiles-search/xr-properties-6.lvt": (True, True, ["test-aux6.aux", "xr-properties-6.aux"]),
            "required/tools/testfiles-legacy/github-0212.lvt": (True, True, ["github-0212.aux"]),
            "required/cyrillic/testfiles/tlb2888.lvt": (False, True, []),
            "required/firstaid/testfiles/firstaid-000.lvt": (False, False, []),
            "testfiles/02-OMIT.lvt": (False, False, []),
            "required/latex-lab/testfiles/documentmetadata-support-002-language.lvt": (False, False, []),
            "required/latex-lab/testfiles/gh-tagging998.lvt": (False, False, ["gh-tagging998.aux"]),
            "required/latex-lab/testfiles/tlb-context-002.lvt": (False, False, ["tlb-context-002.aux"]),
            "required/latex-lab/testfiles-footnote/check-declarations.lvt": (True, False, ["check-declarations.aux"]),
            "required/latex-lab/testfiles-math/mathcapture-003.lvt": (True, False, ["mathcapture-003.aux"]),
            "required/latex-lab/testfiles-math/mathcapture-015.lvt": (True, False, ["mathcapture-015.aux"]),
            "required/latex-lab/testfiles-block/blocks-gh2015.lvt": (True, False, ["blocks-gh2015.aux"]),
            "required/latex-lab/testfiles/gh-tagging994.lvt": (True, False, ["gh-tagging994.aux"]),
            "required/latex-lab/testfiles-math/mathcapture-016.lvt": (True, False, ["mathcapture-016.aux"]),
            "required/latex-lab/testfiles-block/blocks-quote-03.lvt": (True, False, ["blocks-quote-03.aux"]),
            "required/latex-lab/testfiles-block/blocks-verse-01.lvt": (True, False, ["blocks-verse-01.aux"]),
            "required/latex-lab/testfiles-block/tagging-0996.lvt": (True, False, ["tagging-0996.aux"]),
            "required/latex-lab/testfiles-block/tagging-1276.lvt": (True, False, ["tagging-1276.aux"]),
            "required/latex-lab/testfiles-block/tagging-1279.lvt": (True, False, ["tagging-1279.aux"]),
            "required/latex-lab/testfiles-block/tagging-1328.lvt": (True, False, ["tagging-1328.aux"]),
            "examples/Simple-Flat/testfiles/simple-flat-001.lvt": (False, False, []),
            "examples/Simple-Tree/testfiles/simple-tree-001.lvt": (False, False, []),
            "examples/Bundle-Flat/Module-One/testfiles/module-one-001.lvt": (False, False, []),
            "examples/Bundle-Flat/Module-Two/testfiles/module-two-001.lvt": (False, False, []),
            "examples/Bundle-Tree/Module-One/testfiles/module-one-001.lvt": (False, False, []),
            "examples/Bundle-Tree/Module-Two/testfiles/module-two-001.lvt": (False, False, []),
            "base/testfiles-search/github-0621.lvt": (False, False, ["github-0621.aux"]),
            "base/testfiles/github-0198.lvt": (False, False, ["test-base.sty", "test-sub.sty", "github-0198.aux"]),
            "base/testfiles/github-0385.lvt": (True, False, ["github-0385.aux"]),
            "base/testfiles/github-0418.lvt": (False, False, ["github-0418.aux"]),
            "base/testfiles/github-0504.lvt": (False, False, ["myexpl3pkg.sty"]),
            "base/testfiles/github-0938.lvt": (False, False, ["myclass.cls", "github-0938.aux"]),
            "base/testfiles/github-1099.lvt": (False, True, ["github-1099.aux"]),
            "base/testfiles/tlb-ealloc-002.lvt": (True, False, ["tlb-ealloc-002.aux"]),
            "base/testfiles/tlb-filename-01.lvt": (False, True, ["file here.txt", "tlb-filename-01.aux"]),
            "base/testfiles/tlb-footref-001.lvt": (True, False, ["tlb-footref-001.aux"]),
            "base/testfiles/tlb-latexrelease-rollback-001.lvt": (False, True, ["tlb-latexrelease-rollback-001.aux"]),
            "base/testfiles/tlb-latexrelease-rollback-2020-10-01.lvt":
                (False, False, ["tlb-latexrelease-rollback-2020-10-01.aux"]),
            "base/testfiles/tlb-latexrelease-rollback-2026-11-01.lvt":
                (False, False, ["tlb-latexrelease-rollback-2026-11-01.aux"]),
            "base/testfiles/tlb00009-fleqn.lvt": (True, True, ["tlb00009-fleqn.aux"]),
            "base/testfiles/tlb0009.lvt": (True, True, ["tlb0009.aux"]),
            "base/testfiles/tlb0024.lvt": (True, True, ["tlb0024.aux"]),
            "base/testfiles/tlb0084-2015.lvt": (True, False, ["tlb0084-2015.aux"]),
            "base/testfiles/tlb0202.lvt": (True, False, ["tlb0202.aux"]),
            "base/testfiles/tlb0613.lvt": (True, False, ["tlb0613.aux"]),
            "base/testfiles/tlb1573.lvt": (False, True, ["tlb1573.aux"]),
            "base/testfiles/tlb1638.lvt": (True, False, ["tlb1638.aux"]),
            "base/testfiles/tlb1683.lvt": (True, False, ["tlb1683.aux"]),
            "base/testfiles/tlb1944.lvt": (True, False, ["tlb1944.aux"]),
            "base/testfiles/tlb2133.lvt": (True, False, ["tlb2133.aux"]),
            "base/testfiles/tlb2138.lvt": (True, False, ["tlb2138.aux"]),
            "base/testfiles/tlb2153.lvt": (False, True, ["tlb2153.sty", "tlb2153.aux"]),
            "base/testfiles/tlb2153a.lvt": (False, False, ["tlb2153a.sty", "tlb2153.sty", "tlb2153a.aux"]),
            "base/testfiles/tlb2153b.lvt": (False, False, ["tlb2153b.sty", "tlb2153.sty", "tlb2153b.aux"]),
            "base/testfiles/tlb2153c.lvt": (False, False, ["tlb2153c.sty", "tlb2153.sty", "tlb2153c.aux"]),
            "base/testfiles/tlb2203.lvt": (True, False, ["tlb2203.aux"]),
            "base/testfiles/tlb2499.lvt": (True, False, ["tlb2499.aux"]),
            "base/testfiles/tlb2558.lvt": (True, True, ["tlb2558.aux"]),
            "base/testfiles/tlb2583-2015.lvt": (True, False, ["tlb2583-2015.aux"]),
            "base/testfiles/tlb2583.lvt": (True, False, ["tlb2583.aux"]),
            "base/testfiles/tlb3752.lvt": (True, True, ["tlb3752.aux"]),
            "base/testfiles/tlb3752e.lvt": (True, True, ["tlb3752e.aux"]),
            "base/testfiles/tlb4169.lvt": (False, True, ["tlb4169.aux"]),
            "base/testfiles/tlb4179.lvt": (False, True, ["tlb4179.aux"]),
            "base/testfiles/tlxs09.lvt": (True, False, ["tlxs09.aux"]),
            "required/tools/testfiles/tlb-multicol-002.lvt": (True, False, ["tlb-multicol-002.aux"]),
            "required/tools/testfiles/tlb-multicol-004.lvt": (True, False, ["tlb-multicol-004.aux"]),
            "required/tools/testfiles/tlb2131.lvt": (True, False, ["tlb2131.aux"]),
            "required/tools/testfiles/tlb4173.lvt": (True, False, ["tlb4173.aux"]),
        }.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])), expected)
                self.assertEqual(adapter["l3build"].get("compare_final_pass", False), source in final_pass_sources)
                self.assertEqual(adapter["l3build"].get("pdf_output", False), source in pdf_output_sources)
        for source, (diagnostics, managed_outputs) in new_latexlab_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])),
                                 (True, diagnostics, managed_outputs))
                self.assertTrue(adapter["l3build"].get("compare_final_pass", False))
                self.assertTrue(adapter["l3build"].get("pdf_output", False))
        for source, expected in new_l3format_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])), expected)
                self.assertFalse(adapter["l3build"].get("compare_final_pass", False))
                self.assertFalse(adapter["l3build"].get("pdf_output", False))
        new_latexlab15_cases = {
            "required/latex-lab/testfiles/new-or-001.lvt": (True, [], False),
            "required/latex-lab/testfiles-footnote/footmisc-twocol-floats-000.lvt": (
                False, ["footmisc-twocol-floats-000.aux"], False),
            "required/latex-lab/testfiles-footnote/footnote-patches-failed.lvt": (
                True, ["footnote-patches-failed.aux"], True),
            "required/latex-lab/testfiles-math/tagging-762.lvt": (
                False, ["tagging-762.aux"], True),
            "required/latex-lab/testfiles-math/tagging-809.lvt": (
                False, ["tagging-809.aux"], True),
            "required/latex-lab/testfiles-block/blocks-key-handling.lvt": (
                True, ["blocks-key-handling.aux"], False),
            "required/latex-lab/testfiles-block/blocks-verbatim-03.lvt": (
                False, ["blocks-verbatim-03.aux"], True),
        }
        for source, (diagnostics, managed_outputs, final_pass) in new_latexlab15_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])),
                                 (True, diagnostics, managed_outputs))
                self.assertEqual(adapter["l3build"].get("compare_final_pass", False), final_pass)
                self.assertTrue(adapter["l3build"].get("pdf_output", False))
        new_diagnostic_l3build_cases = {
            "base/testfiles/tlb-rollback-005.lvt": ["tlb-rollback-005.aux"],
            "base/testfiles-lthooks/github-0674.lvt": ["github-0674.aux"],
            "base/testfiles-lthooks/github-1162.lvt": ["github-1162.aux"],
            "base/testfiles-lthooks/ltcmdhooks-003.lvt": [],
            "base/testfiles-lthooks/ltcmdhooks-009.lvt": ["ltcmdhooks-009.aux"],
            "base/testfiles-lthooks/ltcmdhooks-011.lvt": [],
            "base/testfiles-lthooks/lthooks-023.lvt": [],
            "base/testfiles-ltcmd/github-1204.lvt": ["github-1204.aux"],
            "base/testfiles-ltcmd/github-2139.lvt": [],
            "base/testfiles-ltcmd/ltcmd001.lvt": ["ltcmd001.aux"],
            "base/testfiles-ltcmd/ltcmd003.lvt": ["ltcmd003.aux"],
            "base/testfiles-ltcmd/ltcmd005.lvt": ["ltcmd005.aux"],
            "base/testfiles-ltcmd/ltcmd008.lvt": [],
            "base/testfiles-ltcmd/ltcmd009.lvt": ["ltcmd009.aux"],
            "base/testfiles-lttemplates/lttemplates001.lvt": ["lttemplates001.aux"],
            "base/testfiles-lttemplates/lttemplates002.lvt": ["lttemplates002.aux"],
            "base/testfiles-lttemplates/lttemplates003.lvt": ["lttemplates003.aux"],
            "base/testfiles-lttemplates/lttemplates004.lvt": ["lttemplates004.aux"],
            "base/testfiles-lttemplates/lttemplates007.lvt": ["lttemplates007.aux"],
            "base/testfiles-lttemplates/lttemplates008.lvt": ["lttemplates008.aux"],
            "required/tools/testfiles/tlb3476.lvt": ["tlb3476.aux"],
            "l3packages/xparse/testfiles/xparse001.lvt": ["xparse001.aux"],
            "l3packages/xparse/testfiles/xparse003.lvt": ["xparse003.aux"],
            "l3packages/xparse/testfiles/xparse004.lvt": ["xparse004.aux"],
            "l3packages/xparse/testfiles/xparse005.lvt": ["xparse005.aux"],
            "l3packages/xparse/testfiles/xparse006.lvt": [],
            "l3packages/xtemplate/testfiles/xtemplate001.lvt": ["xtemplate001.aux"],
            "l3packages/xtemplate/testfiles/xtemplate003.lvt": ["xtemplate003.aux"],
            "l3packages/xtemplate/testfiles/xtemplate004.lvt": ["xtemplate004.aux"],
            "l3kernel/testfiles-backend/d3dvisvgm.lvt": ["d3dvisvgm.aux"],
        }
        for source, managed_outputs in new_diagnostic_l3build_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])),
                                 (True, True, managed_outputs))
                self.assertFalse(adapter["l3build"].get("compare_final_pass", False))
                self.assertFalse(adapter["l3build"].get("pdf_output", False))
        new_latex2e16_cases = {
            "base/testfiles/github-0415.lvt": (
                False, False, ["föö.tex"], True, True),
            "base/testfiles/github-0479-often.lvt": (
                False, True, ["github-0479-often.aux"], False, False),
            "base/testfiles/github-1033.lvt": (
                True, False, ["github-1033.aux"], False, True),
            "base/testfiles/github-1712.lvt": (
                True, True, ["github-1712.aux"], False, True),
            "base/testfiles/github-2070.lvt": (
                True, False, ["github-2070.aux"], False, True),
            "base/testfiles/tlb-inputenc-001.lvt": (
                True, True, ["tlb-inputenc-001.aux"], False, True),
            "base/testfiles/tlb-rollback-004-often.lvt": (
                False, False, [], False, False),
            "base/testfiles/tlb-utf8-dec-cp1252-2017.lvt": (
                True, False, ["tlb-utf8-dec-cp1252-2017.aux"], False, True),
            "base/testfiles/tlb-utf8-dec-cp1252.lvt": (
                True, False, ["tlb-utf8-dec-cp1252.aux"], False, True),
            "base/testfiles/tlb-utf8-dec-utf8-2017.lvt": (
                True, False, ["tlb-utf8-dec-utf8-2017.aux"], False, True),
            "base/testfiles/tlb-utf8-dec-utf8.lvt": (
                True, False, ["tlb-utf8-dec-utf8.aux"], False, True),
            "base/testfiles/tlb-utf8-filecontents-1.lvt": (
                False, False, ["tlb-utf8-filecontents-1.aux"], False, True),
            "base/testfiles/tlb-utf8-undec-cp1252-2017.lvt": (
                True, False, ["tlb-utf8-undec-cp1252-2017.aux"], False, True),
            "base/testfiles/tlb-utf8-undec-cp1252.lvt": (
                True, True, ["tlb-utf8-undec-cp1252.aux"], False, True),
            "base/testfiles/tlb-utf8-undec-utf8-2017.lvt": (
                True, False, ["tlb-utf8-undec-utf8-2017.aux"], False, True),
            "base/testfiles/tlb-utf8-undec-utf8.lvt": (
                True, False, ["tlb-utf8-undec-utf8.aux"], False, True),
            "base/testfiles/tlb1135.lvt": (
                True, False, [], False, False),
            "required/amsmath/testfiles/github-1289.lvt": (
                True, False, ["github-1289.aux"], False, True),
            "required/amsmath/testfiles/github-amsmath-0049.lvt": (
                True, False, ["github-amsmath-0049.aux"], False, False),
            "required/amsmath/testfiles/github-amsmath-0049b.lvt": (
                True, False, ["github-amsmath-0049b.aux"], False, False),
            "required/amsmath/testfiles/github-amsmath-1815.lvt": (
                True, False, ["github-amsmath-1815.aux"], True, False),
            "required/graphics/testfiles/github-0178.lvt": (
                True, True, ["github-0178.aux"], False, False),
            "required/tools/testfiles-search/tlb2563.lvt": (
                True, False, ["tlb2563.aux", "tlb2563.idx"], False, True),
        }
        for source, expected in new_latex2e16_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latexlab16_cases = {
            "required/latex-lab/testfiles-footnote/footmisc-000.lvt": (
                False, [], False),
            "required/latex-lab/testfiles-footnote/footmisc-009-multiple.lvt": (
                False, ["footmisc-009-multiple.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-011-para.lvt": (
                False, ["footmisc-011-para.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-000.lvt": (
                False, ["footmisc-floats-000.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-001.lvt": (
                False, ["footmisc-floats-001.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-002.lvt": (
                False, ["footmisc-floats-002.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-003.lvt": (
                False, ["footmisc-floats-003.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-004.lvt": (
                False, ["footmisc-floats-004.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-005.lvt": (
                False, ["footmisc-floats-005.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-abovefloats-flushbottom.lvt": (
                False, ["footmisc-floats-abovefloats-flushbottom.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-abovefloats.lvt": (
                False, ["footmisc-floats-abovefloats.aux"], True),
            "required/latex-lab/testfiles-footnote/footmisc-floats-latex-flushbottom.lvt": (
                False, ["footmisc-floats-latex-flushbottom.aux"], False),
            "required/latex-lab/testfiles-footnote/footmisc-floats-latex.lvt": (
                False, ["footmisc-floats-latex.aux"], False),
            "required/latex-lab/testfiles-footnote/footmisc-symbols-001.lvt": (
                True, ["footmisc-symbols-001.aux"], False),
            "required/latex-lab/testfiles-footnote/footmisc-symbols-002.lvt": (
                True, ["footmisc-symbols-002.aux"], False),
            "required/latex-lab/testfiles-footnote/footmisc-twocol-floats-latex-flushbottom.lvt": (
                False, ["footmisc-twocol-floats-latex-flushbottom.aux"], False),
            "required/latex-lab/testfiles-footnote/footmisc-twocol-floats-latex.lvt": (
                False, ["footmisc-twocol-floats-latex.aux"], False),
            "required/latex-lab/testfiles-footnote/tagging-845.lvt": (
                False, ["tagging-845.aux"], True),
            "required/latex-lab/testfiles-minipage/text-phantom.lvt": (
                False, ["text-phantom.aux"], True),
        }
        for source, (diagnostics, managed_outputs, final_pass) in new_latexlab16_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", [])),
                                 (True, diagnostics, managed_outputs))
                self.assertEqual(adapter["l3build"].get("compare_final_pass", False), final_pass)
                self.assertTrue(adapter["l3build"].get("pdf_output", False))
        new_latex2e17_cases = {
            "base/testfiles/github-0049.lvt": (
                True, False, ["github-0049.aux"], False, False),
            "base/testfiles/github-0049b.lvt": (
                True, False, ["github-0049b.aux"], False, False),
            "base/testfiles/github-0060.lvt": (
                True, True, ["github-0060.aux"], False, True),
            "base/testfiles/github-0593.lvt": (
                True, False, ["github-0593.aux"], False, True),
            "base/testfiles/github-0687.lvt": (
                True, False, ["github-0687.aux"], False, False),
            "base/testfiles/github-0710.lvt": (
                False, True, ["mypkg.sty", "github-0710.aux"], False, False),
            "base/testfiles/github-1028.lvt": (
                True, True, ["github-1028.aux"], False, False),
            "base/testfiles/github-1756.lvt": (
                False, True, ["testpackage.sty"], False, False),
            "base/testfiles/sockets-001.lvt": (False, True, [], False, False),
            "base/testfiles/sockets-002.lvt": (False, True, [], False, False),
            "base/testfiles/tlb-rollback-003.lvt": (
                True, True, ["testpkg-rb003-beta.sty", "testpkg-rb003.sty",
                             "testpkg-rb003-2014-01-01.sty", "testpkg-rb003-2018-10-01.sty",
                             "testpkg-rb003-2018-10-02.sty"], False, False),
            "base/testfiles/tlb0150.lvt": (
                True, False, ["tlb0150.aux"], False, False),
            "base/testfiles/tlb0320.lvt": (
                True, False, ["tlb0320.aux"], False, False),
            "base/testfiles/tlb1519.lvt": (
                True, False, ["tlb1519.aux"], False, False),
            "base/testfiles/tlb1647.lvt": (
                True, False, ["tlb1647.aux"], False, False),
            "base/testfiles/tlb4023.lvt": (
                True, False, ["tlb4023.aux"], False, False),
            "base/testfiles/tnfss7.lvt": (
                True, False, ["tnfss7.aux"], False, False),
            "base/testfiles-legacy/github-0484.lvt": (
                True, False, ["github-0484.aux"], False, True),
            "base/testfiles-legacy/github-0723.lvt": (
                True, True, ["github-0723.aux"], False, True),
            "base/testfiles-legacy/github-0762.lvt": (
                True, True, ["github-0762.aux"], False, True),
            "base/testfiles-legacy/tl2e7.lvt": (
                True, False, ["tl2e7.aux"], False, False),
            "base/testfiles-legacy/tlb-textcomp-001.lvt": (
                True, False, ["tlb-textcomp-001.aux"], False, False),
            "base/testfiles-legacy/tlb-textcomp-002.lvt": (
                True, False, ["tlb-textcomp-002.aux"], False, False),
            "base/testfiles-legacy/utf8-test-002.lvt": (False, False, [], False, True),
            "required/tools/testfiles/github-0131.lvt": (
                True, False, ["github-0131.aux"], False, False),
            "required/tools/testfiles/github-2112.lvt": (
                False, True, ["github-2112.aux"], False, False),
            "required/tools/testfiles/tlb-multicol-006.lvt": (False, True, [], False, False),
            "required/tools/testfiles/tlb-multicol-eisuke.lvt": (
                True, False, ["tlb-multicol-eisuke.aux"], False, False),
            "l3kernel/testfiles/m3keys008.lvt": (False, True, [], False, False),
            "l3kernel/testfiles/m3show002.lvt": (False, True, [], False, False),
            "l3packages/xparse/testfiles/xparse009.lvt": (False, True, [], False, False),
        }
        for source, expected in new_latex2e17_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e18_cases = {
            "base/testfiles-lthooks/filehook-003.lvt": (
                False, False, ["filehook-003.aux"], False, True),
            "base/testfiles-lthooks/github-0387.lvt": (
                True, False, ["github-0387.aux"], False, True),
            "base/testfiles-lthooks/ltcmdhooks-005.lvt": (
                False, True, ["ltcmdhooks-005.aux"], False, True),
            "base/testfiles-lthooks/ltcmdhooks-005a.lvt": (
                False, True, ["ltcmdhooks-005a.aux"], False, True),
            "base/testfiles-lthooks/lthooks-008.lvt": (
                False, False, ["lthooks-008.aux"], False, True),
            "base/testfiles-lthooks/lthooks-010.lvt": (
                True, True, ["lthooks-010.aux"], False, True),
            "base/testfiles-lthooks/lthooks-013.lvt": (
                True, False, ["lthooks-013.aux"], False, True),
            "base/testfiles-lthooks/lthooks-020.lvt": (
                False, False, ["lthooks-020.aux"], False, True),
            "base/testfiles-lthooks/lthooks-021.lvt": (
                False, False, ["lthooks-021.aux"], False, True),
            "base/testfiles-lthooks/shipout-002.lvt": (
                True, False, ["shipout-002.aux"], False, True),
            "base/testfiles-lthooks/shipout-005.lvt": (
                True, False, ["shipout-005.aux"], False, True),
            "base/testfiles-lthooks2/ltpara-003.lvt": (
                True, False, ["ltpara-003.aux"], False, True),
            "base/testfiles-lthooks2/shipout2-006.lvt": (
                True, False, ["shipout2-006.aux"], True, True),
            "base/testfiles-lthooks2/shipout2-010.lvt": (
                True, False, ["shipout2-010.aux"], True, True),
            "base/testfiles-lthooks2/shipout2-014.lvt": (
                True, False, ["shipout2-014.aux"], True, True),
            "base/testfiles-lthooks2/shipout2-016.lvt": (
                True, True, ["shipout2-016.aux"], False, True),
            "base/testfiles/aliasctr-test-base.lvt": (
                True, False, ["aliasctr-test-base.aux"], True, True),
            "base/testfiles/aliasctr-test-resets.lvt": (
                True, False, ["aliasctr-test-resets.aux"], True, True),
            "base/testfiles/github-0408.lvt": (
                False, False,
                ["package-test-first.sty", "package-test-before.sty", "package-test-after.sty",
                 "package-test-nest.sty", "package-test.sty", "github-0408.aux"], False, True),
            "base/testfiles/github-0825.lvt": (
                True, False, ["github-0825.aux"], False, True),
            "base/testfiles/github-1638.lvt": (
                True, False, ["github-1638.aux", "github-1638.toc"], True, True),
            "base/testfiles/properties-001.lvt": (
                True, True, ["properties-001.aux"], True, True),
            "base/testfiles/properties-002-multiply.lvt": (
                True, False, ["properties-002-multiply.aux"], True, True),
            "base/testfiles/sx172785.lvt": (
                True, False, ["sx172785.toc"], False, True),
            "base/testfiles/tlb-latexrelease-rollback-003-often.lvt": (
                False, True, ["tlb-latexrelease-rollback-003-often.aux"], True, False),
            "base/testfiles/tlb0027a.lvt": (
                True, False, ["tlb0027a.aux", "tlb0027a.toc"], True, False),
            "base/testfiles/tlb0027b.lvt": (
                True, False, ["tlb0027b.aux", "tlb0027b.toc"], True, False),
            "base/testfiles/tlb0057-2015.lvt": (
                True, True, ["tlb0057-2015.aux", "tlb0057-2015.toc"], True, False),
            "base/testfiles/tlb0057.lvt": (
                True, True, ["tlb0057.aux", "tlb0057.toc"], True, False),
            "base/testfiles/tlb0152.lvt": (
                True, False, ["tlb0152.aux", "tlb0152.toc"], True, False),
            "base/testfiles/tlb0427.lvt": (
                True, False, ["tlb0427.aux", "tlb0427.toc"], True, False),
            "base/testfiles/tlb0574.lvt": (
                True, False, ["tlb0574.aux", "tlb0574.toc"], True, False),
            "base/testfiles/tlb1352.lvt": (
                True, False, ["tlb1352.aux"], True, False),
            "base/testfiles/tlb1378.lvt": (
                True, False, ["tlb1378.aux", "tlb1378.toc"], True, True),
            "base/testfiles/tlb1503.lvt": (
                True, False, ["tlb1503.aux", "tlb1503.toc"], True, False),
            "base/testfiles/tlb1903.lvt": (
                True, False, ["tlb1903.aux", "tlb1903.toc"], True, False),
            "base/testfiles/vlatex02.lvt": (
                True, False, ["vlatex02.aux", "vlatex02.toc", "vlatex02.lof"], True, False),
            "base/testfiles/vlatex03-2015.lvt": (
                True, True, ["vlatex03-2015.aux", "vlatex03-2015.idx"], True, False),
            "base/testfiles/vlatex06-2015.lvt": (
                True, True, ["vlatex06-2015.aux", "vlatex06-2015.toc"], True, False),
            "base/testfiles/vtl2e02.lvt": (
                True, False, ["vtl2e02.aux", "vtl2e02.toc", "vtl2e02.lof"], True, False),
            "base/testfiles/vtl2e03-2015.lvt": (
                True, True, ["vtl2e03-2015.aux", "vtl2e03-2015.idx"], True, False),
            "base/testfiles/vtl2e06.lvt": (
                True, True, ["vtl2e06.aux", "vtl2e06.toc"], True, False),
            "required/tools/testfiles-search/tlb-varioref-001.lvt": (
                True, False, ["tlb-varioref-001.aux"], True, False),
            "required/tools/testfiles-search/tlb-varioref-002.lvt": (
                True, False, ["tlb-varioref-002.aux"], True, False),
            "required/tools/testfiles-search/tlb2968.lvt": (
                True, False, ["tlb2968.aux", "tlb2968.idx"], False, True),
            "required/tools/testfiles-search/xr-newlabel-1-v5.lvt": (
                True, True, ["test-aux1.aux", "test-aux2.aux", "test-aux3.aux",
                             "xr-newlabel-1-v5.aux"], False, True),
            "required/tools/testfiles-search/xr-newlabel-1.lvt": (
                True, True, ["test-aux1.aux", "test-aux2.aux", "test-aux3.aux",
                             "xr-newlabel-1.aux"], False, True),
            "required/tools/testfiles-search/xr-newlabel-5.lvt": (
                True, True, ["test-aux3.aux", "test-aux4.aux", "test-aux5.aux",
                             "xr-newlabel-5.aux"], False, True),
            "required/tools/testfiles/github-1128.lvt": (
                True, False, ["github-1128.aux"], False, True),
            "required/tools/testfiles/github-1245.lvt": (
                True, False, ["github-1245.aux"], False, True),
            "required/tools/testfiles/tlb4159.lvt": (
                True, False, ["tlb4159.aux"], True, False),
        }
        for source, expected in new_latex2e18_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e20_cases = {
            "required/latex-lab/testfiles-OR/footmisc-005-tagging-off.lvt": (
                True, False, ["footmisc-005-tagging-off.aux"], True, True),
            "required/latex-lab/testfiles-OR/footmisc-005.lvt": (
                True, False, ["footmisc-005.aux"], True, True),
            "required/latex-lab/testfiles-OR/tagging-001.lvt": (
                True, False, ["tagging-001.aux"], True, True),
            "required/latex-lab/testfiles-firstaid/test-amsthm-835.lvt": (
                True, False, ["test-amsthm-835.aux"], True, True),
        }
        for source, expected in new_latex2e20_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e21_cases = {
            "base/testfiles/github-0022.lvt": (
                False, True, ["github-0022.sty", "github-0022.aux"], True, False),
            "base/testfiles/github-0022b.lvt": (
                False, False, ["github-0022b-1.sty", "github-0022b-2.sty", "github-0022b.aux"], True, False),
            "base/testfiles/github-0052.lvt": (
                True, False, ["github-0052.aux", "github-0052-test.sty"], False, True),
            "base/testfiles/github-0238.lvt": (
                False, True, ["github-0238-0.vrb"], True, False),
            "base/testfiles/github-0256.lvt": (
                True, True, ["github-0256.aux", "github-0256.xxx"], True, False),
            "base/testfiles/github-0864.lvt": (
                False, False, ["github-0864.sty", "github-0864.aux"], True, False),
            "base/testfiles/github-0864a.lvt": (
                False, False, ["github-0864a.sty", "github-0864a.aux"], True, False),
            "base/testfiles/tlb2140.lvt": (
                True, False,
                ["pr2140a.tex", "pr2140b.tex", "pr2140a.aux", "pr2140b.aux", "tlb2140.aux"],
                True, False),
            "base/testfiles/vlatex05.lvt": (
                True, False,
                ["addcontents.aux", "vlatex05.aux", "vlatex05.toc", "vlatex05.lof"],
                True, False),
            "base/testfiles/vtl2e05.lvt": (
                True, False,
                ["addcontents.aux", "vtl2e05.aux", "vtl2e05.toc", "vtl2e05.lof"],
                True, False),
        }
        for source, expected in new_latex2e21_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e22_cases = {
            "base/testfiles/github-0528.lvt": (
                True, False, ["my{file}$with~sp&cials.tex#", "github-0528.aux"], False, False),
            "base/testfiles-TU/tu-texligs01.lvt": (
                False, False, ["tu-texligs01.aux"], False, False),
            "required/amsmath/testfiles-TU/tlb-lualatex-math-move.lvt": (
                False, False, [], False, False),
        }
        for source, expected in new_latex2e22_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e23_cases = {
            "base/testfiles/github-0577.lvt": (
                False, True, ["github-0577.sty"], False, False),
            "base/testfiles/tl2e2.lvt": (
                True, True, ["tl2e2.aux"], True, False),
            "base/testfiles/tlb-syntonly-001.lvt": (
                True, False, ["tlb-syntonly-001.aux"], True, False),
            "base/testfiles/tlb0084.lvt": (
                True, False, ["tlb0084.aux"], True, False),
            "base/testfiles/tnfss2.lvt": (
                True, True, ["tnfss2.aux"], False, False),
            "base/testfiles/vlatex03.lvt": (
                True, False, ["vlatex03.aux", "vlatex03.idx"], True, False),
            "base/testfiles/vlatex06.lvt": (
                True, True, ["vlatex06.aux", "vlatex06.toc"], True, False),
            "base/testfiles/vtl2e03.lvt": (
                True, False, ["vtl2e03.aux", "vtl2e03.idx"], True, False),
            "required/tools/testfiles/github-1002.lvt": (
                True, False, ["github-1002.aux"], False, True),
            "l3kernel/testfiles/m3compare001.lvt": (
                False, True, [], False, False),
        }
        for source, expected in new_latex2e23_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)
        new_latex2e24_cases = {
            "base/testfiles/github-1022.lvt": (
                True, True, ["github-1022.aux"], True, False),
            "base/testfiles-ltcmd/ltcmd006.lvt": (
                False, True, [], False, False),
            "base/testfiles-ltcmd/ltcmd007.lvt": (
                False, True, [], False, False),
            "required/latex-lab/testfiles-float/float-005-double.lvt": (
                True, False, ["float-005-double.aux"], True, True),
            "required/latex-lab/testfiles-footnote/footmisc-012-side.lvt": (
                True, False, ["footmisc-012-side.aux"], True, True),
        }
        for source, expected in new_latex2e24_cases.items():
            with self.subTest(source=source):
                adapter = adapted[source]["adapter"]
                self.assertEqual((adapter["l3build"].get("typeset", False),
                                  adapter["l3build"].get("diagnostics", False),
                                  adapter.get("managed_outputs", []),
                                  adapter["l3build"].get("compare_final_pass", False),
                                  adapter["l3build"].get("pdf_output", False)), expected)

    def test_latex2e_metrics_include_amsfonts_dummy_and_euler(self):
        for directory in ("public/amsfonts/cmextra", "public/amsfonts/dummy",
                          "public/amsfonts/euler"):
            self.assertIn(directory, runner.LATEX2E_METRICS)
        self.assertEqual(runner.LATEX2E_XPARSE_TREE,
                         ("texmf/tex/latex/l3packages/xparse", ("*",)))
        self.assertEqual(runner.LATEX2E_GRAPHICS_DEF_TREE,
                         ("texmf/tex/latex/graphics-def", ("*.def",)))

    def test_document_tokens_cannot_be_semantic_pass(self):
        allowed = 'Space 1..2 expansion=None\nControl("par") 2..3 expansion=None\nCharacter(\'{\', BeginGroup) 3..4 expansion=None\n'
        residual = 'Character(\'A\', Letter) 4..5 expansion=None\nControl("unknown") 5..6 expansion=None\n'
        self.assertEqual(runner.residual_tokens(allowed), [])
        self.assertEqual(len(runner.residual_tokens(allowed + residual)), 2)

    def test_catalog_inventory_never_runs_or_passes(self):
        result = runner.execute_case({"id": "catalog-only", "adapted": False}, None, None)
        self.assertEqual(result["status"], "UNADAPTED")
        self.assertFalse(result["compatibilityPass"])

    def test_full_and_upstream_cannot_silently_run_without_the_requested_catalog(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            manifest, missing = directory / "local.json", directory / "missing-upstream.json"
            manifest.write_text(json.dumps({"version": 1, "cases": [{"id": "local-keep", "suite": ["smoke"]}]}))
            for suite in ("full", "upstream"):
                argv = ["--suite", suite, "--filter", "local-keep", "--limit", "1", "--binary", sys.executable,
                        "--manifest", str(manifest), "--catalog", str(missing), "--run-id", suite + "-missing"]
                with self.subTest(suite=suite), patch.object(runner, "ROOT", directory), patch.object(runner, "execute_case") as execute, contextlib.redirect_stderr(io.StringIO()) as diagnostic:
                    code = runner.main(argv)
                self.assertEqual(code, 2)
                execute.assert_not_called()
                self.assertIn("requires an upstream catalog file", diagnostic.getvalue())
                artifacts = directory / "target/conformance/runs" / (suite + "-missing")
                report = json.loads((artifacts / "report.json").read_text())
                self.assertFalse(report["complete"])
                self.assertFalse(report["scope"]["catalogPresent"])
                self.assertTrue(report["scope"]["catalogRequired"])
                self.assertEqual(report["scope"]["catalogPath"], str(missing.resolve()))
                self.assertEqual(report["scope"]["inventory"], {"local": 1, "upstream": 0, "total": 1})
                self.assertIsNone(report["scope"]["selected"])
                self.assertIn("Catalog: absent, required:", (artifacts / "summary.txt").read_text())

    def test_smoke_remains_usable_without_catalog_or_upstream_cache(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            manifest, missing = directory / "local.json", directory / "missing-upstream.json"
            manifest.write_text(json.dumps({"version": 1, "cases": [{"id": "local-smoke", "suite": ["smoke"]}]}))
            argv = ["--suite", "smoke", "--quiet", "--binary", sys.executable, "--manifest", str(manifest),
                    "--catalog", str(missing), "--run-id", "offline-smoke"]
            result = {"id": "local-smoke", "status": "PASS", "compatibilityPass": True, "robustnessPassed": False}
            with patch.object(runner, "ROOT", directory), patch.object(runner, "execute_case", return_value=result) as execute, contextlib.redirect_stdout(io.StringIO()):
                code = runner.main(argv)
            self.assertEqual(code, 0)
            execute.assert_called_once()
            report = json.loads((directory / "target/conformance/runs/offline-smoke/report.json").read_text())
            self.assertFalse(report["scope"]["catalogPresent"])
            self.assertFalse(report["scope"]["catalogRequired"])
            self.assertFalse(report["scope"]["allInventorySelected"])
            self.assertEqual(report["scope"]["selected"], {"local": 1, "upstream": 0, "total": 1})
            self.assertFalse((directory / "target/conformance/upstream").exists())

    def test_scope_reports_full_inventory_separately_from_filters_and_limits(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            manifest, catalog = directory / "local.json", directory / "upstream.json"
            manifest.write_text(json.dumps({"version": 1, "cases": [{"id": "local-keep"}, {"id": "local-drop"}]}))
            catalog.write_text(json.dumps({"version": 1, "cases": [{"id": "upstream-keep"}, {"id": "upstream-drop"}]}))
            argv = ["--suite", "full", "--quiet", "--filter", "keep", "--limit", "1", "--binary", sys.executable,
                    "--manifest", str(manifest), "--catalog", str(catalog), "--run-id", "limited-selection"]
            result = {"id": "local-keep", "status": "PASS", "compatibilityPass": True, "robustnessPassed": False}
            with patch.object(runner, "ROOT", directory), patch.object(runner, "execute_case", return_value=result) as execute, contextlib.redirect_stdout(io.StringIO()) as output:
                code = runner.main(argv)
            self.assertEqual(code, 0)
            execute.assert_called_once()
            report = json.loads((directory / "target/conformance/runs/limited-selection/report.json").read_text())
            scope = report["scope"]
            self.assertTrue(scope["catalogPresent"])
            self.assertEqual(scope["inventory"], {"local": 2, "upstream": 2, "total": 4})
            self.assertEqual(scope["suiteEligible"], scope["inventory"])
            self.assertEqual(scope["filtered"], {"local": 1, "upstream": 1, "total": 2})
            self.assertEqual(scope["selected"], {"local": 1, "upstream": 0, "total": 1})
            self.assertFalse(scope["allInventorySelected"])
            self.assertFalse(scope["entireSuiteSelected"])
            self.assertEqual(scope["filter"], "keep")
            self.assertEqual(scope["limit"], 1)
            self.assertIn("Inventory: 2 local + 2 upstream (4 total)", output.getvalue())
            self.assertIn("selected: 1 local + 0 upstream (1 total)", output.getvalue())

    def test_empty_source_contract_is_not_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            errors, observations = runner.matches_contract({"profile": "source-initex", "expect": {"messages": ["must exist"]}}, {"exit": 0, "stdout": "", "stderr": ""}, Path(directory))
            self.assertTrue(errors)
            self.assertEqual(observations["files"], {})

    def test_source_identity_mismatch_prevents_execution(self):
        case = {"path": "conformance/fixtures/scopes.tex", "workspace": "conformance/fixtures", "catalogEntry": True, "sha256": "0" * 64}
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(runner.ContractError, "source hash"):
                runner.copy_workspace(case, Path(directory) / "copy")

    def test_workspace_path_cannot_escape(self):
        with self.assertRaises(runner.ContractError):
            runner.within(runner.ROOT, "../outside")

    def test_log_payloads_do_not_bloat_json_report(self):
        value = runner.report_value({"process": {"pid": 1, "stdout": "private log", "stderr": "diagnostic"}})
        self.assertEqual(value, {"process": {"pid": 1}})

    def test_adapter_cannot_overwrite_catalog_provenance(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            local, catalog = directory / "local.json", directory / "upstream.json"
            local.write_text(json.dumps({"version": 1, "cases": []}))
            for field, value in [("id", "replacement"), ("catalogEntry", False), ("adapted", True), ("sha256", "0" * 64), ("path", "different.tex"), ("expectedfile", "different.tlg")]:
                case = {"id": "upstream-original", "sha256": "1" * 64, "adapter": {"profile": "source-initex", field: value}}
                catalog.write_text(json.dumps({"version": 1, "cases": [case]}))
                with self.subTest(field=field), self.assertRaisesRegex(runner.ContractError, "catalog identity or provenance"):
                    runner.load_cases(local, catalog)
            catalog.write_text(json.dumps({"version": 1, "cases": [{"id": "upstream-original", "sha256": "1" * 64, "adapter": {"profile": "source-initex", "expect": {"messages": ["actual event"]}}}]}))
            adapted = runner.load_cases(local, catalog)[0]
            self.assertTrue(adapted["catalogEntry"])
            self.assertEqual(adapted["sha256"], "1" * 64)

    def test_unknown_purpose_cannot_become_a_compatibility_pass(self):
        case = self.source_case()
        case["purpose"] = "reject "
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner, "run_process") as run:
            result = runner.execute_case(case, self.arguments(), Path(temporary) / "case")
        run.assert_not_called()
        self.assertEqual(result["status"], "ERROR")
        self.assertFalse(result["compatibilityPass"])

    def test_extra_staged_inputs_are_contained_and_cannot_replace_workspace(self):
        case = self.source_case()
        case["extra_files"] = {"assets/fonts/LibertinusSerif-Regular.ttf": "nested/guard.ttf"}
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            runner.copy_workspace(case, directory / "copied")
            self.assertEqual((directory / "copied/nested/guard.ttf").read_bytes(), (runner.ROOT / "assets/fonts/LibertinusSerif-Regular.ttf").read_bytes())
            for name in ("scopes.tex", "../outside.ttf"):
                case["extra_files"] = {"assets/fonts/LibertinusSerif-Regular.ttf": name}
                with self.subTest(destination=name), self.assertRaises(runner.ContractError):
                    runner.copy_workspace(case, directory / ("existing" if name == "scopes.tex" else "escaping"))

    def test_positioned_pdf_glyph_blocks_keep_same_baseline_text_together(self):
        cmap = {1: " ", 2: "H", 3: "i"}
        positioned = (
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 72 700 Tm [<0002>] TJ ET Q\n"
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 78 700 Tm [<0003>] TJ ET Q\n"
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 84 700 Tm [<0001>] TJ ET Q\n"
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 90 700 Tm [<0002>] TJ ET Q\n"
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 72 688 Tm [<0002>] TJ ET Q\n"
        )
        self.assertEqual(runner.native_pdf_text(positioned, cmap), "Hi H H")
        legacy = (
            b"BT /F1 10 Tf 1 0 0 1 72 700 Tm <0002000300010002> Tj ET\n"
            b"BT /F1 10 Tf 1 0 0 1 72 688 Tm <00020003> Tj ET\n"
        )
        self.assertEqual(runner.native_pdf_text(legacy, cmap), "Hi H Hi")

    def test_native_pdf_text_groups_positioned_glyphs_by_baseline(self):
        cmap = {1: " ", 3: "H", 0x0B: "e", 0x0C: "l", 0x0F: "o"}
        content = b"\n".join(
            b"q 0.2 w BT /F1 10 Tf 0 Tr 1 0 0 1 %d 700 Tm [<%04X>] TJ ET Q" % (72 + 6 * i, cid)
            for i, cid in enumerate((3, 0x0B, 0x0C, 0x0C, 0x0F))
        ) + b"\nBT /F1 10 Tf 1 0 0 1 72 680 Tm <0003000B000C000C000F> Tj ET\n"
        self.assertEqual(runner.native_pdf_text(content, cmap), "Hello Hello")

    def test_malformed_pdf_is_a_case_error_and_does_not_abort_the_suite(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            malformed = directory / "malformed.pdf"
            malformed.write_bytes(b"%PDF-1.7\nstartxref\n999999999\n%%EOF\n")
            with self.assertRaisesRegex(runner.ContractError, "xref pointer"):
                runner.native_pdf_observations(malformed)
            process = {"exit": 0, "stdout": "observed-semantic-event", "stderr": ""}
            case = self.source_case()
            case["profile"] = "native-pdf"
            with patch.object(runner, "run_process", return_value=process), patch.object(runner, "native_pdf_observations", side_effect=IndexError("truncated PDF")):
                broken = runner.execute_case(case, self.arguments(), directory / "broken")
            self.assertEqual(broken["status"], "ERROR")
            self.assertFalse(broken["compatibilityPass"])
            with patch.object(runner, "run_process", return_value=process):
                succeeding = runner.execute_case(self.source_case(), self.arguments(), directory / "next")
            self.assertEqual(succeeding["status"], "PASS")

    def test_reference_or_renderer_limits_cannot_pass_even_after_exit_zero(self):
        native = {"exit": 0, "stdout": "observed-semantic-event", "stderr": ""}
        for flag, expected in [("timedOut", "TIMEOUT"), ("logLimit", "LIMIT")]:
            limited = dict(native, **{flag: True})
            with self.subTest(stage="reference", flag=flag), tempfile.TemporaryDirectory() as temporary:
                case = self.source_case()
                case["reference"] = {"engine": "pdftex", "events": ["observed-semantic-event"]}
                with patch.object(runner, "run_process", return_value=native), patch.object(runner, "run_reference", return_value=([], {"processes": [limited]})):
                    result = runner.execute_case(case, self.arguments(reference=True), Path(temporary) / "case")
                self.assertEqual(result["status"], expected)
                self.assertFalse(result["compatibilityPass"])
            with self.subTest(stage="renderer", flag=flag), tempfile.TemporaryDirectory() as temporary:
                case = self.source_case()
                case["expect"]["render"] = {"min_nonwhite_pixels": 1}
                args = self.arguments()
                args.renderer = sys.executable
                with patch.object(runner, "run_process", side_effect=[native, limited]):
                    result = runner.execute_case(case, args, Path(temporary) / "case")
                self.assertEqual(result["status"], expected)
                self.assertFalse(result["compatibilityPass"])

    def test_reference_execution_requires_explicit_opt_in(self):
        case = self.source_case()
        case["reference"] = {"engine": "pdftex", "events": ["observed-semantic-event"]}
        process = {"exit": 0, "stdout": "observed-semantic-event", "stderr": ""}
        with tempfile.TemporaryDirectory() as temporary, patch.object(runner, "run_process", return_value=process), patch.object(runner, "run_reference") as external:
            result = runner.execute_case(case, self.arguments(reference=False), Path(temporary) / "case")
        external.assert_not_called()
        self.assertEqual(result["status"], "PASS")

    def test_catalog_cannot_select_arbitrary_reference_executables(self):
        for engine in ("python", "../../other-program", "/absolute/program"):
            case = self.source_case()
            case["reference"] = {"engine": engine}
            with self.subTest(engine=engine), patch.object(runner.shutil, "which") as lookup, self.assertRaisesRegex(runner.ContractError, "oracle profile"):
                runner.reference_program(case, self.arguments(reference=True))
            lookup.assert_not_called()

    def test_nonfinite_timeout_cannot_disable_the_execution_bound(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            for bound in (float("nan"), float("inf"), float("-inf"), 0, -1):
                with self.subTest(timeout=bound), patch.object(runner.subprocess, "Popen") as launch, self.assertRaisesRegex(runner.ContractError, "finite and positive"):
                    runner.run_process([sys.executable, "-c", "pass"], directory, directory, "invalid-bound", bound)
                launch.assert_not_called()

    def test_posix_group_cleanup_does_not_depend_on_parent_liveness(self):
        proc = Mock(pid=12345)
        proc.poll.return_value = 0
        metadata = {}
        with patch.object(runner, "posix_group_live", side_effect=[True, False]), patch.object(runner.os, "killpg", create=True) as kill, patch.object(runner.signal, "SIGKILL", 9, create=True):
            runner.terminate_owned(proc, metadata)
        kill.assert_called_once_with(12345, 9)
        self.assertTrue(metadata["ownedTreeStopped"])

    def test_capability_failure_precedes_transcript_marker_validation(self):
        case = {"id": "unsupported-show", "adapted": True, "profile": "source-initex", "path": "conformance/fixtures/scopes.tex", "workspace": "conformance/fixtures", "expect": {"transcript": {"path": "missing.txt", "start": "START", "end": "END"}}}
        args = argparse.Namespace(binary=Path(sys.executable), include_dir=[], timeout=1)
        process = {"exit": 1, "stdout": "", "stderr": "unsupported document output: control sequence \\show"}
        with tempfile.TemporaryDirectory() as directory, patch.object(runner, "run_process", return_value=process):
            result = runner.execute_case(case, args, Path(directory) / "case")
        self.assertEqual(result["status"], "UNSUPPORTED")
        self.assertFalse(result["compatibilityPass"])

    def test_nonzero_diagnostic_exit_still_requires_complete_transcript(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT / "target") as temporary:
            directory = Path(temporary)
            expected = directory / "expected.txt"
            expected.write_text("START\nrequired semantic diagnostic\nEND\n")
            case = {"profile": "source-initex", "expect": {"exit": "nonzero", "transcript": {"path": str(expected.relative_to(runner.ROOT)), "start": "START", "end": "END"}}}
            with self.assertRaisesRegex(runner.ContractError, "start marker"):
                runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": ""}, directory)
            errors, _ = runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": "warning: TeX message: START\nwarning: TeX message: wrong diagnostic\nwarning: TeX message: END\n"}, directory)
            self.assertIn("native TeX event transcript differs from pinned expected transcript", errors)

    def test_empty_semantic_expectations_cannot_pass(self):
        with tempfile.TemporaryDirectory() as temporary:
            process = {"exit": 0, "stdout": "", "stderr": ""}
            with self.assertRaisesRegex(runner.ContractError, "nonempty"):
                runner.matches_contract({"profile": "source-initex", "expect": {"messages": [""]}}, process, Path(temporary))
            with self.assertRaisesRegex(runner.ContractError, "empty input"):
                runner.matches_contract({"profile": "source-initex", "expect": {"patterns": [".*"]}}, process, Path(temporary))

    def test_multiline_diagnostics_preserve_complete_context_and_whitespace(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT / "target") as temporary:
            directory = Path(temporary)
            expected = directory / "expected.txt"
            body = "> \\foo=macro:\n->error: warning: note: .\nl.7 \\show\\foo\n              \n\n"
            expected.write_text("START\n" + body + "END\n", encoding="utf-8")
            case = {"profile": "source-initex", "expect": {"exit": "nonzero", "transcript": {"path": str(expected.relative_to(runner.ROOT)), "start": "START", "end": "END"}}}
            stderr = ("job.tex:1:1: warning: TeX write (log): START\n"
                      "job.tex:7:1: warning: TeX diagnostic: " + body +
                      "job.tex:2:1: note: macro defined here\n"
                      "job.tex:8:1: warning: TeX message: END\n")
            errors, observations = runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": stderr}, directory)
            self.assertEqual(errors, [])
            self.assertEqual(observations["transcript"]["actual"], observations["transcript"]["expected"])
            self.assertIn("              ", observations["transcript"]["actual"])
            for incomplete in (stderr.replace("l.7 \\show\\foo\n", ""), stderr.replace("              \n", "\n"), stderr.replace("->error: warning: note: .\n", "")):
                with self.subTest(incomplete=incomplete):
                    errors, _ = runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": incomplete}, directory)
                    self.assertIn("native TeX event transcript differs from pinned expected transcript", errors)

    def test_transcript_markers_and_blank_diagnostics_are_not_a_semantic_body(self):
        with tempfile.TemporaryDirectory(dir=runner.ROOT / "target") as temporary:
            directory = Path(temporary)
            expected = directory / "expected.txt"
            expected.write_text("START\n\n   \nEND\n", encoding="utf-8")
            case = {"profile": "source-initex", "expect": {"exit": "nonzero", "transcript": {"path": str(expected.relative_to(runner.ROOT)), "start": "START", "end": "END"}}}
            stderr = "warning: TeX message: START\nwarning: TeX diagnostic: \n   \nwarning: TeX message: END\n"
            with self.assertRaisesRegex(runner.ContractError, "nonempty semantic body"):
                runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": stderr}, directory)
            expected.write_text("START\n> real diagnostic.\nEND\n", encoding="utf-8")
            for missing in ("warning: TeX message: START\nwarning: TeX message: END\n", "warning: TeX message: START\nwarning: TeX diagnostic: > real diagnostic.\n"):
                with self.subTest(stderr=missing), self.assertRaises(runner.ContractError):
                    runner.matches_contract(case, {"exit": 1, "stdout": "", "stderr": missing}, directory)

    def test_timeout_stops_owned_process_tree(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            code = "import subprocess,sys,time; child=subprocess.Popen([sys.executable,'-c','import time; time.sleep(60)']); print(child.pid,flush=True); time.sleep(60)"
            result = runner.run_process([sys.executable, "-c", code], directory, directory, "owned", .5)
            self.assertTrue(result["timedOut"])
            self.assertTrue(result["stopped"])
            self.assertNotEqual(result["exit"], 0)
            self.assertTrue(result["ownedTreeStopped"])
            self.assert_owned_child_stopped(int(result["stdout"].strip()))
            record = json.loads((directory / "owned.process.json").read_text())
            self.assertEqual(record["pid"], result["pid"])
            if os.name == "nt":
                self.assertEqual(record["ownedJob"]["activeAfterCleanup"], 0)
                self.assertGreater(record["commandPid"], 0)

    def test_successful_parent_exit_still_stops_owned_descendants(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            code = "import subprocess,sys;child=subprocess.Popen([sys.executable,'-c','import time;time.sleep(60)']);print(child.pid,flush=True)"
            result = runner.run_process([sys.executable, "-c", code], directory, directory, "parent-exit", 5)
            self.assertEqual(result["exit"], 0)
            self.assertTrue(result["stopped"])
            self.assertTrue(result["ownedTreeStopped"])
            self.assert_owned_child_stopped(int(result["stdout"].strip()))

    @unittest.skipUnless(os.name == "nt", "Windows job assignment is a platform-specific ownership boundary")
    def test_failed_windows_job_assignment_cannot_start_the_command(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            marker = directory / "started"
            code = "from pathlib import Path;Path('started').write_text('unowned command ran')"
            with patch.object(runner.WindowsOwnedJob, "assign", side_effect=runner.ContractError("assignment failed")), self.assertRaisesRegex(runner.ContractError, "assignment failed"):
                runner.run_process([sys.executable, "-c", code], directory, directory, "gated", 5)
            self.assertFalse(marker.exists())
            record = json.loads((directory / "gated.process.json").read_text())
            self.assertTrue(record["gatedStartupStopped"])
            self.assertTrue(record["stopped"])


if __name__ == "__main__":
    unittest.main()

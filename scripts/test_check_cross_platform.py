#!/usr/bin/env python3
"""Self-tests for scripts/check-cross-platform.py host plans and validation."""
from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import signal
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import MagicMock, patch

SCRIPT = Path(__file__).with_name("check-cross-platform.py")
ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("check_cross_platform", SCRIPT)
runner = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = runner
SPEC.loader.exec_module(runner)


def elf_stub() -> bytes:
    return b"\x7fELF" + bytes(60)


def pe_stub() -> bytes:
    data = bytearray(0x88)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    return bytes(data)


def macho_stub() -> bytes:
    data = bytearray(32)
    data[:4] = b"\xcf\xfa\xed\xfe"
    return bytes(data)


class FakeProcess:
    def __init__(self, pid=4321, returncode=None, timeout_wait=0):
        self.pid = pid
        self.returncode = returncode
        self.timeout_wait = timeout_wait
        self.killed = False
        self.wait_calls = []

    def poll(self):
        return self.returncode

    def wait(self, timeout=None):
        self.wait_calls.append(timeout)
        if self.timeout_wait:
            self.timeout_wait = 0
            raise subprocess.TimeoutExpired("fake", timeout)
        if self.returncode is None:
            self.returncode = 0
        return self.returncode

    def kill(self):
        self.killed = True
        self.returncode = -9


class CrossPlatformSelfChecks(unittest.TestCase):
    def test_platform_specs_and_planned_paths(self):
        linux = runner.detect_host("linux", "posix", "x86_64", "6.0")
        self.assertEqual(linux.platform, "linux")
        self.assertEqual(linux.target, "x86_64-unknown-linux-gnu")
        self.assertEqual(linux.executable_suffix, "")
        self.assertEqual(linux.path_separator, "/")
        self.assertEqual(linux.archive_format, "tar.gz")
        self.assertEqual(linux.binary_format, "ELF")
        self.assertEqual(runner.planned_binary_path("linux", "x86_64"), "target/release/latech")

        windows = runner.planned_platform("windows", "x86_64")
        self.assertEqual(windows["target"], "x86_64-pc-windows-msvc")
        self.assertEqual(windows["plannedBinary"], "target\\release\\latech.exe")
        self.assertEqual(windows["archiveFormat"], "zip")
        self.assertEqual(windows["binaryFormat"], "PE")
        self.assertFalse(windows["processPlan"]["startNewSession"])
        self.assertEqual(windows["processPlan"]["creationFlags"], "CREATE_NO_WINDOW")
        self.assertIn("taskkill.exe", windows["processPlan"]["stopMethod"])

        macos = runner.planned_platform("macos", "aarch64")
        self.assertEqual(macos["target"], "aarch64-apple-darwin")
        self.assertEqual(macos["plannedBinary"], "target/release/latech")
        self.assertEqual(macos["archiveFormat"], "tar.gz")
        self.assertEqual(macos["binaryFormat"], "Mach-O")
        self.assertTrue(macos["processPlan"]["startNewSession"])
        self.assertEqual(macos["processPlan"]["creationFlags"], "none")
        self.assertEqual(macos["processPlan"]["stopMethod"], "killpg SIGKILL")

        with self.assertRaisesRegex(runner.RunnerError, "unsupported host platform"):
            runner.normalize_platform("plan9", "posix")
        with self.assertRaisesRegex(runner.RunnerError, "unsupported host architecture"):
            runner.normalize_arch("riscv64")

    def test_mocked_windows_host_plan_blocks_other_native_hosts(self):
        with patch.object(sys, "platform", "win32"), \
                patch.object(runner.platform, "machine", return_value="AMD64"), \
                patch.object(runner.platform, "release", return_value="10.0.26100"):
            host = runner.detect_host()
        self.assertEqual(host.platform, "windows")
        self.assertEqual(host.architecture, "x86_64")
        self.assertEqual(host.target, "x86_64-pc-windows-msvc")
        self.assertEqual(host.executable_suffix, ".exe")
        self.assertEqual(host.path_separator, "\\")
        self.assertEqual(host.binary_format, "PE")
        rows = {row["platform"]: row for row in runner.build_platform_coverage(host)}
        self.assertEqual(rows["windows"]["status"], "HOST_EXECUTED")
        self.assertEqual(rows["windows"]["plannedBinary"], "target\\release\\latech.exe")
        self.assertEqual(rows["linux"]["status"], "BLOCKED")
        self.assertIn("native Linux host", rows["linux"]["reason"])
        self.assertEqual(rows["macos"]["status"], "BLOCKED")
        self.assertIn("native macOS host", rows["macos"]["reason"])
        self.assertNotIn("PASS", {row["status"] for row in rows.values()})
        inactive = runner.detect_host("win32", "nt", "ARM64", "10.0")
        self.assertEqual(inactive.architecture, "aarch64")
        self.assertEqual(inactive.target, "aarch64-pc-windows-msvc")

    def test_mocked_macos_host_plan_uses_posix_launch_and_paths(self):
        with patch.object(sys, "platform", "darwin"), \
                patch.object(runner.platform, "machine", return_value="arm64"), \
                patch.object(runner.platform, "release", return_value="24.1.0"):
            host = runner.detect_host()
        self.assertEqual(host.platform, "macos")
        self.assertEqual(host.architecture, "aarch64")
        self.assertEqual(host.target, "aarch64-apple-darwin")
        self.assertEqual(host.executable_suffix, "")
        self.assertEqual(host.path_separator, "/")
        self.assertEqual(host.archive_format, "tar.gz")
        self.assertEqual(host.binary_format, "Mach-O")
        self.assertEqual(
            runner.process_launch_options(host),
            {"start_new_session": True, "creationflags": 0},
        )
        rows = {row["platform"]: row for row in runner.build_platform_coverage(host)}
        self.assertEqual(rows["macos"]["status"], "HOST_EXECUTED")
        self.assertEqual(rows["macos"]["plannedBinary"], "target/release/latech")
        self.assertEqual(rows["windows"]["status"], "BLOCKED")
        self.assertEqual(rows["linux"]["status"], "BLOCKED")

    def test_mocked_windows_launch_options_and_tree_stop(self):
        host = runner.detect_host("win32", "nt", "AMD64", "10.0")
        with patch.object(runner.subprocess, "CREATE_NO_WINDOW", 0x08000000, create=True):
            self.assertEqual(
                runner.process_launch_options(host),
                {"start_new_session": False, "creationflags": 0x08000000},
            )
            process = FakeProcess(pid=4242)
            metadata = {}
            completed = subprocess.CompletedProcess([], 0, stdout=b"killed\n")
            with patch.object(runner.subprocess, "run", return_value=completed) as run:
                runner.stop_process_tree(process, host, metadata)
            run.assert_called_once()
            argv = run.call_args.args[0]
            self.assertEqual(argv, ["taskkill.exe", "/PID", "4242", "/T", "/F"])
            self.assertEqual(run.call_args.kwargs["timeout"], 10)
            self.assertEqual(run.call_args.kwargs["creationflags"], 0x08000000)
            self.assertEqual(metadata["treeKill"]["exit"], 0)
            self.assertEqual(process.wait_calls, [10])

    def test_mocked_macos_stop_uses_killpg(self):
        host = runner.detect_host("darwin", "posix", "arm64", "24.1.0")
        process = FakeProcess(pid=5151)
        with patch.object(runner.os, "killpg") as killpg:
            runner.stop_process_tree(process, host)
        killpg.assert_called_once_with(5151, signal.SIGKILL)
        self.assertEqual(process.wait_calls, [10])

    def test_run_bounded_windows_timeout_plan_never_runs_native_windows_process(self):
        host = runner.detect_host("win32", "nt", "AMD64", "10.0")
        plan = runner.CheckPlan(
            "fake.command", "cli", "timeout plan", ("fake-latech",), Path("."), expect_exit=0
        )
        process = FakeProcess(pid=4321)
        taskkill = subprocess.CompletedProcess([], 0, stdout=b"")
        with tempfile.TemporaryDirectory() as temporary, \
                patch.object(runner, "POLL_SECONDS", 0.001), \
                patch.object(runner.subprocess, "CREATE_NO_WINDOW", 0x08000000, create=True), \
                patch.object(runner.subprocess, "Popen", return_value=process) as popen, \
                patch.object(runner.subprocess, "run", return_value=taskkill) as run:
            result = runner.run_bounded(
                plan, Path(temporary) / "logs", host, 0.005, 1024, dict(os.environ)
            )
        kwargs = popen.call_args.kwargs
        self.assertFalse(kwargs["start_new_session"])
        self.assertEqual(kwargs["creationflags"], 0x08000000)
        self.assertFalse(kwargs["shell"])
        self.assertEqual(kwargs["stdin"], subprocess.DEVNULL)
        self.assertTrue(result["timedOut"])
        self.assertEqual(result["treeKill"]["argv"][0], "taskkill.exe")
        run.assert_called_once()
        validated = runner.validate_basic(plan, result)
        self.assertEqual(validated["status"], "FAIL")
        self.assertTrue(any("timed out" in error for error in validated["errors"]))

    def test_run_bounded_macos_process_plan_uses_new_session(self):
        host = runner.detect_host("darwin", "posix", "arm64", "24.1.0")
        plan = runner.CheckPlan(
            "fake.command", "cli", "immediate exit", ("fake-latech",), Path("."), expect_exit=0
        )
        process = FakeProcess(pid=6161, returncode=0)
        with tempfile.TemporaryDirectory() as temporary, \
                patch.object(runner.subprocess, "Popen", return_value=process) as popen:
            result = runner.run_bounded(
                plan, Path(temporary) / "logs", host, 1.0, 1024, dict(os.environ)
            )
        kwargs = popen.call_args.kwargs
        self.assertTrue(kwargs["start_new_session"])
        self.assertEqual(kwargs["creationflags"], 0)
        self.assertFalse(result["timedOut"])
        self.assertEqual(result["exit"], 0)
        self.assertEqual(runner.validate_basic(plan, result)["status"], "PASS")

    def test_cli_and_python_output_validation(self):
        version_plan = runner.CheckPlan(
            "cli.version", "cli", "version", ("latech", "--version"), Path("."), special="version"
        )
        good = {"exit": 0, "errors": [], "_stdoutText": "latech 0.1.0\n", "_stderrText": ""}
        validated = runner.validate_basic(version_plan, good)
        self.assertEqual(validated["status"], "PASS")
        self.assertEqual(validated["observations"], {"version": "0.1.0"})
        for text in ("0.1.0\n", "latech 0.1\n", "latech 0.1.0 extra\n", "\n"):
            with self.subTest(text=text):
                bad = {"exit": 0, "errors": [], "_stdoutText": text, "_stderrText": ""}
                self.assertEqual(runner.validate_basic(version_plan, bad)["status"], "FAIL")

        reject_plan = runner.CheckPlan(
            "cli.check-reject", "cli", "reject", ("latech", "check"), Path("."),
            expect_exit="nonzero", stdout_regex=r"broken\.tex:3:14: Error L0002:",
        )
        exit_zero = {"exit": 0, "errors": [], "_stdoutText": "broken.tex:3:14: Error L0002: bad\n", "_stderrText": ""}
        self.assertEqual(runner.validate_basic(reject_plan, exit_zero)["status"], "FAIL")
        exit_one_only = {"exit": 1, "errors": [], "_stdoutText": "something failed\n", "_stderrText": ""}
        self.assertEqual(runner.validate_basic(reject_plan, exit_one_only)["status"], "FAIL")
        rejected = {"exit": 1, "errors": [], "_stdoutText": "broken.tex:3:14: Error L0002: bad\n", "_stderrText": ""}
        self.assertEqual(runner.validate_basic(reject_plan, rejected)["status"], "PASS")

        unittest_plan = runner.CheckPlan(
            "python.memory-selftest", "python", "tests", ("python", "test.py"),
            Path("."), special="unittest",
        )
        unittest_good = {
            "exit": 0, "errors": [],
            "_stdoutText": "",
            "_stderrText": "Ran 7 tests in 0.012s\n\nOK\n",
        }
        self.assertEqual(runner.validate_basic(unittest_plan, unittest_good)["status"], "PASS")
        skipped_ok = {
            "exit": 0, "errors": [],
            "_stdoutText": "",
            "_stderrText": "Ran 7 tests in 0.012s\n\nOK (skipped=1)\n",
        }
        self.assertEqual(runner.validate_basic(unittest_plan, skipped_ok)["status"], "PASS")
        for text in ("Ran 0 tests in 0.001s\n\nOK\n", "Ran 7 tests in 0.012s\n", ""):
            with self.subTest(text=text):
                bad = {"exit": 0, "errors": [], "_stdoutText": "", "_stderrText": text}
                self.assertEqual(runner.validate_basic(unittest_plan, bad)["status"], "FAIL")

    def test_pdf_output_validation(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            valid = root / "valid.pdf"
            valid.write_bytes(b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n")
            info, errors = runner.inspect_pdf(valid)
            self.assertEqual(errors, [])
            self.assertEqual(info["bytes"], valid.stat().st_size)
            self.assertEqual(info["sha256"], runner.sha256_file(valid))
            missing_info, missing_errors = runner.inspect_pdf(root / "missing.pdf")
            self.assertFalse(missing_info["present"])
            self.assertTrue(missing_errors)
            for name, data, expected in (
                ("empty.pdf", b"", "empty"),
                ("header.pdf", b"not a pdf\n%%EOF\n", "%PDF-"),
                ("trailer.pdf", b"%PDF-1.7\nno trailer\n", "%%EOF"),
            ):
                path = root / name
                path.write_bytes(data)
                info, errors = runner.inspect_pdf(path)
                self.assertTrue(any(expected in error for error in errors), (name, errors))

    def test_binary_format_and_mocked_host_path_resolution(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            files = {}
            for name, data in (("latech", elf_stub()), ("latech.exe", pe_stub()), ("mac-latech", macho_stub())):
                path = root / name
                path.write_bytes(data)
                os.chmod(path, 0o755)
                files[name] = path
            self.assertEqual(runner.detect_binary_format(files["latech"]), "ELF")
            self.assertEqual(runner.detect_binary_format(files["latech.exe"]), "PE")
            self.assertEqual(runner.detect_binary_format(files["mac-latech"]), "Mach-O")
            linux = runner.detect_host("linux", "posix", "x86_64", "6")
            windows = runner.detect_host("win32", "nt", "AMD64", "10")
            macos = runner.detect_host("darwin", "posix", "arm64", "24")
            self.assertEqual(runner.resolve_binary(files["latech"], linux), runner.absolute_path(files["latech"]))
            self.assertEqual(runner.resolve_binary(files["latech.exe"], windows), runner.absolute_path(files["latech.exe"]))
            self.assertEqual(runner.resolve_binary(files["mac-latech"], macos), runner.absolute_path(files["mac-latech"]))
            with self.assertRaisesRegex(runner.RunnerError, "does not match host"):
                runner.resolve_binary(files["latech"], windows)
            with self.assertRaisesRegex(runner.RunnerError, "does not match host"):
                runner.resolve_binary(files["latech.exe"], macos)
            with self.assertRaisesRegex(runner.RunnerError, "missing binary"):
                runner.resolve_binary(root / "missing", linux)

    def test_plan_categories_and_missing_node_is_skip_not_pass(self):
        host = runner.detect_host("linux", "posix", "x86_64", "6")
        binary = Path("/tmp/latech")
        python = Path("/usr/bin/python3")
        plans = runner.build_check_plans(host, ROOT, binary, python, None)
        ids = [plan.id for plan in plans]
        self.assertEqual(len(ids), len(set(ids)))
        self.assertTrue({"cli", "node", "python"} <= {plan.kind for plan in plans})
        self.assertIn("python.document-matrix-selftest", ids)
        self.assertIn("python.package-release-selftest", ids)
        cli_plans = [plan for plan in plans if plan.kind == "cli"]
        self.assertTrue(all(plan.argv[0] == str(binary) for plan in cli_plans))
        node_plans = [plan for plan in plans if plan.kind == "node"]
        self.assertTrue(all(plan.argv[0] == "node" for plan in node_plans))
        explicit_node = Path("/usr/bin/node")
        explicit_plans = runner.build_check_plans(host, ROOT, binary, python, explicit_node)
        explicit_node_plans = [plan for plan in explicit_plans if plan.kind == "node"]
        self.assertTrue(all(plan.argv[0] == str(explicit_node) for plan in explicit_node_plans))
        skip = runner.skip_record(node_plans[0], "Node executable not found; pass --node <executable>")
        self.assertEqual(skip["status"], "SKIP")
        self.assertEqual(skip["reason"], "Node executable not found; pass --node <executable>")
        self.assertNotIn("PASS", json.dumps(skip))

    def test_check_environment_propagates_explicit_release_binary(self):
        binary = Path("/opt/latech-release/latech")
        with patch.dict(os.environ, {"LATECH_RELEASE_BINARY": "/stale/latech", "KEEP_ME": "yes"}):
            env = runner.build_check_environment(binary)
        self.assertEqual(env["LATECH_RELEASE_BINARY"], str(binary))
        self.assertEqual(env["LC_ALL"], "C")
        self.assertEqual(env["LANG"], "C")
        self.assertEqual(env["PYTHONDONTWRITEBYTECODE"], "1")
        self.assertEqual(env["KEEP_ME"], "yes")

    def test_report_counts_and_blocked_platforms_are_never_passes(self):
        host = runner.detect_host("linux", "posix", "x86_64", "6")
        platforms = runner.build_platform_coverage(host)
        tools = {
            "binary": {"path": "/repo/latech", "sha256": "0" * 64, "format": "ELF", "version": "0.1.0"},
            "python": {"path": "/usr/bin/python3", "version": "Python 3"},
            "node": {"available": False, "path": None, "version": None},
        }
        bounds = {"perProcessTimeoutSeconds": 1, "maxLogBytes": 1024}
        passed = {"id": "cli.version", "kind": "cli", "status": "PASS", "errors": []}
        skipped = {"id": "node.web-help", "kind": "node", "status": "SKIP", "reason": "missing node", "errors": []}
        incomplete = runner.build_report(host, tools, platforms, [passed, skipped], bounds)
        self.assertEqual(incomplete["summary"]["result"], "INCOMPLETE")
        self.assertFalse(incomplete["summary"]["hostChecksPassed"])
        self.assertEqual(incomplete["summary"]["passed"], 1)
        self.assertEqual(incomplete["summary"]["skipped"], 1)
        rows = {row["platform"]: row for row in incomplete["platforms"]}
        self.assertFalse(rows["linux"]["verified"])
        self.assertFalse(rows["windows"]["verified"])
        self.assertFalse(rows["macos"]["verified"])
        self.assertEqual(rows["windows"]["status"], "BLOCKED")
        self.assertEqual(rows["macos"]["status"], "BLOCKED")
        self.assertEqual(incomplete["summary"]["verifiedHosts"], [])
        self.assertEqual(runner.exit_code_for_report(incomplete), 1)

        complete = runner.build_report(host, tools, platforms, [passed], bounds)
        self.assertEqual(complete["summary"]["result"], "PASS_HOST_CHECKS")
        self.assertTrue(complete["summary"]["hostChecksPassed"])
        self.assertEqual(complete["summary"]["verifiedHosts"], ["linux"])
        self.assertEqual(complete["summary"]["blockedHosts"], ["windows", "macos"])
        rows = {row["platform"]: row for row in complete["platforms"]}
        self.assertTrue(rows["linux"]["verified"])
        self.assertEqual(rows["windows"]["status"], "BLOCKED")
        self.assertFalse(rows["windows"]["verified"])
        self.assertEqual(rows["macos"]["status"], "BLOCKED")
        self.assertFalse(rows["macos"]["verified"])
        self.assertEqual(runner.exit_code_for_report(complete), 0)

        failed = {"id": "cli.compile", "kind": "cli", "status": "FAIL", "errors": ["bad output"]}
        failed_report = runner.build_report(host, tools, platforms, [passed, failed], bounds)
        self.assertEqual(failed_report["summary"]["result"], "FAIL")
        self.assertEqual(runner.exit_code_for_report(failed_report), 1)

        errored = runner.build_report(host, tools, platforms, [passed], bounds, error="binary changed")
        self.assertEqual(errored["summary"]["result"], "ERROR")
        self.assertFalse(errored["summary"]["hostChecksPassed"])
        self.assertEqual(runner.exit_code_for_report(errored), 1)

    def test_preflight_errors_fail_before_checks(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "latech"
            binary.write_bytes(elf_stub())
            os.chmod(binary, 0o755)
            output = root / "out"
            with contextlib.redirect_stderr(io.StringIO()) as stderr:
                code = runner.main([
                    "--binary", str(root / "missing"), "--output", str(output),
                ])
            self.assertEqual(code, 2)
            self.assertIn("missing binary", stderr.getvalue())
            with contextlib.redirect_stderr(io.StringIO()) as stderr:
                code = runner.main([
                    "--binary", str(binary), "--node", str(root / "missing-node"),
                    "--output", str(output),
                ])
            self.assertEqual(code, 2)
            self.assertIn("missing Node executable", stderr.getvalue())
            for argv, message in (
                (["--timeout", "0"], "--timeout must be in"),
                (["--max-log-bytes", "0"], "--max-log-bytes must be in"),
            ):
                with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()) as stderr:
                    code = runner.main(["--binary", str(binary), *argv, "--output", str(output)])
                self.assertEqual(code, 2)
                self.assertIn(message, stderr.getvalue())
            with contextlib.redirect_stderr(io.StringIO()) as stderr:
                code = runner.main([
                    "--binary", str(binary), "--output", str(ROOT / "examples" / "bad-output"),
                ])
            self.assertEqual(code, 2)
            self.assertIn("outside examples", stderr.getvalue())
            self.assertFalse((ROOT / "examples" / "bad-output").exists())


if __name__ == "__main__":
    unittest.main()

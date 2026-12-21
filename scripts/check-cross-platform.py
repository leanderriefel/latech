#!/usr/bin/env python3
"""Run bounded local CLI, Node and Python regression checks on this host.

Requires an explicit prebuilt latech binary and Python 3.10+. Node checks need
Node unless --node is supplied. Never builds, downloads or emulates another OS.
Reports platform paths, tools, validated outputs and explicit BLOCKED plans for
native hosts that were not run.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import datetime as dt
import hashlib
import json
import math
import ntpath
import os
from pathlib import Path
import platform
import posixpath
import re
import shutil
import signal
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_TIMEOUT = 60.0
MAX_TIMEOUT = 300.0
DEFAULT_MAX_LOG = 1024 * 1024
MAX_LOG_CAP = 16 * 1024 * 1024
POLL_SECONDS = 0.02
EXCERPT_CHARS = 4000
SEMVER_PATTERN = (
    r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
)
REQUIRED_INPUTS = (
    "examples/project/main.tex",
    "examples/broken.tex",
    "scripts/web.mjs",
    "scripts/test_check_memory.py",
    "scripts/check-trip.py",
    "scripts/check-memory.py",
    "scripts/test_check_allocations.py",
    "scripts/check-allocations.py",
    "scripts/package-release.py",
    "scripts/test_package_release.py",
    "scripts/check-document-matrix.py",
    "scripts/verify_document_matrix.py",
)


class CheckError(Exception):
    pass


class RunnerError(Exception):
    pass


@dataclass(frozen=True)
class PlatformSpec:
    id: str
    display: str
    executable_suffix: str
    path_separator: str
    archive_format: str
    binary_format: str


PLATFORM_SPECS = {
    "linux": PlatformSpec("linux", "Linux", "", "/", "tar.gz", "ELF"),
    "windows": PlatformSpec("windows", "Windows", ".exe", "\\", "zip", "PE"),
    "macos": PlatformSpec("macos", "macOS", "", "/", "tar.gz", "Mach-O"),
}
TARGETS = {
    ("linux", "x86_64"): "x86_64-unknown-linux-gnu",
    ("linux", "aarch64"): "aarch64-unknown-linux-gnu",
    ("windows", "x86_64"): "x86_64-pc-windows-msvc",
    ("windows", "aarch64"): "aarch64-pc-windows-msvc",
    ("macos", "x86_64"): "x86_64-apple-darwin",
    ("macos", "aarch64"): "aarch64-apple-darwin",
}


@dataclass(frozen=True)
class HostSpec:
    platform: str
    sys_platform: str
    os_name: str
    architecture: str
    raw_machine: str
    release: str
    target: str
    executable_suffix: str
    path_separator: str
    archive_format: str
    binary_format: str


@dataclass(frozen=True)
class CheckPlan:
    id: str
    kind: str
    description: str
    argv: tuple[str, ...]
    cwd: Path
    expect_exit: int | str = 0
    stdout_contains: tuple[str, ...] = ()
    stderr_contains: tuple[str, ...] = ()
    combined_contains: tuple[str, ...] = ()
    stdout_regex: str | None = None
    special: str | None = None
    fixture: str | None = None


def normalize_platform(sys_platform: str, os_name: str) -> str:
    if sys_platform.startswith("linux"):
        return "linux"
    if sys_platform == "darwin":
        return "macos"
    if os_name == "nt" or sys_platform.startswith("win"):
        return "windows"
    raise RunnerError(f"unsupported host platform sys.platform={sys_platform!r}, os.name={os_name!r}")


def normalize_arch(machine: str) -> str:
    value = machine.strip().lower()
    arch = {
        "x86_64": "x86_64",
        "amd64": "x86_64",
        "aarch64": "aarch64",
        "arm64": "aarch64",
    }.get(value)
    if arch is None:
        raise RunnerError(f"unsupported host architecture {machine!r}")
    return arch


def detect_host(
    sys_platform: str | None = None,
    os_name: str | None = None,
    machine: str | None = None,
    release: str | None = None,
) -> HostSpec:
    sys_platform = sys.platform if sys_platform is None else sys_platform
    os_name = os.name if os_name is None else os_name
    machine = platform.machine() if machine is None else machine
    release = platform.release() if release is None else release
    system = normalize_platform(sys_platform, os_name)
    arch = normalize_arch(machine)
    target = TARGETS.get((system, arch))
    if target is None:
        raise RunnerError(f"unsupported host target {system}/{arch}")
    spec = PLATFORM_SPECS[system]
    return HostSpec(
        platform=system,
        sys_platform=sys_platform,
        os_name=os_name,
        architecture=arch,
        raw_machine=machine,
        release=release,
        target=target,
        executable_suffix=spec.executable_suffix,
        path_separator=spec.path_separator,
        archive_format=spec.archive_format,
        binary_format=spec.binary_format,
    )


def path_module(platform_id: str):
    if platform_id not in PLATFORM_SPECS:
        raise RunnerError(f"unsupported platform {platform_id!r}")
    return ntpath if platform_id == "windows" else posixpath


def planned_binary_path(platform_id: str, arch: str, profile: str = "release") -> str:
    if (platform_id, arch) not in TARGETS:
        raise RunnerError(f"unsupported planned target {platform_id}/{arch}")
    spec = PLATFORM_SPECS[platform_id]
    return path_module(platform_id).join("target", profile, "latech" + spec.executable_suffix)


def process_plan(platform_id: str) -> dict:
    if platform_id not in PLATFORM_SPECS:
        raise RunnerError(f"unsupported platform {platform_id!r}")
    if platform_id == "windows":
        return {
            "shell": False,
            "stdin": "DEVNULL",
            "startNewSession": False,
            "creationFlags": "CREATE_NO_WINDOW",
            "stopMethod": "taskkill.exe /PID <pid> /T /F",
        }
    return {
        "shell": False,
        "stdin": "DEVNULL",
        "startNewSession": True,
        "creationFlags": "none",
        "stopMethod": "killpg SIGKILL",
    }


def planned_platform(platform_id: str, arch: str) -> dict:
    if (platform_id, arch) not in TARGETS:
        raise RunnerError(f"unsupported planned target {platform_id}/{arch}")
    spec = PLATFORM_SPECS[platform_id]
    return {
        "platform": platform_id,
        "displayName": spec.display,
        "target": TARGETS[(platform_id, arch)],
        "architecture": arch,
        "plannedBinary": planned_binary_path(platform_id, arch),
        "executableSuffix": spec.executable_suffix,
        "pathSeparator": spec.path_separator,
        "archiveFormat": spec.archive_format,
        "binaryFormat": spec.binary_format,
        "processPlan": process_plan(platform_id),
    }


def build_platform_coverage(host: HostSpec) -> list[dict]:
    rows = []
    for platform_id in ("linux", "windows", "macos"):
        arch = host.architecture if (platform_id, host.architecture) in TARGETS else "x86_64"
        row = planned_platform(platform_id, arch)
        if platform_id == host.platform:
            row.update(status="HOST_EXECUTED", hostSystem=host.sys_platform, reason=None)
        else:
            display = PLATFORM_SPECS[platform_id].display
            current = PLATFORM_SPECS[host.platform].display
            row.update(
                status="BLOCKED",
                hostSystem=host.sys_platform,
                reason=f"requires a native {display} host; current host is {current}",
            )
        rows.append(row)
    return rows


def process_launch_options(host: HostSpec) -> dict:
    if host.platform == "windows":
        return {
            "start_new_session": False,
            "creationflags": getattr(subprocess, "CREATE_NO_WINDOW", 0),
        }
    return {"start_new_session": True, "creationflags": 0}


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def normalize_text(text: str) -> str:
    return text.replace("\r\n", "\n").replace("\r", "\n")


def detect_binary_format(path: Path) -> str:
    with path.open("rb") as stream:
        head = stream.read(64)
    if head.startswith(b"\x7fELF"):
        return "ELF"
    if head.startswith(b"MZ"):
        if len(head) < 0x40:
            raise RunnerError("truncated PE header")
        offset = int.from_bytes(head[0x3C:0x40], "little")
        with path.open("rb") as stream:
            stream.seek(offset)
            signature = stream.read(4)
        if signature != b"PE\0\0":
            raise RunnerError("invalid PE signature")
        return "PE"
    if len(head) >= 4 and head[:4] in (
        b"\xcf\xfa\xed\xfe",
        b"\xfe\xed\xfa\xcf",
        b"\xce\xfa\xed\xfe",
        b"\xfe\xed\xfa\xce",
    ):
        return "Mach-O"
    if head[:4] in (b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca"):
        raise RunnerError("universal Mach-O binaries are not supported; pass a thin host binary")
    raise RunnerError("unrecognized binary format; expected ELF, PE or Mach-O")


def absolute_path(value: str | Path) -> Path:
    return Path(os.path.normpath(os.path.abspath(os.path.expanduser(str(value)))))


def resolve_binary(value: Path, host: HostSpec) -> Path:
    path = absolute_path(value)
    if not path.is_file():
        raise RunnerError(f"missing binary: {path}")
    if host.platform != "windows" and not os.access(path, os.X_OK):
        raise RunnerError(f"binary is not executable: {path}")
    detected = detect_binary_format(path)
    if detected != host.binary_format:
        raise RunnerError(
            f"binary format {detected} does not match host {host.platform} ({host.binary_format})"
        )
    return path


def resolve_tool_path(value: str | Path, label: str) -> Path:
    text = str(value)
    candidate = absolute_path(text)
    if candidate.is_file():
        if os.name != "nt" and not os.access(candidate, os.X_OK):
            raise RunnerError(f"{label} is not executable: {candidate}")
        return candidate
    if os.sep not in text and (os.altsep is None or os.altsep not in text):
        found = shutil.which(text)
        if found:
            path = absolute_path(found)
            if path.is_file():
                return path
    raise RunnerError(f"missing {label}: {value}")


def resolve_optional_node(value: str | None) -> Path | None:
    if value is not None:
        return resolve_tool_path(value, "Node executable")
    found = shutil.which("node")
    return absolute_path(found) if found else None


def probe_tool_version(argv: tuple[str, ...] | list[str]) -> str | None:
    try:
        result = subprocess.run(
            [str(part) for part in argv],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=10,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    text = (result.stdout or result.stderr).decode("utf-8", errors="replace").strip()
    lines = [line.strip() for line in normalize_text(text).splitlines() if line.strip()]
    return lines[0] if result.returncode == 0 and lines else None


def tool_report(path: Path, version: str | None) -> dict:
    return {"path": str(path), "version": version}


def stop_process_tree(process, host: HostSpec, metadata: dict | None = None) -> None:
    if process.poll() is not None:
        return
    if host.platform == "windows":
        command = ["taskkill.exe", "/PID", str(process.pid), "/T", "/F"]
        try:
            killed = subprocess.run(
                command,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                timeout=10,
                check=False,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            if metadata is not None:
                metadata["treeKill"] = {
                    "argv": command,
                    "exit": killed.returncode,
                    "output": (killed.stdout or b"").decode("utf-8", errors="replace"),
                }
        except (OSError, subprocess.SubprocessError) as error:
            if metadata is not None:
                metadata["treeKillError"] = str(error)
    else:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except (ProcessLookupError, OSError):
            pass
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=10)


def run_bounded(
    plan: CheckPlan,
    log_dir: Path,
    host: HostSpec,
    timeout: float,
    max_log_bytes: int,
    env: dict[str, str],
    log_name: str | None = None,
) -> dict:
    log_dir.mkdir(parents=True, exist_ok=True)
    stem = log_name or plan.id
    stdout_path = log_dir / f"{stem}.stdout.log"
    stderr_path = log_dir / f"{stem}.stderr.log"
    stdout_path.write_bytes(b"")
    stderr_path.write_bytes(b"")
    argv = [str(part) for part in plan.argv]
    started = time.monotonic()
    record = {
        "id": plan.id,
        "kind": plan.kind,
        "description": plan.description,
        "argv": argv,
        "cwd": str(plan.cwd),
        "pid": None,
        "exit": None,
        "timedOut": False,
        "logLimit": False,
        "startedUtc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "elapsedSeconds": None,
        "stdoutArtifact": f"logs/{stdout_path.name}",
        "stderrArtifact": f"logs/{stderr_path.name}",
        "errors": [],
    }
    launch_options = process_launch_options(host)
    with stdout_path.open("wb") as stdout_file, stderr_path.open("wb") as stderr_file:
        try:
            process = subprocess.Popen(
                argv,
                cwd=str(plan.cwd),
                stdin=subprocess.DEVNULL,
                stdout=stdout_file,
                stderr=stderr_file,
                env=env,
                shell=False,
                **launch_options,
            )
        except OSError as error:
            record["launchError"] = str(error)
            record["errors"].append(f"launch failed: {error}")
            process = None
        if process is not None:
            record["pid"] = process.pid
            try:
                while process.poll() is None:
                    if time.monotonic() - started > timeout:
                        record["timedOut"] = True
                        record["errors"].append(f"timed out after {timeout:g}s")
                        stop_process_tree(process, host, record)
                        break
                    if (
                        stdout_path.stat().st_size > max_log_bytes
                        or stderr_path.stat().st_size > max_log_bytes
                    ):
                        record["logLimit"] = True
                        record["errors"].append(f"log exceeded {max_log_bytes} bytes")
                        stop_process_tree(process, host, record)
                        break
                    time.sleep(POLL_SECONDS)
            finally:
                if process.poll() is None:
                    stop_process_tree(process, host, record)
                code = process.poll()
                if code is None:
                    try:
                        code = process.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        code = process.wait(timeout=10)
                record["exit"] = code
    record["elapsedSeconds"] = round(time.monotonic() - started, 4)
    for stream, path in (("stdout", stdout_path), ("stderr", stderr_path)):
        if not path.is_file():
            continue
        size = path.stat().st_size
        if size > max_log_bytes and not record["logLimit"]:
            record["logLimit"] = True
            record["errors"].append(f"{stream} log exceeded {max_log_bytes} bytes")
        with path.open("rb") as stream_file:
            head = stream_file.read(MAX_LOG_CAP)
            stream_file.seek(max(0, size - EXCERPT_CHARS))
            tail = stream_file.read(EXCERPT_CHARS)
        record[f"{stream}Bytes"] = size
        record[f"{stream}Sha256"] = sha256_file(path)
        record[f"{stream}Excerpt"] = normalize_text(tail.decode("utf-8", errors="replace"))
        record[f"_{stream}Text"] = normalize_text(head.decode("utf-8", errors="replace"))
    return record


def inspect_pdf(path: Path) -> tuple[dict, list[str]]:
    if not path.is_file():
        return {"present": False}, [f"compile did not write {path.name}"]
    data = path.read_bytes()
    errors = []
    if not data:
        errors.append("compile output is empty")
    if not data.startswith(b"%PDF-"):
        errors.append("compile output does not start with %PDF-")
    if not data.rstrip().endswith(b"%%EOF"):
        errors.append("compile output does not end with %%EOF")
    info = {
        "present": True,
        "bytes": len(data),
        "sha256": sha256_bytes(data),
        "header": "%PDF-" if data.startswith(b"%PDF-") else None,
        "trailer": "%%EOF" if data.rstrip().endswith(b"%%EOF") else None,
    }
    return info, errors


def validate_basic(plan: CheckPlan, record: dict) -> dict:
    errors = record.setdefault("errors", [])
    if not record.get("launchError") and not record.get("timedOut") and not record.get("logLimit"):
        stdout = normalize_text(record.get("_stdoutText", ""))
        stderr = normalize_text(record.get("_stderrText", ""))
        combined = stdout + ("\n" if stdout and stderr else "") + stderr
        if plan.expect_exit == "nonzero":
            if record.get("exit") in (None, 0):
                errors.append(f"expected nonzero exit, got {record.get('exit')}")
        elif record.get("exit") != plan.expect_exit:
            errors.append(f"expected exit {plan.expect_exit}, got {record.get('exit')}")
        for token in plan.stdout_contains:
            if normalize_text(token) not in stdout:
                errors.append(f"stdout missing {token!r}")
        for token in plan.stderr_contains:
            if normalize_text(token) not in stderr:
                errors.append(f"stderr missing {token!r}")
        for token in plan.combined_contains:
            if normalize_text(token) not in combined:
                errors.append(f"output missing {token!r}")
        if plan.stdout_regex and not re.search(plan.stdout_regex, stdout):
            errors.append(f"stdout does not match {plan.stdout_regex!r}")
        if plan.special == "version":
            text = stdout.strip()
            match = re.fullmatch(r"latech (" + SEMVER_PATTERN + r")", text)
            if match is None:
                errors.append(f"unexpected --version output {text!r}")
            else:
                record["observations"] = {"version": match.group(1)}
        elif plan.special == "unittest":
            if not re.search(r"(?m)^Ran [1-9]\d* tests? in [0-9.]+s$", combined):
                errors.append("unittest output is missing a positive test count")
            if not re.search(r"(?m)^OK(?: \(.*\))?$", combined):
                errors.append("unittest output is missing OK")
    record["status"] = "FAIL" if errors else "PASS"
    return record


def skip_record(plan: CheckPlan, reason: str) -> dict:
    return {
        "id": plan.id,
        "kind": plan.kind,
        "description": plan.description,
        "argv": [str(part) for part in plan.argv],
        "cwd": str(plan.cwd),
        "status": "SKIP",
        "reason": reason,
        "errors": [],
        "exit": None,
        "timedOut": False,
        "logLimit": False,
    }


def run_simple_check(
    plan: CheckPlan,
    output: Path,
    host: HostSpec,
    timeout: float,
    max_log_bytes: int,
    env: dict[str, str],
    skip_reason: str | None = None,
) -> dict:
    if skip_reason is not None:
        return skip_record(plan, skip_reason)
    record = run_bounded(plan, output / "logs", host, timeout, max_log_bytes, env)
    return validate_basic(plan, record)


def run_compile_check(
    plan: CheckPlan,
    output: Path,
    host: HostSpec,
    timeout: float,
    max_log_bytes: int,
    env: dict[str, str],
) -> dict:
    artifacts = output / "artifacts"
    artifacts.mkdir(parents=True, exist_ok=True)
    attempts = []
    outputs = []
    errors: list[str] = []
    for label in ("first", "repeat"):
        out_path = artifacts / f"project-{label}.pdf"
        out_path.unlink(missing_ok=True)
        attempt_plan = CheckPlan(
            id=plan.id,
            kind=plan.kind,
            description=plan.description,
            argv=(plan.argv[0], "compile", str(plan.fixture), "-o", str(out_path)),
            cwd=plan.cwd,
        )
        attempt = run_bounded(
            attempt_plan,
            output / "logs",
            host,
            timeout,
            max_log_bytes,
            env,
            log_name=f"{plan.id}-{label}",
        )
        if not attempt.get("launchError") and not attempt.get("timedOut") and not attempt.get("logLimit"):
            stdout = normalize_text(attempt.get("_stdoutText", ""))
            if attempt.get("exit") != 0:
                attempt["errors"].append(f"{label} compile exited {attempt.get('exit')}")
            else:
                if not re.search(r"(?m)^Compiled [1-9]\d* page\(s\) to .+", stdout):
                    attempt["errors"].append("compile stdout missing compiled page and output line")
                info, pdf_errors = inspect_pdf(out_path)
                attempt["errors"].extend(pdf_errors)
                info["artifact"] = f"artifacts/{out_path.name}"
                outputs.append(info)
        attempt["status"] = "FAIL" if attempt["errors"] else "PASS"
        errors.extend(f"{label}: {error}" for error in attempt["errors"])
        attempts.append(attempt)
    first = attempts[0]
    deterministic = False
    if len(outputs) == 2:
        deterministic = outputs[0]["sha256"] == outputs[1]["sha256"]
        if not deterministic:
            errors.append("compile outputs differ between runs")
    record = {
        "id": plan.id,
        "kind": plan.kind,
        "description": plan.description,
        "argv": first["argv"],
        "cwd": str(plan.cwd),
        "status": "FAIL" if errors else "PASS",
        "errors": errors,
        "exit": first.get("exit"),
        "timedOut": any(attempt.get("timedOut") for attempt in attempts),
        "logLimit": any(attempt.get("logLimit") for attempt in attempts),
        "elapsedSeconds": round(sum(attempt.get("elapsedSeconds") or 0 for attempt in attempts), 4),
        "stdoutArtifact": first.get("stdoutArtifact"),
        "stderrArtifact": first.get("stderrArtifact"),
        "attempts": attempts,
        "observations": {
            "fixture": plan.fixture,
            "deterministic": deterministic,
            "outputs": outputs,
        },
    }
    return record


def build_check_plans(
    host: HostSpec,
    root: Path,
    binary: Path,
    python: Path,
    node: Path | None,
) -> list[CheckPlan]:
    web_script = str(root / "scripts/web.mjs")
    node_command = str(node) if node is not None else "node"
    python_command = str(python)
    plans = [
        CheckPlan(
            "cli.version",
            "cli",
            "explicit binary reports a semantic version",
            (str(binary), "--version"),
            root,
            special="version",
        ),
        CheckPlan(
            "cli.help",
            "cli",
            "explicit binary prints usage",
            (str(binary), "--help"),
            root,
            stdout_contains=("Latech:", "Usage:", "latech compile"),
        ),
        CheckPlan(
            "cli.compile",
            "cli",
            "compile the example project twice and validate deterministic PDF output",
            (str(binary), "compile"),
            root,
            special="compile",
            fixture=str(root / "examples/project/main.tex"),
        ),
        CheckPlan(
            "cli.check-reject",
            "cli",
            "check reports a malformed source diagnostic and nonzero exit",
            (str(binary), "check", str(root / "examples/broken.tex")),
            root,
            expect_exit="nonzero",
            stdout_regex=r"broken\.tex:3:14: Error L0002:",
        ),
        CheckPlan(
            "node.web-help",
            "node",
            "web.mjs prints build and serve usage",
            (node_command, web_script, "--help"),
            root,
            stdout_contains=(
                "node scripts/web.mjs build [all|workbench|fast]",
                "node scripts/web.mjs serve [port]",
            ),
        ),
        CheckPlan(
            "node.web-invalid",
            "node",
            "web.mjs rejects an invalid command with usage on stderr",
            (node_command, web_script, "invalid"),
            root,
            expect_exit="nonzero",
            stderr_contains=(
                "node scripts/web.mjs build [all|workbench|fast]",
                "node scripts/web.mjs serve [port]",
            ),
        ),
        CheckPlan(
            "python.memory-selftest",
            "python",
            "memory checker platform contracts pass under unittest",
            (python_command, str(root / "scripts/test_check_memory.py"), "-v"),
            root,
            special="unittest",
        ),
        CheckPlan(
            "python.trip-selftest",
            "python",
            "TRIP transcript filter and diff self-test passes",
            (python_command, str(root / "scripts/check-trip.py"), "--self-test"),
            root,
            stdout_contains=("check-trip self-test: PASS",),
        ),
        CheckPlan(
            "python.allocations-selftest",
            "python",
            "allocation checker contract tests pass under unittest",
            (python_command, str(root / "scripts/test_check_allocations.py"), "-v"),
            root,
            special="unittest",
        ),
        CheckPlan(
            "python.check-allocations-help",
            "python",
            "allocation checker exposes observer, budget and restored-build options",
            (python_command, str(root / "scripts/check-allocations.py"), "--help"),
            root,
            stdout_contains=("--binary", "--format", "--texlive-root", "--requests", "--bytes"),
        ),
        CheckPlan(
            "python.check-memory-help",
            "python",
            "memory checker exposes platform budget CLI arguments",
            (python_command, str(root / "scripts/check-memory.py"), "--help"),
            root,
            stdout_contains=("--binary", "--rss-mib", "--commit-mib", "--format"),
        ),
        CheckPlan(
            "python.package-release-selftest",
            "python",
            "release packager archive and manifest self-tests pass under unittest",
            (python_command, str(root / "scripts/test_package_release.py"), "-v"),
            root,
            special="unittest",
        ),
        CheckPlan(
            "python.package-release-help",
            "python",
            "release packager exposes explicit target CLI arguments",
            (python_command, str(root / "scripts/package-release.py"), "--help"),
            root,
            stdout_contains=("--binary", "--version", "--target", "--output"),
        ),
        CheckPlan(
            "python.document-matrix-selftest",
            "python",
            "document matrix manifest and comparison self-tests pass under unittest",
            (python_command, str(root / "scripts/verify_document_matrix.py"), "-v"),
            root,
            special="unittest",
        ),
        CheckPlan(
            "python.document-matrix-help",
            "python",
            "document matrix exposes explicit binary and reference CLI arguments",
            (python_command, str(root / "scripts/check-document-matrix.py"), "--help"),
            root,
            stdout_contains=("--binary", "--reference-bin", "--strict"),
        ),
    ]
    return plans


def sanitize(value):
    if isinstance(value, dict):
        return {key: sanitize(item) for key, item in value.items() if not key.startswith("_")}
    if isinstance(value, list):
        return [sanitize(item) for item in value]
    return value


def summarize_results(results: list[dict], host: HostSpec, platforms: list[dict]) -> dict:
    passed = sum(1 for result in results if result["status"] == "PASS")
    failed = sum(1 for result in results if result["status"] == "FAIL")
    skipped = sum(1 for result in results if result["status"] == "SKIP")
    total = len(results)
    host_checks_passed = total > 0 and passed == total and failed == 0 and skipped == 0
    if host_checks_passed:
        result = "PASS_HOST_CHECKS"
    elif failed:
        result = "FAIL"
    else:
        result = "INCOMPLETE"
    return {
        "result": result,
        "host": host.platform,
        "total": total,
        "passed": passed,
        "failed": failed,
        "skipped": skipped,
        "hostChecksPassed": host_checks_passed,
        "verifiedHosts": [host.platform] if host_checks_passed else [],
        "blockedHosts": [row["platform"] for row in platforms if row["status"] == "BLOCKED"],
    }


def build_report(
    host: HostSpec,
    tools: dict,
    platforms: list[dict],
    results: list[dict],
    bounds: dict,
    error: str | None = None,
) -> dict:
    sanitized_platforms = sanitize(platforms)
    summary = summarize_results(results, host, sanitized_platforms)
    for row in sanitized_platforms:
        if row["platform"] == host.platform:
            row["verified"] = summary["hostChecksPassed"]
        else:
            row["verified"] = False
    if error is not None:
        summary["result"] = "ERROR"
        summary["hostChecksPassed"] = False
        summary["verifiedHosts"] = []
        summary["error"] = error
        for row in sanitized_platforms:
            row["verified"] = False
    report = {
        "schemaVersion": 1,
        "bounds": bounds,
        "host": {
            "platform": host.platform,
            "sysPlatform": host.sys_platform,
            "osName": host.os_name,
            "architecture": host.architecture,
            "machine": host.raw_machine,
            "release": host.release,
            "target": host.target,
            "executableSuffix": host.executable_suffix,
            "pathSeparator": host.path_separator,
            "pathModule": "ntpath" if host.platform == "windows" else "posixpath",
            "archiveFormat": host.archive_format,
            "binaryFormat": host.binary_format,
            "pythonVersion": platform.python_version(),
            "platformString": platform.platform(),
        },
        "tools": sanitize(tools),
        "platforms": sanitized_platforms,
        "checks": sanitize(results),
        "summary": summary,
    }
    if error is not None:
        report["error"] = error
    return report


def format_summary(report: dict) -> str:
    host = report["host"]
    binary = report["tools"]["binary"]
    python = report["tools"]["python"]
    node = report["tools"]["node"]
    lines = [
        f"host: {host['platform']} {host['architecture']} ({host['target']}), "
        f"sys.platform={host['sysPlatform']}, pathSeparator={host['pathSeparator']!r}, "
        f"executableSuffix={host['executableSuffix']!r}",
        f"binary: {binary['path']} sha256={binary['sha256']} format={binary['format']} "
        f"version={binary.get('version') or 'unknown'}",
        f"python: {python['path']} version={python.get('version') or 'unknown'}",
        f"node: {node['path'] if node.get('available') else 'unavailable'} "
        f"version={node.get('version') or 'unknown'}",
    ]
    for check in report["checks"]:
        suffix = ""
        if check["status"] == "SKIP" and check.get("reason"):
            suffix = f" ({check['reason']})"
        lines.append(f"{check['status']} {check['id']} [{check['kind']}]{suffix}")
        for error in check.get("errors", [])[:3]:
            lines.append(f"  error: {error}")
        if len(check.get("errors", [])) > 3:
            lines.append(f"  error: ... {len(check['errors']) - 3} more")
    for row in report["platforms"]:
        status = f"platform {row['platform']}: {row['status']} verified={'true' if row.get('verified') else 'false'}"
        if row.get("reason"):
            status += f" ({row['reason']})"
        lines.append(status)
    summary = report["summary"]
    lines.append(
        "summary: result={result} total={total} passed={passed} failed={failed} skipped={skipped} "
        "hostChecksPassed={hostChecksPassed}".format(**summary)
    )
    if summary.get("blockedHosts"):
        lines.append("native hosts not run: " + ", ".join(summary["blockedHosts"]))
    if report.get("error"):
        lines.append(f"error: {report['error']}")
    return "\n".join(lines) + "\n"


def exit_code_for_report(report: dict) -> int:
    return 0 if report["summary"]["result"] == "PASS_HOST_CHECKS" else 1


def build_check_environment(binary: Path) -> dict[str, str]:
    env = dict(os.environ)
    env.update({
        "LC_ALL": "C",
        "LANG": "C",
        "PYTHONDONTWRITEBYTECODE": "1",
        "LATECH_RELEASE_BINARY": str(binary),
    })
    return env


def run(args: argparse.Namespace) -> int:
    if not math.isfinite(args.timeout) or not 0 < args.timeout <= MAX_TIMEOUT:
        raise CheckError(f"--timeout must be in (0, {MAX_TIMEOUT:g}]")
    if not 0 < args.max_log_bytes <= MAX_LOG_CAP:
        raise CheckError(f"--max-log-bytes must be in 1..{MAX_LOG_CAP}")
    output = args.output.expanduser().resolve()
    examples = (ROOT / "examples").resolve()
    if output == examples or examples in output.parents:
        raise CheckError("keep regression artifacts outside examples")
    if output.exists() and not output.is_dir():
        raise CheckError(f"output path is not a directory: {output}")
    try:
        output.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        raise CheckError(f"cannot create output directory {output}: {error}") from error
    host = detect_host()
    binary = resolve_binary(args.binary, host)
    binary_sha = sha256_file(binary)
    python = resolve_tool_path(args.python, "Python executable")
    node = resolve_optional_node(args.node)
    for relative in REQUIRED_INPUTS:
        path = ROOT / relative
        if not path.is_file():
            raise CheckError(f"missing input file: {path}")
    binary_version = probe_tool_version((str(binary), "--version"))
    python_version = probe_tool_version((str(python), "--version"))
    node_version = probe_tool_version((str(node), "--version")) if node is not None else None
    tools = {
        "binary": {
            "path": str(binary),
            "sha256": binary_sha,
            "bytes": binary.stat().st_size,
            "format": host.binary_format,
            "target": host.target,
            "version": binary_version,
        },
        "python": {
            **tool_report(python, python_version),
            "implementation": platform.python_implementation(),
            "runtimeVersion": platform.python_version(),
        },
        "node": {
            "available": node is not None,
            "path": str(node) if node is not None else None,
            "version": node_version,
            "argv0": args.node or "node",
            "reason": None if node is not None else "Node executable not found; pass --node <executable>",
        },
    }
    platforms = build_platform_coverage(host)
    plans = build_check_plans(host, ROOT, binary, python, node)
    skip_reason = None if node is not None else "Node executable not found; pass --node <executable>"
    env = build_check_environment(binary)
    results = []
    for plan in plans:
        if plan.special == "compile":
            result = run_compile_check(plan, output, host, args.timeout, args.max_log_bytes, env)
        else:
            result = run_simple_check(
                plan,
                output,
                host,
                args.timeout,
                args.max_log_bytes,
                env,
                skip_reason if plan.kind == "node" else None,
            )
        results.append(result)
        print(f"{result['status']} {result['id']}", flush=True)
    error = None
    if sha256_file(binary) != binary_sha:
        error = "binary changed during the run"
    for result in results:
        if result["id"] == "cli.version" and result.get("observations", {}).get("version"):
            tools["binary"]["version"] = result["observations"]["version"]
            break
    report = build_report(
        host,
        tools,
        platforms,
        results,
        {"perProcessTimeoutSeconds": args.timeout, "maxLogBytes": args.max_log_bytes},
        error=error,
    )
    summary_text = format_summary(report)
    (output / "report.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (output / "summary.txt").write_text(summary_text, encoding="utf-8")
    sys.stdout.write(summary_text)
    return exit_code_for_report(report)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path, help="explicit prebuilt latech executable")
    parser.add_argument("--python", default=sys.executable, help="Python executable for Python checks")
    parser.add_argument("--node", default=None, help="explicit Node executable; otherwise node is found on PATH")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT,
                        help=f"per-process timeout in seconds, at most {MAX_TIMEOUT:g}")
    parser.add_argument("--max-log-bytes", type=int, default=DEFAULT_MAX_LOG,
                        help=f"per-stream log cap in bytes, at most {MAX_LOG_CAP}")
    parser.add_argument("--output", type=Path, default=ROOT / "target/cross-platform",
                        help="report, logs and compile artifacts directory")
    args = parser.parse_args(argv)
    try:
        return run(args)
    except (RunnerError, CheckError) as error:
        print(f"check-cross-platform: error: {error}", file=sys.stderr)
        return 2
    except OSError as error:
        print(f"check-cross-platform: error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())

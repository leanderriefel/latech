#!/usr/bin/env python3
"""Check peak memory of serial native PDF jobs. Keep each project, log and output.

Default: bundled compile examples. Supply --format and --texlive-root together
for restored article and book builds. Format capture is outside this measurement.
Windows defaults cover working set and private commit; Linux (GNU time) defaults
cover peak RSS. macOS (BSD time) requires an explicit --rss-mib. Limits apply to
each process after it finishes.
"""
import argparse
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = sys.platform == "win32"
MIB = 1024 * 1024
COMPILE = {"project": 2, "kernel": 1, "boxes": 1, "execution": 1, "expansion": 1,
           "splitting": 1, "measurements": 1}
RESTORE = {"main": 1, "book": 13}
STREAMS = {
    "execution": ("execution-journal.txt",
                  b"Package journal: an expanded token list.\nCase table: uppercase a maps to 65.\n"),
    "expansion": ("expansion-generated.tex", b"\\def\\GeneratedText{the rewritten source snapshot}\n"),
}
# Allow 25% above the observed release peaks, rounded up to whole MiB.
DEFAULT_BUDGETS = {
    "win32": {
        "compile": {"peakWorkingSetBytes": 10, "peakPrivateCommitBytes": 3},
        "restore": {"peakWorkingSetBytes": 264, "peakPrivateCommitBytes": 264},
    },
    "linux": {
        "compile": {"peakRssBytes": 12},
        "restore": {"peakRssBytes": 101},
    },
}


def selected_limits(os_name, restored, rss_mib=None, commit_mib=None):
    profile = "restore" if restored else "compile"
    defaults = DEFAULT_BUDGETS.get(os_name, {}).get(profile, {})
    if os_name == "win32":
        return {
            "peakWorkingSetBytes": (rss_mib or defaults["peakWorkingSetBytes"]) * MIB,
            "peakPrivateCommitBytes": (commit_mib or defaults["peakPrivateCommitBytes"]) * MIB,
        }
    if commit_mib:
        raise ValueError("supply --rss-mib only, private commit is unavailable on this OS")
    rss = rss_mib or defaults.get("peakRssBytes")
    if not rss:
        raise ValueError("supply --rss-mib only, private commit is unavailable on this OS")
    return {"peakRssBytes": rss * MIB}


def sha(path):
    with path.open("rb") as file:
        digest = hashlib.sha256()
        for block in iter(lambda: file.read(MIB), b""):
            digest.update(block)
        return digest.hexdigest()


def windows_peaks(process):
    from ctypes import wintypes

    class ProcessMemoryCounters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (name, ctypes.c_size_t) for name in (
                "peak_working_set", "working_set", "peak_paged", "paged",
                "peak_nonpaged", "nonpaged", "pagefile", "peak_pagefile",
            )
        ]

    query = ctypes.WinDLL("kernel32", use_last_error=True).K32GetProcessMemoryInfo
    query.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessMemoryCounters), wintypes.DWORD]
    query.restype = wintypes.BOOL
    counters = ProcessMemoryCounters()
    # Keep the original process handle open across wait, including for very short jobs.
    if not query(int(process._handle), ctypes.byref(counters), ctypes.sizeof(counters)):
        raise ctypes.WinError(ctypes.get_last_error())
    return {"peakWorkingSetBytes": counters.peak_working_set,
            "peakPrivateCommitBytes": counters.peak_pagefile}


def measure(command, directory, timeout, sample):
    # On Linux wait4 after a Python fork can include the interpreter's pre-exec RSS.
    if sys.platform == "linux":
        command = ["/usr/bin/time", "-q", "-f", "%M", "-o", "rss-kib.txt", *command]
    elif sys.platform == "darwin":
        command = ["/usr/bin/time", "-l", *command]
    sample["command"] = list(map(str, command))
    stderr = directory / "stderr.log"
    with (directory / "stdout.log").open("wb") as out, stderr.open("wb") as err:
        with subprocess.Popen(command, cwd=directory, stdout=out, stderr=err,
                              stdin=subprocess.DEVNULL, env=dict(os.environ, LC_ALL="C"),
                              start_new_session=not WINDOWS,
                              creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS if WINDOWS else 0) as child:
            sample["pid" if WINDOWS else "timePid"] = child.pid
            try:
                sample["exit"] = child.wait(timeout)
            except BaseException:
                if WINDOWS:
                    child.kill()
                else:
                    try:
                        os.killpg(child.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                sample["exit"] = child.wait()
                raise
            if WINDOWS:
                sample.update(windows_peaks(child))
    if sys.platform == "linux":
        sample["peakRssBytes"] = int((directory / "rss-kib.txt").read_text()) * 1024
    elif sys.platform == "darwin":
        matches = re.findall(rb"(?m)^\s*(\d+)\s+maximum resident set size\s*$", stderr.read_bytes())
        if len(matches) != 1:
            raise ValueError("missing or ambiguous macOS peak RSS")
        sample["peakRssBytes"] = int(matches[0])


def run(args, directory, sample, baseline, limits):
    name = sample["job"]
    pages = (RESTORE if args.format else COMPILE)[name]
    target = directory / "target"
    target.mkdir(parents=True)
    source = directory / "examples"
    if args.format:
        source.mkdir()
        main = source / f"{name}.tex"
        shutil.copyfile(ROOT / "examples/source-latex" / main.name, main)
        command = ["build", main, "--format", args.format, "--texlive-root", args.texlive_root]
        expected = f"Wrote result.pdf ({pages} {'page' if pages == 1 else 'pages'}, 2 passes)."
    else:
        main = source / name / "main.tex"
        shutil.copytree(ROOT / "examples" / name, main.parent,
                        ignore=shutil.ignore_patterns("*.pdf", "*.aux", "*.log"))
        command = ["compile", main]
        expected = f"Compiled {pages} page(s) to result.pdf ("
    sample["inputs"] = {str(p.relative_to(directory)): sha(p) for p in sorted(source.rglob("*")) if p.is_file()}
    measure([args.binary, *command, "-o", "result.pdf"], directory, args.timeout, sample)
    errors = sample["errors"]
    for key, limit in limits.items():
        if not 0 < sample[key] <= limit:
            errors.append(f"{key}={sample[key]} outside 1..{limit}")
    if sample["exit"]:
        errors.append(f"compiler or measurement failed with exit {sample['exit']}")
        return
    pdf = (directory / "result.pdf").read_bytes()
    sample["pdfSha256"] = hashlib.sha256(pdf).hexdigest()
    if not (pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")
            and expected.encode() in (directory / "stdout.log").read_bytes()):
        errors.append("invalid PDF or unexpected page/pass count")
    if name in STREAMS:
        path, content = STREAMS[name]
        if (target / path).read_bytes() != content:
            errors.append(f"unexpected {path}")
    identity = (sample["inputs"], sample["pdfSha256"])
    if baseline.setdefault(name, identity) != identity:
        errors.append("input or PDF differs from the first run")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release" / ("latech.exe" if WINDOWS else "latech"))
    parser.add_argument("--format", type=Path, help="existing stock pdflatex .ltf snapshot")
    parser.add_argument("--texlive-root", type=Path)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--timeout", type=float, default=30, help="seconds per process")
    parser.add_argument("--rss-mib", type=int, help="peak resident memory (Windows working set)")
    parser.add_argument("--commit-mib", type=int, help="peak private commit (Windows only)")
    parser.add_argument("--output", type=Path, default=ROOT / "target/memory")
    args = parser.parse_args(argv)
    if bool(args.format) != bool(args.texlive_root):
        parser.error("supply --format and --texlive-root together")
    if sys.platform not in {"win32", "linux", "darwin"}:
        parser.error("unsupported peak memory counters on this OS")
    if args.runs < 2 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("at least two runs and a finite positive timeout are required")
    if any(n is not None and n <= 0 for n in (args.rss_mib, args.commit_mib)):
        parser.error("budgets must be positive MiB")
    try:
        limits = selected_limits(sys.platform, bool(args.format), args.rss_mib, args.commit_mib)
    except ValueError as error:
        parser.error(str(error))

    if (ROOT / "examples").resolve() in (args.output.resolve(), *args.output.resolve().parents):
        parser.error("keep measurement artifacts outside examples")
    args.output.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(dir=args.output.resolve()))
    print(f"Memory report and artifacts in {directory}", flush=True)
    jobs = RESTORE if args.format else COMPILE
    baseline = {}
    report = {"platform": platform.platform(), "architecture": platform.machine(), "runs": args.runs, "timeout": args.timeout,
              "profile": "build --format" if args.format else "compile", "limits": limits,
              "complete": False, "passed": False, "samples": []}
    path = directory / "report.json"
    try:
        args.binary = args.binary.resolve()
        report["binary"] = str(args.binary)
        report["binarySha256"] = sha(args.binary)
        if args.format:
            args.format = args.format.resolve()
            args.texlive_root = args.texlive_root.resolve()
            report["formatSha256"] = sha(args.format)
            report["indexes"] = {name: sha(args.texlive_root / name / "ls-R")
                                 for name in ("texmf-var", "texmf-dist")}
        for i in range(1, args.runs + 1):
            for name in jobs:
                sample = {"job": name, "run": i, "errors": []}
                report["samples"].append(sample)
                try:
                    run(args, directory / f"{i}-{name}", sample, baseline, limits)
                except subprocess.TimeoutExpired as error:
                    sample["errors"].append(str(error))
                    print(error, file=sys.stderr)
                    return 1
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    sample["errors"].append(str(error))
                print(i, name, {k: sample.get(k) for k in limits}, sample["errors"] or "OK", flush=True)
                path.write_text(json.dumps(report, indent=2), encoding="utf-8")
        if sha(args.binary) != report["binarySha256"] or (args.format and sha(args.format) != report["formatSha256"]):
            raise ValueError("compiler or saved format changed during the run")
        report["complete"] = True
        report["passed"] = not any(s["errors"] for s in report["samples"])
    except (OSError, ValueError) as error:
        report["error"] = str(error)
        print(error, file=sys.stderr)
    finally:
        path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())

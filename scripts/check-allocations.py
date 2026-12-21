#!/usr/bin/env python3
"""Check Rust allocation totals of repeated serial native CLI jobs.

Default: bundled compile examples run through the audited observer. Supply
--format and --texlive-root together for restored article and book builds.
The observer reports cumulative allocation requests and requested bytes from
Rust's global allocator; it does not measure live or peak memory. Disk caches
are disabled for each job so counts do not depend on host cache state. Linux
defaults are calibrated; other platforms accept explicit --requests and --bytes.
"""
import argparse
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
REPORT_NAME = "allocation-report.txt"
COMPILE = {"project": 2, "kernel": 1, "boxes": 1, "execution": 1, "expansion": 1,
           "splitting": 1, "measurements": 1}
RESTORE = {"main": 1, "book": 13}
STREAMS = {
    "execution": ("execution-journal.txt",
                  b"Package journal: an expanded token list.\nCase table: uppercase a maps to 65.\n"),
    "expansion": ("expansion-generated.tex", b"\\def\\GeneratedText{the rewritten source snapshot}\n"),
}
# Allow 5% above observed release maxima, rounded up to 100 requests and 64 KiB.
DEFAULT_BUDGETS = {
    "linux": {
        "compile": {
            "project": {"allocation_requests": 9400, "requested_bytes": 3211264},
            "kernel": {"allocation_requests": 10000, "requested_bytes": 3604480},
            "boxes": {"allocation_requests": 8200, "requested_bytes": 4128768},
            "execution": {"allocation_requests": 8700, "requested_bytes": 3145728},
            "expansion": {"allocation_requests": 8600, "requested_bytes": 3080192},
            "splitting": {"allocation_requests": 7700, "requested_bytes": 3276800},
            "measurements": {"allocation_requests": 7100, "requested_bytes": 2359296},
        },
        "restore": {
            "main": {"allocation_requests": 333600, "requested_bytes": 157548544},
            "book": {"allocation_requests": 534300, "requested_bytes": 235274240},
        },
    },
}


def selected_limits(os_name, restored, job, requests=None, bytes_limit=None):
    profile = "restore" if restored else "compile"
    defaults = DEFAULT_BUDGETS.get(os_name, {}).get(profile, {}).get(job)
    if defaults is None:
        if requests is None or bytes_limit is None:
            raise ValueError("supply both --requests and --bytes on this OS/profile")
    else:
        requests = requests if requests is not None else defaults["allocation_requests"]
        bytes_limit = bytes_limit if bytes_limit is not None else defaults["requested_bytes"]
    return {"allocation_requests": requests, "requested_bytes": bytes_limit}


def sha(path):
    with path.open("rb") as file:
        digest = hashlib.sha256()
        for block in iter(lambda: file.read(MIB), b""):
            digest.update(block)
        return digest.hexdigest()


def parse_report(path):
    if not path.is_file():
        raise ValueError("missing allocation report")
    text = path.read_text(encoding="utf-8")
    if not text.endswith("\n"):
        raise ValueError("allocation report lacks final newline")
    fields = {}
    for line in text.splitlines():
        key, separator, value = line.partition("=")
        if not separator or not re.fullmatch(r"[0-9]+", value) or key in fields:
            raise ValueError("malformed allocation report")
        fields[key] = int(value)
    if set(fields) != {"allocation_requests", "requested_bytes"}:
        raise ValueError("incomplete allocation report")
    return fields


def job_environment(report):
    env = dict(os.environ)
    env["LC_ALL"] = "C"
    env["LATECH_CACHE_DIR"] = ""
    env["LATECH_ALLOCATION_REPORT"] = str(report)
    for name in ("LATECH_BUILD_CACHE", "LATECH_TIMINGS", "LATECH_TEXLIVE_ROOT"):
        env.pop(name, None)
    return env


def measure(command, directory, timeout, sample):
    env = job_environment(directory / REPORT_NAME)
    sample["command"] = list(map(str, command))
    stderr = directory / "stderr.log"
    with (directory / "stdout.log").open("wb") as out, stderr.open("wb") as err:
        with subprocess.Popen(command, cwd=directory, stdout=out, stderr=err,
                              stdin=subprocess.DEVNULL, env=env,
                              start_new_session=not WINDOWS,
                              creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS if WINDOWS else 0) as child:
            sample["pid" if WINDOWS else "processPid"] = child.pid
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


def run(args, directory, sample, baseline, baseline_counts, limits):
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
    try:
        counts = parse_report(directory / REPORT_NAME)
    except (OSError, UnicodeError, ValueError) as error:
        sample["errors"].append(f"allocation report: {error}")
    else:
        sample.update(counts)
        for key, limit in limits.items():
            if not 0 < sample[key] <= limit:
                sample["errors"].append(f"{key}={sample[key]} outside 1..{limit}")
    if sample["exit"]:
        sample["errors"].append(f"compiler or measurement failed with exit {sample['exit']}")
        return
    if "allocation_requests" not in sample:
        return
    pdf = (directory / "result.pdf").read_bytes()
    sample["pdfSha256"] = hashlib.sha256(pdf).hexdigest()
    if not (pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF")
            and expected.encode() in (directory / "stdout.log").read_bytes()):
        sample["errors"].append("invalid PDF or unexpected page/pass count")
    if name in STREAMS:
        path, content = STREAMS[name]
        if (target / path).read_bytes() != content:
            sample["errors"].append(f"unexpected {path}")
    identity = (sample["inputs"], sample["pdfSha256"])
    if baseline.setdefault(name, identity) != identity:
        sample["errors"].append("input or PDF differs from the first run")
    counts = (sample["allocation_requests"], sample["requested_bytes"])
    if baseline_counts.setdefault(name, counts) != counts:
        sample["errors"].append("allocation counts differ from the first run")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path,
                        default=ROOT / "target/release" / ("latech-alloc-observer.exe" if WINDOWS else "latech-alloc-observer"))
    parser.add_argument("--format", type=Path, help="existing stock pdflatex .ltf snapshot")
    parser.add_argument("--texlive-root", type=Path)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--timeout", type=float, default=30, help="seconds per process")
    parser.add_argument("--requests", type=int, help="maximum allocation requests per job")
    parser.add_argument("--bytes", type=int, help="maximum cumulative requested bytes per job")
    parser.add_argument("--output", type=Path, default=ROOT / "target/allocations")
    args = parser.parse_args(argv)
    if bool(args.format) != bool(args.texlive_root):
        parser.error("supply --format and --texlive-root together")
    if sys.platform not in {"win32", "linux", "darwin"}:
        parser.error("unsupported allocation-counter platform")
    if args.runs < 2 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("at least two runs and a finite positive timeout are required")
    if any(n is not None and n <= 0 for n in (args.requests, args.bytes)):
        parser.error("budgets must be positive integers")
    try:
        limits = {name: selected_limits(sys.platform, bool(args.format), name, args.requests, args.bytes)
                  for name in (RESTORE if args.format else COMPILE)}
    except ValueError as error:
        parser.error(str(error))

    if (ROOT / "examples").resolve() in (args.output.resolve(), *args.output.resolve().parents):
        parser.error("keep measurement artifacts outside examples")
    args.output.mkdir(parents=True, exist_ok=True)
    directory = Path(tempfile.mkdtemp(dir=args.output.resolve()))
    print(f"Allocation report and artifacts in {directory}", flush=True)
    jobs = RESTORE if args.format else COMPILE
    baseline = {}
    baseline_counts = {}
    report = {"platform": platform.platform(), "architecture": platform.machine(), "runs": args.runs,
              "timeout": args.timeout, "profile": "build --format" if args.format else "compile",
              "limits": limits, "complete": False, "passed": False, "samples": []}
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
                    run(args, directory / f"run-{i:04}-{name}", sample, baseline, baseline_counts, limits[name])
                except subprocess.TimeoutExpired as error:
                    sample["errors"].append(str(error))
                    print(error, file=sys.stderr)
                    return 1
                except (OSError, ValueError, subprocess.SubprocessError) as error:
                    sample["errors"].append(str(error))
                print(i, name, {k: sample.get(k) for k in limits[name]}, sample["errors"] or "OK", flush=True)
                path.write_text(json.dumps(report, indent=2), encoding="utf-8")
        if sha(args.binary) != report["binarySha256"] or (args.format and sha(args.format) != report["formatSha256"]):
            raise ValueError("observer binary or saved format changed during the run")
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

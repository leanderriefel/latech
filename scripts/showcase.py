#!/usr/bin/env python3
"""Measure a local showcase in new directories. Only publish verified PDFs."""

import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import sys
import time

import pymupdf

from showcase_pdf import inspect_pdf

ROOT = Path(__file__).resolve().parents[1]
ENGINES = ("latech", "pdflatex", "xelatex", "lualatex")
# Project sources, expected Latech pages, TeX passes, featured page.
CASES = {
    "charging-curve": (("main.tex", "charging.csv"), 1, 2, 1),
    "charging-slides": (("main.tex",), 5, 2, 3),
    "lost-sample": (("main.tex",), 1, 2, 1),
    "thermal-ring": (("main.tex", "references.bib"), 2, 3, 1),
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def sources(name):
    return {f: (ROOT / "examples" / name / f).read_bytes().replace(b"\r\n", b"\n")
            for f in CASES[name][0]}


def source_hashes(name):
    return {f: digest(b) for f, b in sources(name).items()}


def version(tool):
    raw = subprocess.check_output([tool, "--version"], stderr=subprocess.STDOUT)
    return raw.decode("utf8", "replace").splitlines()[0]


def run(work, engine, tools, project, measured):
    work.mkdir(parents=True)
    inputs = sources(project)
    for name, data in inputs.items():
        (work / name).write_bytes(data)
    _, pages, passes, _ = CASES[project]
    if engine == "latech":
        commands = [[tools[engine], "build", "main.tex", "--texlive-root", tools["tree"]]]
    else:
        latex = [tools[engine], "-no-shell-escape", "-interaction=nonstopmode",
                 "-halt-on-error", "main.tex"]
        commands = [latex]
        for _ in range(passes - 1):
            if "references.bib" in inputs:
                commands.append([tools["bibtex"], "main"])
            commands.append(latex)
    logs = []
    start = time.perf_counter_ns()
    for cmd in commands:
        p = subprocess.run(cmd, cwd=work, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, timeout=300)
        logs.append(p.stdout)
        if p.returncode:
            break
    ms = round((time.perf_counter_ns() - start) / 1e6, 3)
    (work / "console.txt").write_bytes(b"\n".join(logs))
    if p.returncode:
        raise RuntimeError(f"{engine} exited with status {p.returncode} in {work}")
    if engine == "latech":
        log = logs[-1]
        if measured and b"Preparing LaTeX from" in log:
            raise ValueError(f"Latech format cache missed in {work}")
        if (f"{passes} passes).".encode() not in log
                or (b"Running BibTeX in memory" in log) != ("references.bib" in inputs)):
            raise ValueError(f"Unexpected pass schedule in {work}")
    else:
        last = (work / "main.log").read_bytes()
        if any(s in last for s in (b"There were undefined references",
                                   b"There were undefined citations",
                                   b"Rerun to get cross-references right",
                                   b"Label(s) may have changed")):
            raise ValueError(f"Unsettled references in {work}")
    if any((work / f).read_bytes() != b for f, b in inputs.items()):
        raise ValueError(f"Modified source in {work}")
    result = inspect_pdf(work / "main.pdf")
    if engine in ("latech", "pdflatex") and result["pages"] != pages:
        raise ValueError(f"Unexpected page count in {work}")
    print(project, engine, round(ms), "ms", result["pages"], "pages", flush=True)
    return result, ms



def first_use(out, tools):
    """Time one first build with a private empty Latech format cache."""
    cache = out / "empty-cache"
    cache.mkdir()
    old = os.environ.get("LATECH_CACHE_DIR")
    os.environ["LATECH_CACHE_DIR"] = str(cache)
    try:
        job = out / "setup"
        result, ms = run(job, "latech", tools, "charging-curve", False)
        if b"Preparing LaTeX from" not in (job / "console.txt").read_bytes():
            raise ValueError("No format preparation in the empty-cache run")
        if not any(cache.glob("pdflatex-*.cache")):
            raise ValueError("Latech did not write the reusable format")
        return {"project": "charging-curve", "ms": ms, "pdf": result}
    finally:
        if old is None:
            del os.environ["LATECH_CACHE_DIR"]
        else:
            os.environ["LATECH_CACHE_DIR"] = old


def machine():
    data = {"os": platform.platform(), "arch": platform.machine(),
            "cpu": platform.processor(), "logical_cpus": os.cpu_count()}
    if sys.platform == "win32":
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
                data["model"] = winreg.QueryValueEx(key, "ProcessorNameString")[0].strip()
        except OSError:
            pass
    return data


def measure(args):
    out = args.output.resolve()
    out.mkdir(parents=True)
    tree = Path(subprocess.check_output(
        ["kpsewhich", "-var-value=TEXMFROOT"], text=True).strip()).resolve(strict=True)
    tools = {"tree": str(tree), "latech": str(args.cli.resolve(strict=True))}
    for name in (*ENGINES[1:], "bibtex"):
        tool = shutil.which(name)
        if not tool or not Path(tool).resolve().is_relative_to(tree):
            raise ValueError(f"{name} must be on PATH in the same TeX Live installation")
        tools[name] = tool
    if args.rounds < 5:
        raise ValueError("Use at least five measured rounds")
    report = {
        "revision": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(),
        "machine": machine(),
        "versions": {n: version(tools[n]) for n in (*ENGINES[1:], "bibtex")},
        "tools_sha256": {n: digest(Path(p).read_bytes()) for n, p in tools.items() if n != "tree"},
        "pymupdf": pymupdf.VersionBind, "rounds": args.rounds, "cases": {},
    }
    # Keep home overrides out of the sources. Preserve installed font and format caches.
    home = out / "empty-home"
    home.mkdir()
    os.environ["TEXMFHOME"] = str(home)
    for key in ("TEXINPUTS", "BIBINPUTS", "BSTINPUTS", "TEXMFOUTPUT", "TEXFORMATS"):
        os.environ.pop(key, None)
    for name, (_, _, passes, page) in CASES.items():
        timed = name in args.benchmark
        case = report["cases"][name] = {
            "inputs": source_hashes(name), "passes": passes, "preview_page": page,
            "bibtex_runs": passes - 1 if "references.bib" in CASES[name][0] else 0,
            "engines": {},
        }
        for i in range(1 + (args.rounds if timed else 0)):
            # Warm every engine once. Rotate who goes first in the measured rounds.
            j = i % len(ENGINES)
            for engine in ENGINES[j:] + ENGINES[:j]:
                directory = out / name / str(i) / engine
                result, ms = run(directory, engine, tools, name, i != 0)
                if i == 0:
                    case["engines"][engine] = {
                        "pdf": result, "pdf_sha256": digest((directory / "main.pdf").read_bytes()),
                        "samples_ms": [],
                    }
                else:
                    row = case["engines"][engine]
                    if row["pdf"] != result:
                        raise ValueError(f"Output changed across runs in {directory}")
                    row["samples_ms"].append(ms)
                    row["median_ms"] = round(statistics.median(row["samples_ms"]), 3)
        (out / "partial.json").write_text(json.dumps(report, indent=2), encoding="utf8")
    setup = first_use(out, tools)
    if setup.pop("pdf") != report["cases"][setup["project"]]["engines"]["latech"]["pdf"]:
        raise ValueError("First-use output differs from warm output")
    report["first_use"] = setup
    (out / "results.json").write_text(json.dumps(report, indent=2), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True, help="optimized native command")
    parser.add_argument("--output", type=Path, required=True, help="new, private working directory")
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--benchmark", nargs="+", choices=CASES,
                        default=["charging-curve", "charging-slides"])
    measure(parser.parse_args())

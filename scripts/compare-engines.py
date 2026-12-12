#!/usr/bin/env python3
"""Measure warm, clean builds against pdfLaTeX on the same local TeX Live tree."""

import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import time
from hashlib import sha256
from pathlib import Path

import pymupdf

from compare_oracle import fingerprint

ROOT = Path(__file__).resolve().parents[1]
# Warm formats, clean project directories, and the same pass schedules on both sides.
EXAMPLES = {
    "main": (1, 2),
    "footnotes": (1, 2),
    "alignments": (2, 2),
    "book": (13, 2),
    "longtable": (4, 2),
    "research-paper": (2, 3),
}


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def sources(name):
    if name == "research-paper":
        base = ROOT / "examples/research-paper"
        return base, [Path("main.tex"), Path("sections/method.tex"),
                      Path("sections/results.tex"), Path("figures/lines.tex"), Path("refs.bib")]
    return ROOT / "examples/source-latex", [Path(name + ".tex")]


def command(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.STDOUT).splitlines()[0]


def resource_hashes(directory, tree, main):
    """Check all reference inputs from the untimed recorder pass."""
    files = {}
    for line in (directory / main.with_suffix(".fls")).read_text(errors="replace").splitlines():
        if not line.startswith("INPUT "):
            continue
        path = (directory / line[6:]).resolve(strict=True)
        if path.is_relative_to(directory):
            continue
        if path != tree / "texmf.cnf" and not any(
            path.is_relative_to(tree / folder) for folder in ("texmf-var", "texmf-dist")
        ):
            raise ValueError(f"Reference input outside shared trees: {path}")
        key = path.relative_to(tree).as_posix()
        if key not in files:
            files[key] = digest(path)
    if not files:
        raise ValueError("No reference resources recorded")
    return files


def run(directory, files, engine, tools, passes, pages, warmup):
    base, paths = files
    directory.mkdir()
    for path in paths:
        (directory / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(base / path, directory / path)
    main = paths[0]
    bib = Path("refs.bib") in paths
    if engine == "latech":
        commands = [[tools["latech"], "build", main.name, "--texlive-root", tools["tree"]]]
    else:
        latex = [tools["pdflatex"], "-no-shell-escape", "-interaction=nonstopmode",
                 "-halt-on-error", main.name]
        if warmup:
            latex.insert(1, "-recorder")
        commands = []
        for iteration in range(passes):
            commands.append(latex)
            # The automatic driver refreshes the bibliography before each rerun.
            if bib and iteration + 1 < passes:
                commands.append([tools["bibtex"], main.stem])

    output = []
    start = time.perf_counter_ns()
    for args in commands:
        proc = subprocess.run(args, cwd=directory, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, timeout=300)
        output.append(proc.stdout)
        if proc.returncode:
            break
    ms = (time.perf_counter_ns() - start) / 1e6
    log = b"\n".join(output)
    (directory / "console.txt").write_bytes(log)
    row = {"engine": engine, "ms": ms, "commands": commands, "exit": proc.returncode}
    (directory / "timing.json").write_text(json.dumps(row, indent=2), encoding="utf-8")
    if proc.returncode:
        raise ValueError(f"{engine} exited with {proc.returncode} in {directory}")
    if engine == "latech":
        if not warmup and b"Preparing LaTeX from" in log:
            raise ValueError(f"Format cache missed in {directory}")
        if f"{passes} passes).".encode() not in log or (b"Running BibTeX in memory" in log) != bib:
            raise ValueError(f"Different pass schedule in {directory}")
    if any(digest(base / path) != digest(directory / path) for path in paths):
        raise ValueError(f"Input changed in {directory}")
    pdf = directory / main.with_suffix(".pdf")
    result = fingerprint(pdf)
    (directory / "output.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    if result["page_count"] != pages:
        raise ValueError(f"Expected {pages} pages in {pdf}")
    if warmup and engine == "pdflatex":
        row["resources"] = resource_hashes(directory, Path(tools["tree"]).resolve(), main)
    row["pdf_sha256"] = digest(pdf)
    return result, row


def measure(name, directory, tools, pairs, record):
    pages, passes = EXAMPLES[name]
    base, paths = sources(name)
    record.update(pages=pages, passes=passes, sources={p.as_posix(): digest(base / p) for p in paths},
                  runs=[])
    expected = None
    samples = {"latech": [], "pdflatex": []}
    for index in range(pairs + 1):
        engines = ("latech", "pdflatex") if index % 2 else ("pdflatex", "latech")
        for engine in engines:
            path = directory / f"{name}-{index}-{engine}"
            observed, row = run(path, (base, paths), engine, tools, passes, pages, index == 0)
            record["runs"].append(dict(row, round=index, warmup=index == 0))
            if expected is None:
                expected = observed
            if observed != expected:
                raise ValueError(f"Unequal PDF output in {path}, compare output.json to warmup")
            if index:
                samples[engine].append(row["ms"])
    record["summary_ms"] = {
        engine: dict(median=statistics.median(times), minimum=min(times), maximum=max(times))
        for engine, times in samples.items()
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True, help="release Latech executable")
    parser.add_argument("--output", type=Path, required=True, help="new directory for PDFs and results")
    parser.add_argument("--pairs", type=int, default=6)
    args = parser.parse_args()
    if args.pairs < 2 or args.pairs % 2:
        parser.error("--pairs must be a positive even number")
    tools = {"latech": str(args.cli.resolve(strict=True)), "tree": command("kpsewhich", "-var-value=TEXMFROOT")}
    for exe in ("bibtex", "pdflatex", "pdftotext"):
        tools[exe] = shutil.which(exe)
        if not tools[exe]:
            parser.error(f"{exe} not on PATH")
    for exe in ("bibtex", "pdflatex"):
        if not Path(tools[exe]).resolve().is_relative_to(Path(tools["tree"]).resolve()):
            parser.error(f"{exe} and kpsewhich must use the same TeX Live installation")
    cases = {}
    report = {
        "platform": platform.platform(), "cpu": platform.processor(), "cores": os.cpu_count(),
        "python": platform.python_version(), "pymupdf": pymupdf.VersionBind,
        "tools": tools, "pairs": args.pairs, "tex_version": command(tools["pdflatex"], "--version"),
        "sha256": {name: digest(Path(p)) for name, p in tools.items() if name != "tree"},
        "cases": cases,
    }
    out = args.output.resolve()
    out.mkdir(parents=True)
    # Keep user trees (including locally generated metrics) out of the reference job.
    private = out / "empty-texmf"
    private.mkdir()
    for variable in ("TEXMFVAR", "TEXMFHOME", "TEXMFCONFIG"):
        os.environ[variable] = private.as_posix()
    failed = False
    for name in EXAMPLES:
        cases[name] = record = {}
        try:
            measure(name, out, tools, args.pairs, record)
        except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as error:
            failed = True
            record["error"] = str(error)
        (out / "results.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
        print(name, record.get("summary_ms", record.get("error")), flush=True)
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())

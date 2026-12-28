"""Time stock TeX Live format builds and verified macro replay on Linux CPU 2."""

import argparse
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import tempfile
import time

PDFTEX = ["/usr/bin/pdftex", "-interaction=nonstopmode", "-halt-on-error"]
PLAIN = r"""\input plain \dump
"""
PROBE = r"""\message{CVM[\fmtname/\fmtversion/\the\wd0/\the\ht\strutbox/\the\dp\strutbox]}\end
"""
EXPL = r"""\ExplSyntaxOn
\int_new:N \l_example_int
\int_step_inline:nn {1000} { \int_add:Nn \l_example_int {#1} }
\typeout{CVM[\fmtname/\fmtversion/\int_use:N \l_example_int/\str_uppercase:n {hello}]}
\ExplSyntaxOff
\csname @@end\endcsname
"""


def run(cmd, cwd):
    start = time.perf_counter_ns()
    result = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=180)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    data = result.stdout + result.stderr
    if result.returncode:
        raise RuntimeError(cmd, result.returncode, data[-1500:])
    return elapsed, data


def prepare(directory):
    (directory / "plain-init.tex").write_text(PLAIN)
    (directory / "probe.tex").write_text(PROBE)
    (directory / "expl.tex").write_text(EXPL)
    ini = subprocess.check_output(["kpsewhich", "pdflatex.ini"], text=True).strip()
    shutil.copyfile(ini, directory / "pdflatex.ini")


def search_path(ref):
    # The recorder supplies directories only. All three engines read their own inputs.
    paths = {}
    for job, flags in [("plain-init.tex", []), ("pdflatex.ini", ["-etex"])]:
        run(PDFTEX + ["-ini", "-recorder", *flags, job], ref)
        for line in (ref / Path(job).with_suffix(".fls")).read_text().splitlines():
            if line.startswith("INPUT /") and not line.startswith("INPUT /dev/"):
                paths[Path(line[6:]).parent] = None
    return [arg for path in paths for arg in ("-I", str(path))]


def summary(times):
    return f"{statistics.median(times):.3f} [{min(times):.3f},{max(times):.3f}]"


def compare(root, cvm, cli, rounds):
    dirs = [root / name for name in ("cvm", "pdftex", "blood")]
    for directory in dirs:
        directory.mkdir()
        prepare(directory)
    paths = search_path(dirs[1])
    for fmt, src, probe, expected in [
        ("plain-init", "plain-init.tex", "probe.tex", rb"CVM\[plain/3\.1415926535/8\.75002pt/8\.5pt/3\.5pt\]"),
        ("pdflatex", "pdflatex.ini", "expl.tex", rb"CVM\[LaTeX2e/\d{4}-\d{2}-\d{2}/500500/HELLO\]"),
    ]:
        etex = ["-etex"] if fmt == "pdflatex" else []
        builds = [
            [cvm, *paths, src, "save", fmt + ".cvm"],
            PDFTEX + ["-ini", *etex, src],
            [cli, "make-format", src, "--pdftex-compat", "--max-tokens", "1000000000",
             *paths, "-o", fmt + ".ltf"],
        ]
        loads = [
            [cvm, probe, "load", fmt + ".cvm"],
            PDFTEX + ["-fmt=./" + fmt, probe],
            [cli, "run-format", "--format", fmt + ".ltf", probe, "--max-tokens", "10000000"],
        ]
        timings = [[[] for _ in dirs] for _ in range(2)]
        inner = [[], []]
        marker = None
        for r in range(rounds + 1):
            for j in (r % 3, (r + 1) % 3, (r + 2) % 3):
                directory = dirs[j]
                image = directory / (fmt + (".cvm", ".fmt", ".ltf")[j])
                image.unlink(missing_ok=True)
                (directory / "texsys.aux").unlink(missing_ok=True)
                for k, cmd in enumerate((builds[j], loads[j])):
                    elapsed, data = run(cmd, directory)
                    if not k and not image.stat().st_size:
                        raise RuntimeError("empty format", image)
                    if k:
                        match = re.findall(expected, data)
                        if len(match) != 1 or (marker and marker != match[0]):
                            raise RuntimeError("unexpected replay", cmd, data[-1000:])
                        marker = match[0]
                    if r:
                        timings[k][j].append(elapsed)
                        if not j:
                            inner[k].append(int(re.search(rb"tokens=\d+ ns=(\d+)", data)[1]) / 1e6)
        print(fmt, marker.decode(), "bytes", *(next(d.glob(fmt + ext)).stat().st_size
              for d, ext in zip(dirs, (".cvm", ".fmt", ".ltf"))), flush=True)
        for k, label in enumerate(("dump", "reload")):
            print(label, *(summary(t) for t in timings[k]), "cvm_inner", summary(inner[k]), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("initex", type=Path)
    parser.add_argument("latech", type=Path)
    parser.add_argument("--rounds", default=5, type=int)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    os.sched_setaffinity(0, {2})
    with tempfile.TemporaryDirectory() as work:
        print("median [min,max] ms, CVM pdfTeX Blood", flush=True)
        compare(Path(work), args.initex.resolve(strict=True), args.latech.resolve(strict=True), args.rounds)


if __name__ == "__main__":
    main()

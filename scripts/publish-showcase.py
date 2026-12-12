#!/usr/bin/env python3
"""Build a GitHub-readable gallery locally. No upload or CI step."""

import argparse
import json
from pathlib import Path
import re
import statistics
import subprocess
import tempfile

import pymupdf

from showcase import CASES, ENGINES, ROOT, digest, source_hashes
from showcase_pdf import inspect_pdf, preview

SITE = ROOT / "docs" / "showcase"
NAMES = dict(latech="Latech", pdflatex="pdfLaTeX", xelatex="XeLaTeX", lualatex="LuaLaTeX")
TITLES = {
    "charging-curve": "PGFPlots · Measurements from a CSV file",
    "charging-slides": "Beamer · Overlays and a live TikZ plot",
    "lost-sample": "ACM · Two columns, aligned equations and a table",
    "thermal-ring": "REVTeX · Equations, a diagram and BibTeX",
}
REPO = "https://github.com/leanderriefel/latech"


def check_revision(revision):
    if not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Supply the full commit hash of the measured compiler")
    paths = ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "assets"]
    paths += [f"crates/latech-{name}" for name in ("core", "cli", "pdf", "host", "json")]
    if subprocess.run(["git", "diff", "--quiet", revision, "--", *[":/" + p for p in paths]],
                      cwd=ROOT).returncode:
        raise ValueError("Compiler inputs differ from the measured revision or history is missing")


def validate(report, revision):
    check_revision(revision)
    if set(report["cases"]) != set(CASES) or report["rounds"] < 5:
        raise ValueError("Incomplete showcase run")
    for name, case in report["cases"].items():
        if case["inputs"] != source_hashes(name) or set(case["engines"]) != set(ENGINES):
            raise ValueError(f"{name} has missing engines or changed inputs")
        lengths = set()
        for row in case["engines"].values():
            times = row["samples_ms"]
            lengths.add(len(times))
            if times and (min(times) <= 0 or row["median_ms"] != round(statistics.median(times), 3)):
                raise ValueError(f"{name} has incorrect timing data")
        if lengths not in ({0}, {report["rounds"]}):
            raise ValueError(f"{name} has incomplete timing data")


def compare(a, b):
    p, q = a["page_details"], b["page_details"]
    return {
        "size": [x["size_pt"] for x in p] == [x["size_pt"] for x in q],
        "rgb": [x["rgb_sha256"] for x in p] == [x["rgb_sha256"] for x in q],
        "text": a["text_sha256"] == b["text_sha256"],
        "links": a["links_sha256"] == b["links_sha256"],
        "outline": a["outline_sha256"] == b["outline_sha256"],
    }


def seconds(row):
    times = row["samples_ms"]
    return f'{row["median_ms"]/1000:.2f} ({min(times)/1000:.2f}–{max(times)/1000:.2f})'


def markdown(report):
    rev, cases = report["revision"], report["cases"]
    rows = ["# Latech render gallery", "",
            f'Built {report["date"]} with [Latech `{rev[:7]}`]({REPO}/commit/{rev}) and '
            'three TeX Live engines. Open a preview to inspect its complete PDF. '
            'Each project uses identical source files across all four engines.', "",
            "[Build times](#build-times) · [Method](#method) · [Raw measurements](results.json)", ""]
    matched = sum(sum(a == b for a, b in zip(case["engines"]["latech"]["pdf"]["page_details"],
                                                case["engines"]["pdflatex"]["pdf"]["page_details"]))
                  for case in cases.values())
    total = sum(max(c["engines"][e]["pdf"]["pages"] for e in ENGINES[:2]) for c in cases.values())
    rows += [f"**{matched} of {total} pages** matched pdfLaTeX in size and RGB pixels at 144 dpi. "
             "See the individual comparisons for text, links and bookmarks.", ""]
    for name in ("lost-sample", "thermal-ring", "charging-slides", "charging-curve"):
        case = cases[name]
        data = case["engines"]
        page = case["preview_page"]
        rows += [f"## {TITLES[name]}", "",
                 f"[Source](../../examples/{name}/main.tex) · "
                 f"[All inputs](../../examples/{name}) · Page {page} of {data['latech']['pdf']['pages']} in Latech", ""]
        for first, second in (ENGINES[:2], ENGINES[2:]):
            def thumb(engine):
                return (f"[![{NAMES[engine]} page {page} of {TITLES[name]}]"
                        f"({name}/{engine}.png)]({name}/{engine}.pdf)")
            rows += [f"| [{NAMES[first]} PDF]({name}/{first}.pdf) | "
                     f"[{NAMES[second]} PDF]({name}/{second}.pdf) |",
                     "| :---: | :---: |", f"| {thumb(first)} | {thumb(second)} |", ""]
        rows += ["How each complete document compares with Latech", "",
                 "| Engine | Pages | Size | Pixels | Text | Links | Outline |",
                 "| --- | ---: | --- | --- | --- | --- | --- |"]
        for engine in ENGINES[1:]:
            pdf = data[engine]["pdf"]
            checks = compare(data["latech"]["pdf"], pdf)
            flags = " | ".join("Same" if v else "Different" for v in checks.values())
            rows.append(f'| {NAMES[engine]} | {pdf["pages"]} | {flags} |')
        rows.append("")
    rows += ["## Build times", "",
             f'Median seconds per complete build, with the full range in parentheses. '
             f'Each cell covers {report["rounds"]} measured builds. Lower is faster.', "",
             "| Document | Latech | pdfLaTeX | XeLaTeX | LuaLaTeX |", "| --- | ---: | ---: | ---: | ---: |"]
    for name, case in cases.items():
        data = case["engines"]
        if data["latech"]["samples_ms"]:
            values = " | ".join(seconds(data[e]) for e in ENGINES)
            rows.append(f"| [{TITLES[name].split(' · ')[0]}](../../examples/{name}) | {values} |")
    decisive = []
    for case in cases.values():
        data = case["engines"]
        if data["latech"]["samples_ms"]:
            fastest = min(ENGINES, key=lambda e: data[e]["median_ms"])
            if all(max(data[fastest]["samples_ms"]) < min(data[e]["samples_ms"])
                   for e in ENGINES if e != fastest):
                decisive.append(fastest)
            else:
                decisive.append(None)
    if decisive and decisive[0] and len(set(decisive)) == 1:
        rows += ["", f"**{NAMES[decisive[0]]} was fastest on every timed project.** "
                 "Its slowest run on each project finished before any of the other engines on that project."]
    if setup := report.get("first_use"):
        rows += ["", f"**First use.** Starting with an empty Latech format cache, the PGFPlots paper took "
                 f"{setup['ms']/1000:.2f} seconds in a separate run. This includes creating the reusable "
                 "LaTeX format. The reference distribution ships prebuilt formats."]
    machine = report["machine"]
    rows += ["", f'{machine["os"]}, {machine.get("model", machine["cpu"])}, {machine["logical_cpus"]} logical CPUs. '
             'Results apply to this machine and these documents. Other fonts, line breaks and '
             'graphics backends can change the work each engine does.', "",
             "## Method", "",
             "- All engines read identical files with LF line endings. Each build started a new "
             "process in a fresh directory. TeX formats and font caches were warm. "
             "Each project had one untimed build per engine, then the starting engine rotated.",
             "- Wall time includes process startup, all passes and writing the PDF. "
             "It excludes source copying, inspecting outputs, first-time format creation and package installation. "
             "The reference commands ran with shell escape disabled. REVTeX used three TeX passes "
             "and two BibTeX runs to mirror the native driver. The other jobs used two TeX passes. Only projects listed in the timing table ran measured rounds.",
             "- Every timed build had to reproduce its engine’s untimed page sizes, text, links, "
             "outlines and RGB hashes. A failed command or unstable result stops publication. "
             "Downloads come from the untimed runs.",
             f'- PyMuPDF {report["pymupdf"]} compared each full page at 144 dpi. '
             'Portrait previews trim outer white space. Text comparison preserves extraction order. '
             'Links include positions and destinations returned by `get_links()`. '
             'Viewer commands outside that API are excluded. Object IDs and timestamps are ignored.',
             "- Pixel differences can come from different default fonts or positioning. "
             "Visual agreement alone cannot establish accessibility, metadata or full TeX compatibility.", "",
             "### Versions", ""]
    rows += [f"- {v}" for v in report["versions"].values()]
    rows += ["", "### Refresh locally", "",
             "Use the pinned Rust toolchain, a complete TeX Live installation on PATH, "
             "Python 3.10+ and PyMuPDF. Start on the clean revision you want to measure. "
             "Pick a new working directory for each run. On Windows append `.exe` to the CLI path.", "",
             "```sh", "cargo build --release --locked -p latech-cli",
             "python scripts/showcase.py --cli target/release/latech --output target/gallery-run",
             "python scripts/publish-showcase.py --from-run target/gallery-run",
             "python scripts/publish-showcase.py --check", "```", "",
             "The publish command only updates local gallery files. Review them before committing. "
             "Run the check after changes to detect stale compiler inputs, modified examples or "
             "missing artifacts. For other native workloads see [performance notes](../PERFORMANCE.md).", ""]
    return "\n".join(rows)


def checked_pdf(path, row):
    data = path.read_bytes()
    if digest(data) != row["pdf_sha256"] or inspect_pdf(path) != row["pdf"]:
        raise ValueError(f"{path} changed since measurement")
    with pymupdf.open(path) as doc:
        if doc.embfile_count():
            raise ValueError(f"Unexpected attachment in {path}")
        for page in doc:
            for link in page.get_links():
                if link["kind"] in (pymupdf.LINK_LAUNCH, pymupdf.LINK_GOTOR):
                    raise ValueError(f"External file link in {path}")
    if re.search(rb"(?i)(?:[A-Z]:[\\/](?:Users|Coding)[\\/]|/home/|/Users/|file://)", data):
        raise ValueError(f"Local path in {path}")
    return data


def write_gallery(run, target):
    report = json.loads((run / "results.json").read_bytes())
    validate(report, report["revision"])
    for name, case in report["cases"].items():
        folder = target / name
        folder.mkdir()
        for engine, row in case["engines"].items():
            pdf = run / name / "0" / engine / "main.pdf"
            (folder / f"{engine}.pdf").write_bytes(checked_pdf(pdf, row))
            png = folder / f"{engine}.png"
            preview(pdf, case["preview_page"], png)
            row["preview_sha256"] = digest(png.read_bytes())
    (target / "results.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf8", newline="\n")
    (target / "README.md").write_text(markdown(report), encoding="utf8", newline="\n")


def check(target):
    report = json.loads((target / "results.json").read_bytes())
    validate(report, report["revision"])
    if (target / "README.md").read_text(encoding="utf8") != markdown(report):
        raise ValueError("Gallery text is stale")
    for name, case in report["cases"].items():
        for engine, row in case["engines"].items():
            for kind, field in (("png", "preview_sha256"), ("pdf", "pdf_sha256")):
                path = target / name / f"{engine}.{kind}"
                if digest(path.read_bytes()) != row[field]:
                    raise ValueError(f"Changed artifact {path}")
    print("Verified", len(CASES), "projects on", len(ENGINES), "engines at", report["revision"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="check the public files without compiling")
    mode.add_argument("--from-run", type=Path, help="directory created by showcase.py")
    args = parser.parse_args()
    if args.check:
        check(SITE)
        return
    with tempfile.TemporaryDirectory(dir=SITE.parent) as tmp:
        target = Path(tmp)
        write_gallery(args.from_run.resolve(strict=True), target)
        check(target)
        # Only known generated names are updated. Leave unrelated user files untouched.
        files = [p for p in target.rglob("*") if p.is_file()]
        for path in files:
            dest = SITE / path.relative_to(target)
            if dest.resolve() != dest:
                raise ValueError(f"Refusing redirected output {dest}")
        for path in files:
            dest = SITE / path.relative_to(target)
            dest.parent.mkdir(exist_ok=True, parents=True)
            path.replace(dest)
    check(SITE)


if __name__ == "__main__":
    main()

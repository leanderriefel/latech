#!/usr/bin/env python3
"""Validate verified benchmark records and render the public snapshot tables.

Every row in benchmarks/verified.json is a measured before/after pair with
provenance. The script updates the marker blocks in README.md and
docs/BENCHMARKS.md, or checks that both files match the checked-in data.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "benchmarks" / "verified.json"
README = ROOT / "README.md"
CATALOG = ROOT / "docs" / "BENCHMARKS.md"
README_START = "<!-- benchmarks:start -->"
README_END = "<!-- benchmarks:end -->"
CATALOG_START = "<!-- benchmarks-all:start -->"
CATALOG_END = "<!-- benchmarks-all:end -->"
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
REVISION = re.compile(r"^[0-9a-f]{7,40}$")
RATIO = re.compile(r"^\d+\.\d{1,3}x$")
WINS = re.compile(r"^(?:\d+/\d+|\u2014)$")
REQUIRED = ("area", "benchmark", "baseline", "before", "result", "after", "ratio", "wins", "source", "href")


class BenchmarkError(Exception):
    pass


def load(path: Path = DATA) -> dict:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise BenchmarkError(f"cannot read {path}: {error}") from error
    validate(data)
    return data


def validate(data: dict) -> None:
    if not isinstance(data, dict):
        raise BenchmarkError("benchmark data must be a JSON object")
    if data.get("schemaVersion") != 1:
        raise BenchmarkError("schemaVersion must be 1")
    if not isinstance(data.get("updated"), str) or not DATE.fullmatch(data["updated"]):
        raise BenchmarkError("updated must be a YYYY-MM-DD date")
    if not isinstance(data.get("revision"), str) or not REVISION.fullmatch(data["revision"]):
        raise BenchmarkError("revision must be a 7-40 digit hexadecimal revision")
    if not isinstance(data.get("ratioMeaning"), str) or not data["ratioMeaning"].strip():
        raise BenchmarkError("ratioMeaning must explain the ratio direction")
    rows = data.get("rows")
    if not isinstance(rows, list) or not rows:
        raise BenchmarkError("rows must be a non-empty array")
    seen = set()
    for index, row in enumerate(rows):
        if not isinstance(row, dict):
            raise BenchmarkError(f"row {index} must be an object")
        for key in REQUIRED:
            if not isinstance(row.get(key), str) or not row[key].strip():
                raise BenchmarkError(f"row {index} is missing non-empty {key}")
        if not RATIO.fullmatch(row["ratio"]):
            raise BenchmarkError(f"row {index} ratio {row['ratio']!r} must look like 1.23x")
        if not WINS.fullmatch(row["wins"]):
            raise BenchmarkError(f"row {index} wins {row['wins']!r} must be n/m or an em dash")
        if not isinstance(row.get("featured", False), bool):
            raise BenchmarkError(f"row {index} featured must be a boolean")
        href = row["href"]
        if not (href.startswith("https://") or href.startswith("http://")):
            path_part = href.split("#", 1)[0]
            if path_part.startswith("/") or ".." in Path(path_part).parts:
                raise BenchmarkError(f"row {index} href must stay inside the repository")
            if not (ROOT / path_part).exists():
                raise BenchmarkError(f"row {index} href does not exist: {href}")
        key = (row["area"], row["benchmark"])
        if key in seen:
            raise BenchmarkError(f"duplicate row: {row['area']} / {row['benchmark']}")
        seen.add(key)
    if not any(row.get("featured", False) for row in rows):
        raise BenchmarkError("at least one row must be featured")


def resolve_href(href: str, destination: Path) -> str:
    if href.startswith(("http://", "https://")):
        return href
    if destination == CATALOG:
        if href.startswith("docs/"):
            return href[len("docs/"):]
        if href.startswith("benchmarks/"):
            return "../" + href
    return href


def table(rows: list[dict], destination: Path) -> list[str]:
    lines = [
        "| Area | Benchmark | Baseline (reference) | Result (measured) | Speedup (result vs baseline) | Wins | Evidence |",
        "| --- | --- | --- | ---: | ---: | ---: | --- |",
    ]
    for row in rows:
        href = resolve_href(row["href"], destination)
        lines.append(
            f"| {row['area']} | {row['benchmark']} | {row['baseline']} \u2014 {row['before']} | "
            f"{row['result']} \u2014 {row['after']} | {row['ratio']} | {row['wins']} | "
            f"[{row['source']}]({href}) |"
        )
    return lines


def header(data: dict, rows: list[dict], destination: Path, label: str) -> list[str]:
    revision = data["revision"][:7]
    branch = "[benchmarks/verified.json](../benchmarks/verified.json)" if destination == CATALOG else "[benchmarks/verified.json](benchmarks/verified.json)"
    count = len(data["rows"])
    selected = len(rows)
    if destination == CATALOG:
        summary = f"All **{count}** verified records."
    else:
        summary = f"**{selected}** featured rows from the [full {count}-row catalog](docs/BENCHMARKS.md)."
    return [
        f"**Updated {data['updated']}** at revision `{revision}`. {summary}",
        "",
        data["ratioMeaning"] + f" Records: {branch}.",
        "",
        *table(rows, destination),
        "",
        "Refresh with `python3 scripts/benchmark_table.py --update`; verify with "
        "`python3 scripts/benchmark_table.py --check`.",
    ]


def replace_block(text: str, start: str, end: str, body: list[str], name: str) -> str:
    if text.count(start) != 1 or text.count(end) != 1:
        raise BenchmarkError(f"{name} must contain exactly one {start} / {end} marker pair")
    head, remainder = text.split(start, 1)
    _, tail = remainder.split(end, 1)
    return f"{head}{start}\n" + "\n".join(body) + f"\n{end}{tail}"


def render_readme(data: dict, current: str) -> str:
    rows = [row for row in data["rows"] if row.get("featured", False)]
    body = header(data, rows, README, "featured")
    return replace_block(current, README_START, README_END, body, str(README.name))


def render_catalog(data: dict, current: str) -> str:
    body = header(data, data["rows"], CATALOG, "full")
    return replace_block(current, CATALOG_START, CATALOG_END, body, str(CATALOG.name))


def expected(data: dict) -> dict[Path, str]:
    documents = {}
    for path, render in ((README, render_readme), (CATALOG, render_catalog)):
        try:
            current = path.read_text(encoding="utf-8")
        except OSError as error:
            raise BenchmarkError(f"cannot read {path}: {error}") from error
        documents[path] = render(data, current)
    return documents


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=Path, default=DATA, help="benchmark JSON input")
    parser.add_argument("--update", action="store_true", help="rewrite README and docs/BENCHMARKS.md marker blocks")
    parser.add_argument("--check", action="store_true", help="fail if generated tables are stale")
    args = parser.parse_args()
    try:
        data = load(args.data.resolve())
        documents = expected(data)
    except BenchmarkError as error:
        print(f"benchmark-table: error: {error}", file=sys.stderr)
        return 1
    if args.update:
        for path, text in documents.items():
            path.write_text(text, encoding="utf-8")
            print(f"updated {path.relative_to(ROOT)}")
        return 0
    if args.check:
        stale = [path.relative_to(ROOT) for path in documents if path.read_text(encoding="utf-8") != documents[path]]
        if stale:
            print("stale generated benchmark table: " + ", ".join(map(str, stale)), file=sys.stderr)
            return 1
        print(f"benchmark tables match {len(data['rows'])} verified rows")
        return 0
    rows = [row for row in data["rows"] if row.get("featured", False)]
    print("\n".join(header(data, rows, README, "featured")))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

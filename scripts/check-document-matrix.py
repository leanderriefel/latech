#!/usr/bin/env python3
"""Run the bounded local document, class and package conformance matrix."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST_VERSION = 1
PROFILES = {"build", "compile"}
REFERENCE_CHECKS = ("pages", "geometry", "text", "links", "toc", "fonts", "render")
RESERVED_OPTIONS = {
    "-o", "--output", "--texlive-root", "--texmf-tree", "--format", "--fresh",
    "--verbose", "--max-tokens", "--input-mode", "--code-limits", "--pdftex-compat",
}
DEFAULT_TIMEOUT = 120.0
MAX_TIMEOUT = 600.0
MAX_LOG_BYTES = 4 * 1024 * 1024
EXCERPT_CHARS = 3000
REFERENCE_EPOCH = "1767225600"
ID_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")
GROUP_PATTERN = re.compile(r"^[a-z0-9][a-z0-9-]*$")
SHA256_PATTERN = re.compile(r"^[0-9a-f]{64}$")
CASE_KEYS = {
    "id", "group", "profile", "path", "workspace", "expect", "description",
    "options", "timeout", "reference", "skip",
}
EXPECT_KEYS = {
    "exit", "pages", "text", "patterns", "sha256", "geometry", "links",
    "bookmarks", "fonts_embedded",
}
GEOMETRY_KEYS = {"page_size_pt", "page_sizes_pt", "rotations"}
REFERENCE_KEYS = {"engine", "passes", "bibtex", "ignore", "expect_exit", "patterns"}


class ManifestError(Exception):
    pass


class ToolUnavailable(Exception):
    pass


class PdfError(Exception):
    pass


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def _display_path(path: Path, root: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return str(path.resolve())


def _validate_repo_path(value, root: Path, *, kind: str, label: str) -> Path:
    if not isinstance(value, str) or not value or "\x00" in value or "\n" in value or "\r" in value:
        raise ManifestError(f"{label} must be a nonempty repository-relative path")
    if "\\" in value or value.startswith("/"):
        raise ManifestError(f"{label} must use forward slashes and be repository-relative: {value!r}")
    parts = Path(value).parts
    if not parts or any(part in ("..", "") for part in parts):
        raise ManifestError(f"{label} escapes the repository: {value!r}")
    candidate = root / value
    if candidate.is_symlink():
        raise ManifestError(f"{label} must not be a symlink: {value}")
    resolved = candidate.resolve()
    repo = root.resolve()
    if not resolved.is_relative_to(repo):
        raise ManifestError(f"{label} resolves outside the repository: {value!r}")
    if kind == "file" and not resolved.is_file():
        raise ManifestError(f"missing input file for {label}: {value}")
    if kind == "directory" and not resolved.is_dir():
        raise ManifestError(f"missing directory for {label}: {value}")
    return resolved


def _validate_pattern_list(patterns, label: str, *, required: bool) -> list[str]:
    if not isinstance(patterns, list):
        raise ManifestError(f"{label} must be a list of regular expressions")
    if required and not patterns:
        raise ManifestError(f"{label} must contain at least one pattern")
    result = []
    for pattern in patterns:
        if not isinstance(pattern, str) or not pattern.strip():
            raise ManifestError(f"{label} patterns must be nonempty strings")
        try:
            compiled = re.compile(pattern, re.M)
        except re.error as error:
            raise ManifestError(f"invalid regex in {label}: {pattern!r}: {error}") from error
        if compiled.search(""):
            raise ManifestError(f"{label} pattern must not match empty input: {pattern!r}")
        result.append(pattern)
    return result


def _validate_geometry(geometry, label: str) -> None:
    if not isinstance(geometry, dict) or not geometry:
        raise ManifestError(f"{label} must be a nonempty object")
    unknown = set(geometry) - GEOMETRY_KEYS
    if unknown:
        raise ManifestError(f"unknown keys in {label}: {sorted(unknown)}")
    if "page_size_pt" in geometry:
        value = geometry["page_size_pt"]
        if (not isinstance(value, list) or len(value) != 2
                or any(isinstance(item, bool) or not isinstance(item, (int, float)) or item <= 0 for item in value)):
            raise ManifestError(f"{label}.page_size_pt must be two positive numbers")
    if "page_sizes_pt" in geometry:
        value = geometry["page_sizes_pt"]
        if not isinstance(value, list) or not value:
            raise ManifestError(f"{label}.page_sizes_pt must be a nonempty list")
        for index, pair in enumerate(value):
            if (not isinstance(pair, list) or len(pair) != 2
                    or any(isinstance(item, bool) or not isinstance(item, (int, float)) or item <= 0 for item in pair)):
                raise ManifestError(f"{label}.page_sizes_pt[{index}] must be two positive numbers")
    if "rotations" in geometry:
        value = geometry["rotations"]
        if not isinstance(value, list) or not value or any(
                isinstance(item, bool) or not isinstance(item, int) or item not in (0, 90, 180, 270)
                for item in value):
            raise ManifestError(f"{label}.rotations must be a list of 0, 90, 180 or 270 degree rotations")


def _validate_expect(expect, case_id: str) -> None:
    label = f"case {case_id} expect"
    if not isinstance(expect, dict):
        raise ManifestError(f"{label} must be an object")
    unknown = set(expect) - EXPECT_KEYS
    if unknown:
        raise ManifestError(f"unknown keys in {label}: {sorted(unknown)}")
    exit_value = expect.get("exit", 0)
    if isinstance(exit_value, bool) or exit_value not in (0, "nonzero"):
        raise ManifestError(f"{label}.exit must be 0 or 'nonzero'")
    if "patterns" in expect:
        _validate_pattern_list(expect["patterns"], f"{label}.patterns", required=exit_value == "nonzero")
    if exit_value == "nonzero":
        extra = set(expect) - {"exit", "patterns"}
        if extra:
            raise ManifestError(f"{label} rejection cases only declare exit and patterns: {sorted(extra)}")
        if not expect.get("patterns"):
            raise ManifestError(f"{label} rejection cases require patterns")
        return
    pages = expect.get("pages")
    if isinstance(pages, bool) or not isinstance(pages, int) or pages < 1:
        raise ManifestError(f"{label}.pages must be a positive integer")
    text = expect.get("text")
    if not isinstance(text, list) or not text or any(not isinstance(item, str) or not item.strip() for item in text):
        raise ManifestError(f"{label}.text must be a nonempty list of nonempty strings")
    if "sha256" in expect and not (isinstance(expect["sha256"], str) and SHA256_PATTERN.fullmatch(expect["sha256"])):
        raise ManifestError(f"{label}.sha256 must be 64 lowercase hexadecimal digits")
    if "geometry" in expect:
        _validate_geometry(expect["geometry"], f"{label}.geometry")
    for key in ("links", "bookmarks"):
        if key in expect and (isinstance(expect[key], bool) or not isinstance(expect[key], int) or expect[key] < 0):
            raise ManifestError(f"{label}.{key} must be a nonnegative integer")
    if "fonts_embedded" in expect and not isinstance(expect["fonts_embedded"], bool):
        raise ManifestError(f"{label}.fonts_embedded must be a boolean")


def _validate_reference(reference, case_id: str, expect_exit) -> None:
    label = f"case {case_id} reference"
    if not isinstance(reference, dict):
        raise ManifestError(f"{label} must be an object")
    unknown = set(reference) - REFERENCE_KEYS
    if unknown:
        raise ManifestError(f"unknown keys in {label}: {sorted(unknown)}")
    if reference.get("engine") != "pdflatex":
        raise ManifestError(f"{label}.engine must be 'pdflatex'")
    reject = expect_exit == "nonzero"
    passes = reference.get("passes", 1 if reject else 2)
    if isinstance(passes, bool) or not isinstance(passes, int) or not 1 <= passes <= 8:
        raise ManifestError(f"{label}.passes must be an integer from 1 to 8")
    if "bibtex" in reference and not isinstance(reference["bibtex"], bool):
        raise ManifestError(f"{label}.bibtex must be a boolean")
    if reference.get("bibtex") and reject:
        raise ManifestError(f"{label} cannot combine bibtex with a rejection expectation")
    if reject and passes != 1:
        raise ManifestError(f"{label} rejection cases run a single reference pass")
    ignore = reference.get("ignore", {})
    if not isinstance(ignore, dict):
        raise ManifestError(f"{label}.ignore must be an object")
    for check, reason in ignore.items():
        if check not in REFERENCE_CHECKS:
            raise ManifestError(f"{label}.ignore has unknown check: {check!r}")
        if not isinstance(reason, str) or not reason.strip():
            raise ManifestError(f"{label}.ignore[{check!r}] needs a nonempty documented reason")
    ref_exit = reference.get("expect_exit", 0)
    if isinstance(ref_exit, bool) or ref_exit not in (0, "nonzero"):
        raise ManifestError(f"{label}.expect_exit must be 0 or 'nonzero'")
    if (expect_exit == "nonzero") != (ref_exit == "nonzero"):
        raise ManifestError(f"{label}.expect_exit must match the case expect.exit classification")
    if "patterns" in reference:
        _validate_pattern_list(reference["patterns"], f"{label}.patterns", required=ref_exit == "nonzero")
    elif ref_exit == "nonzero":
        raise ManifestError(f"{label} rejection requires patterns")


def validate_manifest(data, root: Path) -> list[dict]:
    if not isinstance(data, dict):
        raise ManifestError("manifest must be a JSON object")
    unknown = set(data) - {"version", "description", "cases"}
    if unknown:
        raise ManifestError(f"unknown manifest keys: {sorted(unknown)}")
    if isinstance(data.get("version"), bool) or data.get("version") != MANIFEST_VERSION:
        raise ManifestError(f"manifest version must be {MANIFEST_VERSION}")
    if "description" in data and not isinstance(data["description"], str):
        raise ManifestError("manifest description must be a string")
    cases = data.get("cases")
    if not isinstance(cases, list) or not cases:
        raise ManifestError("manifest cases must be a nonempty list")
    seen = set()
    validated = []
    for index, case in enumerate(cases):
        where = f"cases[{index}]"
        if not isinstance(case, dict):
            raise ManifestError(f"{where} must be an object")
        unknown = set(case) - CASE_KEYS
        if unknown:
            raise ManifestError(f"unknown keys in {where}: {sorted(unknown)}")
        for key in ("id", "group", "profile", "path", "workspace", "expect"):
            if key not in case:
                raise ManifestError(f"{where} is missing required key {key!r}")
        case_id = case["id"]
        if not isinstance(case_id, str) or not ID_PATTERN.fullmatch(case_id):
            raise ManifestError(f"{where}.id must match {ID_PATTERN.pattern}")
        if case_id in seen:
            raise ManifestError(f"duplicate case id: {case_id}")
        seen.add(case_id)
        if not isinstance(case["group"], str) or not GROUP_PATTERN.fullmatch(case["group"]):
            raise ManifestError(f"case {case_id}.group must match {GROUP_PATTERN.pattern}")
        if case["profile"] not in PROFILES:
            raise ManifestError(f"case {case_id}.profile must be one of {sorted(PROFILES)}")
        if "description" in case and not isinstance(case["description"], str):
            raise ManifestError(f"case {case_id}.description must be a string")
        workspace = _validate_repo_path(case["workspace"], root, kind="directory", label=f"case {case_id} workspace")
        if workspace == root.resolve():
            raise ManifestError(f"case {case_id}.workspace must not be the repository root")
        source = _validate_repo_path(case["path"], root, kind="file", label=f"case {case_id} path")
        if source.suffix != ".tex":
            raise ManifestError(f"case {case_id}.path must be a .tex source")
        if source.parent != workspace:
            raise ManifestError(f"case {case_id}.path must be directly inside its workspace")
        for entry in workspace.rglob("*"):
            if entry.is_symlink():
                raise ManifestError(f"case {case_id}.workspace contains a symlink: {_display_path(entry, root)}")
        options = case.get("options", [])
        if not isinstance(options, list) or any(
                not isinstance(option, str) or not option or "\x00" in option or "\n" in option or "\r" in option
                for option in options):
            raise ManifestError(f"case {case_id}.options must be a list of nonempty single-line strings")
        for option in options:
            if option in RESERVED_OPTIONS or any(option.startswith(flag + "=") for flag in RESERVED_OPTIONS):
                raise ManifestError(f"case {case_id}.options cannot override runner flag {option!r}")
        timeout = case.get("timeout", DEFAULT_TIMEOUT)
        if isinstance(timeout, bool) or not isinstance(timeout, (int, float)) or not 0 < timeout <= MAX_TIMEOUT:
            raise ManifestError(f"case {case_id}.timeout must be in (0, {MAX_TIMEOUT}]")
        if "skip" in case and (not isinstance(case["skip"], str) or not case["skip"].strip()):
            raise ManifestError(f"case {case_id}.skip must be a nonempty reason string")
        _validate_expect(case["expect"], case_id)
        if "reference" in case:
            _validate_reference(case["reference"], case_id, case["expect"].get("exit", 0))
        validated.append(case)
    return validated


def load_manifest(path: Path, root: Path | None = None) -> dict:
    root = ROOT if root is None else root
    path = Path(path)
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise ManifestError(f"missing manifest: {path}") from error
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise ManifestError(f"invalid manifest JSON in {path}: {error}") from error
    cases = validate_manifest(data, root)
    return {
        "description": data.get("description", ""),
        "cases": cases,
        "sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(),
    }


def _normalize_text(value: str) -> str:
    return " ".join(value.split())


def _round_list(values, digits: int = 3) -> list[float]:
    return [round(float(value), digits) for value in values]


def _normalize_link(link: dict) -> dict:
    result = {}
    for key in ("kind", "page", "nameddest", "uri", "file", "zoom"):
        value = link.get(key)
        if value is not None and value != "":
            result[key] = round(float(value), 3) if key == "zoom" else value
    for key in ("from", "to"):
        value = link.get(key)
        if value is not None:
            result[key] = _round_list(value)
    return result


def _normalize_outline(doc, pymupdf) -> list[dict]:
    outline = []
    for level, title, page, target in doc.get_toc(simple=False):
        destination = {}
        for key in ("kind", "page", "nameddest", "name", "zoom"):
            value = target.get(key)
            if value is not None and value != "":
                destination[key] = round(float(value), 3) if key == "zoom" else value
        if target.get("to") is not None:
            destination["to"] = _round_list(target["to"])
        outline.append({"level": level, "title": title, "page": page, "dest": destination})
    return outline


def _observe_fonts(doc, page, cache: dict) -> list[dict]:
    entries = set()
    for item in page.get_fonts(full=True):
        xref, _, kind, basefont = item[:4]
        name = re.sub(r"^[A-Z]{6}\+", "", basefont or "")
        key = (xref, kind, name)
        if key not in cache:
            embedded = False
            if xref:
                try:
                    if kind == "Type3":
                        embedded = doc.xref_get_key(xref, "CharProcs")[0] != "null"
                    else:
                        extracted = doc.extract_font(xref)
                        embedded = len(extracted) > 3 and bool(extracted[3])
                except Exception:
                    embedded = False
            cache[key] = embedded
        entries.add((name, kind, cache[key]))
    return [{"name": name, "type": kind, "embedded": embedded}
            for name, kind, embedded in sorted(entries)]


def observe_pdf(path: Path, render_dpi: int = 72) -> dict:
    try:
        import pymupdf
    except ImportError as error:
        raise ToolUnavailable("PyMuPDF is required for local PDF inspection") from error
    path = Path(path)
    if not path.is_file():
        raise PdfError(f"missing PDF output: {path.name}")
    raw = path.read_bytes()
    if not raw.startswith(b"%PDF-") or not raw.rstrip().endswith(b"%%EOF"):
        raise PdfError("invalid PDF header or EOF")
    try:
        doc = pymupdf.open(path)
    except Exception as error:
        raise PdfError(f"cannot open PDF: {error}") from error
    with doc:
        if not doc.is_pdf or doc.needs_pass or doc.is_repaired or not doc.page_count:
            raise PdfError("expected a readable, unrepaired PDF with at least one page")
        text_pages = []
        links_pages = []
        page_sizes = []
        rotations = []
        pages_detail = []
        renders = []
        all_fonts = set()
        font_cache = {}
        for page in doc:
            text = page.get_text()
            normalized = _normalize_text(text)
            text_pages.append(normalized)
            width, height = round(float(page.rect.width), 3), round(float(page.rect.height), 3)
            page_sizes.append([width, height])
            rotations.append(int(page.rotation))
            boxes = {}
            for name in ("mediabox", "cropbox", "bleedbox", "trimbox", "artbox"):
                value = getattr(page, name, None)
                boxes[name] = _round_list(value) if value is not None else None
            links = sorted((_normalize_link(link) for link in page.get_links()),
                           key=lambda entry: json.dumps(entry, sort_keys=True))
            links_pages.append(links)
            fonts = _observe_fonts(doc, page, font_cache)
            all_fonts.update((font["name"], font["type"], font["embedded"]) for font in fonts)
            pix = page.get_pixmap(dpi=render_dpi, colorspace=pymupdf.csRGB, alpha=False)
            renders.append({
                "width": pix.width,
                "height": pix.height,
                "sha256": hashlib.sha256(pix.samples_mv).hexdigest(),
            })
            pages_detail.append({
                "width": width,
                "height": height,
                "rotation": int(page.rotation),
                "boxes": boxes,
                "text_length": len(text),
                "text_sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(),
                "text_excerpt": normalized[:140],
                "link_count": len(links),
                "fonts": fonts,
            })
        if doc.is_repaired:
            raise PdfError("MuPDF repaired the PDF while reading it")
        outline = _normalize_outline(doc, pymupdf)
        fonts = [{"name": name, "type": kind, "embedded": embedded}
                 for name, kind, embedded in sorted(all_fonts)]
        embedded = bool(fonts) and all(font["embedded"] for font in fonts)
        text_normalized = " ".join(text_pages)
        return {
            "sha256": hashlib.sha256(raw).hexdigest(),
            "bytes": len(raw),
            "pages": len(pages_detail),
            "page_sizes": page_sizes,
            "rotations": rotations,
            "pages_detail": pages_detail,
            "text_pages": text_pages,
            "text_normalized": text_normalized,
            "text_sha256": hashlib.sha256(text_normalized.encode("utf-8")).hexdigest(),
            "links_pages": links_pages,
            "link_count": sum(len(links) for links in links_pages),
            "outline": outline,
            "bookmark_count": len(outline),
            "fonts": fonts,
            "fonts_embedded": embedded,
            "render_dpi": render_dpi,
            "renders": renders,
        }


def observation_for_report(observation: dict | None) -> dict | None:
    if observation is None:
        return None
    return {
        "sha256": observation["sha256"],
        "bytes": observation["bytes"],
        "pages": observation["pages"],
        "page_sizes": observation["page_sizes"],
        "rotations": observation["rotations"],
        "text_sha256": observation["text_sha256"],
        "pages_detail": observation["pages_detail"],
        "link_count": observation["link_count"],
        "links_by_page": [len(links) for links in observation["links_pages"]],
        "bookmark_count": observation["bookmark_count"],
        "outline": observation["outline"],
        "fonts": observation["fonts"],
        "fonts_embedded": observation["fonts_embedded"],
        "render_dpi": observation["render_dpi"],
        "renders": observation["renders"],
    }


def compare_expected(observation: dict, expect: dict) -> list[str]:
    errors = []
    if observation["pages"] != expect["pages"]:
        errors.append(f"expected {expect['pages']} pages, observed {observation['pages']}")
    for fragment in expect.get("text", []):
        normalized = _normalize_text(fragment)
        if normalized not in observation["text_normalized"]:
            errors.append(f"missing expected PDF text: {fragment!r}")
    if "sha256" in expect and observation["sha256"] != expect["sha256"]:
        errors.append(f"PDF sha256 expected {expect['sha256']}, observed {observation['sha256']}")
    geometry = expect.get("geometry", {})
    if "page_size_pt" in geometry:
        expected_size = geometry["page_size_pt"]
        for number, (width, height) in enumerate(observation["page_sizes"], 1):
            if abs(width - expected_size[0]) > 0.05 or abs(height - expected_size[1]) > 0.05:
                errors.append(
                    f"page {number} size expected {expected_size[0]}x{expected_size[1]} pt, "
                    f"observed {width}x{height} pt"
                )
    if "page_sizes_pt" in geometry:
        expected_sizes = geometry["page_sizes_pt"]
        if len(expected_sizes) != len(observation["page_sizes"]):
            errors.append(
                f"page size expectation lists {len(expected_sizes)} pages, observed {len(observation['page_sizes'])}"
            )
        for number, (expected_size, (width, height)) in enumerate(
                zip(expected_sizes, observation["page_sizes"]), 1):
            if abs(width - expected_size[0]) > 0.05 or abs(height - expected_size[1]) > 0.05:
                errors.append(
                    f"page {number} size expected {expected_size[0]}x{expected_size[1]} pt, "
                    f"observed {width}x{height} pt"
                )
    if "rotations" in geometry:
        expected_rotations = geometry["rotations"]
        if expected_rotations != observation["rotations"]:
            errors.append(f"page rotations expected {expected_rotations}, observed {observation['rotations']}")
    if "links" in expect and observation["link_count"] != expect["links"]:
        errors.append(f"link count expected {expect['links']}, observed {observation['link_count']}")
    if "bookmarks" in expect and observation["bookmark_count"] != expect["bookmarks"]:
        errors.append(
            f"bookmark count expected {expect['bookmarks']}, observed {observation['bookmark_count']}"
        )
    if expect.get("fonts_embedded") and not observation["fonts_embedded"]:
        errors.append("expected all PDF fonts to be embedded")
    return errors


def matches_patterns(text: str, patterns: list[str]) -> list[str]:
    return [pattern for pattern in patterns if re.search(pattern, text, re.M) is None]


def _close_sequence(left, right, tolerance: float = 0.25) -> bool:
    if left is None or right is None:
        return left == right
    if len(left) != len(right):
        return False
    return all(abs(float(a) - float(b)) <= tolerance for a, b in zip(left, right))


def _field_equal(left, right) -> bool:
    if isinstance(left, (int, float)) and not isinstance(left, bool) and isinstance(right, (int, float)) and not isinstance(right, bool):
        return abs(float(left) - float(right)) <= 0.01
    return left == right


def _links_equivalent(left_pages: list, right_pages: list) -> tuple[bool, list[int]]:
    if len(left_pages) != len(right_pages):
        return False, []
    differing = []
    for page, (left, right) in enumerate(zip(left_pages, right_pages), 1):
        same = len(left) == len(right)
        if same:
            for a, b in zip(left, right):
                if any(not _field_equal(a.get(key), b.get(key))
                       for key in ("kind", "page", "nameddest", "uri", "file", "zoom")):
                    same = False
                    break
                if not _close_sequence(a.get("from"), b.get("from")) or not _close_sequence(a.get("to"), b.get("to")):
                    same = False
                    break
        if not same:
            differing.append(page)
    return not differing, differing


def _outline_equivalent(left: list, right: list) -> bool:
    if len(left) != len(right):
        return False
    for a, b in zip(left, right):
        if a["level"] != b["level"] or a["title"] != b["title"] or a["page"] != b["page"]:
            return False
        dest_a, dest_b = a["dest"], b["dest"]
        for key in ("kind", "page", "nameddest", "name", "zoom"):
            if not _field_equal(dest_a.get(key), dest_b.get(key)):
                return False
        if not _close_sequence(dest_a.get("to"), dest_b.get("to")):
            return False
    return True


def _geometry_equivalent(left: dict, right: dict) -> bool:
    if len(left["pages_detail"]) != len(right["pages_detail"]):
        return False
    for a, b in zip(left["pages_detail"], right["pages_detail"]):
        if a["rotation"] != b["rotation"]:
            return False
        if abs(a["width"] - b["width"]) > 0.05 or abs(a["height"] - b["height"]) > 0.05:
            return False
        for key in ("mediabox", "cropbox", "bleedbox", "trimbox", "artbox"):
            box_a, box_b = a["boxes"].get(key), b["boxes"].get(key)
            if not _close_sequence(box_a, box_b, 0.05):
                return False
    return True


def compare_reference(actual: dict, reference: dict, spec: dict) -> tuple[dict, dict, list[str]]:
    diffs = {}
    if actual["pages"] != reference["pages"]:
        diffs["pages"] = f"expected {reference['pages']} pages, observed {actual['pages']}"
    if not _geometry_equivalent(actual, reference):
        differing = [
            number for number, (a, b) in enumerate(
                zip(actual["pages_detail"], reference["pages_detail"]), 1)
            if a["rotation"] != b["rotation"]
            or abs(a["width"] - b["width"]) > 0.05
            or abs(a["height"] - b["height"]) > 0.05
            or any(not _close_sequence(a["boxes"].get(key), b["boxes"].get(key), 0.05)
                   for key in ("mediabox", "cropbox", "bleedbox", "trimbox", "artbox"))
        ]
        diffs["geometry"] = f"page geometry differs on pages {differing}" if differing else "page count differs"
    if actual["text_pages"] != reference["text_pages"]:
        differing = []
        for number, (a, b) in enumerate(zip(actual["text_pages"], reference["text_pages"]), 1):
            if a != b:
                differing.append(f"page {number}: latech={a[:80]!r} reference={b[:80]!r}")
        if len(actual["text_pages"]) != len(reference["text_pages"]):
            differing.append(f"page count {len(actual['text_pages'])} vs {len(reference['text_pages'])}")
        diffs["text"] = "; ".join(differing[:3]) or "page text differs"
    links_same, link_pages = _links_equivalent(actual["links_pages"], reference["links_pages"])
    if not links_same:
        diffs["links"] = f"links differ on pages {link_pages or 'unknown'}"
    if not _outline_equivalent(actual["outline"], reference["outline"]):
        diffs["toc"] = (
            f"outline differs: latech has {len(actual['outline'])} entries, "
            f"reference has {len(reference['outline'])}"
        )
    if actual["fonts"] != reference["fonts"]:
        diffs["fonts"] = (
            f"fonts differ: latech={actual['fonts']!r} reference={reference['fonts']!r}"
        )
    if actual["renders"] != reference["renders"]:
        differing = [
            number for number, (a, b) in enumerate(zip(actual["renders"], reference["renders"]), 1)
            if a != b
        ]
        if len(actual["renders"]) != len(reference["renders"]):
            differing.append("page-count")
        diffs["render"] = f"{actual['render_dpi']} dpi rendered pixels differ on pages {differing}"
    ignored_spec = spec.get("ignore", {})
    ignored = {}
    errors = []
    for check in REFERENCE_CHECKS:
        if check in diffs:
            if check in ignored_spec:
                ignored[check] = {"reason": ignored_spec[check], "difference": diffs[check]}
            else:
                errors.append(f"reference {check} differs: {diffs[check]}")
    return diffs, ignored, errors


def _read_text(path: Path, limit: int = 1024 * 1024) -> str:
    try:
        with path.open("rb") as handle:
            data = handle.read(limit)
    except OSError:
        return ""
    return data.decode("utf-8", errors="replace")


def _excerpt(path: Path, chars: int = EXCERPT_CHARS) -> str:
    text = _read_text(path)
    if len(text) <= chars:
        return text
    return text[-chars:]


def _stop_process_tree(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    if os.name == "nt":
        subprocess.run(["taskkill.exe", "/PID", str(proc.pid), "/T", "/F"],
                       capture_output=True, timeout=10)
        return
    try:
        os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
    except ProcessLookupError:
        return
    try:
        proc.wait(timeout=2)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except ProcessLookupError:
            pass
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()


def run_command(command: list[str], cwd: Path, timeout: float, stdout_path: Path,
                stderr_path: Path, env: dict | None = None) -> dict:
    stdout_path.parent.mkdir(parents=True, exist_ok=True)
    stderr_path.parent.mkdir(parents=True, exist_ok=True)
    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0) if os.name == "nt" else 0
    started = time.monotonic()
    timed_out = False
    log_limit = False
    with stdout_path.open("wb") as stdout_file, stderr_path.open("wb") as stderr_file:
        proc = subprocess.Popen(
            command, cwd=cwd, stdout=stdout_file, stderr=stderr_file, env=env,
            start_new_session=os.name != "nt", creationflags=creationflags,
        )
        try:
            while True:
                try:
                    proc.wait(timeout=0.05)
                    break
                except subprocess.TimeoutExpired:
                    if time.monotonic() - started > timeout:
                        timed_out = True
                        break
                    if (stdout_path.stat().st_size > MAX_LOG_BYTES
                            or stderr_path.stat().st_size > MAX_LOG_BYTES):
                        log_limit = True
                        break
        finally:
            if proc.poll() is None:
                _stop_process_tree(proc)
        return {
            "exit": proc.returncode,
            "timedOut": timed_out,
            "logLimit": log_limit,
            "stdoutLog": stdout_path,
            "stderrLog": stderr_path,
            "stdout": _excerpt(stdout_path),
            "stderr": _excerpt(stderr_path),
        }


def _resolve_executable(value: str | Path, label: str) -> Path:
    path = Path(value).expanduser()
    if not path.is_file():
        raise ManifestError(f"missing {label}: {path}")
    if os.name != "nt" and not os.access(path, os.X_OK):
        raise ManifestError(f"{label} is not executable: {path}")
    # Keep symlink names such as pdflatex because pdfTeX selects its format by argv[0].
    return Path(os.path.normpath(str(path.absolute())))


def resolve_reference(explicit: str | Path | None) -> Path | None:
    if explicit is not None:
        return _resolve_executable(explicit, "reference binary")
    found = shutil.which("pdflatex")
    return Path(os.path.normpath(str(Path(found).absolute()))) if found else None


def resolve_bibtex(reference: Path | None) -> Path | None:
    if reference is None:
        return None
    sibling = reference.with_name("bibtex" + (".exe" if os.name == "nt" else ""))
    if sibling.is_file():
        return sibling
    found = shutil.which("bibtex")
    return Path(os.path.normpath(str(Path(found).absolute()))) if found else None


def _reference_info(reference: Path | None, bibtex: Path | None) -> dict:
    if reference is None:
        return {"available": False, "reason": "pdflatex was not found on PATH and no --reference-bin was given"}
    try:
        version = subprocess.run(
            [str(reference), "--version"], capture_output=True, text=True, timeout=10,
            check=False,
        )
        first_line = (version.stdout or version.stderr).splitlines()
        version_text = first_line[0] if first_line else ""
    except (OSError, subprocess.SubprocessError):
        version_text = ""
    return {
        "available": True,
        "path": str(reference),
        "sha256": _sha256(reference),
        "version": version_text,
        "bibtex": str(bibtex) if bibtex else None,
    }


def _results_path(output: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(output.resolve()).as_posix()
    except ValueError:
        return str(path)


def _reference_env() -> dict:
    env = dict(os.environ)
    env["SOURCE_DATE_EPOCH"] = REFERENCE_EPOCH
    env["FORCE_SOURCE_DATE"] = "1"
    return env


def _run_reference(case: dict, context: dict, work: Path, artifacts: Path) -> tuple[dict, dict | None, list[str]]:
    spec = case["reference"]
    source_name = Path(case["path"]).relative_to(Path(case["workspace"])).as_posix()
    stem = Path(source_name).stem
    reject = spec.get("expect_exit", 0) == "nonzero"
    passes = 1 if reject else spec.get("passes", 2)
    commands = []
    output_texts = []
    env = _reference_env()
    for index in range(1, passes + 1):
        command = [
            str(context["reference"]), "-no-shell-escape", "-interaction=nonstopmode",
            "-halt-on-error", source_name,
        ]
        stdout_path = artifacts / f"reference-pass-{index}.stdout.log"
        stderr_path = artifacts / f"reference-pass-{index}.stderr.log"
        process = run_command(command, work, context["timeout"], stdout_path, stderr_path, env)
        record = {
            "command": command,
            "exit": process["exit"],
            "timedOut": process["timedOut"],
            "logLimit": process["logLimit"],
            "stdoutLog": _results_path(context["output"], stdout_path),
            "stderrLog": _results_path(context["output"], stderr_path),
        }
        commands.append(record)
        output_texts.extend([_read_text(stdout_path), _read_text(stderr_path)])
        if process["timedOut"] or process["logLimit"]:
            reason = "reference timed out" if process["timedOut"] else "reference exceeded log limit"
            return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
        if reject:
            if process["exit"] == 0:
                reason = "reference succeeded but rejection was expected"
                return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
            missing = matches_patterns("\n".join(output_texts), spec.get("patterns", []))
            if missing:
                reason = f"reference missing expected rejection pattern(s): {missing}"
                return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
            return {"requested": True, "status": "rejected", "commands": commands}, None, []
        if process["exit"] != 0:
            reason = f"reference exited with status {process['exit']}"
            return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
        if spec.get("bibtex") and index < passes:
            if context["bibtex"] is None:
                reason = "reference bibtex tool is unavailable"
                return {"requested": True, "status": "skipped", "reason": reason, "commands": commands}, None, []
            bib_command = [str(context["bibtex"]), stem]
            bib_stdout = artifacts / f"reference-bibtex-{index}.stdout.log"
            bib_stderr = artifacts / f"reference-bibtex-{index}.stderr.log"
            bib_process = run_command(bib_command, work, context["timeout"], bib_stdout, bib_stderr, env)
            commands.append({
                "command": bib_command,
                "exit": bib_process["exit"],
                "timedOut": bib_process["timedOut"],
                "logLimit": bib_process["logLimit"],
                "stdoutLog": _results_path(context["output"], bib_stdout),
                "stderrLog": _results_path(context["output"], bib_stderr),
            })
            output_texts.extend([_read_text(bib_stdout), _read_text(bib_stderr)])
            if bib_process["timedOut"] or bib_process["logLimit"] or bib_process["exit"] != 0:
                reason = f"reference bibtex failed with status {bib_process['exit']}"
                return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
    if spec.get("patterns"):
        missing = matches_patterns("\n".join(output_texts), spec["patterns"])
        if missing:
            reason = f"reference missing expected pattern(s): {missing}"
            return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
    pdf_path = work / f"{stem}.pdf"
    if not pdf_path.is_file():
        reason = f"reference exited 0 without writing {stem}.pdf"
        return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
    artifact_pdf = artifacts / "reference.pdf"
    shutil.copy2(pdf_path, artifact_pdf)
    try:
        observation = observe_pdf(artifact_pdf, context["render_dpi"])
    except (ToolUnavailable, PdfError) as error:
        reason = f"reference PDF observation failed: {error}"
        return {"requested": True, "status": "failed", "reason": reason, "commands": commands}, None, [reason]
    return {"requested": True, "status": "pending", "commands": commands}, observation, []


def execute_case(case: dict, context: dict) -> dict:
    case_id = case["id"]
    output: Path = context["output"]
    artifacts = output / "cases" / case_id
    if artifacts.exists():
        shutil.rmtree(artifacts)
    artifacts.mkdir(parents=True)
    work_root = output / "work" / case_id
    if work_root.exists():
        shutil.rmtree(work_root)
    result = {
        "id": case_id,
        "group": case["group"],
        "profile": case["profile"],
        "description": case.get("description", ""),
        "status": None,
        "reason": None,
        "errors": [],
        "compile": None,
        "observed": None,
        "reference": None,
        "artifacts": {},
    }
    if case.get("skip"):
        result["status"] = "SKIP"
        result["reason"] = f"manifest skip: {case['skip']}"
        if "reference" in case:
            result["reference"] = {"requested": True, "status": "skipped", "reason": "case skipped"}
        return result
    if "reference" in case and context["reference"] is None:
        result["status"] = "SKIP"
        result["reason"] = "reference tool unavailable: pdflatex not found"
        result["reference"] = {"requested": True, "status": "skipped", "reason": result["reason"]}
        return result
    root = context["root"]
    source = (root / case["path"]).resolve()
    workspace = (root / case["workspace"]).resolve()
    source_rel = source.relative_to(workspace).as_posix()
    timeout = min(float(case.get("timeout", DEFAULT_TIMEOUT)), context["timeout"])
    try:
        latech_work = work_root / "latech"
        latech_work.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(workspace, latech_work)
        if case["profile"] == "build":
            command = [str(context["binary"]), "build", source_rel, "-o", "latech.pdf"]
            if context["texlive_root"] is not None:
                command += ["--texlive-root", str(context["texlive_root"])]
            for tree in context["texmf_trees"]:
                command += ["--texmf-tree", str(tree)]
        else:
            command = [str(context["binary"]), "compile", source_rel, "-o", "latech.pdf"]
        command += list(case.get("options", []))
        stdout_path = artifacts / "latech.stdout.log"
        stderr_path = artifacts / "latech.stderr.log"
        process = run_command(command, latech_work, timeout, stdout_path, stderr_path)
        compile_record = {
            "command": command,
            "exit": process["exit"],
            "timedOut": process["timedOut"],
            "logLimit": process["logLimit"],
            "stdoutLog": _results_path(output, stdout_path),
            "stderrLog": _results_path(output, stderr_path),
        }
        result["compile"] = compile_record
        output_pdf = latech_work / "latech.pdf"
        if output_pdf.is_file():
            artifact_pdf = artifacts / "latech.pdf"
            shutil.copy2(output_pdf, artifact_pdf)
            result["artifacts"]["latechPdf"] = _results_path(output, artifact_pdf)
        if process["timedOut"]:
            result["status"] = "FAIL"
            result["reason"] = f"latech timed out after {timeout:g} seconds"
            return result
        if process["logLimit"]:
            result["status"] = "FAIL"
            result["reason"] = "latech output exceeded the log limit"
            return result
        expect = case["expect"]
        if expect.get("exit", 0) == "nonzero":
            if process["exit"] == 0:
                result["status"] = "FAIL"
                result["reason"] = "expected rejection but latech exited 0"
                return result
            combined = _read_text(stdout_path) + "\n" + _read_text(stderr_path)
            missing = matches_patterns(combined, expect["patterns"])
            if missing:
                result["status"] = "FAIL"
                result["reason"] = "missing rejection diagnostic pattern(s)"
                result["errors"] = [f"missing pattern: {pattern}" for pattern in missing]
                return result
            if "reference" in case:
                reference_work = work_root / "reference"
                shutil.copytree(workspace, reference_work)
                reference_result, _, ref_errors = _run_reference(case, context, reference_work, artifacts)
                result["reference"] = reference_result
                if ref_errors:
                    result["status"] = "FAIL"
                    result["reason"] = reference_result.get("reason", "reference rejection mismatch")
                    result["errors"] = ref_errors
                    return result
                result["artifacts"]["referenceStatus"] = reference_result["status"]
            result["status"] = "REJECTED"
            return result
        if process["exit"] != 0:
            result["status"] = "FAIL"
            result["reason"] = f"latech exited with status {process['exit']}"
            return result
        if "latechPdf" not in result["artifacts"]:
            result["status"] = "FAIL"
            result["reason"] = "latech exited 0 without writing latech.pdf"
            return result
        if expect.get("patterns"):
            combined = _read_text(stdout_path) + "\n" + _read_text(stderr_path)
            missing = matches_patterns(combined, expect["patterns"])
            if missing:
                result["status"] = "FAIL"
                result["reason"] = "missing expected output pattern(s)"
                result["errors"] = [f"missing pattern: {pattern}" for pattern in missing]
                return result
        try:
            observation = observe_pdf(artifacts / "latech.pdf", context["render_dpi"])
        except ToolUnavailable as error:
            result["status"] = "SKIP"
            result["reason"] = f"PDF inspection tool unavailable: {error}"
            return result
        except PdfError as error:
            result["status"] = "FAIL"
            result["reason"] = f"invalid output PDF: {error}"
            return result
        result["observed"] = observation_for_report(observation)
        expected_errors = compare_expected(observation, expect)
        if expected_errors:
            result["status"] = "FAIL"
            result["reason"] = "output expectation mismatch"
            result["errors"] = expected_errors
            return result
        if "reference" not in case:
            result["status"] = "PASS"
            return result
        reference_work = work_root / "reference"
        shutil.copytree(workspace, reference_work)
        reference_result, reference_observation, reference_errors = _run_reference(
            case, context, reference_work, artifacts)
        if reference_result.get("status") == "skipped":
            result["status"] = "SKIP"
            result["reason"] = reference_result.get("reason", "reference skipped")
            result["reference"] = reference_result
            return result
        result["reference"] = reference_result
        if reference_errors:
            result["status"] = "FAIL"
            result["reason"] = reference_result.get("reason", "reference failed")
            result["errors"] = reference_errors
            return result
        if reference_observation is None:
            result["status"] = "FAIL"
            result["reason"] = "missing reference observation"
            return result
        result["reference"]["observed"] = observation_for_report(reference_observation)
        result["reference"]["artifacts"] = {"pdf": _results_path(output, artifacts / "reference.pdf")}
        diffs, ignored, comparison_errors = compare_reference(
            observation, reference_observation, case["reference"])
        result["reference"]["diffs"] = diffs
        result["reference"]["ignored"] = ignored
        if comparison_errors:
            result["reference"]["status"] = "different"
            result["status"] = "FAIL"
            result["reason"] = "reference output mismatch"
            result["errors"] = comparison_errors
            return result
        result["reference"]["status"] = "matched-ignoring" if ignored else "matched"
        result["status"] = "PASS"
        return result
    finally:
        shutil.rmtree(work_root, ignore_errors=True)


def _reference_counts(results: list[dict]) -> dict:
    counts = {
        "requested": 0,
        "matched": 0,
        "matchedWithIgnored": 0,
        "rejected": 0,
        "different": 0,
        "failed": 0,
        "skipped": 0,
        "ignoredChecks": 0,
    }
    for result in results:
        reference = result.get("reference")
        if not reference or not reference.get("requested"):
            continue
        counts["requested"] += 1
        status = reference.get("status")
        if status == "matched":
            counts["matched"] += 1
        elif status == "matched-ignoring":
            counts["matchedWithIgnored"] += 1
        elif status == "rejected":
            counts["rejected"] += 1
        elif status == "different":
            counts["different"] += 1
        elif status == "failed":
            counts["failed"] += 1
        elif status == "skipped":
            counts["skipped"] += 1
        ignored = reference.get("ignored") or {}
        counts["ignoredChecks"] += len(ignored)
    return counts


def summarize(results: list[dict], manifest: dict, selected: list[dict], context: dict,
              manifest_path: Path, root: Path, args) -> tuple[dict, str]:
    status_keys = {
        "PASS": "passed",
        "REJECTED": "rejected",
        "SKIP": "skipped",
        "FAIL": "failed",
    }
    counts = {"total": len(results), "passed": 0, "rejected": 0, "skipped": 0, "failed": 0}
    groups = {}
    for result in results:
        key = status_keys[result["status"]]
        counts[key] += 1
        group = groups.setdefault(
            result["group"], {"total": 0, "passed": 0, "rejected": 0, "skipped": 0, "failed": 0})
        group["total"] += 1
        group[key] += 1
    reference_counts = _reference_counts(results)
    manifest_label = _display_path(manifest_path, root)
    report = {
        "version": 1,
        "manifest": {
            "path": manifest_label,
            "sha256": manifest["sha256"],
            "cases": len(manifest["cases"]),
        },
        "scope": {
            "manifestCases": len(manifest["cases"]),
            "selectedCases": len(selected),
            "caseIds": [case["id"] for case in selected],
            "filter": args.filter,
            "limit": args.limit,
        },
        "binary": {
            "path": str(context["binary"]),
            "sha256": _sha256(context["binary"]),
            "bytes": context["binary"].stat().st_size,
        },
        "reference": context["referenceInfo"],
        "texlive": {
            "root": str(context["texlive_root"]) if context["texlive_root"] else None,
            "trees": [str(tree) for tree in context["texmf_trees"]],
        },
        "renderDpi": context["render_dpi"],
        "counts": counts,
        "groups": groups,
        "referenceCounts": reference_counts,
        "cases": results,
    }
    lines = [
        "Document matrix",
        f"Manifest: {manifest_label} sha256={manifest['sha256']}",
        f"Binary: {context['binary']} sha256={report['binary']['sha256']}",
    ]
    if context["referenceInfo"].get("available"):
        lines.append(
            f"Reference: {context['referenceInfo']['path']} "
            f"sha256={context['referenceInfo']['sha256']} "
            f"version={context['referenceInfo'].get('version', '')!r}"
        )
    else:
        lines.append(f"Reference: unavailable ({context['referenceInfo'].get('reason', '')})")
    lines.append(
        f"TeX Live: root={report['texlive']['root']} trees={report['texlive']['trees']}"
    )
    scope = report["scope"]
    lines.append(
        f"Selected: {scope['selectedCases']} of {scope['manifestCases']} cases "
        f"(filter={scope['filter']!r}, limit={scope['limit']!r})"
    )
    lines.append(
        f"Counts: total={counts['total']} pass={counts['passed']} reject={counts['rejected']} "
        f"skip={counts['skipped']} fail={counts['failed']}"
    )
    lines.append(
        "Reference counts: "
        f"requested={reference_counts['requested']} matched={reference_counts['matched']} "
        f"matched-with-ignored={reference_counts['matchedWithIgnored']} "
        f"rejected={reference_counts['rejected']} different={reference_counts['different']} "
        f"failed={reference_counts['failed']} skipped={reference_counts['skipped']} "
        f"ignored-checks={reference_counts['ignoredChecks']}"
    )
    lines.append("Groups:")
    for group in sorted(groups):
        row = groups[group]
        lines.append(
            f"  {group}: total={row['total']} pass={row['passed']} reject={row['rejected']} "
            f"skip={row['skipped']} fail={row['failed']}"
        )
    lines.append("Cases:")
    for result in results:
        suffix = ""
        reference = result.get("reference") or {}
        ignored = reference.get("ignored") or {}
        if ignored:
            suffix += f" (reference ignored: {', '.join(sorted(ignored))})"
        if result["status"] in ("SKIP", "FAIL"):
            detail = result.get("reason") or ""
            if result.get("errors"):
                detail = (detail + "; " if detail else "") + "; ".join(result["errors"][:3])
            suffix += f": {detail}"
        lines.append(f"  {result['status']} {result['id']}{suffix}")
    return report, "\n".join(lines) + "\n"


def main(argv: list[str] | None = None, root: Path | None = None) -> int:
    root = ROOT if root is None else Path(root)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=None,
                        help="explicit matrix manifest; defaults to conformance/document-matrix.json")
    parser.add_argument("--binary", required=True,
                        help="explicit prebuilt release Latech executable; never builds silently")
    parser.add_argument("--reference-bin", default=None,
                        help="explicit pdflatex executable; otherwise pdflatex is used when found on PATH")
    parser.add_argument("--texlive-root", type=Path, default=None,
                        help="explicit TeX Live root passed to build cases")
    parser.add_argument("--texmf-tree", type=Path, action="append", default=[],
                        help="additional indexed TeX tree passed to build cases; repeatable")
    parser.add_argument("--output", type=Path, default=None,
                        help="report and artifact directory; defaults to target/document-matrix")
    parser.add_argument("--case", action="append", default=[],
                        help="exact case id to run; repeatable")
    parser.add_argument("--filter", default=None,
                        help="substring filter over case id, group and description")
    parser.add_argument("--limit", type=int, default=None,
                        help="limit the number of selected cases")
    parser.add_argument("--timeout", type=float, default=MAX_TIMEOUT,
                        help=f"per-process timeout cap in seconds (default {MAX_TIMEOUT:g})")
    parser.add_argument("--render-dpi", type=int, default=72,
                        help="PDF raster comparison resolution (default 72)")
    parser.add_argument("--strict", action="store_true",
                        help="return nonzero when any case is skipped")
    parser.add_argument("--quiet", action="store_true", help="suppress per-case progress lines")
    args = parser.parse_args(argv)
    try:
        if args.limit is not None and args.limit < 1:
            raise ManifestError("--limit must be at least 1")
        if not 0 < args.timeout <= MAX_TIMEOUT:
            raise ManifestError(f"--timeout must be in (0, {MAX_TIMEOUT}]")
        if not 1 <= args.render_dpi <= 600:
            raise ManifestError("--render-dpi must be in 1..600")
        manifest_path = Path(args.manifest) if args.manifest else root / "conformance/document-matrix.json"
        manifest = load_manifest(manifest_path, root=root)
        binary = _resolve_executable(args.binary, "Latech binary")
        reference = resolve_reference(args.reference_bin)
        bibtex = resolve_bibtex(reference)
        texlive_root = None
        if args.texlive_root is not None:
            texlive_root = args.texlive_root.expanduser()
            if not texlive_root.is_dir():
                raise ManifestError(f"missing TeX Live root: {texlive_root}")
            texlive_root = texlive_root.resolve()
        texmf_trees = []
        for tree in args.texmf_tree:
            resolved_tree = tree.expanduser()
            if not resolved_tree.is_dir():
                raise ManifestError(f"missing TeX tree: {resolved_tree}")
            texmf_trees.append(resolved_tree.resolve())
        cases = manifest["cases"]
        case_ids = {case["id"] for case in cases}
        if args.case:
            unknown = sorted(set(args.case) - case_ids)
            if unknown:
                raise ManifestError(f"unknown case id(s): {', '.join(unknown)}")
            requested = set(args.case)
            selected = [case for case in cases if case["id"] in requested]
        else:
            selected = list(cases)
        if args.filter:
            needle = args.filter.lower()
            selected = [
                case for case in selected
                if needle in case["id"].lower() or needle in case["group"].lower()
                or needle in case.get("description", "").lower()
            ]
        if args.limit is not None:
            selected = selected[:args.limit]
        if not selected:
            raise ManifestError("no cases selected")
        output = (args.output.expanduser() if args.output else root / "target/document-matrix").resolve()
        output.mkdir(parents=True, exist_ok=True)
        context = {
            "root": root,
            "binary": binary,
            "reference": reference,
            "bibtex": bibtex,
            "referenceInfo": _reference_info(reference, bibtex),
            "texlive_root": texlive_root,
            "texmf_trees": texmf_trees,
            "output": output,
            "timeout": args.timeout,
            "render_dpi": args.render_dpi,
        }
        results = []
        for index, case in enumerate(selected, 1):
            if not args.quiet:
                print(f"[{index}/{len(selected)}] {case['id']}", flush=True)
            try:
                result = execute_case(case, context)
            except Exception as error:
                result = {
                    "id": case["id"],
                    "group": case["group"],
                    "profile": case["profile"],
                    "description": case.get("description", ""),
                    "status": "FAIL",
                    "reason": f"internal error: {type(error).__name__}: {error}",
                    "errors": [str(error)],
                    "compile": None,
                    "observed": None,
                    "reference": None,
                    "artifacts": {},
                }
            results.append(result)
            if not args.quiet:
                suffix = f" ({result['reason']})" if result.get("reason") else ""
                print(f"  {result['status']} {case['id']}{suffix}", flush=True)
        report, summary = summarize(
            results, manifest, selected, context, manifest_path, root, args)
        (output / "report.json").write_text(
            json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        (output / "summary.txt").write_text(summary, encoding="utf-8")
        print(summary, end="")
    except ManifestError as error:
        print(f"document-matrix: error: {error}", file=sys.stderr)
        return 2
    if report["counts"]["failed"]:
        return 1
    if args.strict and report["counts"]["skipped"]:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

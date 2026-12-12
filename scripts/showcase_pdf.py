"""Verify complete gallery PDFs and render individual PNG previews."""

import json
from contextlib import contextmanager
from hashlib import sha256
from pathlib import Path

import pymupdf


@contextmanager
def _pdf(path):
    with pymupdf.open(path) as doc:
        if not doc.is_pdf or doc.needs_pass or doc.is_repaired or not doc.page_count:
            raise ValueError("Expected a readable, unrepaired PDF with pages")
        yield doc
        if doc.is_repaired:
            raise ValueError("MuPDF repaired the PDF while reading it")


def _signature(value) -> str:
    data = json.dumps(value, default=list, sort_keys=True, separators=(",", ":"))
    return sha256(data.encode()).hexdigest()


def _destination(fields: dict) -> dict:
    return {key: value for key, value in fields.items() if key not in {"xref", "id"}}


def inspect_pdf(path: str | Path) -> dict:
    """Hash ordered page text, links, outline and full uncropped RGB rasters."""
    dpi = 144
    with _pdf(path) as doc:
        outline = [
            [level, title, page, _destination(target)]
            for level, title, page, target in doc.get_toc(simple=False)
        ]
        texts, links, details = [], [], []
        for page in doc:
            text = page.get_text()
            if "??" in text:
                raise ValueError(f"Unresolved reference on page {page.number + 1}")
            texts.append(text)
            links.append([_destination(link) for link in page.get_links()])
            pix = page.get_pixmap(dpi=dpi, colorspace=pymupdf.csRGB, alpha=False)
            rgb = pix.samples
            if rgb.count(rgb[:3]) == pix.width * pix.height:
                raise ValueError(f"Blank page {page.number + 1}")
            details.append({
                "size_pt": [page.rect.width, page.rect.height],
                "width": pix.width,
                "height": pix.height,
                "rgb_sha256": sha256(rgb).hexdigest(),
            })
        if len(details) != doc.page_count or not any(text.strip() for text in texts):
            raise ValueError("Incomplete PDF or missing extractable text")
        return {
            "pages": len(details),
            "links": sum(map(len, links)),
            "bookmarks": len(outline),
            "text_chars": sum(map(len, texts)),
            "text_sha256": _signature(texts),
            "links_sha256": _signature(links),
            "outline_sha256": _signature(outline),
            "dpi": dpi,
            "page_details": details,
        }


def _frame(page: pymupdf.Page) -> pymupdf.Rect:
    rect = page.rect
    # Keep slide titles centered even when the navigation buttons hug one edge.
    if rect.width >= rect.height:
        return rect
    pix = page.get_pixmap(dpi=144, colorspace=pymupdf.csRGB, alpha=False)
    rgb = pix.samples
    left, top, right, bottom = pix.width, pix.height, 0, 0
    for y in range(pix.height):
        row = rgb[y * pix.stride:(y + 1) * pix.stride]
        end = len(row.rstrip(b"\xff"))
        if end:
            start = len(row) - len(row.lstrip(b"\xff"))
            left = min(left, start // 3)
            right = max(right, (end + 2) // 3)
            top = min(top, y)
            bottom = y + 1
    if not bottom:
        raise ValueError(f"Blank page {page.number + 1}")
    margin = rect.width * 0.035
    ink = pymupdf.Rect(left, top, right, bottom) / 2
    return rect & (ink + (-margin, -margin, margin, margin))


def preview(path: str | Path, page: int, dest: str | Path) -> None:
    """Render a one-based page number as a roughly 1000-pixel-wide PNG."""
    with _pdf(path) as doc:
        if not 1 <= page <= doc.page_count:
            raise ValueError(f"Page {page} outside PDF with {doc.page_count} pages")
        source = doc[page - 1]
        frame = _frame(source)
        scale = 1000 / frame.width
        pix = source.get_pixmap(
            matrix=pymupdf.Matrix(scale, scale), clip=frame,
            colorspace=pymupdf.csRGB, alpha=False,
        )
    pix.save(dest, output="png")

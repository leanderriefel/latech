"""Compare observable PDF output outside the timed portion of a benchmark."""

import re
import subprocess
from hashlib import sha256
from pathlib import Path

import pymupdf


def _destination(fields: dict) -> dict:
    return {
        key: list(value) if isinstance(value, (pymupdf.Point, pymupdf.Rect, tuple)) else value
        for key, value in fields.items()
        if key not in {"xref", "id"}
    }


def _raster(page: pymupdf.Page, dpi: int) -> dict:
    pix = page.get_pixmap(dpi=dpi, colorspace=pymupdf.csRGB, alpha=False)
    return {
        "width": pix.width,
        "height": pix.height,
        "sha256": sha256(pix.samples_mv).hexdigest(),
    }


def fingerprint(path: Path) -> dict:
    """Return a JSON record comparable by equality across two PDF producers."""
    path = path.resolve(strict=True)
    with pymupdf.open(path) as doc:
        if not doc.is_pdf or doc.is_repaired or doc.needs_pass or not doc.page_count:
            raise ValueError(f"Expected a readable, unrepaired PDF with pages at {path}")

        layout = subprocess.check_output(["pdftotext", "-layout", str(path), "-"])
        if not layout:
            raise ValueError(f"Missing pdftotext output for {path}")

        outlines = [
            [level, title, page, _destination(target)]
            for level, title, page, target in doc.get_toc(simple=False)
        ]
        pages = []
        embedded = {}
        for page in doc:
            fonts = set()
            for xref, _, kind, name, *_ in page.get_fonts():
                if xref not in embedded:
                    if kind == "Type3":
                        embedded[xref] = doc.xref_get_key(xref, "CharProcs")[0] != "null"
                    else:
                        embedded[xref] = bool(doc.extract_font(xref)[3])
                fonts.add((re.sub(r"^[A-Z]{6}\+", "", name), embedded[xref]))

            pages.append({
                "boxes": {
                    key: list(getattr(page, key))
                    for key in ("mediabox", "cropbox", "bleedbox", "trimbox", "artbox")
                },
                "rotation": page.rotation,
                "links": [_destination(link) for link in page.get_links()],
                "fonts": [
                    {"name": name, "embedded": present} for name, present in sorted(fonts)
                ],
                "rgb": {str(dpi): _raster(page, dpi) for dpi in (72, 144)},
            })

        if doc.is_repaired or len(pages) != doc.page_count:
            raise ValueError(f"Repaired or incomplete PDF at {path}")
        return {
            "page_count": doc.page_count,
            "layout_sha256": sha256(layout).hexdigest(),
            "outlines": outlines,
            "pages": pages,
        }

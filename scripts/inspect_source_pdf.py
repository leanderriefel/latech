#!/usr/bin/env python3
"""Manually compare source-PDF glyph/rule geometry with an actual classic TeX DVI.

This is a local inspection tool, not a compiler or a compatibility test catalog.
It requires existing pypdf tooling, explicit reference TFM/PFB files and classic
DVI with TeX's standard units and magnification. Specials and unsupported PDF
painting operations fail explicitly. Exact geometry does not establish text
extraction, color, font-program, or raster equivalence; inspect those separately.
No programs run when this module is imported.
"""
import argparse
from functools import lru_cache
import json
from pathlib import Path
import re
import struct

if __package__:
    from .inspect_dvi import decode_dvi
else:
    from inspect_dvi import decode_dvi

from pypdf import PdfReader, PdfWriter
from pypdf.generic import ContentStream, DecodedStreamObject, NameObject

SP_TO_BP = 7200 / (7227 * 65536)
PAPER_WIDTH = 39158276
PAPER_HEIGHT = 55380990
ORIGIN = 4736287
TFM = Path("D:/texlive/2026/texmf-dist/fonts/tfm/public/cm")
PFB = Path("D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm")


@lru_cache(maxsize=256)
def _encoding(name, pfb_root):
    pfb = (Path(pfb_root) / f"{name}.pfb").read_bytes()
    if pfb[:2] != b"\x80\x01" or len(pfb) < 6:
        raise ValueError(f"unsupported reference PFB: {name}")
    length = int.from_bytes(pfb[2:6], "little")
    if length > len(pfb) - 6:
        raise ValueError(f"truncated reference PFB: {name}")
    glyphs = {int(code): glyph.decode("ascii") for code, glyph in re.findall(
        rb"dup\s+(\d+)\s+/(\S+)\s+put", pfb[6:6 + length])}
    if not glyphs:
        raise ValueError(f"reference PFB lacks an explicit literal encoding: {name}")
    return glyphs


def read_dvi(path):
    """Resolve the reference PFB encodings after validating classic DVI geometry."""
    document = decode_dvi(path, TFM)
    if document.magnification != 1000:
        raise ValueError(f"unsupported PDF comparison magnification: {document.magnification}")
    for page in document.pages:
        for item in page:
            if item["kind"] == "special":
                raise ValueError(f"DVI special requires a separate semantic oracle: {item['payload'][:160]}")
            if item["kind"] == "glyph":
                name, code = item["font"], item["code"]
                glyphs = _encoding(name, PFB)
                if code not in glyphs:
                    raise ValueError(f"unresolved reference character: {name}, {code}")
                item["font"] = name.upper()
                item["glyph"] = glyphs[code]
                del item["advance_sp"]
    return document.pages


def _font_name(value):
    return re.sub(r"^[A-Z]{6}\+", "", str(value).lstrip("/")).upper()


def read_native(path, *, origin=ORIGIN, paper_height=PAPER_HEIGHT):
    """Read the current native source writer's explicit single-glyph placements.

    Fail for other PDF content rather than silently misreading transformations,
    clipping, paths or text displacement. Backend-specific graphics need their
    own oracle. Marked content is ignored only for this geometry comparison.
    """
    reader, pages = PdfReader(path, strict=True), []
    for page in reader.pages:
        if page.get("/Rotate", 0) or float(page.get("/UserUnit", 1)) != 1:
            raise ValueError("rotated/scaled PDF pages require a separate oracle")
        fonts = {}
        for name, ref in page["/Resources"].get("/Font", {}).items():
            face, encoding, code = ref.get_object(), {}, 0
            if face["/Subtype"] != "/Type1" or not isinstance(face.get("/Encoding"), dict):
                raise ValueError("expected explicitly encoded Type1 source fonts")
            for entry in face["/Encoding"]["/Differences"]:
                if isinstance(entry, int):
                    code = entry
                else:
                    encoding[code] = str(entry)[1:]
                    code += 1
            fonts[str(name)] = {"name": _font_name(face["/BaseFont"]), "encoding": encoding}
        font, size, matrix, items, pending_rule = None, 0, [1, 0, 0, 1, 0, 0], [], None
        text_active, positioned, marked_depth = False, False, 0
        for args, op in ContentStream(page.get_contents(), reader).operations:
            if pending_rule is not None and op != b"f":
                raise ValueError("PDF rectangle is not immediately filled")
            if op == b"Tf":
                font, size = str(args[0]), float(args[1])
            elif op == b"Tm":
                if not text_active:
                    raise ValueError("PDF text matrix outside a text object")
                matrix = list(map(float, args))
                if matrix[:4] != [1, 0, 0, 1]:
                    raise ValueError("transformed PDF text requires a separate oracle")
                positioned = True
            elif op == b"Tj":
                raw = args[0].original_bytes if hasattr(args[0], "original_bytes") else bytes(args[0])
                if len(raw) != 1 or font not in fonts or not text_active or not positioned:
                    raise ValueError("expected one explicitly positioned glyph per PDF Tj")
                face = fonts[font]
                items.append({"kind": "glyph", "font": face["name"],
                              "glyph": face["encoding"][raw[0]],
                              "x_sp": round(matrix[4] / SP_TO_BP) - origin,
                              "y_sp": round(paper_height - matrix[5] / SP_TO_BP) - origin,
                              "size_sp": round(size / SP_TO_BP)})
                positioned = False
            elif op == b"re":
                x, y, width, height = map(float, args)
                pending_rule = {"kind": "rule", "x_sp": round(x / SP_TO_BP) - origin,
                                "y_sp": round(paper_height - y / SP_TO_BP) - origin,
                                "width_sp": round(width / SP_TO_BP),
                                "height_sp": round(height / SP_TO_BP)}
            elif op == b"f":
                if pending_rule is None:
                    raise ValueError("PDF fill without a supported rectangle")
                items.append(pending_rule)
                pending_rule = None
            elif op in (b"BT", b"ET", b"BDC", b"BMC", b"EMC"):
                if op == b"BT":
                    if text_active:
                        raise ValueError("nested PDF text object")
                    text_active, positioned = True, False
                    matrix = [1, 0, 0, 1, 0, 0]
                elif op == b"ET":
                    if not text_active:
                        raise ValueError("unmatched PDF text-object end")
                    text_active = False
                elif op == b"EMC":
                    marked_depth -= 1
                    if marked_depth < 0:
                        raise ValueError("PDF marked-content underflow")
                else:
                    marked_depth += 1
            else:
                raise ValueError(f"unsupported PDF operation for geometry inspection: {op!r}")
        if pending_rule is not None or text_active or marked_depth:
            raise ValueError("unfinished PDF painting/text/marked-content sequence")
        pages.append(items)
    return pages


def compare(native, reference):
    mismatches = []
    if len(native) != len(reference):
        mismatches.append({"kind": "page-count", "native": len(native), "reference": len(reference)})
    for page, (actual, expected) in enumerate(zip(native, reference), 1):
        if len(actual) != len(expected):
            mismatches.append({"page": page, "kind": "item-count", "native": len(actual), "reference": len(expected)})
        for index, (a, b) in enumerate(zip(actual, expected)):
            fields = ["kind", "x_sp", "y_sp"] + (["font", "glyph", "size_sp"]
                     if b["kind"] == "glyph" else ["width_sp", "height_sp"])
            difference = {key: [a.get(key), b.get(key)] for key in fields if a.get(key) != b.get(key)}
            if difference:
                mismatches.append({"page": page, "index": index, "different": difference})
    return {"pages": len(reference),
            "glyphs": sum(op["kind"] == "glyph" for page in reference for op in page),
            "rules": sum(op["kind"] == "rule" for page in reference for op in page),
            "mismatchCount": len(mismatches), "mismatches": mismatches}


def dvi_exact_pdf(reference_pdf, draw_pages, out):
    """Make a raster oracle using actual reference fonts and exact DVI positions.

    This deliberately repositions the reference PDF for comparison. It is not
    evidence of equivalence to pdfTeX's default rounded PDF placements. Callers
    must mark this authoring operation under the PDF skill where applicable.
    """
    writer = PdfWriter()
    writer.append_pages_from_reader(PdfReader(reference_pdf, strict=True))
    if len(writer.pages) != len(draw_pages):
        raise ValueError("reference PDF/DVI page count differs")
    for page, ops in zip(writer.pages, draw_pages):
        names = {_font_name(ref.get_object()["/BaseFont"]): str(key)
                 for key, ref in page["/Resources"].get("/Font", {}).items()}
        content = []
        for op in ops:
            x = (ORIGIN + op["x_sp"]) * SP_TO_BP
            y = (PAPER_HEIGHT - ORIGIN - op["y_sp"]) * SP_TO_BP
            if op["kind"] == "glyph":
                if not 0 <= op["code"] <= 255:
                    raise ValueError("reference font has a non-byte encoding")
                content.append(f'BT {names[op["font"]]} {op["size_sp"] * SP_TO_BP:.10f} Tf '
                               f'1 0 0 1 {x:.10f} {y:.10f} Tm <{op["code"]:02X}> Tj ET\n')
            elif op["kind"] == "rule":
                content.append(f'{x:.10f} {y:.10f} {op["width_sp"] * SP_TO_BP:.10f} '
                               f'{op["height_sp"] * SP_TO_BP:.10f} re f\n')
            else:
                raise ValueError("unsupported reference painting item")
        stream = DecodedStreamObject()
        stream.set_data("".join(content).encode("ascii"))
        page[NameObject("/Contents")] = writer._add_object(stream)
    with Path(out).open("wb") as output:
        writer.write(output)


def main():
    global TFM, PFB
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("native", type=Path)
    parser.add_argument("reference_dvi", type=Path)
    parser.add_argument("--tfm-root", type=Path, default=TFM)
    parser.add_argument("--pfb-root", type=Path, default=PFB)
    parser.add_argument("--origin-sp", type=int, default=ORIGIN)
    parser.add_argument("--paper-height-sp", type=int, default=PAPER_HEIGHT)
    args = parser.parse_args()
    TFM, PFB = args.tfm_root, args.pfb_root
    try:
        result = compare(read_native(args.native, origin=args.origin_sp, paper_height=args.paper_height_sp),
                         read_dvi(args.reference_dvi))
    except (OSError, ValueError, KeyError, struct.error) as error:
        print(json.dumps({"scope": "glyph/rule geometry only", "error": str(error)}))
        return 2
    print(json.dumps({"scope": "glyph/rule geometry only", **result}, indent=2))
    return int(result["mismatchCount"] != 0)


if __name__ == "__main__":
    raise SystemExit(main())

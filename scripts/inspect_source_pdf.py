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

from pypdf import PdfReader, PdfWriter
from pypdf.generic import ContentStream, DecodedStreamObject, NameObject

SP_TO_BP = 7200 / (7227 * 65536)
PAPER_WIDTH = 39158276
PAPER_HEIGHT = 55380990
ORIGIN = 4736287
TFM = Path("D:/texlive/2026/texmf-dist/fonts/tfm/public/cm")
PFB = Path("D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm")


def font_metrics(name, size):
    """Resolve actual TFM advances using TeX's integer scaling, and PFB encoding."""
    return _font_metrics(name, size, str(TFM), str(PFB))


@lru_cache(maxsize=1024)
def _font_metrics(name, size, tfm_root, pfb_root):
    if Path(name).name != name or "\\" in name or size <= 0 or size >= 1 << 27:
        raise ValueError(f"unsupported DVI font name/size: {name!r}, {size}")
    data = (Path(tfm_root) / f"{name}.tfm").read_bytes()
    if len(data) < 24:
        raise ValueError(f"truncated TFM: {name}")
    lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np = struct.unpack(">12H", data[:24])
    count = max(0, ec - bc + 1)
    if lf * 4 != len(data) or lf != 6 + lh + count + nw + nh + nd + ni + nl + nk + ne + np:
        raise ValueError(f"inconsistent TFM lengths: {name}")
    info = data[(6 + lh) * 4:(6 + lh + count) * 4]
    reduced, alpha = size, 16
    while reduced >= 1 << 23:
        reduced //= 2
        alpha *= 2
    beta = 256 // alpha

    def scale(word):
        a, b, c, d = word
        if a not in (0, 255):
            raise ValueError(f"invalid TFM width: {name}")
        return (((d * reduced // 256 + c * reduced) // 256 + b * reduced) // beta
                - (reduced * alpha if a == 255 else 0))

    start = (6 + lh + count) * 4
    widths = [scale(data[i:i + 4]) for i in range(start, start + nw * 4, 4)]
    advances = {}
    for code in range(bc, ec + 1):
        index = info[(code - bc) * 4]
        if index >= len(widths):
            raise ValueError(f"invalid TFM character width index: {name}, {code}")
        if index:
            advances[code] = widths[index]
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
    return {"name": name.upper(), "size": size, "widths": advances, "glyphs": glyphs}


class _Dvi:
    def __init__(self, data):
        self.data, self.pos = data, 0

    def bytes(self, count):
        if count < 0 or count > len(self.data) - self.pos:
            raise ValueError(f"truncated DVI at byte {self.pos}, requested {count}")
        value = self.data[self.pos:self.pos + count]
        self.pos += count
        return value

    def number(self, count, signed=False):
        return int.from_bytes(self.bytes(count), "big", signed=signed)

    def font(self, op):
        ident = self.number(op - 242)
        checksum, scale, design = self.number(4), self.number(4), self.number(4)
        area, length = self.number(1), self.number(1)
        name = self.bytes(area + length)
        if area:
            raise ValueError("DVI font directory names require an explicit resolver")
        return ident, (checksum, scale, design, name.decode("ascii"))


def read_dvi(path):
    """Return ordered glyph/rule pages. Refuse nonstandard units or specials."""
    d = _Dvi(Path(path).read_bytes())
    if d.number(1) != 247 or d.number(1) != 2:
        raise ValueError("expected a classic DVI version-2 preamble")
    units = tuple(d.number(4) for _ in range(3))
    if units != (25400000, 473628672, 1000):
        raise ValueError(f"unsupported DVI units/magnification: {units}")
    d.bytes(d.number(1))
    body_start = d.pos
    trailer = len(d.data)
    while trailer and d.data[trailer - 1] == 223:
        trailer -= 1
    if len(d.data) - trailer < 4 or trailer < 6 or d.data[trailer - 1] != 2:
        raise ValueError("invalid DVI trailer")
    if d.data[trailer - 6] != 249:
        raise ValueError("missing DVI post_post")
    post = int.from_bytes(d.data[trailer - 5:trailer - 1], "big")
    if not body_start <= post < trailer - 6:
        raise ValueError("invalid DVI postamble pointer")
    d.pos = post
    if d.number(1) != 248:
        raise ValueError("missing DVI postamble")
    final_bop = d.number(4, True)
    if tuple(d.number(4) for _ in range(3)) != units:
        raise ValueError("DVI preamble/postamble units differ")
    d.bytes(8)  # maximum page height/depth and width
    max_stack, page_count = d.number(2), d.number(2)
    definitions = {}
    while d.pos < trailer - 6:
        op = d.number(1)
        if op == 138:
            continue
        if not 243 <= op <= 246:
            raise ValueError(f"unsupported DVI postamble opcode: {op}")
        ident, value = d.font(op)
        if ident in definitions and definitions[ident] != value:
            raise ValueError(f"conflicting DVI font definition: {ident}")
        definitions[ident] = value
    if d.pos != trailer - 6:
        raise ValueError("DVI postamble overlaps trailer")
    fonts = {ident: font_metrics(value[3], value[1]) for ident, value in definitions.items()}
    d.pos = body_start
    pages, stack, opened, font = [], [], False, None
    h = v = w = x = y = z = 0
    previous_bop = -1

    def glyph(code, move):
        nonlocal h
        if font not in fonts:
            raise ValueError(f"undefined DVI font: {font}")
        face = fonts[font]
        if code not in face["widths"] or code not in face["glyphs"]:
            raise ValueError(f"unresolved reference character: {font}, {code}")
        pages[-1].append({"kind": "glyph", "font": face["name"],
                          "glyph": face["glyphs"][code], "x_sp": h, "y_sp": v,
                          "size_sp": face["size"], "code": code})
        if move:
            h += face["widths"][code]

    while d.pos < post:
        offset, op = d.pos, d.number(1)
        if op == 138:
            continue
        if 243 <= op <= 246:
            ident, value = d.font(op)
            if definitions.get(ident) != value:
                raise ValueError(f"DVI body/postamble font mismatch: {ident}")
            continue
        if op == 139:
            if opened:
                raise ValueError("nested DVI bop")
            d.bytes(40)
            if d.number(4, True) != previous_bop:
                raise ValueError("invalid DVI page back-pointer")
            previous_bop = offset
            h = v = w = x = y = z = 0
            stack, font, opened = [], None, True
            pages.append([])
            continue
        if not opened:
            raise ValueError(f"DVI page operation outside bop/eop: {op}")
        if op < 128:
            glyph(op, True)
        elif 128 <= op <= 131:
            glyph(d.number(op - 127), True)
        elif 133 <= op <= 136:
            glyph(d.number(op - 132), False)
        elif op == 140:
            if stack:
                raise ValueError("nonempty DVI stack at eop")
            opened = False
        elif op == 141:
            stack.append((h, v, w, x, y, z))
            if len(stack) > max_stack:
                raise ValueError("DVI exceeds declared stack depth")
        elif op == 142:
            if not stack:
                raise ValueError("DVI stack underflow")
            h, v, w, x, y, z = stack.pop()
        elif op in (132, 137):
            height, width = d.number(4, True), d.number(4, True)
            if height > 0 and width > 0:
                pages[-1].append({"kind": "rule", "x_sp": h, "y_sp": v,
                                  "width_sp": width, "height_sp": height})
            if op == 132:
                h += width
        elif 143 <= op <= 146:
            h += d.number(op - 142, True)
        elif op == 147:
            h += w
        elif 148 <= op <= 151:
            w = d.number(op - 147, True)
            h += w
        elif op == 152:
            h += x
        elif 153 <= op <= 156:
            x = d.number(op - 152, True)
            h += x
        elif 157 <= op <= 160:
            v += d.number(op - 156, True)
        elif op == 161:
            v += y
        elif 162 <= op <= 165:
            y = d.number(op - 161, True)
            v += y
        elif op == 166:
            v += z
        elif 167 <= op <= 170:
            z = d.number(op - 166, True)
            v += z
        elif 171 <= op <= 234:
            font = op - 171
        elif 235 <= op <= 238:
            font = d.number(op - 234)
        elif 239 <= op <= 242:
            payload = d.bytes(d.number(op - 238))
            raise ValueError(f"DVI special requires a separate semantic oracle at byte {offset}: {payload[:80]!r}")
        else:
            raise ValueError(f"unsupported DVI opcode {op} at byte {offset}")
    if opened or d.pos != post or previous_bop != final_bop or len(pages) != page_count:
        raise ValueError("DVI page/postamble mismatch")
    return pages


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

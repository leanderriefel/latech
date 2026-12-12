#!/usr/bin/env python3
"""Compare the ordered contents of two classic TeX DVI files using local TFMs.

Checks scaled-point positions and page metadata. Ignores comments, font numbers,
and instruction choices. Special bytes are compared without executing them.
"""
import argparse
from collections import Counter
from dataclasses import dataclass
from functools import lru_cache
import json
from pathlib import Path
import struct
from typing import NamedTuple


class Font(NamedTuple):
    checksum: int
    size_sp: int
    design_sp: int
    name: str


@dataclass
class Document:
    magnification: int
    max_height_depth_sp: int
    max_width_sp: int
    fonts: list[Font]
    counts: list[tuple[int, ...]]
    pages: list[list[dict]]


@lru_cache(maxsize=256)
def _advances(font, tfm_root):
    """Match TeX's integer scaling, including large and negative widths."""
    checksum, size, design, name = font
    if not name or Path(name).name != name or ":" in name or "\\" in name or size <= 0 or size >= 1 << 27:
        raise ValueError(f"unsupported DVI font name/size: {name!r}, {size}")
    data = (Path(tfm_root) / f"{name}.tfm").read_bytes()
    if len(data) < 24:
        raise ValueError(f"truncated TFM: {name}")
    lf, lh, bc, ec, nw, nh, nd, ni, nl, nk, ne, np = struct.unpack(">12H", data[:24])
    count = max(0, ec - bc + 1)
    if lf * 4 != len(data) or lf != 6 + lh + count + nw + nh + nd + ni + nl + nk + ne + np:
        raise ValueError(f"inconsistent TFM lengths: {name}")
    if lh < 2 or ec > 255 or bc > ec + 1 or not 1 <= nw <= 256:
        raise ValueError(f"invalid TFM table bounds: {name}")
    tfm_checksum, tfm_design = struct.unpack(">2I", data[24:32])
    if (checksum and tfm_checksum and checksum != tfm_checksum) or design != tfm_design >> 4:
        raise ValueError(f"DVI and TFM font metadata disagree: {name}")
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
    return advances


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
        return ident, Font(checksum, scale, design, name.decode("ascii"))


def decode_dvi(path, tfm_root):
    """Resolve movements, font identifiers and TFM advances into absolute positions."""
    d = _Dvi(Path(path).read_bytes())
    if d.number(1) != 247 or d.number(1) != 2:
        raise ValueError("expected a classic DVI version-2 preamble")
    units = tuple(d.number(4) for _ in range(3))
    if units[:2] != (25400000, 473628672) or not 1 <= units[2] <= 32768:
        raise ValueError(f"unsupported DVI units/magnification: {units}")
    d.bytes(d.number(1))
    body_start = d.pos
    trailer = len(d.data)
    while trailer and d.data[trailer - 1] == 223:
        trailer -= 1
    if len(d.data) % 4 or len(d.data) - trailer < 4 or trailer < 6 or d.data[trailer - 1] != 2:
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
    max_height, max_width = d.number(4), d.number(4)
    max_stack, page_count = d.number(2), d.number(2)
    definitions = {}
    while d.pos < trailer - 6:
        op = d.number(1)
        if op == 138:
            continue
        if not 243 <= op <= 246:
            raise ValueError(f"unsupported DVI postamble opcode: {op}")
        ident, value = d.font(op)
        if ident in definitions:
            raise ValueError(f"duplicate DVI font definition: {ident}")
        definitions[ident] = value
    if d.pos != trailer - 6:
        raise ValueError("DVI postamble overlaps trailer")
    widths = {key: _advances(value, tfm_root) for key, value in definitions.items()}
    declared = set()
    counts = []
    d.pos = body_start
    pages, stack, opened, font = [], [], False, None
    h = v = w = x = y = z = 0
    previous_bop = -1

    def glyph(code, move):
        nonlocal h
        if font is None:
            raise ValueError("DVI character without a selected font")
        face = definitions[font]
        advance = widths[font].get(code)
        if advance is None:
            raise ValueError(f"unresolved reference character: {face.name}, {code}")
        pages[-1].append({"kind": "glyph", "font": face.name, "x_sp": h, "y_sp": v,
                          "size_sp": face.size_sp, "code": code, "advance_sp": advance})
        if move:
            h += advance

    while d.pos < post:
        offset, op = d.pos, d.number(1)
        if op == 138:
            continue
        if 243 <= op <= 246:
            ident, value = d.font(op)
            if ident in declared:
                raise ValueError(f"duplicate DVI body font definition: {ident}")
            declared.add(ident)
            if definitions.get(ident) != value:
                raise ValueError(f"DVI body/postamble font mismatch: {ident}")
            continue
        if op == 139:
            if opened:
                raise ValueError("nested DVI bop")
            counts.append(tuple(d.number(4, True) for _ in range(10)))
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
        elif 171 <= op <= 238:
            font = op - 171 if op <= 234 else d.number(op - 234)
            if font not in declared:
                raise ValueError(f"undefined DVI font: {font}")
        elif 239 <= op <= 242:
            payload = d.bytes(d.number(op - 238))
            pages[-1].append({"kind": "special", "x_sp": h, "y_sp": v, "payload": payload.hex()})
        else:
            raise ValueError(f"unsupported DVI opcode {op} at byte {offset}")
    if opened or d.pos != post or previous_bop != final_bop or len(pages) != page_count:
        raise ValueError("DVI page/postamble mismatch")
    if declared != definitions.keys():
        raise ValueError("DVI body and postamble have different font sets")
    return Document(units[2], max_height, max_width, sorted(definitions.values()), counts, pages)


def first_difference(actual, reference):
    for key in ("magnification", "max_height_depth_sp", "max_width_sp", "fonts"):
        left, right = getattr(actual, key), getattr(reference, key)
        if left != right:
            return {"field": key, "actual": left, "reference": right}
    if len(actual.pages) != len(reference.pages):
        return {"field": "pages", "actual": len(actual.pages), "reference": len(reference.pages)}
    for index, (page, expected) in enumerate(zip(actual.pages, reference.pages)):
        if actual.counts[index] != reference.counts[index]:
            return {"page": index + 1, "field": "counts", "actual": actual.counts[index],
                    "reference": reference.counts[index]}
        if page != expected:
            for number, (a, b) in enumerate(zip(page, expected), 1):
                if a != b:
                    return {"page": index + 1, "operation": number, "actual": a, "reference": b}
            return {"page": index + 1, "field": "operations", "actual": len(page), "reference": len(expected)}
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("actual", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("--tfm-root", type=Path, required=True,
                        help="Directory containing the referenced TFM files")
    args = parser.parse_args()
    try:
        actual = decode_dvi(args.actual, args.tfm_root)
        reference = decode_dvi(args.reference, args.tfm_root)
    except (OSError, ValueError, struct.error) as error:
        print(json.dumps({"error": str(error)}))
        return 2
    difference = first_difference(actual, reference)
    print(json.dumps({"matched": difference is None, "pages": len(actual.pages),
                      "magnification": actual.magnification, "fonts": len(actual.fonts),
                      "operations": Counter(op["kind"] for page in actual.pages for op in page),
                      "firstDifference": difference}, indent=2))
    return int(difference is not None)


if __name__ == "__main__":
    raise SystemExit(main())

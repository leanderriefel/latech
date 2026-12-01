# Adobe glyph-name data

The unmodified Adobe resources in this directory are pinned to
[`adobe-type-tools/agl-aglfn` commit
4036a9ca80a62f64f9de4f7321a9a045ad0ecfd6](https://github.com/adobe-type-tools/agl-aglfn/tree/4036a9ca80a62f64f9de4f7321a9a045ad0ecfd6).
They are font data, not an imported parser or rendering library. The Rust
mapping and PostScript encoding parser are implemented in this project.

Copyright 2002-2019 Adobe (http://www.adobe.com/). The original copyright and
BSD-3-Clause conditions remain in every data file. The upstream
[LICENSE.md](LICENSE.md) is preserved byte for byte. Distributions that contain
the compiled mapping must reproduce those notices and conditions with their
documentation or other distribution materials.

| Original file | Bytes | SHA-256 |
| --- | ---: | --- |
| `glyphlist.txt` | 78,060 | `a3b2f61ced9f3644cc0d4ecde5c59df34ca286c689d9484a43a710a81c466789` |
| `zapfdingbats.txt` | 3,879 | `f6394e3cb8a447e84a1dad75d4baaf2aa7f45dc104faf369f4720e1a774ef2dc` |
| `aglfn.txt` | 27,655 | `ed735a9ea58549b4cb2b8e804341548adb25aff43e81001ac7f3917247cacca1` |
| `LICENSE.md` | 1,404 | `58147d341e7a34aa2196862395a34d2fd95716c41d5ed26efb59ab0e12f92089` |

`mapping.rs` is derived data: discard blank and `#` comment lines in
`glyphlist.txt` and `zapfdingbats.txt`, split each record at its semicolon,
sort by the glyph-name bytes, and encode each space-separated hexadecimal
scalar as a Rust `\u{HEX}` string escape. This yields 4,281 AGL records and
201 Zapf Dingbats records. Its SHA-256 is
`cab195b9e4c94e54564890d399afa205737c53d831524b12749b2e6c0f6043ab`.
The immutable tables permit binary search without lazy parsing, global locks,
runtime file access or initialization allocations. `aglfn.txt` is preserved
for provenance and font-creation reference; it is not compiled into the engine.

The behavior follows [Adobe Glyph List Specification 2.9, section
2](https://github.com/adobe-type-tools/agl-specification#2-the-mapping): remove
the first period and its suffix, split at underscores, look up each component,
and apply the uppercase `uni`/`u` scalar-name rules. `uni` groups are independent
BMP scalars; UTF-16 surrogate groups are invalid. The ordinary API follows the
specification's empty contribution for unknown components. The strict API
rejects any unknown or empty component so a compiler can require an explicit
Unicode mapping instead of losing part of the text. Zapf names require an
explicit Zapf Dingbats font context; there is no implicit fallback.

The separate `.enc` reader accepts only a named literal 256-entry PostScript
array followed by optional `readonly` and `def`. It implements PostScript
white space, comments and literal name boundaries as described by the
[PostScript Language Reference, third edition, section
3.2](https://www.adobe.com/jp/print/postscript/pdfs/PLRM.pdf). A number sign is a
literal PostScript name byte; PDF's `#xx` decoding does not apply. Computed
arrays, procedures and additional executable content are explicitly rejected.

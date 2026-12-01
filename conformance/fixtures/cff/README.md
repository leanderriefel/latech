# Unchanged CFF1 outline fixture

`lmroman10-regular.otf` is the unchanged Latin Modern Roman 10 regular OpenType
font, from the installed TeX Live 2026 `lm` package, revision **77682**. The
upstream accompanying README identifies Latin Modern **2.005**, 21 March 2021.
The source project is [Latin Modern at GUST](https://www.gust.org.pl/projects/e-foundry/latin-modern).

- Original installed path: `fonts/opentype/public/lm/lmroman10-regular.otf`.
- Size: **111536 bytes**.
- SHA-256: `1aa18cfefa58132c52ce5de70db1fd1154201c19cd2b2cdaffba4906a33e6852`.
- Format: static OpenType/CFF1, Type 2 charstrings, 821 glyphs; name-keyed.

The original complete GUST Font License, original README and manifest are
preserved beside the font. `lppl.txt` is the complete unmodified LPPL text from
the installed LaTeX base distribution, as referenced by the GUST license.
This fixture preserves one unchanged font from the Latin Modern 2.005 work.
The [complete upstream archive](https://mirrors.ctan.org/fonts/lm.zip) contains
the other files listed in the original manifest. The font retains its original
filename, internal names, and complete byte content.

The native manual checks exercise real glyph decoding, Unicode lookup, metrics, exact
cubic SVG and unhinted RGBA. Independent local verification compares all glyph
geometry/advances against external oracles; those tools are not runtime
dependencies. Passing this fixture does not establish general OpenType
shaping, MATH layout, CFF2, or hinted rasterization. Native PDF embedding has its
own mapped-font, extraction and independent rendering checks; see
[the supported CFF profile](../../../docs/CFF.md#pdf-embedding).

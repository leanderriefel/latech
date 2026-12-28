# Native OpenType CFF outlines and PDF fonts

Latech reads [TrueType `glyf` faces](SOURCE-PDF.md#variable-truetype-fonts), static OpenType CFF1 faces and
[variable CFF2 outlines](#variable-cff2-outlines). All three use the same
Blood APIs for Unicode lookup, glyph advances, SVG paths and unhinted RGBA
rendering. The article compiler embeds all three formats in PDFs.

```sh
mkdir -p target
blood build --dev latech.cli.main -o target/latech
./target/latech glyph A --font conformance/fixtures/cff/lmroman10-regular.otf -o target/cff-A.svg --size 96
./target/latech glyph é --font conformance/fixtures/cff/lmroman10-regular.otf -o target/cff-eacute.png --size 96
./target/latech compile examples/hello.tex --font conformance/fixtures/cff/lmroman10-regular.otf -o target/cff-hello.pdf
```

Without `--font`, `glyph` still uses the bundled Libertinus TrueType face.
The command accepts one Unicode scalar and writes PNG or exact path SVG. Empty
ink retains its advance; PNG represents it as a transparent 1×1 canvas. Font
inputs, including filesystem aliases, are protected against output replacement.
Publication is atomic and follows successful decoding and painting.

## Variable CFF2 outlines

For an OpenType font with a `CFF2` version 2.0 table, `Font.parse` returns a
face with `outline_format() == .Cff2`. Select axes with `with_variation` or
use `with_named_instance`. The `glyph` and `compile` commands accept the same coordinates.
This example uses a local copy of Adobe Source Serif 4 Variable.

```sh
./target/latech glyph A --font SourceSerif4Variable-Roman.otf --variation wght=650 --variation opsz=40 -o target/serif-A.svg
./target/latech compile examples/hello.tex --font SourceSerif4Variable-Roman.otf -o target/regular.pdf
./target/latech compile examples/hello.tex --font SourceSerif4Variable-Roman.otf --instance Bold -o target/bold.pdf
./target/latech compile examples/hello.tex --font SourceSerif4Variable-Roman.otf --variation wght=650 --variation opsz=40 -o target/display.pdf
```

Latech uses the normalized `fvar` and `avar` coordinates to evaluate the
[OpenType CFF2 variation store](https://learn.microsoft.com/en-us/typography/opentype/spec/cff2#opentype-font-variations-in-cff2).
Each `vsindex` selects an ordered list of regions. A glyph inherits the
Private DICT selection unless its charstring overrides it before the first
`blend`. Local and global subroutines share that selection and operand stack.
The renderer applies the weighted deltas to each operand before drawing.
Advances come from `hmtx` and optional `HVAR`, independently of the outline.

The reader accepts up to 256 font dictionaries, FDSelect formats 0 and 3,
513 operands and 4,096 region lists. It rejects FDSelect format 4, HVAR
right side-bearing maps, VVAR bottom side-bearing and vertical-origin maps,
and mixed CFF2 and TrueType outline data. Hints are consumed without grid
fitting. CFF2 math layout remains unsupported.

Run the CFF2 examples without installing a font. At normalized weight 0.75
the two example lines end at 159 and 177 design units, matching the one-
and two-region examples in the OpenType specification.

```sh
blood test crates/latech-core/src/variation_tests.blood crates/latech-core/src/cff crates/latech-pdf/src/lib_tests.blood -k CFF2 --engine native
```

## Shared Blood API

```blood
let font = latech.core.font.Font.parse(font_bytes)?
let glyph = font.glyph('é') ?? fail NotFound {}
let outline = font.outline(glyph.id)?
let path = outline.svg_path()
let image = font.rasterize(glyph.id, latech.core.font_outline.RasterOptions {})?
```

Coordinates are in OpenType design units, relative to the pen, with y increasing
up. CFF FontMatrix is applied using the face's units per em. Horizontal advances
come from `hmtx`, as required by the OpenType layout contract. CFF1 optional
widths/defaults are still interpreted when decoding the charstrings.

`GlyphOutline.cubic_commands()` exposes exact CFF Move/Line/Curve/Close data.
Its public `contours` remain the quadratic TrueType representation.
`point_count()`, `is_empty()`, `bounds`, `ink_bounds()` and `svg_path()` work for
both forms. Cubics are subdivided only during rasterization, using a 0.05-pixel
control-hull distance bound and explicit precision/work limits. Synthetic math
styles use the same shared path preparation and coverage renderer.

## CFF1 profile and boundaries

The bounded CFF reader validates INDEX/DICT structures, charsets, encoding
tables, private widths and local/global subroutine data. The dedicated Type 2
interpreter implements path operators, flex forms, arithmetic, stack operations,
initialized transient values, biased local/global subroutine calls, hint-mask
transport and StandardEncoding endchar composition. CID-keyed CFF supports
FDArray and FDSelect formats 0/3, selecting the actual per-glyph private
dictionary and local subroutines. OpenType Unicode selection uses cmap 4/12,
independently of CFF SIDs, CIDs and byte encodings.

Limits include 64 MiB of CFF data, 262,144 cumulative INDEX entries, 48 operands,
96 stem hints, ten nested subroutine calls, one million executed operations,
262,144 path segments, bounded coordinates and the shared raster budgets.
Malformed or unsupported execution reports an error. Parsing is lazy and does
not establish that every unused charstring will execute successfully.

The CFF1 reader rejects variable CFF1, per-FD FontMatrix, synthetic and
multiple-master programs, PaintType stroking and the Type 2 random operator.
It consumes hints without grid fitting. The article layout first applies bounded
canonical combining-class ordering to accepted U+0300–036F marks, then applies
GSUB default-feature substitutions (`ccmp`, `locl`, `rlig`, `liga`, `clig`,
`calt`, `rclt` and the required feature): SingleSubst formats 1–2,
MultipleSubst format 1, AlternateSubst format 1, LigatureSubst format 1,
ContextualSubst formats 1–3, ChainingContextualSubst formats 1–3,
ReverseChainSingleSubst format 1, and extension lookup type 7 wrapping any of
them, when the font provides those tables. Reverse-chaining lookups run from
the last glyph to the first, substituting one covered glyph per position from
an input-coverage-indexed substitute array after matching backtrack and
lookahead coverages. Horizontal GPOS `kern` PairPos format 1 and format 2
adjustments (including extension lookup type 9 wrapping lookup type 2) and GPOS
`curs` CursivePos format 1 entry/exit attachment (including extension lookup
type 9 wrapping lookup type 3) run in lookup-index order; cursive entries set
preceding advances and current offsets and propagate cross-direction attachment
chains using the lookup's `RightToLeft` orientation. GPOS `mark` MarkBasePos
format 1 mark-to-base attachment (including extension lookup type 9 wrapping
lookup type 4) and MarkLigPos format 1 mark-to-ligature attachment (including
extension lookup type 9 wrapping lookup type 5) follow. MarkLigPos connects
marks skipped between ligature components to those components and marks after a
ligature to its last component; GPOS `mkmk` MarkMarkPos format 1 mark-to-mark
attachment (including extension lookup type 9 wrapping lookup type 6) follows
and includes the attached base's positioned y offset while respecting ligature
component compatibility. GDEF version 1.0–1.3 GlyphClassDef
(base, ligature, mark and component classes), MarkAttachClassDef and
MarkGlyphSetsDef supply glyph properties, and GSUB/GPOS lookup flags honor
`IgnoreBaseGlyphs`, `IgnoreLigatures`, `IgnoreMarks`, `UseMarkFilteringSet` and
`MarkAttachmentType`; `IgnoreMarks` supersedes mark filtering sets, which
supersede mark attachment types. Ignored glyphs are skipped while matching
ligature components, contextual/chaining/reverse context, pair neighbors,
cursive neighbors and mark attachment searches. Marks skipped by a ligature
lookup retain their source ranges after the ligature glyph and can be anchored
by mark positioning; GDEF mark-class glyphs are skipped while searching for
mark bases. Component class 4 is not skipped by the ignore flags, and the
`RightToLeft` flag is used by cursive attachment. Substituted glyphs use their
original CFF outlines and `hmtx` advances; ligature and multiple-substitution
PDF glyph codes map to their source text, with multi-scalar ToUnicode
destinations for ligatures and bounded `/ActualText` spans for
multiple-substitution clusters and alias-bearing CFF1 documents. The CFF1
fixture has no GDEF table and no GPOS `mark`, `mkmk` or `curs` feature, so
combining marks still fail there. Other GSUB feature tags, language-specific
LangSys records, device tables, vertical positioning, bidi, variation
selectors, the remaining GPOS lookup types and features and OpenType MATH
typography are separate work.
Ligature rules are capped at 32 components and 65,536 rules; matches spanning
more than 64 source bytes are ignored. Multiple substitution allows 32 outputs
per glyph, alternate sets 64 glyphs, 65,536 substitution rules and total
outputs, 32-glyph contextual/chaining/reverse backtrack and lookahead
sequences, 64 lookup records per contextual/chaining rule and 8 nested
contextual lookup levels; reverse input coverage and substitute counts must
match. Mark attachment parsing caps mark classes at 256 and anchor matrices at
1,000,000 entries; MarkLigPos requires matching mark/ligature coverages and
array counts and caps component/class anchor entries at 1,000,000 per subtable;
cursive positioning requires matching coverage and entry/exit record counts;
GDEF parsing caps mark glyph sets at 4,096 and total glyph entries across sets
at 1,000,000. Malformed GSUB, GPOS or GDEF data is
ignored
(malformed GDEF leaves classes and mark sets unavailable); reserved
lookup-flag bits are ignored, and a missing or out-of-range mark filtering set
ignores marks for that lookup. See [article text](ARTICLE.md#documents-and-text).

## PDF embedding

`latech.pdf.render(document, font)` embeds supported CFF1 faces and CFF2
instances as PDF 1.7 CIDFontType0 fonts. `compile --font` uses the supplied
face and coordinates for both layout and PDF output. Source-page Type 1
bindings are separate.

### CFF2 instances

The writer retains `.notdef` and the distinct glyphs used after shaping, in
glyph ID order. It evaluates their cubic outlines at the selected coordinates
and writes a static, CID-keyed CFF1 subset in a `FontFile3` stream with subtype
`CIDFontType0C`. The subset has one font dictionary and uses Adobe-Identity
CIDs. Each Type 2 charstring starts with an explicit width delta. It contains
only moves, lines, cubic curves and `endchar`. The writer rounds absolute points
to 16.16 precision before encoding relative operands. It omits hints,
subroutines and variation tables.

The charstrings and PDF `/W` array use the same `hmtx` advances adjusted by
`HVAR`. Both bounding boxes enclose the encoded outlines, including interior
curve extrema. The PDF descriptor uses OS/2 typographic ascent and descent
when available, otherwise `hhea`, with the instance's `MVAR` adjustments.
The Encoding CMap maps each text code to its subset CID. Unicode aliases
and ligatures retain their own `ToUnicode` entries and share the article
writer's `/ActualText` handling.

The writer rejects an OS/2 no-subsetting flag (`0x0100`), points outside
−32,768 to 32,767 design units, relative operands outside signed 16.16,
charstrings over 65,535 bytes and subsets over 64 MiB. A malformed retained
outline fails compilation before the CLI publishes the PDF. Unused glyph
programs are not executed.

### Static CFF1 faces

- Name-keyed CFF1 embeds the complete unchanged OpenType sfnt as
  `FontFile3 /Subtype /OpenType`; its PDF CIDs equal OpenType glyph indices.
- CID-keyed CFF1 embeds the complete unchanged CFF table as
  `FontFile3 /Subtype /CIDFontType0C`. Its charset supplies actual CIDs; ROS,
  FDArray, FDSelect, charstrings and private/global subroutines remain intact.
  The PDF descriptor uses the CFF Name INDEX entry, which can differ from the
  OpenType name table. Registry/Ordering strings are copied as byte strings.
- A custom horizontal Encoding CMap maps dense text codes to the actual CIDs.
  Widths use the authoritative OpenType `hmtx` metrics, indexed by actual CID.
  Every painted Unicode scalar retains its own UTF-16 ToUnicode destination,
  including supplementary characters and aliases selecting the same glyph.
  Alias-bearing documents also use bounded `/ActualText` spans because some
  readers cache ToUnicode by CID. No CIDToGIDMap is attached to CIDFontType0.

`Font.cff1_info()` exposes borrowed original table bytes, CFF name, FontMatrix,
and the parsed charset/character collection. For static CFF1 the writer does not subset, rewrite,
rename or replace outlines with drawing paths. The original licensed fixture is
unchanged. No external font library or runtime process is used.

Static CFF1 embedding requires the canonical FontMatrix
`[1/unitsPerEm, 0, 0, 1/unitsPerEm, 0, 0]`, allowing numerical roundoff.
Shear, translation and a scale inconsistent with `head.unitsPerEm` are explicit
PDF errors; the native outline API retains its wider matrix support. The same
CFF interpreter limits and lazy unused-charstring boundary apply. PDF adds a
65,534-distinct-scalar text-code limit and bounded character-collection strings
and supplement integers. Actual CIDs may reach 65,535.

The existing OS/2 `fsType` policy rejects any restricted-license (`0x0002`) or
bitmap-only (`0x0200`) flag. Installable, preview/print and editable outline
embedding are accepted. The no-subsetting flag (`0x0100`) is respected by
retaining every original glyph and subroutine. This policy does not infer a
font's license from its name or replace the upstream license text.

Local verification uses Poppler 25.02/26.07 and MuPDF 1.29 (PyMuPDF 1.28). Sparse CID-keyed
fonts render correctly in both using the bare-CFF form; those Poppler versions
painted the equivalent OpenType-wrapped sparse-CID control blank. `/ActualText`
retains aliases in both readers' extraction. Canonical 2048-unit controls expose
MuPDF's width quantization (up to 0.094 points over a 39-glyph line here);
the PDF stores fractional widths without rounding. Font-rendered pixels include
each reader's hinting and antialiasing and need not equal unhinted path pixels.

The WASM glyph/math adapter can reuse explicitly loaded static-font handles;
see [the browser package](../packages/latech-math/README.md). PDF font embedding
does not add general GSUB shaping, bidi or OpenType MATH typography; article
layout supplies canonical combining-class ordering for accepted U+0300–036F
marks, bounded default-feature GSUB substitutions (single, multiple, alternate,
ligature, contextual/chaining and reverse-chaining), GDEF glyph/mark classes
and lookup flags, GPOS pair kerning, GPOS cursive attachment, GPOS mark-to-base,
mark-to-ligature and mark-to-mark positioning described above, mapping
substituted glyph IDs to their original outlines and advances.

The unchanged, licensed Latin Modern fixture and original interpreter controls
run locally through ignored manual harnesses; the existing workspace tests are
preserved. Manual independent verification
compares all 40,152 glyph paths and advances from Latin Modern Roman, TeX Gyre
Termes, Latin Modern Math, Fandol Song and Harano Aji Mincho. CID coverage includes
an 18-dictionary face. Geometry comparison and raster coverage are distinct:
FreeType is an optional local verification oracle, never an implementation or
runtime dependency. This profile is not a full OpenType compatibility claim.

Primary format sources:

- [Microsoft OpenType CFF table](https://learn.microsoft.com/en-us/typography/opentype/spec/cff).
- [Adobe CFF specification, Technical Note 5176](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5176.CFF.pdf).
- [Adobe Type 2 Charstring Format, Technical Note 5177](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5177.Type2.pdf).
- [Adobe PDF Reference 1.7](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf), sections 5.6.3 and 5.8, Table 5.23.

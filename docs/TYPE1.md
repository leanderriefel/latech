# Native Type 1 font programs

Latech reads segmented binary PFB containers, preserves the original embedding
program, decrypts eexec and lenIV charstrings, and executes named glyphs into
exact cubic design geometry. Native PNG coverage and SVG paths use no external
font library, process or service.

## Run locally

The unchanged, licensed CMR10 fixture makes this runnable without installed fonts:

~~~powershell
cargo run -p latech-cli -- type1-glyph conformance/fixtures/type1/cmr10.pfb g -o target/type1-g.png --size 128
cargo run -p latech-cli -- type1-glyph conformance/fixtures/type1/cmr10.pfb A -o target/type1-A.svg --size 128
~~~

The second argument is the actual PostScript glyph name. Missing names are
errors; the renderer never substitutes .notdef or another face. Inputs remain
protected against output replacement, including aliases. Output replacement is
atomic and happens only after parsing and painting complete successfully.

The command accepts one output option and one size option. PNG uses native
unhinted coverage; SVG retains exact cubic paths and the full affine FontMatrix.
An empty glyph keeps its advance; the CLI represents its empty PNG ink with a
transparent 1-by-1 canvas and reports the actual advance separately.

## Rust API

~~~rust
use latech_core::{RasterOptions, Type1Font};

let font = Type1Font::parse_pfb(&font_bytes)?;
let program = font.decode_program()?;
let outline = program.outline("A")?;
let path = outline.svg_path();
let image = program.rasterize("A", RasterOptions::default())?;
~~~

Decode the program once, then reuse it. Charstring execution is lazy per named
glyph; original embedding bytes remain available on Type1Font. Type1Outline
contains Move, Line, Curve and Close commands, sidebearing and advance vectors,
control-point bounds and PaintType. Outline coordinates have y increasing up
and do not include FontMatrix. Rasterization applies the matrix; callers of the
exact path API must apply it themselves.

The bounded interpreter supports ordinary width/path operators, shared
subroutine stacks, division, standard flex design geometry, hint-replacement
OtherSubrs and seac composition through StandardEncoding. Cubics are subdivided
in pixel space with a 0.05-pixel control-hull distance bound before entering the
shared native coverage renderer. Hint instructions do not change unhinted design
geometry. This does not implement grid fitting.

## Current boundaries and verification

The reader recognizes restricted real font-program dictionary constructions,
not arbitrary executable PostScript or synthetic/hybrid fonts. PFB trailers
must end in `cleartomark`; shorter-than-512 zero padding is accepted because
shipped TeX Live fonts such as `fibr84.pfb` use it. Unknown or
multiple-master OtherSubrs, unsupported operators, malformed stacks, recursive
composition and resource exhaustion produce explicit errors. Stroked PaintType 2
and vertical-advance rasterization are rejected. Unusual continuation directly
after a closed path is also rejected. Exact outlines retain PaintType and
two-dimensional advances for callers that can implement those semantics.

Input size, dictionary entries, token scanning, charstring operations, recursion,
coordinates, curve subdivision and raster dimensions have finite bounds.
Common real fonts passing this profile do not prove unrestricted Type 1 support.
Source-page TFM/font-program resolution and PDF painting are now available with
explicit bindings through [source-pdf](SOURCE-PDF.md). General document modes,
backend graphics and unrestricted font selection remain separate work.

Independent unscaled, unhinted FreeType decomposition matched all 33,942 glyph
outlines and advances from 31 CM, Utopia, TeX Gyre, Latin Modern, Comfortaa and
Lato fonts, with zero coordinate delta after equivalent contour-close
normalization. FreeType was an external verification oracle only. A separate
180-image raster comparison measures antialiasing differences, with manually
inspected examples. Exact design geometry does not imply identical coverage
pixels or hinted rendering.

The durable suite contains unchanged licensed CMR10 goldens and original cases
for encryption, subroutines, division, flex, seac, binary separators, matrix
application and malformed/resource-limited execution:

~~~powershell
cargo test -p latech-core --test type1 --test type1_outlines --locked
~~~

Primary specifications:

- [Adobe Type 1 Font Format](https://adobe-type-tools.github.io/font-tech-notes/pdfs/T1_SPEC.pdf)
- [Adobe Technical Note 5040](https://adobe-type-tools.github.io/font-tech-notes/pdfs/5040.Download_Fonts.pdf)

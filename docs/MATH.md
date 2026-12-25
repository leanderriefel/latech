# Shared native mathematics

The native PDF compiler and Rust WASM/TypeScript package use the same executed
TeX tokens, source map, and mathematical boxes. SVG uses natively decoded
TrueType or OpenType CFF1 glyph paths and attaches source-origin attributes to positioned glyphs.
No browser font loading or text shaping is required. MathML preserves fractions,
roots, scripts, operator limits, matrices, and alignments, with a TeX annotation.
This is an experimental compatibility profile, not full KaTeX or TeX typography.

```powershell
cargo run -p latech-cli --release -- math examples/math.tex -o target/math.svg --display
cargo run -p latech-cli --release -- math examples/math.tex -o target/math.mathml --display
cargo run -p latech-cli --release -- math examples/math.tex -o target/math.png --display --size 96
cargo run -p latech-cli --release -- glyph é -o target/eacute.png --size 96
cargo run -p latech-cli --release -- compile examples/project/main.tex -o target/project.pdf
./scripts/build-wasm.ps1 -InstallTarget
node packages/latech-math/demo/serve.mjs
```

Math input is a bare expression; omit `$` delimiters in `math`, `renderMath`, and
`renderToString`. Native macro definitions can precede it. Article formulas use
normal inline/display delimiters. `displayMode` selects fraction sizing and
operator limit placement. The browser API additionally accepts per-call string
macro definitions; see [its API documentation](../packages/latech-math/README.md).
Pass `--font path/to/font.ttf` or `--font path/to/font.otf` to the `math` command
for SVG, MathML, or PNG output with a local static TrueType or CFF1 face.

| Family | Implemented behavior |
| --- | --- |
| Atoms and scripts | Measured glyphs, groups, single-token arguments, sub/superscripts, style-dependent scaling, atom-class spacing |
| Fractions | `frac`, `dfrac`, `tfrac`, `cfrac` (optional `[l]`, `[c]`, or `[r]` numerator alignment); `binom`, `dbinom`, `tbinom` |
| Radicals | `sqrt`, optional root index, stretched radical and native overbar |
| Delimiters | `left`/`right`, `middle`, invisible dot, `big`/`Big`/`bigg`/`Bigg` and l/r/m variants, with OpenType MATH stretch when available |
| Operators | Named functions, `operatorname` and starred form; sum/product/integral and other symbols, `limits`/`nolimits`/`displaylimits` |
| Accents | Hats/tildes, bars, vectors, dots, breve/check/acute/grave, over/underlines, arrows, braces, `overset`/`underset`/`stackrel` |
| [Tables](#matrices-and-aligned-equations) | Matrices and their starred forms, cases with a left or right brace, `aligned`, `alignedat`, `gathered`, `substack`, `array`, and `darray` |
| Layout helpers | Explicit math spacing, bounded dimensions in `hspace`/`kern`/`mkern`/`mskip`, `phantom`/`hphantom`/`vphantom`, `smash` with optional t/b selection, `boxed`/`fbox`, negation and atom-class overrides |
| Styles and text | Display/text/script/scriptscript styles and `mathchoice`; `mathrm`, `mathit`, `mathbf`, `boldsymbol`, `mathnormal`; literal `text`/`mbox` |
| Color | `textcolor` and scoped `color` in math. Built-in xcolor names, opaque hexadecimal colors, and `named`, `HTML`, `rgb`, `RGB`, and `gray` models. |
| Symbols | Greek, relations, binary operators, arrows, delimiters, logic, set symbols, dots, and native composites for common missing glyphs |

`latech_core::math_commands()` exposes the registry for tooling. Registration does
not guarantee font coverage. The bundled regular text font has limited double-struck
and Fraktur alphabets: double-struck C/H/N/P/Q/R/Z and Fraktur H/I/R are
covered. Unsupported alphabet glyphs report an explicit error. Script,
sans, and mono math variants are largely unavailable. Bold/italic use synthetic
stroke and shear. Long arrows and several symbols use native compositions.

A supplied static TrueType or CFF1 font with an OpenType MATH table supplies the
math axis. A display operator keeps its base glyph when it already meets the
font's minimum height. Otherwise, layout chooses the smallest vertical variant
that meets the minimum or the largest available variant when none reaches it.
The selected glyph paints at its actual font size and retains the original math
character for extraction and MathML. Fonts without a MATH table use the
existing scaled display operators and stretch geometry. With a MATH table,
fences, fixed-size delimiters, and wide accents use the font's measured glyph
variants and assemblies. This covers vertical arrows, horizontal arrow accents,
horizontal braces, wide hats, and wide tildes. Assemblies keep the font's
advances and balance the overlaps within its connector lengths. An assembly's
glyphs share the source range, logical character, and scoped color of the symbol.
If the font's recipe cannot meet the target with valid connectors, the largest
available glyph is used at its authored size. Radicals and fixed accents use
the existing geometry. Malformed MATH tables and stretch assemblies exceeding
the 16,384-part expression budget report source errors.

Duplicate scripts, unmatched delimiters/environments, missing arguments, invalid
dimensions, unsupported commands/glyphs, and resource limits return source errors.
`\mathchoice{display}{text}{script}{scriptscript}` parses all four branches and
renders the branch for the current math style. Fractions, scripts, and explicit
style declarations can change which branch applies.
The bodies of `\boxed`, `\overbrace`, and `\underbrace` also use
display style.
MathML/SVG text is XML-escaped. Macro errors retain invocation and definition notes. Native composed symbols
extract as constituent glyphs/rules in PDF; semantic MathML retains the intended
operator. Phantom content reserves geometry without painting its source text.
`smash{...}` keeps its content and horizontal advance while setting logical
height and depth to zero. `smash[t]{...}` clears height only, and
`smash[b]{...}` clears depth only; the optional literal may combine t/b, or
be empty to retain both extents. Other option tokens fail explicitly. A smashed
body is an ordinary atom, retains the surrounding math style, and emits semantic
MathML `mpadded`. SVG/RGBA canvas bounds still include its actual ink, so logical
suppression does not clip the glyphs or rules. Bare `smash` in text mode remains
outside the native math profile.
Parsing permits 32 atom frames; matrices permit up to 256 rows, 128 columns,
and 4096 cells. Resource work is bounded, and article layout rejects boxes
that exceed the printable line width or page height.

Use `\textcolor{red}{x}` to color one argument and `{\color{red}x+y}` to color
the rest of a group. In math, `\begingroup` and `\endgroup` restore the previous
color while keeping their contents in the surrounding math list. The optional
color model precedes the specification, as in
`\textcolor[RGB]{12,34,56}{x}` or `\color[HTML]{7E2FD4}`. Unqualified hex
values can use six digits with or without a leading `#`, or three digits
with a leading `#`. Named colors use the xcolor palette. The renderer
quantizes RGB output to eight bits per channel. Other models, palette
expressions, and explicit opacity values report an error.

Glyphs and rules carry their scoped colors into MathML, SVG, article PDF, and
raster output. Uncolored glyphs and rules inherit SVG `currentColor` or the
caller's raster color. Explicit raster colors retain the caller's alpha.
Raster coverage applies that alpha once across overlapping parts of an assembly.

Native article math provides these commands directly. With stock TeX Live
resources supplied, the native article loader reaches xcolor's
`\IfFormatAtLeastTF` call and reports the unsupported kernel helper
`\@ifl@t@r`. The [source PDF profile](SOURCE-PDF.md) executes the stock
xcolor package using the installed LaTeX kernel.

Missing feature families include arbitrary package-defined math, full styled text
inside math, tags/numbered alignment rows, images, links/HTML extensions,
complete Unicode shaping, OpenType MATH script and radical layout, exact TeX
glue and line breaking, and persistent KaTeX-style macro state. Unsupported
options are rejected. The TypeScript `html` output aliases use SVG visuals; the renderer does not reproduce
KaTeX's HTML/CSS tree. No comparative performance claim is made. SVG caches each
used glyph path once per expression and references it at explicit native advances.

Rust APIs: `render_math(source, MathOptions)` or `render_math_with_font(source,
options, &font)` return SVG, MathML, dimensions in ems, and a source map. Reusing
a parsed font avoids reparsing font tables in persistent callers. The default
renderers share `Font::bundled()`, which validates and retains one immutable
bundled face per process or WASM instance. Caller-supplied faces remain independent.
A parsed face keeps its decoded glyphs and a bounded set of drawn glyph coverage,
which its clones share. `OwnedFont::parse(bytes)` keeps a validated face with
its immutable bytes. Call `font()` to borrow it for each render.

Bare expressions with ordinary characters, supported control names and simple
undelimited `\def` macros can go directly to math layout. Any uncertain input,
including category changes, delimited arguments or execution primitives,
starts again through the TeX engine. Both paths record the original byte
ranges and macro expansion calls.

The CLI selects `MathFormat::Svg` or `MathFormat::Mathml` by output extension.
Use `render_math_format_with_font` to make the same selection in Rust. It
leaves the other string empty and applies the same glyph validation and limits
as `MathFormat::Both`. PDF geometry uses the same box dimensions and source runs.

`render_math_raster` and `render_math_raster_with_font` return whole-expression
top-down straight-alpha RGBA pixels, baseline/origin pixel coordinates, logical
em dimensions, MathML, and a source map. Glyph contours receive their complete
affine placement before antialiasing; stretched delimiters, synthetic italic/bold,
fraction/radical/box rules and phantoms share the existing math boxes. Quadratic
outlines and nonzero winding coverage are implemented in Rust. Rasterization is
unhinted: TrueType instruction bytecode is validated for bounds but not executed.

`Font::outline` decodes simple/composite TrueType contours, implied quadratic
points, affine/point attachments and inherited composite metrics. `Font::rasterize`
exposes individual glyph RGBA images. `encode_png_rgba` writes lossless PNG
with a native zlib and fixed-Huffman DEFLATE encoder. Small or
incompressible inputs can use stored blocks. No image or compression library
is required.

Glyph rasters allow 4096 pixels per side/four million pixels. Whole expressions
allow 16,384 per side/16 million pixels, 16,384 glyphs/rules, two million retained
points/edges, 262,144 collected tokens and an aggregate 256-million work budget.
The PNG encoder currently limits output to 4096 per side/four million pixels;
larger raw images require a host encoder. WASM binary outputs additionally have
the bridge's 32 MiB limit. Options and limits fail explicitly. These are stability
bounds, not claims of full typography or compatibility.

## Matrices and aligned equations

The native renderer accepts these environments directly in a math expression.
Separate cells with `&` and rows with `\\`.

| Environment | Cell style | Alignment and delimiters |
| --- | --- | --- |
| `matrix`, `smallmatrix` | Text, script | Centered by default. A prefix selects the delimiters. |
| `cases`, `dcases` | Text, display | Up to two left-aligned columns with a left brace. |
| `rcases`, `drcases` | Text, display | Up to two left-aligned columns with a right brace. |
| `aligned`, `alignedat` | Display | Each pair has a right-aligned column followed by a left-aligned column. |
| `gathered`, `\substack{...}` | Display, script | One centered column. |
| `array`, `darray` | Text, display | The required column specification sets the alignment of each column. |

For both matrix sizes, `p` adds parentheses, `b` adds square brackets, and
`B` adds braces. The prefixes `v` and `V` add single and double vertical bars.
A starred matrix accepts `[l]`, `[c]`, or `[r]` for all columns. For example,
`\begin{psmallmatrix*}[r]1&2\\100&30\end{psmallmatrix*}` right-aligns the
entries in a compact matrix. In an unstarred matrix, the brackets belong
to the first cell.

`alignedat` takes a braced pair count from 1 to 64. Each row can contain at
most twice that many cells. `alignedat` adds no space between pairs. The `\quad` in this example separates the two equations.

```tex
\begin{alignedat}{2}
x &= a+b & \quad y &= b+c \\
z &= d   & \quad t &= e
\end{alignedat}
```

`array` and `darray` reserve all declared columns, including empty ones.
A specification such as `{rl}` aligns the first column to the right and the
second to the left. Only `l`, `c`, and `r` are supported. Extra cells, empty
specifications, vertical positioning options, rules, inserts, and paragraph
columns produce errors. The renderer uses its own cell spacing and struts.

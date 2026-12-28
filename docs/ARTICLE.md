# Native article compiler profile

This is an explicit, expanding native interpretation of LaTeX source. It does
not execute upstream `latex.ltx` or reproduce TeX's exact typography. Compilation
executes an independently authored source bootstrap and native `article.cls`;
custom `.cls`/`.sty` files execute against the documented primitives.
[Kernel coverage](KERNEL.md) distinguishes the native bootstrap from upstream
compatibility. Unsupported syntax is an error. `examples/document.tex`
exercises the structured document features; `examples/macros.tex` exercises the
execution and source-tracking foundations.

```powershell
cargo run -p latech-cli --release -- compile examples/document.tex -o target/document.pdf
cargo run -p latech-cli -- trace examples/document.tex
```

Without `-o`, the input extension becomes `.pdf`. Timings distinguish execution /
layout from PDF serialization; total includes input reading, font parsing, and
writing, but excludes process launch. Compilation and rendering finish before
writing an existing output. Errors preserve it, and an output resolving to any input dependency is rejected.
Native writes use a complete, synchronized sibling temporary file before rename.
This protects replacement from partial writes, but is not a crash-durability
guarantee for directory metadata or a coordination mechanism for concurrent writers.

## Documents and text

Exactly one `\documentclass{article}` or a custom class, followed by `\begin{document}` and matching
`\end{document}`. Definitions may occur before or between wrapper commands.
Wrapper names/options may expand to literal text. Trailing non-comment source is
rejected without execution. The bundled article declares `10pt`, `11pt`, `12pt`,
`a4paper`, `a5paper`, `b5paper`, `letterpaper`, `legalpaper`, `executivepaper`, and
`landscape`; defaults are 10 TeX points and US Letter. Options execute in declaration
order, following the unstarred LaTeX option model. Unknown class options remain
global options for packages; unused ones produce a visible warning at document
start. See [option routing](KERNEL.md). TeX points convert to PDF points by `72/72.27`.
Paper options assign actual source dimension registers. Positive `\paperwidth`
and `\paperheight` values are read after begin-document hooks, so package/hook
assignments determine the native PDF media box. `em`/`ex` scans use the current
resident font size and x-height and restore at group boundaries.

`examples/boxes` executes a source package that builds native frames from rules
and nested boxes. It demonstrates `to` glue, vertical/top lists, shifts, empty
boxes, scoped font sizes, register copies/extraction and box hooks. Font metrics
and restricted TeX lists are described in [KERNEL.md](KERNEL.md). Resident-font
boxes paint in PDF; TFM metrics alone cannot provide the corresponding visual
glyphs and are rejected when painting is requested.

- Ordinary spaces, tabs, and single newlines normalize to spaces; blank lines and
  `\par` end paragraphs. LF, CRLF, and bare CR preserve physical byte spans.
- `%` discards its entire physical line tail, including the newline, so
  `joined% comment` followed by `word` prints `joinedword`.
- Balanced braces and `\begingroup`/`\endgroup` scope definitions, catcodes,
  and style declarations. Group kinds must match. Native and custom environments
  have distinct scopes; an unfinished inner group cannot be closed by `\end`.
- `\%`, `\$`, `\#`, `\&`, `\_`, `\{`, `\}` print literals;
  `\textbackslash`, `\textasciitilde`, `\textasciicircum`, `\dots`/`\ldots`
  print their symbols. `\ ` supplies a normalized ordinary space.
- `~` and category-11/12 literal spaces become nonbreaking spaces. Source `--`,
  `---`, two backticks, and two apostrophes become en/em dashes and double quotes.
- The embedded font must contain each input glyph. The decoder rejects
  controls and limits U+0590–08FF to these characters.
  - Hebrew letters and punctuation U+05BE, U+05C0, U+05C3, U+05C6,
    U+05D0–05EA and U+05EF–05F4.
  - Arabic punctuation U+060C, U+061B and U+061F, letters U+0621–063A,
    tatweel U+0640, letters U+0641–064A, harakat U+064B–0652, digits and
    punctuation U+0660–066D, U+0671, U+067E, U+0686, U+0698, U+06A9,
    U+06AF, U+06CC and extended Arabic-Indic digits U+06F0–06F9.
  - Hebrew points, other Arabic extensions, Syriac, Thaana and other
    characters in this range fail explicitly. The decoder also rejects
    Hebrew and Arabic presentation forms, explicit direction marks,
    embeddings, overrides, isolates and their terminators, ZWJ and ZWNJ.
    Indic and Southeast Asian shaping remain unsupported. The decoder
    rejects the main Indic, Thai, Lao, Tibetan, Myanmar and Khmer blocks.
- A horizontal line resolves direction independently within each continuous
  text style between math objects. The first strong character selects the base
  direction. Lines without a strong character default to left-to-right.
  This subset of [UAX #9](https://www.unicode.org/reports/tr9/) resolves
  nonspacing marks, European and Arabic-Indic numbers, common numeric
  separators and neutral spans. It pairs `()`, `[]` and `{}` in opening order.
  At odd levels it mirrors these brackets and `<>` using the font's cmap.
  The shaper applies OpenType lookups in logical order and reorders the
  resulting glyphs at levels two and one. Latin text and digits retain their
  internal order. Line text and source offsets stay logical. PDF text
  extractors can reorder ligature components or separate marks from a base.
  A bidi segment allows 1,048,576 scalars and 63 open brackets.
  Paragraph-wide resolution across line breaks, style or math boundaries,
  the full Unicode bidi class and mirroring tables, and explicit directional
  formatting remain open.
- Arabic joining uses [Unicode joining types](https://www.unicode.org/Public/17.0.0/ucd/ArabicShaping.txt)
  for the accepted letters. Right-joining letters connect to a preceding
  dual-joining letter or tatweel. Dual-joining letters can also connect to the
  next letter. Hamza breaks joining. Tatweel connects on both sides without
  taking a positional form. Harakat are transparent to joining. Shadda sorts
  ahead of vowels. The shaper applies `ccmp` and `locl`, then selects
  `isol`, `fina`, `medi` or `init` per letter. It applies `rlig` (including
  lam-alef in fonts that supply the ligature), then `calt` and `rclt`,
  then `liga` and `clig`. Lookup indices determine order within each stage.
  A required connected form without a matching substitution fails explicitly.
  Harakat require a preceding base in the same style and a matching GPOS
  attachment after substitution. Arabic marks have zero advance. Use
  `compile --font` with a font such as DejaVu Sans for Arabic.
- U+0300–036F combining marks are accepted when the selected script's GPOS `mark`
  lookups cover the mark and the preceding base glyph in the same style, or
  provide a mark-to-ligature anchor for that mark, and accept the mark under
  their GDEF lookup flags; otherwise unattached or unsupported combining
  sequences fail explicitly. Precomposed accents remain accepted. Unicode
  normalization and composition are not applied: a decomposed base and mark are
  positioned directly rather than replaced by a precomposed glyph.
- Horizontal article layout first stably sorts each accepted U+0300–036F
  combining-mark sequence by Unicode Canonical Combining Class, preserving
  source order for equal classes and starting a new sequence at class zero,
  then applies bounded OpenType shaping for the default language system of the
  first strong script in each space-delimited word. Direction changes and
  transitions between Arabic and Hebrew also split shaping runs.
  GDEF version 1.0–1.3 supplies glyph classes (base, ligature, mark and component),
  MarkAttachClassDef and MarkGlyphSetsDef. GSUB default features
  (`ccmp`, `locl`, `rlig`, `liga`, `clig`, `calt` and `rclt`, plus the selected
  LangSys required feature) are applied in lookup-index order outside Arabic.
  Supported lookups are SingleSubst formats 1 and 2, MultipleSubst format 1,
  AlternateSubst format 1 (selecting the first alternate), LigatureSubst
  format 1, ContextualSubst formats 1–3, ChainingContextualSubst formats 1–3,
  ReverseChainSingleSubst format 1 and extension lookup type 7 wrapping any of
  these; contextual lookup records apply nested lookups to the matched input
  sequence. Ligature lookups replace matching component sequences with one
  glyph. Reverse-chaining lookups substitute one covered glyph per position and
  process a lookup from the last glyph to the first, so a glyph's lookahead
  observes substitutions already made to its right while its backtrack sees
  unsubstituted glyphs to the left. GPOS applies `kern`, `curs`, `mark`, `mkmk`
  and the required feature in lookup-index order after substitution. Extension
  lookup type 9 can wrap any supported positioning type. ContextPos (type 7)
  and ChainContextPos (type 8) match glyph IDs, classes or coverage tables
  in formats 1, 2 and 3, respectively. Chaining rules also test preceding
  and following glyphs. The first matching rule applies its `PosLookupRecord`
  entries in table order. Each sequence index selects a glyph in the input
  after GDEF filtering. Nested lookups use their own flags. A match consumes
  the input even when the rule has no records. Each input, backtrack and
  lookahead sequence can contain up to 64 glyphs. Rules allow 64 records
  and eight lookup levels including the outer lookup. Invalid contextual
  offsets, counts or indices, unsupported nested lookups, cycles and work
  limit violations produce shaping errors.
  SinglePos and PairPos formats 1 and 2 apply signed x and y placement and
  horizontal advance adjustments in font design units. Mark attachments follow
  the final base position and intervening advances. SinglePos reports
  unsupported device and variation adjustments explicitly.
  CursivePos format 1 connects a covered glyph's entry anchor to the
  nearest preceding visible covered glyph's exit anchor. In left-to-right text,
  the exit sets the preceding advance and the entry reduces the current
  advance and shifts its origin. Right-to-left text uses the entry for the
  current advance and the exit to adjust the preceding advance and origin.
  Cursive cross-direction anchors assign y offsets and propagate accumulated
  attachment offsets across chains.
  The lookup `RightToLeft` flag selects the chain orientation as in HarfBuzz.
  GPOS `mark` MarkBasePos format 1 subtables (including lookup type 9 wrapping
  type 4) attach combining marks to the nearest preceding non-mark glyph in the
  word using anchor x and y offsets in design units, including any positioned
  offset of the attached base glyph. GPOS `mark` MarkLigPos format 1 subtables
  (including lookup type 9 wrapping type 5) attach combining marks to covered
  ligature glyphs using their component anchor matrices; a mark skipped between
  ligature components selects the component it followed, while a mark after the
  ligature selects its last component, and missing component anchors leave the
  mark available for a later subtable or lookup. GPOS `mkmk` MarkMarkPos format
  1 subtables (including lookup type 9 wrapping type 6) then attach a covered
  mark glyph to the preceding visible glyph when that glyph is covered by the
  subtable's second-mark coverage, aligning anchors against the previous mark's
  positioned offset. Mark-to-mark attachment only combines marks belonging to
  the same base or ligature component, matching HarfBuzz. Lookup flags are
  honored on both GSUB and GPOS lookups: `IgnoreBaseGlyphs`, `IgnoreLigatures`,
  `IgnoreMarks`, `UseMarkFilteringSet`
  with the lookup's `markFilteringSet` index, and `MarkAttachmentType` with the
  GDEF mark attachment class. GDEF class zero is not skipped, and component
  class 4 is not skipped by the three ignore flags. `IgnoreMarks` supersedes
  mark filtering sets and mark attachment types, and a mark filtering set
  supersedes a mark attachment type. Ignored glyphs are skipped when matching
  ligature components, contextual/chaining input, reverse-chaining input and
  backtrack/lookahead sequences, pair-positioning neighbors, mark-to-base and
  mark-to-ligature base searches and mark-to-mark previous-mark searches. A
  ligature lookup that skips combining marks retains those marks, with their
  own source ranges, after the
  substituting ligature glyph, and mark lookups can anchor them to the matching
  component of a covered ligature glyph. GDEF mark classes also skip uncovered
  mark glyphs while searching for a mark base. The `RightToLeft` lookup flag is
  accepted and used by cursive attachment; other lookups ignore it. Cursive
  entries or exits with a zero anchor offset do not attach, and missing coverage
  or anchor records leave the glyph sequence unchanged. These changes affect
  line-breaking widths, table column widths, baselines and PDF glyph positions.
  The bundled Libertinus Serif face has no GSUB table, but its `mark` feature
  positions combining marks on Latin bases and its `mkmk` feature stacks covered
  mark pairs such as U+0301 followed by U+0300 on the preceding acute mark; the
  supplied CFF1 fixture ligates
  `ff`, `fi`, `fl`, `ffi` and `ffl` and also kerns ligature glyphs such as `ff`
  before punctuation.
- Shaping uses existing glyph IDs, GSUB substitution outputs and GPOS kern,
  cursive, mark-to-base, mark-to-ligature and mark-to-mark positioning, and
  runs only within one style and between spaces. Single and alternate
  substitutions keep their source range and take the substitute's advance;
  multiple substitutions expand one source scalar into several glyphs sharing
  its range; reverse-chaining substitutions keep the covered glyph's range and
  take the substitute's advance; contextual records can combine substitutions.
  Ligature runs retain their multi-character source range and map to the
  substituted glyph's original outline and advance; marks skipped by a
  ligature lookup keep their own source ranges and component associations,
  combining marks keep their own source range and advance while canonical
  ordering can reorder their positioned runs, and anchor offsets move them
  relative to the base, ligature component or preceding mark. Cursive
  attachment keeps each glyph's source range and original outline while
  changing its advance, x offset and propagated y offset. PDF output maps each
  ligature glyph code to a multi-scalar ToUnicode destination;
  multiple-substitution clusters and alias-bearing CFF1 documents also emit
  bounded `/ActualText` spans. Other GSUB feature tags, device-table
  adjustments, language-specific LangSys records, vertical values, other
  GPOS features and Unicode normalization or composition remain unsupported.
  Cursive positioning is limited to horizontal layout and the selected
  default LangSys.
  Mark-to-ligature positioning uses the same default LangSys, single-style,
  space-delimited word scope and GSUB ligature component tracking.
  Combining-mark reordering covers the accepted U+0300–036F marks and
  Arabic harakat before shaping and attachment. Outside the GPOS errors
  described above, unsupported lookups or malformed tables can be skipped. Malformed GDEF leaves glyph
  classes, mark classes and mark sets unavailable. A missing or out-of-range
  mark filtering set ignores all marks for that lookup. Reserved lookup-flag
  bits are ignored.
  Ligature rules are capped at 32 components and 65,536 rules; a match spanning
  more than 64 source bytes is ignored. Multiple substitution allows up to 32
  outputs per source glyph, alternate sets up to 64 glyphs, substitution rules
  and total outputs up to 65,536, contextual/chaining sequences up to 64 glyphs
  with 64 lookup records per rule, reverse-chaining backtrack/lookahead
  sequences up to 32 glyphs with matching input coverage and substitute
  counts, and nested contextual lookup application to 8 levels.
  Mark attachment parsing caps mark classes at 256 and anchor matrices at
  1,000,000 entries; MarkLigPos requires matching mark/ligature coverage and
  array counts, and caps total component/class anchor entries per subtable at
  1,000,000; cursive positioning requires matching coverage and entry/exit
  record counts; GDEF parsing caps mark glyph sets at 4,096 and total glyph
  entries across sets at 1,000,000. Text in scripts without a
  supported default-feature substitution or `kern`/`curs` feature, including
  the bundled face's Hebrew coverage, keeps plain glyphs and advances.
  The visual order can still change. Combining marks without a matching
  attachment, including those in the CFF1 fixture, are rejected explicitly.
- `\textbf`, `\textit`, `\emph`, `\textrm`, `\textnormal` take braced inline
  arguments. Nested emphasis toggles italic. Declarations `\bfseries`, `\itshape`,
  `\normalfont`, `\normalsize`, `\tiny`, `\small`, `\large`, `\Large`, `\huge` are scoped.
  Bold uses a light text stroke and italic a shear of the regular embedded font;
  these are synthetic styles, not separate font faces. `\texttt`/`\textsf` fail.
- `\noindent` changes the next paragraph. `\centering` changes scoped alignment.
  `\\`, `\newline`, `\linebreak` force a line break; `\newpage`/`\clearpage` ends a paragraph
  and advances if the page has content. Terminal/consecutive breaks add no blank
  pages. `\smallskip`, `\medskip`, `\bigskip` add fixed native spacing.

## Structured content

| Feature | Accepted behavior |
| --- | --- |
| Title | `\title`, `\author`, `\date`, followed by `\maketitle`; centered styled blocks |
| Headings | `\section`, `\subsection`, `\subsubsection`, numbered or starred, with braced titles; optional short titles fail |
| Alignment | `center`, `flushleft`, `flushright` environments |
| Quotation | `quote`, `quotation`; native inset paragraph layout |
| Abstract | `abstract`; centered heading and smaller inset text |
| Lists | Nested `itemize`, `enumerate`, `description`; `\item` and optional `[label]`; descriptions require labels |
| References | `\label` after numbered headings/items or inside numbered equations; `\ref`/`\eqref`, including forward references |
| Tables | `tabular` with `l`, `c`, `r`, literal vertical separators in the column specification, `&`, row `\\`, `\hline`; styled cells and inline `$...$` math |
| Custom environments | `\newenvironment`/`\renewenvironment` with braced start/end bodies and optional `[arity][default]` and starred forms; end body executes before scope closes |

Tables use natural column widths and padding, with no wrapping cells. A table
must fit on one page; over-wide/tall tables and wrong column counts fail. Native
list counters are simple decimal numbers, including nested enumerations. References
resolve before layout, so no external auxiliary file is needed for `\ref`.
Duplicate labels and undefined references fail. Custom environments can override
native names; `document` is reserved. Their end bodies may close environments
opened by their start bodies, but must restore the declared group depth.
`\pageref`, TOCs, footnotes,
figures, graphics, bibliography, and arbitrary kernel-dependent rendering packages are not implemented.
Captured inline arguments (titles, headings, description labels, table cells) accept
nested style groups, literals, `$...$`, and deferred `\ref`; other unsupported
commands inside them fail.

## Mathematical boxes

Inline `$...$` and `\(...\)`; displayed `$$...$$`, `\[...\]`, `displaymath`,
`equation*`, numbered `equation`, `align*`, and `gather*`. Equations can contain
nested matrix/cases environments and `\label`. Numbered `align`/`gather`, tags,
per-row labels, and `\notag` are not implemented. `\eqref` renders parentheses.

The shared engine includes atom spacing, scripts, fractions/binomials, indexed
radicals, scalable paired delimiters, accents, operator limits, native matrices,
alignment, and semantic MathML/SVG output. See [the precise math profile](MATH.md).
Formulas are indivisible inline boxes; oversized width or page height fails
explicitly. PDF and browser use the same boxes and embedded regular font.

## TeX execution profile

Source characters are read only when another token is requested, using an ASCII
category table and sparse Unicode overrides. Control names are interned; active
characters have separate bindings. Defaults follow ordinary article categories,
with alphabetic Unicode characters treated as letters. Stored tokens retain their
original character/category pair after subsequent category changes. Expansion uses
shared immutable bodies and iterative frames, never a reparsed expanded string.

- `\def`/`\gdef`, `\edef`/`\xdef`; consecutive `#1`…`#9` parameters may use
  literal prefixes and delimited argument endings. Delimiters compare complete
  token meanings and match outside balanced argument groups. `##` retains a
  parameter marker for a later nested definition. Active characters can be targets.
- Undelimited arguments skip spaces and take one token or a balanced group with
  outer braces removed. `\long` permits paragraph tokens in arguments; ordinary
  non-long macros reject them.
- `\newcommand`, `\renewcommand`, `\providecommand`, control or braced targets,
  and optional `[arity]`. An optional `[default]` supplies argument 1; callers may override it with `[value]`.
  Starred forms reject paragraph arguments; unstarred forms permit them. Defaults
  retain their captured catcodes and execute with the macro invocation.
- `\let` snapshots current meanings; optional `=`; global variants. Redefining
  the original does not change the copied meaning. `\relax` has no output.
- `\noexpand`, `\expandafter`, `\csname`/`\endcsname`, expanded definitions.
  Noexpand preserves control-token identity while temporarily giving expandable
  commands TeX's distinct relax257 meaning for comparisons and assignments.
- Nested `\iftrue`, `\iffalse`, `\ifdefined`, `\ifcsname`, `\ifx`, `\ifnum`, `\if`, `\ifcat`,
  `\ifodd`, `\ifcase`/`\or`, `\else`, `\fi`; boolean flags via `\newif`.
  Skipped branches do not execute definitions or assignments.
  `\unless` reverses an immediately following unexpanded boolean conditional.
- `\count0`…`\count32767`, `\newcount`, `\countdef`, `\the`, `\number`,
  `\advance`, `\multiply`, `\divide`; checked integer arithmetic and local/global
  restoration with maximum magnitude 2,147,483,647. Decimal, octal, uppercase hex,
  backtick character, chardef, and catcode operands; `\numexpr` internal expressions.
  Token registers, character/string primitives, lookahead, and independent counters
  are described in [KERNEL.md](KERNEL.md), along with typed dimension/glue registers
  and their arithmetic. Unrestricted TeX paragraph/page layout remains unfinished.
- Local/global `\catcode` accepts decimal scalar/category, or a backtick literal /
  one-character control operand. Categories 0–15. Numeric scans may expand values.
  A terminating space is consumed; non-space lookahead retains its old category.
- Global definitions/register/category assignments survive all enclosing undo
  scopes, including later local overwrites. Environment groups scope them too.

Category-9 input is ignored; category-14 removes the physical line tail;
category-15 fails. Category-5 input terminates its physical line, including a
non-newline character assigned that category. LF/CRLF/CR correspond to logical
character 13 while retaining original spans. Explicit category/group semantics
can differ from the editor's raw source assumptions.

Per-run limits: 128 pending expansion frames, 2,000,000 consumed raw/replayed
tokens, 4,096 expansions without delivering a token to an execution scanner.
Assignments count as useful execution even when no paragraph text is emitted. Tail reuse remains
bounded by the token/expansion budgets. The execution scanner performs TeX's
byte `^^` rewriting and trims physical-line ASCII spaces. Classic raw 8-bit input,
format dumps, complete upstream initialization, and output routines remain
unfinished. The native source bootstrap and class/package loader execute within
these bounds.

## Input files and native packages

`InputProvider` separates execution from file access. `MemoryFiles` handles browser
and in-memory projects with normalized slash paths and virtual-root traversal checks.
`latech-host::LocalFiles` resolves relative to the current file and configured project
roots, tries `.tex` for extensionless input, caches immutable contents per build, and
accepts unsaved editor overlays. It does not search a system TeX distribution or fetch
packages. File access policy belongs to the host; the CLI can read explicit local paths.

- `\input{path}` and unbraced `\input path` execute lazily; filenames may expand.
  Definitions and category changes are shared across files. Relative nested inputs
  resolve from the including file. Macro replacement tokens keep their original catcodes.
- `\endinput` requests forced EOF at the next physical-line read. If the remainder
  of the current line opens another input, that input can consume the request,
  following TeX's global forced-EOF behavior. Files missing a terminal newline
  receive TeX's synthetic endline; EOF comments suppress it. Physical locations stay
  within the unchanged source, using a zero-width EOF span for synthetic input.
- Scoped `\everyeof` tokens run once before a file's natural EOF, with definition
  and invocation origins. Forced EOF and document termination suppress them.
  Numbered text streams do not run this hook.
- Immediate `\openout`/`\write`/`\closeout` output is staged; numbered input streams
  support `\openin`, `\read`, `\readline`, `\closein`, and `\ifeof`. Deferred
  output still requires output routines and fails explicitly.
  Closed staged text files may be executed with `\input` and rewritten later;
  each execution snapshot preserves its original bytes and source origins.
  Input of a still-open output file is explicitly unsupported.
- `\include{path}` inserts page boundaries. `\includeonly`, auxiliary checkpoints,
  and TeX's exact include bookkeeping are not implemented.
- Classes and packages execute lazy ordinary TeX source, including nested loads,
  once-only registration, options, metadata/version requests, and lifecycle hooks.
  `@` becomes a letter for resource execution and restores afterward; definitions
  remain visible. `\makeatletter`/`\makeatother` are scoped category assignments.
  The source bootstrap and fallback article have `latech:` source paths. Host files
  override the bundled article; missing packages fail. No TeX installation or automatic
  network lookup is used. Details and limits are in [KERNEL.md](KERNEL.md).
- Limits: 16 MiB accumulated source, 4,096 physical source snapshots, and 32 simultaneously active files;
  include cycles and nested input during filename scanning fail with source diagnostics.

`SourceMap::locate` resolves global spans into immutable file snapshots and file-local
byte spans. `ProjectError` retains the map for errors. Included-file compiler diagnostics
anchor to the root input call and retain the physical child location as related information.

## Source tracking and APIs

`tokens` uses the independent raw editor scanner. `syntax` prints its recoverable
CST and resolved symbols. `expand` prints executed token categories, physical UTF-8
spans and invocation IDs; `--latex` enables the source bootstrap. `trace` compiles and prints invocation records and each
layout line's display-to-source runs without writing PDF.

Core exposes `Font::parse(BUNDLED_FONT)`, `compile(source, &font)`,
`compile_with_provider(source, path, &font, &mut provider)`, `TexEngine`,
`SourceMap`, `parse(source) -> SyntaxTree`, and `lint(source)`. `Document` contains
pages and the expansion map. `Line` contains displayed text, source runs, positioned
`TextRun`s, and rules; `Page` also contains rules for tables. The backend exposes
`latech_pdf::render(&document, &font)`. Persistent callers can reuse a parsed font.

`Line::origin_at(byte_offset)` maps a displayed scalar to physical source and an
expansion link, rejecting mid-scalar offsets and EOF. Repeated arguments retain
physical argument spans. Contiguous linear runs merge; generated numbers, math,
escapes, normalized spaces, NBSP, and punctuation use nonlinear origins. Contiguous
punctuation contributors merge; mixed origins map to the first contributor.
Errors point at the outer macro call, with bounded related physical/definition/call
locations. The CLI and LSP use UTF-16 positions. Provenance stays in the display IR;
Multi-file origins include file paths, local spans, and include invocation origins.
SyncTeX and PDF click navigation remain future work.

## Layout, fonts, and performance

One-inch page margins; first paragraph line normally indents 1.5 em; paragraph
spacing 0.5 em. Styles, headings, lists, and math change spacing. Baseline distance
is at least 1.35 em and reserves incoming math height and previous descenders.
Headings try to stay with following text. Pagination and word wrapping are greedy,
not TeX's paragraph/page optimizers. Nonfinal lines stretch ordinary glue by at
most two extra natural space widths; final lines remain natural. Hyphenation
and mid-word splitting are absent; shaping is limited to the documented
canonical combining-class ordering, default-language-system GSUB substitution
(single, multiple, alternate, ligature, contextual/chaining and
reverse-chaining), GDEF glyph and mark classes with lookup flags, and GPOS
`kern`, `curs` and `mark`/`mkmk` subsets including MarkLigPos
ligature-component attachment.

PDF 1.7 uses classic cross-reference offsets, uncompressed streams, explicit
advances and ToUnicode maps. The default TrueType path uses Type 0 / Identity-H,
CIDFontType2 and a CID-to-glyph map. The compiler embeds the painted TrueType
glyphs, their composite components, and the missing-glyph entry in one font
program. A font that disallows subsetting, has unsupported tables, or yields no
size savings keeps its complete program. `compile --font <font.ttf|font.otf>`
selects another static face. CFF1 uses CIDFontType0 and the original program's
character collection. See [CFF embedding and limits](CFF.md#pdf-embedding).
Styles and mathematical rules use positioned native drawing commands. Empty bodies
produce a valid blank page. Font provenance and OFL license are in `assets/fonts/`.

The shared font reader borrows table views, caches ASCII metrics, supports
static `glyf`/CFF1 Unicode `cmap` format 4/12, and checks bounds and embedding
flags. It provides exact outlines and unhinted native rasterization; general
shaping and full font sanitization remain separate work.
Compiler/core/PDF/CLI have zero external dependencies and no external TeX process.
Styled/math boxes, source trees, and invocation traces allocate; ordinary text
uses merged spans and a single-style PDF fast path. Whole-buffer compiler execution
and layout are rebuilt on each request. Stream compression, allocation
profiling, reusable execution checkpoints, and comparative engine benchmarks remain
work items. See [verification](VERIFICATION.md) and [the editor](EDITOR.md).

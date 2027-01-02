# Latech

> **Blood migration in progress (2026-12-26).** The implementation language is
> now Blood. Root `workspace.blood` and the packages under `crates/*` replace the
> Rust crates in place; Rust sources were removed from `main` and preserved in
> Git history (`3f0caf69`) only as the porting baseline. Read
> [.agents/skills/blood/SKILL.md](.agents/skills/blood/SKILL.md) and
> [current verified progress](docs/BLOOD-MIGRATION.md#current-verified-progress).
> The tracker retains pre-migration milestones. The Blood migration row tracks
> the port, and benchmark rows labeled **Blood CLI** measure the new compiler.

A native Blood LaTeX-to-PDF compiler with a recoverable source parser, linter,
and language server. Compiler and editor features share source spans and symbol
analysis; the execution frontend additionally uses lazy, dynamic catcodes.

## Project progress

[Render gallery](docs/showcase/README.md) · [Four-engine benchmarks](docs/showcase/README.md#build-times) · [Run on Boat](docs/showcase/README.md#run-the-four-engines)

**74 of 101 milestones verified (73% overall).** Each item separated by `·`
is one milestone. The percentages count verified milestones on `main` and
round to the nearest whole percent. A milestone moves to Verified after it
works on representative inputs using the published code. A completed row
covers its listed milestones. Full LaTeX compatibility and overall performance
remain open.

| Project | Progress | Verified | Open |
| --- | ---: | --- | --- |
| [TeX core engine](docs/KERNEL.md) | 56% (5/9) | Dynamic catcodes · Scoped expansion, register and expression arithmetic, execution traces and error recovery · Paragraph and page building with [font expansion and protrusion](docs/SOURCE-PDF.md#use-microtype), last-line fitting, penalty lists, discard lists and [directional text and displays](docs/KERNEL.md#directional-paragraphs-and-displays) · TeX math lists, scoped missing-glyph diagnostics, text accents and TFM metrics · Versioned saved formats | [Full TRIP and e-TRIP passes](docs/CONFORMANCE.md) · Remaining TeX and e-TeX execution · Remaining pdfTeX primitives · XeTeX and LuaTeX extensions |
| [LaTeX kernel, classes, and packages](docs/KERNEL.md) | 70% (7/10) | Upstream `latex.ltx` through `\dump` · Stock `article`, [REVTeX with CVM](docs/SOURCE-PDF.md#build-a-journal-article) and selected package runs · Hyperref links and bookmarks · Native BibTeX and [minimal BibLaTeX with the native Biber backend](docs/SOURCE-PDF.md#resolve-references-and-bibliographies) · [Unmodified `pdflatex.ini` bootstrap](docs/NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format) · [TikZ and PGF compatibility on representative diagrams](docs/SOURCE-PDF.md#draw-with-tikz-and-pgf) · [Publisher and third-party class coverage](docs/SOURCE-PDF.md#build-a-journal-article) | Standard-class and required-package parity · Full BibLaTeX and Biber coverage · Complete expl3/l3build compatibility |
| [Native compiler CLI](docs/SOURCE-PDF.md) | 86% (6/7) | Article PDFs and saved-format [PDF and DVI jobs](docs/SOURCE-PDF.md#classic-dvi-output) · Expansion and shipout tracing · Generated-file reporting · Output preservation on failure · [One-command LaTeX builds with automatic BibTeX](docs/SOURCE-PDF.md#build-a-paper), [Linux engine selection](docs/SOURCE-PDF.md#choose-a-build-engine) and [reproducible job clocks](docs/SOURCE-PDF.md#set-the-job-clock) · Indexed resource discovery in TeX Live | Packaged cross-platform releases |
| [PDF, graphics, and fonts](docs/SOURCE-PDF.md) | 50% (5/10) | Embedded TrueType, [variable TrueType default/axis/named instances](docs/SOURCE-PDF.md#variable-truetype-fonts) with `fvar`/`gvar`/`HVAR`/`MVAR`, static CFF1, [Type 1 with CVM glyph and encoding subsetting](docs/SOURCE-PDF.md#type-1-fonts-in-cvm) and [PK bitmap fonts](docs/SOURCE-PDF.md#pk-bitmap-fonts) with [TeX virtual fonts and placeholder rules](docs/SOURCE-PDF.md#tex-virtual-fonts) · PNG, JPEG, imported PDF pages and clipped figure forms · [Unicode extraction and custom font maps](docs/SOURCE-PDF.md#map-pdf-glyphs-to-text) for text, ligatures, Computer Modern, Latin Modern and AMS symbols, including per-font controls in CVM · Native unhinted rasterization and [PNG/PDF compression](docs/PERFORMANCE.md#native-pdf-streams-on-2026-12-29) · Native magnification, grouped text, device color stacks, bounded source-page color/background specials, PDF links and bookmarks | Remaining pdfTeX PDF controls · Tagged PDF parity · Complex-script shaping and bidirectional text · Remaining variation tables, variable CFF2 and hinting · PDF/A and PDF/UA profiles |
| [Source parser and linter](docs/EDITOR.md) | 86% (6/7) | Lossless tree with error recovery · File-local source ranges · Symbol indexing · CLI and browser diagnostics · Configurable lint rules · Package placement, option clashes and documented conflicts | Full source syntax coverage |
| [Language server](docs/EDITOR.md) | 89% (8/9) | Incremental UTF-16 edits · Cancelable diagnostics and PDF export with [links to unsaved chapters for automatic checks](docs/LSP-SOURCE.md#chapter-warnings-and-errors), [compiler warning limits](docs/LSP-SOURCE.md#compiler-warning-limits), [separate token limits](docs/LSP-SOURCE.md#compile-a-source-pdf), [indexed fonts](docs/LSP-SOURCE.md#compile-a-source-pdf), [dvips specials](docs/LSP-SOURCE.md#export-with-dvips) and [automatic reruns and native BibTeX](docs/LSP-SOURCE.md#export-the-research-paper) · Definitions, references and rename for literal declarations, plus [local navigation for aliases and static names](docs/EDITOR.md#local-aliases-and-constructed-names) · [Command suggestions](docs/EDITOR.md#command-suggestions), cross-file label lists, ranges, completion and hover with local definition priority, syntax and package placement fixes, and semantic token deltas · Citation navigation and bibliography previews · Cancelable workspace symbol searches across open and closed files, including [Beamer frame titles](docs/EDITOR.md#beamer-frame-titles) · [Definitions, hover and references through executed macro calls in the root and open chapters](docs/EDITOR.md#local-aliases-and-constructed-names) · [Preemptive cancellation and incremental execution](docs/EDITOR.md#cancelling-document-requests) | Exact navigation for ambiguous or context-dependent dynamic macro expansions |
| [Full browser and Node library](packages/latech-math/README.md) | 67% (6/9) | PDF and [DVI builds](packages/latech-math/README.md#source-format-dvi) from virtual projects and [local folders](docs/WEB.md#open-an-existing-paper) · Reusable stock formats in Chrome · Shared MathML, SVG, and raster output with [command declarations](packages/latech-math/README.md#commands-in-expressions), [labeled arrows and accents](packages/latech-math/README.md#labeled-arrows-and-accents) · Typed errors and source maps · In-browser kernel initialization · [Cross-browser qualification](packages/latech-math/README.md#cross-browser-qualification) | Native driver and resource parity · Full KaTeX math feature coverage · Public package release |
| [Browser Workbench](docs/WEB.md) | 100% (6/6) | Multi-file editor and PDF preview · Worker compilation and diagnostics · Retained formats and auxiliary files · Format creation and persistent bundles · Automatic reference and bibliography reruns · Cross-browser project checks | — |
| [Fast Math](packages/latech-fast-math/README.md) | 100% (7/7) | Synchronous MathML API with zero runtime dependencies · Common math, infix, generalized and continued fractions, matrices, fixed-column arrays and alignment · Browser playground · Local expression benchmark · Scoped macros with [expansion controls](docs/BLOOD-SCRIPTS.md#protecting-macro-calls-from-expansion), [boxed math in text arguments](docs/BLOOD-SCRIPTS.md#boxed-math-in-text-arguments), [text spacing after `\boxed`](docs/BLOOD-SCRIPTS.md#text-spacing-after-boxed), [text spacing with `\relax` and `\show`](docs/BLOOD-SCRIPTS.md#text-spacing-after-show), [empty rule shifts](docs/BLOOD-SCRIPTS.md#empty-rule-shifts), [font resets](docs/BLOOD-SCRIPTS.md#font-resets-and-macro-arguments), [space widths and ellipses](docs/BLOOD-SCRIPTS.md#space-widths-and-ellipses-in-optional-arguments), [spacing in scripts and modular arithmetic](docs/BLOOD-SCRIPTS.md#spacing-in-scripts-and-modular-arithmetic), [declarations in sets and fractions](docs/BLOOD-SCRIPTS.md#declaration-scope-in-sets-and-fractions), [nested text fonts](packages/latech-fast-math/README.md#fonts-styles-colors-and-symbols), AMS operator declarations, 22 labeled arrow commands and 22 additional accents and brackets · Array rules, spanning cells, and matrix controls · [Matched-feature browser comparisons](docs/PERFORMANCE.md#fast-math-in-browsers) | — |
| [Conformance suite](docs/CONFORMANCE.md) | 71% (5/7) | Pinned TeX Live, LaTeX2e, LaTeX3, and l3build inputs · Reviewed upstream transcript and DVI adapters · Local native, LSP, and WASM checks · [Complete TRIP and e-TRIP protocol automation](docs/CONFORMANCE.md#trip-and-e-trip-protocol-automation) · [Full-document and package matrix](docs/DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes) | Remaining upstream execution adapters · Cross-platform regression runs (Linux runner verified; native Windows/macOS execution pending) |
| [Performance](docs/PERFORMANCE.md) | 75% (6/8) | Cold and warm native baselines · Framed editor and browser timing · Paired measurements for shipped changes · [Equal-output native engine comparisons](docs/PERFORMANCE.md#native-builds-against-pdflatex) · [Allocation and peak memory budgets](docs/PERFORMANCE.md#native-cli-memory-and-allocation-budgets) · [Generated benchmark catalog with refresh check](docs/BENCHMARKS.md) | Safe incremental TeX execution · Cross-engine performance targets on the shared corpus |
| [Production readiness](docs/RELEASES.md) | 20% (1/5) | [Deterministic Linux x86-64 release archive verified](docs/RELEASES.md#platform-verification-status) | Code license and public npm package release · Native Windows and macOS release archives executed and verified · Cross-platform malformed-input, fuzz and resource-limit campaign · Versioned compatibility matrix and per-release install/upgrade guide |
| [Blood migration](docs/BLOOD-MIGRATION.md) | 86% (6/7) | [Root Blood workspace and complete Rust removal](docs/BLOOD-MIGRATION.md#root-layout) · JSON/LSP wire and protocol port · Core source model, parser, linter and editor analysis · [TeX/layout/fonts/PDF/math port](docs/BLOOD-MIGRATION.md#port-milestones) · [CLI/host/LSP/WASM/browser port](docs/BLOOD-MIGRATION.md#port-milestones) · [Blood tooling and docs port](docs/BLOOD-MIGRATION.md#port-milestones) | Full compatibility/performance baseline and final browser bootstrap cleanup |

## Verified benchmarks

In the [2027-01-01 Boat run](docs/BLOOD-SCRIPTS.md#gallery-scenarios-on-2027-01-01),
**pdfLaTeX had the lowest median on all four papers with empty
user caches.** It also beat first-use Latech in every pair when we gave
the references warm tools. **Latech finished first in every warm clean
build and after every small edit.**

First-use times for Latech and LuaLaTeX overlapped on PGFPlots, Beamer
and REVTeX. The [full tables](docs/BENCHMARKS.md#gallery-builds) show
every engine, range and paired result. The tables measure the wait for
each engine's finished PDF.

The [output check](docs/BLOOD-SCRIPTS.md#what-matched-in-the-pdfs) found
matching Latech and pdfLaTeX pixels on all nine pages before and after the
edits. REVTeX text extraction differed. XeLaTeX omitted the seven REVTeX
bookmarks.

The paper and editor tables cover earlier revisions. On 2026-12-27,
pdfLaTeX finished sooner in all 24 paper pairs.

<!-- benchmarks:start -->
### Gallery builds

Latech `fc4d0256` · 2027-01-01 · [Raw samples](docs/showcase/results.json) · [PDFs and method](docs/showcase/README.md#method)

Median wall time in milliseconds across 5 rounds. Lower is faster. Each paper shows the reference with the lowest median. A bold name means that engine’s slowest run beat the other engine’s fastest run.

First use starts with empty user caches. Installed formats and system caches stay available. Clean builds start without project outputs. Edits keep the previous build’s files. The last comparison gives the references a head start.

#### First build with empty user caches

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 2286.40 | pdfLaTeX 868.14 | **pdfLaTeX** |
| Beamer | 2191.67 | pdfLaTeX 999.45 | **pdfLaTeX** |
| ACM | 2448.62 | pdfLaTeX 900.55 | **pdfLaTeX** |
| REVTeX | 2528.00 | pdfLaTeX 684.49 | **pdfLaTeX** |

#### Clean build with warm tools

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 253.08 | pdfLaTeX 915.16 | **Latech** |
| Beamer | 322.93 | pdfLaTeX 1025.75 | **Latech** |
| ACM | 280.19 | pdfLaTeX 763.16 | **Latech** |
| REVTeX | 172.15 | pdfLaTeX 696.75 | **Latech** |

#### Rebuild after a source edit

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 60.67 | XeLaTeX 489.74 | **Latech** |
| Beamer | 105.33 | pdfLaTeX 496.05 | **Latech** |
| ACM | 68.18 | pdfLaTeX 415.88 | **Latech** |
| REVTeX | 37.54 | pdfLaTeX 233.31 | **Latech** |

#### First use of Latech against warm references

This compares the first Latech build with each reference’s clean build in the same round. It reuses the samples above.

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 2286.40 | pdfLaTeX 915.16 | **pdfLaTeX** |
| Beamer | 2191.67 | pdfLaTeX 1025.75 | **pdfLaTeX** |
| ACM | 2448.62 | pdfLaTeX 763.16 | **pdfLaTeX** |
| REVTeX | 2528.00 | pdfLaTeX 696.75 | **pdfLaTeX** |

[All engines, ranges and paired results](docs/BENCHMARKS.md#gallery-builds)

**Reading the earlier paper and editor tables.** Median wall time in milliseconds. **Ratio** divides the competitor’s median by Latech’s. Above 1× favors Latech. Wins count rounds in which Latech finished sooner.

### Paper builds and resource use

Latech `a0778e51` and pdfLaTeX · 2026-12-27 · [Raw samples](benchmarks/compiler-a0778e51.json) · [Commands and checks](benchmarks/compiler-a0778e51.md)

Single passes read identical settled auxiliary files. Complete builds start without project outputs. Both use warm formats and run on one logical CPU.

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| research-paper · settled single pass | pdfLaTeX | 374.61 | 771.60 | 0.486× | 0/6 |
| research-paper · complete build | pdfLaTeX | 1118.70 | 1207.97 | 0.926× | 0/6 |
| lost-sample · settled single pass | pdfLaTeX | 585.66 | 1381.59 | 0.424× | 0/6 |
| lost-sample · complete build | pdfLaTeX | 1134.19 | 1866.54 | 0.608× | 0/6 |

**First use.** Starting with an empty format cache, the research paper took 20.89 seconds and 208.25 MiB peak RSS in Latech. The distribution supplied a prebuilt pdfLaTeX format.

Resource pairs show **Latech / pdfLaTeX** medians.

| Task | CPU ms | Peak RSS MiB | Disk writes KiB |
| --- | ---: | ---: | ---: |
| research-paper · settled single pass | 750.00 / 365.00 | 86.66 / 30.92 | 960.00 / 168.00 |
| research-paper · complete build | 1190.00 / 1065.00 | 182.55 / 30.99 | 132.00 / 532.00 |
| lost-sample · settled single pass | 1355.00 / 575.00 | 100.77 / 32.56 | 1668.00 / 208.00 |
| lost-sample · complete build | 1845.00 / 1115.00 | 210.15 / 32.60 | 164.00 / 420.00 |

### Editor sessions

Latech `6fb2159e` and TexLab 5.25.1 · 2026-12-26 · [Raw samples](benchmarks/lsp-texlab-6fb2159e.json) · [Scenarios and checks](benchmarks/lsp-texlab-6fb2159e.md)

Each pair launches fresh servers on one CPU with warm filesystem caches, no external TeX tools and zero diagnostic delay. Latech finished sooner in 99 of 100 sessions and used 280–528 KiB more median peak memory. TexLab usually initialized and returned symbols sooner.

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| lost-sample · editor session | TexLab | 7.74 | 5.36 | 1.444× | 20/20 |
| thermal-ring · editor session | TexLab | 9.82 | 6.11 | 1.608× | 20/20 |
| charging-curve · editor session | TexLab | 6.70 | 4.76 | 1.408× | 19/20 |
| research-paper · editor session | TexLab | 11.71 | 6.77 | 1.729× | 20/20 |
| charging-slides · editor session | TexLab | 6.62 | 4.84 | 1.369× | 20/20 |

Resource pairs show **Latech / TexLab** medians.

| Task | CPU ms | Peak RSS MiB | Disk writes KiB |
| --- | ---: | ---: | ---: |
| lost-sample · editor session | 4.31 / 6.69 | 8.14 / 7.83 | 0.00 / 0.00 |
| thermal-ring · editor session | 5.20 / 8.64 | 8.50 / 7.99 | 0.00 / 0.00 |
| charging-curve · editor session | 3.96 / 5.99 | 8.08 / 7.75 | 0.00 / 0.00 |
| research-paper · editor session | 5.83 / 10.38 | 8.21 / 7.86 | 0.00 / 0.00 |
| charging-slides · editor session | 3.72 / 5.87 | 7.78 / 7.50 | 0.00 / 0.00 |

[Full ranges and method](docs/BENCHMARKS.md) · [Machine-readable catalog](benchmarks/verified.json)
<!-- benchmarks:end -->

**Build options.** The [build driver](docs/SOURCE-PDF.md#preamble-reuse-and-timings)
can resume a checked preamble within a multi-pass job. On Linux, set
`LATECH_BUILD_CACHE=1` to [reuse a finished PDF](docs/SOURCE-PDF.md#reuse-finished-builds)
across identical builds. Editing the body runs TeX again. Use
`LATECH_TIMINGS=1` to see where time goes.

**Render gallery.** Compare [16 PDFs from four engines](docs/showcase/README.md).
Latech and pdfLaTeX matched in page sizes, font lists, 124 links and
14 bookmarks. The [REVTeX diagram](docs/BLOOD-SCRIPTS.md#what-matched-in-the-pdfs)
now contributes 12 fewer stray characters to MuPDF's extracted text.
[Layout text still differs](docs/DOCUMENT-MATRIX.md#revtex-text-extraction).

**Editor.** PDF exports run once by default. To [resolve references and
citations](docs/LSP-SOURCE.md#export-the-research-paper), set
`maxPdfPasses` above one and list the auxiliary files in `managedOutputs`.
If the paper requests BibTeX and has no BBL, Latech builds the
bibliography in memory, including unsaved edits. Raise `maxPdfTokens` for
longer exports without changing the limit for diagnostics on each edit.
For the research paper, set `maxTokens` to `32000000` to check both pages
on each edit. The default stays at two million tokens.

Go to Definition follows computed command names, arguments and replacement
text observed during successful execution of the root. If the same token
selects different definitions, the editor declines to guess.

**Class and package coverage.** All [50 example documents](docs/CONFORMANCE.md#base-classes-and-required-packages)
compiled and matched pdfLaTeX visually across 72 pages at 72 and 144 dpi.
Six package examples still differ in extracted text. The [tagged PDF 2.0
article](docs/SOURCE-PDF.md#tag-a-pdf) now builds in the CLI, Node and
Chromium with the same heading, paragraph and list structure as pdfLaTeX.

**ACM papers.** Run `latech build examples/lost-sample` for a
[two-column conference paper](examples/lost-sample/main.tex) with equations,
a table and cross-references. The two unmodified ACM samples shipped with
TeX Live 2026 also build, including their bibliography and figures. All 17
pages matched pdfLaTeX at 120 dpi, along with extracted text, 176 links and
60 bookmarks. See the [checks and limits](docs/SOURCE-PDF.md#build-a-journal-article).

**Microtype.** Run `latech build examples/rain-gauge` for a
[two-page measurement note](examples/rain-gauge/main.tex). Native Rust,
Node and Chromium rendered the same PDF with a stock format and the
installed `microtype` package. Both pages matched pdfLaTeX at 72 and
144 dpi. Removing the package from the reference changed the line breaks
on both pages.

**Journal articles.** Try `latech build examples/thermal-ring` for a
[two-column REVTeX article](examples/thermal-ring/main.tex) or
`latech build examples/pulse-logger` for an
[Elsevier preprint](examples/pulse-logger/main.tex). Both build from a clean
folder, including their bibliographies. All four pages and 15 links matched
pdfLaTeX at 72 and 144 dpi. The [class checks](docs/SOURCE-PDF.md#build-a-journal-article)
also cover IEEEtran, Springer LNCS, AMS, KOMA-Script and memoir. Other
classes and options remain unverified.

**TikZ and PGF.** Run `latech build examples/source-latex/tikz.tex` to draw
a [velocity graph](examples/source-latex/tikz.tex). The graph matched
pdfLaTeX at four resolutions. Another 18 graphics examples matched at
144 dpi, including a PGFPlots graph, an electrical circuit, patterns and
transparency groups. [Supported operations and limits](docs/SOURCE-PDF.md#draw-with-tikz-and-pgf)
describe the scope of this milestone. Try `latech build examples/charging-curve`
for a [paper with a two-series PGFPlots graph](examples/charging-curve/main.tex)
that reads its data from a CSV file. For the same experiment in slides, run
`latech build examples/charging-slides`. The [Beamer deck](examples/charging-slides/main.tex)
uses overlays and a clickable return button. Both examples also compile
with the [full WASM library](packages/latech-math/README.md#stock-classes-and-packages)
when supplied with a stock format, packages and fonts. The
[WASM benchmark](docs/PERFORMANCE.md#wasm-source-locations-in-package-heavy-projects)
covers two smaller TikZ articles and includes format loading.

**Native builds.** [Six projects](docs/PERFORMANCE.md#native-builds-against-pdflatex)
with 23 pages matched pdfLaTeX on text, geometry, font embedding, links,
bookmarks and pixels at two resolutions. On one Windows desktop, Latech
finished the five two-pass projects sooner. Timings overlapped for the
research paper with BibTeX. Full-corpus speed targets remain open.

**TeX compatibility.** [Numeric limits](docs/NATIVE-FORMAT.md#numeric-code-limits)
can follow TeX82 or e-TeX independently of source decoding. With TeX82
limits, TRIP reports both range errors during initialization and reaches
final cleanup in both recovery modes. All 67 replay displays matched
apart from blank separators, as did 14 detailed shipouts and three compact
notices.
The [classic DVI writer](docs/SOURCE-PDF.md#classic-dvi-output) matches the
reference on 16 pages, all 160 page counters and 197 drawing operations.
Unmodified e-TRIP now runs through format creation and replay in both
modes. All 180 replay diagnostic blocks, the generated file and the three
empty pages matched TeX Live. [Full transcript comparisons remain open
for both protocols.](docs/CONFORMANCE.md)

**Research papers.** A two-page article using `amsmath`, `amssymb`, `siunitx`,
`graphicx`, `booktabs`, `hyperref` and BibTeX matched pdfLaTeX's extracted
text and rendered pixels at 72 and 144 dpi. Its five link targets and
rectangles and both bookmarks matched. An IEEEtran conference example
retained both columns, a full-width table, a footnote and references.
The IEEEtran, AMS and Latin Modern math examples now match at 72 and 144 dpi.
Across a separate set of 19 documents, all 25 pages matched at 144 dpi,
including a rotated and clipped figure. Two text extractors found differences
in three documents. Latech preserved five `∑` signs that copied as `X` or `P`
from the reference PDFs and returned one opening brace for a cases expression.

The [bundled paper](examples/research-paper/main.tex) also compiled in
Chrome and Node with a supplied [source format](docs/WEB.md#source-format-workbench-projects)
and project resources. Both produced identical PDFs with seven links and
three bookmarks.

**Browser coverage.** Workbench project checks covered Chrome, Firefox and
Windows Playwright WebKit. WebKit produced the expected downloads but left
the inline preview blank. Fast Math matched KaTeX’s normalized MathML for
[all 160 expression and mode pairs](docs/PERFORMANCE.md#fast-math-in-browsers)
in the same three browsers. The earlier timings covered 102 pairs.

**Build a paper.** With TeX Live installed, run `latech build paper.tex`.
Latech prepares LaTeX from the installed sources, resolves references and
runs the bibliography processor when needed. The default build writes
only the PDF. On Linux, standard PDF builds try the native CVM accelerator
first and retry with Blood if CVM declines the job. See
[engine selection and cache options](docs/SOURCE-PDF.md#choose-a-build-engine).

Latech can save TeX Live 2026's unmodified `pdflatex.ini` as a reusable format.
Use `make-format pdflatex.ini --pdftex-compat --texlive-root <directory>` with the
[TeX Live paths and token budget](docs/NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
to let LaTeX select the PDF driver for ordinary documents.
The [browser and Node library](docs/WEB.md#create-a-format-in-the-browser)
can also initialize the kernel directly from virtual source files and font metrics.
The Workbench can build, download and reopen a saved format. The same driver
renders Times, Palatino, Bookman and Charter articles using virtual font packets
and their physical Type 1 bindings. If a virtual font supplies a placeholder
rule and a missing-glyph warning, Latech draws the rule and reports the
first affected source location.

The compiler now handles structured articles: titles, headings, styled paragraphs,
lists, simple tables, forward references, mathematical boxes with matrices, accents, limits, and scalable delimiters, scoped macros,
expansion control, conditionals, integer/token/dimension/glue registers, multi-file input,
source-executed classes and packages, TFM font metrics, restricted TeX boxes,
vertical splitting, penalties and delayed-token hooks,
character tables, immediate text streams, generated-source execution, EOF hooks,
and optional macro arguments. It embeds a pinned serif
font in deterministic PDFs. **This remains an experimental compatibility subset.**
It executes an independently authored LaTeX2e bootstrap and native `article.cls`,
with custom class inheritance, package options, metadata, and lifecycle hooks.
The unchanged upstream `iftex.sty` and the exercised `amsgen.sty` helpers have
been manually verified. Unchanged upstream `latex.ltx` now initializes through
its real `\dump`, including all expl3, Unicode data, font definitions, English
hyphenation patterns and upstream first-aid. `run-format` reuses that state in
memory. `make-format` saves it to a native snapshot for independent
`source-pdf --format` jobs. The real kernel also executes a custom
class's options/hooks and exercised unchanged `iftex`, `keyval`, `amsgen` and
`xparse` package helpers. Source vertical pages, output routines and deferred
file nodes now execute. With explicit font and PostScript resource bindings,
unchanged standard article renders ordinary paragraphs, inline math, footnotes
and a numbered display through the real class/NFSS setup and output routine. The
bounded native backend executes actual tex.pro and l3backend header programs;
it also executes the exercised upstream pict2e picture programs with native
affine path strokes. The article preserves its managed auxiliary-file cycle. Source lists support
ordinary/pre vertical adjustments and per-class insertions with native page
selection, splitting and output-routine extraction. Shipped pages expose exact
scaled-point glyph, rule and special positions. The font reader validates
segmented Type1 programs, decrypts their charstrings and renders unhinted cubic
glyphs with the native rasterizer while preserving original embedding bytes.
Source diagnostics include `\show`, `\showthe`, `\showtokens` and live contexts;
the unchanged upstream expanded-token test matches its complete transcript.
Scoped `\outer` definitions and restricted scanner contexts execute too.
`source-pdf` now paints executed box shipouts with explicitly mapped Type1 fonts,
ligature-aware Unicode and per-page offsets. Source paragraphs now use integer
optimal line breaking with shapes, penalties and explicit discretionary breaks.
Pattern/exception hyphenation now reconstitutes actual font ligatures and kerns
into pre/post/replacement alternatives. Scoped language changes and explicit
language whatsits retain their captured hyphenation minima. Source inline math
now builds actual scoped TeX math lists with family fonts, scripts, operators,
limits, infix fractions, radicals, accents, scoped left/right/middle fences,
boxed fields, all four executed math-choice branches, axis-centered internal
vertical lists and TFM spacing. Delimiters and radical signs use real variant
chains and extensible recipes; accents use skew kerns and width variants.
Source displays now interrupt and resume real paragraphs, honor display spacing
and shapes, and place `\eqno`/`\leqno` numbers with nested output callbacks.
Complete standard-class and package compatibility remains open.
Unsupported commands fail explicitly. See [kernel coverage](docs/KERNEL.md) and
[the rendering profile](docs/ARTICLE.md). Native font outline APIs and their
current limits are documented in [TYPE1.md](docs/TYPE1.md).
See [source PDF usage and limits](docs/SOURCE-PDF.md) for the real shipout path.

Static OpenType CFF1 fonts also use the shared native Unicode/metric/outline/raster
API, including CID-keyed faces with per-font private subroutines. The glyph CLI
accepts explicit font data with `--font`; exact cubic paths need no external font
library. `compile --font` embeds mapped static CFF1 fonts with their actual CIDs
and Unicode text. The browser glyph/math adapter accepts reusable supplied-font
handles. Variable TrueType `fvar`/`gvar`/`HVAR`/`MVAR` default, named and arbitrary
axis instances are handled by `glyph`, `math`, `font-metrics` and `compile --font`;
see [variable TrueType fonts](docs/SOURCE-PDF.md#variable-truetype-fonts).
General shaping, hinting and remaining variation tables remain separate work.
See [CFF coverage and local usage](docs/CFF.md).

## Run locally

Install [Blood](https://github.com/anomalyco/blood) 0.0.23 and Clang/LLD 21.
From the repository root, build the release CLI and try the bundled article
compiler. These examples need no TeX installation.

```sh
mkdir -p target
blood build --release latech.cli.main -o target/latech
target/latech compile examples/project/main.tex -o target/project.pdf
target/latech check examples/document.tex
target/latech syntax examples/document.tex
target/latech math examples/math.tex -o target/math.svg --display
```

With TeX Live installed, build the [two-page research paper](examples/research-paper/main.tex).
Its sections, figure and bibliography live in separate files.

```sh
target/latech build examples/research-paper -o target/paper.pdf
```

<details>
<summary>More CLI examples</summary>

```sh
target/latech compile examples/kernel/main.tex -o target/kernel.pdf
target/latech compile examples/boxes/main.tex -o target/native-boxes.pdf
target/latech compile examples/execution/main.tex -o target/execution.pdf
target/latech compile examples/expansion/main.tex -o target/expansion.pdf
target/latech compile examples/splitting/main.tex -o target/splitting.pdf
target/latech compile examples/measurements/main.tex -o target/measurements.pdf
target/latech expand examples/macros.tex
target/latech expand examples/kernel/main.tex --latex
target/latech run-format examples/format/init.tex examples/format/main.tex
target/latech run-format examples/format/init.tex examples/format/pages.tex
target/latech trace examples/document.tex
target/latech math examples/math.tex -o target/math.png --display --size 96
target/latech glyph é -o target/eacute.png --size 96
target/latech type1-glyph conformance/fixtures/type1/cmr10.pfb g -o target/type1-g.png --size 128
target/latech tokens examples/hello.tex
```

To see recoverable diagnostics, run `target/latech check examples/broken.tex`.

</details>

Run `target/latech build --help` for engine and cache options. For the
remaining commands, put `target` on your `PATH` or use `target/latech` in
place of `latech`.

Without `-o`, the compiler replaces the input extension with `.pdf`. Execution
and rendering failures before publication leave existing outputs untouched.
Native jobs write complete sibling temporary files before replacing outputs.
Input dependencies cannot be outputs. `check` performs recoverable raw source
linting. Successful linting does not establish that the document compiles.
`syntax` prints the lossless editor tree and resolved symbols. `expand` inspects
executed tokens, while `trace` prints macro and layout origins.
`compile`, `source-pdf`, `source-dvi`, `trace`, `expand`, `initex`, `make-format` and `run-format` accept repeated `-I <directory>` arguments for
local input/class/package lookup. `expand --latex` initializes the source bootstrap.
Compiler messages retain file-local locations and expansion notes, including
warnings before a later fatal error.

For a document that uses BibTeX, [build the format](docs/NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
once. Run this from the directory containing [article.tex and refs.bib](examples/source-bibliography)
with the saved format and your TeX Live paths.

```sh
latech source-pdf article.tex --format /path/to/pdflatex.ltf --max-tokens 32000000 \
  --texmf-tree /path/to/texmf-var --texmf-tree /path/to/texmf-dist \
  --managed-output article.aux --bibtex -o article.pdf
```

For cross-references alone, replace `--bibtex` with `--rerun`. Grant each
additional file the document reads and rewrites, such as `--managed-output article.toc`.
The [native build](docs/SOURCE-PDF.md#resolve-references-and-bibliographies)
keeps intermediate files in memory and publishes the stable result. Without
these options or `--max-passes`, `source-pdf` still runs once.

The [browser Workbench](docs/WEB.md) offers the same workflow under **Passes**.
Choose **Automatic** for references or **Auto + BibTeX** for bibliographies.
Include the database and style in the virtual project. The [TypeScript API](packages/latech-math/README.md)
accepts `rerun: true`, `bibtex: true` and an optional `maxPasses`.

To run just the bibliography step on an existing AUX file, use the standalone command.

```sh
latech bibtex article.aux --texmf-tree /path/to/texmf-dist
```

The command reads the AUX, BIB, and BST files. It writes `article.bbl` and
`article.blg` beside the AUX by default. Use `-o` to move the BBL. The BLG keeps
the AUX file's stem and directory. Local inputs can sit in the job directory
or a directory passed with `-I`. An explicit TeX Live tree supplies an indexed
search for BIB and BST files.

A successful bibliography job publishes both files and exits with status 0,
including jobs with warnings. A bibliography error keeps the previous BBL,
writes the job log, and exits with status 2. Host, resource limit, and output
publication failures exit with status 1. The BLG records inputs, diagnostics,
and interpreter statistics. Run the same `source-pdf` job twice more after
successful bibliography generation to resolve the citations.

`initex <source> -I <directory>` executes source without the bundled LaTeX
bootstrap, using unformatted TeX catcodes and zeroed format parameters. It
rejects document output and unfinished format serialization. This allows
upstream kernel construction to be checked without substituting native helper
definitions. `run-format <init.tex> <job.tex>` explicitly enables in-memory
capture at `\dump`, then prints executed tokens and semantic shipout summaries
from a restored job. It does not serialize source pages to PDF. Ordinary `initex`
fails explicitly if shipped pages would otherwise be discarded. The portable
`examples/format` pair needs no external fonts or
TeX installation. Blood callers can reuse a `TexFormat` for independent jobs.
The `pages.tex` example executes a real output routine, reports two semantic
pages and expands a deferred write at shipout; it produces no source-profile PDF.
Large jobs can request an explicit finite budget with
`initex <source> --max-tokens 512000000`; `expand` and each `run-format` phase
accept the same option.
Other input, storage and nesting guards still apply. See
[initialization and streams](docs/KERNEL.md).

Use `make-format <init.tex> -o <saved.ltf>` to initialize once, then pass
`--format <saved.ltf>` to `source-pdf` with that job's resource paths.
Use `upgrade-format saved.ltf -o upgraded.ltf` for eligible profile 2 snapshots.
Recapture the format when initialization inputs change or a job needs a
primitive that was unavailable at capture.
See [source PDF usage](docs/SOURCE-PDF.md#save-initialization-for-later-processes) and
[native format details](docs/NATIVE-FORMAT.md).

Immediate text writes are staged inside the job and returned with source origins.
Closed staged files can be executed with `\input`; each open retains an immutable
source snapshot, including after rewriting the same output filename.
Native jobs validate all output destinations before writing them.
Background LSP diagnostics and `trace` remain read-only. Native jobs stage all
files before publication and attempt to restore earlier outputs if a later write fails.
See [publication and recovery](docs/SOURCE-PDF.md#geometry-publication-and-limits).

## Workspace

| Crate | Responsibility |
| --- | --- |
| `latech-core` | Catcode-aware execution, recoverable CST/linting, source/symbol analysis, article/math layout, TrueType/CFF1 metrics/outlines, bounded TrueType variation instancing, native RGBA rasterization and PNG encoding |
| `latech-pdf` | Native PDF 1.7, embedded TrueType/CFF1 and source Type1 fonts, Unicode maps, positioned text and rules |
| `latech-host` | Cached filesystem input, open-buffer overlays, recoverable output publication |
| `latech-cli` | PDF/SVG/MathML/PNG compilation, glyph rasterization, diagnostics, token/tree/source inspection, scanner measurement |
| `latech-lsp` | Incremental UTF-16 edits, compiler diagnostics, completion/navigation/rename, symbols, semantic tokens, fixes, folding, selection, explicit PDF command |
| `latech-wasm` | Safe owned-buffer ABI for math rendering, virtual-project PDF compilation, and editor analysis |
| `packages/latech-math` | TypeScript API, typed errors and source maps, browser/Node loaders, local demo |

The [Blood workspace](workspace.blood) separates the core interpreter from
host file access. Linux builds also link the workspace's
[native accelerator](crates/latech-accel/package.blood) through Blood's FFI.
The browser modules use the portable engine.

## Editor connection

Run `C:/path/to/latech/target/debug/latech-lsp.exe` on Windows, or
`target/debug/latech-lsp` on Unix, as a stdio server with no arguments. Example
Neovim configuration:

```lua
vim.lsp.config('latech', {
  cmd = { 'C:/path/to/latech/target/debug/latech-lsp.exe' },
  filetypes = { 'tex', 'plaintex' },
})
vim.lsp.enable('latech')
```

The server applies incremental UTF-16 edits, caches source analysis, and publishes
immediate structural diagnostics plus compiler errors from a debounced worker.
Navigation and rename follow literal project dependencies with conservative scope
resolution. Workspace search indexes open buffers and closed TeX and bibliography
files in local workspace folders. See the [index limits](docs/EDITOR.md#workspace-symbols).
`latech.compile` renders a snapshot of the open buffers to an explicit absolute
output path. It can use the configured root's saved kernel and paint resources.
The [editor documentation](docs/EDITOR.md) includes the command's JSON arguments
and links to the source profile settings.
Logging goes to stderr; stdout contains only LSP frames.

## WebAssembly and TypeScript

The browser and Node library uses Blood to render SVG glyph paths or RGBA
images with accessible MathML. It also compiles virtual multi-file articles
to PDF and exposes the shared parser, linter, symbols and source maps.
Build and serve the math demo from the repository root.

```sh
blood run latech.scripts.web.main -- build workbench
blood run latech.scripts.web.main -- serve
```

Open [the math demo](http://127.0.0.1:4173/latech-math/demo/) and stop the server with Ctrl+C afterward.
See [the TypeScript API](packages/latech-math/README.md) and [math coverage](docs/MATH.md).
This is an experimental renderer with a KaTeX-like API, not full KaTeX compatibility.

## Browser tools

```sh
blood run latech.scripts.web.main -- build all
blood run latech.scripts.web.main -- serve
```

- **Workbench** edits a multi-file LaTeX project, navigates compiler
  diagnostics, and previews or downloads the Blood/WASM-compiled PDF. Its
  source-format profile accepts a saved kernel and supplied virtual resources.
  [Local Workbench](http://127.0.0.1:4173/workbench/).
- **Fast Math** renders a smaller TeX math subset synchronously into native
  MathML. Use the playground or import `@latech/fast-math`.
  [Local Fast Math](http://127.0.0.1:4173/fast/).

See [browser setup and benchmark results](docs/WEB.md) and
[project-local pstack skills](docs/pstack.md).

## Remaining work and performance

Full TeX/LaTeX compatibility still requires broader upstream class and
document execution, complete font selection/NFSS painting, exact paragraph
execution scheduling and math modes, source-page backend integration, real typography and math metrics,
graphics, bibliographies, and
auxiliary-file stabilization. The native article profile's bold and
italic are synthetic styles of its embedded regular font; source PDF bindings
can select actual distinct Type1 programs. The article PDF writer subsets
supported TrueType fonts. The [source PDF writer](docs/SOURCE-PDF.md#compress-pdf-output)
supports object streams and native DEFLATE compression. The article writer
still emits uncompressed streams. General Unicode shaping and incremental
execution and layout remain future work. The native outline renderer is
unhinted; TrueType instruction execution remains future work too.

The scanner-only `bench-lex` command measures lexing. A broader compiler
comparison still needs representative projects at matched compatibility and
output quality. See [the plan](docs/PLAN.md) and [manual verification](docs/VERIFICATION.md).

## Development

Always use pstack when working in this repository. Read [AGENTS.md](AGENTS.md)
and follow the [pstack guide](docs/pstack.md) before starting.

```powershell
blood check
blood lint
blood test --engine native
blood build --dev latech.cli.main -o target/debug/latech
```

Run the local conformance contracts and their runner checks:

```powershell
blood run latech.scripts.conformance.main -- --suite smoke --strict
blood test scripts/src/conformance/verify_conformance_tests.blood --engine native
```

The user requested a durable written suite on 15 October 2026, superseding the
earlier manual-only policy. Continue checking actual framed LSP sessions, PDF text
and rendered pages. See [the conformance guide](docs/CONFORMANCE.md) for pinned
TeX/e-TeX/pdfTeX/LaTeX inputs, optional reference engines and longer local runs.
The [verification tool map](docs/BLOOD-SCRIPTS.md) lists the available Blood
commands and the remaining compatibility checks. No automatic GitHub Actions
conformance job or schedule is installed.

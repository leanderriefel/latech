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

[Render gallery](docs/showcase/README.md) · [Four-engine benchmarks](docs/showcase/README.md#build-times) · [Run locally](docs/showcase/README.md#refresh-locally)

**71 of 101 milestones verified (70% overall).** Each item separated by `·`
is one milestone. The percentages count verified milestones on `main` and
round to the nearest whole percent. A milestone moves to Verified after it
works on representative inputs using the published code. A completed row
covers its listed milestones. Full LaTeX compatibility and overall performance
remain open.

| Project | Progress | Verified | Open |
| --- | ---: | --- | --- |
| [TeX core engine](docs/KERNEL.md) | 56% (5/9) | Dynamic catcodes · Scoped expansion, register and expression arithmetic, execution traces and error recovery · Paragraph and page building with [font expansion and protrusion](docs/SOURCE-PDF.md#use-microtype), last-line fitting, penalty lists, discard lists and [directional text and displays](docs/KERNEL.md#directional-paragraphs-and-displays) · TeX math lists, scoped missing-glyph diagnostics, text accents and TFM metrics · Versioned saved formats | [Full TRIP and e-TRIP passes](docs/CONFORMANCE.md) · Remaining TeX and e-TeX execution · Remaining pdfTeX primitives · XeTeX and LuaTeX extensions |
| [LaTeX kernel, classes, and packages](docs/KERNEL.md) | 70% (7/10) | Upstream `latex.ltx` through `\dump` · Stock `article` and selected package runs · Hyperref links and bookmarks · Native BibTeX · [Minimal BibLaTeX with native Biber backend](docs/SOURCE-PDF.md#resolve-references-and-bibliographies) · [Unmodified `pdflatex.ini` bootstrap](docs/NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format) · [TikZ and PGF compatibility on representative diagrams](docs/SOURCE-PDF.md#draw-with-tikz-and-pgf) · [Publisher and third-party class coverage](docs/SOURCE-PDF.md#build-a-journal-article) | Standard-class and required-package parity · Full BibLaTeX and Biber coverage · Complete expl3/l3build compatibility |
| [Native compiler CLI](docs/SOURCE-PDF.md) | 86% (6/7) | Article PDFs and saved-format [PDF and DVI jobs](docs/SOURCE-PDF.md#classic-dvi-output) · Expansion and shipout tracing · Generated-file reporting · Output preservation on failure · [One-command LaTeX builds with automatic BibTeX](docs/SOURCE-PDF.md#build-a-paper) · Indexed resource discovery in TeX Live | Packaged cross-platform releases |
| [PDF, graphics, and fonts](docs/SOURCE-PDF.md) | 50% (5/10) | Embedded TrueType, [variable TrueType default/axis/named instances](docs/SOURCE-PDF.md#variable-truetype-fonts) with `fvar`/`gvar`/`HVAR`/`MVAR`, static CFF1, Type 1 and [PK bitmap fonts](docs/SOURCE-PDF.md#pk-bitmap-fonts) with [TeX virtual fonts and placeholder rules](docs/SOURCE-PDF.md#tex-virtual-fonts) · PNG, JPEG, imported PDF pages and clipped figure forms · [Unicode extraction and custom font maps](docs/SOURCE-PDF.md#map-pdf-glyphs-to-text) for text, ligatures, Computer Modern, Latin Modern and AMS symbols · Native unhinted rasterization and PNG/PDF compression · Native magnification, grouped text, device color stacks, bounded source-page color/background specials, PDF links and bookmarks | Remaining pdfTeX PDF controls · Tagged PDF parity · Complex-script shaping and bidirectional text · Remaining variation tables, variable CFF2 and hinting · PDF/A and PDF/UA profiles |
| [Source parser and linter](docs/EDITOR.md) | 86% (6/7) | Lossless tree with error recovery · File-local source ranges · Symbol indexing · CLI and browser diagnostics · Configurable lint rules · Package placement, option clashes and documented conflicts | Full source syntax coverage |
| [Language server](docs/EDITOR.md) | 89% (8/9) | Incremental UTF-16 edits · Cancelable diagnostics and PDF commands with shared source indexes · Definitions, references and rename for literal declarations, plus [local navigation for aliases and static names](docs/EDITOR.md#local-aliases-and-constructed-names) · Cross-file label lists, ranges, completion and hover with local definition priority, syntax and package placement fixes, and semantic token deltas · Citation navigation and bibliography previews · Cancelable workspace symbol searches across open and closed files · [Go to Definition through dynamic macro expansion in the root](docs/EDITOR.md#local-aliases-and-constructed-names) · [Preemptive cancellation and incremental execution](docs/EDITOR.md#cancelling-document-requests) | Exact navigation for ambiguous or context-dependent dynamic macro expansions |
| [Full browser and Node library](packages/latech-math/README.md) | 67% (6/9) | PDF and [DVI builds](packages/latech-math/README.md#source-format-dvi) from virtual projects and [local folders](docs/WEB.md#open-an-existing-paper) · Reusable stock formats in Chrome · Shared MathML, SVG, and raster output with [labeled arrows and accents](packages/latech-math/README.md#labeled-arrows-and-accents) · Typed errors and source maps · In-browser kernel initialization · [Cross-browser qualification](packages/latech-math/README.md#cross-browser-qualification) | Native driver and resource parity · Full KaTeX math feature coverage · Public package release |
| [Browser Workbench](docs/WEB.md) | 100% (6/6) | Multi-file editor and PDF preview · Worker compilation and diagnostics · Retained formats and auxiliary files · Format creation and persistent bundles · Automatic reference and bibliography reruns · Cross-browser project checks | — |
| [Fast Math](packages/latech-fast-math/README.md) | 100% (7/7) | Synchronous MathML API with zero runtime dependencies · Common math, infix, generalized and continued fractions, matrices, fixed-column arrays and alignment · Browser playground · Local expression benchmark · Scoped macros, AMS operator declarations, 22 labeled arrow commands and 22 additional accents and brackets · Array rules, spanning cells, and matrix controls · [Matched-feature browser comparisons](docs/PERFORMANCE.md#fast-math-in-browsers) | — |
| [Conformance suite](docs/CONFORMANCE.md) | 71% (5/7) | Pinned TeX Live, LaTeX2e, LaTeX3, and l3build inputs · Reviewed upstream transcript and DVI adapters · Local native, LSP, and WASM checks · [Complete TRIP and e-TRIP protocol automation](docs/CONFORMANCE.md#trip-and-e-trip-protocol-automation) · [Full-document and package matrix](docs/DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes) | Remaining upstream execution adapters · Cross-platform regression runs (Linux runner verified; native Windows/macOS execution pending) |
| [Performance](docs/PERFORMANCE.md) | 75% (6/8) | Cold and warm native baselines · Framed editor and browser timing · Paired measurements for shipped changes · [Equal-output native engine comparisons](docs/PERFORMANCE.md#native-builds-against-pdflatex) · [Allocation and peak memory budgets](docs/PERFORMANCE.md#native-cli-memory-and-allocation-budgets) · [Generated benchmark catalog with refresh check](docs/BENCHMARKS.md) | Safe incremental TeX execution · Cross-engine performance targets on the shared corpus |
| [Production readiness](docs/RELEASES.md) | 20% (1/5) | [Deterministic Linux x86-64 release archive verified](docs/RELEASES.md#platform-verification-status) | Code license and public npm package release · Native Windows and macOS release archives executed and verified · Cross-platform malformed-input, fuzz and resource-limit campaign · Versioned compatibility matrix and per-release install/upgrade guide |
| [Blood migration](docs/BLOOD-MIGRATION.md) | 43% (3/7) | [Root Blood workspace and complete Rust removal](docs/BLOOD-MIGRATION.md#root-layout) · JSON/LSP wire and protocol port · Core source model, parser, linter and editor analysis | TeX/layout/fonts/PDF/math port · CLI/host/LSP/WASM/browser port · Blood tooling and docs port · Full Rust parity and legacy removal |

## Verified benchmarks

The [Blood CLI measurements](docs/BLOOD-BENCHMARKS-ec91cc55.md) cover one pass
on two one-page documents with prebuilt formats. pdfLaTeX was faster in all
24 measured pairs. Both inputs produced identical `pdftotext -layout` output,
identical AUX files and zero differing grayscale pixels at 72 and 144 dpi.
The remaining rows record earlier implementations.

<!-- benchmarks:start -->
**Updated 2026-12-26** at revision `ec91cc5`. **49** featured rows from the [full 186-row catalog](docs/BENCHMARKS.md).

The Baseline (reference) and Result (measured) columns name the programs and revisions compared. Speedup is baseline time divided by result time: above 1.00x means the result is faster; values below 1.00x are kept to record slower results. Records: [benchmarks/verified.json](benchmarks/verified.json).

| Area | Benchmark | Baseline (reference) | Result (measured) | Speedup (result vs baseline) | Wins | Evidence |
| --- | --- | --- | ---: | ---: | ---: | --- |
| Blood CLI vs pdfLaTeX | `examples/hello.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 69.57 ms | Latech (Blood) @ec91cc55 — 236.40 ms | 0.297x | 0/12 | [Paired runs](docs/BLOOD-BENCHMARKS-ec91cc55.md) |
| Blood CLI vs pdfLaTeX | `conformance/fixtures/kernel/article.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 79.12 ms | Latech (Blood) @ec91cc55 — 287.51 ms | 0.275x | 0/12 | [Paired runs](docs/BLOOD-BENCHMARKS-ec91cc55.md) |
| Native build vs pdfLaTeX | main | pdfLaTeX 1.40.28 (TeX Live 2025) — 152.9 ms | Latech @2d59d6ae — 156.8 ms | 0.99x | 3/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | longtable | pdfLaTeX 1.40.28 (TeX Live 2025) — 161.8 ms | Latech @2d59d6ae — 175.3 ms | 0.92x | 0/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | research-paper | pdfLaTeX 1.40.28 (TeX Live 2025) — 1120.6 ms | Latech @2d59d6ae — 1059.4 ms | 1.06x | 5/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | charging-slides | pdfLaTeX 1.40.28 (TeX Live 2025) — 1489.5 ms | Latech @2d59d6ae — 2112.9 ms | 0.70x | 0/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | lost-sample | pdfLaTeX 1.40.28 (TeX Live 2025) — 1196.0 ms | Latech @2d59d6ae — 1770.7 ms | 0.67x | 0/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | 196-page book | pdfLaTeX 1.40.28 (TeX Live 2025) — 3039.6 ms | Latech @2d59d6ae — 2681.0 ms | 1.13x | 6/6 | [Linux build report](docs/PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| PGO build | research-paper | Rust ordinary build @33dfcfb — 1142.5 ms | Rust PGO build @33dfcfb — 975.7 ms | 1.13x | 8/8 | [PGO report](docs/PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | charging-slides | Rust ordinary build @33dfcfb — 2458.1 ms | Rust PGO build @33dfcfb — 2086.7 ms | 1.17x | 8/8 | [PGO report](docs/PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| Opt-in build cache | charging-slides unchanged | Rust cache baseline @03a0325 — 1089.4 ms | Rust cache candidate @33dfcfb — 6.3 ms | 173.5x | 8/8 | [Cache report](docs/PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper unchanged | Rust cache baseline @03a0325 — 507.6 ms | Rust cache candidate @33dfcfb — 6.7 ms | 77.2x | 8/8 | [Cache report](docs/PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | thermal-ring edited | Rust cache baseline @03a0325 — 1292.4 ms | Rust cache candidate @33dfcfb — 662.0 ms | 1.96x | 8/8 | [Cache report](docs/PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper edited | Rust cache baseline @03a0325 — 807.6 ms | Rust cache candidate @33dfcfb — 528.2 ms | 1.54x | 8/8 | [Cache report](docs/PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Parser / CLI / LSP | Syntax probe: defs1800 full reparse | Rust base @2d59d6ae — 113.95 ms | Rust parser @877f57ea — 0.349 ms | 326.68x | 5/5 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 full reparse | Rust base @2d59d6ae — 19.68 ms | Rust parser @877f57ea — 4.913 ms | 4.01x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: scopes36000 | Rust base @2d59d6ae — 773.77 ms | Rust parser @877f57ea — 54.31 ms | 14.25x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: defs1800 | Rust base @2d59d6ae — 117.49 ms | Rust parser @877f57ea — 3.917 ms | 29.99x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI syntax: large paper | Rust base @2d59d6ae — 183.74 ms | Rust parser @877f57ea — 56.30 ms | 3.26x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI tokens: large paper | Rust base @2d59d6ae — 67.93 ms | Rust parser @877f57ea — 19.40 ms | 3.50x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: bibliography edit | Rust base @2d59d6ae — 5.044 ms | Rust parser @877f57ea — 0.231 ms | 21.86x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: cross-file label edit | Rust base @2d59d6ae — 1.459 ms | Rust parser @877f57ea — 0.268 ms | 5.45x | 7/7 | [Raw measurements](benchmarks/parser-877f57ea.tsv) |
| Fast Math (Node) | compact | Fast Math @03a0325 — 1.778 µs | Fast Math @e40dc1d — 0.335 µs | 5.31x | 7/7 | [Fast Math report](docs/PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | dense | Fast Math @03a0325 — 51.39 µs | Fast Math @e40dc1d — 4.926 µs | 10.43x | 7/7 | [Fast Math report](docs/PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | preamble | Fast Math @03a0325 — 125.9 µs | Fast Math @e40dc1d — 8.466 µs | 14.87x | 7/7 | [Fast Math report](docs/PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| WASM analysis and source jobs | Chromium analysis: amsldoc | WASM @03a0325 — 10.89 ms | WASM @cc40f7a — 1.20 ms | 9.16x | 9/9 | [WASM report](docs/PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc nodes unread | WASM @03a0325 — 10.68 ms | WASM @cc40f7a — 0.74 ms | 14.64x | 9/9 | [WASM report](docs/PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: long document end reruns | WASM @03a0325 — 661.9 ms | WASM @cc40f7a — 36.6 ms | 18.09x | 15/15 | [WASM report](docs/PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| PDF, fonts and native PGF | 24-bit PNG photographs | Rust PDF @03a0325 — 446 ms | Rust PDF change @4187a7fe — 272 ms | 1.64x | — | [PDF/font/PGF report](docs/PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | 196-page book | Rust PDF change @4187a7fe — 5807.9 ms | Rust native PGF @4dda32d — 2608.7 ms | 2.23x | 9/9 | [PDF/font/PGF report](docs/PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | TikZ pictures | Rust PDF change @4187a7fe — 904.4 ms | Rust native PGF @4dda32d — 718.0 ms | 1.26x | 9/9 | [PDF/font/PGF report](docs/PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| Layout and shaping | prose | Rust base @2d59d6ae — 1991.95 ms | Rust layout @4f873bc2 — 1634.89 ms | 1.218x | 7/7 | [Layout measurements](benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern10000 | Rust base @2d59d6ae — 335.89 ms | Rust layout @4f873bc2 — 21.68 ms | 15.489x | 7/7 | [Layout measurements](benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig10000 | Rust base @2d59d6ae — 330.76 ms | Rust layout @4f873bc2 — 15.82 ms | 20.909x | 7/7 | [Layout measurements](benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-prose | Rust base @2d59d6ae — 1060.00 ms | Rust layout @4f873bc2 — 270.16 ms | 3.924x | 7/7 | [Layout measurements](benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | twocol | Rust base @2d59d6ae — 1508.61 ms | Rust layout @4f873bc2 — 1290.52 ms | 1.169x | 5/5 | [Layout measurements](benchmarks/layout-4f873bc2.tsv) |
| Math rendering — native library | 154 expressions, SVG and MathML | Rust base @2d59d6ae — 7094.0 µs | Rust math @e329e2b8 — 1470.6 µs | 4.82x | 7/7 | [Math report](docs/PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 12×12 matrix | Rust base @2d59d6ae — 1230.0 µs | Rust math @e329e2b8 — 269.3 µs | 4.57x | 7/7 | [Math report](docs/PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | CJK, retained uploaded bytes | Rust base @2d59d6ae — 1684.4 µs | Rust math @e329e2b8 — 16.2 µs | 104.14x | 7/7 | [Math report](docs/PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | 64-paragraph article, PDF | Rust base @2d59d6ae — 10.543 ms | Rust math @e329e2b8 — 8.530 ms | 1.24x | 18/21 | [Math report](docs/PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — WASM | WASM changing strings | Rust base @2d59d6ae — 152.765 µs | Rust math @e329e2b8 — 34.786 µs | 4.39x | 9/9 | [WASM math report](docs/PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM exact string repeats | Rust base @2d59d6ae — 127.714 µs | Rust math @e329e2b8 — 0.548 µs | 233.06x | 9/9 | [WASM math report](docs/PERFORMANCE.md#webassembly-rendering) |
| Frontends — native startup | Native preamble restore with changing clock | Rust base @2d59d6ae — 67.00 ms | Rust frontends @6dba534d — 33.78 ms | 1.97x | 7/7 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, new second | Rust base @2d59d6ae — 116.82 ms | Rust frontends @6dba534d — 22.60 ms | 4.94x | 9/9 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end, new second | Rust base @2d59d6ae — 362.42 ms | Rust frontends @6dba534d — 34.80 ms | 10.20x | 9/9 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end edit with reruns | Rust base @2d59d6ae — 641.93 ms | Rust frontends @6dba534d — 46.19 ms | 13.90x | 9/9 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium 34 pages, end, new second | Rust base @2d59d6ae — 375.90 ms | Rust frontends @6dba534d — 35.70 ms | 10.37x | 7/7 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench diagnostics during PDF build | Original Workbench @2d59d6ae — 284.90 ms | Workbench @bb87f6b3 — 20.20 ms | 14.10x | 5/5 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench 1,025-file tab switch | Original Workbench @2d59d6ae — 27.40 ms | Workbench @bb87f6b3 — 5.80 ms | 4.83x | 5/5 | [Frontend report](docs/PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |

Refresh with `blood run latech.scripts.benchmarks.main -- --update`. Verify with `blood run latech.scripts.benchmarks.main -- --check`.
<!-- benchmarks:end -->

**Build and editor latency.** [Paired release runs](docs/PERFORMANCE.md#build-and-editor-latency-on-2026-12-12)
reduced median build time for Rain Gauge from 2.56 to 1.59 seconds and
the PGFPlots paper from 6.01 to 4.12 seconds. On a 91 kB file, folding
fell from 46.1 to 1.46 ms and 160 selections from 29.4 to 1.75 ms.
A [follow-up Beamer run](docs/PERFORMANCE.md#beamer-preamble-reuse-on-2026-12-12)
cut the median from 7.00 to 5.69 seconds. Each comparison uses two
Latech releases. The [build driver](docs/SOURCE-PDF.md#preamble-reuse-and-timings)
can resume a checked preamble within a multi-pass job. Linux builds can
also [reuse eligible preambles across processes](docs/SOURCE-PDF.md#reuse-preambles-across-native-builds)
with `LATECH_BUILD_CACHE=1`. Eligible stock LaTeX builds can reuse the
cache across UTC minutes when the observed clock values still match and
Latech can refresh the kernel's startup constants. An unchanged project
can [republish its finished PDF](docs/SOURCE-PDF.md#reuse-finished-builds)
without running TeX. Use
`LATECH_TIMINGS=1` to see where time goes.

**Render gallery.** Compare [16 PDFs from four engines](docs/showcase/README.md).
On 2026-12-26, [Latech `e260d363`](https://github.com/leanderriefel/latech/commit/e260d36358b19cbe5035303fdfff345d8eb233f2)
matched pdfLaTeX pixel for pixel on all nine pages at 144 dpi. All 124
links and 14 bookmarks matched. [REVTeX text extraction](docs/DOCUMENT-MATRIX.md#revtex-text-extraction)
differed. pdfLaTeX finished fastest on all four projects on the Linux host.
[See the measured ranges and first-use cost](docs/showcase/README.md#build-times).

**Editor.** Go to Definition now follows computed command names, arguments
and replacement text observed during successful execution of the root.
If the same token selects different definitions, the editor declines to
guess. In a [119 kB cross-file editing session](docs/PERFORMANCE.md#cross-file-label-diagnostics)
the median diagnostic latency fell from 82.9 to 12.8 ms.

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

**Build a paper.** With TeX Live 2026 on your path, run `latech build paper.tex`.
Latech prepares LaTeX from the installed sources once, then reuses a local
snapshot. It resolves references and runs classic BibTeX or BibLaTeX's Biber
backend in memory. The default build writes only the PDF. [Build options and cache behavior](docs/SOURCE-PDF.md#build-a-paper)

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

Rust 1.92.0 is pinned. Every Rust workspace dependency is a local Latech crate.
The compiler, font reader, PDF writer, JSON codec and LSP transport use the
Rust standard library. The TypeScript package build uses `tsc`.
The native `compile` profile needs no TeX distribution, external fonts, network
or helper server. `source-pdf` consumes explicitly supplied font data and uses
the same native execution and rendering code without external engines.

With TeX Live installed, build the [two-page research paper](examples/research-paper/main.tex).
Its sections, figure and bibliography live in separate files.

```powershell
cargo run -p latech-cli --release -- build examples/research-paper -o target/paper.pdf
```

The following examples use the bundled article compiler.

```powershell
cargo build --workspace --locked
cargo run -p latech-cli --release -- compile examples/project/main.tex -o target/project.pdf
cargo run -p latech-cli --release -- compile examples/kernel/main.tex -o target/kernel.pdf
cargo run -p latech-cli --release -- compile examples/boxes/main.tex -o target/native-boxes.pdf
cargo run -p latech-cli --release -- compile examples/execution/main.tex -o target/execution.pdf
cargo run -p latech-cli --release -- compile examples/expansion/main.tex -o target/expansion.pdf
cargo run -p latech-cli --release -- compile examples/splitting/main.tex -o target/splitting.pdf
cargo run -p latech-cli --release -- compile examples/measurements/main.tex -o target/measurements.pdf
cargo run -p latech-cli -- check examples/document.tex
cargo run -p latech-cli -- syntax examples/document.tex
cargo run -p latech-cli -- expand examples/macros.tex
cargo run -p latech-cli -- expand examples/kernel/main.tex --latex
cargo run -p latech-cli -- run-format examples/format/init.tex examples/format/main.tex
cargo run -p latech-cli -- run-format examples/format/init.tex examples/format/pages.tex
cargo run -p latech-cli -- trace examples/document.tex
cargo run -p latech-cli -- math examples/math.tex -o target/math.svg --display
cargo run -p latech-cli -- math examples/math.tex -o target/math.png --display --size 96
cargo run -p latech-cli -- glyph é -o target/eacute.png --size 96
cargo run -p latech-cli -- type1-glyph conformance/fixtures/type1/cmr10.pfb g -o target/type1-g.png --size 128
cargo run -p latech-cli -- tokens examples/hello.tex
cargo run -p latech-cli -- check examples/broken.tex
```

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
TeX installation. Rust callers can reuse a `TexFormat` for independent jobs.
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

Core has no filesystem or process access. Unsafe blocks are absent. Native crates forbid unsafe Rust; WASM export-name
attributes use narrow lint allowances required by Rust 2024. The public compiler API accepts a parsed font, so persistent callers can
reuse its immutable metrics. No new third-party dependencies were introduced.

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

## Rust WASM and TypeScript

The browser/Node library renders native SVG glyph paths or Rust software-rasterized
RGBA images with accessible semantic MathML. The local demo switches between both.
It also compiles virtual multi-file articles to PDF and exposes
the shared recoverable parser, linter, symbols, and source maps. The Rust WASM
module uses the native `latech-json` codec, with a fully local Rust dependency
tree. The TypeScript wrapper uses the host's WebAssembly and JSON APIs.

```powershell
./scripts/build-wasm.ps1 -InstallTarget
node packages/latech-math/demo/serve.mjs
```

Open `http://127.0.0.1:4173/`; stop the reported preview PID with Ctrl+C afterward.
See [the TypeScript API](packages/latech-math/README.md) and [math coverage](docs/MATH.md).
This is an experimental renderer with a KaTeX-like API, not full KaTeX compatibility.

## Browser tools

```powershell
node scripts/web.mjs build
node scripts/web.mjs serve
```

- **Workbench** edits a multi-file LaTeX project, navigates compiler
  diagnostics, and previews or downloads the Rust/WASM-compiled PDF. Its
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

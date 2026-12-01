# Native Rust LaTeX engine: implementation and performance plan

## Product direction

Build a native engine, not a subprocess wrapper or a Rust front end around an
existing C/C++ typesetter. Target existing LaTeX source with a documented,
progressively expanding compatibility envelope. Start with a deliberately small
bootstrap subset; do not market that subset as a drop-in TeX Live replacement.

Full LaTeX compatibility includes the TeX execution model, class/package files,
font metrics, hyphenation, mathematics, output routines, auxiliary files, and
multiple-pass reference resolution. It is a substantial engineering program.
Every unsupported feature must produce an explicit error when compilation exists;
silently discarding commands would make both PDF correctness and speed comparisons
meaningless.

There is no basis yet for claiming "faster than anything out there". Establish
baselines, find bottlenecks, and earn speed claims on named workloads. Rust is a
good implementation language, but architecture and avoided work matter more than
the language alone.

## Two front ends, one source model

```text
immutable UTF-8 source snapshots + file IDs + byte spans
    |
    +--> recoverable raw-source syntax --> diagnostics / symbols / LSP
    |
    +--> lazy catcode-aware TeX input --> expansion + execution
              --> semantic lists --> shaping + paragraph breaking
              --> page building --> positioned display lists --> PDF
```

The editor must work on incomplete source without executing arbitrary macros. Its
syntax tree preserves trivia and errors. The engine cannot simply consume that
static tree: TeX can change a character's category before the next input is read.
Use on-demand tokenization with the current category table and preserve origins
through expansion. The editor now uses a recoverable lossless CST and scoped symbol index. It remains independent from dynamic execution and does not expand arbitrary source macros.

Begin with the current crate boundaries. Add separate expansion, layout, and
incremental-database crates when there is real code to separate; do not create
empty abstractions for every future subsystem today.

## Performance architecture

The continuing measurement and acceptance process is documented in
[PERFORMANCE.md](PERFORMANCE.md), including cold versus restored execution,
framed editor latency, full-expression rendering and isolated PDF transport.

1. **Measure stage costs.** Record reading, source analysis, expansion, font loading,
   shaping, line breaking, page building, serialization, and dependency hashing
   separately. Record allocations and peak memory as well as wall time. Profile
   release builds before SIMD, custom allocators, or unsafe fast paths.
2. **Keep data compact.** Borrow source slices; represent tokens with kind/byte span;
   intern control-sequence names; use per-build arenas and integer IDs for engine
   nodes. Avoid a heap allocation per token or glyph. Verify those choices against
   profiles rather than assuming that all arena-based representations are faster.
3. **Reuse expensive immutable data.** Cache package/format snapshots, font parsing,
   glyph metrics, shaping, and hyphenation tables. Track cache format versions,
   engine settings, file contents, and font identities. Do not hash or rescan the
   whole dependency graph on every keystroke.
4. **Incremental compilation is the main editor opportunity.** Track file reads,
   macro/register state, catcodes, font/settings dependencies, and outgoing state
   at safe execution checkpoints. Resume before an edit and only reuse later work
   when both inputs and state match. Edits to a preamble definition can invalidate
   the entire document; paragraph-only invalidation is not universally sound.
5. **Separate layout from PDF serialization.** Cache shaped runs, paragraphs, and
   page display lists. A changed paragraph can shift later pagination; recompute
   until page state converges. PDF object IDs and font subsets may still require
   final serialization even when layout is reused.
6. **Parallelize work that is independent.** Font loading, independent documents,
   and shaping/layout after semantic dependencies are known are candidates. Macro
   expansion inside one document is stateful and usually ordered. Keep engine
   state per session, not in process globals.
7. **Bound editor work.** Introduce incremental edits, background analysis,
   cancellation, debouncing, document-generation checks, and dependency-directed
   workspace indexing. Publish no diagnostics from stale snapshots. Incremental
   UTF-16 edits, generation checks, and a 150 ms debounced compiler worker now
   exist. Raw trees and compiler output still rebuild whole buffers; preemptive
   cancellation and safe execution reuse remain work.
8. **Make builds reproducible.** Resolve pinned local packages/fonts, avoid automatic
   network downloads during timed builds, and record external resource versions.
   Model file access through an explicit provider. Resource limits, include-cycle
   detection, expansion budgets, and controlled shell escape belong in the engine.

## Milestones and completion gates

Current execution work includes exact native TFM metrics, font identities and
parameters, restricted h/v lists, box registers and hooks, TFM ligatures/kerns,
resident-face box painting, binary font dependency tracking, and shared editor
bindings. Unchanged upstream kernel construction now reaches its terminating
`\dump`, including full expl3/Unicode loading, font definitions, English patterns
and upstream first-aid. Reusable in-memory format state and actual kernel startup
now execute. Source vertical pages, output groups, semantic shipout and deferred
I/O also execute. Source paragraphs, hyphenation, inline/display math, insertion
classes and explicitly mapped multi-face Type1 painting now compose with the
actual kernel and standard article output routine. The bounded native dvips
backend executes supplied resources and transports supported paint procedures.
The native bootstrap still has its own compatibility profile. Horizontal and
vertical source alignments, standard title/table output, footnotes, math bars
and fixed math glue now compose with the actual kernel. Native affine strokes,
bounded page programs and color transport render the exercised unchanged
pict2e, color and xcolor documents. Native disk snapshots allow later jobs to
reuse initialization. Complete NFSS/font coverage, remaining math operations
and general package/backend graphics remain open gates. Keep expanding
actual-document and complete upstream-protocol coverage;
named successful documents do not establish whole-package compatibility. See
[SOURCE-PDF.md](SOURCE-PDF.md) for runnable source profiles and explicit limits.

| Stage | Deliverable | Manual completion gate |
| --- | --- | --- |
| 0 — scaffold (complete) | Rust workspace, raw scanner, brace linting, CLI, stdio diagnostics, fixed PDF backend demo | Build/lint clean; inspect CLI exit codes, UTF-16 diagnostic ranges, LSP lifecycle, and rendered demo |
| 1 — first real PDF (complete) | Explicit bootstrap `article` profile: document wrapper, ordinary paragraphs, groups, escaped text; positioned layout IR and embedded font | `latech compile` renders documented supported source, extracts correct text, paginates without clipping; rejects unsupported syntax |
| 2a — token/macro foundations (complete) | Lazy category-aware input, scoped definitions and catcodes, bounded iterative expansion, token/layout source origins | Compare primitive/macro fixtures with TeX, inspect source traces and rendered macro PDFs |
| 2b — broader execution (partially complete) | Delimited/long macros, expanded definitions, expansion control, decimal count registers and conditionals implemented; file provider, include tracking, optional arguments implemented; broader primitives pending | Manual primitive/scope/error fixtures; nested input/package fixtures compared with pdfLaTeX |
| 3 — LaTeX bootstrap (unchanged kernel constructs/restores; package coverage partial) | Execute native bootstrap and unchanged upstream kernel/classes/packages with options and hooks; persist complete formats and expand compatibility | Publish an explicit package/primitive compatibility table and build representative multi-file documents |
| 4 — typography (native math/styles and SVG/MathML implemented) | Real font metrics, Unicode shaping, hyphenation, paragraph optimization, page builder, essential math and spacing | Inspect page images, line/page breaks and text extraction against reference engines; unsupported math remains an error |
| 5 — document ecosystem (native headings/lists/tables/refs implemented) | Labels/references and stabilization, bibliography integration, common tables/figures, graphics, output routines, source-to-PDF maps | Compile named paper/thesis fixtures with stable references and repeatable output; no dropped constructs |
| 6 — editor + incremental engine (editor features implemented) | Recoverable syntax tree, range edits, symbol graph, completion/definition, cached execution and layout, cancellation | Exercise actual editor open/edit/close sessions and compare incremental output with fresh builds after representative edits |
| 7 — optimization loop | Stage tracing, reproducible comparison harness, allocation/memory profiles, measured hot-path optimization | Performance gains survive manual correctness checks on the same supported corpus |

Observability and measurements start at stage 1; they are not postponed until
stage 7. Likewise source mapping and dependency tracking should inform execution
data structures from stage 2. The stages describe capability gates, not promises
of dates or a strict prohibition on overlapping work.

**Completed stage 1:** a standard-library-only article parser, TrueType metrics
reader, greedy paragraph/page layout, and native PDF writer with a pinned embedded
font. See [the article profile](ARTICLE.md) and [manual verification](VERIFICATION.md).
The low-level PDF-writing dependency has been removed; LSP dependencies remain.

**Completed stage 2a:** lazy catcode-aware tokens, scoped `def`/`gdef`/`let`,
local/global catcode assignments, iterative bounded expansion, invocation traces,
and display-line source mappings. Compiler, CLI, and PDF remain dependency-free.
The raw editor CST stays independent; LSP execution diagnostics now use the
native compiler on a debounced background worker.

**Current broad compiler/editor milestone:** delimited/long and expanded macros,
expansion controls, nested conditionals, scoped count registers, custom environment
hooks, styled text, titles/headings, lists, single-page tabular, forward section/item/
equation references, and mathematical boxes including fractions, roots, accents, scalable delimiters, limits,
matrices, aligned rows, and semantic MathML/SVG. Recoverable editor parsing,
structural/label linting, incremental range edits, cached symbols, completion,
hover, navigation/rename, semantic tokens, quick fixes, selection/folding, open-buffer
workspace symbols, and explicit editor PDF generation are implemented. Scope,
malformed-input, source-map, deep nesting, real framed editor, and rendered PDF
checks are recorded in [verification](VERIFICATION.md).

**Current multi-file/browser milestone:** a filesystem-free input-provider API,
normalized virtual projects, cached native file inputs and unsaved overlays, lazy
input/include/endinput execution, file-local diagnostics with macro/include origins,
optional command/environment defaults, and local macro-only package execution.
A Rust WASM owned-buffer ABI and TypeScript package expose rendering, PDF bytes,
and raw source analysis; a manually verified browser demo is runnable locally.

**Next compatibility work:** missing TeX primitives and dimension/glue registers;
a pinned format/class/package compatibility corpus. Do not substitute more silent native
shortcuts for package execution. In parallel, editor work needs stronger execution-aware symbol resolution,
project root discovery, cancellation and compiler checkpoint reuse. Literal project
edges and conservative cross-file navigation are the current editor foundation. Typography needs real styled fonts, OpenType MATH metrics,
shaping, kerning, hyphenation, and paragraph/page optimization. Only then benchmark
comparable full document workloads against reference engines.

**Current source-kernel/class/package milestone:** an independently authored
LaTeX2e bootstrap and native article class now execute as lazy TeX source.
Custom class inheritance, nested package loading, options/defaults/forwarding,
metadata/version queries, once-only resources, package/class/document hooks,
generic helper macros, boolean flags, token registers, integer expressions, counters,
and compiler messages are implemented. CLI, LSP, and virtual-project WASM builds
share execution and warning origins. Unchanged `iftex.sty` and a custom class/package
article were verified against pdfLaTeX. This does not complete the upstream-kernel
compatibility gate: [KERNEL.md](KERNEL.md) records the first upstream blockers.

## Quality gates before performance tuning

The current implementation is experimental. Production readiness and full LaTeX
compatibility are separate gates; neither follows from a working article demo.
Expand coverage using real source documents and manual reference-engine comparisons.
Keep unsupported features visible in the compatibility table.

| Priority | Required compatibility work | Completion evidence |
| --- | --- | --- |
| Execution | TeX/e-TeX primitives, dimensions/glue/token registers, prefixes, modes, boxes, expansion semantics, character/line processing | Named primitive and scoping documents produce matching semantics and source errors |
| Formats and packages | LaTeX kernel/bootstrap, article/report/book classes, option processing, package identities/dependencies, pinned file lookup | Existing package-based documents compile without native special-case substitutes |
| Typography and math | Multiple real font faces, OpenType MATH metrics/assemblies, shaping, kerning, ligatures, hyphenation, paragraph/page optimization | Rendered/text/geometry comparison across scripts, sizes, equations, and page breaks |
| Documents | Floats, footnotes, TOC/index, page references, auxiliary-file stabilization, images/vector graphics, bibliography | Multi-file papers/theses render every visible construct with stable pagination and references |
| Editor | Root discovery, execution-aware symbol visibility, dependency-directed invalidation, cancellation, build progress and source-to-PDF navigation | Real framed sessions over open/closed/deleted/unsaved project files remain coherent |
| Browser math | Expand the published KaTeX command/options families, persistent macros, font variants, colors, Unicode/accessibility, packaging | Browser corpus verifies semantic output, visual alignment, errors, limits, and module lifecycle |
| Reliability | Malformed/resource-heavy source/font inputs, transactional output, reproducibility, memory bounds, clean shutdown | Manual fault/resource runs preserve outputs and provide useful diagnostics |

Only then pursue allocation reuse, font subsetting, cached output fragments, execution
checkpoints, faster math assembly, and measured cold/warm/persistent latency. SVG currently
embeds the entire font per expression, and the browser bridge serializes JSON; these are
known costs, not reasons to claim native Rust is already faster than KaTeX.

## Benchmark contract

Maintain separate reports for:

- Cold process / cold engine resources; first-install downloads measured separately.
- Fresh process with warm OS/resource caches.
- Persistent engine rebuilding an unchanged document.
- Persistent engine after a local paragraph edit, an included-file edit, a font
  change, and a global macro/preamble change.
- LSP initialization and edit-to-diagnostic latency with one and many open files.

Use tiny documents, text-heavy papers, math-heavy papers, multi-file theses,
large tables/images, and macro/package-heavy documents. Include pathological
inputs and large unfinished editor buffers. Report unsupported cases and failed
builds rather than removing them from the denominator.

Compiler baselines: pinned pdfLaTeX, LuaLaTeX, XeLaTeX, and Tectonic versions.
Editor baseline: TexLab for equivalent diagnostic/indexing workloads. Typst is
useful as a different-language architecture reference, not an equivalent LaTeX
compatibility baseline.

Match fonts, packages, source, reference stability, output quality, and pass count.
Distinguish engine-only time from `latexmk` orchestration and package installation.
Compare PDF content/rendering, not byte identity (metadata and compression vary).
Record CPU, OS, compiler/profile flags, worker counts, source size, cache state,
median and p95 latency, throughput, peak resident memory, and raw observations.
Avoid mixing a warm native run with a cold comparison engine.

Provisional targets, subject to baselines: at least 2x faster median warm full
builds on a named supported paper corpus; p95 edit-to-diagnostics below 50 ms for
a 1 MiB ordinary source buffer; p95 local text edit-to-PDF below 100 ms on a named
50-page fixture. These are hypotheses, not measured capabilities. Do not trade
correctness, memory stability, or package coverage for a headline ratio.

The present `bench-lex` command only measures source scanner throughput. It is
useful for profiling that stage and says nothing about TeX expansion or rendering.

## Current compatibility gate (2026-10-13)

The source bootstrap now includes exact dimension/glue registers and expressions,
protected definitions/conversions, scoped execution parameters, physical input
line snapshots and lazy `^^` rewriting. Unchanged `iftex` and exercised `amsgen`
helpers execute. Native TrueType outlines, unhinted glyph/math RGBA rasterization,
path SVG and PNG serialization share the existing math/PDF layout model.
Framed editor sessions cover the new commands and physical error spans.

TFM metrics, resident font selection, and restricted `hbox`/`vbox`/`vtop`
construction now execute. Character tables, expanded token lists, immediate
streams, job clocks, EOF hooks, string comparison, and file metadata share the
compiler/editor/WASM runtime. Unformatted initialization runs unchanged
`latex.ltx`, loads the complete real expl3 source and constructs its Unicode
tables; each next failure is investigated
against TeX rather than bypassed by native stand-ins.

Assignment/group callbacks now execute at genuine primitive boundaries, and
encoded math primitive identities support the kernel's font definitions.
Vertical splitting, penalty nodes, classed split marks, interaction modes and
INITEX hyphenation loading execute. A full-data run reaches the unchanged kernel's
`\dump` with configured English fallback patterns. The captured `TexFormat`
restores independent jobs, refreshes host metadata and executes the real
`\everyjob`; a full-kernel metadata job completes. Real kernel class-option/hooks
and exercised unchanged iftex/keyval/amsgen/xparse package helpers now pass a
separate preamble fixture against pdfLaTeX. Source contribution/page building,
box-255 output groups, classed page marks, deferred I/O and semantic shipout
now execute. Unchanged standard article completes size/NFSS/class setup and the
exercised package preamble in one restored job, with matching current font,
dimensions, key-value and xparse messages. Native format encoding/loading
preserves these initialization results between processes. Opted-in source
paragraphs now connect ordinary text to optimal line selection and the page
builder, including explicit discretionary breaks and real Type1 bindings.
Font-aware automatic reconstitution now follows the real ligature/kern
programs, synchronizing broken and unbroken branches. Inline language nodes
capture scoped language/minima transitions and explicit `\setlanguage` operations.
Mathematics and insertions remain open.
The real article rule-body probe now completes its
backend hook and retains a special in one semantic page; its explicitly managed
auxiliary read/rewrite cycle matches reference bytes. Positioned glyph/rule/
special items expose the source-page geometry. Explicit Type1 program/encoding
bindings now connect box shipouts to PDF. Next implement backend interpretation,
then math modes and
general multipass stabilization. Keep managed output capabilities exact and
preserve immutable input origins. Type1 program validation, decrypted cubic
charstrings and native unhinted glyph rendering are available; unrestricted
font painting and automatic ecosystem font resolution remain separate work.
Keep raw editor templates, declarations, navigation and diagnostics synchronized with each
execution family. Arbitrary packages and production compatibility remain open
gates; partial kernel execution does not establish those claims. Drive these gates
with the pinned local [conformance corpus](CONFORMANCE.md), adapting complete
upstream protocols and comparing actual observables. Inventory entries and
unsupported or expected-error cases must never count as compatibility passes.

Source mathematics now follows the actual TeX lifecycle: three scoped 16-family
font tables, math-shift groups and nested fields, encoded classes/families/slots,
style changes, mu spacing, scripts, operators, limits and all six infix fraction
primitives. Variable delimiters search real TFM variants and build extensible
recipes. Boxed math nuclei retain their shifts; restricted boxes enter an
independent nest which can contain text and nested inline math. Its two-pass conversion
uses TFM parameters, italic correction and the math ligature/kern program before
emitting positioned boxes. Genuine source/DVI comparisons exercise those paths;
the native Unicode geometry parser remains a separate frontend.

Source radicals scan numeric delimiter codes, build real TFM signs and overbars,
and retain independent nucleus and script fields with their source origins.
Math accents use actual skew kerns and width-limited same-font variants, preserve
single-accent group splicing and transfer scripts from direct character nuclei.
Source left/right/middle groups now preserve scoped assignments, segmented
fractions, whole-body delimiter sizing and independent conversion styles.
Source display entry/exit now preserves paragraph shapes and continuation,
packs equation numbers and suspends pending math across output routines.
Scoped ordinary and pre-adjustments now migrate through paragraph lines,
adjusted hboxes and source displays while preserving marks and stored boxes.
Insertion classes now use native page accounting, winning-break snapshots,
shared vertical splitting and output extraction with held-node replay. The
next source-list gates are display alignments and complete backend interpretation.
The explicit native dvips backend now executes supplied tex.pro and header
programs through bounded per-glyph transport. A real standard article and its
footnotes render. The native backend also executes bounded raw and quote page
programs with saved affine stroke state and accepts matching explicit paper
declarations. An unchanged pict2e picture has actual-DVI path/text and rendered
output proof. General PostScript, remaining special protocols and full dvips
batching remain open.
Nonpainting list operations and missing-character recovery also need their own
compatibility work. Vary real font slots and parameters in each reference check;
preserve explicit unsupported errors until a construct is implemented. Backend
interpretation remains a separate requirement for complete upstream documents.

The first measured execution/reporting optimizations now compose with that
source-math baseline: unused mandatory undelimited macro arguments are fully
scanned without retaining unreferenced tokens, and native CLI report batches
reuse source line indexes within finite capacity limits. Independent worktrees
verify each patch and the combined source before integration. Keep allocation
results, individual kernel timing pairs and repeatable engine speed claims
separate; correctness runs that overlap other jobs are not performance samples.
Replay combined compiler and editor contracts locally as each isolated feature
is integrated, including real displays and equation numbers.

## Primary references

- [TeX by Topic](https://tug.ctan.org/info/texbytopic/TeXbyTopic.pdf): input categories,
  expansion and TeX execution semantics.
- [Tectonic architecture](https://docs.rs/tectonic/latest/tectonic/): an existing Rust
  interface to a XeTeX-derived engine/toolchain, not a wholly native Rust typesetter.
- [Tectonic engine constraints](https://docs.rs/tectonic/latest/tectonic/struct.XdvipdfmxEngine.html):
  wrapper serialization/global-state constraints and XDV-to-PDF processing.
- [Tectonic first document](https://tectonic-typesetting.github.io/book/latest/getting-started/first-document.html):
  resource/format cache effects and repeated passes.
- [TexLab](https://github.com/latex-lsp/texlab): existing Rust language server and
  editor feature baseline.
- [LSP 3.17](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/):
  lifecycle, synchronization, capability negotiation and positions.
- [OpenType tables](https://learn.microsoft.com/en-us/typography/opentype/spec/cmap):
  glyph mapping, horizontal metrics and embedding permissions for the native reader.
- [TrueType outlines](https://learn.microsoft.com/en-us/typography/opentype/spec/glyf):
  contour flags, quadratic points, composite transformations and attachment rules.
- [PDF 1.7 specification](https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf):
  embedded TrueType/CID fonts, Unicode maps, content streams and cross-reference offsets.

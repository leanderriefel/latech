# Scaffold verification — 2026-10-11

This first section records the original stage-0 scaffold. The completed stage-1
compiler verification is recorded below; `compile` is now implemented.

Manually verified on Windows with Rust 1.92.0. No written tests were added.

- `cargo build --workspace --locked`: passed.
- `cargo build --workspace --release --locked`: passed.
- `cargo fmt --all -- --check`: passed.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: passed.
- CLI help: printed available commands, exit 0.
- `check examples/hello.tex`: no structural diagnostics, exit 0.
- `check examples/broken.tex`: `L0002` at line 3, column 14, exit 1.
- `compile examples/hello.tex`: explicit unimplemented error, exit 1.
- Zero-iteration scanner benchmark: rejected, exit 1.
- Positive release scanner benchmark: ran and produced a throughput measurement.
  The tiny fixture is a command smoke check, not evidence of compiler performance.
- Framed stdio LSP session: initialized with FULL synchronization and UTF-16;
  open reported unmatched closing/opening braces at the correct positions with
  a non-BMP emoji, CRLF, comments, and escaped braces in the source.
- Stale document version: ignored. Unsupported ranged notification and malformed
  open notification: logged to stderr; subsequent valid updates still worked.
- Full replacement: cleared diagnostics at version 3. Unsupported hover request:
  returned JSON-RPC method-not-found. Close: cleared diagnostics. Shutdown/exit:
  returned a successful response and process exit 0. The recorded LSP PID 66192
  exited after the session; no server remains running.
- PDF demo: strict parsing and text extraction with pypdf found one A4-sized page,
  the expected two text lines, and the Helvetica resource. Poppler rendered the
  page; visual inspection found no clipping or overlap. Poppler's local font
  setup emitted a missing Symbol display-font message, without affecting this
  Helvetica-only demo. Embedded fonts are required in the first compiler milestone.

Generated PDFs, rendered images, and build artifacts are under the ignored
`target/` directory. The demo is fixed backend content, not compiled LaTeX.

## Stage 1 — article compiler, 2026-10-11

Manually verified on Windows with Rust 1.92.0 and an AMD Ryzen 9 3900X
(12 cores / 24 logical processors). No written tests were added.

- Formatting, strict Clippy for the complete workspace, and debug/release builds
  with the updated lockfile all passed.
- `cargo tree -p latech-cli` contains only `latech-cli`, `latech-core`, and
  `latech-pdf`. The former `pdf-writer` dependency and its unused transitives have
  been removed. LSP protocol dependencies remain.
- `compile examples/article.tex -o target/article.pdf` produces two A4 pages.
  `compile examples/hello.tex -o target/hello.pdf` produces one US Letter page.
- pypdf strict parsing and Poppler `pdfinfo` accept the outputs. `pdffonts`
  reports `LibertinusSerif-Regular`, CID TrueType, Identity-H, embedded **yes**,
  subset **no**, Unicode map **yes**. The decoded FontFile2 bytes match the bundled
  603,444-byte font exactly. The font's OFL license and pinned provenance are saved
  under `assets/fonts/`.
- Both article pages were rendered with Poppler and visually inspected, including
  after the final font-descriptor update: no clipping, overlap, missing glyphs,
  or broken paragraph spacing. Text extraction preserves all sample accented
  letters, escaped characters, smart quotes/dashes, euro sign, nonbreaking space,
  and comment joining (`joinedword`).
- A manually generated 169,669-byte ordinary-text document with 160 numbered
  paragraphs automatically paginates to 46 pages, with 1,769,484 output bytes.
  Extraction finds all 160 paragraph markers, including the last, and zero blank
  pages. The middle and final pages were rendered and inspected. A pdfplumber
  coordinate inspection found zero glyph boxes outside the page across 167,360
  glyphs; the two-page example likewise has no boxes outside its pages.
- A fresh compilation of the final two-page example reported 0.080 ms parse/layout,
  0.962 ms PDF generation, and 2.189 ms total including input/output. These are
  single-run observations, not portable performance promises.
- Unsupported math, `\textbf`, other environments, packages, unknown/duplicate
  options, decomposed accents, emoji, unclosed groups, missing document end,
  trailing content, and over-wide words were rejected with exit 1 and source
  locations. Existing output sentinels stayed unchanged after syntax/layout errors.
  Long-word diagnostics now show a bounded 48-character sample.
- Empty body produces one valid blank page. A terminal `\newpage` produces no
  extra page. CRLF paragraph separation and a blank line after a control word
  compile correctly. Resolving the output path to the input file is rejected.

Five separate release-process runs of the large fixture reported:

| Run | Parse/layout ms | PDF ms | Total ms |
| --- | ---: | ---: | ---: |
| 1 | 3.344 | 7.050 | 18.952 |
| 2 | 3.450 | 7.705 | 12.927 |
| 3 | 3.210 | 6.765 | 11.590 |
| 4 | 3.152 | 6.784 | 11.542 |
| 5 | 3.851 | 7.037 | 12.536 |

Median total: 12.536 ms. Total excludes process launch, includes file reading,
font parsing, and writing, and reflects uncontrolled OS caches. The fixture is
repeated plain Latin text with no packages or math. There is no comparison-engine
baseline or peak-memory measurement yet; these numbers do not establish a speedup
over full TeX engines. The generated large fixture and all verification outputs
are under ignored `target/`; no preview servers or watchers were started.

## Stage 2a — lazy tokens, scoped macros, source tracking, 2026-10-11

Manually verified on the same Windows/Rust 1.92.0/Ryzen 9 3900X machine.
No written tests or new dependencies were added. Debug/release workspace builds,
formatting, and strict workspace Clippy pass; `cargo tree -p latech-cli --locked`
still contains only the three local compiler crates.

- `examples/macros.tex` compiles to two A4 pages, 612,216 bytes, with the exact
  bundled 603,444-byte TrueType font embedded. Both pages were rendered with
  Poppler and visually inspected: readable paragraphs, correct scope-dependent
  text, working smart punctuation and accents, no overlap or clipped glyphs.
  Strict pypdf parsing accepts the final output; `pdffonts` reports embedded CID
  TrueType with a Unicode map. The rendered PDF bytes equal the final build output.
- The same source compiled with pdfLaTeX / pdfTeX 1.40.29 (TeX Live 2026).
  Extracted text matches after whitespace/NBSP, ligature, and line-hyphenation
  normalization. Fonts, page breaking, and typography were not compared for
  equivalence, and this was not a comparative performance run.
- CLI `expand` runs confirmed local restoration, global definitions surviving
  nested restoration and later locals, let snapshots of macros and primitives,
  let aliases for brace-group tokens, active-character definitions/restoration,
  custom letter/comment/ignored/other catcodes, and nested `##` definitions.
  Stored macro tokens retain their old category after a catcode change. The
  immediate non-space token following a decimal assignment retains its old
  category while later characters use the new category.
- Installed TeX reference probes confirmed whitespace and comment joining,
  category-5 line-tail discard, escaped category-5 control symbols, and physical
  line boundaries when character 13 becomes a letter. LF, CRLF, and bare CR
  preserve physical spans. Indented blank lines still generate `par`.
- `trace examples/macros.tex` contains 18 invocation records and 74 merged source
  runs across 13 display lines. Inspection found zero display gaps/overlaps,
  invalid UTF-8 source slices, or byte-linear mismatches. Repeated `café` arguments
  map to the same argument bytes; nested calls and generated definitions retain
  parent links. Quotes, dashes, normalized newlines, and NBSP have nonlinear spans.
- A direct manual library run mapped every scalar of `été – café` to its physical
  source bytes, including the `--` span behind the en dash. `Line::origin_at`
  returns None inside a UTF-8 scalar and at display EOF. Nested body/argument
  errors point at the outer call, with physical token, definition, and call notes.
  Bare-CR diagnostics report the same correct lines and UTF-16 columns as LF.
- Delimited/out-of-order parameters, missing arguments, paragraphs in non-long
  arguments, mismatched groups, invalid category values, invalid global prefixes,
  unknown expanded commands, unsupported glyphs, and wide expanded words fail
  with exit 1. Error cases leave output sentinels intact. Content after document
  end is rejected without execution. Empty/non-output recursion hits the expansion
  limit; productive recursion hits the token budget rather than overflowing Rust's
  call stack. Ordinary article/hello examples still compile.
- A framed LSP session with bare CR and a non-BMP character reported the expected
  UTF-16 brace ranges, cleared on close, and shut down with exit 0. The owned
  process PID 64768 exited. No preview servers/watchers remain running.

The 169,669-byte plain fixture still produces 46 pages / 1,769,484 bytes. A
3,709-byte macro-heavy fixture (one parameterized paragraph invoked 160 times)
produces **byte-identical output to the current plain compilation**.

| Run | Plain execution/layout ms | Plain total ms | Macro execution/layout ms | Macro total ms |
| --- | ---: | ---: | ---: | ---: |
| 1 | 10.305 | 24.750 | 8.189 | 18.577 |
| 2 | 9.591 | 18.850 | 9.434 | 19.214 |
| 3 | 9.588 | 19.037 | 9.448 | 19.010 |
| 4 | 11.514 | 20.759 | 9.388 | 19.831 |
| 5 | 9.643 | 18.440 | 8.345 | 18.306 |

Median total: 19.037 ms plain, 19.010 ms macro-heavy. These are five fresh-process
release CLI observations with uncontrolled OS caches; totals include input/font
loading and PDF serialization/writing, but exclude process launch. The new engine
and provenance increase plain execution/layout cost compared with stage 1. No
claim of beating a full TeX engine follows from these measurements. Macro bodies
share immutable storage, expansions use iterative frames, ordinary source spans
merge, and punctuation copies mapped chunks rather than allocating per glyph.
Assignment-heavy undo-log behavior and peak memory remain to be profiled.


## Broad compiler and editor milestone — 2026-10-11

The preceding sections are historical milestone records, not the current feature
matrix. Compiler and editor capabilities were expanded together. Manual verification
used the same Windows/Rust 1.92.0/Ryzen 9 3900X environment. No written tests or new
third-party dependencies were added; the LSP gained only a local PDF-crate dependency.

- Workspace debug/release builds with `--locked`, formatting, and strict workspace
  Clippy pass. `cargo tree -p latech-cli --locked` still shows only three local crates.
- `examples/document.tex` compiles to 3 A4 pages / 622,885 bytes. All three pages
  were rendered with Poppler and inspected after layout fixes: readable titles,
  scoped synthetic bold/italic/emphasis, inset abstract/quotation, nested lists,
  scripts/fractions/radicals, numbered equation, forward section/equation refs,
  complete table borders, and description labels. No overlaps or clipped content
  were observed. Synthetic font styles and fixed-size delimiters remain documented
  typography limits, not equivalence with LaTeX's output.
- `examples/primitives.tex` compiles to one page / 610,908 bytes after its final
  source spacing edit. It exercises decimal register arithmetic, expanded/frozen
  definitions, a selected conditional branch, csname, delimited arguments, a custom
  environment that opens/closes a native quote, restoration of a local definition,
  a heading reference, labeled equation, mathematical text and paired delimiters,
  and table-cell references. The final rendered page was inspected.
- Strict pypdf reading accepts the PDFs. Both embed the exact 603,444-byte bundled
  font; `pdffonts` reports CID TrueType, Identity-H, embedded yes, subset no,
  Unicode yes. Coordinate inspection found zero glyph boxes outside page bounds
  across 1,640 example glyphs, 307 primitive-fixture glyphs before the final extra
  space, and 167,360 glyphs in the large fixture. All pages contain extracted text.
- The 169,669-byte / 160-paragraph plain fixture now paginates to 48 pages and
  1,770,024 bytes. The 3,709-byte macro equivalent produces byte-identical PDFs.
  Layout/pagination changed from the previous milestone; these figures supersede
  its 46-page result for current builds. Ordinary hello/article/macro examples
  still compile, including the prior 2-page macro sample.
- Manual execution fixtures covered delimited catcode-sensitive arguments, long
  paragraphs, expanded definitions, noexpand/expandafter/csname, nested skipped
  conditionals, count arithmetic and local/global restoration, custom environments
  and end-body visibility. Frontend group kinds prevent endgroup from closing an
  environment. Unclosed groups at native/custom ends fail; custom wrappers whose
  end body leaves an inner environment open fail at their end invocation. A user
  environment overriding native quote executes both custom bodies; redefining the
  reserved document environment fails.
- Failure probes for packages, optional macro defaults, duplicate/undefined labels,
  missing scripts/fraction arguments, unmatched left/right delimiters, wrong table
  cell count, scope escapes, and nonproductive recursion return exit 1 with source
  locations and leave a sentinel PDF untouched. Same-input output is rejected.
  Unsupported pageref, file/package loading, and other documented features remain
  errors. Missing math arguments now retain physical and macro source locations.
- A manual direct-library audit covered 57 lines / 1,856 scalars across the document
  and seven focused fixtures, then 11 lines / 307 scalars / 68 source runs in the
  primitive document. Mappings cover each displayed range without gaps/overlaps,
  retain valid source/expansion spans, preserve byte-linear text, and support scalar
  origin lookup while rejecting mid-scalar and EOF offsets.
- The raw parser/linter preserved all 2,558 bytes / 780 tokens of the main example,
  produced 850 nodes and 109 symbols, and reported no diagnostics. Forward labels,
  register declarations, and prior lexically visible custom environments resolve.
  Verbatim regions, macro bodies, Unicode, malformed environment/math/group input,
  and large truncated buffers were exercised. Known category changes warn that
  raw structure is approximate. Recovery avoids repeated scans for unmatched ends
  and incomplete definitions; this does not provide dynamic TeX execution in the CST.
- Actual framed LSP sessions exercised incremental UTF-16 edits with non-BMP text,
  CRLF/bare CR, atomic invalid-batch rejection, stale versions, close/reopen
  generations, compiler trace relatedInformation, multi-document debounce behavior,
  macro/label/environment completion and rename, navigation, symbols, semantic
  tokens and quick fixes. Workspace symbols track edits/closes. Completion excludes
  comments/verbatim and later/out-of-scope definitions. A 20,000-level group source
  returned a bounded 65-range selection chain; nested section folds were correct.
- The explicit latech.compile command rendered the latest unsaved buffer, rejected
  missing/relative output, unopened input, case-variant same-source paths and failed
  compilation without writing. A final framed session compiled the primitive
  document after an in-memory edit to “compiles the latest unsaved buffer.”; extracted
  PDF text contains that edit. The command returned 1 page / 610,976 bytes. Its owned
  PID 77664 exited 0 with empty stderr. Other recorded owned LSP PIDs 74812, 79836,
  and 73640 exited; no LSP process, watcher, or preview server remains running.
  [Editor documentation](EDITOR.md) records the request contract and current limits.

Five separate release-process runs after the plain-text fast path update:

| Run | Plain execution/layout ms | Plain PDF ms | Plain total ms | Macro execution/layout ms | Macro PDF ms | Macro total ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 15.987 | 8.243 | 25.989 | 17.741 | 8.041 | 27.588 |
| 2 | 22.296 | 7.735 | 32.416 | 27.625 | 16.029 | 45.308 |
| 3 | 17.090 | 8.034 | 26.814 | 18.435 | 7.789 | 28.198 |
| 4 | 24.345 | 8.275 | 34.502 | 16.170 | 8.852 | 27.110 |
| 5 | 15.781 | 7.663 | 25.227 | 14.629 | 8.066 | 24.373 |

Median total: 26.814 ms plain, 27.588 ms macro equivalent. These fresh-process
observations include file/font input, execution/layout, PDF generation, and writing;
exclude process launch; and use uncontrolled OS caches/load. The expanded frontend
is slower on this plain corpus than the earlier ~19 ms milestone. There is no
matched comparison-engine baseline, memory profile, or fastest-engine claim.
A separate final release example run reported 0.582 ms execution/layout, 0.798 ms
PDF, 2.425 ms total; it is a single observation on the documented subset.

Core retains the parsed font API, shared immutable macro storage, bounded iterative
execution, merged source/style runs, atomic math boxes, and a single-style text PDF
fast path. Source-range copying starts with a binary search instead of rescanning
all preceding runs for each line. True incremental execution/layout, preemptive
compiler cancellation, unopened-file indexing, real style fonts/shaping/math metrics,
font subsetting/compression, and full class/package compatibility remain unfinished.


## Multi-file compiler, shared math, and WASM — 2026-10-12

Manual verification on Windows/Rust 1.92.0. No written tests were added.
The implementation remains an experimental compatibility profile.

- Workspace formatting, strict native Clippy, debug/release builds with the lockfile,
  strict WASM target Clippy, release wasm32 build, and strict TypeScript compilation
  passed. CLI/core/PDF/host have only local standard-library dependencies. WASM reuses
  workspace serde_json; TypeScript has no third-party runtime dependencies.
- Nested input/package fixtures were compared with pdfLaTeX extraction: braced and
  unbraced paths, macro-expanded names, optional command/environment defaults,
  scope restoration, active characters, ordered/nested packages and private @ names.
  The comparison caught replay ordering mistakes which were fixed before delivery.
- EOF fixtures matched pdfLaTeX's `X Y CZ Q`, including no-newline text, EOF comments,
  trailing backslash, and whitespace-only root tails. Endinput kept the current line;
  include produced expected page boundaries. Cycles, depth32, nested filename input,
  missing files, and non-long paragraph arguments returned source errors.
- `examples/project/main.tex` produces two A4 pages, 627,685 bytes. Nested input,
  local notation.sty, optional macros, references, align*, indexed roots, accents,
  limits, matrices/cases, and a table were rendered and inspected on both pages.
  `examples/mathematics.tex` produces a one-page 642,690-byte math showcase covering
  fractions, roots, operators, fences, accents/braces, annotations, matrices,
  alignments, covered font variants, and native symbol composites. Strict PDF parsing
  and coordinate inspection found zero glyph boxes outside these pages; embedded
  font bytes match the pinned 603,444-byte font.
- Native and WASM compilation of the same virtual multi-file project produced exactly
  the same PDF bytes: SHA-256
  `6b2df0b15b5975750c869b4caad44cec9d81fadd1d7bc1477c566d0590363cd7`.
  Virtual path aliases normalized to main.tex; self-input was rejected immediately.
  WASM source maps retain physical included-file spans and include origins. Layout
  output retains x/y scales and the explicit positioned-line flag.
- Nested matrices inside equations, forward eqref in styled text, and gather* were
  compiled, extracted, and visually inspected. A 90-row formula failed with an exact
  source error and retained the existing output sentinel. Phantom text stayed hidden;
  rule-only vDash rendered its strokes without leaking placeholder source text.
- Deep math initially exposed a Windows debug stack overflow. The final 32-atom-frame
  bound permits 31 nested groups plus a leaf; 32/33/64/130/500-group inputs now produce
  a clean source error. WASM recovered with a normal expression on the same instance
  after each limit error. Tables over 256 rows, malformed scripts/delimiters/fractions,
  missing font glyphs and unsupported options failed explicitly.
- Real Node WASM sessions exercised macros, XML/HTML escaping, source analysis,
  included-file errors and UTF-16 positions, independent PDF byte copies, input/JSON/
  UTF-8/scalar bounds, output limits, disposal, and byte/URL/Response/precompiled module
  loaders. Registry output contains 438 command names; registration is distinct from
  font coverage. The final built WASM file is 1,955,987 bytes and has no imports.
- The local browser demo rendered actual WASM equations and downloaded a valid PDF.
  The final visual check covered matrices, scalable fences, display limits, standalone
  SVG, font/style restoration, and error recovery. Browser font inspection reported
  LibertinusSerif-Regular with isCustomFont=true, confirming the embedded font was used.
  Screenshots: target/wasm-browser-final.png and target/wasm-standalone-browser.png.
  Chrome was unavailable, so verification used the available Codex in-app browser.
  Preview process trees 18404 and 37300 were stopped, including their conhost children;
  verification tabs were closed.
- Three framed multi-file LSP sessions verified unopened TeX/package definitions,
  filename navigation, connected-project references, versioned open/unversioned
  unopened rename edits, unsaved changes, close restoring disk source, ambiguity
  refusal, scope shadows, unrelated-project isolation, and label invalidation.
  Child compiler errors anchored to the exact parent input range with a related child
  URI/range. Explicit compilation used overlays and atomic output replacement.
  PIDs 26432, 34964, and 41004 exited0. Final hover/completion checks confirmed math
  descriptions, one begin completion, frac suggestions, clean shutdown and stderr;
  PIDs 41736 and 43980 exited0.
- Native PDF/SVG writes use a synchronized sibling temporary file and same-filesystem
  rename. Successful replacement worked on Windows; syntax/layout errors preserved
  sentinels. Generated temporary artifacts were removed. Output cannot replace an
  included input dependency.

Seven fresh release processes per workload, warm OS caches, Ryzen 9 3900X. CLI total
includes font parsing, reading and synchronized output replacement; process wall also
includes launch. Results are observations, not comparisons with other engines or
previous versions (write behavior changed).

| Workload | Pages / PDF bytes | Median execution/layout | PDF serialization | CLI total | Process wall |
| --- | --- | --- | --- | --- | --- |
| 169,991-byte plain document | 48 / 1,770,024 | 17.292 ms | 7.196 ms | 32.631 ms | 41.887 ms |
| 3,873-byte macro equivalent | 48 / 1,770,024 | 15.061 ms | 7.051 ms | 29.900 ms | 39.176 ms |
| Multi-file project example | 2 / 627,685 | 1.484 ms | 0.640 ms | 6.882 ms | 15.668 ms |

Both large inputs extract all160 paragraph markers and produce byte-identical PDFs
(SHA-256 `3c6d3b2e0407cd023540feef6aa4e71f56faf9936360a8fd62beef32b7609a1c`).
Raw measurements are in target/performance-final.json. Scanner throughput is not
used as compiler performance evidence. Full LaTeX/KaTeX compatibility, production
readiness, and matched-quality comparative speed remain unachieved gates.

## Source bootstrap, classes, and packages — 2026-10-12

This milestone adds native source execution and resource lifecycle services, not
complete upstream `latex.ltx` compatibility. No new dependencies or written tests
were added. Manual CLI inputs, reference TeX documents, framed editor sessions,
WASM calls, extracted text, and page images supplied the evidence.

- `examples/kernel/main.tex` executes `research.cls`, article inheritance,
  `presentation.sty`, nested `notation.sty`, and an included results chapter.
  It produces a one-page 619,246-byte PDF. The same source compiled with installed
  pdfLaTeX twice; extracted text verifies option selections, all three resource
  statuses, counter values 1/2, section/equation references, and the final document
  hook. Fonts, typography, and article geometry differ from the reference.
- Rendered `target/kernel-example.png` was visually inspected: title, abstract,
  paragraph styling, numbered headings, equation, list, table, and final hook text
  are present without clipping. Strict pypdf reads and pdfplumber inspection found
  the embedded 603,444-byte TrueType program, Unicode map, and all 1,485 glyphs
  within page bounds. The example's native/WASM PDF SHA-256 is
  `c2c8825d9b12e7509499303b861c693ae2c57f9fcf6d1ab12fe8742ab1592da8`.
- Loader/reference runs exercised declaration-order versus caller-order options,
  defaults and global routing, passed and WithOptions behavior, comma/nested loads,
  registration and option clashes, contextual metadata restoration, versions/dates,
  aliases of resource end hooks, exact-EOF optional scans, and private-catcode hook
  input. Missing resources, unknown package options, pre-registration cycles,
  unprocessed options, loads inside handlers, and post-document loads failed cleanly.
  Cycles after `Provides...` reuse registered resources as the reference does.
- Primitive/reference documents cover scoped/global boolean setters, `\futurelet`,
  `\char`/`\chardef`, register aliases, signed/radix/internal integers, counters,
  roman/alphabetic forms, `\numexpr` precedence/parentheses/rounding, and combined
  multiplication/division. The native expression PDF is 606,990 bytes. Unsupported
  parent-counter resets fail instead of silently losing reset behavior.
- Token-register documents verified immutable copy snapshots, global allocation,
  scoped assignments, raw categories, deferred contents, literal parameters in
  expanded definitions, nested names/integer scanners, and `\expandafter` behavior.
  Three successful native PDFs are 607,850 / 606,917 / 605,629 bytes; semantic values
  match pdfLaTeX. The first document was rendered and visually inspected.
- Additional reference checks caught and corrected frozen active character tests
  in `\if`, group-local implicit `\csname` definitions, and explicitly undefined
  aliases. Conditional/case/skipping/closing-expansion values match the reference.
  Count literals/arithmetic enforce maximum magnitude 2,147,483,647. Deep mixed
  scanners return source errors; self/mutual token replay cycles stop at 4,096
  unproductive steps. Invalid/deep inputs preserve sentinel output files.
- Primitive messages and package messages share one cumulative 256-message budget.
  A mixed 257-message run reports 256 warnings in execution order, then errors;
  existing output remains intact. A warning before a later package error is retained
  with physical package locations and macro notes in CLI and WASM results.
- The unchanged installed `iftex.sty` (2024/12/12 v1.0g) executes from an explicit
  CLI include directory and as a WASM virtual file. The corrected probe document
  yields 608,664 bytes. pdfTeX/XeTeX/LuaTeX flags are false; `\ifetex` is true because
  the package detects `\numexpr`, without establishing complete e-TeX support.
  Its loaded/date queries and space-skipping `\@ifnextchar` work. Its native page
  was rendered and inspected. `amsgen.sty` stops explicitly at line 102 `\newdimen`;
  host-supplied upstream article stops at line 52 `\if@compatibility`.
- The WASM module has no imports. Actual TypeScript calls compile the custom
  class/package example and unchanged iftex to byte-identical native PDFs. Virtual
  package/version warnings carry paths, UTF-16 ranges, and expansion notes. Option
  clashes, package errors, excessive scanner depth, and integer overflow throw
  `ParseError`; the same instance subsequently compiles and renders math correctly.
  Returned PDF buffers remain unchanged across later calls.
- Framed LSP sessions verify class/package filename navigation, including nested
  packages following `\newif` declarations. An unsaved `presentation.sty` overlay
  changes the audience, produces `C0002` with package/kernel related locations,
  and appears in explicit PDF warnings. Closing restores the original PDF bytes
  and clears the warning. New token-register completion/hover is present.
  Declaration targets, let sources, and deferred macro conditionals no longer
  create phantom conditional nesting; actual conditional imports remain conservative.
  Brace/body lookup uses precomputed sorted spans. Owned verification PIDs 40660,
  40620, 36532, 10904, and 42876 exited cleanly; final stderr was empty. Session
  artifacts are under `target/manual-editor-kernel` and `target/kernel-editor-final`.
- Final formatting checks, strict workspace/all-targets Clippy, debug/release
  workspace builds, WASM build, and TypeScript compilation pass. The final WASM
  is 2,080,953 bytes with no imports. Nine final native documents compile, retaining
  the inspected example and existing math/project outputs; final WASM example/iftex
  byte identity, warning-note ranges, mixed-message budget, and post-error recovery
  were rechecked after rebuilding. No owned preview server or watcher remains.

Seven fresh release processes per workload, warm OS caches, Ryzen 9 3900X.
CLI total includes reading, font parsing, execution/layout, PDF serialization,
and synchronized output replacement; process wall additionally includes launch.
These are supported-workload observations, with no matched-quality engine speed claim.

| Workload | Pages / PDF bytes | Median execution/layout | PDF serialization | CLI total | Process wall |
| --- | --- | --- | --- | --- | --- |
| Custom class / nested packages | 1 / 619,246 | 2.665 ms | 0.580 ms | 8.178 ms | 17.165 ms |
| Existing multi-file article | 2 / 627,685 | 2.258 ms | 0.667 ms | 7.955 ms | 17.112 ms |
| 169,991-byte plain document | 48 / 1,770,024 | 19.779 ms | 7.000 ms | 35.048 ms | 44.282 ms |
| 3,873-byte macro equivalent | 48 / 1,770,024 | 17.852 ms | 6.967 ms | 32.715 ms | 42.032 ms |

Both 48-page PDFs retain their previously recorded byte identity and SHA-256
`3c6d3b2e0407cd023540feef6aa4e71f56faf9936360a8fd62beef32b7609a1c`.
Raw runs are in `target/kernel-performance.json`. The bootstrap currently executes
on each build; reusable format snapshots are future performance work.

## Measurement and conversion editor registry — 2026-10-13

- Added completion and hover descriptions for 31 implemented dimension/glue,
  token-conversion, protected-definition, and scoped execution-parameter commands.
  `\the` now documents dimension, glue, and math-glue expansion as well as
  integers and token registers. Box parameter descriptions explicitly state that
  full TeX overflow diagnostics and overfull marker rendering remain unsupported.
- Framed stdio sessions against the debug language server confirmed completion
  and hover documentation for all 31 names. A deferred macro catalog supplied
  real command tokens without executing probe commands; the final catalog and
  complete protocol transcript are in `target/manual-editor-dimensions`.
- The real `examples/kernel/main.tex` compiles through `latech.compile` to one
  page and 619,246 bytes. An unsaved `presentation.sty` overlay executes dimension
  and glue expressions and a protected definition, reporting `5.0pt`,
  `3.0pt plus 3.0fill`, and `\protected macro:->overlay` in a `C0002` warning.
  Diagnostics retain physical package locations and bootstrap expansion notes.
  Its one-page 619,233-byte PDF extracts the changed audience `editors`; the
  original PDF extracts `researchers`.
- Closing the unsaved package restores the exact baseline PDF bytes, with SHA-256
  `c2c8825d9b12e7509499303b861c693ae2c57f9fcf6d1ab12fe8742ab1592da8`.
  The package on disk remains unchanged. This session also exposes an existing
  raw-analysis limitation: `L0011` reports the valid cross-file `sec:results`
  label, although compiler execution resolves the included chapter and its
  reference. Registry improvements do not establish complete LaTeX/NFSS support.
- Owned LSP PIDs 43948 and 41948 exited normally with empty stderr. No new
  dependencies or written tests were added; verification scripts and protocol
  records remain transient under `target/`.

### Physical input handling in editor compilation

The new `\endlinechar` completion and hover describe its scoped 0..255 input
character range, suppression outside that range, and capture when a physical
line is read. A framed unsaved-document session compiled `^^61` with suppressed
line endings, then restored normal endings. The one-page, 605,899-byte PDF
extracts `Encoded a.Joinedtext.Restored spacing.`; the source file on disk remains
unchanged. Replacing `^^61` with `^^7f` produces compiler diagnostic `C0001` at
zero-based line 3, characters 8..12, covering all four physical source characters.
The failed compile preserves an existing output file. Restoring the valid buffer
reuses the same LSP process and produces byte-identical PDF output. The complete
session and extracted text are in `target/manual-editor-input`; owned PID 45804
exited normally with empty stderr. No written tests or dependencies were added.

## Exact measurements, physical input and native font rendering — 2026-10-13

- Dimension/glue execution uses integral scaled points, sparse scoped registers,
  aliases, arithmetic, physical/font units, infinite orders and e-TeX expressions
  and accessors. Final CLI reruns retain all 243 reference values without a
  difference: 49 baseline, 17 edges, 165 unit-rounding values, 12 accessors.
  Twenty-seven malformed/overflow fixture cases and deep nesting were checked
  manually; failed document output retains its sentinel. Transient evidence is
  in `target/manual-dimensions` and `target/manual-input`.
- Conversion/definition fixtures agree with pdfTeX for parameter numbering,
  protected/long flags, direct and nested expanded-definition behavior,
  unexpanded parameter markers, primitive/register meanings, escape characters
  and positive/negative globaldefs. Null control sequence string/detokenize output
  was corrected against the reference. Font unit state now restores before an
  immediately following assignment and supports global native style selection.
- Fourteen physical rewriting probes and ten endline probes were compared with
  pdfLaTeX: lowercase hexadecimal, legacy and repeated `^^`, rewritten control
  names, changed/suppressed superscript catcodes, comments/endlines, scoped
  `endlinechar`, same-line capture, trailing physical spaces and final lines
  without newline bytes. Rewritten tokens retain complete physical byte spans.
  Native messages print raw control scalars, whereas pdfTeX's log escapes them.
- The unchanged installed `iftex.sty`/`amsgen.sty` document compiles. Its executed
  helpers report `COMPUTE=1.05911pt;PRIMITIVE=\relax` and `HOOK=first second`
  in both engines. Its extracted PDF and rendered page were manually inspected.
  Standard upstream article reaches `size12.clo:54` and reports unsupported
  `@setfontsize`, with the actual macro definition/call locations. It is still
  not a complete standard-class or NFSS implementation.
- `examples/measurements` executes its own source package, dimensions/glue,
  hooks, protected replacement, token conversion, scoped font units and an l/c/r
  math array. The unchanged source also compiles with pdfLaTeX. Fixed register
  values and state selections agree; resident font metrics/styles and layout
  differ. Native positive paper registers determine a landscape A4 media box.
  The native PDF is one page/612,909 bytes, SHA-256
  `6c47ad330ea4e0efb99f81e76990506300f478b0ec87829a11216aadfd5e9e43`;
  its text, page image and edges were manually inspected. The WASM virtual-package
  compile produces identical bytes and located execution warnings. Array l/c/r
  alignment was inspected separately; unsupported specification/extra cells fail.
- All 2,731 bundled TrueType glyphs decode and rasterize natively, including
  composites, attachment points, affine offsets and inherited metrics. Points
  and contour flags were compared with unhinted FreeType. After weighted vertical
  coverage refinement, representative 96-ppem ink differences are 0.177–0.585%.
  Synthetic affine/attachment/metrics and malformed/cyclic font fixtures were
  inspected. X-height fallback uses actual quadratic extrema. Evidence is in
  `target/font-render`; TrueType hint programs are not executed.
- Twelve native math pixel cases cover fractions, scripts, radicals, matrices,
  stretching, bold/italic, rules, operators, phantoms, negative kern, empty
  expressions and translucent color. Their gallery was manually viewed. Eleven
  opaque cases have identical native/WASM RGBA bytes; a fresh accented glyph
  also matches. MathML/logical dimensions match the vector API. Fractional/tiny
  sizes, macro source maps, malformed API options, limits and same-instance
  recovery were checked. PNG CRC/Adler/stored-DEFLATE output decodes with Pillow.
- The runnable browser demo was checked through its actual controls for vector
  paths, native pixels, matrices/aligned equations and PDF compilation. The
  quadratic SVG contains 10 glyph definitions/14 uses and zero text elements;
  no font loading is needed. Its browser-created PDF extracts the expected text,
  and console errors are absent. Chrome was unavailable, so the in-app browser
  was used. A separate direct-file browser attempt was policy-blocked and was
  not bypassed. Owned HTTP preview PID 26316 and its process tree were stopped
  after verification; its browser tab was closed and server stderr was empty.
- Formatting, strict workspace/all-targets Clippy, debug/release builds, WASM and
  TypeScript builds pass. The WASM module has zero imports. No dependencies or
  written tests were added. LSP evidence/process cleanup is recorded above.

Seven fresh release processes per workload, warm OS caches. CLI total includes
font parsing, source execution/layout, PDF serialization and synchronized writes;
process wall also includes launch. These describe supported workloads, not a
matched-compatibility speed advantage. Raw runs: `target/runtime-performance.json`.

| Workload | PDF bytes | Median execution/layout | PDF serialization | CLI total | Process wall |
| --- | --- | --- | --- | --- | --- |
| Source class/packages | 619,246 | 3.296 ms | 0.717 ms | 10.034 ms | 21.179 ms |
| Measurement package | 612,909 | 1.967 ms | 0.560 ms | 8.073 ms | 19.012 ms |
| Existing multi-file article | 627,685 | 2.579 ms | 0.762 ms | 9.033 ms | 19.855 ms |
| Plain 48-page document | 1,770,024 | 26.049 ms | 7.825 ms | 43.968 ms | 56.153 ms |
| Macro 48-page equivalent | 1,770,024 | 22.140 ms | 7.698 ms | 39.452 ms | 50.108 ms |

Both 48-page PDFs remain byte-identical to each other and the earlier baseline,
SHA-256 `3c6d3b2e0407cd023540feef6aa4e71f56faf9936360a8fd62beef32b7609a1c`.

## Native font execution and restricted boxes — 2026-10-13

- The new std-only TFM reader matches 83,961 glyph/font-dimension values from
  pdfTeX across nine real fonts and nine sizes, including 1sp, the 128pt scaling
  boundary, and 2048pt minus 1sp. All 1,781 sampled CM, LM, NewTX and TeX Gyre
  metrics parse, covering 366,007 glyphs. Ten valid synthetic formats and 33
  malformed cases were inspected. Evidence: `target/manual-tfm`.
- Restricted h/v packing, box registers, intimate/global changes, copying,
  destructive extraction, running rules, glue, shifts, baseline spacing, text
  ligatures/kerns, spacefactor and box hooks match all 134 reported values from
  pdfLaTeX. Additional font probes match 34 primitive cases, 11 extra cases,
  nine word-break widths, 13 boundary widths, and 16 widths across the eight
  special ligature operations. Missing characters warn without adding glyph
  nodes, update spacefactor, suppress the prior right boundary and restart the
  next left boundary correctly. Frozen font identities survive redefinition and
  retain included-file/macro input origins. Evidence: `target/manual-boxes` and
  `target/manual-font-primitives`.
- Manual stress checks found a Windows debug stack overflow at excessive nested
  box execution. Active box construction still stops at 32 levels. Packed
  trees can reach 40 levels without raising that limit.
  Recursive hooks, oversized lists, repeated unpacking, shared-child painting
  expansion and dimension overflow reject cleanly. Compilation failures preserve
  existing sentinel outputs. Metrics-only TFM painting produces an explicit error
  instead of substituting the resident font. Evidence: `target/manual-box-paint`.
- Eight rule/glue/shift/vbox/vtop PDF geometry fixtures were compared with pdfTeX,
  accounting for its thin-rule strokes as well as rectangles. All 24 shape counts
  agree; the largest relative-coordinate difference is 0.00082 PDF points, within
  the reference's three-decimal serialization. This is a geometry check, not a
  claim that paragraph layout or font metrics match the reference.
- `examples/boxes` executes `boxframes.sty` and renders frames, stretched glue,
  nested vertical lists, shifted children, empty boxes, struts, copied/destructive
  registers, hooks and scoped resident-font sizes. Its one-page 631,412-byte PDF
  was extracted and rendered with Poppler, and the image manually inspected.
  Native/WASM bytes are identical, SHA-256
  `8f2d6c3cd812611c08de7a6b0956f7d941d2787ec78df0a29342dc7b6374d748`.
  Embedded `/FontFile2` is confirmed; the WASM module has zero imports. The same
  WASM instance recovers after a malformed TFM, whose source map includes the
  loaded binary dependency even though parsing fails.
- A virtual source package loads its relative CMR10 TFM and reports measured
  box/font values. Native and WASM PDFs are identical: 606,150 bytes, SHA-256
  `115fd1497e62a66da414bbb4666c11edf28fe6e30c04d47c7d3bd0ac9247072a`.
  Binary source metadata identifies the package load range and 1,296-byte font.
  Ten malformed ABI shapes/counts and TS invalid arrays/path/size options fail
  cleanly. CLI/LSP reject overwriting the loaded TFM. A watched corrupt font
  produces a located compiler diagnostic; restoring it recovers identical output.
  Evidence: `target/manual-binary`; owned LSP PIDs 42656 and final-rerun 49516
  exited normally with empty stderr.
- Raw editor bindings distinguish literal font selectors and box registers in
  hover/completion/symbols while preserving lexical scopes and UTF-16 ranges.
  Framed LSP sessions verified 343 completion entries across 15 prefixes,
  definitions/restoration after a non-BMP character, references, four-edit box
  rename, comment/verbatim suppression, unresolved dynamic font names, and inert
  box-hook templates with retained structural linting. Owned PIDs 49068 and
  43532 exited normally. Evidence: `target/manual-font-box-editor`.
- Installed `iftex.sty`/`amsgen.sty` continue compiling the exercised document,
  including exact `COMPUTE=1.05911pt` and token-hook output. Standard upstream
  article still stops at `size11.clo:54`, `\@setfontsize`. NFSS, full upstream
  kernel initialization, unrestricted modes/output, and external-font visual
  painting remain unfinished.
- Formatting, strict workspace/all-targets Clippy, debug/release builds, WASM and
  TypeScript builds pass. No dependencies or written tests were added. Only
  transient CLI/protocol/reference inputs and verification records live under
  ignored `target/`.

Seven fresh release processes per supported workload, warm OS caches. Raw runs:
`target/font-box-performance.json`. No matched-compatibility engine speed claim
is established. The box document's median execution/layout is 4.820 ms, PDF
serialization 0.677 ms, CLI total 11.381 ms, process wall 22.129 ms. The plain
48-page document is 27.512 / 7.151 / 43.232 / 54.993 ms respectively; its macro
equivalent is 23.267 / 7.232 / 39.640 / 51.005 ms. Both retain the earlier PDF hash.
The measurement PDF now uses 612,880 bytes: the PDF font map excludes an unpainted
nonbreaking-space placeholder. Extracted text and all glyph/rule positions remain
unchanged; source package and multi-file document hashes also remain unchanged.

## Initialization, character tables, and streams (2026-10-13)

All checks here are manual CLI/reference/protocol sessions, with transient inputs
and records in ignored `target/`. No dependencies or written tests were added.

- Classic character-table defaults, case conversion, aliases, and scope restoration
  match 1,055 pdfTeX observations. Malformed table assignments fail cleanly.
  The painter rejects encoded math-font identities and relevant altered math/delimiter
  codes; 52 painting checks cover direct math, arguments, labels, titles and tables.
  Harmless table assignments preserve their reference PDF/PNG bytes.
- INITEX starts without the native bootstrap, with genuine initial catcodes and
  zeroed font measurements. Typed format parameters match 87 initial stored-value
  observations, nine alias/scope/arithmetic observations, and four SP-exact box
  parameter observations. Additional e-TeX tracing parameter state is present;
  complete tracing output and magnification are not implemented.
- Numbered streams match 16 read observations and five physical input-line values.
  Immediate parameter/control writes, empty/EOF reads, quoted filenames, staged
  write/read visibility, and failure output preservation were checked. Deferred
  writes, terminal reads, shell writes, malformed UTF-8, and input overwrites fail
  explicitly. At this checkpoint generated-file input and full auxiliary
  rewrite/multipass remained open.
- Twenty EOF/forced-EOF observations match pdfTeX, including the global endinput
  request consumed by a nested file, suppression on job termination, exclusion of
  numbered reads, and hook completion of delimited arguments. Hook errors preserve
  definition/EOF invocation notes; nesting and token budgets fail explicitly.
- Expanded-list checks cover 13 observations, ten final-brace macro delimiter
  observations, 12 ifcsname/ifdefined observations, and 11 live-list observations.
  Live expanded scanning correctly consumes braces used by string/meaning/ifdefined
  operands and permits conditionals crossing the list's closing brace. Writes first
  capture raw tokens and expand their saved list, following TeX's separate semantics.
  A doubled parameter prefix is rejected, matching the reference.
  Five alias identity/rebinding/string observations and an alias-containing write
  also match: unexpandable control tokens remain controls in saved lists, and
  expandafter preserves them before running the first token.
- Conditional comparisons match 21 observations: stack insertion before operand
  expansion, pending-delimiter frozen relax, live child conditionals, case selection,
  undefined names in skipped branches, public relax redefinition, and frozen-token
  definition protection. Evidence: `target/manual-conditionals`.
- Forty printer token checks and three written files match pdfTeX exactly. String
  and detokenize retain raw control characters; macro meaning renders literal
  nonprintables but keeps control-name escape prefixes raw. INITEX byte printing,
  including escapechar 255 and newlinechar zero, matches the reference files.
- Real string/file utilities match ASCII control, protected/noexpand, parameter,
  token-register, nested/alias, filename quote and missing-file cases. Metadata-only
  native queries handle 32 MiB+5 bytes without loading content. Virtual and native
  source snapshots retain raw UTF-8 byte sizes and tracked metadata origins.
- The unchanged installed latex.ltx now enters expl3.ltx and expl3-code.tex. The
  checkpoint failure was expl3-code.tex:3737, where a generated quark control appeared
  in a csname name. Full upstream initialization/format dumping is not complete.
  No kernel source was patched or replaced to reach that point.
- `examples/execution` compiles to a manually rendered and inspected one-page PDF,
  615,609 bytes, SHA-256
  `68d44e7f593dbe7dd4892dc7bdd00c88a84ce4dece549aa60a9e680aa4e9ecec`.
  The same main/package/chapter sources compile with pdfLaTeX; the five checked
  semantic phrases and the generated 77-byte journal match. Reference setup only
  overrides the configurable journal path to its output directory.
- Native/WASM PDFs and journals are byte-identical. Framed LSP sessions cover
  read-only background compilation, successful generated output, failure/collision
  preservation, unsaved package and UTF-8 snapshot metadata, source frames,
  large-file metadata, and seven new completion/hover entries. No owned server is
  left running. Evidence: `target/manual-execution/frontend`.
  The final framed LSP PID 57644 exited cleanly; an additional rendered
  alias/rebinding/brace/string document and its journal match native/WASM too.
- A malformed local article class and a directory named article.cls now report
  provider errors and preserve the existing PDF; only a genuinely missing class
  can use the native fallback. Evidence: `target/manual-class-error`.
- Final formatting, strict workspace/all-targets Clippy, native debug/release,
  WASM, and TypeScript builds pass.

Seven fresh release processes per supported workload, warm OS caches, are recorded
in `target/initialization-performance.json`. All six earlier corpus PDF hashes
remain unchanged. The new execution example's median execution/layout is 2.797 ms,
PDF serialization 0.587 ms, CLI total 11.129 ms, and process wall 22.903 ms. The
plain 48-page workload is 30.761 / 7.633 / 47.739 / 59.759 ms respectively; its macro
equivalent is 26.632 / 7.535 / 43.558 / 56.413 ms. These are supported-workload
measurements, with no matched-compatibility engine speed claim.

## Expansion and real kernel construction (2026-10-13)

Manual CLI, pdfTeX/pdfLaTeX reference, source-arena and frontend sessions use
transient inputs and records in ignored `target/`. No dependencies or written
tests were added.

- Delimited arguments match 17 reference observations, including overlapping
  suffixes, literal paragraph delimiters, abandoned partial delimiters, final
  hash/brace delimiters, long paragraphs and paragraph aliases. Backtick integer
  lookahead now expands a following spacer macro; the representative value is
  `88Y`, matching pdfTeX.
- `\unless` matches 42 positive/rejection observations. Noexpand's transient
  relax257 meaning, active/undefined controls, let/futurelet snapshots, operand
  contexts, aliases, back-input and definition timing match 55 observations.
  The initial shorthand/font binding counterexamples and expression back-input
  probes also match. Records: `target/manual-unless`, `target/manual-noexpand`.
- Closed staged outputs execute through `\input`. Reopening a rewritten path
  retains separate immutable snapshots and earlier macro/layout origins. Five
  reference messages and final generated bytes match; collisions, live output
  rejection, cycle/depth/source limits, and failure preservation were checked.
  Compiler, WASM and LSP serialize executed snapshots with role `generated`.
- Scoped `\errhelp` prints literal unexpanded help with located notes. Seven
  storage/scope/alias/global/clear cases match reference values. Raw editor
  token-list templates retain undefined controls without executing them.
- Escaped category-space symbols retain their actual character identity.
  The direct INITEX comparison distinguishes `\~`, `\!` and `\ ` while
  preserving skip-blanks behavior. This fixes the real expl3 group failure at
  source line 39105 without changing upstream code.
- `\currentgrouplevel` matches 28 observations through number/the/numexpr,
  mixed grouping, aliases and restricted hbox/vbox/vtop hooks; four write or
  arithmetic-target attempts reject. INITEX mode conditionals match 23
  observations, including nesting, aliases, unless, expandafter, skipped text
  and noexpand. Complete unrestricted paragraph/math modes remain unfinished.
- Six INITEX format token parameters match ten storage observations and six
  output-copy observations. Fresh nonempty output lists have TeX's wrapper
  braces; copies do not wrap again. Literal bodies, aliases, user-register
  rebinding, local/global restoration, empty values and indexed-register
  independence match. Article jobs reject these unfinished mode hooks and
  preserve existing output. Message printing matches 13 observations plus an
  errmessage payload, including parameter doubling, control spacing,
  escapechar and nonprintable ASCII. Records: `target/manual-format-tokens`.
- Large expl3 font-backed arrays execute: sixteen manual outcomes cover
  65,536-entry arrays, zero-fill, last-font extension, per-font and aggregate
  caps, and failure preservation. Windows null-device size/open/read/input
  probes match reference behavior for real DOS aliases; extensions and
  verbatim names remain ordinary probes. Null output fails explicitly.
- Scanner delivery counts as progress, so 10,000 executed assignments complete;
  pure expansion loops still hit 4,096 and executed loops hit finite fuel.
  Explicit small/invalid fuel options fail cleanly. Diagnostic loops hit the
  documented 256-message document or 4,096-message INITEX cap.
- Initialization shares immutable source contexts and safe completed self tail
  contexts. Twenty-two arena/reference/guard checks preserve backward edges,
  captured nodes and saved origins; document tracing remains separate. A
  10,000-iteration helper loop uses two initialization contexts rather than
  20,000 document entries with identical 240,082 steps and output. Both profiles
  reject at exactly one million allocated entries. Records:
  `target/manual-provenance`.
- First-save scoping matches 54 values in 19 reference fixtures plus a native
  Unicode category extension. A matched 1,500-append local edef workload consumes
  1,164,865 steps and four immutable contexts in both builds; sampled peak
  working set is 43,761,664 bytes before and 5,722,112 after. This measures
  retention on that workload, not full compiler speed.

The first full-data run executes unchanged installed `latex.ltx`, `expl3.ltx`
and `expl3-code.tex` with real Unicode 17 data and CMR TFM inputs. It finishes
all five Unicode construction passes, completes expl3, resumes the kernel and
reaches `latex.ltx:9069` (`\everypar`). That release run consumes 463,421,065
steps, takes 76.245 seconds and has sampled peak working set 741,765,120 bytes;
PID 76884 exits with the explicit unsupported-output error. The later scoping
storage improvement is not included in that measurement. A smaller diagnostic
UnicodeData fixture reaches line 14163 (`\afterassignment` in `\fontsize`);
the reduced data fixture is not a full compatibility result. No installed
kernel source or engine identity was changed. Format dumping/loading, full
NFSS, unrestricted output, arbitrary packages and production readiness remain
open gates.

`examples/expansion` produces a visually inspected one-page PDF, 615,838 bytes,
SHA-256 `a20d62dcc657d4997375e8fa90853ea1709422f8baed9432b230a4dedb8face7`.
Eight semantic phrases, `88Y`, and final generated bytes match the same real
pdfLaTeX document. The embedded TrueType font is present. Native/WASM PDF and
generated bytes match, with both snapshots retaining separate origins. Framed
LSP sessions cover unsaved package execution, read-only background compilation,
successful publication, error/collision preservation, help/source metadata and
completion/hover. PID 40296 exits cleanly with empty stderr. Records:
`target/manual-expansion`.

## Kernel dump boundary, splitting and marks (2026-10-15 checkpoint)

All verification below uses actual CLI inputs, reference engines, framed editor
sessions and PDF extraction/rendering. Transient inputs and evidence remain under
ignored `target/`; no written tests or third-party dependencies were added.

- Assignment/group callbacks execute at real primitive boundaries. Thirty-one
  group-level/callback observations match pdfTeX. Native compound helpers and
  paragraph/math entry reject pending callbacks when they cannot reproduce the
  intermediate LaTeX assignments; failures retain the pending token's physical
  source note and preserve existing outputs. Records:
  `target/manual-group-level/callbacks-summary.json` and the frontend records below.
- Encoded `\mathaccent`, `\delimiter` and `\radical` identities match 45 reference
  observations through meaning/string, saved definitions, aliases and rebinding.
  Six execution probes fail explicitly with source traces and output preservation;
  this establishes token identity, not encoded math-list rendering. Seventeen
  interaction-mode observations match, including global scope and callbacks;
  the headless runtime still fails on errors without terminal recovery or print
  suppression. Records: `target/manual-math-primitive-identities` and
  `target/manual-interaction`.
- Windows input lookup converts inherited canonical verbatim roots into ordinary
  paths before joining requested names. Manual text/binary/overlay/collision
  probes verify Win32 final-space/dot behavior while explicit verbatim requests
  retain their distinct meaning. The grouped trailing-space filename fixture now
  loads the intended source. Records: `target/manual-host-verify` and
  `target/manual-input-name-probe`.
- Vertical splitting matches 203 scaled-point observations across 55 reference
  fixtures: glue/kern/penalty break selection, forced and forbidden breaks,
  stretch/shrink, depth limits, top pruning, register scope, callbacks and void
  boxes. Nineteen additional mark-traversal fixtures and 15 malformed/resource
  boundary cases were checked. Infinite shrink and unfinished outer page
  penalties fail explicitly. Native dimension guards can reject values that
  pdfTeX permits; the boundary cases do not claim identical error policy.
  Records: `target/manual-vsplit`.
- Classic and classed marks match 24 reference messages and nine invalid cases;
  two additional probes confirm intentional unfinished page-mark errors.
  Expanded capture, protected/noexpanded replay after rebinding, split first/bottom
  selection, class zero, nested lists and split resets retain source identities.
  The mark-bearing rendered document was visually inspected. Records:
  `target/manual-marks`.
- INITEX pattern/exception loading passes 20 positive and 19 negative/edge
  reference fixtures. The unchanged English pattern file produces 4,447 nonzero
  patterns, 7,113 trie nodes and 14 exceptions; 32 real words match pdfTeX's
  hyphenation positions. UTF-8 offsets and winning-definition origins were checked.
  Article paragraphs do not consume these tables yet. Records:
  `target/manual-hyphenation`.

The latest full-data initialization run executes unchanged installed `latex.ltx`,
all of expl3, real Unicode 17 data, font/NFSS definition and preload sources,
English patterns and the actual upstream first-aid file. It reaches the kernel's
terminating `latex.ltx:22466` (`\dump`). The Rust process consumes 468,660,376 raw
token steps and 331,085 provenance entries, takes 63,781.5356 ms and has sampled
peak working set 94,990,336 bytes. PID 70044 exits 1 with the explicit
`native format serialization is not implemented yet` diagnostic; no format is
emitted. The exact arguments and logs are retained in
`target/manual-initialization/release-kernel512-review.json` and its matching logs.
This supersedes the earlier line-9069 progress point above. The configured roots
omit Babel, so genuine upstream fallback selects English `hyphen.ltx`/`hyphen.tex`
rather than the stock multilingual `hyphen.cfg` path. It is not a complete stock
TeX Live format or a full upstream document compatibility result.

`examples/splitting` produces a visually inspected one-page PDF of 622,923 bytes,
SHA-256 `50f5abdee486225d5d88c8c9b2d8233068eca647915e6416789eb6c7820b05c3`.
The latest unchanged example/package sources also compile with pdfLaTeX. Nine
semantic phrases match, each of the three rows appears twice, and extracted state
agrees on the remaining 10 pt height, one box-construction hook, restored value 7
and top-level group zero. Native output embeds a 603,444-byte CID TrueType font
with a Unicode map. Record: `target/manual-splitting/checkpoint-review.json`.

The final combined native/WASM/frontend fixture produces a visually inspected
two-page, 626,646-byte PDF, SHA-256
`f321d8d2f11a55ad50a7c0b6b5132e1075639493423b27d4c9d31d92c61b608c`.
Native/WASM PDF and generated-journal bytes match, with no WASM imports. Seventeen
visible phrases, both immutable generated-source snapshots, seven literal package
origins, and the embedded font were checked. Eleven native and eleven framed LSP
failure cases preserve existing PDF/generated outputs. Eighteen LSP read-only,
overlay, publication and preservation flags pass; 25 completion/hover families
describe the actual execution limits. Raw mark/pattern templates produce no
scanner diagnostics; the separate execution diagnostic correctly rejects an
unfinished outer page mark. LSP PID 8116 shuts down normally with exit 0 and empty
stderr, and is independently confirmed absent. Records:
`target/manual-group-level/frontend/review.json` and the matching session records.

Formatting, strict workspace/all-targets Clippy, native debug/release builds, WASM
and TypeScript builds pass at this checkpoint. The WASM binary is 2,563,146 bytes;
the lockfile remains unchanged. Full formats, upstream class/document execution,
unrestricted paragraph/page/output machines, complete NFSS painting and production
compatibility remain open gates.

Seven fresh release processes per workload with warm OS caches are recorded in
`target/kernel-boundary-performance.json`. All nine PDF hashes match their retained
outputs, including all eight earlier corpus entries. Median execution/layout,
PDF serialization, CLI total and process wall times in milliseconds are:

| Supported workload | Layout | PDF | CLI | Wall |
| --- | ---: | ---: | ---: | ---: |
| Source packages | 3.385 | 0.567 | 9.652 | 19.857 |
| Measurements | 2.335 | 0.473 | 8.062 | 17.473 |
| Multi-file | 2.901 | 0.665 | 9.011 | 18.526 |
| Plain 48 pages | 33.131 | 7.463 | 50.238 | 61.099 |
| Macro 48 pages | 28.743 | 7.420 | 45.028 | 55.476 |
| Restricted boxes | 4.712 | 0.646 | 10.713 | 19.857 |
| Source execution | 2.898 | 0.511 | 10.840 | 20.475 |
| Expansion/generated sources | 2.617 | 0.528 | 10.106 | 19.285 |
| Splitting/delayed tokens | 3.546 | 0.532 | 8.926 | 18.184 |

These absolute supported-workload measurements do not establish an engine
speedup or a matched-compatibility comparison with existing TeX engines.

## Captured kernel formats and fresh jobs (2026-10-15)

The unchanged installed kernel now completes an explicitly enabled `\dump`,
captures its state as a Rust `TexFormat`, and starts a separate source-format job.
The real saved `\everyjob` executes the LaTeX2e `<2025-11-01>` and expl3
`<2026-03-20>` startup paths; a job queries format name/version, fresh job name
and interaction mode, then terminates through the kernel's saved primitive end.
This succeeds with exit 0. It consumes 468,660,373 initialization raw tokens,
331,085 initialization provenance entries and 5,179 new-job raw tokens. The
configured English fallback retains 4,447 nonzero patterns, 7,113 trie nodes and
14 exceptions. PID 47332 exits normally; the complete two-phase release command
takes 56,700.4085 ms. Exact arguments and logs are recorded in
`target/manual-format-kernel/after-metadata-review.json` and matching logs.
This supersedes the prior milestone's dump rejection for explicitly enabled
in-memory capture. Ordinary `initex` still rejects disk format serialization.
The Babel/multilingual limitation described above remains unchanged.

A subsequent job executes unchanged standard `article.cls`, its `size11.clo`
option file and NFSS setup through `article.cls:640`. There `\onecolumn` calls
`\clearpage`/`\newpage`/`\vfil`; the vertical fill fails explicitly because the
unrestricted page builder is unfinished. PID 48512 exits 1 and is stopped.
This is progress beyond the native bootstrap's earlier `\@setfontsize` boundary,
not a successful standard-class load or rendered upstream document. Record:
`target/manual-format-kernel/after-article-review.json` and matching logs.

A separate real-kernel preamble job succeeds with an independently authored
`kernelprobe.cls` loaded by actual `\documentclass[wide,flag]`. The genuine kernel
executes `\DeclareOption`, `\ExecuteOptions`, `\ProcessOptions` and
`\AtEndOfClass`. It then loads unchanged installed `iftex.sty`, `keyval.sty`,
`amsgen.sty`, `xparse.sty`, `expl3.sty` and `l3backend-dvips.def` from configured
roots. Three actual messages match the same pdfLaTeX fixture after line-wrap
normalization: selected class flag/end hook, width 123 pt, exact key value,
e-TeX capability/helper selection/package metadata, and xparse default
`[fallback:body]` versus optional `[chosen:body]`. The xparse body assigns a
macro in the preamble. No unexpected control tokens remain beyond paragraph
tokens. PID 42792 exits 0 and is stopped; initialization consumes 468,660,373 raw
tokens and the restored job 749,765, taking 54,933.4433 ms for the complete
two-phase command. Record: `target/manual-format-kernel/packages-review.json`
with matching `with-backend-packages` logs and reference `packages.log`.
This establishes class/package source execution and the exercised preamble
macros. It generates no pages and exercises no backend graphics operations;
standard article and complete package compatibility remain unfinished.

- The isolated format-state driver passes 122 manual checks. Thirty-four
  messages match genuine pdfTeX INITEX dump/restored jobs, with host clocks
  normalized because the native fixture supplies explicit civil dates.
  Checks cover scoped/protected/delimited macros and aliases, active catcodes,
  counts/tokens/dimensions/glue/character tables, font identities and independent
  mutable font parameters, saved boxes and split marks, hyphenation, interaction
  mode, and retained old-definition/new-call source origins. Each independent
  job begins with fresh streams, callbacks, split results and execution state;
  source/provider roots and clocks belong to the new job. `\everyjob` runs once
  after first-line preparation. Source-budget/capture-boundary failures and
  rejection of article/native fallback paths are explicit. Records:
  `target/manual-format-state/review.json` and matching driver/reference logs.
- Seven real `run-format` CLI cases pass: successful saved definitions plus
  job-local/shared/generated inputs, new-job failure, unsupported initialization
  output, missing dump, independent initialization/job token budgets and ordinary
  INITEX dump rejection. All failing cases preserve existing output bytes.
  Initialization outputs remain staged until the whole command succeeds.
  Record: `target/manual-run-format/review.json`.
- Creation-date aliases, let/edef/noexpand behavior and freeze across TeX clock
  assignments match the applicable pdfTeX semantics. Native creation timestamps
  use actual UTC seconds and `Z`; the reference reports its local timezone.
  Provider dates preserve known civil minute precision without inventing seconds
  or a timezone. Expanded timestamp characters are all Other-category tokens.
  Two independently restored jobs capture different provider dates in their
  startup hooks. Read-only shell capability queries return `[0][0][5]` through
  number/the/arithmetic; assignments and arithmetic targets reject. Records:
  `target/manual-runtime-date/review.json`, native/reference logs and API driver.
- The portable `examples/format/init.tex` and `main.tex` run successfully without
  external font files: 155 initialization and 213 new-job raw tokens. Saved
  macros, a count incremented by `\everyjob`, a dimension and a stored rule box
  survive restoration. Native PDF generation continues to use its existing
  independently authored bootstrap; this example prints executed tokens.

`SourceMap.main_source` now locates the appended new main source while retaining
saved spans and control/expansion IDs. Compiler/editor JSON carries `mainSource`,
so consumers do not assume the first stored source belongs to the current job.
In-memory restoration retains source-profile catcodes and disables native input
fallbacks. It does not implement a persistent `.fmt` codec or unrestricted
upstream page/PDF execution, and does not establish complete class/package or
production compatibility.

Formatting, strict workspace/all-targets Clippy and native debug/release builds
pass after these changes.
The WASM/TypeScript build passes with a 2,567,386-byte WASM binary. The final
native/WASM/framed-LSP rerun retains the prior two-page PDF hash and generated
journal bytes. All 17 visible phrases, 14 literal package origins, both generated
snapshots and the embedded font remain correct. Eleven guard cases per frontend
and the read-only/overlay/output-preservation checks pass. JSON `mainSource` is
zero for these ordinary native-bootstrap jobs. Completion/hover now covers 29
families, including the four metadata names. Both pages are visually inspected
again without clipping or overlap. LSP PID 43024 exits 0 with empty stderr and is
independently confirmed absent. Record:
`target/manual-group-level/frontend/format-runtime-review.json`.
No dependencies or written tests were added.

The final format-state driver rerun still passes all 122 checks and 34 reference
messages after the metadata changes. Final workspace formatting, strict
workspace/all-target Clippy, debug and release builds pass. A further seven
fresh release-process runs for each of the nine supported PDF workloads retain
all nine prior PDF hashes. The current observations are recorded in
`target/kernel-boundary-performance.json`; they are stability measurements for
the named native bootstrap workloads, without an engine speedup claim or a
comparison against full upstream document compilation.

## Source vertical pages and standard article setup (2026-10-15)

Source profiles now execute vertical contribution/page building, output routines,
deferred file nodes and semantic shipout. This supersedes the earlier standard
article line-640 failure: the unchanged installed `article.cls` and `size11.clo`
now complete their class/NFSS preamble through the real kernel, including
`\onecolumn`/`\clearpage`. The actual message matches pdfLaTeX after line-wrap
normalization: standard article `2025/01/22 v1.4n`, current font
`cmr10 at 10.95pt`, text width `360.0pt` and paper width `597.50787pt`.
PID 54572 exits 0 and is stopped. The full command consumes 468,660,373
initialization raw tokens, 331,085 initialization provenance entries and 212,652
restored-job raw tokens, taking 54,171.9394 ms for both phases. Record:
`target/manual-format-kernel/page-article-review.json`, matching native logs and
reference `article.log`. No upstream source was modified. This fixture ends in
the preamble: it verifies neither `\begin{document}`/body construction nor PDF
painting, and the reference produces no pages.

The combined unchanged article-plus-package preamble also succeeds. It loads
`iftex`, `keyval`, `amsgen` and `xparse` through the real kernel, then checks
xparse default/optional arguments, the exact key value and article font/dimensions
in the same restored job. Both observation payloads match the pdfLaTeX reference;
there are no unexpected control tokens. PID 64384 exits 0 and is stopped. The
complete run takes 48,576.1132 ms, consuming 468,660,373 initialization and
851,625 job raw tokens, with one generated text file and zero semantic shipped
pages. Record: `target/manual-format-kernel/page-class-packages-review.json`.
It remains a preamble fixture, with no body or painted source-profile PDF.

A separate unchanged standard article document loads the same packages, enters
`\begin{document}`, adds a rule and reaches the first-page backend hook during
`\end{document}`. It fails explicitly on `\__kernel_backend_literal:e` in a
restricted box; `l3backend-dvips.def:46` aliases that command to the missing
`\special` primitive. Source notes retain the backend and real kernel shipout
hook chain. PID 52092 exits 1 and is stopped after 37,459.0846 ms. Record:
`target/manual-format-kernel/page-article-body-fresh-review.json` and matching
logs. This fresh native attempt follows a separate collision probe in which an
existing reference `.aux` was correctly protected as an input; that earlier guard
does not establish a body-execution failure. The backend hook was not bypassed.
No completed semantic source page or painted PDF is claimed for this document.

The from-scratch page-break implementation matches 22 pdfTeX reference cases
covering 39 pages; nine additional edge/resource probes pass. These cover
scaled-point page geometry, integer badness/cost selection and latest ties,
forced/forbidden penalties, finite/infinite stretch, depth handling, first-box
specification freezing, delayed contribution processing, held-over material,
trailing kerns, empty/mark-only lists, invalid glue and explicit work/node limits.
Records: `target/manual-page-break/review.json` and `edges-review.json`.

The full source-page runtime matrix passes all 34 cases: 27 valid cases produce
38 semantic shipped pages and 67 matching reference messages; seven invalid
cases match their expected diagnostic families. All 121 retained source locations
resolve to the correct immutable snapshots. The matrix exercises output mode and
group/callback order, first-page settings, held-over contributions, box 255,
page dimensions and marks, direct/default shipout, dead cycles, tail operations,
end aliases/redefinition and write-expansion mode restoration. Record:
`target/manual-page-runtime/review.json` and its native/reference sessions.

Fourteen dedicated last-node/last-item cases match e-TeX reference execution,
including 44 observations and 14 page geometries.
They cover empty and mode-zero results, the implemented node-type codes,
discarded outer nodes, boxes/output groups, buffered character tails (`0`) and
completed `fi`/`ffi` ligatures (`7`). During word scanning, last-penalty/kern/skip
return zero without prematurely flushing the word. Record:
`target/manual-lastnodetype/review.json`. The format-state driver is also rerun
after the page changes: all 122 checks and 34 reference messages still pass.

Deferred-output verification passes 19 reference cases and five bounds probes.
File sets and bytes match pdfTeX, including active/protected/aliased tokens,
late binding, captured filenames/stream indices, repeated/copied/nested boxes,
discarded nodes, close/reopen order, token-register writes and located errors.
Immediate and deferred write rescanning both use mode zero; mode/inner and
last-penalty/kern/skip observations match, previous-depth/spacefactor queries
reject in that context, and the surrounding output mode is restored afterward.
Raw/expanded token limits, guarded output failures and literal protected output
are checked. Records: `target/manual-deferred-output/review.json` and
`bounds-review.json`.

The runnable `examples/format/pages.tex` produces two semantic pages with the
portable initialization file. Three output/state messages and the deferred write
match e-TeX reference execution exactly, including mark values, 10 pt page
height, 1 pt depth, output penalties, empty-list `\lastnodetype=-1` and reset
dead cycles. A separate CLI probe confirms ordinary `initex` rejects shipped
pages at the explicit missing-PDF boundary and preserves a prior output sentinel.
Record: `target/manual-page-execution/cli-review.json`.

The runtime preserves genuine build triggers instead of pumping after every node.
Selected pages enter box 255; output groups run in internal vertical mode with
normal-paragraph parameter resets, group/callback restoration and retained source
origins. Classed page marks follow shipped contents. Deferred open/write/close
nodes retain order through nested/copied boxes and expand saved write tokens at
shipout; write rescanning uses mode zero. Shipout returns immutable semantic
pages, and end flushing retains the original stop token. Missing box consumption,
unbalanced routines, dead cycles, unsupported modes and resource limits remain
explicit errors.

The CLI now distinguishes semantic source-page execution from PDF publication:
`run-format` reports shipouts and executed tokens without writing source-profile
PDF pages; ordinary `initex` fails before publishing staged files if page material
would be discarded. The native article PDF pipeline remains separate. Full
paragraph/math lists, insertions, backend graphics, arbitrary TFM-face painting
and source-page PDF integration remain unfinished. This milestone establishes
vertical-page/output execution and standard-class setup, not a complete
unrestricted TeX engine or production LaTeX compatibility.

Final formatting, strict workspace/all-targets Clippy, native debug/release and
WASM/TypeScript builds pass after the buffered-word query correction. The final
WASM binary is 2,620,309 bytes. The page-runtime matrix is rerun with all 34 cases
passing, and the format-state rerun retains all 122 checks/34 reference messages.
No new dependencies or written tests were added.

The final native/WASM/framed-LSP session retains the same two-page, 626,646-byte
PDF hash and generated journal bytes. The 603,444-byte embedded font, immutable
generated snapshots and literal package origins remain intact; ordinary jobs
report `mainSource=0`. All 47 completion/hover families and 18 source-profile
page-command boundaries are checked, along with eleven preservation/guard cases
per frontend and unsaved/read-only behavior. Both rendered pages are inspected
again without clipping or overlap. LSP PID 63492 exits 0 with empty stderr and is
confirmed absent. Record:
`target/manual-group-level/frontend/format-runtime-review.json`.
All owned manual verification processes have exited.

Seven fresh release processes for each of the nine supported native PDF workloads
retain all prior hashes in the final `target/kernel-boundary-performance.json`.
The plain 48-page median CLI total is 51.838 ms with process wall 62.876 ms; its
macro equivalent is 49.052 ms with process wall 63.431 ms. These are absolute
warm-cache measurements of the named native-bootstrap workloads, with no claimed
speedup or matched-compatibility comparison against full TeX engines.

## Local conformance corpus and source shipout checkpoint, 2026-10-15

The user's request for a durable suite supersedes the earlier manual-only test
policy. Regression tests and pinned upstream inputs are now maintained locally.
No GitHub Actions workflow, schedule or run was created. No production dependency
was added, and Cargo.lock retains SHA-256
`fe149bbafaf8054a8600ced461e58595761f74826faf9afc9070d91ddf940192`.

The pinned catalog contains 1,961 upstream entries: 1,702 LaTeX2e, 242 LaTeX3,
12 l3build and five TeX Live protocol entries. Each retains its revision,
input/baseline hashes, configuration provenance and license notices. The actual
four cached checkouts pass offline pin/cleanliness verification. Fetching is
explicit and never executes upstream build scripts. TRIP/e-TRIP remain complete
protocols awaiting adapters; a file inventory is not a compatibility result.

The final `full-pinned-final` run selects all 1,976 catalog/local cases and reports
11 compatibility PASS, three expected-rejection REJECTED, two UNSUPPORTED and
1,960 UNADAPTED, with no FAIL/ERROR/timeouts. Its strict exit 1 is expected. The
adapted unchanged upstream pdfTeX `expanded.tex` exposes missing diagnostic
execution; the other unsupported contract detects residual source-format text.
The 15-case local/reference/render run also passes all eleven positive and three
rejection contracts, preserving the one deliberate residual-token gap. Native
example contracts have bounded declared observations, sometimes only heading
text and embedding; they do not establish full math/layout compatibility.
Evidence: `target/conformance/runs/full-pinned-final/report.json` and
`target/conformance/runs/managed-final-local/report.json`.

All 24 runner-verifier checks pass. Independent review reproduced and fixed
false passes from nonzero/empty transcripts, adapter provenance replacement and
missing catalogs; malformed PDFs now fail per case. Windows child execution is
gated until assignment to a private job object; POSIX children use an owned
process group. Owned descendants are cleaned up even after a parent exits.
Reference/render stages enforce their own limits, and missing explicitly needed
tools never become passes. Reports expose inventory versus actual selection.

All 15 Rust integration tests pass: six Type1 program checks, five managed-output
ownership/snapshot checks, two independent e-TeX DVI position checks and two
`\ignorespaces` expansion/frozen-token checks. Type1 fixtures retain unchanged
AMS CMR10 bytes and the complete SIL OFL. The separate manual Type1 review checks
31 real fonts and 53 malformed/resource/lexical cases. Ten original font programs
are independently embedded and rendered in a review PDF; this verifies program
preservation, not encrypted charstring execution or source-page PDF painting.

Source `\special` retains expanded tokens at creation and converts them to raw
bytes at actual shipout. The manual matrix passes 32 reference comparisons,
five resource-bound checks and a saved-format/copy-escape check. Positioned
semantic display lists preserve nested shifts, running rules, cumulative glue
rounding, font identities and origins. Their independent e-TeX DVI golden is
checked into `conformance/fixtures/shipout`.

The opt-in actual-kernel contract passes after real unchanged `latex.ltx`
initialization and independent format restoration. The article loads exercised
iftex/keyval/amsgen/xparse packages, ships one semantic rule page with one
preserved backend special, and reads then rewrites a preexisting explicitly
managed `article.aux`. There are no residual executable tokens. Its text width
is 23,592,960 sp and its 32 auxiliary bytes match reference pdfTeX exactly. Native
execution takes 46.075 seconds in this run; reference initialization and document
execution are separate recorded processes. This is semantic source execution,
not a painted upstream article PDF. Evidence:
`target/conformance/runs/kernel-managed-article-final/report.json`.

The final portable frontend run passes all twelve contracts: five public
WASM/TypeScript and seven actual framed LSP checks. They verify native/WASM PDF
and journal parity, immutable generated snapshots, physical UTF-8 origins and
UTF-16 diagnostics, unsaved dependency execution, error/buffer preservation,
raw editor analysis, math structure, explicit native special rejection and clean
shutdown. The shared one-page PDF is 608,668 bytes, SHA-256
`de32df08c990517fb044b60f5b0c5fe1763975f0a830c2be70f41d149ab2e0da`.
Its rendered page was manually inspected: text and math are clear without
clipping or overlap. All recorded owned processes are absent. Evidence:
`target/conformance/frontend/portable-frontends-verified/report.json` and its
`manual-review.json`.

Formatting, strict workspace/all-target Clippy, native debug/release builds and
WASM/TypeScript builds pass. The final WASM artifact is 2,638,784 bytes with no
host imports. Source-page PDF integration, unrestricted paragraph/math modes,
backend interpretation, full package and editor compatibility remain open.
No comparative engine-speed claim follows from these checks.

## Diagnostic execution and native Type1 outlines, 2026-10-15

The first upstream corpus gap now drives a real compatibility pass: unchanged
pdfTeX `expanded.tex` matches all 61 lines of its pinned transcript, including
macro meanings, source contexts, inserted token lists, indentation and blanks.
The engine executes `\show`, `\showthe` and `\showtokens`, retaining ordered
diagnostic messages and continuing execution with diagnostic error history.
Source CLI jobs return nonzero after completed diagnostic jobs. The implementation
also corrects conversion brace seeking, implements live nested `\ifincsname`,
preserves category-6 macro parameter characters in meanings and equality, and
retains the actual macro definition while its argument context is active.

Eight independent project-authored diagnostic transcripts now match exactly;
the separate outer-token fixture remains UNSUPPORTED. The nine reference frames
contain 105 reports. Raw-byte probes explicitly set caret category 7 and prove
codes 0, 9, 10, 127 and 255 before checking printing. They caught and corrected
premature byte escaping, the distinction between literal LF tokens and printer
line breaks, and raw-character preservation in internal meaning strings.
Earlier literal-caret probes were not accepted as evidence of those byte cases.
No upstream expected output was changed or context stripped to obtain a pass.
Fixture provenance/hashes: `conformance/fixtures/diagnostics/reference.json`.

The default local manifest now contains 24 cases. The final full run selects all
1,985 entries and reports 20 PASS, three REJECTED, two UNSUPPORTED and 1,960
UNADAPTED, with no FAIL/ERROR/timeouts. Its strict exit 1 reflects the remaining
gaps. Evidence: `target/conformance/runs/conformance-diagnostics-font-final`.
All 30 Rust integration tests and 26 runner-verifier checks pass. Four new LSP
catalog entries are verified through actual framed completion/hover requests;
all eight requested observations match and the owned server exits cleanly.

The Type1 implementation now decrypts eexec/lenIV data and lazily executes
charstrings into exact cubic outlines, widths and sidebearings. It supports
shared subroutines, division, standard flex design geometry, hint replacement
and seac composition. Native rasterization applies FontMatrix and shares the
existing coverage renderer, with a 0.05-pixel cubic subdivision bound. Original
embedding bytes remain unchanged. No runtime font library or dependency is used.
The usable `type1-glyph` CLI writes native PNG or exact cubic SVG with bounded
input, atomic publication and source collision checks; see [TYPE1.md](TYPE1.md).

Independent unscaled, unhinted FreeType decomposition matches all 33,942 glyphs
from 31 real CM/Utopia/TeX Gyre/Latin Modern/Comfortaa/Lato fonts: every path
coordinate and advance agrees after equivalent contour-close normalization.
The 180-image independent raster comparison has maximum per-image mean alpha
difference 1.241/255 and maximum relative ink difference 0.729%; representative
native/reference comparisons were manually inspected. FreeType and Cairo are
verification tools only. Independent review found a legal CRLF-after-RD parsing
bug; after its fix, all 132 CMR10 glyphs preserve identical geometry, advances
and raster metadata under the separator mutation. Evidence:
`target/manual-type1-outlines/freetype-review.json`, `raster-review.json` and
`target/manual-type1-independent-review/review.json`.

All 15 manual Type1 CLI cases pass, including empty glyphs, missing-name output
preservation, nonfinite/invalid sizes, input aliases, malformed and oversized
fonts. The native CMR10 g PNG and independently painted Lato A SVG were manually
viewed. All recorded PIDs exited. Stroked/vertical raster output, grid fitting,
arbitrary PostScript/OtherSubrs, synthetic/hybrid fonts and unusual closed-path
continuation remain explicit limits, as does source-page font/PDF integration.

The final full real-kernel contract still passes after all byte/meaning changes,
with exact reference text-width and auxiliary-file comparisons and one semantic
rule page/special. Evidence:
`target/conformance/runs/kernel-diagnostic-bytes-final/report.json`. Its native
wall time is 58.643 seconds while the independent WASM build also runs; this is
not a comparable performance measurement. The refreshed public WASM/framed-LSP
suite passes all twelve contracts, retaining the manually reviewed one-page
608,668-byte PDF hash and journal. Evidence:
`target/conformance/frontend/diagnostic-type1-frontends-final/report.json`.

After builds and kernel work finish, seven fresh release processes for each of
nine supported native PDF workloads retain all previous hashes. Plain 48-page
median CLI total is 49.356 ms, process wall 59.857 ms; macro equivalent total is
46.454 ms, process wall 56.416 ms. All 63 PIDs exit normally. These are named
warm-cache subset observations, not an engine speedup or full-compatibility
comparison. Evidence: `target/diagnostic-font-performance.json`.

Formatting, strict workspace/all-target Clippy, native debug/release and
WASM/TypeScript builds pass. The final WASM is 2,663,517 bytes with no host
imports. Cargo.lock retains the prior hash and no dependency was added. All
substantial work ran locally; no GitHub Actions workflow, schedule or run was
created. The full compiler, editor, rendering and library objective remains open.

## Executed source PDF and outer scanning, 2026-10-15

`latech source-pdf` now executes real source box shipouts and paints their glyphs
and rules with explicitly bound Type1 programs. Font snapshots retain executed
IDs, actual metric resource paths, shared TFM data and size information across
format restoration. Each shipout captures its own horizontal/vertical offsets.
The writer preserves original font bytes, shares program decoding/embedding,
and creates additional font banks when logical glyph keys exceed 256. Logical
ligature components and direct font slots retain distinct ToUnicode text.
[SOURCE-PDF.md](SOURCE-PDF.md) documents the runnable example and explicit limits.

Adobe glyph data is pinned with unchanged licenses and provenance. The native
mapping implements all 4,281 AGL and 201 Zapf records, including strict component
resolution. The PostScript encoding reader accepts exact literal 256-name
vectors and rejects computed/executable forms. Independent manual comparisons
pass 331,716 Unicode observations and 1,427,712 font-slot observations across
5,577 real TeX encoding vectors; 23 encoding edge cases pass. The remaining 30
encoding inputs in that inventory are outside this grammar and are not claimed.
Evidence: `target/manual-glyph-names/` and the pinned
`assets/fonts/adobe-glyph-list/README.md`.

The manually inspected two-page CLI example embeds three actual CM programs
across four font instances, with regular/bold/italic text, sizes, rules and
offsets. All 88 glyph origins and sizes match independently parsed pdfTeX DVI
exactly, with zero scaled-point difference. Rendering against an independent
reference using those DVI positions and the reference's own embedded fonts
matches every pixel on both 144-dpi pages. The default pdfTeX PDF differs by
20 and 99 pixels because its PDF coordinates/advances are quantized; its own
DVI-exact reference has exactly those same differences. No raster tolerance was
relaxed. This comparison caught a real INITEX space-factor default bug, now
fixed without changing native article punctuation spacing. All 768 default/
restored table observations and 15 scoping observations pass.

The final CLI manual record contains 24 passing assertions and two default-PDF
rounding observations. It checks deterministic output, text extraction,
missing bindings/glyphs/Unicode, explicit encodings and supplementary Unicode,
preserved PDF/auxiliary files on failures, protected source/font/encoding/map
identities, metadata-only resource budgets and metadata promotion, saved fonts,
initialization-generated overlays, completed diagnostic status and the exact
documented example. All 34 recorded process trees stopped. Both pages were
manually viewed without clipping or misplaced content. The PDF is 121,236 bytes,
SHA-256 `3b031b731179c1322d13138920419a05456f9fb65d30e3391a561f18ea28f809`.
Evidence: `target/manual-source-pdf-cli/review.json`, `dvi-position-review.json`,
`dvi-raster-review.json` and `sfcode-query-review.json`. Additional driver probes
cover 258 logical keys, shared programs, nonstandard FontMatrix scaling/shear,
fontless rules and an explicit special callback. A zero vertical FontMatrix
scale is rejected after an independent viewer failure was identified; that
failed reference was not counted as successful output. Driver records:
`target/manual-source-pdf-writer/`.

Genuine scoped `\outer` behavior now includes macro flags, equality/meaning,
let snapshots and restricted defining/argument/skipping/balanced-list scanners,
with proper nested status restoration, EOF checks and normal inspection/copy
exceptions. All 55 manual reference comparisons pass. Framed LSP compilation
also verifies successful outer use and an invalid unsaved use after an emoji,
with the correct UTF-16 range and preserved prior output. Evidence:
`target/manual-outer/` and `target/manual-outer-lsp/`.

The final full inventory selects all 1,985 entries: 21 PASS, three expected
REJECTED, one UNSUPPORTED and 1,960 UNADAPTED. There are no failures, errors,
timeouts or limits; strict exit 1 correctly reports incomplete compatibility.
All nine diagnostic transcripts match. The upstream expanded transcript keeps
its complete 61-line frame and all 59 body lines match exactly. The actual-kernel
article still passes semantic shipout and exact auxiliary-byte comparisons,
with its backend special retained. This does not claim upstream article PDF
support: the real PostScript backend header still fails in source PDF painting.
Records: `target/conformance/runs/source-pdf-outer-final` and
`target/conformance/runs/kernel-source-fonts-final`. All four pinned upstream
revisions verify offline, the existing 30 Rust checks and 26 runner checks pass,
and no written regression tests or conformance fixtures were added this milestone.

All twelve portable frontend contracts pass again. The final WASM is 2,668,454
bytes with no host imports; native/WASM PDF and generated-file parity retain
their previous hashes. Evidence:
`target/conformance/frontend/source-pdf-source-font-final-54836/`. Seven fresh
release processes for each of nine native PDF workloads preserve all prior
output hashes, with all 63 PIDs stopped. Plain/macro 48-page median CLI totals
are 50.613/47.724 ms; process wall medians are 59.631/56.417 ms. These are named
subset observations, not a comparative engine-speed claim. Evidence:
`target/source-font-performance.json`.

Formatting, strict workspace/all-target Clippy, native debug/release and
WASM/TypeScript builds pass. Cargo.lock is unchanged and no dependency was added.
All substantial verification ran locally, with no Actions workflow, schedule or
run. Full source paragraphs/mathematics, backend graphics, unrestricted fonts,
persistent formats, complete editor/ecosystem compatibility and the rest of the
upstream adapters remain open.

## Optimal source paragraphs, 2026-10-16

Ordinary source text now enters unrestricted horizontal mode and produces
exact-width line boxes for the source page builder. The new original Rust
solver selects TeX break opportunities using integer badness, fitness classes,
penalties, demerits, hanging/explicit shapes, looseness and emergency stretch.
It has explicit node, active/passive-state, line and evaluation budgets, with
checked arithmetic and no approximate fallback. Successful-pass work is exposed
separately from scanner counts. Native article parsing retains its separate
layout contract; source typesetting is selected explicitly by the engine API
and automatically by `source-pdf`.

The adapter implements indentation, paragraph hooks, local parameter resets,
nearest-vertical-nest prevgraf, baseline glue and interline/club/widow/broken
penalties. A newly started outer paragraph survives an output routine that runs
before its queued everypar tokens. Closing a vertical box ends its paragraph
before group restoration. Explicit discretionaries retain distinct pre/post/
replacement lists; literal font hyphens insert their real discretionary nodes.
Implicit TFM kerns and explicit kerns retain different break/pruning semantics.
Ligature component chains now accumulate without quadratic copying and preserve
separate immutable source origins across input files and rewritten snapshots.

The standalone solver matches 52 real pdfTeX paragraph decisions, including all
252 selected lines and 1,399 passive states, plus 328 independently compared
badness values. Eighteen invalid/overflow/resource probes fail explicitly
without panic. Evidence: `target/manual-line-break/summary.json`.

Final fresh-debug end-to-end comparisons cover 42 paragraph cases, ten
discretionary cases and the runnable source-paragraph example: 53 supported
inputs, 72 pages, 8,012 glyphs and six rules. Every glyph/rule position and font
size matches independently decoded actual pdfTeX DVI, with zero scaled-point
difference. All 28 selected 144-dpi page rasters match independent DVI-exact
references pixel-for-pixel. Default pdfTeX PDF quantization remains a separately
recorded observation. All six counter/hook/output observations agree, and all
778 recorded verification subprocesses stopped. This caught and fixed signed
half-scaled-point glue rounding, consecutive forced-break materialization and
output-before-everypar ordering. Representative paragraph, shape, font-change
and discretionary renders were manually inspected. Evidence:
`target/manual-paragraphs/final-summary.json`.

The documented example embeds the unchanged original CMR10 program once across
two sizes, with ToUnicode maps. Raw text extraction matches the reference.
Poppler's default extraction order across the deliberate size change also
matches the reference's heuristic; glyph order and raw extraction retain the
original sequence. Its one-page PDF is 117,346 bytes, SHA-256
`922fc63ca5c04b00907b298c6f3b41a255711364cb1ed283725cd475fc25ce3b`.
Source: `examples/source-paragraphs/main.tex`; font/extraction records are in
`target/manual-paragraphs/project-example/`.

Forty-four separate real-TeX eligibility probes verify second-pass word
selection, including uppercase, node boundaries, fonts, original ligature
components, atomic 63-character truncation, minima and missing hyphen glyphs.
All 28 eligible prefixes/candidates agree and all 88 recorded subprocesses
stopped. Font-aware automatic reconstitution is still unfinished. Three real
pattern/exception/ffi cases that need it fail with candidate-definition source
notes and remain UNSUPPORTED, excluded from the 53 passes. Inline language
whatsits remain unsupported too. Evidence: `target/manual-source-hyphenation/`
and `target/manual-paragraphs/disc-matrix-review.json`.

Discretionary fragment scoping, replacement traversal, retained ligature
operands and literal-hyphen wrapup have 82 additional manual reference checks,
including finite 723- and 10,000-character ligature chains. Five origin probes
retain locatable source spans for same-file, cross-input and rewritten-snapshot
ligatures. Ten fresh CLI integration assertions verify direct/restored format
PDF identity, saved shape/font/hooks, auxiliary commit and failed-job
preservation. All nine CLI process trees stopped. The previous explicit-box
example retains its exact PDF hash. Evidence: `target/manual-disc/`,
`target/manual-ligature-origins/` and `target/manual-paragraph-cli/review.json`.

The actual-kernel run caught a genuine integration regression: initialization
and the residual-token reader had recognized paragraph endings by control
spelling. The CLI now queries the actual primitive meaning and emits an explicit
`paragraph_end` field while preserving the original token name. The reader
parses only that metadata position, and group categories are anchored too;
markers inside quoted names or source text cannot hide residual tokens. Six
alias/preservation assertions and eight actual CLI metadata probes pass. The
first two kernel reports remain intact as failure/classification evidence;
neither upstream baselines nor the diagnostic normalization rules changed.

The final full selection still includes all 1,985 entries: 21 PASS, three
expected REJECTED, one UNSUPPORTED token-inspection contract and 1,960
UNADAPTED. There are no failures, errors, timeouts or resource limits. Strict
exit 1 correctly records incomplete compatibility. All nine diagnostic
transcripts and the upstream expanded test's complete 61-line frame / 59-line
body match. The corrected actual-kernel contract is PASS, with a retained
backend special, exact semantic page dimensions, the reference text width and
all 32 auxiliary bytes. All 31 full-suite and three kernel process trees
stopped. Native kernel wall time is 48.221 seconds, observed during verification
and not a performance comparison. Reports:
`target/conformance/runs/source-paragraphs-final-r3/` and
`target/conformance/runs/kernel-source-paragraphs-final-r3/`.
This still does not claim actual upstream article PDF support: its meaningful
PostScript backend header remains unsupported by source PDF painting.

All four pinned upstream revisions verify offline. The existing 30 Rust checks,
26 runner checks and all twelve portable frontend contracts pass. No written
tests or conformance fixtures were added this milestone. Formatting, strict
workspace/all-target Clippy, native debug/release and WASM/TypeScript builds
pass. The final WASM is 2,742,516 bytes with no host imports, SHA-256
`0833fe6e4f4dcd2415dea3e11b1709f2d04fe816d668361e9a371794ae37fc1b`.
Native/WASM PDF and journal parity retain their expected hashes. Frontend
evidence: `target/conformance/frontend/source-paragraphs-final-r2/`.
Cargo.lock is unchanged; no dependency was added.

After builds and kernel jobs finished, seven fresh release processes for each
of nine supported native PDF workloads retained every prior output hash. All
63 PIDs stopped. Plain/macro 48-page median CLI totals are 50.174/47.371 ms,
with process wall medians 59.414/56.280 ms. Seven fresh source-profile runs each
of the example and a 100-paragraph, 800-line, 20-page document are deterministic;
all 14 process trees stopped. Their median harness wall times are
109.211/160.866 ms, including the bounded Windows process-ownership helper.
These are warm-cache observations of named subsets, not engine-speedup or
full-compatibility claims. Records: `target/paragraph-performance.json` and
`target/manual-paragraphs/performance/review.json`.

All substantial work ran locally. No GitHub Actions workflow, schedule or run
was created. Font-aware automatic reconstitution, inline language nodes, full
source math/alignment/insertion execution, backend graphics, persistent format
encoding, unrestricted font/ecosystem support, complete editor/library coverage
and the remaining upstream adapters are still open.

## Font-aware automatic hyphenation and parallel profiling, 2026-10-17

The source paragraph engine now constructs automatic discretionary alternatives
from real pattern/exception points and the original font ligature/kern program.
Its cut-prefix machine retains original character components and source origins,
executes the actual boundary and ligature-stack operations, and synchronizes
broken and unbroken reconstruction before continuing. Missing hyphen glyphs do
not disable otherwise valid breaks. Alternatives exceeding TeX's 127 replacement
node limit retain the unbroken material. Raw font-program instructions, word
reconstruction and aggregate paragraph work have explicit finite budgets;
exhaustion fails without publishing partial PDF or auxiliary output.

Fresh-debug manual comparisons cover 79 cases, including five labelled controls,
1,467 glyphs and 79 pages. Every font, size and glyph position matches decoded
actual pdfTeX DVI in scaled points. All 79 DVI-exact 144-dpi rasters match pixel
for pixel; all 22 real-CM raw text extraction comparisons match. Coverage includes
ligature splits, retained operands, kerning, punctuation/font boundaries,
63-character eligibility and raw operations 0/1/2/3/4/5/6/7/11 at pair and font
boundaries. Three previously unsupported automatic-hyphenation cases separately
pass now; their old reports remain intact. The runnable
`examples/source-hyphenation/main.tex` adds 309 glyphs with exact DVI positions,
matching raw extraction and a zero-difference DVI-exact raster. Its small authored
pattern list is a demonstration, not complete English pattern data. Full-page
and contact-sheet images were inspected. Evidence:
`target/manual-reconstitution-final/`.

Independent boundary-metadata probes caught and corrected pending left/right
boundary flags through retained-operand ligature operations. Finite 723- and
10,000-character ligature chains retain their components. A raw-program budget
probe succeeds at its exact four-instruction budget and rejects three; a long
valid mismatch program fails explicitly at the total instruction budget while
preserving prior output files. Evidence: `target/manual-hyphen-context/` and
`target/manual-reconstitution-final/shape-budget-preservation-review.json`.

The prior 100-paragraph performance PDF was also checked against actual pdfTeX:
all 41,200 glyph positions across 800 lines and 20 pages agree, and every one of
its 20 DVI-exact rasters has zero changed pixels. Raw extraction contains all
400 sentences and agrees with the reference. Contact sheets and full pages were
inspected. Evidence: `target/manual-paragraphs/performance-oracle/review.json`.

Two isolated managed Git worktrees now run bounded implementation and profiling
tasks in parallel. A reviewed PDF optimization borrows immutable glyph mapping
keys instead of allocating two strings per traversal per glyph; actual ligature
text concatenations remain owned. On the same 20-page workload, counted
allocation/reallocation calls for a complete source PDF render fell from 168,662
to 5,416. Cumulative requested allocation bytes fell only 0.35%; this is not a
peak-memory measurement. Separate default-allocator measurements during a quiet
window observed PDF-stage medians of 33.949 to 24.946 ms. Twelve alternating
full-CLI runs per version observed medians of 106.395 to 96.728 ms; individual
samples were noisy and one adjacent pair regressed. These are measurements of
this named supported workload, not a universal engine speedup or a comparison
against other TeX engines. Detailed allocation probes, paired timings and five
unchanged complete PDF hashes are in the attached `pdf-performance` worktree's
`target/manual-pdf-probe/` directory. The optimization commit is
`79d84dbbe688c4617dfcef48f64788c6b1fefb96`.

A separate framed LSP profile used a 170,131-byte, 327-line unsaved article.
In its quiet session, dev-build median times were 39.45 ms to the first
diagnostics after change, 460.03 ms to compiler diagnostics, 7.67 ms for hover,
11.56 ms for completion, 8.79 ms for definition and 9.99 ms for references.
Compiler intervals include the intentional 150 ms debounce. Repeated answers
and an error's UTF-16 location after an emoji agree; only the final generation's
compiler diagnostics were published during an eight-version burst. Publications
do not count hidden compile invocations or prove cancellation. Both servers
stopped cleanly. Evidence is in the attached `performance-profile` worktree's
`target/manual-lsp-profile/REPORT.md`, with separate contended and quiet records.

Document cursor lookup now starts at its cached line offset. Strict conversion
still rejects surrogate interiors, nonexistent lines and columns after a line
ending. An ignored manual comparison against the original implementation checks
44,659 positions across 116 documents, including LF/CRLF/lone CR, combining
characters, supplementary Unicode and extreme indices. Two real framed servers
return identical answers for all 493 responses per binary; all four probe/server
processes stopped. The existing seven LSP frontend contracts and strict workspace
Clippy pass after this change. Evidence: `target/manual-lsp-offset/review.json`
and `target/conformance/frontend/indexed-offset-final/`. No timing claim is made
for this isolated cursor lookup change.

After integration, 138 fresh release PDFs are byte-identical to preserved
baselines: the 79-case matrix, three legacy cases, 53 prior supported paragraph/
discretionary inputs, the new product example, supplementary Unicode and an
owned/borrowed logical-mapping case. The latter verifies 258 distinct mappings
across two font banks sharing one font program and extracts every original
source word. Existing semantic/raster proof applies to the identical bytes;
no duplicate reference or raster run was necessary. All 140 recorded subprocesses
stopped. Evidence: `target/manual-hyphenation-pdf-integration/summary.json`.

The full local selection remains 1,985 entries: 21 PASS, three expected REJECTED,
one UNSUPPORTED residual-token inspection contract and 1,960 UNADAPTED. No case
is FAIL, ERROR, TIMEOUT or LIMIT; strict exit 1 reports the compatibility gaps.
All nine diagnostic transcripts and the upstream expanded-token transcript
match. The actual upstream kernel article contract separately passes semantic
shipout, the reference text width and all 32 auxiliary bytes. Its meaningful
backend special is retained; this still does not establish upstream article PDF
painting. All 31 full-suite and three kernel process trees stopped. Native
kernel wall time was 69.266 seconds during parallel verification, not a speed
comparison. Reports: `target/conformance/runs/hyphenation-pdf-final/` and
`target/conformance/runs/kernel-hyphenation-pdf-final/`.

All four pinned upstream revisions verify offline. Existing 30 Rust checks,
26 runner checks and all twelve portable frontend contracts pass. Formatting,
strict workspace/all-target Clippy, native debug/release and WASM/TypeScript
builds pass. The WASM is 2,769,121 bytes, SHA-256
`5f1b4f5006bec0fbae3af5912d5f4db1419f882b879da23cd3ee71df398d9f38`.
Frontend evidence: `target/conformance/frontend/hyphenation-pdf-final/`.
Cargo.lock remains unchanged and no dependency, written regression test or
committed conformance fixture was added. All substantial jobs ran locally;
no GitHub Actions workflow, schedule or run was created.

Inline language execution is being developed and independently reviewed in an
isolated worktree; it is not yet integrated at this checkpoint. Exact attempt/
trace/resource-error scheduling for eagerly prepared hyphenation alternatives,
full source mathematics/alignment/insertions, backend graphics, persistent
formats, unrestricted font/ecosystem coverage, editor execution reuse and the
remaining upstream adapters are still open.

## Paragraph languages and LSP cache integration, 2026-10-17

The isolated language feature is now integrated. Commit
`a14f09ac99991f2bd11924fb2993f3da54682ac2` implements lazy normalized language
repair at ordinary character entry, scoped parameter/minima snapshots and
explicit `\setlanguage` in both horizontal modes. The explicit command creates
its whatsit before scanning the integer, leaves the language parameter alone
and rejects vertical mode before argument expansion. Minima-only assignments
do not cause automatic transitions. Hyphenation scanning consumes language
nodes before words and treats an interior node as the end of the current
candidate prefix. Box copying/unboxing, packing, pruning and shipout preserve
these zero-width nodes. The public display list exposes their payload, origin
and position as `ShippedItem::Language`; PDF painting explicitly emits no marks
for this supported node type.

Thirty-five ignored manual source jobs match actual pdfTeX DVI for all 585
glyphs, font identities/sizes and scaled-point positions. All 35 DVI-exact
144-dpi rasters have zero changed pixels. All 35 public language/minima payload
sequences match pdfTeX shipped-box traces. Cases exercise exceptions/patterns,
scoped restoration, aliases/arithmetic, minima-only and same-language refresh,
clamps, everypar, restricted mode, integer tail queries, character primitives,
ligature/punctuation/font/kern boundaries, noboundary and copied/unboxed lists.
The transition and interior-prefix page images were also inspected directly.
Independent review against the pinned WEB found no concrete defect in the
enumerated execution/traversal/consumer surface; ten additional CLI comparisons
match all 24 glyphs across ten pages. Its synthetic boundary font distinguishes
normal boundary processing from noboundary. Five no-paint control PDFs are
byte-identical. The independent reviewer code-audited public payload positions;
it did not independently extract those coordinates through its CLI probes.
Evidence: attached `pdf-performance` worktree `target/manual-language/REPORT.md`
and root `target/manual-language-independent/audit.json`.

Source format restoration preserves saved language boxes. Three jobs restored
from the same captured format remain independent after destructively changing
their box and global language state. Direct/restored CLI PDFs agree with the
reference geometry and repeat byte-for-byte. Vertical-mode, discretionary,
global-prefix and unsupported-special failures preserve existing PDFs; a
separate managed-output failure preserves both the previous PDF and auxiliary
file. The existing exhaustive shipout test match gained only the required arm
for the new public enum variant; no new written test or fixture was added.

Commit `7a60c33b09ab7c8950ac49c961b1732ca8519c03` reuses immutable LSP raw-source
dependency/declaration analysis. Reuse requires retained Arc identity or exact
content equality; every refresh still resolves inputs and rereads closed-file
contents. The map is pruned to the bounded current traversal. Missing files,
changed dependency edges, restored-mtime rewrites and unsaved canonical aliases
therefore retain their prior behavior. Raw syntax analysis and actual compiler
execution remain distinct.

Three quiet interleaved runs per dev binary used the same 170 KB unsaved article.
All six complete received transcripts are identical: 26 responses and 36
diagnostic publications per run. Each request timing has 18 samples per binary:

| Framed request | Before median | After median |
| --- | ---: | ---: |
| Hover | 7.839 ms | 3.985 ms |
| Completion | 11.679 ms | 7.725 ms |
| Definition | 9.095 ms | 5.125 ms |
| References | 10.170 ms | 6.280 ms |

First diagnostics after change remain about 40 ms; compiler diagnostics remain
about 460 ms including the 150 ms debounce. These dev-profile measurements
establish responsiveness for this named document, not compiler throughput,
release-build speed or general compatibility. No CPU samples, cache-hit or
allocation counters were collected. Evidence: attached `performance-profile`
worktree `target/manual-project-cache/REPORT.md`.

Manual before/after freshness sessions preserve all 40 received frames;
additional graph-limit/pruning sessions preserve all twelve frames. Fresh
integrated main debug sessions then preserve both complete transcripts again,
including all 35 response frames across 31 observations. Coverage includes
identical replacements with a new Arc/version, nested declaration exclusions,
same-length closed-file rewrites with restored nanosecond mtime, overlay
open/change/close, graph changes, missing-created-deleted-recreated files,
conditional uncertainty, supplementary Unicode and file/depth/byte/cycle guards.
Both integrated servers exit zero with empty stderr and are stopped. Evidence:
worktree `target/manual-project-cache-integration/REPORT.md`.

Formatting, strict workspace/all-target Clippy, existing 30 Rust checks, native
debug/release and WASM/TypeScript builds pass. All twelve portable frontend
contracts pass on the combined build under
`target/conformance/frontend/language-cache-final/`. The WASM is 2,771,694 bytes,
SHA-256 `e33c4724e9518cee51af8155b72f6bb8959e89de61e84a895cf5d107d2517fe2`.
The full 1,985-entry selection remains 21 PASS, three expected REJECTED, one
UNSUPPORTED inspection contract and 1,960 UNADAPTED, with no failures, errors,
timeouts or limits. All nine complete diagnostic bodies and the expanded
test's 59-line body match. All 31 recorded suite process trees stopped. Strict
exit 1 continues to report incomplete compatibility. Evidence:
`target/conformance/runs/language-cache-final/`.

The final pinned main release CLI, SHA-256
`eb2df8b88c56d4c592d63e24cd0ab1ce7cef37bd5f773aa212a17eeed8bae3e8`,
then recompiled 183 saved PDF contracts: the 35 language jobs, ten independent
language jobs and all 138 prior hyphenation/paragraph/Unicode/font-bank inputs.
Every output is byte-identical to its saved baseline. Two vertical-mode failures
stage managed auxiliary output before rejecting, preserve both previous AUX/PDF
sentinels and reject before expanding an undefined integer argument. All 440
original input/baseline fingerprints remain unchanged and all 185 owned process
trees stopped. Identical PDF bytes reuse the existing semantic/raster proof;
no reference or raster rerun was needed. Evidence:
`target/manual-language-main-integration/summary.json`.

The final real-kernel contract also passes semantic shipout, the reference text
width and all 32 auxiliary bytes. Its three process trees stopped. Native wall
time was 67.962 seconds during verification, not a comparative measurement.
Evidence: `target/conformance/runs/kernel-language-cache-final/`. The preserved
backend special still requires real interpretation for upstream article PDF
painting. Cargo.lock is unchanged, no dependency was added, and all substantial
jobs remained local with no GitHub Actions workflow, schedule or run. Both
managed worktrees retain clean reviewed commits and their manual evidence.

Full TeX math-list execution, backend graphics, insertions/adjustments, exact
hyphenation attempt scheduling, persistent formats, unrestricted font/ecosystem
coverage and the remaining upstream adapters remain unfinished. The separate
native Unicode math renderer is not proof of source TeX mathematics compatibility.

## Source TeX math lists, operators and original-character ownership — 2026-10-17

This milestone adds actual source inline-math execution rather than routing
encoded TeX atoms through the separate Unicode math frontend. Scoped
text/script/scriptscript family tables, math-shift groups, hooks and fields,
styles, class normalization, mu spacing, scripts, TFM math ligatures/kerns and
operator limits now convert to ordinary positioned boxes. Outer display layout,
fractions, radicals, accents and delimiter construction remain unfinished.

The family-font work compares 79 message payloads and five showthe payloads
with actual pdfTeX, including assignment/query scope and font identity operands.
Seven invalid operand categories remain explicit errors. Independent restored
jobs retain separate family tables and mutable font parameters. Evidence is in
the attached `pdf-performance` worktree's `target/math-font-families/`.

The final main release CLI has SHA-256
`60b511f1af58a932f00b65bf88259d4c41e472df1b9be7f1a5dd6083190993e9`.
Its saved-reference replay passes 253 real source/DVI comparisons across 904
glyphs: 76 ordinary source-math cases, 137 operator cases and 40 synthetic
TFM math ligature/kern cases. Every glyph name, font, size and position matches
in integer scaled points, as do recorded box dimensions and message payloads.
The former mathop rejection is now an exact compatibility pass. Four separate
fraction/radical/delimiter/display inputs still reject and preserve previous PDF
sentinels; they are not counted as passes.

Operator coverage varies all four styles, three limit controls, absent/upper/
lower/both scripts, sum/integral and grouped/empty nuclei, signed and odd-SP
axis/limit parameters, and infinite-glue reboxing. Raw ligature coverage includes
all nine operation forms, retained operands, script transfer/veto, bounded
continuations, finite cascades and signed/zero kerns. Earlier selected source,
operator and raw-ligature rasters have zero changed pixels against DVI-exact
reference pages. The release replay retains the same physical glyph geometry
without rerunning reference engines or rasters. All 4,139 original evidence files
remain hash-identical. All 284 native process trees and the replay runner stop.
Evidence: `target/manual-source-math-release/` and the attached worktrees'
`target/source-math-reference/`, `target/source-operator-reference/` and
`target/math-ligature-probe/`.

The parallel manual review found a separate logical-text bug: source math roman
`fi` and `ffi` extracted as presentation ligature characters. Math make_ord now
retains original characters and physical origins through an append-only
component forest, joining cascades without repeatedly copying their prefixes.
Retained/insertion glyphs with no source ownership have an explicit empty
component list. Shipout preserves that distinction and all component origins;
the PDF writer uses empty ActualText marked content to prevent glyph-name
fallback from inventing characters. It emits no empty ToUnicode destination.

All 22 retained-operation/ripple/kern extraction checks preserve the original
AB/ABC/ABCD letters with exact physical geometry. The real product, roman fi/ffi/
AV and restored-format jobs bring this verification set to 27 cases and 480
glyphs. All 27 final release PDFs are byte-identical to their verified combined
debug outputs. The two repaired ligature PDFs deliberately differ from their
earlier defective versions. All 54 combined-debug process trees stop.
Four successful public ShippedItem probes additionally verify same-file,
cross-input, macro-argument and macro-replacement physical component origins;
cross-file ligatures anchor the first component without fabricating a combined
file span. These complement four located diagnostic/expansion-context checks.
Evidence: `target/manual-source-math-product/metadata/` and the attached
`performance-profile` worktree's `target/math-metadata-review/public-origins/`.

`examples/source-math/main.tex` compiles to a one-page PDF with 386 glyphs and
seven embedded Type1 font instances with Unicode maps. Its extraction equals
the reference, every glyph position matches DVI, and its 144-DPI DVI-exact raster
has zero changed pixels. Manual page inspection confirms legible scripts and
groups, clean paragraph breaks and no clipping or overlap. The final release
preserves those PDF bytes. See [the runnable instructions](SOURCE-PDF.md).

Ten actual e-TeX query payloads match for empty/noad/style/glue/kern tails,
math boundaries and space factors, including mu units and the reset to 1000.
Mode-restricted auxiliary queries reject explicitly. A real framed editor
session verifies completion, replacement ranges and hover for all 20 added math
commands, then exits zero with empty stderr. Evidence:
`target/manual-math-queries/valid/` and `target/math-integration/editor/`.

Formatting, strict workspace/all-target Clippy, all existing 30 Rust checks and
native debug/release builds pass. The WASM and TypeScript builds pass; the new
WASM is 2,842,145 bytes, SHA-256
`0dfa76360d675ff41c0fbc874960ab6aeea4d6a82943d503a7d51c9a327f0453`.
All twelve public WASM/framed-LSP contracts pass under
`target/conformance/frontend/source-math-final/`.

The full 1,985-entry selection remains 21 PASS, three REJECTED, one UNSUPPORTED
inspection contract and 1,960 UNADAPTED, without new FAIL/ERROR/TIMEOUT/LIMIT
results. All 31 recorded process trees stop. Strict exit 1 still reports the
large compatibility gap. Evidence: `target/conformance/runs/source-math-final/`.
The unchanged real-kernel contract also passes semantic shipout, reference text
width and all 32 auxiliary bytes; its three process trees stop. Its native
65.676-second verification time is not a speedup comparison. Evidence:
`target/conformance/runs/kernel-source-math-final-resumed/`.
An interrupted earlier kernel/build session was confirmed stopped before these
unfinished jobs were restarted; its partial evidence remains separate.

The legacy 183-PDF replay preserves 173 complete PDF byte sequences. Ten
synthetic retained-boundary ligature PDFs change deliberately: all 170 physical
glyphs match both their old outputs and frozen real-TeX DVI, font programs and
widths are byte-identical, and all old/new and DVI-exact 144-DPI raster comparisons
have zero changed pixels. Removing the empty ActualText wrappers recovers the
identical painting content. Poppler now extracts the source letters without
invented C/F characters. Actual pdfTeX and the installed pypdf extractor retain
those inserted names; pypdf ignores empty ActualText. This is a classified
source-ownership correction, not text-extraction equivalence to every reader or
183-byte-equivalent output. Both staged AUX/PDF failure sentinels survive,
all 440 original fingerprints remain unchanged, and all 185 replay process trees
stop. The independent audit records 50 successful commands and one extractor
lookup failure before execution, with all owned trees stopped. Evidence:
`target/manual-source-math-legacy/` and
`target/manual-source-math-legacy-change-review/`.

A representative complete CLI run still paints the frozen 100-paragraph,
800-line, 20-page, 41,200-glyph workload byte-identically. Seven current runs
have a 237.400-ms median. A separate current-host interleaved comparison with
the pinned pre-math release, one warmup and twelve samples per binary, gives
215.170 ms before and 213.097 ms after. The variation and host conditions do not
justify a new speedup claim; the comparison checks for a regression on this
supported workload. All 33 measurement process trees stop. No CPU, allocation
or peak-memory profile was collected. Evidence:
`target/manual-source-math-performance/`.

Cargo.lock is unchanged. No new dependency, committed test case, automatic
workflow, schedule or GitHub Actions run was added. All substantial checks ran
locally. Full source mathematics, backend graphics, insertions/adjustments,
persistent formats, complete editor/execution reuse and unrestricted upstream
document compatibility remain active work.

## Source fractions, variable delimiters and boxed math, 2026-10-19

The source TeX executor now implements all six infix fraction primitives:
`over`, `atop`, `above` and their `withdelims` forms. Numerator suspension,
scoped nested fractions, delimiter/thickness scanning order and ambiguous
fraction errors follow the pinned TeX82 WEB. Layout uses actual numerator and
denominator styles, signed scaled-point rule thickness, axis/clearance font
parameters, infinite-glue reboxing and TeX's explicit resulting box headers.
Standalone `delimiter` also supplies its encoded small math character, including
class/family bits and direct unbraced math fields.

Variable delimiters search real TFM font-size fallbacks and next-larger chains,
then assemble actual extensible recipes. Null delimiters, missing candidates,
negative metrics, signed axes and nonpositive repeat extents retain their TeX
semantics. Only the initial logical delimiter slot owns text; repeated physical
pieces retain their source origin and explicit empty ownership. The executor
also accepts real hbox/vbox/vtop and stored/copied/split or shifted boxes as math
nuclei. Restricted box bodies suspend the complete outer math nest, permitting
independent nested inline math while retaining an unfinished fraction. Packing
specifications scan in the outer mode; all success/error paths restore the nest.

Independent local pdfTeX verification has 179 distinct current cases: 165
genuine compatibility passes and 14 invalid-input preservation controls, with
zero failures. Glyph font/slot/size/position, rules, box dimensions and observed
query messages match in integer scaled points. All 56 selected 144-DPI pages
have zero changed pixels against DVI-exact reference PDFs. Eight explicit
delimiter extraction assertions pass. Private-use verification labels identify
actual CMEX/CMSY glyph names and make no semantic Unicode claim. Five accepted
synthetic TFM edge cases are included, with exact geometry and pixels.

Four original tall-vbox inputs initially exposed a missing box/math execution
bridge. Those failures remain in the historical evidence; the final bridge
passes the original documents. Recipe-only probes are additional coverage.
Oracle-generator mistakes remain recorded separately and do not become
compatibility passes or unsupported-feature results. Evidence is in the attached
`pdf-performance` worktree's `target/source-fraction-reference/`, including
`bridge-final-summary.json` and the independent boxed-math reports.

The final main release, SHA-256
`652e43fd550091743af68b0d7c1cd1ddd3601fc83ec869bc3c1c6038912cfbbf`,
replays all 165 current successes with byte-identical PDFs and matching SP/query
payloads; all 14 invalid controls preserve their outputs. Its separate earlier
284-case replay has 281 successful contracts and three preserved unsupported
controls. Of these, 280 PDFs are byte-identical to the prior release; the newly
supported fraction passes its saved genuine reference geometry instead of its
old rejection. All 254 saved-reference geometry comparisons and 27 metadata
byte contracts pass. The previous radical, left/right and outer-display inputs
remain explicit unsupported controls at this checkpoint.

All 183 older corrected PDFs retain their complete bytes and SP payloads, and
both staged AUX/PDF failure sentinels survive. This comparison uses the prior
verified corrected PDFs, retaining the ten previously classified logical-text
corrections and the documented pypdf empty-ActualText limitation. All 11,253
original evidence files and 1,101 copied inputs remain unchanged. All 648 new
release-replay process trees stop. No reference or raster rerun was needed for
the byte-identical replay. Evidence:
`target/source-fraction-reference/final-release-replay/` in that worktree.

Four public ShippedItem probes additionally verify macro/included-file fractions,
literal delimiters, restored formats, nested math inside text boxes, stored box
copy origins and a 327,680-SP raised/lowered baseline difference. Extensible
pieces retain the delimiter's physical origin, numerator/denominator/scripts
keep their own origins, and the rule retains its fraction primitive origin.
Evidence is in the attached `performance-profile` worktree's
`target/fraction-origin-probe/` and `target/fraction-box-origin-probe/`.

The runnable `examples/source-math/fractions.tex` release document contains one
page, 459 glyphs, nine rules and eight embedded Type1 font instances with Unicode
maps. The documented relative parenthesis mapping resolves beside the source.
Every position matches real TeX DVI, its complete PDF equals the verified debug
output, and the freshly rendered 144-DPI page has zero changed pixels. Manual
inspection confirms readable nested fractions/scripts, clean paragraphs and no
clipping or overlap. Native text extraction is stable; it deliberately differs
from unconfigured pdfTeX's control-character/absent CMEX text because this job
supplies explicit parenthesis mappings. Evidence:
`target/source-fraction-integration/product-final/`.

Formatting, strict workspace/all-target Clippy, all existing 30 Rust checks and
native debug/release builds pass. The WASM and TypeScript builds pass. The WASM
is 2,870,041 bytes, SHA-256
`df325d99371947c8c9bb144709ef44be98d6b212b1b5c70aa5dd5e9ae43cd356`.
All twelve public WASM/framed-LSP contracts pass. A further real framed session
checks completion, exact replacement ranges and hover for the six fraction
commands and delimiter, then exits zero with empty stderr. Evidence:
`target/conformance/frontend/source-fractions-final/` and
`target/source-fraction-integration/editor-final/`.

The full 1,985-entry selection remains 21 PASS, three REJECTED, one UNSUPPORTED
inspection contract and 1,960 UNADAPTED, with no new FAIL/ERROR/TIMEOUT/LIMIT
results. Strict exit 1 accurately reports that compatibility gap. The actual
kernel contract passes semantic shipout, reference text width and all 32 AUX
bytes; its native verification run takes 62.910 seconds. This remains a semantic
kernel contract: meaningful backend graphics specials still prevent claiming a
complete upstream article PDF. Evidence:
`target/conformance/runs/source-fractions-final/` and
`target/conformance/runs/kernel-source-fractions-final/`.

A current-host interleaved full CLI regression observation uses the same frozen
100-paragraph, 800-line, 20-page, 41,200-glyph plain-text source-PDF job. One
warmup and twelve samples per binary give medians 187.367 ms before and 186.884 ms
after. All 26 resulting PDFs match the frozen baseline bytes and all owned
process trees stop. This workload contains no math. These observations support
neither a general speedup claim nor a CPU/allocation/peak-memory claim.
Evidence: `target/source-fraction-integration/performance-final/`.

Cargo.lock is unchanged. No dependencies, committed test cases, workflows,
schedules or GitHub Actions runs were added. The full-engine goal remains
active: source radicals/accents, left/right and outer display layout, backend
graphics, insertions, persistent formats, complete editor/execution reuse and
unrestricted upstream compatibility are unfinished. Radical implementation and
bounded source-PDF allocation work proceed in separate managed worktrees;
their results are not part of this verified main release.

## Source radicals and bounded PDF display-list reuse, 2026-10-19

Source `\radical` now appends a targetable noad, scans a numeric 27-bit delimiter
code, then scans one ordinary math field. It follows TeX's numeric operand path,
including integer/list-query timing, rather than the character/delcode path used
by fraction delimiter scanners. Scripts following the field attach to the
radical. Layout uses cramped nucleus styles, actual symbol/extension parameters,
same TFM variant/recipe search, selected sign height as overbar thickness,
integer excess/clearance rounding and the correct sign shift. The resulting atom
has ordinary spacing without entering adjacent-character ligature processing.

The final main debug radical corpus has 69 genuine compatibility passes and ten
invalid-input preservation controls, with zero failures. Its 66 frozen cases
retain the complete verified worktree PDFs, SP payloads and query messages;
three additional actual pdfTeX fallback cases match geometry and dimensions.
All 23 selected radical raster pages are pixel-exact at 144 DPI. Coverage varies
all four styles, cramped/nested radicals, fractions, scripts inside/outside the
root, real boxed fields, numeric encodings and aliases, class-bit masking,
active characters, blank/relax/noexpand field scanning, selected CMSY signs,
actual CMEX recipes, and size/nullfont/missing-small fallback. Three accepted
synthetic CMSY metrics prove that an odd positive sign height makes a 3-SP bar,
while zero/negative sign heights paint no bar with TeX's resulting dimensions.

Eight original invalid inputs and two unfinished-nucleus cases reject
explicitly. The latter reach a managed AUX write before failure and preserve
both old AUX and PDF sentinels. One active-catcode generator error is preserved
and explicitly excluded; its corrected math-active source is a genuine pass.
Six independent extraction checks retain one initial logical sign slot per
radical, including many-piece recipes. The explicit private-use labels in those
checks identify glyph names and make no semantic Unicode claim. Evidence:
`target/source-radical-integration/{probe,supplement}/` and the attached
`pdf-performance` worktree's `target/source-radical-independent-audit/`.

Three successful public ShippedItem ownership probes exercise selected CMSY,
15-piece CMEX and restored-format radicals. Sign and overbar origins identify
the actual radical primitive; included/macro radicands and scripts retain their
own physical origins and expansion traces. Extensible pieces own their initial
logical slot once, with explicit empty ownership on the other pieces. These are
origin assertions, not geometry compatibility passes; their metric resources
contain nine installed CM files and one distinct cmr10 probe file. Evidence:
the attached `performance-profile` worktree's `target/radical-origin-probe/`.

The reusable `SourcePdfPages` owner and existing source-PDF rendering wrappers
now reuse immutable display lists. The CLI shares the lists already built
during font discovery with rendering. Retention is limited to 16 MiB of actual
vector capacity, including cache slots and owned glyph components. A successful
walk is required before retention; lists that do not fit fall back to the old
walk without cloning. Font/item/mapping validation, source origins, callbacks,
error ordering and publication policy remain at their existing stages.

A complete CLI allocator probe of the unchanged 20-page, 41,200-glyph job
measures 34,943 to 33,304 allocation calls and 16,188 to 15,788 reallocations.
Total requested allocation traffic decreases from 124,215,566 to 95,266,304 bytes
(28,949,262 fewer bytes). Peak tracked live requested storage increases from
11,526,898 to 18,800,339 bytes (7,273,441 more). These are counting-allocator
observations for complete source execution, font loading, rendering and
publication, not RSS or an engine speedup. The 3,127,702-byte PDF is identical.
All twenty page lists are borrowed across three passes, reducing inspected
complete CLI tree materializations from sixty to twenty.

A separate forty-page component/rule/special probe retains 22 lists at
16,378,816 capacity bytes and falls back for eighteen pages. Its 12,066,523-byte
PDF, positioned-item/origin/component identities, eighty ordered callbacks and
seven error strings equal the baseline. One owner works after missing-font and
handler failures, repeated successful renders and a rejecting special render.
The fraction/extensible-delimiter comparison retains all PDF bytes, extraction,
58 empty-ActualText pieces and both selected 72-DPI rasters. A publication
failure preserves the old output sentinel. All 23 owned verification job trees
stop. Evidence: the attached `source-pdf-profile` worktree's
`target/source-pdf-cache-probe/`.

The final combined release is SHA-256
`0a3c3e804fa5057ece0ba0afefc2ef34e162331b2ee129782607682382c102a5`.
Its separate 727-contract replay has zero failures: current fractions have 165
genuine byte/SP/message passes and fourteen controls; the earlier 284 cases now
have 282 genuine passes and two controls; all 183 corrected legacy PDFs remain
byte/SP-identical and both managed AUX/PDF sentinels survive; current radicals
have 69 byte/SP/message passes and ten controls. Of the earlier 282 successes,
281 PDFs retain their effective prior fraction-release bytes, while the newly
supported original radical matches its genuine saved DVI. All 255 saved
reference comparisons and the earlier metadata contracts pass. The earlier
left/right and outer-display documents remain explicit unsupported controls.

The replay preserves all 12,289 original evidence files and copied inputs;
all 727 new owned process trees stop. No reference or raster rerun is used to
claim a byte-identical replay. The excluded generator error remains classified
separately. Evidence: the attached `pdf-performance` worktree's
`target/final-radical-cache-release-replay/`.

`examples/source-math/radicals.tex` produces one page with 541 glyphs, sixteen
rules and ten embedded Type1 font instances with Unicode maps. All positions
match actual TeX DVI and its 144-DPI reference raster is pixel-exact. Its explicit
CMEX mapping yields exactly thirteen logical U+221A signs, one for each executed
radical; unconfigured pdfTeX text differs for those CMEX variants. Fresh combined
release radical and fraction examples retain their complete verified PDF bytes,
extracted text, font embedding and pixels. Manual page inspection confirms
readable roots/scripts/fractions, the tall extensible sign and clean paragraphs
without clipping or overlap. Evidence:
`target/source-radical-integration/{product-debug,product-final}/`.

Formatting, strict workspace/all-target Clippy, all existing thirty Rust checks,
native debug/release and WASM/TypeScript builds pass. WASM is 2,877,857 bytes,
SHA-256 `d71c3e232e2348dcd8cb78ad586eeb42887242e4ed6b0727169167db0de26844`.
All twelve public WASM/framed-LSP contracts pass; a further real framed session
checks radical completion, exact replacement ranges and updated hover, then
exits zero with empty stderr. The full 1,985-entry selection remains 21 PASS,
three REJECTED, one UNSUPPORTED inspection contract and 1,960 UNADAPTED, without
FAIL/ERROR/TIMEOUT/LIMIT additions. Strict exit 1 still reports the full gap.
The actual kernel contract retains semantic shipout, text width and all 32 AUX
bytes. Its 70.650-second native verification overlaps other correctness jobs
and is not a performance comparison. All 31 full-selection and three kernel
process trees stop. Evidence:
`target/conformance/{frontend,runs}/source-radicals-cache-final/`,
`target/conformance/runs/kernel-source-radicals-cache-final/` and
`target/source-radical-integration/radical-editor-final/`.

A subsequent quiet current-host comparison pins the pure-radical release
`730f4950...5614` before caching and the final combined release after it. One
warmup and twelve alternating measured pairs per workload retain every PDF byte
and every input/font hash. Observed median CLI subprocess start-to-exit times
are 117.047 to 118.208 ms for the complete twenty-page bulk job and 58.615 to
62.433 ms for the radical example. The median paired differences are -4.912 ms
and +3.665 ms respectively. These mixed/noisy results do not establish a runtime
improvement; the radical job has a larger observed median. The demonstrated
cache benefit is reduced allocation traffic, with increased bounded live
storage. Measurement excludes parent job startup/hash checks and cannot be
compared directly to the older conformance-harness wall times. All 52 children
exit and their owned job stops. Evidence: the attached `source-pdf-profile`
worktree's `target/source-pdf-cache-timing/`.

Cargo.lock is unchanged; no dependencies, committed test cases, workflows,
schedules or GitHub Actions runs were added. The full-engine goal remains
active. Source accents, left/right and outer display layout, graphics,
insertions, persistent formats, complete editor reuse and unrestricted upstream
compatibility remain unfinished. Accent implementation and independent review
continue in the compiler worktree and are excluded from this main checkpoint.

## Source math accents (2026-10-19)

The main source executor now scans and lays out `\mathaccent`. Its 15-bit code
honors the scoped current family, and its field uses the existing lazy,
category-aware math scanner. Conversion measures the cramped bare nucleus,
uses actual TFM skew kerns, and selects same-font accent variants by width.
Character scripts move inside the accent after that measurement; scripts on a
boxed/list nucleus remain outside. A lone accent group splices into its parent
as in WEB, so later scripts retain the accent's character behavior. The
selected physical glyph owns the initial logical accent slot once. Finite
depth, node and work limits and checked scaled-point arithmetic remain active.

The isolated implementation was checked against 98 accepted actual pdfTeX/DVI
cases, with exact positioned fonts, glyphs, sizes, rules and dimensions. Four
selected raster pairs are pixel-exact. Coverage includes all styles, nested and
wide accents, fraction and boxed nuclei, script transfer and group splicing,
scoped families, numeric/macro scanning, missing initial accents, width variants
and synthetic accepted TFM skew programs. The latter exercise first matching
instructions, skip/restart behavior, a noninitial restart and a missing skew
character. Three invalid oracle attempts are retained separately and do not
count as compatibility passes. The original 211 direct child PIDs exited;
that older helper did not record owned process trees.

An independent audit rederived those 98 comparisons and four rasters. It also
found a real mismatch: modern pdfTeX promotes a missing accent character to a
fatal error when `\tracinglostchars` exceeds two, whereas the first candidate
warned and published. The corrected implementation is imported from isolated
commit `8319880`, following `521918c` and `82c3a03`. Six additional actual
pdfTeX runs cover levels -1, 0, 1, 2, 3 and 4. The first four match geometry,
dimensions and warning counts and publish their new AUX bytes. Levels 3 and 4
reject after an explicitly staged AUX write and preserve the previous binary
PDF/AUX bytes, with a located primitive/expansion diagnostic. All twelve new
owned job trees stop. The rejected candidate and its evidence remain intact.

Three public source-ownership probes check initial versus selected accent
slots, included/macro nucleus and script origins, lone-group splicing and a
restored format. They are origin contracts, not geometry compatibility passes.
The independent main-debug replay pins SHA-256
`b2a99372e2c3f8b844aa1abebdf6a38663a27a6e1c3be40320de837860cc5ad5`:
98 original valid cases and four tracing recovery cases retain full PDF bytes,
SP payloads and normalized diagnostics. Three original invalid inputs and both
fatal tracing controls preserve existing outputs. All 107 owned replay job
trees stop and all 1,286 preserved evidence files remain unchanged. Evidence:
the attached compiler worktree's `target/source-accent-{reference,additional,skew}/`
and `target/source-accent-tracing-fix/`, and the independent verifier worktree's
`target/source-accent-{independent-audit,final-replay,main-debug-replay}/`.

The final main release is SHA-256
`4fbad53fead6ee85c2275a236febc89a336129bafa4dcc1241ec7ef0a8b5707c`.
Its complete 834-contract replay has zero failures: all 801 successful
contracts retain the full effective baseline PDF bytes and SP payloads,
including the earlier 699 successes and 102 accent successes. The remaining
33 rejection/unsupported preservation controls pass. Every complete
stdout/stderr pair matches after replacing only absolute case roots; no
meaningful prior diagnostic change is observed. These are accumulated
contracts, not a count of unique upstream documents. All 834 owned job trees
stop; 21,637 original evidence files, copied inputs, 77 source/helper bindings
and 211 explicit font/metric/encoding/Unicode bindings remain unchanged. Saved
actual DVI/raster evidence is reused without claiming new oracle or raster
executions. The earlier generator error remains excluded. Evidence: the
independent verifier worktree's `target/final-accent-release-replay/`.

The runnable `examples/source-math/accents.tex` and explicit CMEX/CMMI Unicode
map produce one page with 581 glyphs, two fraction rules and seven embedded
Type1 font instances with Unicode maps. Actual pdfTeX DVI positions match
exactly, and its DVI-positioned 144-DPI reference has zero changed pixels.
Manual inspection confirms readable simple/wide/nested accents, grouped and
character scripts, small fields, fractions and clean paragraphs. Extraction
retains eighteen initial accent marks; spacing circumflexes and reading order
follow the real source construction. Raw extraction differs from unconfigured
pdfTeX's CMEX/vector mappings and is not claimed as universal text equivalence.
Fresh release accent, radical and fraction examples retain all verified PDF
bytes, extracted text and pixels. Evidence:
`target/source-accent-integration/{product-debug,product-final}/`.

Three further invalid-mode checks exercise the explicit outside-math diagnostic
for encoded `\mathaccent`, `\delimiter` and `\radical`. Each reaches an AUX
write before failure, reports the actual source location and preserves both
existing files. These are rejection/publication contracts, not compatibility
passes. The first manual helper attempt checked the message in stdout; native
TeX messages correctly appear in stderr. That attempt remains intact and the
corrected check passes. Evidence:
`target/source-accent-integration/{outside-math,outside-math-final}/`.

Formatting, strict workspace/all-target Clippy, the thirty existing Rust
checks, native debug/release and WASM/TypeScript builds pass. WASM is 2,888,639
bytes, SHA-256 `0d7c558c742a140ae3c81260acc4a69bedb1ccbcd430bf0612dd7f64ba69dac6`.
All twelve public frontend contracts pass. A further real framed LSP session
checks mathaccent completion, exact replacement ranges and current hover,
then exits zero with empty stderr. The complete 1,985-entry conformance
selection remains 21 PASS, three REJECTED, one UNSUPPORTED inspection contract
and 1,960 UNADAPTED. Strict exit 1 continues to expose the full compatibility
gap. The actual LaTeX kernel/article contract retains semantic shipout, text
width and all 32 AUX bytes. Its 71.721-second native run overlaps correctness
jobs and is not a performance measurement. All 31 selection and three kernel
owned job trees stop. Evidence:
`target/conformance/{frontend,runs}/source-accents-final/`,
`target/conformance/runs/kernel-source-accents-final/` and
`target/source-accent-integration/editor-debug/`.

No dependencies, committed test cases or GitHub Actions work were added.
The full-engine goal remains active. Source left/right/middle delimiter groups
are being verified in the isolated compiler worktree and are excluded from
this accent checkpoint; outer display layout, graphics, insertions, persistent
formats, complete editor reuse and unrestricted upstream compatibility remain
unfinished. The earlier bounded PDF cache allocation result remains valid;
this accent milestone makes no additional performance claim.

## Scoped source fences and group queries (2026-10-19)

Source `\left`, `\right` and e-TeX `\middle` now execute scoped math lists.
The parser preserves separate infix-fraction segments across middle boundaries,
unsaves each completed fence group before starting the next one, and lets
queued `\aftergroup` tokens execute in that next scope. Operand expansion sees
the original group and list tail before these transitions. A completed fence
list becomes an inner atom with normal following scripts. Whole-body sizing
excludes the fences themselves, uses the containing style's axis and TeX's
divide-before-multiply factor rounding, and reuses actual variants/recipes.
First-pass glyph styles and second-pass spacing styles advance independently;
middle/right boundaries restore the original containing style in both passes.

Stored source-group metadata also implements `\currentgrouptype`, independently
of closure dispatch and existing adjusted-mark handling. Actual pdfTeX checks
cover bottom/simple/explicit, stored/direct/nested/shifted/shipout hboxes,
vbox/vtop, discretionary, output, math-field, inline-math and fence groups.
The artificial native-frontend scope is simple group 1; unimplemented source
group kinds are not claimed as complete e-TeX support.

Isolated commits `7fbf204` and `28d5442` pass 54 actual pdfTeX/DVI geometry and
dimension cases, four pixel-identical selected raster pairs, and three public
ownership probes, including restored extensible signs. Coverage includes all
styles, nested/multiple middle boundaries, segmented fractions, invisible
delimiters, recipes and a one-SP factor-rounding threshold pair. Fourteen
exports initially lacked explicit CMEX Unicode mappings; an intermediate
duplicate-map attempt also rejected. Those resource failures are retained and
excluded from compatibility passes; the corrected explicit mappings produce
all 54 exact results without an engine geometry change.

An independent audit reparses those 54 actual DVI/PDF comparisons and four
rasters, then adds twelve actual pdfTeX cases with exact geometry and messages.
Two initial sum cases require explicit CMEX summation mappings; their separate
retries are exact and the original resource failures stay intact. Six original
parser/group cases pass fresh and restored execution; fourteen actual-invalid
parser inputs remain rejection controls. Three ownership scenarios verify
initial logical slots once, explicit empty extensible-piece ownership and
physical boundary versus nucleus/script origins. These API/origin checks are
reported separately from geometry compatibility counts.

That audit found an undefined delimiter control reporting "missing delimiter"
instead of the real undefined-control error. Narrow fix `e50df444` preserves
the expanded token's frozen state and uses the ordinary undefined-command
diagnostic, physical origin and expansion trace. Sixteen fresh actual pdfTeX
controls cover three valid noexpand/alias cases and thirteen invalid operands;
all invalid native jobs preserve preexisting PDF/AUX bytes after staging an
AUX write. All sixteen public origin probes pass. Independent source-byte
slices verify the outer call, included undefined token and both nested macro
call/definition traces. Frozen noexpand, known nondelimiter and numeric-error
ordering remain unchanged. The corrected binary retains all 66 prior valid
PDF bytes and actual-DVI SP geometry/messages; the independent replay stops
all 120 owned job trees. Old binaries and diagnostic-gap evidence are preserved.
Evidence: compiler worktree `target/source-fence-{reference,parser,diagnostic-probe}/`
and verifier worktree `target/source-fence-independent-{audit,diagnostic}/`.

The main debug binary is SHA-256
`ec253a1ae8f633c1a99c188148e8855251cad3838ad7127b288a08c543ec6df1`.
Its effective 69 geometry contracts retain exact PDF bytes, SP payloads,
actual saved DVI comparisons and diagnostics; sixteen rejection/preservation
controls pass. The original earlier left/right document is independently
promoted only after matching its actual DVI, not by changing its source.
Main public probes check six parser sources fresh/restored, fourteen invalid
API controls, sixteen diagnostic origins and three fence ownership scenarios.
All 132 recorded debug owned jobs stop. Release public probes repeat those
contracts with exact outputs, 85 unchanged TFM bindings and all 46 owned jobs
stopped. Evidence: verifier worktree `target/source-fence-main-debug-replay/`
and `target/final-fence-release-replay/public-release/`.

The final main release is SHA-256
`1593e1e5f487509325de28748fd20a64fc230f29bacc63f28cb77f946e631717`.
All 919 CLI contracts pass: 871 genuine saved-oracle successes retain full
effective baseline PDF bytes and SP payloads, and 48 rejection/unsupported
preservation controls pass. Complete diagnostics retain 918 pairs. The sole
intentional change promotes the original `source-unsupported-delimiter` input
to a real PDF/dimension success, verified against its unchanged actual DVI;
no source rewriting or unexpected diagnostic change is used. Accumulated
contracts are not a count of distinct upstream documents. The replay preserves
32,646 prior evidence files and copied inputs, 77 source/helper bindings and
212 explicit font/metric/mapping bindings. All 919 CLI and 46 public owned jobs
stop. It reuses saved actual oracle/raster evidence without claiming new
executions; the original generator error remains excluded. Evidence: verifier
worktree `target/final-fence-release-replay/{completion,summary}.json`.

`examples/source-math/fences.tex` produces one page with 499 glyphs, seven
rules and seven embedded Type1 font instances with Unicode maps. All actual
TeX DVI positions match and the 144-DPI reference has zero changed pixels.
Manual inspection confirms nested/scripted fences, segmented fractions, null
and middle delimiters, restored style/family choices, tall assembled
parentheses/braces and clean paragraphs without clipping. Poppler extraction
retains exactly 22 painted logical delimiters, including five middle bars;
the invisible left boundary contributes none. Unconfigured pdfTeX's CMEX text
differs and is not used as a semantic text oracle. Fresh release fence, accent,
radical and fraction examples retain all verified PDF bytes, text and pixels.
Evidence: `target/source-fence-integration/{product-debug,product-final}/`.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. WASM is 2,898,580 bytes,
SHA-256 `74ce5a518a2750da97cb51007b8298fdd53c1bc4cb6e782a89568b31990ca5b2`.
All twelve public frontend contracts pass. A further framed LSP session checks
left/middle/right/currentgrouptype completion, exact replacement ranges and
hover; it exits zero with empty stderr. The full 1,985-entry inventory remains
21 PASS, three REJECTED, one UNSUPPORTED inspection contract and 1,960
UNADAPTED, with no new FAIL/ERROR/TIMEOUT/LIMIT. Strict exit 1 still exposes the
gap. The real kernel/article contract retains semantic shipout, text width and
all 32 AUX bytes. Its 71.454-second native run overlaps correctness jobs and
is not a speed comparison. All 31 selection and three kernel owned job trees
stop; the older frontend helper records three direct child exits, without
owned-tree metadata. Evidence: `target/conformance/{frontend,runs}/source-fences-final/`,
`target/conformance/runs/kernel-source-fences-final/` and
`target/source-fence-integration/editor-debug/`.

No dependencies, committed test cases or GitHub Actions work were added.
Outer displays, equation numbers, graphics, insertions, persistent formats,
complete editor/compiler reuse and unrestricted upstream compatibility remain
unfinished. The full-engine goal stays active.

## Parallel local compiler profiling (2026-10-19)

A separate worktree profiles the real kernel initialization and restored article
job with std-only temporary instrumentation. One optimized phase-only run takes
62.28 seconds process wall, including 52.216 seconds initialization, 20.3 ms
capture, 30.8 ms restore, 211.2 ms job execution and 9.411 seconds diagnostic
reporting. A second instrumented run takes 65.06 seconds; its allocator/counter
overhead prevents interpreting that difference as a speed comparison. Both
retain normalized diagnostics, actual-oracle AUX bytes, semantic shipout and
residual-token contracts. All eight owned process records are terminal and
the temporary product instrumentation is removed after source snapshots and
patches are preserved.

Initialization executes 29.165 million macro calls. Only 503,957 tokens are
scanned directly from files, versus 235.761 million body tokens, 185.451 million
argument tokens and 42.850 million replay tokens. Body/argument replay accounts
for 89.88% of the budgeted work; scanner-only timing would misidentify the main
workload. The allocator observes 139.308 million allocations, 28.729 million
reallocations, 33.628 GB cumulative requested storage and approximately 97 MB
peak live requested storage; these are not RSS figures. Provenance reuses
98.865% of its lookups through existing identity/tail paths, so a larger cache
is not justified by this evidence alone.

Diagnostic reporting rebuilds line indexes 14,671 times and rescans 10.594 GB;
measured index construction takes 8.376 of 9.181 reporting seconds in the
instrumented run. The top three parameter-ignoring macros account for 7.305
million calls. Bounded diagnostic-index reuse and generic unused-argument
storage avoidance are therefore being implemented and independently measured
in separate worktrees. Those optimization candidates are excluded from the
current main fence checkpoint. No engine speedup is claimed from profiling.
Evidence: profile worktree `target/source-kernel-profile/{REPORT.md,summary.json}`.

## Combined macro and diagnostic optimizations (2026-10-19)

Verified fence snapshot `eda8e0ea` preserves the preceding milestone before
integration. Independent commits `d58b661` and `136b132` now compose on that
baseline; the seven-file change preserves corrected source fences and scoped
group queries. The only merge conflict came from whole-file CRLF differences;
normalizing all three inputs allowed a conflict-free semantic merge. Main HEAD
and its empty index remain unchanged. Evidence:
`target/source-performance-integration/import-plan.json`.

Windows worktrees exposed automatic line-ending conversion of the embedded
article class and the existing shipout golden TSV. `.gitattributes` now preserves
exact Git bytes for embedded TeX resources and conformance fixtures, including
resources already stored with CRLF. An explicit `core.autocrlf=true` filter probe
reproduces conversion for the LF class/golden before the change and preserves
all three representative Git payloads afterward. Working resource/fixture bytes
remain unchanged, so verified binaries and execution offsets remain bound to
the same inputs. A further filter/working-file check confirms exact Git bytes
for all 43 protected tracked inputs. Evidence:
`target/source-performance-integration/{checkout-bytes-*,all-protected-byte-check}.json`.

The diagnostic cache retains at most 4 MiB of actual line-offset vector capacity
and 64 immutable source snapshots per report batch. Hash-table metadata is
additional; borrowed source text is not duplicated. The independent combined
probe confirms the byte cap, entry cap, oversized fallback, empty batch,
repeated-path snapshots, Unicode/invalid locations and warning/note/fatal order.
Nine CLI batches preserve complete stdout/stderr, exits and PDF/AUX behavior.
Fatal jobs preserve staged output sentinels; successful diagnostic publication
retains its existing nonzero exit behavior. These are robustness contracts,
separate from compiler compatibility passes.

Macro definitions derive an immutable body-parameter usage mask. Unreferenced
mandatory undelimited operands still execute the same raw scanner, restrictions,
origin tracking and budgets; only saved argument storage is omitted. Delimited
operands and the first optional operand retain their old capture paths. Twelve
fresh CLI controls retain complete baseline diagnostics and exits: eight actual
valid TeX controls and four actual invalid controls. Nine public API controls
retain tokens, origins, traces, budget errors and two independent restored-format
jobs. The independent source audit checks all constructors, scanner branches,
fence/group state and diagnostic identity/capacity paths. All 54 owned audit
job trees stop. Evidence: verifier worktree
`target/source-combined-independent-audit/`.

The isolated unused-argument allocation workload reduces allocations from
102,160 to 52,161, reallocations from 40,128 to 128 and cumulative requested
storage from 38.63 MB to 7.11 MB. It adds a small shared-empty-argument/field
cost; those counters do not measure engine wall time. One quiet full-kernel
pair observes 75.372 seconds baseline and 66.109 seconds candidate, 12.29%
lower in that single observation. Execution counts, traces, normalized complete
transcripts, article AUX and semantic shipout agree; only the separately checked
`texsys.aux` UTC minute differs. The independent audit preserves this narrow
interpretation. Evidence: profile worktree `target/source-unused-arguments/` and
verifier worktree `target/source-unused-argument-independent-audit/`.

A separate diagnostic-cache kernel pair observes 73.329 seconds baseline and
44.434 seconds candidate. Complete diagnostics, semantic shipout and article
AUX match, with only the explicitly reconstructed `texsys.aux` minute differing.
That unusually large gap exceeds the previously measured line-index cost and
needs repeated measurements before attribution; it establishes neither the
whole cache benefit nor a general engine speedup. Independent review verifies
the retained contracts and distinguishes the effective combined catalog counts
from a single clean full-suite run. Evidence: diagnostic worktree
`target/source-diagnostic-cache/evidence/` and verifier worktree
`target/source-diagnostic-cache-independent-audit/`.

The combined release is SHA-256
`9394a9a1bc739d4b4df041e55360e3ab8882bc0f41fe651984e88b0c4bf68e5b`;
its matching public-probe core is SHA-256
`3146d72b84efa22c3e3451e0286f293ab0a69344c3d3731ac91bcdd4a2568afa`.
Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. WASM is 2,901,360 bytes,
SHA-256 `6fcb70bb000479da1361e9bbb3705bd123dc641ec6d217ab15fac2f9c1a32013`.
All twelve public frontend contracts and the four-command framed LSP session
pass. Fresh four-example PDFs retain exact bytes, extracted text, saved actual
DVI geometry and zero changed 144-DPI pixels. A fresh 96-DPI fence render is
manually inspected for nested/scripted/segmented math, tall assembled signs and
paragraph collisions; all seventeen product/review owned trees stop. Evidence:
`target/source-performance-integration/{build,product-final,editor-debug}/` and
`target/conformance/frontend/source-performance-combined/`.

The clean full 1,985-entry selection retains 21 PASS, three REJECTED, one
UNSUPPORTED inspection and 1,960 UNADAPTED, with strict exit 1 exposing that gap.
The real kernel/article contract passes with matching semantic page, text width,
managed AUX and residual tokens. Its 69.497-second run overlaps correctness
work and is not a performance sample. No dependencies, committed test cases or
GitHub Actions work were added. Outer-display work remains isolated and is not
included in these results. Evidence:
`target/conformance/runs/{source-performance-combined,kernel-source-performance-combined}/`.

The final combined release replay passes all 919 CLI contracts: 871 genuine
saved-oracle successes retain exact effective PDF bytes and SP payloads; 48
rejection/unsupported controls retain their output-preservation behavior.
All 919 complete diagnostics match the verified fence baseline, with no
promotion or reclassification. The final read-only rehash confirms 43,851
prior evidence files and copied inputs unchanged, with 284 explicit font/map/
encoding/metric bindings and 77 source/helper bindings. Matching-core public
fence probes retain six valid sources fresh/restored, fourteen invalid API
controls, sixteen origins and three ownership scenarios. All 965 CLI/public
owned trees stop, and the hashing driver exits zero. Saved actual oracle/raster
evidence is reused; new macro/cache robustness checks remain outside those
geometry counts. Evidence: verifier worktree
`target/final-combined-performance-release-replay/{completion,summary}.json`.

## Source displays, equation numbers and paragraph continuation (2026-10-20)

Isolated commit `10eb6d0` adds real outer display entry/exit, equation numbers,
paragraph interruption/resumption and output-routine math suspension. Main
composition `4457040` preserves both audited performance patches and the verified
fence baseline. Opening and closing math shifts follow their distinct raw and
expanded scanning rules. Closing expansion sees the popped semantic nest while
the appropriate math-shift scope is still live; number conversion, group unsave
and aftergroup ordering match TeX. Equation numbers use their own text-style
list and `\everymath`. The resumed paragraph retains its shape, advances
`\prevgraf` and avoids repeated indentation, `\parskip` and `\everypar`.

The author verifies fifty actual pdfTeX geometry/message comparisons across
49 distinct sources; the explicitly mapped summation repeats a basic case.
Cases cover normal/short skips, paragraph shapes, empty/visible final lines,
active glue orders, crowded numbers, signed/zero widths, all shrink orders,
hooks, nested math and output. Four actual raster pairs have zero changed
pixels; eight prior inline/fence/accent examples retain exact PDF bytes and SP
geometry. Four provenance/format controls and thirty existing Rust checks pass.
All 172 author-owned process records stop; ten failed mapping/fixture/harness
setup attempts are retained and excluded from successes. Evidence: compiler
worktree `target/source-display-math/{REPORT.md,summary.json}`.

Independent candidate checks verify fourteen genuine actual-pdfTeX valid
controls with exact glyph/rule SP geometry, dimensions and mode/group/family/
prevgraf messages. Six actual-invalid controls reject while preserving staged
PDF and managed AUX; the shell-write guard is separately classified because
the no-shell oracle returns zero. Conditional-generated second dollars probe
the precise popped/restored nests, equation-number hooks and scopes, outer/
number aftergroup ordering, resumed noexpand, hanging continuation and active
versus inactive flex order. Output callbacks run before queued `\everydisplay`
tokens, including a callback that constructs a nested display and globally
changes family. All 44 owned trees stop. An initial missing-delcode fixture
attempt is retained, and a noexpand alias-to-dollar case is correctly classified
valid after checking the actual oracle. Evidence: verifier worktree
`target/source-display-independent-audit/`.

The original previously unsupported display input is preserved byte-for-byte,
SHA-256 `a919eb8cae8d08b9a57b90541830915ed888f9d53229377a852a486b1366f82d`.
Its original actual DVI is SHA-256
`7778d4a84984cf7bc63cc4f7e84d710b0eddc45c79d5a30c8d9a43c57bd5d5e3`.
The isolated candidate produces one page/three glyphs with zero SP mismatches.
Old rejection logs and all twelve original files remain intact; no source
rewriting or new oracle is used to promote it. Evidence: verifier worktree
`target/source-display-broad-replay-preparation/original-promotion.json`.

Main release is SHA-256
`3373d81a46e4f1871a8b9f7db45361107cf389fe9e175d3208d14f7e1ca50187`,
matching public-probe core SHA-256
`04f7a0d78c2d36bdbafd29b771b60210061ff1e5379d19f495d243458e5cb898`.
Formatting, strict workspace/all-target Clippy, thirty Rust checks, native
debug/release and WASM/TypeScript builds pass. WASM is 2,920,542 bytes, SHA-256
`64ff9f4bfe89c0655074c7efa33461b6e10099eac30a4388ee0bef21c3acce3e`.
All twelve frontend contracts and 21 completion/hover commands in a 44-request
framed LSP session pass. Main fresh/restored equation-number origin/format
probes and the retained fence public checks pass with all 48 owned trees stopped.
The additional twelve unused-argument CLI controls, nine origin/budget/format
API controls and nine diagnostic/publication pairs remain exact; all 39 owned
trees stop. Six cache modes inherit their previous actual probe results only
after equality of all three cache source files is proved. Evidence:
`target/source-display-integration/{build,editor-debug}/` and verifier worktree
`target/{final-source-display-release-replay,source-display-performance-audit}/`.

The new `examples/source-math/displays.tex` produces one page with 702 glyphs,
five rules and six embedded Type1 instances with Unicode. It matches its actual
saved DVI at every SP and the exact 144-DPI reference at every pixel. Manual
inspection of a fresh main 96-DPI render confirms centered formulas, both
equation-number sides, summation limits, segmented fences, short spacing and
hanging paragraph continuation without clipping/collisions. Fresh display,
fence, accent, radical and fraction PDFs retain all verified bytes, extracted
text and pixels. All 21 product/review owned trees stop. Evidence:
`target/source-display-integration/product-final/`.

The complete 1,985-entry inventory still reports 21 PASS, three REJECTED, one
UNSUPPORTED inspection and 1,960 UNADAPTED; strict exit 1 exposes that remaining
gap. The real kernel/article semantic/AUX contract passes, with all 31 selection
and three kernel owned trees stopped. The 57.204-second kernel run overlaps
correctness work and is not a performance comparison. No new dependencies,
committed test cases or GitHub Actions runs were added.

A separate unchanged real-kernel/standard-article source-PDF probe executes
ordinary paragraphs, inline math, a display and equation number through
`\end{document}`. Painting then rejects the actual first backend header
`header=l3backend-dvips.pro`. The actual pdfLaTeX oracle produces one DVI page,
211 glyphs, no rules and that one special. Native preserves existing PDF/AUX;
this is not a PDF compatibility pass. All three build/native/reference owned
trees stop. The 68.03-second native job is not a timing sample. Required backend
resource execution and source insertion/adjustment work remain isolated; no
header whitelist or no-op acceptance is introduced. Display alignments, TeXXeT,
complete font/document ecosystem behavior and persistent disk formats remain
unfinished. Evidence: compiler worktree
`target/source-display-real-document/{REPORT.md,summary.json,reference-analysis.json}`.

The final main release replay passes all 990 CLI contract runs: 936 genuine
geometry runs retain exact PDF bytes, SP payloads and expected diagnostics;
53 failure/unsupported preservation controls and one separately classified shell
guard pass. The prior 919 become 872 genuine successes and 47 controls only
after the unchanged original display matches its actual DVI. All other 918
historical diagnostic pairs remain unchanged. The author's fifty runs include
49 distinct cases; the mapped summation duplicate remains explicit. Four new
origin/format cases and the retained fence public checks pass, and all 1,038
owned trees stop. The final check rehashes 6,855 directly consumed files/
88,500,519 bytes and binds 78 current source/helper files plus 427 explicit font/
mapping/metric resources. The prior sealed 43,851-file manifest and completed
full-rehash proof remain bound without claiming another transitive rehash.
No new oracle, raster or kernel executions are claimed by that replay.
Evidence: verifier worktree
`target/final-source-display-release-replay/{completion,summary}.json`.

## Source vertical adjustments and editor math nests (2026-10-22)

Source commits `19507f9`, `e721455` and `4f40b46` implement scoped ordinary
`\vadjust`, pdfTeX's optional `pre`, and actual opening-brace scanning through
relax meanings. Immediate list migration preserves marks, stored-box opacity,
paragraph/direct-box ordering, display equation numbers and previous depth.
Insertion class page planning remains a separate unfinished gate.

Independent ordinary-adjustment checks cover fourteen genuine CLI/DVI cases,
including two real pdfTeX format dump/reload comparisons. They also check
physical origin DAGs, six restored API jobs, copy/unboxing isolation, exact raw
token budgets and nested error locations. Five raster scenarios over seven
pages match pixels and extracted text; four pages were manually inspected.
Two actual-invalid preservation controls, an explicit pre guard and unsupported
math prerequisites are separately classified. The pre/relax follow-up has
seventeen genuine exact-SP/message cases, six concrete brace-scanning
counterexamples, six restored API jobs, exact budgets, and five raster scenarios
over eight pages. The audit found the relax-scanning gap before integration;
the narrow fix passes those counterexamples. One invalid oracle setup fixture
is excluded. Evidence: `target/resume-independent-verification/` ordinary and
pre/relax completion seals. These are distinct audits, not a sum of unique
engine features or all TeX programs.

The raw editor parser now gives direct literal text-box and adjustment bodies
independent math-delimiter nests. It retains ordinary brace and local math
errors instead of closing an enclosing formula from inside a nested text list.
Thirteen manual raw-source cases and a framed LSP session check nested boxes,
pre material, comments, templates, invalid delimiters, hover, completion,
versioned errors and recovery. A first helper incorrectly waited for a nonempty
diagnostic list; that setup failure and its stopped process remain recorded.
The corrected session exits cleanly. This remains raw analysis under ordinary
catcode assumptions, without alias expansion or semantic mode inference.

Integrated release SHA-256 is
`5855add1c5f0ed32a7938dc036f6abef51f0c403d79389522c77f692303c6ccf`.
Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. WASM is 2,929,678 bytes,
SHA-256 `9943a601ac78b12229e3ed9a346e896e7bd83de40fbfe2410eeff8a01819d26b`.
All twelve current frontend contracts pass. The full 1,985-entry selection still
reports 21 PASS, three REJECTED, one UNSUPPORTED and 1,960 UNADAPTED; strict exit
1 exposes the gap. The real kernel/article semantic/AUX contract also passes.
These overlapping correctness jobs are not performance samples. Cargo.lock
is unchanged; no new dependencies, committed tests or Actions runs were added.

The independent frozen-main replay recorded 47 CLI probes: 41 genuine
actual-DVI geometry/message cases, five meaningful preservation controls and
one excluded active-character setup fixture. The original seal grouped that
fixture with preservation controls; this correction excludes it from current
contract counts. All 38
available previous-candidate PDF pairs retain identical bytes, and two probes
linked against the matching main core verify origin/format/budget behavior.
The original pre guard is promoted only after matching its actual DVI. All 54
owned replay jobs stop. Evidence:
`target/resume-independent-verification/main-adjust-replay/summary.json`.

`examples/source-adjustments/main.tex` produces one page with 647 glyphs and two
embedded Type1 instances with Unicode mappings. Every glyph position and the
144-DPI raster match its actual DVI-based reference; Poppler extraction matches
after whitespace normalization. The final page was manually inspected for
spacing and overlap. Existing display, fence, accent, radical and fraction
examples retain exact PDF bytes and actual DVI geometry. Evidence:
`target/resume-adjust-integration/{final-build,products,final-product}/`.

The former `pdf-performance` verifier checkout and its ignored historical
oracles are absent at this checkpoint. Earlier recorded 990-run results above
remain historical; this milestone does not claim to have freshly replayed them.
The manual geometry inspector, now available as
[`latech.scripts.inspect_source_pdf.main`](CONFORMANCE.md#compare-classic-dvi-files),
replaced the missing helper. The original inspector was checked against five surviving actual DVI/product
pairs, with zero glyph/rule SP mismatches, and explicitly rejects malformed or
unsupported inputs. A separately recorded union of the surviving product glyph
maps covers 61 names; it is not the missing historical expanded CMEX map and
does not establish complete CMEX coverage. Evidence:
`target/resume-reference-recovery/`. All retained owned process records in the
new checks stop; setup failures remain distinct from compatibility results.

## Source insertion planning, splitting and output extraction (2026-10-22)

Source commit `3c8f4c3` completes the insertion pipeline for classes 0 through
254: insertion-group execution, immediate horizontal migration, page accounting
for existing class boxes and count/skip/dimension values, winning-break
snapshots, shared vertical splitting, class-box extraction and held-list replay.
Captured split settings, split marks, box save levels and positive/negative
holding modes retain their actual TeX semantics. An empty insertion map takes
the ordinary box path without allocating migration lists.

The author verifies forty genuine insertion cases (eighteen primary cases plus
twenty-two additional sources), thirteen actual-invalid preservation controls
and two separately excluded oracle setup attempts. Twenty-three prior ordinary
adjustment PDFs retain their bytes, two former unsupported cases are promoted
only with actual DVI proof, and twelve pre-adjustment cases remain exact.
The independent audit rechecks eighteen genuine actual-DVI cases and two
actual-invalid preservation controls. Its API probes cover physical origins and
DAGs, six restored jobs, immutable payload isolation and exact raw token budgets
of 279 fresh and 30 restored, plus one-token-low errors. Five adversarial raster
scenarios over fourteen pages match pixels and extracted text; three pages were
manually viewed. All 69 independent owned jobs stop. The author and independent
primary cases overlap and are not summed as unique compatibility coverage.
Evidence: compiler worktree `target/source-insertions/insertion-three/` and
`target/resume-independent-verification/insertion-three-completion.json`.

Integrated release SHA-256 is
`cad0aff23056cc167486968b24dcbcdc39673f776a2483e05ae3aafa3b6155d8`,
with matching public-probe core
`6cd4a55396caac8440a8fe5affed09e6f59b7b9aba1c9b0ff045dc8acacbacda`.
The independent main replay passes 66 contracts: 59 genuine actual-DVI geometry
and message cases, four actual-invalid preservation controls and three controls
which stop at unfinished math prerequisites. The invalid active-character setup
probe from the previous replay is excluded entirely. Three matched-core API
probes pass; all 74 owned jobs stop. Fifty-six PDF pairs are checked against
their appropriate verified baseline. Two old `fi`/`ffi` files predate extraction
metadata changes; additional fresh runs of adjacent checkpoint `5855add1` give
exact bytes for both. Evidence:
`target/resume-independent-verification/main-insertion-replay/` and
`target/resume-insertion-integration/previous-current-math/`.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. Additional editor metadata
passes its own formatting, strict Clippy and debug/release LSP builds. WASM is
2,971,933 bytes, SHA-256
`a1fe1c57097e8e2c36059e20b3a082cdfac1d52dfe1ebad4191d12121464991a`.
All twelve frontend contracts pass, as do seventeen manual raw-source cases and
twelve framed LSP requests covering adjustment/insertion hover, completion and
diagnostic recovery. Raw literal insertion bodies preserve independent math
nests after a literal integer or one control-sequence class operand; this does
not execute aliases or expressions. The full inventory still reports 21 PASS,
three REJECTED, one UNSUPPORTED and 1,960 UNADAPTED, with strict exit 1. The real
kernel/article semantic/AUX contract passes. Cargo.lock is unchanged; no new
dependencies, committed tests or GitHub Actions runs were added.

`examples/source-insertions/main.tex` renders four pages, 1,104 glyphs and three
rules with three embedded Type1 font instances and Unicode maps. Its two
insertion classes, three numbered footnotes and split continuations, inline and
display math, equation number and page footers match actual TeX DVI at every SP.
All four 144-DPI rasters match the DVI-normalized reference at every pixel;
Poppler extraction matches after whitespace normalization. All four pages were
manually inspected; release PDF bytes equal the inspected debug result.
Evidence: `target/resume-insertion-integration/{product-debug,product-final}/`.

The author's separate 25-page, 8,672-glyph, 25-rule release workload matches its
actual DVI, and five repetitions retain identical PDF bytes. Its median
137.29 ms includes owned-process launch, font reads and PDF publication under
overlapping work. This is a representative supported-workload observation,
not an isolated or comparative engine speedup. Backend interpretation and the
remaining full document/font/math/editor compatibility gates stay open; this
milestone does not narrow the full-engine objective.

## Native dvips resource execution and real article PDF (2026-10-22)

Backend commit `7a66e12f` implements a bounded native PostScript VM and explicit
resource capabilities. It executes installed `tex.pro` and discovered headers,
then their actual `@start`, `bop`, `a`, `p`, `v`, `eop` and supported hook code.
Header identity never substitutes for execution. Source glyphs use one `a`/`p`
invocation each; this does not reproduce dvips string batching or establish
general PostScript/dvips compatibility. Default source-special rejection,
the 16-MiB display-list cache and failure-before-publication remain intact.

The author passes 65 controls: 36 successful programs and 29 preservation
rejections. Eleven genuine TeX/DVI/dvips/Ghostscript positive pipelines cover
fourteen paint effects plus two checkerboard mask polarity/orientation cases.
Those driver comparisons preserve 600-DPI quantization differences; they are
effect/text comparisons, not exact raster passes. A separate two-page native
baseline retains exact default PDF bytes and raster pixels. All 250 author
owned jobs stop. Evidence: backend worktree
`target/source-backend-reference/final-review.json`.

The independent audit passes nine semantic controls, three actual-invalid
preservation checks and one actual-valid bounded-work rejection. Three earlier
silent-paint regressions are exercised through real dvips/Ghostscript output.
The independent real article contains 211 glyphs: every glyph's ordered font,
size and scaled-point position equals actual DVI; managed AUX bytes match.
The actual DVI header event is explicitly validated and executed by the reference
pipeline. Native output matches a DVI-normalized reference using Ghostscript's
actual embedded fonts at every pixel at 144 DPI. This normalization changes the
reference glyph codes and positions and is documented separately from untouched
dvips output. TeX Live Poppler extraction matches byte-for-byte in both normal
and raw modes. pypdf alone has differing word spacing; removing whitespace
matches character content but is a weaker, separately recorded observation.
Native and untouched reference pages were manually viewed. All 53 independent
owned jobs stop. Evidence:
`target/resume-independent-verification/backend-v10-completion.json`.

The combined insertion/backend MAIN build has release SHA-256
`b9968304ea6ce42f44eadc0118466d87193f95ddc69ad952e8f1028a530756eb`.
Its replay passes 59 genuine actual-DVI cases, seven preservation controls and
three matching-core origin/format/budget probes. The same thirteen backend
controls pass against this exact combined binary. The public
`examples/source-latex/main.tex` inputs the actual kernel through its supplied
initialization source, renders the standard article, and produces exactly the
independently verified PDF and AUX bytes. All 211 DVI glyph positions, the
144-DPI normalized raster and both Poppler extraction modes remain exact. The
new native page was manually inspected for readable paragraphs, inline math,
display/equation-number placement and its footer. The four-page insertion
example also retains its previously inspected exact PDF bytes. Evidence:
`target/resume-backend-integration/{runtime-review.json,main-replay,backend-controls}`.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and actual WASM/TypeScript builds pass. All twelve framed
LSP/WASM contracts pass. The first frontend observation retained an obsolete
hover-wording assertion and reported eleven of twelve; the existing manual
helper now requires the actual default-rejection and bounded resource execution
description, while retaining the real compiler rejection check. That rerun
passes all twelve. Cargo.lock is unchanged; no dependencies, new committed
tests or GitHub Actions runs were added. Earlier 990-run records remain
historical. These correctness runs establish no engine speedup or full
LaTeX/package compatibility claim.

## Source math choices, vertical centers and wider real-kernel probes (2026-10-22)

Source commit `76f71ee6` executes all four math-choice bodies in group 13 and
constructs real vcenter lists in group 12. Conversion selects the current style's
choice list, preserves its following style and ligature behavior, and centers
vertical boxes on the selected symbol-font axis. Selected deferred file nodes
retain delayed expansion and source origins. Unselected bodies still execute
their immediate effects and errors. The independent audit found and fixed an
early range rejection: a legal stored/measured large vcenter can have a wider
height-plus-depth intermediate before halving, while both final fields fit.
The corrected implementation retains the wide intermediate and checks the final
fields. Shipping a huge page remains a separate actual-TeX error.

The author checks 45 genuine actual-DVI cases and twelve actual-invalid
preservation controls. Its 98 prior controls retain 75 applicable PDF byte
pairs, with former prerequisites promoted only after real DVI proof. The
independent final audit passes 21 genuine cases and four actual-invalid
preservation checks. Six raster scenarios across seven pages match at every
pixel at 144 DPI. Five raw-text scenarios match; a radical-font case retains an
explicit native square-root Unicode versus reference `p` mapping difference.
The matched-core API checks physical glyph/write origins, acyclic provenance,
six independent restored jobs, selected deferred warning ownership, exact fresh
and restored raw budgets of 455 and 34, one-token-low failures, and the actual
source error in an unselected branch. All 215 retained independent owned jobs
stop. Author and audit cases overlap and are not added as unique coverage.
Evidence: compiler worktree `target/source-math-choice-vcenter/` and
`target/resume-independent-verification/math-choice-vcenter-four-completion.json`.

Integrated release SHA-256 is
`ce0f90bca1c8684f73e4b1422b39bc215927d400e26931900cdd41942d3fc124`;
matched core is
`80f67d00340c3c30e02c00112795aa67c021637db399d76dd5197db3a5d8de73`.
The independent MAIN replay passes 88 distinct contracts: eighty genuine
actual-DVI/SP/message cases and eight actual-invalid preservation controls,
plus four matched-core API probes. All 98 owned replay jobs stop. Seventy-five
PDF pairs are compared against their appropriate verified baseline. The older
fi/ffi extraction differences remain explicitly attributed to display checkpoint
`3373d81a`; those historical files are not called adjacent checkpoints.
Evidence: `target/resume-independent-verification/main-math-construction-replay/`.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. All twelve frontend
contracts, 25 raw-source cases and sixteen framed LSP requests pass. Direct
literal vcenter bodies have independent raw math nests; choice bodies remain
source structure without selecting or executing branches. WASM is 2,982,322
bytes. Cargo.lock remains unchanged and no dependencies, new committed tests
or GitHub Actions runs are added. The author's full catalog remains 21 PASS,
three REJECTED, one UNSUPPORTED and 1,960 UNADAPTED; historical 990-run results
are not represented as a fresh replay.

The public `examples/source-math/constructions.tex` is checked using its own
fresh actual-TeX references after whitespace cleanup. Its three pages contain
795 glyphs, three rules and six embedded Type1 font instances with Unicode
maps. Every ordered SP/font/glyph/size and all three 144-DPI rasters are exact;
all three native pages were manually inspected. Poppler raw extraction is
byte-for-byte exact. Normal extraction reorders some equation scripts and
parentheses despite equal geometry/pixels, so normal text equality is not
claimed. The actual-kernel article retains its independently verified PDF/AUX
bytes, exact 211-glyph geometry, normalized raster and both extraction modes.
The prior four-page insertion product also retains its exact PDF bytes.
Evidence: `target/resume-math-construction-integration/`.

A separate native API probe initializes the actual kernel once, then restores
sixteen independent standard-article jobs. Nine cases match actual TeX DVI
exactly: ordinary text/math, sections, enumerate, description, quote, center,
flushleft, verbatim and font switches. Six actual-valid cases reveal remaining
compiler frontiers in title/table alignments, footnote math and then-unimplemented
math constructions; one itemize attempt lacks an explicitly supplied TC font
root and is excluded as resource setup. All twenty owned jobs stop. This probe
uses a fresh actual kernel dump/reload for its references. It establishes source
geometry for those nine cases, not PDF/font/raster coverage of every document.
Evidence: `target/resume-kernel-document-probes/`, including its separate
classification correction. These findings guide the next genuine alignment
and empty-horizontal-unbox work. Full engine/editor/font/package compatibility
and comparative performance remain open.

## Void horizontal unboxing and actual class footnotes (2026-10-22)

The source math path now permits horizontal unboxing of a void register.
TeX's unpackage procedure scans the register and returns on a null box before
checking math mode. The native implementation follows that order for unhbox
and unhcopy. An allocated empty box remains nonvoid and fails; vertical
unboxing and an unbraced script-field operation still fail. No math-list node
is inserted, so adjacent font ligatures retain their boundary behavior.

Release SHA-256 is
`72b6ced56228e59498c1d14259c6ef7eea1c4ad60b981033a272538bde09bd6d`,
with matched core
`cbecf7de0412e979411ed0fdf66e25436b375a14487baa2d62c59a4e3c725e66`.
Seven actual-valid and seven actual-invalid controls use independently prepared
sources, then rerun actual TeX with staged writes. All valid DVI positions,
dimensions/messages and AUX bytes match; invalid native runs preserve the old
PDF and staged AUX. The controls cover fi ligature continuity, braced scripts,
scope restoration, expanded register numbers, register 32767 and nested math
inside vcenter. All 28 owned jobs stop. Evidence:
`target/resume-math-void-unbox/controls/`.

The unchanged 88-contract source replay still passes eighty genuine actual-DVI
cases, eight actual-invalid preservation controls and four matched-core API
probes. All 98 replay jobs stop. An earlier invocation supplied relative output
paths to the manual API linker and failed to locate its core library; that
setup attempt remains separate, and the final replay uses absolute paths.
Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass, as do all twelve frontend
contracts. No dependencies, new committed tests or GitHub Actions runs are added.

The real-kernel probe now restores seventeen independent article jobs after one
initialization. Thirteen match actual TeX DVI: the prior nine, mathchoice,
minipage and two distinct footnote documents. Three stop at genuine missing
halign execution; one itemize attempt lacks the explicit TC font root and is
excluded as resource setup. The first comparison helper treated API rule-top
coordinates as DVI rule-bottom coordinates, producing a one-rule-height apparent
difference in each footnote job. Correcting only that conversion proves zero
mismatches without rerunning native execution. Original observations remain
beside the corrected report. All twenty owned jobs stop. Evidence:
`target/resume-kernel-documents-void/{summary-final,geometry-review-final}.json`.

The public `examples/source-latex/footnotes.tex` also runs through the real CLI
with installed kernel/article files, eighteen explicit CM bindings and actual
PostScript resource execution. Its 359 glyphs and one footnote rule match actual
DVI in SP/font/glyph/size/order. A strict native PDF adapter accepts only the
existing article text operations and closed axis-aligned filled rectangles for
this rule; unsupported painting is never skipped. Using actual dvips/Ghostscript
fonts with explicit DVI geometry normalization gives zero changed pixels at
144 DPI. AUX bytes match, and native and untouched reference pages were manually
viewed for both marks, note placement, inline math, the display and footer.
Native logical ligatures extract as fi; the actual reference uses U+FB01 in
first/final. Both extraction modes match exactly after that explicit ligature
presentation normalization; raw text byte equality is not claimed. Evidence:
`target/resume-math-void-unbox/footnotes/`. Alignment, remaining packages,
font coverage, graphics and complete editor/engine compatibility remain open.

## Affine strokes and actual pict2e page programs (2026-10-22)

Source commit `69aebaa5` adds native cubic path strokes under the complete
stroke-time affine matrix, preserving transformed pens, saved line style and
dash state. Bounded raw `ps:` and quote specials execute actual driver
procedures; quotes require the explicitly supplied `special.pro` resource.
Paper declarations use the driver's unit conversion and must match the explicit
PDF dimensions. They never silently change page geometry. Every draw records
its VM page submission: an independent audit found and fixed an earlier
after-showpage paint defect before integration. Unshipped marks now fail before
PDF/AUX publication.

The author checks 65 prior backend controls, 32 pen/special controls, 41
stroke/paper cases and ten page-boundary cases. These overlapping checks are
not summed as unique compatibility coverage. The independent frozen audit
checks actual Ghostscript semantics, invalid-source preservation, page-boundary
guards and genuine unsupported array-interval controls. Actual-valid unsupported
programs remain capability gaps. Its zero-length-dash probe confirms 21 dots
at the actual driver cadence with Ghostscript and Poppler. PDFium alone loses
an endpoint in that probe; its separate renderer failure remains recorded and
is excluded from passing raster claims. Evidence:
`target/resume-independent-verification/stroke-v2-completion.json` and compiler
worktree `target/source-stroke/`.

Integrated release SHA-256 is
`8bc70ba88a4f96e31f3595a9767db08b9e37265e79037c6e1ff20285fb183ea7`.
The core library is byte-identical to the verified void-unbox checkpoint, so
the earlier 88 source contracts and four API probes are not presented as a
fresh replay. A bounded independent integration replay checks eleven controls:
six positive PDF byte comparisons, two actual-invalid preservation cases and
three actual-valid unsupported guards. All nineteen owned replay jobs stop.

The public `examples/source-latex/pict2e.tex` is byte-identical to the audited
actual-oracle source. The combined CLI executes the installed unchanged
`pict2e` package, kernel, class and real PostScript resources. Its nineteen
glyphs, four strokes and fourteen explicitly checked DVI specials match actual
TeX/dvips positions, font/size/order, full paths/matrices and all stroke styles.
The maximum path/matrix discrepancy is 2.28e-13 BP. AUX bytes and both Poppler
text modes match exactly. A modified actual-Ghostscript-font oracle with exact
DVI glyph positions and independently decoded literal paths yields zero
different pixels at 144 DPI. This is an explicitly normalized reference;
untouched 600-DPI dvips-grid raster equality is not claimed. The new native
page was manually viewed by both integrator and independent reviewer.
Evidence: `target/resume-independent-verification/main-stroke-completion.json`
and `target/resume-independent-verification/main-stroke-replay/`.

Formatting, strict workspace/all-target Clippy, the thirty existing Rust
checks, native debug/release and WASM/TypeScript builds pass. All twelve
frontend contracts pass. The existing three-page math, four-page insertion and
actual class-footnote PDFs retain their exact verified bytes. The footnote AUX
also matches, its normalized 144-DPI raster has zero changed pixels, and both
text modes retain the explicitly documented fi-presentation normalization.
Cargo.lock is unchanged. No dependencies, new committed tests or GitHub Actions
runs are added. Evidence: `target/resume-stroke-integration/`. These checks
establish neither full package/PostScript compatibility nor an engine speedup.

The earlier itemize resource-setup exclusion now has a separate genuine CLI
proof using the same source bytes, the explicit `jknappen/ec` TFM root and
the actual driver's tcrm1000-to-SFRM1000/TS1 font capability. Its 46 ordered
glyphs match actual TeX DVI in SP/font/glyph/size, AUX and both text modes match
byte-for-byte, and the modified actual-Ghostscript-font DVI oracle has zero
changed pixels at 144 DPI. Native and untouched reference pages were manually
viewed. The original TFM and font inputs remain unchanged. Only the inspection
copy removes the TFM's 100 trailing zero bytes beyond its declared body; its
glyph adapter uses the actual external 256-slot TS1 vector rather than requiring
a literal built-in PFB encoding. Both initial helper limitations remain recorded
separately from the successful native and actual executions. All eleven owned
jobs stop. The runnable source is `examples/source-latex/itemize.tex`; evidence
is `target/resume-stroke-integration/itemize/`. The previous seventeen-job report
remains an historical snapshot, not a newly rerun suite.

## Responsive explicit LSP compilation and cancellation (2026-10-22)

Explicit `latech.compile` now captures immutable root/dependency buffer text on
the request loop and runs compilation/rendering on a separate bounded FIFO
worker. The result includes the captured `sourceVersion`. Editor requests stay
available while that work runs. Cancellation shares a mutex-protected transition
with publication: cancelled work cannot replace the PDF or staged AUX, while a
cancellation after publication begins retains the actual publication outcome.
Current compiler/render phases remain bounded but cannot be interrupted midway.
Shutdown cancels unpublished work, rejects later requests and joins both workers.

Frozen debug LSP SHA-256 is
`d70b194f28a6ac6f99dcc9a9d87fead08451430b5003564be82922b7372a7062`;
release LSP is
`521fa46fd4bbcf1f10f3dec2a17da7b8411c8ae53913387d8e6c29a5bc4da2ab`.
Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. Exactly the two LSP Rust
files change; native CLI, core library, WASM and Cargo.lock remain byte-identical
to the verified stroke checkpoint. The previous compiler compatibility suites
are therefore not called a fresh replay. All twelve public frontend contracts
pass; a separate release-LSP session also passes its seven overlapping contracts.

Eight manual framed sessions exercise a real CPU-active command while hover
responds, running cancellation with previous PDF/AUX preservation, request ID
reuse, three FIFO snapshots across root/dependency edits and root close, and
correct source versions and extracted text. Other sessions verify eight-job
admission, cancellation of all eight jobs, distinct numeric/string IDs, the
16 MiB snapshot limit, the 64 MiB aggregate quota before the job-count limit,
quota reclamation, invalid-argument recovery, shutdown with stdin still open,
requests after shutdown, premature exit and client EOF. All eight owned LSP
processes stop; premature exit and EOF intentionally return failure. Their
100 response/notification frames remain available. Positive snapshot PDFs were
extracted and a rendered page was manually viewed. These are editor lifecycle
and publication checks, not new TeX compatibility cases or engine speed claims.
Evidence: `target/resume-lsp-async/{frozen-v2,manual-v2,build-v2}/` and frontend
directories `source-lsp-async-v2` and `source-lsp-async-release-v2`.

## Internal dimension units and editor transport repair (2026-10-22)

Dimension coefficients followed by an internal unit now return directly from
unit scanning, matching the pinned TeX WEB `attach_sign` path. Previously an
extra optional-space probe expanded a following conditional before the new
dimension was assigned. This made the unchanged graphics color validator reject
a zero component when its scratch register still contained a larger value.
Fifteen fresh actual-TeX/native comparisons match all branch messages and values;
eight expose the previous defect. Literal pt/em/ex units, indexed box/glue units
and glue assignments preserve their distinct actual lookahead behavior. Evidence:
`target/resume-internal-dimension/manual-controls/`.

Direct literal alignment bodies have separate raw editor math-delimiter nests.
Six actual-valid inputs, including double-dollar templates, a noalign display,
valign in a math box, comments and a macro template, have no raw/LSP errors.
Three incomplete inputs retain their structural errors. A matched-core probe
reconstructs all nine sources byte-for-byte and checks node/token spans. The
initial probe's invalid Rust library filename is retained as a helper failure;
the fresh successor uses an unchanged, correctly named copy of the frozen core.
This editor recognition does not establish alignment execution compatibility.
Evidence: `target/resume-core-editor-followup/editor-v2/`.

Independent review found that the previous LSP joined its stdin reader after an
output transport failure, hanging if the client kept stdin open. Failed sessions
now return after joining both compiler workers; normal shutdown/exit still joins
the transport. Independent debug/release checks cover that half-close, normal
shutdown with stdin open, EOF and premature exit: eight sessions, all stopped.
The original finding and its immutable evidence remain recorded separately from
the successful repair under
`target/resume-independent-verification/lsp-async-review/`.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. The eighty-eight surviving
CLI contracts and four matched-core API probes were replayed: eighty genuine
DVI geometry cases and eight separately classified preservation controls pass.
Seven further actual-valid void-unbox cases and seven actual-invalid preservation
controls pass. All twelve frontend contracts and the eight asynchronous command
sessions (100 frames) pass with the successor artifacts. Three-page math,
four-page insertion and actual class-footnote PDFs retain their verified bytes;
footnote AUX, the normalized 144-DPI raster and both documented text comparisons
match. The rendered footnote page was manually viewed. Evidence:
`target/resume-core-editor-followup/`. Cargo.lock is unchanged; no dependencies,
new committed tests or GitHub Actions jobs are added. These bounded checks do
not establish full TeX compatibility or an engine speedup.

## Executed dvips colors and backgrounds (2026-10-22)

The native backend now executes actual `color.pro` procedures with a separate
driver color-program stack, prescanned page-entry colors and persistent page
backgrounds. Pops reexecute the preceding program; they do not restore unrelated
graphics state. Explicit header order and deduplication remain significant.
Device gray/RGB/CMYK queries and exact-page/empty-clip `clippath` support are
bounded operations; other color spaces and general clip reconstruction still
fail explicitly. Runnable unchanged-package documents are
`examples/source-latex/color.tex` and `examples/source-latex/xcolor.tex`.

Two earlier candidates exposed real accepted-operation defects: neutral RGB
gray rounding changed exact comparisons, and weighting individually clipped
CMYK-to-RGB channels changed two color-selection branches. The latter painted
native blue where genuine TeX/dvips/Ghostscript painted red, despite every
process exiting successfully. Those failures remain immutable. The final
implementation preserves neutral components and converts chromatic CMY+K
directly before the final clamp. Fresh combined-CLI before/after comparisons
reproduce and then repair both wrong-paint cases, including exact AUX bytes.

The author's final 53 driver/query controls comprise 44 actual/native successes,
three actual-invalid rejections and six explicit capability/resource rejections;
they are not 53 compiler compatibility passes. A 628-value actual-Ghostscript
conversion comparison has maximum formula/oracle error 4.3e-8. Independent review
also covers a resource declared on a later page but used earlier, background
side effects before foreground replay and empty clipping intersections. Its
successor review records no remaining blocker within that bounded scope:
`target/resume-independent-verification/color-v3-review/successor-v4/review.json`.

Fresh full native and actual unchanged `color`/`xcolor` documents produce six
pages, with all 133 glyphs and two rules exact in SP/font/size/order and exact
color values. AUX and both text extraction modes match. Explicitly modified
references using actual Ghostscript fonts, DVI positions and decoded DVI colors
have zero changed pixels at 144 DPI; untouched actual raster equality is not
claimed. Native/reference contacts and native full pages were manually viewed.
Evidence: `target/resume-color-review/`, with rejected-candidate and repair
evidence retained separately under `target/resume-color-integration/`.

Final combined formatting, strict workspace/all-target Clippy, thirty existing
Rust checks, debug/release and WASM/TypeScript builds pass. Core, WASM and
Cargo.lock retain their exact previously verified bytes; the earlier core
conformance suite is not described as a fresh replay. All twelve frontend
contracts pass. The final CLI recompiles the math, insertion, footnote, pict2e,
color and xcolor examples with exact previously verified PDF bytes, and all four
class/package AUX files match. Evidence:
`target/resume-color-integration/`. No dependencies, new committed tests or
GitHub Actions jobs are added. Full TeX/package/PostScript compatibility and
engine performance remain open objectives.

## Source horizontal alignment integration (2026-10-22)

Real `\halign` execution now scans preambles and scoped templates, intercepts
delimiters through macro-argument and operand scanners, retains spanning entry
scopes and resolves shared column widths and rounded glue. Periodic preambles,
omit/span, noalign lists, everycr hooks, running rules and empty outer-display
placement follow source execution. The display's unusual final-rule linked tail
uses transient aliases which freeze into immutable boxes, formats and shipouts.
Direct destructive unpacking of a still-live wrapper and vertical alignments
remain explicit limits in this checkpoint.

The nineteen merged engine files match the audited feature and its isolated
`\ignorespaces` repair's normalized source bytes exactly. Documentation conflicts
preserve the newer display, math-choice,
adjustment, insertion and backend descriptions while adding alignment semantics.
The editor catalog now describes the source alignment commands, row hooks/glue,
mode tests and the vertical-alignment limit. Debug/release framed checks verify
twelve hovers, completion and valid raw alignment diagnostics: 34 frames total.

The final combined CLI replays seventeen actual-valid alignment inputs and three
actual-invalid preservation controls, with fresh actual TeX references: all
valid SP geometry, state messages and staged AUX match; invalid PDF/AUX remain
unchanged. The eighty-eight existing source CLI contracts and four matched-core
API probes also pass: eighty genuine DVI cases and eight separately classified
preservation controls. Seven further valid void-unbox cases and seven actual
invalid controls pass. The earlier independent tail/snapshot audit remains
separately bound to its immutable candidate: six actual-DVI cases, nine pages,
exact SP/raster/text and overlapping retained-format/job lifetimes. It is not
described as a fresh execution of the final binary.

A subsequent combined color/table check found a real actual-valid rejection:
`\ignorespaces` before a literal braced cell counted that brace twice when the
lookahead reentered the raw scanner. The fix reverses brace accounting and
restores converted aliases before replay, preserving frozen token identity and
the temporary noexpand-relax consumption rule. Twenty-two focused actual-valid
inputs now have exact DVI geometry and messages on the final combined CLI; four
actual-invalid controls preserve PDF/AUX. Independent source review and five
disjoint actual-valid controls also pass. The original failing candidate and
its actual TeX/dvips/Ghostscript reference remain sealed separately, rather than
being counted as successful compatibility evidence.

The repaired combined CLI compiles that original unchanged kernel/article/color
document successfully: 74 glyphs and 15 rules match the actual DVI positions and
colors, normal/raw extracted text and AUX match, and the explicitly normalized
reference has zero changed pixels at 144 DPI. The untouched Ghostscript raster
has separately recorded device/font quantization differences; exact untouched
raster equality is not claimed. The native colored-table page was manually
viewed, as were both newly rendered public alignment pages.

`examples/source-latex/alignments.tex` executes the unchanged installed kernel
and article class, including title/authors, ruled and spanning tables, paragraph
columns, stored copies, mathematical arrays and a footnote. The final native
PDF/AUX retain the audited bytes: two pages, 823 glyphs and 21 rules, exact actual
DVI SP positions, zero normalized 144-DPI pixel differences and exact normal/raw
text and AUX. The final native pages were rendered and manually viewed. Existing
math, insertion, color and xcolor PDFs also retain their verified bytes; both
color-package AUX files match. All twelve frontend contracts pass.

Formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass; Cargo.lock is unchanged.
Evidence: `target/resume-alignment-integration/`, the author's sealed
`target/source-alignments/completion.json` in its worktree, and independent
`target/resume-independent-verification/alignment-tail-three-completion.json`.
No dependencies, new committed tests or GitHub Actions jobs are added. These
checks do not establish full TeX/LaTeX compatibility or an engine speedup.
Local end-to-end alignment smoke runs also cover 100 and 1,000 rows, producing
two and twenty deterministic PDF pages. Three process samples per size include
startup, source execution, layout, font embedding and IO; other development
workers were active, so these measurements are not a calibrated speed comparison.

## Native vertical alignment and overline integration (2026-10-23)

`\valign` now executes vertical entries in a horizontal alignment nest, using
the shared template/span/glue algorithm with vertical extents. Entry depth folds
into height; paragraph entries, running rules, mode-sensitive noalign lists,
implicit paragraph entry/everypar, copied boxes and nested horizontal alignments
retain ordinary source semantics. Math-mode use remains an actual-invalid
control. This is real source execution rather than transposed painting.

`\overline` has canonical primitive identity, scoped math-field scanning,
cramped nucleus conversion, extension-font rule metrics and ordinary-atom
scripts. Conversion-time font assignments and physical rule origins are
preserved. The four composed engine files match the isolated verified overline
and vertical-alignment commits after newline normalization.

The final combined CLI passes sixteen actual-valid overline inputs and eight
actual-invalid preservation controls, plus eight independent vertical-alignment
inputs and two actual-invalid controls. Existing seventeen-plus-three alignment,
twenty-two-plus-four scanner and seven-plus-seven void-box cohorts also pass;
the second number in each pair is rejection/preservation evidence, not a
compiler compatibility pass. The eighty-eight source CLI contracts and four
matched-core probes pass, with eighty actual-DVI geometry cases and eight
separately classified preservation controls. Isolated author proofs separately
cover immutable restored formats, token/node budgets and physical origins.

Three freshly authored independent combined-feature controls produce four
pages, 229 glyphs and 25 rules. All ordered actual-DVI positions, messages and
AUX match; the explicitly DVI-positioned references have zero changed pixels
at 144 DPI and all four page pairs were manually viewed. Two cases have exact
extraction bytes; the paragraph case has only whitespace differences.

The runnable `examples/source-valign/main.tex` produces one page, 758 glyphs and
four rules. The final CLI retains its audited PDF/raster bytes, exact actual-DVI
geometry and zero normalized pixel differences. Native logical text matches
untouched actual text only after explicitly expanding three fi and one fl
ligature scalars; exact normal/raw extraction bytes are not claimed. The page
and representative nested/scripted-overline pages were manually viewed.

Full unchanged installed-kernel/article/amsmath CLI jobs now render the exercised
align/equation-tags and matrix/cases inputs: respectively 25 and 35 glyphs,
exact SP/font/size and AUX, and zero normalized 144-DPI pixel differences.
The matrix job initially rejects missing CMEX Unicode information; that
rejection is retained. A configured retry uses an explicit mapping derived from
the installed CMEX Unicode definitions without changing font programs or source.
Its three delimiter sequences follow the logical initial slots, while larger
variants paint the actual selected glyphs. Untouched Ghostscript extraction
uses fallback controls/parenthesis and different normal reading order; matrix
text equality is not claimed. Align/equation normal/raw extraction is exact.
The separate split/gather/multline math-glue frontier remains open in this
checkpoint. These two documents do not prove general amsmath compatibility.

Existing math, insertion, horizontal-alignment, color and xcolor PDF bytes
remain exact; the colored-table cross-feature repair also retains its exact
geometry/colors/text/AUX and normalized raster. Both debug/release editor
sessions pass thirteen hovers and completion (36 frames), and all twelve
frontend contracts pass. Formatting, strict all-target Clippy, thirty existing
Rust checks and native/WASM builds pass. Cargo.lock is unchanged and no external
dependencies, committed tests or GitHub Actions jobs are added. Local end-to-end
100/1,000-row smoke jobs produce deterministic two/twenty-page PDFs; concurrent
development conditions and process startup preclude a calibrated speed claim.

Evidence: `target/resume-math-valign-integration/`,
`target/resume-math-valign-independent-review/` and
`target/resume-amsmath-pdf-integration/`, with the two isolated author seals in
their managed worktrees. Full TeX/LaTeX, editor, font and dependency elimination
requirements remain active work.

## Source math glue, underline and editor eligibility (2026-10-23)

Ordinary source math now accepts `\hfil`, `\hfill`, `\hss` and `\hfilneg`
through the same fixed-glue construction used by ordinary boxes. Mathematical
mu glue remains distinct. The source `\underline` primitive preserves current
math style, nucleus depth, extension-font rule metrics, ordinary-atom scripts
and physical source origins. These changes compose with the verified overline,
vertical alignment and scanner repair; the editor catalog describes the new
behavior.

The final combined release CLI passes 29 actual-valid math-glue inputs and 33
actual-valid underline inputs, each with ten separately classified actual-invalid
PDF/AUX preservation controls. References are pinned genuine TeX DVI outputs;
ordered SP geometry, messages and AUX match. Existing overline, vertical and
horizontal alignment, scanner and void-box cohorts pass again. The 88 source
CLI contracts and four matched-core API probes pass, with 80 actual-DVI cases
and eight preservation controls. The isolated feature proofs additionally cover
restored formats, resource budgets and physical origins.

Fresh full CLI jobs execute the unchanged installed kernel, article class and
amsmath package for the original split/gather/multline and underline documents.
They produce one page each, respectively 47 glyphs and zero rules, and 120
glyphs and eleven rules. Ordered SP/font/size and AUX match genuine TeX outputs;
explicitly normalized references have zero changed pixels at 144 DPI. Both
native pages were manually viewed. Underline normal/raw text bytes match;
split/gather/multline raw text matches, while normal extraction retains recorded
reading-order, tag and whitespace differences. Its broad all-checks flag remains
false. Untouched reference raster equality and general amsmath compatibility
are not claimed.

Automatic compiler diagnostics now use a cached conservative syntax hint for
real document roots, recognizing whitespace/comments and class options while
excluding definition bodies, conditionals and quoted operands. Macro-generated
roots remain available through explicit compile. Independent final-artifact
verification passes 96 manual contracts, including equivalent document spellings,
fragments, closed/reopened documents with reused version numbers, in-flight
generation changes, asynchronous FIFO/cancellation, quotas and transport failures.
Twenty-four framed sessions stopped normally or through their owned job cleanup.
Two additional debug/release catalog sessions check eighteen hovers each,
completion and raw alignment diagnostics, across 46 frames.

The five existing public PDF outputs retain their exact verified bytes; the
colored-table cross-feature case retains exact geometry, color, text and AUX,
with zero normalized raster differences. All twelve frontend contracts,
formatting, strict workspace/all-target Clippy, thirty existing Rust checks,
native debug/release and WASM/TypeScript builds pass. Cargo.lock is unchanged.
No external dependencies, new committed tests or GitHub Actions runs are added.

Evidence: `target/resume-math-editor-integration/`,
`target/resume-math-editor-lsp-review/` and
`target/resume-math-editor-pdf-review/`, with the isolated author and independent
source-feature seals linked from the integration record. Full compatibility and
performance remain active objectives; these checks establish neither complete
TeX/LaTeX support nor a comparative engine speedup.

## Native OpenType CFF1 outlines — 2026-10-23

Static name-keyed and CID-keyed CFF1 Type 2 fonts now use the shared native
`Font::parse`, `outline` and `rasterize` APIs. Exact cubic geometry is retained
for SVG; pixel-space subdivision feeds the existing native coverage renderer.
`glyph --font` makes supplied-font PNG/SVG output runnable locally. No runtime
dependency was added. See [CFF.md](CFF.md) for the bounded profile.

An independent FontTools comparison matches all **40,152** glyph paths and
horizontal advances from unchanged Latin Modern Roman, TeX Gyre Termes, Latin
Modern Math, Fandol Song and Harano Aji Mincho fonts, with zero coordinate delta
after equivalent contour-close normalization. The two CID faces exercise one
and eighteen private dictionaries. This is design-geometry evidence, separate
from raster coverage: 68 unhinted FreeType comparisons have maximum per-image
mean alpha difference 4.105/255 and maximum relative ink difference 2.509%.
Native/reference Latin, accented, math and CJK samples at 16/96 pixels were
manually inspected; their antialiasing differs. FreeType and FontTools are
verification tools only.

The unchanged 821-glyph Latin Modern fixture retains its exact SHA-256, GUST
license, original README/manifest and complete referenced LPPL text. Ten ignored
manual Rust probes cover real-font APIs, original interpreter controls and the
PDF format guard; all thirty existing workspace checks pass. Twelve real CLI
cases cover
empty ink, missing glyphs, malformed input, option errors and protected output.
The bundled TrueType glyph PNG and article PDF remain byte-identical to their
MAIN baselines. The PDF's extracted text, CID TrueType font inventory and
rendered page were checked manually.

Formatting, strict all-target Clippy, debug/release native builds and the
WASM/TypeScript build pass. All twelve public WASM/framed-LSP contracts pass;
smoke conformance records four compatibility passes and one expected rejection.
Process records retain owned PIDs and confirm stopped process trees. Evidence
is `target/native-cff1/` in the isolated `native-cff1` worktree, including
`path-comparison.json`, `raster-comparison.json`, `cli-final/cli-review.json`,
`pdf-review.json` and the final process logs.

CFF PDF embedding and supplied-font WASM adapters remain unsupported; the
current PDF writer explicitly rejects CFF rather than emitting TrueType font
objects. CFF2/variable fonts, per-FD FontMatrix, Type 2 random, hint execution
and general shaping/MATH typography remain separate work. No GitHub Actions
job or performance claim is introduced by this milestone.

## Measured compiler/editor/rendering integration (2026-10-23)

Four bounded optimizations now compose with the verified source math/editor
baseline and native CFF1 implementation. Control meanings use indexed 32-slot
pages while active Unicode meanings retain hashing. The editor caches immutable
CST region indexes, request-local resolution inputs and exactly matched derived
binding tables after fresh dependency loads. PDF painting reuses exact command
fragments and bounded buffers. Native rendering writes coordinates directly,
filters possible raster crossings per row and shares one immutable bundled font.
Token/origin accounting, drawing order, conservative budgets and failure cleanup
remain intact. No approximate rendering or reduced execution profile is used.

Coordinated isolated measurements show a complete fresh-format
kernel/article/amsmath PDF job changing from 48.120 to 40.144 seconds median
(three interleaved runs per build; 16.6% lower wall time). All six PDF/AUX outputs
match. CPU changes from 47.797 to 39.875 seconds; standalone alignment and launch
controls show no compiler gain. Seven complete format/job snapshots preserve
physical sources/origins, warnings, fonts, tokens, layout, restored-job isolation
and a deliberate budget failure. Independent table review passes 512 mechanics
operations, ten complete API records and eight CLI controls. Sparse-page memory
cost and retained directory capacity remain documented limitations.

On the 357 KB / 8,195-line fixture, framed edit-to-raw-diagnostics median changes
from 5,321 to 70.36 ms; references change from 2,268 to 43.74 ms. All 84 measured
result hashes match. The author additionally verifies 263 framed observations,
18,559 span predicates and 96 retained server contracts. Independent review
matches 107 responses covering namespace isolation, recovery boundaries,
same-size/time disk changes, overlays, reopen/version behavior, physical junction
retargeting and conservative include-instance limits. Raw buffers still fully
reparse and compiler debounce remains 150 ms; disk-heavy multifile IO improvement
is not claimed.

Native complete math RGBA changes from 3.665 to 1.628 ms and actual JS/WASM RGBA
from 3.825 to 2.075 ms. Deep complete-output snapshots retain 559 MB of exact
geometry, paths, images, metadata and errors. Independent geometry/budget,
eight-thread cold-cache, separate-WASM-instance and combined CFF controls retain
97,767 exact bytes. The CFF/render source merge preserves the complete original
cubic functions and the exact new formatter; its only final formatting change
wraps a row-filter call. CFF full-precision paths and existing work charges remain
separate from the TrueType formatter optimization.

Complete 20-page PDF serialization changes from 4.6345 to 3.1328 ms natively and
42.1652 to 37.1778 ms through supplied tex.pro. Eight isolated workloads retain
52 complete pages and 104 before/after raster results. Independent review
preserves four additional pages, seven callback/origin/error traces, all six VM
task families and two PDF/AUX failure controls. Stock CLI differences have
overlapping ranges and establish no general engine speedup. Detailed conditions,
allocation semantics and sample ranges are recorded in
[PERFORMANCE.md](PERFORMANCE.md), [PDF-PERFORMANCE.md](PDF-PERFORMANCE.md) and
[RENDER-PERFORMANCE.md](RENDER-PERFORMANCE.md).

The final combined build passes formatting, strict workspace/all-target Clippy,
thirty existing Rust checks, native debug/release and WASM/TypeScript builds.
Its fresh bounded replay passes 80 genuine DVI cases, eight separately classified
invalid preservation controls, four matched-core probes and two explicitly
reused combined-feature controls (four pages, 78 glyphs, 40 rules). Case inputs,
oracle hashes and classifications remain unchanged. All twelve frontend
contracts and 46 catalog frames pass. Five public PDFs retain exact verified
bytes; the colored-table case retains exact geometry/colors/text/AUX and zero
normalized pixel differences. Both public alignment pages, the colored table
and bundled/CFF glyph previews were manually viewed. Six supplied/bundled-font
PNG/SVG output pairs match the isolated CFF baseline exactly.

The native JSON codec is integrated as a bounded dependency-free foundation;
its independent manual verification remains linked separately. The running
WASM/LSP consumers in this checkpoint still retain their existing external
dependencies. Nineteen registry packages remain unchanged. Native wire and the
repaired WASM consumer migration are verified isolated successors, not part of
this checkpoint. No new external dependency, committed test or GitHub Actions
run is introduced. All owned verification process trees are stopped.

Evidence: `target/resume-native-performance-integration/`,
`target/resume-native-performance-core-review/`,
`target/resume-native-performance-frontend-review/` and the independently sealed
compiler/editor/PDF/render reviews linked by the integration record. The
system-Python inspector import failure is retained as reviewer setup evidence;
the successor uses the existing bundled runtime without installing dependencies.
Full compatibility and market-wide performance remain unproven objectives.

## Native JSON in the WASM bridge (2026-12-01)

The WASM bridge now parses and writes JSON with `latech-json`. The release target
dependency tree consists entirely of local Rust crates, and the built module has
no imports. The bundled-font cache serves glyph rendering and article PDF
compilation. The compiled TypeScript wrapper retains its verified bytes.

The bridge preserves the preceding parser's decimal conversion for numeric
options, including values adjacent to a binary32 midpoint and overflow in
discarded duplicate fields. This policy belongs to the bridge. The shared
codec retains exact validated number lexemes. Malformed JSON diagnostics now
use the native parser's wording and byte offsets.

Fresh paired WASM replays against the preceding integrated build matched 208
structured results and error envelopes, including binary64 values and binary
payload hashes, with parser wording differences allowed where specified. The
14 resource comparisons cover input size, macro and file counts, binary input
dependencies and recovery after an oversized result. Both modules pass the
11-control buffer ownership and lifecycle sequence, which exercises the compiled
TypeScript API as well as direct WASM calls. All 12 public frontend contracts,
30 existing Rust checks, formatting, strict Clippy and native and WASM builds
pass locally. The LSP still accounts for 19 registry packages in the workspace.

The combined replay is recorded under `target/resume-wasm-native-integration/`.
The isolated review at `target/wasm-json-review-followup-20261023-01/` records
the five numeric differences found in the initial migration and their repairs.

## Classic control symbols and conditional queries (2026-12-01)

The execution scanner now accepts escaped invalid-category characters as
single-character control symbols. The ordinary scanning path still rejects an
unescaped invalid character. Actual pdfTeX comparisons cover literal DEL, `^^`
rewriting, all 16 categories, delayed macro expansion and physical origins.
The reduced source document produces an embedded-font PDF with the expected
text. The unchanged installed `inputenc` and `fontenc` packages load in the
original German exercise. With the installed Babel locale alias and additional
AMS metrics supplied, that document reaches the body and reports the separate
classic UTF-8 byte handling limitation. The user source is unchanged.

The three read-only e-TeX conditional values match actual pdfTeX in 31
observations covering ordinary and nested branches, `\unless`, `\ifcase`, aliases
and operand scanning. The pinned upstream `plain-pdftex.lvt` runs under real
plain TeX with its original l3build support. Native and reference logs normalize
to the entire 17-line upstream baseline, including both intentional `\show`
reports. The new adapter is opt-in and uses the installed TeX tools as oracles.
Nine existing diagnostic transcripts and 26 conformance harness checks pass.

The installed-kernel article/amsmath underline PDF and AUX match their previous
audited bytes, and the fresh PDF page was rendered, extracted and inspected.
Formatting, strict Clippy, 30 existing Rust checks, native and WASM builds and
12 frontend contracts pass locally. See `target/compiler-condition-queries/`
and the selected conformance reports for artifact and process records.


## Native CFF1 PDF embedding — 2026-12-01

The native article PDF writer now embeds mapped static CFF1 fonts with real
CIDFontType0 resources. Name-keyed fonts retain the complete original OpenType
file; CID-keyed fonts retain the complete original CFF table. Both preserve
charstrings, subroutines and glyph numbering. Actual CIDs and ROS come from the
shared bounded parser; a custom Encoding CMap keeps text codes separate from
font CIDs. Widths come from hmtx. ToUnicode preserves scalar aliases and UTF-16
surrogate pairs; alias documents also include bounded ActualText spans.
`compile --font` exposes the same path through the ordinary native CLI.

The unchanged 111,536-byte pinned Latin Modern fixture compiled real one/two-page
CLI documents. Installed Fandol Song and Harano Aji Mincho compiled a real CJK
source with embedded full CID CFF programs. Independent Poppler font inventories
report embedded CID Type 0C (OT) for name-keyed OpenType and CID Type 0C for bare
CID-keyed CFF, with Unicode maps and no subsetting. The exact font-program stream
bytes match the original full sfnt or original CFF table respectively; no fixture
binary, license, manifest or upstream notice was modified.

Eight final manual API controls cover repeated/mixed glyphs, name-keyed and sparse
CID-keyed mappings, two distinct Unicode aliases sharing a CID, supplementary
Unicode, CID 65,535, different CFF/sfnt font names, standard/custom ROS String IDs,
byte-escaped ROS strings, and a canonical 2048-unit face. Poppler default/raw/layout
and MuPDF extraction retain the two expected source lines exactly. All eight
native outline/reference sheets match independent FontTools cubic geometry at
144 DPI with identical decoded pixels. Font-backed PDFs were painted separately
by MuPDF 1.29 (PyMuPDF 1.28) and Poppler 26.07: their ink boxes agree with independent path
references within one pixel. At 1000 units per em every painted/reference ink
pixel has a counterpart within two pixels in both renderers, including the
sparse/max-CID controls. Hinting and antialiasing differ, so font and outline
rasters are not claimed byte-identical. MuPDF glyph origins agree with hmtx within
0.00012 points for the 1000-unit controls. A canonical 2048-unit control exposes
reader width quantization: maximum origin error 0.09385 points; one ink pixel
lies just outside the two-pixel proximity bound. Fractional PDF widths are
preserved. These bounded observations do not establish universal reader parity.

Reader controls changed the implementation before publication: Poppler
25.02/26.07 painted sparse CID fonts blank with FontFile3/OpenType, while the
standards-permitted original bare CID CFF form paints correctly. MuPDF collapsed
Unicode aliases sharing a CID until ActualText was provided. Noncanonical
FontMatrix controls distorted in Poppler; PDF embedding now rejects shear,
translation or a scale inconsistent with units per em, while native glyph
geometry retains those transforms. See [CFF.md](CFF.md) for all boundaries.

Twenty-nine owned manual job controls pass. Rejections include restricted/bitmap
embedding flags, used Type 2 random, empty/oversized character-collection data,
duplicate CIDs, invalid FDSelect, truncation, the 64 MiB font-file guard, missing
glyphs, noncanonical FontMatrix, excessive distinct scalars and invalid CLI
options. Existing PDF bytes survive rejected compiles; original font bytes
survive primary/generated output collisions. Publishing over a separate hardlink
entry atomically replaces that entry while retaining the original input bytes.
Preview/print, editable and no-subsetting flags pass; unused unsupported
charstrings remain lazy. A 65,534-scalar boundary PDF succeeds; 65,536 scalars
reject explicitly. Long aliases split into valid bounded ActualText strings;
an empty text document remains valid. Rejections are robustness results, not
compiler compatibility passes.

Five bundled TrueType example PDFs (nine pages) and the existing CFF glyph PNG
remain byte-identical to commit 6931421. Two-page source Type1 and two-page
actual `tex.pro` dvips PDFs also remain byte-identical (13 prior-format pages
total). The five-case local smoke suite passes (four compatibility passes,
one rejection contract); all 30 existing Rust tests, formatting and strict
workspace Clippy pass. Native release CLI builds pass. No dependency, new
committed test, automatic CI job, or runtime font process is added.

A small local performance control alternates 19 baseline/candidate complete
article CLI runs and excludes three warmup pairs. Median full process times are
29.920/30.027 ms; the CLI's PDF interval medians are 0.752/0.782 ms. Shared-machine
noise and compiler layout vary, so this is a preservation observation, not an
engine speedup claim. Repeated complete CFF renders validate and embed the font
on every call and preserve their entire output; the ignored probe records 100
post-warmup samples per case. These measurements do not compare engines at
matched compatibility.

Ignored commands, probes, input/font variants, original executables, hashes,
process/job records, PDF streams, extraction and render observations are under
`target/cff-pdf-evidence/` in the managed `native-cff-pdf` worktree. Key records
are `controls.json`, `geometry.json`, `extraction.json` and `timings.json`.
Every owned job reports zero remaining processes after cleanup; no development
server or watcher was started.

## Native font and installed tree integration (2026-12-01)

The combined build adds static CFF1 PDF embedding, browser font handles, and
the explicit `--texmf-tree` index. A CLI article with Latin Modern Roman CFF1
extracts accented text identically to the bundled TrueType article. Poppler
reports an embedded CID Type 0C font, and both articles render normally. The
bundled-font PDF retains its exact prior bytes. A separate source-PDF job
resolves TFM metrics for both format initialization and the job through the
installed index. Its PDF matches the independently checked tree candidate.
The CFF and indexed-source pages were inspected manually.

Browser verification covers default JSON and binary payload parity, the
supplied CFF and TrueType renderers, font handle ownership, resource limits,
and reset/recovery. The compiled TypeScript wrapper and declarations match the
isolated font feature's verified bytes. The local Rust checks, formatting,
strict Clippy, native builds, the WASM/TypeScript build and 12 frontend contracts
pass. The installed tree also exposed genuine ancient Greek pattern inputs;
its default language initialization and the original German exercise are
tracked separately in [the source PDF guide](SOURCE-PDF.md).

## Native workspace dependencies and classic input (2026-12-01)

The actual LSP server now uses the local bounded `latech-lsp-wire` transport
and `latech-json` codec, with native message and file URI handling. Offline
Cargo metadata resolves all eight Rust packages from the workspace. The
lockfile contains zero registry packages. Framed verification covers request
and notification lifecycles, saved generations, UTF-16 edits, cancellation,
snapshot budgets and output queue pressure. Numeric ID `-0` canonicalizes to
`0`, and malformed lifecycle parameters leave the session running. Absent and
null shutdown/exit parameters work with clients that keep stdin open.

The source PDF CLI also accepts `--input-mode classic-bytes`. The format
inherits byte mode across jobs. Physical byte offsets survive macro expansion,
while diagnostic positions widen to the enclosing UTF-8 scalar for display.
The reduced German article executes the installed kernel, `inputenc`,
`fontenc`, and Babel and extracts text byte-for-byte with installed pdfLaTeX.
That build stopped at explicit control-space in the original exercise's
display on line 42. The host still requires UTF-8 source snapshots.

The five e-TeX font-character queries use exact TFM data. Genuine pdfTeX
controls compare all 256 character codes for nine font instances, including
missing slots, extreme scales and the null font. Read-only and malformed
operands retain their rejection classification. Output validation also blocks
overwriting initialization inputs retained through stream or generated-source
roles. Fresh initialization still publishes its own staged auxiliary output
after a successful render. Manual CLI controls exercise the kernel-style
write/read/publish sequence and verify that primary, document-generated, and
initialization-generated destinations preserve conflicting input files.

## Persisted formats and German source execution (2026-12-01)

`make-format` saves the state captured at the real kernel's `\dump`.
`source-pdf --format` loads it in a new process. An installed-kernel article
with amsmath produces identical PDF and job AUX bytes through fresh and saved
initialization. Small formats exercise both input modes, saved font queries,
an explicit control-space alias and the startup hook. Mismatched mode,
truncation, corruption and attempts to replace the saved format fail while
preserving existing outputs. The independent codec replay covers 27 targeted
invalid snapshots and 1,024 checksum-repaired mutations in both debug and
release.

Explicit control-space now adds ordinary glue in source math. Display math
also keeps its mode when the kernel tries to unbox a void box through
`\leavevmode`. This lets the installed article and amsmath render
`\notin` through their own definitions. The minimal display matches the
reference DVI geometry and AUX.

The original German exercise produces two pages with explicitly supplied
Type1 resources and a Unicode map for the CM extension font's union glyphs.
Both pages were inspected and the AUX matches reference TeX byte-for-byte.
The first position difference already occurs in the pre-fix prefix. This
configuration uses the kernel's English fallback because it lacks the German
patterns. The full DVI geometry and extracted text differ from the reference.
With the installed German patterns selected, that build stopped at UTF-8
decoding of the legacy 8-bit pattern source.

The framed LSP replay covers the five e-TeX font-character queries in hover
and completion, in addition to retained protocol and output-pressure checks.

## Installed Type1 font maps and shared math dimensions (2026-12-01)

`source-pdf --dvips-map` selects a Type1 program and optional literal encoding
from an explicitly supplied map. A real two-page Computer Modern source and
a one-page Latin Modern EC source produce identical native PDFs with small
installed maps, the installed aggregate map, or explicit font bindings.
Against independent pdfTeX output, the 150 measured glyph positions differ
by at most 0.040 points. The rendered ink boxes match on all three pages.
Native direct-slot ligatures preserve their Unicode ligature characters.
The controls also cover override precedence, selected transforms and duplicate
keys, and protection of map files from PDF and managed auxiliary outputs.

The shared native and WASM math renderer supports selective `\smash` with
`[t]` and `[b]`. It adjusts logical height and depth and preserves the painted
glyphs, horizontal advance and origins. Forty-eight native CLI and
TypeScript/WASM cases agree on SVG, MathML and decoded PNG pixels. The
installed amsmath reference confirms the selected dimension and spacing rules.

## Physical source bytes and explicit kernel profiles (2026-12-01)

Classic byte input accepts physical non-UTF-8 files during initialization and
document execution. The original source offsets and input bytes survive
format save and restore. Diagnostics use reversible display escaping and
preserve the editor's UTF-16 locations. The local TeX Live German patterns
load unchanged, including the legacy bytes in their source comments.

With the installed English and German patterns, the unchanged exercise
matches the reference's two pages and 3,107 ordered glyphs, including scaled
point positions, sizes, and font identities. Its generated AUX matches
reference TeX byte-for-byte. The comparison uses genuine Type1 resources and
an explicit Unicode binding for the CM union glyphs.

The explicit source-format LSP profile uses the saved kernel to diagnose a
configured root and emits a completion notification per accepted analysis
generation. Framed checks cover edits, resource refresh, load failures,
byte diagnostics, and queue saturation.

The browser source API loads the same native format and explicit virtual
resources. A real installed-kernel article with amsmath generates exactly
the native CLI's PDF and AUX through the TypeScript/WASM API. Workbench
exposes the source profile through a local bundle and reports its backend
and build provenance. The browser source job accepts UTF-8 project text.

## Leaders and a two-pass report (2026-12-01)

Native leader glue retains aligned, centered, and expanded box or rule
patterns through packing, line breaking, and shipout. A native format
can retain the patterns alongside physical byte sources. Ordinary glue
queries and paragraph breaks retain their existing behavior.

An unchanged standard `report` document with a table of contents and
forward references completes two passes through the saved kernel.
Both passes match the reference's DVI geometry, AUX, TOC, and expected
diagnostic messages. The second pass positions all 287 glyphs on three
pages exactly. Extracted text matches the reference. All three native and
reference pages were inspected. The TypeScript/WASM API reproduces both
native PDFs and auxiliary files byte-for-byte, and framed LSP diagnostics
execute the final report with the same source format.

## Standard book with front matter and bibliography (2026-12-01)

The installed `book` class compiles through the native saved kernel with
`twoside` and `openright`. The document exercises a title page, front matter,
a table of contents, running heads, chapter and appendix references, a
numbered list, and a bibliography citation across two passes.

Both passes match the reference's 13 pages, complete ordered DVI glyph
geometry, AUX and TOC bytes, and reference messages. The first pass has 686
glyphs and the second has 771. Raw text extraction matches pdfLaTeX on both
passes. Layout extraction adds one empty line in the native list. All 13 final
pages were reviewed side by side at 90 DPI. Eight raster pages match exactly.
The other five differ by 25 to 171 pixels per page.

## PDF compilation from a source profile

The saved-kernel `latech.compile` command renders the accepted editor buffers
and publishes the PDF and authorized auxiliary files. The installed-kernel
`amsmath` article produces identical PDF and AUX bytes through the CLI, LSP,
and TypeScript/WASM. Framed checks cover FIFO snapshots, watched-index reload,
cancellation, revoked profiles, and preservation of existing outputs on errors.

Framed LSP compilation also reproduces both native passes of the 13-page book
byte-for-byte, including the AUX and TOC. A broken open-buffer edit and an
ungranted TOC write preserve all three output files. The TypeScript/WASM source
API independently reproduces both native book passes.

## Explicit TeX error recovery

The source CLI can continue after `\errmessage` in nonstop or scroll mode.
It prints the recovered diagnostics in order and returns status 1. The live
pdfTeX comparison covers 121 full error reports, including scoped help, nested
source context, mode switches, and the 100-error limit.

A two-page source job with two recovered errors produces the same native PDF
with fresh or saved initialization. Raw PDF text and generated auxiliary bytes
match pdfTeX. A later fatal or malformed command preserves the prior PDF and
auxiliary file. Replay from a saved format applies the same opt-in policy and
publishes the permitted auxiliary output after a completed job. The browser
source API retains fail-fast behavior.

## Scoped TeX restoration tracing

Live pdfTeX comparisons match 81 restore and retain entries across nested
groups, global assignments, register values, macro meanings, fonts, and boxes.
The unchanged expl3 test `m3plain002.lvt` runs through the intentional
group-loading error with status 1. Its complete normalized log matches both
live pdfTeX and the original pinned `.tlg`.

The TypeScript/WASM source API also returns a located restore diagnostic from
a saved-format job while preserving the original two-page PDF bytes.
With tracing disabled, a fresh saved LaTeX kernel reproduces both verified
book passes, including exact PDF, AUX, and TOC bytes.

## Vector EPS through stock graphicx

An installed-kernel article includes the same EPS figure twice with clipping,
scaled dimensions, and rotation. The CLI, framed LSP, cached WASM, and
Workbench produce identical PDF and AUX bytes with explicit EPS grants.
The 144 DPI comparison with TeX Live, dvips, and Ghostscript puts both figure
bounds within one pixel. Revoking the grant preserves existing native output.
Workbench also preserves the previous successful preview and recovers when the
source returns to the authorized figure.

## Saved-format typesetting replay

`run-format --format` with `--typeset` runs the source paragraph and page
builders without painting a PDF. Both passes of the standard book ship 13
semantic pages and match the PDF compiler's AUX and TOC bytes. An unsupported
document command keeps the prior artifacts intact. Three original LaTeX2e
cases for paragraph line counts and club penalties also match the complete
live pdfTeX logs over two passes.

## Shared glue in saved formats

Version 3 snapshots retain shared glue specifications across skip and muskip
registers. Live pdfTeX comparisons cover 21 ordinary and alignment-preamble
trace records and 14 records from saved and in-memory replay. Scoped copies,
arithmetic, and unit conversions preserve the observed restoration behavior.
The installed LaTeX `amsmath` article still produces byte-identical PDFs and AUX
files. Five alternating release pairs had overlapping timing ranges.

## Stock Hyperref through native source compilation

An A4 article with unchanged `hyperref` and its dvips driver completes both
passes using a freshly saved installed LaTeX kernel. The CLI, framed LSP and
cached WASM produce the same PDF, AUX and OUT bytes on each pass. The CLI's
second-pass AUX and OUT also match live TeX Live output after line-ending
normalization. A second reference path through dvips and Ghostscript verifies
the two link targets, three named destinations, the bookmark, the opening view,
title, author, creator and extracted text. The maximum measured differences
are 0.01356 bp for link rectangles and 0.00372 bp for destinations. Poppler
renders both PDFs and reports embedded native Type1 fonts with Unicode maps.
The separately checked 13-page stock book retains byte-identical PDF, AUX and
TOC output on both passes.

## Restored alignments and large diagnostic workloads

The saved-format alignment fixture retains private template controls alongside
ordinary controls with the same printed names. Disk and in-memory replay produce
the same two-page PDF and match live pdfTeX box measurements, trace records and
extracted words. Older, corrupt and inconsistent snapshots fail without
replacing a prior PDF. A separate CLI check saves and reloads 4,096 rescan
snapshots and exercises the physical-input quota independently.

The unchanged pinned LaTeX `github-0186` and `github-1015` cases each preserve
814 rollback notices and match their original transcripts in both passes. The
joint build retains both installed-book and stock Hyperref outputs in the CLI,
framed LSP and cached WASM paths checked above.

## Stock multipage longtable

An installed `longtable` job placed 46 rows over four pages. Three native
passes matched the live TeX Live reference on extracted page text, row breaks,
repeated headings and footers, and every AUX and LOT byte. The CLI, framed LSP
and cached WASM produced identical PDFs on each corresponding pass. Chrome
resolved the table reference and list of tables during a second build with the
first build's retained outputs. An unrecognized dvips special leaves the prior
PDF, AUX and LOT intact.

## Located TeX logs and editor warnings

A source job emits 300 log-only writes before a terminal warning from an
included file. Framed LSP publishes that warning and its call and definition
ranges, counts all 300 logs, and reports zero omitted diagnostics. Explicit
compilation and WASM return the located logs. A separate failing source retains
its fatal error and reports the exact omitted warning count. The mixed CLI
warning, log and recovered-error transcript matches the earlier build byte
for byte. Workbench shows the logs on demand under Build details and keeps the
late warning visible under Problems.

## Unix null device and TeX Live 2025 builds, 2026-12-16

On Linux with the Debian TeX Live 2025 installation copied to
`/root/.cache/texlive-2025`, `latech build examples/rain-gauge/main.tex` stopped
during source-format initialization at `expl3-code.tex:13194`. Expl3 probes
`/dev/null` through `\file_if_exist:nTF`, which reaches `\pdffilesize`; the host
rejected the character device as "not a regular file". The host now exposes
`/dev/null` with zero length, empty binary contents and empty text, matching
pdfTeX's `\pdffilesize{/dev/null}` = 0 and
`\pdfmdfivesum file{/dev/null}` = `D41D8CD98F00B204E9800998ECF8427E`.
`cargo test -p latech-host --locked` passed the new Unix null-device contract.

After a 34,735.88 ms first-use format capture, `latech build` produced a
two-page 208,847-byte PDF in 1,025 ms including both passes, rendering and
publication. PyMuPDF 1.28.6 compared both pages with pdfLaTeX 1.40.28 (TeX Live
2025) at 72 and 144 dpi. Extracted text and RGB pixels matched on both pages.
The same cached build also produced `charging-curve` (1 page, 239,454 bytes,
3,021 ms), `charging-slides` (5 pages, 176,648 bytes, 4,473 ms),
`research-paper` (2 pages, 372,672 bytes, 2,095 ms, with in-memory BibTeX), and
`source-latex` (1 page, 105,052 bytes, 255 ms). The remaining journal examples
were not built because acmart, REVTeX and elsarticle were not installed. These
timings are single local observations, not comparative performance samples.
After installing `texlive-publishers` and `cm-super` into that test
installation, `lost-sample` (1 page), `thermal-ring` (2 pages) and
`pulse-logger` (2 pages, three passes with in-memory BibTeX) also built.

## pdfTeX string conversions and aligned continued fractions, 2026-12-16

The opt-in pdfTeX string primitives `\pdfescapehex`, `\pdfunescapehex`,
`\pdfescapename` and `\pdfescapestring` passed eight focused Rust integration
tests and a saved-format CLI round-trip. The tests cover the complete 256-byte
name and literal-string tables generated from pdfTeX 1.40.28, odd and non-hex
unescape input, NUL and 8-bit bytes, argument expansion, escape characters,
source error spans and the 1 MiB limit. Native format opcodes 533–536 round-trip
through capture and restoration. The reference probe and Latech produced the
same conversion events for hex, unescape, name and string cases.

Native math now accepts `\cfrac[l]`, `\cfrac[c]` and `\cfrac[r]`. Six Rust tests
verify the unchanged centered default, `[l]` and `[r]` numerator placement,
explicit `[c]`, whitespace and grouping, display style, source origins and
located invalid-option errors. CLI SVG and MathML runs reported numerator x
positions 0.00000, 1.05000 and 2.10000 em for `[l]`, default and `[r]`, with
`numalign="left"` and `numalign="right"` in MathML. PDFTeX with `amsmath`
confirmed that only the numerator moves and that `[c]` is accepted.

## Short Type 1 PFB zero padding, 2026-12-16

A real-document differential audit against TeX Live 2025 found that
`fibr84.pfb` from the `ibygrk` fonts has a 448-zero trailer padding, while the
reader required at least 512 zeros. The trailer validator now accepts shorter
zero runs and still requires a leading `cleartomark` token, tokenizes the
trailer structure and preserves the existing size limits. The Type 1
integration suites passed, including the synthetic short-padding case and the
missing-`cleartomark` rejection. The minimized `fibr84` document now gets past
font loading and stops at an explicit missing Unicode mapping for the font's
custom `ksi` glyph name, which remains a separate compatibility gap. The
`ibycus-babel-test` failure changed to the same Unicode-mapping boundary; it
was not counted as a passing real-document build.

## Input extensions and generated-file stabilization, 2026-12-16

The shared input resolver now follows TeX's default extension search: names
ending in `.tex`, `.fd`, `.cls`, `.sty`, `.ldf`, `.clo`, `.def`, `.bbl` or
`.aux` resolve only as written, while other names try `<name>.tex` before the
bare name. This is applied consistently to local and indexed tree lookup,
size/checksum/file-object queries, numbered read streams, staged inputs and
in-memory files, while binary image and TFM lookups stay exact. Multi-pass
jobs now carry forward generated files not rewritten by a later pass so the
effective output set matches TeX's on-disk state; rewritten files replace the
prior bytes and origins.

New core, host and PDF tests passed, including extension suffix cases,
no-append binary behavior, generated carry and changed/new file reruns. Both
minimized real-document reproductions (`foo.ltd.tex` lookup and `gen.fd`
generated-file stabilization) now succeed in two passes. PyMuPDF comparison
with two-pass pdfLaTeX found identical page counts, boxes, normalized text and
0.0 maximum mean absolute pixel difference for both reproductions, both
`book-remarkbox` documents (10 pages each), and the six examples checked
(`rain-gauge`, `charging-curve`, `charging-slides`, `research-paper`,
`lost-sample`, `thermal-ring`, with 0.000000 pixel difference). Separate
remaining font Unicode-mapping gaps in `teubner-doc` and `ibycus-babel-test`
were still reported explicitly and were not counted as passes.

## Raw source parser structural false positives, 2026-12-16

The raw editor parser now performs verbatim-aware tokenization with protected
macro/parameter/operand spans, supports custom verbatim environment
declarations, handles character-token `\let` operands and brace depth,
conservatively recognizes optional brackets with command-specific
diagnostics, rejects `#` environment names, carries deferred `\end` across
argument groups, and stops structural scanning after top-level `\endinput` or
`\end{document}`. Twelve new `raw_syntax` regression tests cover the audit
reproducers, preserved real errors, lossless token coverage and repository
diagnostic fixtures.

An audit of 8,544 TeX Live files reduced error-bearing files from 679 to 303
(376 fixed, 0 newly error-bearing) and parsed Error diagnostics from 3,390 to
1,393. The minimized reproducer corpus dropped from 55 Error diagnostics over
42 files to 8 over 7 files. Known remaining false positives are non-UTF-8
input (out of scope), conditional branches, category-code percent changes and
discarded macro arguments. Repository fixtures preserved `examples/broken.tex`
as the single `3:14 L0002` error, made `meanings.tex`/`tokens.tex` exit 0 with
no Error diagnostics, and retained genuine errors in `dt-bahasa.def` and
`footmisx.sty`. Follow-up optimization `dbb163e` (merged as `a3922bf`)
eliminated the two-pass verbatim parser overhead and restored LSP edit
latency while preserving every audit outcome; see
[PERFORMANCE.md](PERFORMANCE.md).

## Debug dense hyphenation lookup, 2026-12-17

A debug-build stock run exposed an eager arithmetic underflow in the dense
hyphenation-edge cache: `(entry != 0).then_some(entry as usize - 1)` evaluated
the subtraction before the zero check, panicking in debug builds while release
masked it. The lookup now uses an explicit zero check before subtracting, so
the missing-edge path returns `None` in both profiles; all workspace debug
tests pass.

## Incremental LSP windows, lazy indexes and syntax regions, 2026-12-17

The line-index splice was exercised by a randomized test of 3,998 edit
versions against a fresh scan, covering CR, LF, CRLF, non-BMP and replacement
text. The preserved-structure assertion checks that returned token kinds, node
token ranges and command spellings match a fresh parse whenever the snapshot
reports preservation. The workspace suite, including protocol tests comparing
borrowed diagnostics against owned JSON over every node and byte limit,
passed, as did formatting and strict Clippy.

Framed alternating release comparisons against `d713d06` matched response
bodies byte-for-byte for initialize, diagnostics, symbols, folding, selection,
semantic-token full/cached/delta, completion, hover, definition and references
across the 301,661-byte fixture. Focused differential runs matched blocked
stdout, partial-frame output limits, 524 kB boundary responses, invalid edit
batches, multiple documents, oversized responses, 2,003 ranged edit responses,
concurrent cancellation/stale ordering canonicalized by message kind,
semantic-token history replay and varied edit history. A randomized project
differential over 8 seeds and 80 edits compared 4,379 response bodies per
binary with all citations, labels, lint diagnostics, completion, rename and
navigation equal.

Seven-pair per-mode edit medians and 20-edit sequences are recorded in
[PERFORMANCE.md](PERFORMANCE.md); every sequence response hash matched. The
near-32 MB whole-document stress attempt is not a pass or regression result:
the baseline process reached about 3.5 GiB RSS and the kernel OOM killer
terminated it in this environment. Final-tree formatting, strict workspace
Clippy, workspace debug tests, release CLI/LSP builds, release WASM build,
TypeScript build, 12/12 frontend contracts, strict smoke conformance (4
compatible passed, 1 expected rejection) and the 26-test conformance verifier
(1 skipped) passed.

## PDF import xref, object sharing and stream validation, 2026-12-17

The accepted PDF import series was tested against the pre-change binary with
identical `source-pdf` commands, output paths, fresh-process timing pairs and
separate caches. Every source-PDF fixture pair produced an identical PDF,
stdout and stderr hash; whole-document handout and talk builds also produced
identical PDFs and streams. The error harness matched 16/16 cases including
truncated, missing-EOF, encrypted, bad-Flate, annotation, empty, missing,
invalid-page and unsupported-attribute PDFs, boxed page imports, AUX fact
publication, compressed output and a budget-exhaustion page.

A stage probe built from the final tree matched the baseline on all fixture
and real PDFs (100 differential `check`/`limits`/`fuzz`/`subst` comparisons,
0 mismatches) and 34 revision, hybrid, object-stream, incremental and sparse
mutation comparisons with up to 20,000 edits; over 600,000 mutated PDFs gave
the same outputs, errors and budget charges, including sweeps starting near
each limit. Text and pixels matched across 121 rendered pages from five
importing PDFs. The new regression tests cover shared objects, xref ordering
and revisions, name/integer scanning, content validation and budgets; the
nine added importer tests also pass against the pre-change importer.
Formatting, strict workspace Clippy (native and wasm32), all workspace debug
tests, release CLI/LSP builds, release WASM and TypeScript builds, 12/12
frontend contracts, strict smoke conformance (4 compatible passed, 1 expected
rejection) and the 26-test conformance verifier (1 skipped) passed on the
merged tree.

## Workbench visible-line blocks and worker-side syntax scopes, 2026-12-17

The workbench interaction wave was checked with 12 alternating headless
Chromium pairs on a 600-line, 44 KB file inside a 512-file project, comparing
against the a16ff66 assets with identical proof hashes for fixture, tree,
syntax, diagnostics, PDF, response and status in all 24 runs. A seeded 440-step
edit/scroll/file-switch/resize run matched screenshots, markup, caret, Problems
panel and browser storage; 40 scroll jumps and 10 pane enlargements showed no
unhighlighted visible line. Default and explicit-include analysis results kept
their hashes, `includeNodes: false` matched the derived compact shape on five
inputs, invalid `includeNodes` was rejected, and cross-file reference
diagnostics matched. All workbench JavaScript passed `node --check`, and a
strict TypeScript check confirmed both analysis request overloads and the
absence of `nodes` on the compact result. `referenceSummary` retains a fallback
for full analysis results. The final tree also passed formatting, 12/12 frontend
contracts, strict smoke conformance (4 compatible passed, 1 expected rejection)
and the 26-test conformance verifier (1 skipped).

## Default build repeated-pass elimination verification, 2026-12-17

The repeated-pass change records the whole first pass across the preamble
checkpoint under one 16,384-request/32 MiB budget and replays body requests in
order against a cloned next-pass provider, committing the clone only on full
match. The two new journal tests cover shared checkpoint budgets and overflow,
and prefix-versus-remaining provider commit/rollback behavior (before and after
an external file change and missing AUX). Two new build integration tests cover
warm pass skipping with prefix and open-stream cases, unchanged `"2 passes"`
output, `--max-passes`, token limits, automatic versus explicit random seeds,
clock reads, generated-size lookups, stale AUX and TeX failure; the earlier
journal tests passed unchanged.

A clock-frozen differential harness ran 125 baseline/final build and
`source-pdf` cases comparing exit code, stdout, stderr and the hash/mode of
every file: 0 differences, with 42 cases skipping pass 2. Cases included all
repository examples warm/clean, stale or edited AUX, BibTeX with and without
BBL, random/clock reads, generated files, oscillating counters, include trees,
interaction mode, journal overflow, symlinked/read-only outputs, malformed
inputs and TeX errors. Alternating pinned release pairs measured 15 pairs per
project with identical combined PDF/stdout/stderr hashes; clean builds showed
only noise. The merged tree passed formatting, strict workspace Clippy, all 318
workspace tests, release CLI build, WASM/TypeScript build, 12/12 frontend
contracts, strict smoke conformance (4 compatible passed, 1 expected rejection)
and the 26-test conformance verifier (1 skipped).

## LSP per-request bindings and span shifts verification, 2026-12-17

The per-request binding model was checked by a new project test over ten
include-order cases covering duplicate definitions, definitions before, after
and between inclusions, nested includes, same-file definitions and duplicate
definitions in one file; it asserted identical definition, completion label and
reference visibility. A randomized include-graph differential compared 150
seeds / 100,002 response bodies per binary across hover, completion,
definition, references and rename, and the project differential compared
4,379 bodies per binary; both had zero differences. The 13 focused LSP
scripts (cancellation, stale versions, boundary/overflow output, invalid
batches, ranged edits, multi-file, history, varied history, project diff and
include graph) passed byte-for-byte. The merged binary also matched 13,344
include-graph bodies and 1,609 project-edit bodies in a spot run.

Snapshot tests compare relocated node and symbol spans against a fresh parse
for every preserved edit; the shift mapping returns `PreservedSyntax` and the
LSP relocates region indexes and symbol bounds from it. The final tree passed
formatting, strict workspace Clippy, workspace tests, release CLI/LSP builds,
release WASM and TypeScript builds, 12/12 frontend contracts, strict smoke
conformance (4 compatible passed, 1 expected rejection) and the 26-test
conformance verifier (1 skipped). The near-32 MB stress case was not run
because the baseline previously exceeded available memory.

## TeX raw-run scanning verification, 2026-12-17

The raw-run fast path was verified against the pre-change engine with a
token-level differential runner: 14,256 executions, 6,622 fatal errors,
31,393 output tokens, 27,005 expansion records and complete source-map and
diagnostic records matched exactly (diff SHA-256 `072c9049…`). Warm example
builds produced identical PDF, stdout and stderr hashes in every alternating
pair, with five-pair measurements on rain-gauge, research-paper,
charging-slides and thermal-ring plus a separate three-pair merged-binary
check. Formatting, strict workspace Clippy, all workspace tests, release
CLI and WASM/TypeScript builds, 12/12 frontend contracts, strict smoke
conformance (4 compatible passed, 1 expected rejection) and the 26-test
conformance verifier (1 skipped) passed on the final tree.

## Fast Math command lookup and glyph raster streaming verification, 2026-12-17

The Fast Math parser changes were checked against the baseline module with
the extended differential corpus (11,838 rendered / 27,134 rejected
expressions), the exhaustive differential run (23,610 ok / 54,790 errors),
browser checks and 944 bridge/WASM calls in each TypeScript/WASM combination,
all with identical output and error hashes. The generated declaration file
matched baseline byte-for-byte, and paired Node measurements confirmed the
corpus gains. The raster changes were checked against the baseline
implementation on all 2,731 bundled glyph bytes, 80,000 random polygon/budget
cases, 40,000 tie-boundary cases, 200,000 stress-budget cases and 944 JS/WASM
calls in each of three combinations with exact RGBA, error text, work-budget accounting and
remaining-work values; paired micro and math raster measurements confirmed
the gains with identical output hashes. The final tree passed formatting,
strict workspace Clippy, all workspace tests, release CLI/WASM/TypeScript
builds, 12/12 frontend contracts, strict smoke conformance (4 compatible
passed, 1 expected rejection) and the 26-test conformance verifier (1 skipped).

## Fast Math scripts, tables and macro scopes verification, 2026-12-17

The script/table/macro scope wave was checked against the baseline module
with the repository differential corpus (11,838 rendered / 27,134 rejected),
the 78,400-case exhaustive differential, 25,672 boundary cases, 120,000 seeded
fuzz cases, 774 targeted environment/rule/macro-scope cases and 630 Chromium
DOM MathML and bounding-box checks; all output and error hashes matched and
`dist/index.d.ts` stayed byte-identical under TypeScript 5.1.6 and 5.9 strict
builds. The merged tree also passed `node --check`, the merged differential
run and paired Node measurements reproducing the script/table/macro/error
gains. Rust sources were unchanged by this wave.

## LSP settled disk validation and borrowed response streaming verification, 2026-12-17

The refresh and serialization wave passed all 13 focused/randomized LSP
differential harnesses byte-for-byte against baseline, including 100,002
random include-graph response bodies, 4,379 project-edit bodies, cancellation,
UTF-16 edits, output limits, invalid batches, ranged edits, history and
concurrent requests; the merged binary rechecked project edits (4 seeds, 1,609
bodies) and include graphs (30 seeds, 20,961 bodies), plus a 3-pair harness
reproduction with identical bodies. New tests cover borrowed `bool`/`u32`
JSON boundary values and output limits, rapid same-length disk overwrites,
settled validation reuse, newly created shadow files and restored fallbacks.
The final tree passed formatting, strict workspace Clippy, all 321 workspace
tests, release CLI/LSP builds, release WASM/TypeScript builds, 12/12 frontend
contracts, strict smoke conformance (4 compatible passed, 1 expected
rejection) and the 26-test conformance verifier (1 skipped).

## TeX register maps and recent-definition cache verification, 2026-12-17

The register-hasher and definition-cache wave was verified with the
token-level differential runner: 14,256 executions, 6,622 errors, 31,393
output tokens and 27,005 expansion records matched the baseline byte-for-byte
(diff SHA-256 `072c9049…`), and every timed example build matched PDF, stdout
and stderr hashes. The final tree passed formatting, strict workspace Clippy,
workspace tests, release CLI/LSP builds, release WASM/TypeScript builds,
12/12 frontend contracts, strict smoke conformance (4 compatible passed, 1
expected rejection) and the 26-test conformance verifier (1 skipped).

## TeX input frames, count storage and slice scans verification, 2026-12-17

The frame/count/slice-scan wave passed two independent differential harnesses
against the previous main byte-for-byte: the token-level runner matched
14,256 executions, 6,622 errors, 31,393 output tokens and 27,005 expansion
records (SHA-256 `072c9049…`), and the engine/format corpus matched 14,304
cases, 6,634 errors, 31,615 output tokens and 27,045 expansion records
(SHA-256 `c38ddec1…`). The native-format harness matched stock, small and
plain format roundtrips, allocation-budget boundaries, truncation and
corruption/repair outcomes exactly (SHA-256 `5d315944…`). All paired
benchmark runs matched their PDF/stdout/stderr and work-directory hashes, and
new unit tests cover direct count storage against a map across low, parameter
and sparse ranges plus let-alias, outer, conditional and recovery-preview
raw-run paths. The final tree passed formatting, strict workspace Clippy,
workspace tests, release CLI/LSP builds, release WASM/TypeScript builds,
12/12 frontend contracts, strict smoke conformance (4 compatible passed, 1
expected rejection) and the 26-test conformance verifier (1 skipped).

## WebAssembly scalar glyph raster paths and bounded edge reuse verification, 2026-12-17

The raster wave matched all seven native output hashes exactly (RGBA, PNG,
glyph, fraction, deep, cubic and math-font rasters) and all four WASM warm
hashes; the 944-case cross TypeScript/WASM check matched across all three
module combinations (19 errors each, identical hash `d4fa69d1…`), and all 54
CLI comparison files matched after masking elapsed times, including six PDFs,
PNG/SVG outputs, error messages and exit codes. New unit tests compare the
block and pixel span accumulators across critical endpoints and work budgets
and check live-edge handling when stems end and start together. The final tree
passed formatting, strict workspace and wasm32 Clippy, workspace tests,
release CLI/LSP builds, release WASM/TypeScript builds, 12/12 frontend
contracts, strict smoke conformance (4 compatible passed, 1 expected rejection)
and the 26-test conformance verifier (1 skipped).

## PDF Flate decoding, streaming validation and predictor reuse verification, 2026-12-17

The import wave passed 100 differential checks against baseline on the final
merged stage harness: all fixture and real PDFs matched exactly, four
fixtures passed exhaustive budget-limit sweeps, and 4,000-mutation fuzz and
substitution seeds matched too (`ok=100 bad=0`). The extended suite matched
all 34 checks across eight real fixtures, two seeds of 20,000 fuzz and 20,000
substitution mutations each, plus limits and figure probes
(`ok=34 bad=0`); the CLI error matrix matched 16/16 cases, and every paired
import benchmark produced identical output, stdout and stderr hashes. New
unit tests cover the deep Huffman subtable table bound, Adler-32 across
chunk/alignment boundaries, streaming validation versus inflate, and shared
scratch-table parity on corrupted checksums. The final tree passed formatting,
strict workspace Clippy, workspace tests, release CLI/LSP builds, release
WASM/TypeScript builds, 12/12 frontend contracts, strict smoke conformance
(4 compatible passed, 1 expected rejection) and the 26-test conformance
verifier (1 skipped).

## Frame-token emission and provenance lookup verification, 2026-12-19

The direct frame-token path and provenance lookup cleanup were checked on the
six shared-corpus projects with separate warm baseline and candidate format
caches: two windows of 15 alternating pinned release pairs produced identical
PDF SHA-256, stdout, stderr and exit status in all 180 timed runs. Deterministic
`perf stat instructions:u` fell 0.91–1.24% and user branches 0.61–1.13% across
all six fixtures; wall and CPU paired medians leaned 1.4–3.1% lower (17–22 wins
of 30 per fixture) with overlapping total ranges under shared-host load.
A standalone format probe (327,790 traces, 29,238 names) round-tripped bytes
identically and measured -0.481 ms paired median over 11 process pairs (6/11,
overlapping ranges) with five-load instructions -0.78%. New tests cover cached
name lengths across pages and clones, masked recent-cache collisions and wide
definition ends, and body/argument frame-token origins. The final tree passed
formatting, strict Clippy for `latech-core` and `latech-cli` all targets, 99
unit tests, 38 focused integration tests across four suites, 13 additional
format/input tests and 20 CLI build-cache tests. Limits: native Linux release
CLI only; host ranges overlap; format decode gains alone are modest; browser
and WASM builds were not benchmarked.

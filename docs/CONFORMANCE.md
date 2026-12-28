# Local TeX and LaTeX conformance

The suite is the compatibility work list. It records exact inputs, expected
observables and results; it does not redefine unsupported behavior as success.
No finite suite proves that every possible TeX program works. The target remains
full compiler, parser, linter, LSP and WASM compatibility, with actual rendering
and stability checks as well as source execution.

## Short local loop

Blood builds the native tools and runs the offline smoke cases. A TeX
distribution and Git are optional for this loop.

```sh
blood build --dev latech.cli.main -o target/debug/latech
blood run latech.scripts.conformance.main -- --suite smoke --strict
blood test scripts/src/conformance/verify_conformance_tests.blood --engine native
```

The runner records expected rejections separately from successful executions.
Use `--reference` to compare declared events and generated files against an
installed reference engine. The runner stages a separate copy of the fixture,
disables shell escape and stops processes that exceed the time or log limit.
Reference jobs run only for cases that declare a comparison.

`latech.scripts.check_frontends.main` exercises actual stdio LSP sessions and the public
WASM/TypeScript API after the workspace and browser package have been built.
It checks unsaved edits, native/WASM output parity, source locations and failed
compile preservation. See its `--help` for explicit Node and artifact paths.

The [source PDF geometry inspector](#compare-classic-dvi-files) compares ordered
glyph names, actual TFM integer advances, scaled-point positions, sizes and
rules against a classic TeX DVI using Blood's PDF package.

```sh
blood build --dev latech.cli.main -o target/debug/latech
blood build --dev latech.lsp.main -o target/debug/latech-lsp
blood run latech.scripts.web.main -- build workbench
blood run latech.scripts.check_frontends.main
```

Use `--only lsp` to skip the browser build or `--only wasm` to skip the
language server. The verifier records each contract independently in
`target/conformance/frontend/<run-id>/report.json`. A missing diagnostic
fails its case. Later checks still run if the server is responsive.

## Cross-platform regression checks

The host runner executes 15 local checks against a supplied CLI binary and the
Blood toolchain. Build the CLI for the current host and run the
platform tests from the workspace root.

```sh
blood build --dev latech.cli.main -o target/debug/latech
blood test scripts/src/conformance/cross_platform_tests.blood --engine native
blood run latech.scripts.check_cross_platform.main -- \
  --binary target/debug/latech --output target/cross-platform
```

Use `--blood <executable>` to select the Blood toolchain. Both web checks
run `latech.scripts.web.main` through `blood run --dev`.
By default the TRIP self-test and four help probes use `blood run --dev`.
To reuse prebuilt checkers, pass `--tools-dir <directory>` containing
`check-trip`, `check-allocations`, `check-memory`, `check-document-matrix` and
`package-release` with the host executable suffix. The other four Blood
self-tests still run via `blood test`.

The runner validates the input paths, host binary format and limits before
launch. Use `--timeout <seconds>` for up to 300 seconds per process and
`--max-log-bytes <bytes>` for up to 16 MiB per stream. Each run gets a new
directory under `--output` containing its logs, report and two compile artifacts.

| Check | Kind | Validated observation |
| --- | --- | --- |
| `cli.version` | CLI | One `latech <semver>` line matching the workspace version format |
| `cli.help` | CLI | `Latech:`, `Usage:` and `latech compile` usage text |
| `cli.compile` | CLI | Two compiles of `examples/project/main.tex`, valid `%PDF-`/`%%EOF` outputs, page/output line and identical SHA-256 bytes |
| `cli.check-reject` | CLI | Nonzero exit plus `broken.tex:3:14: Error L0002:` on `examples/broken.tex` |
| `blood.web-help` | Blood | `latech.scripts.web.main -- --help` prints both build and serve usage lines |
| `blood.web-invalid` | Blood | `latech.scripts.web.main -- invalid` exits nonzero with both usage lines on stderr |
| `blood.memory-selftest` | Blood | Memory accounting and budget tests pass |
| `blood.allocations-selftest` | Blood | Allocation report and budget tests pass |
| `blood.package-release-selftest` | Blood | Release archive and malformed input tests pass |
| `blood.document-matrix-selftest` | Blood | Document matrix regression tests pass |
| `blood.trip-selftest` | Blood | The filter and transcript checks print `check-trip self-test: PASS` |
| `blood.check-allocations-help` | Blood | Observer, budget and restored-build options appear |
| `blood.check-memory-help` | Blood | Binary, format, RSS and commit options appear |
| `blood.package-release-help` | Blood | Binary, version, target and output options appear |
| `blood.document-matrix-help` | Blood | Binary, reference and strict options appear |

Statuses are explicit and counted separately:

- `PASS` means the check ran on this host and its exit code and output contract
  matched. It increments `summary.passed`.
- `FAIL` means a launch error, timeout, log bound, exit mismatch or output
  contract mismatch. It increments `summary.failed`.
- `SKIP` means a host check could not run. It increments `summary.skipped`, leaves
  `summary.hostChecksPassed` false and makes the command return nonzero with
  `result=INCOMPLETE`.
- `BLOCKED` is a native-host plan row only, never a check result. On Linux the
  Windows and macOS rows are `BLOCKED` with `verified=false`; the report prints
  `native hosts not run: windows, macos`. `PASS_HOST_CHECKS` means every
  selected host check ran and passed on this host, not that Windows or macOS
  ran.

`report.json` records the host architecture, target, path separator and
executable suffix. Schema 2 records the `tools.blood` path and version,
the CLI binary format and hash, the check logs and the compile output hashes.
`summary.txt` gives the outcome and the platform rows. The process plan uses
a separate process group with grouped `SIGKILL` cleanup on POSIX. On Windows
the plan uses `CREATE_NO_WINDOW`, a separate group and Job Object cleanup.

### Native-host blockers

A Linux run can verify the Linux row only. The Windows and macOS rows stay
**BLOCKED** with `verified=false` until the checks run on the corresponding
host. Testing platform plans on Linux cannot verify native executables or
process cleanup.

- **Windows** requires a native PE build such as `target\release\latech.exe`
  and Blood. Run `latech.scripts.check_memory.main` for [peak working
  set and private commit](PERFORMANCE.md#windows-blood-memory-budgets).
  The [native process tests](BLOOD-SCRIPTS.md#native-process-verification)
  cover assignment failure and cleanup independently of the full host suite.
- **macOS** requires a native Mach-O build and Blood. Run
  `latech.scripts.check_memory.main` with BSD time and an explicit `--rss-mib`.
- On each host, run `latech.scripts.check_allocations.main` with explicit
  `--requests` and `--bytes` budgets outside Linux. Run
  `latech.scripts.release.main` on the target OS to verify the extracted
  binary. Record those results and the document matrix or upstream
  comparisons in separate host-specific output directories.

## Base classes and required packages

A local TeX Live 2026 comparison used 50 documents. Each engine read
the same input files. Every successful Latech page matched pdfLaTeX
in page size and full RGB rendering at both 72 and 144 dpi. The text
column counts documents with identical extracted text.

| Documents | Rendered | Matching pages | Matching text |
| --- | ---: | ---: | ---: |
| All installed `latex/base` classes | 11 of 11 | 25 | 11 of 11 |
| Required package families | 36 of 36 | 44 | 30 of 36 |
| First aid and metadata examples | 3 of 3 | 3 | 3 of 3 |
| Total | 50 of 50 | 72 | 44 of 50 |

The class examples cover `article`, `book`, `report`, `letter`, `proc`,
`slides`, `ltnews`, `ltxdoc`, `ltxguide`, `minimal` and `source2edoc`.
They include a newsletter that sets the title and author before
`hyperref` replaces them. The package checks combine AMS math, graphics,
Cyrillic, Babel and the tools bundle. Examples include trimmed figures,
an external document reference, rotated pages, tables spanning pages and
a bilingual field report. The T2C and X2 jobs used locally generated
metrics supplied to both engines.

The fixed-font sample uses `\DeclareFixedFont`, which saves the current
font with `\let` and `\the\font`. Both `\let` and `\futurelet` now retain
the selected font when they encounter the resulting selector.
The sample's tie character extracts as U+2040 in Latech and U+001A in the reference.
Five other documents have extraction differences in arrays, cases,
diagrams or large operators. The LCY example uses a supplied
[PK bitmap font](SOURCE-PDF.md#pk-bitmap-fonts). Both engines preserve
local character codes in that example. Matching those codes does not
establish Cyrillic Unicode extraction.

The default `\DocumentMetadata{lang=en-US}` example produced PDF 2.0.
With the same job clock, the CLI, Node and Chromium produced identical
PDF bytes. With the reference clock, both WebAssembly runs matched all
12,085 bytes of pdfLaTeX's XMP packet.

The [phase-III article](SOURCE-PDF.md#tag-a-pdf) contains a numbered
heading, a paragraph and a two-item list. The comparison followed all
17 reachable structure elements and the seven marked content IDs. It
also checked the parent and ID trees, role and class maps, namespaces
and two associated files. The private namespace uses a generated
identifier, so the comparison normalized that identifier and indirect
object numbers. Poppler reported the same `ListNumbering` attribute
warning on both files. This example leaves general tagging and
accessibility conformance open.

Four additional diagnostic variants and the obsolete `amstex` package,
which both engines rejected, are outside the 50. These checks cover
selected workflows within each family. Exhaustive package parity is open.

## Pinned upstream inputs

The default full manifest contains 24 local contracts and inventories 1,961
upstream entries from four primary repositories: 1,985 entries in total.
The nine local diagnostic contracts also have a focused manifest,
`conformance/diagnostics.json`; all nine currently match complete independent
reference transcripts, including scoped `\outer` meanings.

| Repository | Entries | Purpose |
| --- | ---: | --- |
| TeX Live source | 5 | TRIP, e-TRIP and selected pdfTeX protocols |
| LaTeX2e | 1,702 | Core format and required bundles |
| LaTeX3 | 242 | expl3, package and backend cases |
| l3build | 12 | Regression framework examples/cases |

This is an input inventory. Entries without reviewed execution adapters are
`UNADAPTED`, never passed. The original `expanded.tex` now passes its complete,
unchanged 61-line reference transcript, including source and expansion contexts.
The unchanged l3build `plain-pdftex.lvt` also has a reviewed, opt-in adapter for
its complete 17-line `.tlg`, including its configuration-file check and both
intentional diagnostic contexts. The LaTeX3 `m3plain002.lvt` adapter checks
recovery from an explicit error and the five group-restoration records that
follow it. One-pass adapters cover 169 LaTeX3 macro cases, six backend
cases and 27 package cases across xparse (10), xtemplate (7), l3draw (6),
xfp (2), l3keys2e (1) and xcoffins (1).
Reviewed LaTeX2e adapters cover 371 base cases, one xparse-configured base
case, 35 AMSMath cases, one AMSMath-TU case, 146 cases across nine additional
base profiles, one base-TU case, 56 default tools cases, eight tools-search
cases, one tools-legacy case, 19 graphics cases, one cyrillic case, three
firstaid cases and 108 latex-lab cases across fourteen profiles. Six
l3build example cases and one l3build root test also replay
from the pinned l3build repository. Together with the three source/protocol
adapters above, 963 of the 1,961 upstream entries have reviewed execution
adapters. The other 998 upstream entries still await adapters.
TRIP and e-TRIP remain
whole protocols: initialization, special fonts, restored runs, intentional
errors, generated files and normalized DVI results all matter. Compiling one
input is not a TRIP pass. The primary protocols are documented by
[Web2c](https://www.tug.org/texinfohtml/web2c.html#Triptrap) and the
[LaTeX regression framework](https://github.com/latex3/l3build).

For classic TRIP, capture with `--input-mode classic-bytes --code-limits tex82`.
The saved format enforces 8-bit register and character bounds. The two
out-of-range assignments on lines 26 and 29 now produce the expected errors.
In nonstop and scroll modes, TRIP reaches the final `\end` and writes
`tripos.tex` and `8terminal.tex` byte for byte. The deliberate errors give
exit status 1.

In each mode, 11 of 13 initialization blocks and 181 of 182 replay blocks
beginning with `!` matched the TeX log exactly. The three `! OK` responses
on lines 78, 79 and 441 match the terminal wording. This count includes
an empty error message and a heading split by `\newlinechar` on lines 328
and 345. The earlier comparison missed both.
All 1,724 command and condition trace lines and 257 restoration events
matched in order in each replay. The comparison treats each group as
a separate sequence. All 15 missing-character warnings now appear in
order. The TeX82 profile also omits the e-TeX group stack at shutdown.
All 267 selected replay events matched in order in both modes. They
include 89 macro calls, 45 arguments, 22 token hooks, nine activity
displays and 102 page-building traces. The displays include five
current-page lists with held insertions. The full transcript remains
open. All five initialization displays and all 67 replay displays
starting with `>` matched without blank separator lines. This includes the
six `\everypar` contexts. With blank separators retained, 4 of 5 and 62 of
67 matched.

All 14 detailed shipout listings (949 lines per mode) and three compact
notices matched in order, including a rejected oversized page. TeX82 reports
the opening and closing brackets around the error. Long progress messages
can wrap at different columns. Allocator statistics still differ.

Batch mode now routes recovered errors, `\show`/`\showthe` context,
`\showlists` notices and runaway previews to log output only, and
nonstop or scroll mode restores terminal output. Under the exact upstream
filters, the TRIP terminal transcript fell from 2,058 to 99 lines, leaving 49
extra and 33 missing normalized lines. The e-TRIP terminal transcript fell from
1,393 to 34 lines, leaving 8 extra and 18 missing normalized lines (raw: 8
extra and 19 missing). Remaining terminal differences include startup
banners, terminal help-line suppression, error-context widths and allocator
notices.

The serialized DVI matched TeX Live on the ten counters for each of 16 pages,
four font definitions, magnification and maximum page extents. All 173 glyphs,
22 rules and two special payloads matched in order and at the same scaled-point
positions. Pages 5, 6 and 16 were empty in both files. Movement instructions
and stack usage differ. A two-page stock LaTeX article with cross-references
and display math also matched on all 194 glyphs, one rule and one special.

The pinned, unmodified `etrip.tex` reaches `\dump` with `make-format`
using `--input-mode classic-bytes --code-limits etex`. Both `run-format --typeset` and `source-dvi` restored
that format in nonstop and scroll modes. In each mode the initialization
error and all 180 replay blocks beginning with `!` matched TeX Live 2026.
The intentional errors produce exit status 1. Both jobs wrote identical
`etrip.out` bytes. The three DVI pages were empty in both engines, with
matching counters, magnification and maximum extents. This run exercises
no drawing operations. The 192-byte and 220-byte DVI files differ in encoding.

A second comparison matched all 17 initialization and 1,254 replay
payloads in both directions for each mode and both replay commands. It
counts 903 diagnostic payloads, 338 messages and writes, ten input
notices, one file opening and two page notices. Of the 338 messages
and writes, 20 reached the terminal and 318 stayed in the log. This
comparison excludes headers, footers, main file delimiters, allocator
statistics and whitespace between events.

All 338 observed message and write payloads appeared in reference order.
An earlier check only looked for the 336 payloads Latech produced and missed
two absent writes. A separate comparison now checks both directions for
the protected alignment writes at lines 1115–1117. One long write needed
TeX's 79-column wrapping for comparison. Full log and terminal comparisons,
including tracing, resource statistics and interaction, remain open for
both protocols. Neither run counts as a full conformance pass.

### TRIP and e-TRIP protocol automation

`latech.scripts.check_trip.main` automates the local TRIP and e-TRIP comparison
protocols. It stages the unmodified pinned inputs, verifies their hashes against
the catalog, renders the PL/TFM round trip with `pltotf` and `tftopl`, runs
format initialization, restored-format and source-DVI jobs, reconstructs log
and terminal event transcripts, and applies the exact upstream `sed` filters.
Every comparison writes raw and normalized unified diffs and a JSON report with
raw and normalized line counts; a failed or partial transcript is never a pass.
`--protocol`, `--binary`, `--reference-dir`, `--reference-bin`, `--work-dir`,
`--timeout` and `--report` bound the run. The built-in self-test checks the
filter interpreter, event transcript parsing and diff accounting:

```powershell
blood test scripts/src/conformance/trip_filters.blood --engine native
blood run latech.scripts.check_trip.main -- --self-test
blood run latech.scripts.check_trip.main -- --protocol all --binary target/release/latech --reference-bin /usr/bin --work-dir target/conformance/trip --report target/conformance/trip-report.json
```

The current report records the remaining TRIP and e-TRIP transcript and DVI
differences instead of collapsing them into a compatibility pass. The e-TRIP
compatibility-mode stage is reported as `UNSUPPORTED` because the pinned cache
has no `ctrip`/`xtrip` reference logs and the native engine does not expose the
e-TeX compatibility switch. A full protocol pass remains open.

A separate extended-mode probe compared all 66 e-TeX control sequences
and their aliases before and after format reload. Their meanings, existence
checks, token categories and sampled values matched. Further checks
covered 423 last-line fitting cases in both recovery modes, 40 penalty
queries, 82 group and conditional reports and 42 vertical split cases.
For 46 display cases the preceding line measurements, box listings and
DVI geometry matched. A separate set of 32 directional pages matched
298 glyph, rule and special operations. These comparisons include
nested runs, copied boxes, leaders and restored formats.

## Compare classic DVI files

Point the Blood DVI inspector at a
directory containing the TFM files used by both runs. It checks the page
chain, font records, stack balance, units and trailer, then compares the
page metadata and ordered operations. It ignores comments, font numbers
and equivalent opcode choices. It compares raw specials without executing
them. Exit status 0 means the decoded contents match, 1 signals a difference
and 2 signals an unreadable or unsupported input.

```powershell
blood run latech.scripts.inspect_dvi.main -- actual.dvi reference.dvi --tfm-root ./metrics
blood run latech.scripts.inspect_source_pdf.main -- native.pdf reference.dvi --tfm-root ./metrics --pfb-root ./fonts
```

Both commands write JSON and leave their inputs unchanged. The PDF inspector
expects explicitly encoded Type 1 glyphs and untransformed rules. Set
`--origin-sp` and `--paper-height-sp` to override the one-inch origin and A4
page height. Unsupported DVI units, specials and PDF operations fail explicitly.
A geometry match alone does not establish text extraction, font-program, color
or raster equivalence.

To isolate position rounding for a raster comparison, make a **separate**
PDF from the matching reference PDF and DVI. The following command reuses
the reference page fonts and writes new painting commands at the DVI positions.

```powershell
blood run latech.scripts.dvi_exact_pdf.main -- reference.pdf reference.dvi --tfm-root ./metrics --output exact.pdf
```

Label this file as a repositioned comparison artifact. Keep the original
reference PDF for comparisons against the engine's default placement.

## Fetch the upstream corpus

Fetch the pinned, unchanged source data once with Git:

```powershell
blood run latech.scripts.conformance_corpus.main -- fetch
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
blood run latech.scripts.conformance.main -- --suite upstream --filter texlive-source.expanded --strict
```

The `plain-pdftex.lvt` adapter needs an explicitly supplied local TeX
installation. It extracts `regression-test.tex` using the pinned, unchanged
`l3build.ins` and `l3build.dtx`, stages the original `regression-test.cfg`, and
loads the same installed `plain.tex` and TFM roots into fresh native and pdfTeX
formats. It follows the reviewed `config-plain.lua` one-run pdfTeX log protocol:
nonstop interaction, ASCII translation, upstream line-width settings and the
pinned `l3build-check.lua` `rewrite_log` normalizer. Both complete normalized
transcripts must equal the original `.tlg`; a live oracle mismatch blocks a pass
even if native execution appears successful. Intentional `\show` diagnostics
must produce the expected nonzero status, while actual native errors,
incomplete/duplicate frames and unexecuted document tokens cannot pass.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream --filter upstream.l3build.plain-pdftex --strict --reference --reference-bin D:/texlive/2026/bin/windows --texmf-root D:/texlive/2026/texmf-dist --binary target/release/latech.exe
```

This is source execution and full upstream log compatibility. It does not
establish PDF/raster compatibility or implement arbitrary l3build configurations.
The adapter records the installed plain, hyphenation, docstrip and TFM hashes;
its upstream runtime and support hashes are pinned in the catalog. Without the
explicit reference/input options it reports `SKIP`, leaving offline smoke usable.
For these two verification fixtures only, Blood invokes installed `tex` to
unpack DocStrip inputs, `pdftex` for the live baseline and `texlua` to call
the upstream log normalizer. Both Lua modules have independent SHA-256 pins.
The adapter checks staged bytes before execution and bounds the subprocesses.
Missing tools produce `SKIP` and fail strict runs. Compiler and library calls
never invoke these external programs.

On Linux with the release CLI at `351150fe`, both `plain-pdftex.lvt`
and `m3plain002.lvt` passed the strict native and live reference checks.
Each native job shipped one semantic page with no residual tokens.
The raw events and normalized transcripts matched the passing `bd37fda4`
artifacts byte for byte. In `m3plain002.lvt` the native run emitted only
the expected loader error and reproduced all five restoration records
after `TIMO`.

These runs confirmed the fix for a regression seen at `963e797a` and
`7882b78f`. Both jobs reached `END-TEST-LOG` and then failed reading
`\insertpenalties` in the output routine at `plain.tex` line 1205.
The adapter checks the exit and diagnostics even after the log frame closes.

The LaTeX3 `m3plain002.lvt` contract uses the same opt-in plain format and
normalizer. It extracts `expl3-generic.tex` with the pinned LaTeX3 DocStrip
inputs and stages the unchanged regression support. Both engines must exit 1,
report exactly one expl3 group-loading error inside `OMIT` and `TIMO`, finish the
log frame, and match the original `.tlg`. The native run also checks that the
error came from the extracted loader and that no document tokens remain.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream --filter upstream.latex3.m3plain002 --strict --reference --reference-bin D:/texlive/2026/bin/windows --texmf-root D:/texlive/2026/texmf-dist --timeout 60 --binary target/release/latech.exe
```

The `l3build-latex3-format` adapter replays 169 reviewed macro tests once
each. It extracts expl3 with the pinned `l3.ins` and uses the LaTeX base,
Unicode data and regression support bundled in the same LaTeX3 revision.
Live pdfTeX loads the pinned `latex.ini` for DVI mode or `pdflatex.ini` for
PDF mode. Latech loads the same `latex.ltx` with classic byte input and reads
`pdftexconfig.tex` first in PDF mode. Each engine workspace
receives the reviewed l3kernel install-file copies, and native transcript
extraction preserves TeX input file markers as well as message, write,
diagnostic and recovered error events. Each engine must complete one log frame
and match the original pdfTeX `.tlg` through the pinned normalizer. Cases
reviewed as intentional diagnostics require nonzero exits from both engines and
run native replay with `--interaction=nonstopmode`; other cases require exit
zero. Native replay also checks for residual tokens and grants only the case's
own auxiliary file where needed. A separate historical stock `pdflatex.ini`
oracle run matched these baselines.

The Blood runner supplies `max_print_line=9999`, `error_line=79` and
`half_error_line=50` to both engines for format initialization, replay
and plain jobs. These are l3build settings. Standalone Latech commands
still honor the caller's `max_print_line`. When reproducing a saved-format
job outside the runner, set the same values before comparing transcripts.

With the `ea4d9b18` CLI and inherited widths of 67, 61 and 46, the
previous runner wrapped the closing brace of the `m3plain002` restoration
message onto its own line. Pinning the widths restored the 324-byte
transcript. Both plain cases and `m3skip003` matched their reference
transcripts. Format replay already used the pinned widths. The dimension
errors in `m3intarray001` and `m3skip005` persisted on that CLI revision.

The following Blood command selects three contracts for diagnostics, managed
output and string processing. It uses the pinned catalog and a prebuilt CLI.

```sh
blood run latech.scripts.conformance.main -- --suite upstream --strict \
  --case upstream.latex3.m3basics004.41a30727a25a \
  --case upstream.latex3.m3clist006.691279ca61b8 \
  --case upstream.latex3.m3str002.d02b701675e5 \
  --binary target/release/latech --timeout 150 --reference \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist
```

Only this opt-in verification path runs installed `pdftex -no-shell-escape`
for DocStrip extraction, reference initialization and reference tests. It
uses installed `texlua` with the two independently pinned l3build modules for
log normalization. Each invocation has a time and log size limit. The run's
`shared-runtime/latex3-format-1/setup.json` records tool versions and hashes,
staged inputs, installed font metrics and both format hashes on successful
setup. Cases share that setup within one run and have separate job directories.
Missing required programs or metric directories cause a strict run to fail
with explicit skips.

On Linux with the release CLI at `7882b78f`, the runner initialized one
shared format per engine and checked all 140 cases. All 140 live pdfTeX
1.40.28 reference transcripts matched the pinned files. Native replay
passed 125 cases, failed nine and reported six unsupported. All 113 cases
that passed at `963e797a` passed again. The twelve additional passes include
the three box diagnostics cases `m3box002` through `m3box004`. Two complete
transcripts differed. The `m3regex009` error context printed a single
parameter marker where the reference printed two. In `m3str002`,
`\tex_mdfivesum:D` remained unexpanded. Another 13 cases failed to complete
the expected frame and exit. The strict run exited 1.

The Linux release CLI at `606a1c1a` passed **131 of 140** on a fresh
run. All six previously unsupported cases passed, bringing the unsupported
count to zero. They were `m3keyval004`, `m3prop005` through `m3prop007`,
`m3tl-analysis002` and `m3tl009`. All 125 earlier passes held and all
140 live reference transcripts again matched their pins. The strict run
exited 1 for the same two transcript differences and seven incomplete jobs.

| Final native error in an incomplete job | Cases |
| --- | --- |
| Expected an internal number or dimension | `m3ior003`, `m3prg005`, `m3skip005` |
| Missing closing parenthesis in expression | `m3compare001`, `m3skip004` |
| Dimension too large | `m3intarray001` |
| Extra closing brace in macro argument | `m3token002` |

With the `78b7185c` release CLI and the `30995a9e` runner, **137 of 140**
cases passed. Numeric recovery resolved all six number, expression and
dimension failures above. All 131 previously passing native transcripts
and all 140 live reference transcripts remained byte-identical to the
`606a1c1a` run. The native format still used `--input-mode classic-bytes`.
The strict run exited 1 with three failures and no unsupported cases.

| Case | First remaining difference or terminal error |
| --- | --- |
| `m3regex009` | Normalized line 49 contained `#1` where the reference printed `##1`. |
| `m3str002` | Normalized line 35 contained an unexpanded `\tex_mdfivesum:D`. |
| `m3token002` | The native job stopped at line 188 with an extra closing brace in a macro argument. |

The Linux release CLI and runner at `c4629545` passed **all 140 reviewed
LaTeX3 format cases**. The strict run exited 0 with no skips or unsupported
cases. Both engines built fresh formats. Native capture retained
`--input-mode classic-bytes` and processed 465,775,292 initialization tokens
across 44 source snapshots.

All 280 native and live pdfTeX logs contained complete test frames. Each
engine returned 0 for 48 jobs and the expected diagnostic exit 1 for 92.
All 140 pairs of normalized transcripts matched byte for byte and agreed
with the original baselines after line-ending normalization. All 137
previously passing native transcripts remained unchanged. The final three
matches were `m3regex009` (21,802 bytes), `m3str002` (1,722 bytes) and
`m3token002` (10,132 bytes).

A fresh strict run at `4f0faa3f` again passed 140 of 140 with exit 0.
Each engine returned 48 normal and 92 expected diagnostic exits. The
940,908 bytes of normalized native transcripts matched live pdfTeX,
the pinned files after line-ending normalization and the `c4629545` run.
These cases check the complete log from DVI format replay. The
[document matrix](DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes)
checks PDF output separately. Its strict Linux replay at `bb2646ee`
passed all 135 valid cases and confirmed both expected rejections.
The three existing comparison exceptions still apply.

The original seven checks cover:

- `m3clist006` checks comma-list reversal, including empty and grouped items.
- `m3fp-logic003` checks the stopping conditions of floating-point loops.
- `m3keyval005` checks key-value callbacks and early termination.
- `m3regex013` checks a category-sensitive regular expression.
- `m3seq009` checks seeded sequence shuffling and local and global scoping.
- `m3str002` checks Unicode case folding and string category codes.
- `m3tl014` checks token-list ranges, including negative indices.

The 76 earlier additions cover further token-list, sequence, property-list,
key-value, expression, regular-expression, file, error-recovery and
regression-support behavior, including both successful and reviewed
diagnostic-exit transcripts. The newest 17 cover bitset, clist, file-input,
key, peek, property-list, regular-expression, skip, string, text, token-list
and token-list analysis behavior; 16 are reviewed diagnostic-exit transcripts
and one is a normal-exit replay. The newest five add the block, peek and
program-flow cases `m3basics001`, `m3box002`, `m3peek002`, `m3prg001` and
`m3prg005`; all five use evaluated native typesetting with reviewed
diagnostic exits. A further 32 reviewed cases add diagnostic-exit transcripts
across basics, category tables, comma lists, expansion, flags, floating point,
integer arrays, I/O, keys, messages, program flow, property lists, quark
tables, regular expressions, sequences, skips and string conversion. Thirty-one
run without evaluated typesetting; `m3skip005` uses evaluated native
typesetting, and all 32 require nonzero exits from both engines with no managed
outputs. The archived Rust runs matched the complete normalized `.tlg`
baselines under the reviewed `max_print_line=9999` transcript environment.
The catalog records each exact
reviewed path. The newest `m3keys008` and `m3show002` cases use one-pass DVI
source-format replay as non-typeset diagnostic-exit transcripts with no
managed outputs. The newest `m3compare001` case also uses one-pass DVI
source-format replay with a reviewed diagnostic exit and no managed output.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream `
  --case upstream.latex3.m3clist006.691279ca61b8 `
  --case upstream.latex3.m3fp-logic003.3b65a4923ae5 `
  --case upstream.latex3.m3keyval005.8bc2736076b6 `
  --case upstream.latex3.m3regex013.b992e86d0e7b `
  --case upstream.latex3.m3seq009.c4fca24a2407 `
  --case upstream.latex3.m3str002.d02b701675e5 `
  --case upstream.latex3.m3tl014.b514ec0123c1 `
  --strict --reference --reference-bin D:/texlive/2026/bin/windows `
  --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
```

The [native TeX Live 2026 capture](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
now reaches the stock `pdflatex.ini` dump with the installed PDF settings.
With `--pdftex-compat`, an unmodified article and a two-page German
document loading Babel, amsmath, and amssymb both select the pdfTeX driver.
The pinned native comparisons above use the DVI replay path.
`m3plain001` reached the expansion provenance limit while loading expl3 and
remains unadapted. The `m3file002` file-input case has a reviewed
diagnostic-exit adapter that requires the complete original `.tlg`.

### Running the format suites in Blood

The checked catalog contains 902 format cases. There are 293 one-pass,
508 two-pass, 92 three-pass and nine four-pass contracts. Of those, 173
select PDF output mode during format initialization. This includes 98
latex-lab cases, 66 other LaTeX2e cases and nine LaTeX3 cases. These log
comparisons do not measure PDF compatibility. The other two l3build
contracts use the separate plain adapter.

PDF-mode jobs use `--pdftex-compat` when capturing the native format.
This selects classic-byte input and exposes the pdfTeX backend. DVI-mode
jobs use classic-byte input for LaTeX3 and the native default for LaTeX2e.

```sh
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance.main -- --suite upstream --strict \
  --case upstream.latex2e.github-0022b.ae1c5d66a04c \
  --case upstream.latex2e.github-0043.1b845c5da24a \
  --binary target/release/latech --timeout 150 --reference \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist
```

Only the opt-in verifier uses an installed TeX distribution. It runs
`tex -no-shell-escape` to unpack the pinned LaTeX2e base and firstaid,
`pdftex -no-shell-escape` for DocStrip packages and live reference jobs,
and `texlua` with the two pinned l3build modules for normalization.
Every top-level extraction driver has a separate SHA-256 pin. Each process
has a time and log limit. The setup report records the selected tools,
versions and hashes, the staged runtime, driver and metric hashes, and the
generated package files. A suite can also pin individual installed package
files by path and SHA-256 under `--texmf-root`. Missing tools, metrics or
declared packages produce explicit skips that fail strict runs. Additional
include roots are refused.

Each engine gets a separate workspace. The runner keeps generated files
between passes, checks every exit and log frame, and records the hashes
of each declared native output. A reviewed `compare_final_pass` case can
have a different transcript during earlier passes. The final normalized
transcript must still match the whole upstream file.

On Linux at `7882b78f`, 12 of 17 selected LaTeX2e cases passed, up from
nine at `bd37fda4`. All 51 live reference passes met their requirements.
Every final reference transcript matched its pinned file.

| Suite | Native passes | Observations |
| --- | ---: | --- |
| Two-pass base | 4/5 | Both engines matched the final `github-0022b` transcript after a different first pass. The native `github-0049` job reached `\big(` on line 60 and stopped at unsupported box material. |
| Three-pass tools | 5/7 | `github-0822` now passed. The other two cases stopped at `\halign` in `array.sty` and `\pagegoal` in `multicol.sty`. |
| Four-pass LaTeX Lab, DVI | 3/3 | `gh-tagging998` and `tlb-context-002` joined `documentmetadata-support-002-language`. Both new passes previously stopped at `\over` in `amsmath`. |
| Four-pass LaTeX Lab, PDF | 0/2 | `bib-001` and `bib-003` passed color stack initialization, then stopped at `\tex_pdfobj:D` in the pdfTeX backend. |

A fresh run of the seven three-pass tools cases at `351150fe` passed six.
All 21 live reference transcripts matched. Native `github-0042` matched
on all three passes. The first native `github-0053` pass exited successfully
but shipped two pages instead of four. Its second page held the remaining
three columns and the text after `multicols*`. The complete transcript
differed starting on line 62, so the runner stopped before the second pass.

At `e6eb217b` the Linux release CLI passed all seven tools cases.
The `github-0053` job shipped four pages on each pass after the page-break
changes. All 21 native and 21 reference transcripts matched their pinned
baselines, including the first and intermediate passes.

With the release CLI at `709dba4f`, the two PDF bibliography cases advanced
past object reservation. Both stopped on the first native pass at
`\pdfmapfile{pdftex.map}` in `regression-test.tex` line 254. All eight live
reference passes met their requirements. Neither native job passed.

### Replay the 15 LaTeX3 kernel cases in batch 26

The strict Linux run passed all 15 cases from LaTeX3 revision
`519a404a45a9898ff9873959b517794794da5e91`. The release CLI at `5fded7d6`
and pdfTeX 1.40.28 from TeX Live 2025 each built a fresh format. Both
engines matched every complete normalized `.tlg` byte for byte. The 15
baselines contain 143 test blocks and 4,765 lines totaling 157,527 bytes
after line-ending normalization.

Both engines exited zero for `m3color007`, `m3fp-logic001` and
`m3str-format002`. Both exited 1 for the other 12 cases and completed
the log through `END-TEST-LOG` after the intentional diagnostics. Only
`m3show003` uses `--typeset` to evaluate boxes and coffins. No case grants
managed outputs. A separate byte comparison matched all 14 pairs of
generated `.aux` files. Neither engine emitted a DVI or PDF file.

After fetching the [pinned inputs](#fetch-the-upstream-corpus), run these
commands from the repository root.

```sh
blood build latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex3.m3color001.3c00e3329a8f \
  --case upstream.latex3.m3color007.f573ab2523e5 \
  --case upstream.latex3.m3fp-basics005.60e72e2a730a \
  --case upstream.latex3.m3fp-expo001.e9c3bf160b19 \
  --case upstream.latex3.m3fp-logic001.4408c278e87d \
  --case upstream.latex3.m3fp-logic002.076a44a8aa22 \
  --case upstream.latex3.m3fp-logic004.04b035ac4128 \
  --case upstream.latex3.m3fp-round002.e1b350bfb337 \
  --case upstream.latex3.m3fp-trig001.41cf87d60492 \
  --case upstream.latex3.m3keys002.9a6eae595f92 \
  --case upstream.latex3.m3msg004.8ae40b7d199b \
  --case upstream.latex3.m3rand001.6b53f8c63f9f \
  --case upstream.latex3.m3show001.9d8f08a07bc5 \
  --case upstream.latex3.m3show003.6c854c2bbd0a \
  --case upstream.latex3.m3str-format002.e3255045a0b7
```

### Replay the 19 cases in batch 27

All 19 cases passed on Linux with the release CLI at `b5770649` and pdfTeX
1.40.28 from TeX Live 2025. Both engines built fresh formats from the pinned
LaTeX2e (`04688cfa`) and LaTeX3 (`519a404a`) sources. The baselines contain
23 numbered test blocks and 16,136 lines totaling 955,358 bytes after
line-ending normalization.

- Eleven LaTeX2e release rollback cases cover June 2021 through June 2026.
  Each runs twice in PDF mode with the pinned `glyphtounicode.tex` in the
  job directory, as in the upstream build. The first pass creates the
  auxiliary file. The second must match the complete pinned log.
- The two DVI-mode base cases check loop counts (`tlb0642`) and font
  encodings (`tlb1042`). Both passes must match the pinned log. Only
  `tlb0642` uses native `--typeset`. Each rollback case and `tlb0642` may
  replace only its own `.aux` file.
- Three hook cases and three LaTeX3 regular expression cases run once.
  Both engines exited 1 after the expected diagnostics in `lthooks-errors`,
  `lthooks-errors-deprecated` and `m3regex002`. All other cases exited zero.

The format runner now keeps successive `\message` events on the same line
and preserves the space before an input file opens. All 32 pairs of
normalized transcripts matched byte for byte, including the first rollback
passes. Each engine produced 31,801 lines totaling 1,884,088 bytes. All
18 pairs of generated `.aux` files matched (144 bytes per engine).
`tlb1042` produced no auxiliary file. Neither engine wrote a DVI or PDF.

After [fetching the pinned inputs](#fetch-the-upstream-corpus), run from
the repository root on Linux.

```sh
set -e
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
run="batch27-$(date +%s)-$$"
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 --run-id "$run" \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex2e.tlb-latexrelease-rollback-2021-06-01.88646bc3ba00 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2021-11-15.bb363d25e62a \
  --case upstream.latex2e.tlb-latexrelease-rollback-2022-06-01.35350649d389 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2022-11-01.d2770fff7973 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2023-06-01.bd7f43f21d49 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2023-11-01.614d2c742189 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2024-06-01.bcf0264fdb7f \
  --case upstream.latex2e.tlb-latexrelease-rollback-2024-11-01.ee00364dd797 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2025-06-01.4836fc1fcd0f \
  --case upstream.latex2e.tlb-latexrelease-rollback-2025-11-01.3c79c632b2d4 \
  --case upstream.latex2e.tlb-latexrelease-rollback-2026-06-01.6efabdb78784 \
  --case upstream.latex2e.tlb0642.3e3c7c93044d \
  --case upstream.latex2e.tlb1042.ccd4c85a4b3f \
  --case upstream.latex2e.lthooks-012.14bc406058ac \
  --case upstream.latex2e.lthooks-errors-deprecated.748cab9c2f90 \
  --case upstream.latex2e.lthooks-errors.b50b32ace992 \
  --case upstream.latex3.m3regex002.b4672283283a \
  --case upstream.latex3.m3regex004.483979dcb1db \
  --case upstream.latex3.m3regex008.a733b5bd6a30
for job in "target/conformance/runs/$run"/upstream.*; do
  for log in "$job"/native-*.tlg; do
    cmp "$log" "$job/reference-${log##*/native-}"
  done
  if [ -f "$job"/native/*.aux ] || [ -f "$job"/reference/*.aux ]; then
    cmp "$job"/native/*.aux "$job"/reference/*.aux
  fi
done
```

### Replay the 20 footmisc cases in batch 28

All 20 cases passed on Linux with the release CLI built from `27dea1de`
and pdfTeX 1.40.28 from TeX Live 2025. The jobs use the pinned LaTeX2e
revision `04688cfa` and the two passes specified by
`required/latex-lab/config-footnote.lua`. Ten single-column and ten
two-column documents vary the order of bottom floats and footnotes,
the page break command and the vertical alignment of each page.

Both engines built fresh PDF-mode formats and exited zero on every pass.
The native jobs use `--typeset` and may replace only their own `.aux`.
Each of the 40 pairs of normalized logs matched the complete original
`.tlg` byte for byte, including the first pass. The 20 baselines contain
120 shipped boxes and no numbered test blocks. They total 27,610 lines
and 794,463 bytes after line-ending normalization. Across both passes
each engine produced 55,220 lines and 1,588,926 bytes. All 20 final
`.aux` pairs matched, totaling 13,196 bytes per engine. The comparison
covers the box traces and auxiliary files. It does not compare PDF bytes.

The upstream configuration enables package search. These jobs need only
one additional installed file, `tex/latex/footmisc/footmisc.sty` v7.0b
(2025-05-09). The [adapter plan](../scripts/upstream-plans.json) pins its
SHA-256 digest. The runner stages that file in both workspaces and keeps
these jobs separate from cases that use the latex-lab replacement.

Two other two-column cases remain unadapted. In
`footmisc-twocol-floats-bottom-abovefloats-flushbottom` and
`footmisc-twocol-floats-bottom-belowfloats-flushbottom`, the native box
trace omits three discretionary nodes in the section heading.

After [fetching the pinned inputs](#fetch-the-upstream-corpus), run from
the repository root on Linux.

```sh
set -e
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
run="batch28-$(date +%s)-$$"
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 --run-id "$run" \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex2e.footmisc-floats-belowfloats-flushbottom.bbebef058f5a \
  --case upstream.latex2e.footmisc-floats-belowfloats.d156434b3981 \
  --case upstream.latex2e.footmisc-floats-bottom-abovefloats-flushbottom.f38b258e3074 \
  --case upstream.latex2e.footmisc-floats-bottom-abovefloats.0de684a5f167 \
  --case upstream.latex2e.footmisc-floats-bottom-belowfloats-flushbottom.a47956b49c7a \
  --case upstream.latex2e.footmisc-floats-bottom-belowfloats.0a1bd1b587dd \
  --case upstream.latex2e.footmisc-floats-bottom-flushbottom.409fbbb05def \
  --case upstream.latex2e.footmisc-floats-bottom.632e41679b74 \
  --case upstream.latex2e.footmisc-floats-bottomfloats-flushbottom.21c5d0ad7d40 \
  --case upstream.latex2e.footmisc-floats-bottomfloats.473a3354cd00 \
  --case upstream.latex2e.footmisc-twocol-floats-abovefloats-flushbottom.ebc53e95b9ea \
  --case upstream.latex2e.footmisc-twocol-floats-abovefloats.2712abc47578 \
  --case upstream.latex2e.footmisc-twocol-floats-belowfloats-flushbottom.e0da56bed2b2 \
  --case upstream.latex2e.footmisc-twocol-floats-belowfloats.4ed5ad7614b0 \
  --case upstream.latex2e.footmisc-twocol-floats-bottom-abovefloats.04b39ce99c54 \
  --case upstream.latex2e.footmisc-twocol-floats-bottom-belowfloats.3f45524505e4 \
  --case upstream.latex2e.footmisc-twocol-floats-bottom-flushbottom.28d9db76fdcc \
  --case upstream.latex2e.footmisc-twocol-floats-bottom.af3b72fa428e \
  --case upstream.latex2e.footmisc-twocol-floats-bottomfloats-flushbottom.f2e0efc85d55 \
  --case upstream.latex2e.footmisc-twocol-floats-bottomfloats.131d59a497d8
for job in "target/conformance/runs/$run"/upstream.*; do
  for pass in 1 2; do
    cmp "$job/native-$pass.tlg" "$job/reference-$pass.tlg"
  done
  cmp "$job"/native/*.aux "$job"/reference/*.aux
done
```

### Replay the 25 cases in batch 29

All 25 cases passed with the Linux release CLI built from `23a9714c`
and live pdfTeX 1.40.28 from TeX Live 2025. The 17 LaTeX3 cases use
revision `519a404a` and run once. The eight LaTeX2e base cases use
revision `04688cfa` and run twice. All 33 pairs of normalized logs matched
their complete pinned `.tlg` byte for byte, including the first pass.

| Comparison | Bytes per engine | Lines | Numbered test blocks |
| --- | ---: | ---: | ---: |
| Five `m3fp` cases | 55,270 | 1,407 | 49 |
| All 25 cases, counted once | 111,625 | 3,344 | 129 |
| All 33 passes | 117,874 | 3,512 | 129 |

The 17 final `.aux` pairs matched byte for byte, totaling 136 bytes per
engine. The other eight cases generated no `.aux`. A separate replay of
the first LaTeX2e passes in clean directories also matched all seven
intermediate `.aux` pairs (56 bytes per engine). Both engines exited 1
on all 30 intentional diagnostic passes and 0 on the other three.
Native replay used `--typeset` for 14 cases and left no residual tokens.

- Eight LaTeX3 cases use DVI mode, including all five floating-point tests.
  `m3fp-parse002` needs typesetting for its alignment.
- Nine LaTeX3 cases use the pinned `pdflatex.ini` for PDF-mode kernel,
  backend and drawing tests. The runner extracts `l3draw.sty` from the
  pinned `l3draw.ins` and `.dtx` files. These checks cover source logs and
  auxiliary files. They do not compare rendered PDFs.
- Both engines run the eight LaTeX2e cases in DVI mode with the same
  `\tracingonline=1` driver. It loads the original `.lvt` under its own
  job name and sends box diagnostics to both the terminal and the log.
  This preserves the complete box listing and `! OK.` context without
  editing either transcript. Only seven jobs need permission to replace
  an existing `.aux`. The eighth, `tlb0884`, writes none.

At this revision the native box diagnostics printed `\pdfgraphics Ok(Save)`
where pdfTeX printed `\pdfsave`. [Batch 31](#replay-the-35-cases-in-batch-31)
revisits these cases after the trace fixes.

After [fetching the pinned inputs](#fetch-the-upstream-corpus), run from
the repository root on Linux.

```sh
set -e
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
run="batch29-$(date +%s)-$$"
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 --run-id "$run" \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex2e.github-0838.bc3444b877da \
  --case upstream.latex2e.github-1037.ceeef5bb2270 \
  --case upstream.latex2e.tlb-textcomposite-001-2016.578c7eb43cca \
  --case upstream.latex2e.tlb-textcomposite-001.c8183218d5d0 \
  --case upstream.latex2e.tlb0552.d5263013a3d9 \
  --case upstream.latex2e.tlb0884.a2d57f97d7d5 \
  --case upstream.latex2e.tlb2529.1fdee7517f06 \
  --case upstream.latex2e.tlb2608.1ffc9690f82f \
  --case upstream.latex3.m3box001.82496a73468a \
  --case upstream.latex3.m3color002.c33c0bfcc36e \
  --case upstream.latex3.m3color005.336d3d9cb1cb \
  --case upstream.latex3.m3draw000.270415e65ecf \
  --case upstream.latex3.m3draw001.468fc7c50f3c \
  --case upstream.latex3.m3draw002.721b57391e1d \
  --case upstream.latex3.m3fp-logic005.f13c2e739dfa \
  --case upstream.latex3.m3fp-parse001.acf0d5e1bb50 \
  --case upstream.latex3.m3fp-parse002.a43bd88d0b35 \
  --case upstream.latex3.m3fp-symbolic001.29e534f27d99 \
  --case upstream.latex3.m3fp-symbolic002.196a8265a06d \
  --case upstream.latex3.m3graphics002.457a01b70a55 \
  --case upstream.latex3.m3int003.8f2d14de2dad \
  --case upstream.latex3.m3opacity001.7b149a66fc11 \
  --case upstream.latex3.m3pdf001.44ca0d2b5bc7 \
  --case upstream.latex3.m3text003.c16505508891 \
  --case upstream.latex3.xfp001.288841cad087
for job in "target/conformance/runs/$run"/upstream.*; do
  for log in "$job"/native-*.tlg; do
    cmp "$log" "$job/reference-${log##*/native-}"
  done
  for file in "$job"/native/*.aux "$job"/reference/*.aux; do
    [ -f "$file" ] || continue
    cmp "$job/native/${file##*/}" "$job/reference/${file##*/}"
  done
done
```

### Replay the 23 cases in batch 30

The Linux release CLI built from `bbb00b73` and live pdfTeX 1.40.28
(TeX Live 2025) replayed 23 LaTeX2e cases from `04688cfa`. All 48 pairs
of normalized transcripts matched byte for byte. All 23 final transcripts
matched their complete pinned `.tlg` files after line-ending normalization.

| Comparison | Bytes per engine | Lines | Numbered test blocks |
| --- | ---: | ---: | ---: |
| All 23 final transcripts | 126,869 | 3,320 | 32 |
| All 48 passes | 227,747 | 6,045 | 32 |

`ltcmd004` runs once, the three tools cases run three times each, and
the other 19 cases run twice. Both engines exited 1 on the 35 intentional
diagnostic passes and 0 on the other 13. All cases use native `--typeset`.
Twelve use the same `\tracingonline=1` driver on both engines to capture
box diagnostics. Eighteen cases use PDF mode and five use DVI mode.
The checks cover transcripts and auxiliary files. They do not compare
rendered PDFs.

Nine cases need a second pass to match the pinned baseline because
the first creates an auxiliary file. They include `github-0081`,
`github-0081b`, both `tlb-nfss-alphabets` cases, `github-0360`, both
`firstaid-cleveref` cases, `footmisc-007-rollback` and `footmisc-github-015`.
Their first-pass logs matched between engines. The other 14 cases matched
their baselines on every pass.

The 21 final `.aux` pairs matched byte for byte (8,254 bytes per engine).
A separate replay in clean copies of the job directories checked the
22 intermediate pairs before subsequent passes could overwrite them
(8,262 bytes per engine). Only `tlb2105` and `tlb-bm-001` wrote no
`.aux` file.

The [installed package list](../conformance/UPSTREAMS.md#reviewed-adapters)
covers etoolbox, cleveref, footmisc, perpage and the footmisc rollback.
The footnote case `footmisc-005` uses perpage and has a different case ID
from the output-routine test of the same name. The nearby footnote tests
`footmisc-001` and `footmisc-002` remain unadapted. The native log inserts
a space between consecutive `<<latex-list-css.html>><<latex-align-css.html>>`
file markers.

After [fetching the pinned inputs](#fetch-the-upstream-corpus), run from
the repository root on Linux.

```sh
set -e
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
run="batch30-$(date +%s)-$$"
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 --run-id "$run" \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex2e.firstaid-cleveref-1393.e5462dd701bd \
  --case upstream.latex2e.firstaid-cleveref-2100.9036f2195c13 \
  --case upstream.latex2e.footmisc-005.45bb9dafc1a4 \
  --case upstream.latex2e.footmisc-007-rollback.d869e493c53d \
  --case upstream.latex2e.footmisc-github-015.49e08a82c84c \
  --case upstream.latex2e.github-0081.121efc143a82 \
  --case upstream.latex2e.github-0081b.0c6a89917956 \
  --case upstream.latex2e.github-0360.1fcae4ade7e7 \
  --case upstream.latex2e.github-0554.eb7168a10570 \
  --case upstream.latex2e.github-0730.fbe98be3c01e \
  --case upstream.latex2e.github-0881c.b23e4ecab413 \
  --case upstream.latex2e.github-1682.696f546b581a \
  --case upstream.latex2e.ltcmd004.9cfb4d267189 \
  --case upstream.latex2e.ltpara-002.05555f1df340 \
  --case upstream.latex2e.ltpara-007.add1fa1a57cb \
  --case upstream.latex2e.ltpara-008.4f1582119afa \
  --case upstream.latex2e.tlb-bm-001.a3e5471742c3 \
  --case upstream.latex2e.tlb-mathstrut-01.5bce36f9a052 \
  --case upstream.latex2e.tlb-nfss-alphabets-01.a88f607c3f0b \
  --case upstream.latex2e.tlb-nfss-alphabets-02.16053d419d5c \
  --case upstream.latex2e.tlb2105.dbccd9778c38 \
  --case upstream.latex2e.tlb4024.9355bc5b13c2 \
  --case upstream.latex2e.tlb4500.b915f4748dea
for job in "target/conformance/runs/$run"/upstream.*; do
  for log in "$job"/native-*.tlg; do
    cmp "$log" "$job/reference-${log##*/native-}"
  done
  for file in "$job"/native/*.aux "$job"/reference/*.aux; do
    [ -f "$file" ] || continue
    cmp "$job/native/${file##*/}" "$job/reference/${file##*/}"
  done
done
```

### Replay the 35 cases in batch 31

The Linux release CLI built from `7a9a31fa` and live pdfTeX 1.40.28
(TeX Live 2025) ran 32 LaTeX2e cases from `04688cfa` and three LaTeX3
cases from `519a404a`. All 46 normalized log pairs matched byte for byte.
All 35 final logs matched their complete pinned `.tlg` files after
line-ending normalization.

| Comparison | Bytes per engine | Lines | Numbered test blocks |
| --- | ---: | ---: | ---: |
| All 35 final transcripts | 193,691 | 5,415 | 41 |
| All 46 passes | 203,587 | 5,651 | 41 |

- The 22 one-pass hook cases cover command hooks, hook labels, ordering,
  deprecation and shipout. They include `github-0565` and five
  `lthooks-029` variants. The three one-pass `l3draw` cases check PDF
  save and restore nodes in path, stroke and fill diagnostics.
- The six `tlcs` and `tlxs` cases run twice and check page progress for
  bibliographies, citations and section headings. The three two-pass
  AMSMath cases check spacing in `aligned` and `gathered`.
- The three-pass `github-0106` case reads labels through two external
  auxiliary files. Both engines wrote the same `2016/05/20` headers
  with `SOURCE_DATE_EPOCH=1463734800` and `FORCE_SOURCE_DATE=1`.

Only `github-0106`, `tlcs06a` and `tlxs06a` needed a second pass to
match the pinned baseline. Both engines agreed on their first passes.
The 23 final `.aux` pairs matched byte for byte (4,348 bytes per engine).
Replaying the earlier passes in clean copies of the job directories also
matched all 15 intermediate pairs (4,462 bytes per engine).

All 35 cases use native `--typeset`. Seventeen use PDF mode and 18 use
DVI mode. Both engines exited 1 on 23 intentional diagnostic passes and
0 on the other 23. These checks cover source logs and auxiliary files.
They do not compare rendered pages.

The backend cases `d3pdfmode` and `m3box004`, plus `m3draw005` and
`m3draw006`, remain unadapted. In a box containing
`\pdfsave\pdfsetmatrix{1 0 0 1}\pdfrestore`, both engines print the
save and restore nodes. Latech prints only `\pdfsetmatrix` where pdfTeX
includes the matrix values.

After [fetching the pinned inputs](#fetch-the-upstream-corpus), run from
the repository root on Linux.

```sh
set -e
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog --output target/rebuilt-upstream.json
cmp conformance/upstream.json target/rebuilt-upstream.json
run="batch31-$(date +%s)-$$"
blood run latech.scripts.conformance.main -- --suite upstream --reference --strict \
  --binary target/release/latech --timeout 150 --run-id "$run" \
  --reference-bin /usr/bin --texmf-root /usr/share/texlive/texmf-dist \
  --case upstream.latex2e.github-0106.2cc8fdddf9c3 \
  --case upstream.latex2e.github-0565.d8d943cf9952 \
  --case upstream.latex2e.github-0606.7f050e2ce113 \
  --case upstream.latex2e.github-1052.d9d971a1ea8a \
  --case upstream.latex2e.github-1513.d7764364eeb5 \
  --case upstream.latex2e.ltcmdhooks-008.1ea10c095ef1 \
  --case upstream.latex2e.ltcmdhooks-013.fd1c024ae4d4 \
  --case upstream.latex2e.ltcmdhooks-014.17c04b7a53ce \
  --case upstream.latex2e.ltcmdhooks-015.7651a8fd190c \
  --case upstream.latex2e.lthooks-000.65de72f4e1e8 \
  --case upstream.latex2e.lthooks-009.483ca73d0ea7 \
  --case upstream.latex2e.lthooks-026.227145237d42 \
  --case upstream.latex2e.lthooks-028.54c35f2a936d \
  --case upstream.latex2e.lthooks-029-deprecated-after.bb990ecd080b \
  --case upstream.latex2e.lthooks-029-deprecated-before.bb65565732aa \
  --case upstream.latex2e.lthooks-029-deprecated.e8aca95b6cbe \
  --case upstream.latex2e.lthooks-029.73d8d55c559f \
  --case upstream.latex2e.lthooks-029b.5a8128d3d5c2 \
  --case upstream.latex2e.lthooks-030.105723f7e8e5 \
  --case upstream.latex2e.lthooks-033.577971593174 \
  --case upstream.latex2e.lthooks-034.68a40e398085 \
  --case upstream.latex2e.lthooks-legacy.d0486a562fe3 \
  --case upstream.latex2e.shipout-004.f0874464ba09 \
  --case upstream.latex2e.tlb-alignedspace-01.17f689d4db38 \
  --case upstream.latex2e.tlb-alignedspace-02.0dbf73612379 \
  --case upstream.latex2e.tlb-alignedspace-03.da2971101ac5 \
  --case upstream.latex2e.tlcs03a.961c3043c663 \
  --case upstream.latex2e.tlcs06a.5f392cac56e7 \
  --case upstream.latex2e.tlcs07a0.d7b04293d984 \
  --case upstream.latex2e.tlxs03a.3fb1ed6e0376 \
  --case upstream.latex2e.tlxs06a.5b449cbdd6cb \
  --case upstream.latex2e.tlxs07a0.dfcdb5325b49 \
  --case upstream.latex3.m3draw003.624e80a9be4d \
  --case upstream.latex3.m3draw004.31f23cd05415 \
  --case upstream.latex3.m3draw007.e219d56fa366
for job in "target/conformance/runs/$run"/upstream.*; do
  for log in "$job"/native-*.tlg; do
    cmp "$log" "$job/reference-${log##*/native-}"
  done
  for file in "$job"/native/*.aux "$job"/reference/*.aux; do
    [ -f "$file" ] || continue
    cmp "$job/native/${file##*/}" "$job/reference/${file##*/}"
  done
done
```

### Historical baseline and reviewed cases

The compatibility results in the following catalog history refer to the
archived Rust engine. They describe the original review criteria. Use the
Blood run's own report for current results.

The LaTeX2e base contracts are also explicitly opt-in. The adapter
unpacks the pinned base and firstaid sources, uses that repository's pinned expl3,
Unicode data and unchanged `test2e` support, and builds the real source format.
It stages the reviewed l3build `checkinit` install-file set from the unpacked
runtime and the pinned check-support files into each engine workspace without
overwriting job-support files or the case input. The check-support set matches
the base `checksuppfiles` list and omits `regression-test.cfg`, so cases using
`regression-test.tex` retain the upstream header. The supplied TeX installation
provides the base, AMSFonts `cmextra`, `dummy` and `euler`, and
`jknappen/ec` metrics; the setup record lists their hashes. Native transcript
extraction for these reviewed one- and two-pass l3build suites preserves TeX
input file markers as well as message, write, diagnostic and recovered error
events, so complete `.tlg` frames compare through the pinned upstream
normalizer. It
executes the actual two-pass protocol, comparing both native and live pdfTeX
passes with the entire original `.tlg`. Each pass must complete its exact frame
and normalized transcript; cases reviewed as intentional diagnostics require
nonzero exits from both engines, run native replay with
`--interaction=nonstopmode`, and retain recovered diagnostic envelopes. Other
cases require exit zero. Native passes also require no residual document tokens.
`tlb1498` checks a paragraph token in an option definition. `github-0795` checks
command after-hooks when the original command closes a conditional.
`tlb-ifundefined` checks the kernel's undefined-meaning test.
`tlb-newinsert-001` checks insertion register allocation. The base suite
also checks the following original logs.

- `github-0335` checks paragraph tokens and unexpanded content in log messages.
- `github-1222+1262` and `github-1733` check file, class, and package queries.
- `github-0186` and `github-1015` check date queries after asking
  `latexrelease` to emulate the 2018-12-01 release.
- `tlb2048` checks repeated index and glossary setup. `tlb4393` checks
  cascading counter resets. `tlb-ealloc-003` checks box allocation after a
  group ends.
- `github-0481` checks filename expansion. `github-0756` checks active
  characters in comparisons. `github-0872` checks `doc` package options.
  The native passes for these three cases can replace only their own
  `<case>.aux` file.
- `github-0247` checks paragraph line counts, `github-0967` checks paragraph
  hooks, and `tlb4065` checks club penalties after headings and lists. These
  cases run with `run-format --typeset` and have the same case-local auxiliary
  grant. The contract still compares their log output.

The historical base suite recorded 338 cases. The 43 earlier additions
covered diagnostic recovery, class and package loading, rollback, option
handling, counters, callbacks and two typeset log replays. The next 115
cover further typeset paragraph, box and shipout logs through
`run-format --typeset`: 74 normal-exit and 27 diagnostic-exit typeset replays
with their own `.aux` grant, plus 14 non-typeset logs (13 diagnostic-recovery
cases and `tlb2004`, which now replays its normal no-error exit with the
supplied EC metrics). The next 44 add 16 `filecontents` package, class and
input generation cases (three diagnostic-exit; two also grant `.aux`), 24
`--typeset` replays (18 normal-exit and six diagnostic-exit), two further
diagnostic-recovery logs (`github-0735`, `sockets-000`), one managed-`.aux`
label log (`tlb-label-001`), and one ordinary log (`sx237381`). Forty-two grant
only case-local managed outputs; `github-0735`, `sockets-000`, and
`tlb-label-001` use `regression-test.tex` without `regression-test.cfg`.
The newest 38 declare `compare_final_pass` and grant only case-local managed
outputs. Twenty-two use evaluated typesetting, 13 recover intentional
diagnostics, and nine are ordinary non-typeset logs. Six combine typesetting
and diagnostics. Eight also generate package, class, style or input files
(`github-0198`, `github-0504`, `github-0938`, `tlb-filename-01`, `tlb2153`,
`tlb2153a`, `tlb2153b`, `tlb2153c`), including a filename containing a space.
Their first passes create auxiliary or generated files and differ from the
pinned baseline; every final normalized pdfTeX and native transcript matches
the complete original `.tlg`. The catalog records each exact reviewed path
and hash. The newest `tlb-rollback-005` case uses evaluated typesetting with a
reviewed diagnostic exit and grants only its own `.aux` file, matching both
passes of the complete normalized baseline. The newest 17 base cases cover
UTF-8 `inputenc` decoding and undecoded byte logs, both for the current kernel
and the 2016-12-31 `latexrelease` rollback, plus `\DeclareUppercaseMapping`,
`\listfiles`, `\nofiles` with `book`, and a Unicode `föö.tex` `filecontents`
input. Thirteen use evaluated typesetting, four review intentional diagnostic
exits, 14 initialize both formats in PDF output mode, and 15 grant case-local
managed outputs; `github-0415` reviews final-pass comparison after creating
its generated input, while `tlb-rollback-004-often` and `tlb1135` grant no
managed output. A further 17 base cases add `github-0049`, `github-0049b`,
`github-0060`, `github-0593`, `github-0687`, `github-0710`, `github-1028`,
`github-1756`, `sockets-001`, `sockets-002`, `tlb-rollback-003`, `tlb0150`,
`tlb0320`, `tlb1519`, `tlb1647`, `tlb4023`, and `tnfss7`. Thirteen use
evaluated typesetting, seven recover intentional diagnostic exits, two
initialize both formats in PDF output mode, and 15 grant case-local managed
outputs. The two sockets cases grant no managed output; `github-0710`,
`github-1756`, and `tlb-rollback-003` also produce generated package or input
files (`mypkg.sty`, `testpackage.sty`, and five `testpkg-rb003` styles).
The newest 26 base cases add 17 DVI-mode cases (`tlb-latexrelease-rollback-003-often`,
`tlb0027a`, `tlb0027b`, `tlb0057`, `tlb0057-2015`, `tlb0152`, `tlb0427`,
`tlb0574`, `tlb1352`, `tlb1503`, `tlb1903`, `vlatex02`, `vlatex03-2015`,
`vlatex06-2015`, `vtl2e02`, `vtl2e03-2015`, `vtl2e06`) and nine PDF-mode
cases (`aliasctr-test-base`, `aliasctr-test-resets`, `github-0408`,
`github-0825`, `github-1638`, `properties-001`, `properties-002-multiply`,
`sx172785`, `tlb1378`). Twenty-four use evaluated typesetting, eight review
intentional diagnostic exits, 23 use `compare_final_pass`, and all 26 grant
case-local managed outputs, including the five `package-test*.sty` files from
`github-0408`. The newest 10 base cases add generated-file and include
fixtures: `github-0022` and `github-0022b` load generated packages via
`filecontents`, `github-0052` replays a generated package in PDF mode,
`github-0238` and `github-0256` exercise write-channel and `.vrb`/`.xxx`
outputs, `github-0864` and `github-0864a` generate and load package-option
styles, `tlb2140` includes generated chapter files, and `vlatex05` and
`vtl2e05` generate contents and list files. Five use evaluated typesetting,
three recover intentional diagnostic exits, one initializes in PDF output
mode, nine use `compare_final_pass`, and all ten grant case-local managed
outputs, including generated `.sty`, `.tex`, `.vrb`, `.xxx`, `.toc`, `.lof`,
and `.aux` files. The newest base case `github-0528` generates and inputs a
file containing braces, dollar, tilde, ampersand and hash characters, uses
evaluated typesetting, and grants only its generated input and `.aux` file
while both passes match the original `.tlg`. Eight further base cases add
`github-0577` (generated package with a release-date option, diagnostic
exit and `.sty` grant), `tlb0084` (final-pass typeset), `tl2e2` and `tnfss2`
(typeset diagnostic exits using the supplied AMSFonts `euler` metrics),
`tlb-syntonly-001` (typeset using the supplied AMSFonts `dummy` metric),
`vlatex03` and `vtl2e03` (typeset final-pass logs with `.idx` grants), and
`vlatex06` (typeset diagnostic-exit final-pass log with a `.toc` grant).
Seven use evaluated typesetting, four review intentional diagnostic exits,
six use `compare_final_pass`, and all eight grant only case-local managed
outputs.

The historical review covered 115 cases across eleven additional LaTeX2e
base profiles, including 82 one-pass cases in four configurations, nine
two-pass cases in `l3build-latex2e-lthooks2`, 20 two-pass cases in the doc, legacy, and
search configurations, one two-pass case in the reviewed TU configuration,
one two-pass xparse-configured base case, and two one-pass xparse-configured
ltcmd cases. Each profile names and stages its pinned configuration
file, `testsuppdir` support set, and declared `checksuppfiles` support. The
base, lthooks, and lthooks2 profiles stage `test2e.tex` and
`regression-test.tex` without `regression-test.cfg`, so cases that start with
`regression-test.tex` retain the upstream l3build header. Both native and live
pdfTeX must complete every declared pass with the complete original normalized
`.tlg`.

- `l3build-latex2e-1run` uses `base/config-1run.lua`, `base/testfiles-1run`,
  and one run with the base helpers for `github-1238` and `github-1238b`.
- `l3build-latex2e-lthooks` uses `base/config-lthooks.lua`,
  `base/testfiles-lthooks`, one run, and that directory's nested helpers for
  58 reviewed cases. They cover file hooks, command and environment hooks,
  hook rules, ordering, labels, one-shot code, and nested hook debugging. The
  newest 13 add `filehook-002`, `filehook-007`, `filehook-009`, `filehook-011`,
  and `filehook-012`, command-hook loading-order cases `ltcmdhooks-006` and
  `ltcmdhooks-007`, `github-0888`, `github-1591`, `lthooks-018`, and
  `shipout-000`; `github-0818`, `lthooks-005`, `lthooks-019`, `lthooks-024`,
  `filehook-012`, `github-1591`, `ltcmdhooks-006`, and `ltcmdhooks-007`
  recover intentional diagnostics. `shipout-006` and `github-1459` use
  evaluated native typesetting and match complete normal-exit logs. The newest
  six add `github-0674`, `github-1162`, `ltcmdhooks-003`, `ltcmdhooks-009`,
  `ltcmdhooks-011`, and `lthooks-023`; all six use evaluated native
  typesetting with reviewed diagnostic exits, matching complete recovered-error
  baselines, with `.aux` grants only for `github-0674`, `github-1162`, and
  `ltcmdhooks-009`. Eleven further PDF-mode cases add `filehook-003`,
  `github-0387`, `ltcmdhooks-005`, `ltcmdhooks-005a`, `lthooks-008`,
  `lthooks-010`, `lthooks-013`, `lthooks-020`, `lthooks-021`, `shipout-002`,
  and `shipout-005`: five use evaluated typesetting, `ltcmdhooks-005`,
  `ltcmdhooks-005a`, and `lthooks-010` recover intentional diagnostics, and
  each grants only its own `.aux` file.
- `l3build-latex2e-lthooks2` uses `base/config-lthooks2.lua`,
  `base/testfiles-lthooks2`, two runs, search-enabled configuration, and that
  directory's helpers for nine reviewed cases: `lthooks2-004`, `lthooks2-005`,
  `lthooks2-006`, `ltpara-004`, `ltpara-003`, `shipout2-006`, `shipout2-010`,
  `shipout2-014`, and `shipout2-016`. The first three exit zero and check
  undeclared-hook state, initialization, and ordered hook updates; `ltpara-004`
  recovers intentional diagnostics and may replace its own `ltpara-004.aux`.
  The newest five use PDF output mode and evaluated typesetting with
  case-local `.aux` grants; `shipout2-016` recovers an intentional diagnostic
  exit, and `shipout2-006`, `shipout2-010`, and `shipout2-014` compare the
  final pass after creating their auxiliary files.
- `l3build-latex2e-ltcmd` uses `base/config-ltcmd.lua`,
  `base/testfiles-ltcmd`, one run, and the repository `support` directory for
  `github-0569`, `github-0639`, `github-0876`, `github-1009`, `ltcmd002`, and
  `ltcmd010`. Four recover intentional diagnostics; `ltcmd002` also uses
  `run-format --typeset`. Seven further cases (`github-1204`, `github-2139`,
  `ltcmd001`, `ltcmd003`, `ltcmd005`, `ltcmd008`, `ltcmd009`) use evaluated
  native typesetting and recover intentional diagnostics; all seven grant only
  their own `.aux` files except `github-2139` and `ltcmd008`, which grant no
  managed output.
- `l3build-latex2e-lttemplates` uses `base/config-lttemplates.lua`,
  `base/testfiles-lttemplates`, one run, and the repository `support`
  directory for `lttemplates005`, `lttemplates006`, and `lttemplates009`. All
  three recover intentional diagnostics; `lttemplates005` also uses
  `run-format --typeset`. Six further cases (`lttemplates001`,
  `lttemplates002`, `lttemplates003`, `lttemplates004`, `lttemplates007`,
  `lttemplates008`) use evaluated native typesetting, recover intentional
  diagnostics, and grant their own `.aux` files.
- `l3build-latex2e-doc` uses `base/config-doc.lua`, `base/testfiles-doc`, two
  runs, the base helpers, and the pinned tools DocStrip package for
  `github-0750`, `github-0205`, `github-0023`, and `github-0075`.
  `github-0750` and `github-0205` recover intentional diagnostics with nonzero
  exits; the latter and `github-0023`/`github-0075` use evaluated native
  typesetting with case-local `.aux` grants.
- `l3build-latex2e-legacy` uses `base/config-legacy.lua`,
  `base/testfiles-legacy`, two runs, the base helpers, and the pinned cyrillic
  DocStrip package for 13 reviewed cases: `github-1333-rollback`, `github-0069`,
  `tlb-textcomp-005`, `github-0663`, `github-0255`, `github-0255-2019`,
  `github-0484`, `github-0723`, `github-0762`, `tl2e7`, `tlb-textcomp-001`,
  `tlb-textcomp-002`, and `utf8-test-002`. Ten use evaluated typesetting, two
  recover intentional diagnostic exits, four initialize in PDF output mode,
  and 11 grant only their own `.aux` files; `github-1333-rollback` and
  `utf8-test-002` grant no managed output.
- `l3build-latex2e-search` uses `base/config-search.lua`,
  `base/testfiles-search`, two runs, and the base `checksuppfiles` support set
  for `tlb-nfssaxes-003`, `github-0277b`, and `github-0621`. The declared
  `testsuppdir` path is absent in the pinned tree, so no testsuppdir files are
  staged. `github-0277b` uses evaluated typesetting; `github-0621` declares
  `compare_final_pass` and its first pass creates its auxiliary file before
  the final normalized transcript matches. All three grant only their own
  `.aux` file.
- `l3build-latex2e-base-TU` uses `base/config-TU.lua`, `base/testfiles-TU`,
  two runs, and the base helpers for `tu-texligs01`. The test uses evaluated
  typesetting, grants its own `.aux` file, and matches the complete original
  `.tlg` under live pdfTeX and native replay. This reviews the
  pdfTeX-compatible subset; engine-specific TU cases remain inventory-only.
- `l3build-latex2e-base-xparse` stages the pinned `l3packages/xparse` and
  `graphics-def` support trees with the base helpers for `github-1022`. The
  case uses evaluated typesetting, recovers an intentional diagnostic exit,
  grants only its own `.aux` file, and compares the final pass after its
  first pass creates that file.
- `l3build-latex2e-ltcmd-xparse` adds the pinned `l3packages/xparse` support
  tree to `base/config-ltcmd.lua` and `base/testfiles-ltcmd` for `ltcmd006`
  and `ltcmd007`. Both are non-typeset diagnostic-exit replays with no
  managed outputs and match their complete normalized baselines.

The `l3build-latex2e-firstaid` adapter replays `firstaid-000` from
`required/firstaid/testfiles` in two passes under the default pdfTeX
configuration. It stages the declared amsmath and tools dependency DocStrip
packages with the base checksuppfiles set and verifies the normal-exit
complete normalized `.tlg`.

The `l3build-latex2e-cyrillic` adapter replays `tlb2888` from
`required/cyrillic/testfiles` in two passes under the pinned cyrillic
configuration. It stages the generated `cyrlatex.ins` definition and support
files with the base checksuppfiles set, requires the reviewed nonzero
diagnostic exit, and compares the complete original `.tlg`.

These reviewed protocols do not cover other configurations or the remaining
cases in those directories.

Twelve `l3build-latex2e-latex-lab` configurations replay the default
`required/latex-lab/build.lua` configuration and the declared
`config-footnote.lua`, `config-math.lua`, `config-block.lua`,
`config-sec.lua`, `config-table-pdftex.lua`, `config-float.lua`,
`config-bib.lua`, `config-minipage.lua`, `config-toc.lua`,
`config-OR.lua`, and `config-firstaid.lua` configurations across fourteen
reviewed profiles. They extract the
pinned latex-lab, amsmath, tools, and graphics DocStrip packages, stage the
base `checksuppfiles` set with `supp-pdf.mkii` and the pinned tagpdf,
pdfmanagement, and mwe trees, and add the declared math, bib, and toc test
support directories. Eighty-five reviewed cases compare complete normalized
`.tlg` transcripts across these fourteen profiles. The two xparse-configured
profiles `l3build-latex2e-latex-lab-float-xparse` and
`l3build-latex2e-latex-lab-footnote-xparse` add the pinned xparse and
graphics-def support trees for `float-005-double` and `footmisc-012-side`;
both use evaluated typesetting, PDF output mode, `compare_final_pass`, and
their own `.aux` grants. The original fifteen cases are
`documentmetadata-support-002-language` (four passes, no managed output);
`gh-tagging998`, `tlb-context-002`, and `gh-tagging994` (four passes,
case-local `.aux` grants, `compare_final_pass` after the first pass creates
the file; `gh-tagging994` also uses evaluated typesetting);
`check-declarations` (two passes, evaluated typesetting, own `.aux`);
`mathcapture-003`, `mathcapture-015`, and `mathcapture-016` (two passes,
evaluated typesetting, own `.aux`, with `mathcapture-016` using
`compare_final_pass`); and `blocks-gh2015` plus `blocks-quote-03`,
`blocks-verse-01`, `tagging-0996`, `tagging-1276`, `tagging-1279`, and
`tagging-1328` (three passes, evaluated typesetting, own `.aux`, with the six
`tagging-*`/`blocks-*` PDF-mode cases using `compare_final_pass`). The 38
additional reviewed cases are `tagging-gh34` in the default profile;
`footnote-float-above` in footnote; `mtag-005-intertext` in math;
`blocks-alltt`, `blocks-item-02`, `blocks-item-03`, `blocks-verbatim-02`,
`problem-blocks-tabbing`, and `tagging-0730` in block; `tagging-1521`,
`test-gh725-opt-arg`, `test-gh830-comma`, `test-prefix`,
`test-report-gh1984`, `test-runin`, `test-sec-running`, and
`test-startsection-def` in sec; `table-001` through `table-009`,
`table-012-caption`, `table-016-math`, and `table-026-multirow` in
table-pdftex; `float-001`, `float-002`, `float-003`, and `float-007-gh55` in
float; `bib-001` and `bib-003` in bib; `minipage-005-footnote` in minipage;
and `toc-math-leaders` in toc. All 38 use evaluated typesetting,
`compare_final_pass`, PDF output mode, and case-local managed outputs (their
own `.aux`, plus `.lof` for `float-007-gh55` and `.toc` for
`toc-math-leaders`); `blocks-item-02`, `blocks-item-03`, `tagging-1521`, and
`test-prefix` also review nonzero diagnostic exits. The newest seven PDF-mode
cases use evaluated typesetting: `new-or-001` in the default profile records a
reviewed diagnostic exit with no managed output; `footmisc-twocol-floats-000`
grants its own `.aux` and matches every pass; `footnote-patches-failed`
recovers a diagnostic exit and compares the final pass; `tagging-762` and
`tagging-809` compare the final pass after matching an `.aux`;
`blocks-key-handling` records a diagnostic exit with its `.aux`; and
`blocks-verbatim-03` compares the final pass after the first pass creates its
`.aux`. The newest 19 PDF-mode cases add 18 footnote transcripts and one
minipage transcript. The footnote cases cover `footmisc` substitution and
symbols, multiple and paragraph footnotes, float-page placement combinations,
two-column output and tagging with footnotes; `footmisc-symbols-001` and
`footmisc-symbols-002` review intentional diagnostic exits, and 12 cases use
`compare_final_pass` after their first pass creates an `.aux` file. All 19 use
evaluated typesetting; 18 grant only their own `.aux` file and `footmisc-000`
grants no managed output. The newest four PDF-mode cases add three
output-routine profile transcripts (`footmisc-005-tagging-off`, `footmisc-005`,
and `tagging-001`) and one firstaid profile transcript (`test-amsthm-835`).
All four use evaluated typesetting, compare the final pass after their first
pass creates an auxiliary file, initialize both formats in PDF output mode,
and grant only their own `.aux` file. Across all 85 reviewed cases, 82 use
evaluated typesetting, 82 grant case-local outputs, 70 use
`compare_final_pass` after the first pass creates those outputs, 78 initialize
both formats in PDF output mode, and nine review intentional diagnostic exits.
The three non-typeset cases are `documentmetadata-support-002-language`,
`gh-tagging998`, and `tlb-context-002`; the only reviewed cases without a
managed output are `documentmetadata-support-002-language`, `new-or-001`, and
`footmisc-000`. Both engines execute under the reviewed `max_print_line=9999`
transcript environment.

Seventy-eight latex-lab cases set `pdf_output` in the catalog and initialize both
formats in pdfTeX PDF mode. The runner stages the pinned
`tex-ini-files/pdftexconfig.tex`, includes the supplied `public/pdftex` metric
directory, builds the reference format from `\input pdftexconfig.tex` and
`\input latex.ltx`, and builds the native format from the same wrapper with
`--pdftex-compat`. Seven original latex-lab cases and the earlier LaTeX2e
profiles retain DVI-mode initialization, while 53 non-latex-lab cases across
the base, AMSMath, lthooks, lthooks2, legacy, tools, and tools-search profiles
also use the reviewed PDF output mode; a previous batch adds 31 of them.
Replaying the selected cases also exercises `\pdfmapfile`,
`\pdftrailerid`, and
`\pdfsuppressptexinfo` through the pinned latex-lab backend configuration, and
the reviewed transcript checks include PDF file-embedding markers
(`\pdfobj file`) and page progress lines.

The `l3build-latex2e-tools` adapter replays 52 reviewed cases from
`required/tools/testfiles` in the default pdfTeX configuration with three
passes per case. It extracts the pinned `tools.ins` drivers and installs the
declared generated package and support files into each job workspace, and
stages the repository support set plus `required/tools/testfiles/support`.
The `l3build-latex2e-graphics` adapter replays 19 reviewed cases from
`required/graphics/testfiles` with two passes per case, extracting both
`graphics.ins` and `graphics-drivers.ins`, including `mathcolor.ltx` and the
driver definition files, and staging `required/graphics/testfiles/support`.
Both suites use the base `checksuppfiles` set and the same supplied metrics as
the base suite. Every pass compares the complete normalized `.tlg` transcript;
reviewed diagnostic cases require nonzero exits and native `--interaction=nonstopmode`,
typeset cases use native `run-format --typeset`, and documented `.aux` outputs
receive only case-local managed-output grants. The newest four tools cases
(`github-0766`, `sx197130`, `tlb-trace-001`, `tlb3572`) and two graphics cases
(`github-0516`, `tlb-clubpenalty-001`) match their complete normalized
baselines; three tools cases and one graphics case use evaluated typesetting,
`tlb3572` is a non-typeset diagnostic-exit log, and `github-0516` grants only
its generated `graph-test.1` file. Four further tools cases
(`tlb-multicol-002`, `tlb-multicol-004`, `tlb2131`, `tlb4173`) use evaluated
typesetting, declare `compare_final_pass` and grant only their own `.aux`
files. Their first passes differ from the pinned baselines. `tlb-multicol-004`
also has a transient second-pass page-target value, and all four final passes
match the complete original `.tlg`. The newest `tlb3476` tools case uses
evaluated native typesetting, recovers intentional diagnostics, and grants
only its own `.aux` file. Four further tools cases add `github-0131` and
`tlb-multicol-eisuke` with evaluated typesetting and their own `.aux` grants,
`github-2112` with an intentional diagnostic exit and its `.aux` grant, and
`tlb-multicol-006` with an intentional diagnostic exit and no managed output.
The newest graphics `github-0178` case uses
evaluated typesetting, recovers an intentional diagnostic exit, and grants
its own `.aux` file. The newest three tools cases add `github-1128` and
`github-1245` with evaluated typesetting, PDF output mode, and their own
`.aux` grants, plus `tlb4159` with evaluated typesetting, its own `.aux`
grant, and `compare_final_pass` after its first pass creates the auxiliary
file. The newest `github-1002` tools case uses evaluated native typesetting
in PDF output mode, grants only its own `.aux` file, and matches all three
passes of the complete normalized baseline; it checks `\pdfsavepos` and
`\pdflastxpos` coordinates after `\savepos` aliases.

Two further tools configurations are explicitly opt-in. The
`l3build-latex2e-tools-search` adapter uses `required/tools/config-search.lua`
and `required/tools/testfiles-search` for three passes of eight reviewed cases.
It extracts the pinned tools, amsmath and graphics DocStrip packages, stages
the base checksuppfiles set, and reviews evaluated native typesetting for
`xr-properties-6` with a diagnostic exit plus its own `test-aux6.aux` and
`xr-properties-6.aux` managed outputs. The newest `tlb2563` case uses PDF
output mode and grants its own `tlb2563.aux` and `tlb2563.idx` outputs, with
all three normalized passes matching the baseline. Six further cases add
`tlb-varioref-001` and `tlb-varioref-002` with evaluated typesetting, their
own `.aux` grants, and `compare_final_pass`; `tlb2968` with evaluated
typesetting, PDF output mode, and its own `.aux` and `.idx` grants; and
`xr-newlabel-1`, `xr-newlabel-1-v5`, and `xr-newlabel-5` with evaluated
typesetting, intentional diagnostic exits, PDF output mode, and their
generated `test-aux*.aux` plus case `.aux` grants. The
`l3build-latex2e-tools-legacy` adapter uses
`required/tools/config-legacy.lua` and `required/tools/testfiles-legacy` for
three passes of `github-0212`. It extracts the pinned tools and cyrillic
DocStrip packages, stages the base checksuppfiles set, and reviews evaluated
native typesetting with a diagnostic exit and the case's own
`github-0212.aux` managed output. Both compare every declared pass with the
complete normalized `.tlg` baseline.

The `l3build-latex3-xparse`, `l3build-latex3-xtemplate`,
`l3build-latex3-xfp`, `l3build-latex3-l3keys2e`, `l3build-latex3-l3draw` and
`l3build-latex3-xcoffins` adapters extract their pinned package sources with
the listed DocStrip drivers, supply the package install files and the pinned
LaTeX3 vendor kernel, and replay one pass per reviewed case. The
`l3build-latex3-backend` adapter uses `l3kernel/config-backend.lua` and the
pinned backend support tree for three DVI-mode and three PDF-mode cases.
All seven profiles compare each engine's complete normalized log with the
original baseline. Diagnostic cases require nonzero exits and complete
recovered-error transcripts. Other cases require exit zero. The `xparse002`
case uses evaluated native typesetting with a reviewed diagnostic exit.
Nine further cases (`xparse001`, `xparse003`, `xparse004`, `xparse005`, `xparse006`,
`xtemplate001`, `xtemplate003`, `xtemplate004`, and `d3dvisvgm`) use evaluated
native typesetting with reviewed diagnostic exits; all grant only their own
`.aux` files except `xparse006`, which grants no managed output. The newest
`xparse009` case is a non-typeset diagnostic-exit transcript with no managed
output. Their case names, modes and hashes are pinned in the catalog; the
remaining cases in those directories remain unadapted.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream `
  --case upstream.latex2e.github-0042.050d26bf1c77 `
  --case upstream.latex2e.mathcolor-01.9d6f0d335559 `
  --case upstream.latex3.xparse000.5c0697d144e6 `
  --case upstream.latex3.d3dvips.e72206c02d8f `
  --case upstream.latex3.xcoffins000.e1efaf2afb46 `
  --strict --reference --reference-bin D:/texlive/2026/bin/windows `
  --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
```

```powershell
blood run latech.scripts.conformance.main -- --suite upstream `
  --case upstream.latex2e.github-1238.62dea6b11bba `
  --case upstream.latex2e.lthooks-001.2f15cde6e549 `
  --case upstream.latex2e.lthooks2-005.ecb7526f0c0a `
  --case upstream.latex2e.ltcmd002.01603412fe53 `
  --case upstream.latex2e.lttemplates005.ec0a696c9613 `
  --strict --reference --reference-bin D:/texlive/2026/bin/windows `
  --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
```

The package-backed suites resolve the missing xparse, xtemplate, tools,
graphics, xfp, l3keys2e, xcoffins, backend, cyrillic and amsmath dependency
trees for reviewed logs. The `l3build-example-simple-flat`,
`l3build-example-simple-tree`, `l3build-example-bundle-flat-module-one`,
`l3build-example-bundle-flat-module-two`,
`l3build-example-bundle-tree-module-one` and
`l3build-example-bundle-tree-module-two` adapters extract the pinned
`l3build.ins`/`l3build.dtx` regression support and each example's DocStrip
package, then replay one DVI source-format pass per test. The
`l3build-testfiles` adapter replays `testfiles/02-OMIT.lvt` in one pass with
the pinned root `build.lua`, regression-test extraction, and
`testfiles/support/regression-test.cfg`. The newest seven AMSMath
default-configuration cases add a reviewed `compare_final_pass` comparison for
auxiliary-dependent logs. Both engines still execute both declared passes,
complete every frame and check every exit mode; the final normalized transcript
must equal the original `.tlg`, matching upstream l3build's `checkruns`
comparison after the first pass creates the case's `.aux` file. Three are
non-typeset logs (`tlb-amsmath-load`, `github-0423`, `tlb-utex-001`) and four
use evaluated typesetting (`amsldoc-1`, `amsldoc-2`, `amsldoc-4`,
`amsldoc-4-fleqn`); all seven grant only their own `.aux` file. The newest 43
add reviewed `compare_final_pass` cases across the base, search and tools
profiles: 38 LaTeX2e base cases, one search case and four tools cases. Both
engines execute every declared pass, complete every frame, check every exit
mode and check every managed output. The final normalized transcript must
equal the original `.tlg`, matching upstream l3build's `checkruns` comparison
after auxiliary and rerun passes. Twenty-six use evaluated typesetting and 13
recover intentional diagnostics. All 43 grant only case-local outputs; eight
generate package, class, style or input files. Their final normalized pdfTeX
and native transcripts match all 43 complete baselines. The transient second
pass of `tlb-multicol-004` differs only in rerun page-target state before its
third and final pass matches. Eighty-three reviewed cases open the
`required/latex-lab` source suite across its default, footnote, math, block,
sec, table-pdftex, float, bib, minipage, toc, OR, and firstaid pdfTeX
configurations. Both engines execute all declared passes, check frames, exit
modes and managed outputs, and match all 83 complete original normalized
`.tlg` baselines; 80 cases use evaluated typesetting, 80 grant case-local
outputs, 68 use reviewed `compare_final_pass` comparison after creating their
own `.aux` or list files, 76 initialize both engines in PDF output mode with
the pinned `pdftexconfig.tex` and supplied `public/pdftex` metrics, and nine
review intentional diagnostic exits. The newest 37 reviewed cases add 30
evaluated-typesetting diagnostic-exit transcripts across base, lthooks, ltcmd,
lttemplates, tools, xparse, xtemplate and backend; 24 grant only their own
`.aux` files and six grant no managed output, and every pass matches the
complete normalized baseline under the reviewed `max_print_line=9999`
environment. The other seven are PDF-mode latex-lab transcripts across the
default, footnote, math and block profiles, with evaluated typesetting,
intentional diagnostic exits for three cases, final-pass comparison for four,
and case-local `.aux` grants for six. The newest 42 reviewed cases extend base
(+17), AMSMath (+4), graphics (+1), tools-search (+1), latex-lab footnote
(+18), and latex-lab minipage (+1). All execute the live pdfTeX reference and
native release binary through every declared pass and match the complete
normalized baselines: 38 use evaluated typesetting, seven review intentional
diagnostic exits, 14 use `compare_final_pass`, 35 initialize both formats in
PDF output mode, and 39 grant case-local managed outputs; the three without
managed outputs are `footmisc-000`, `tlb-rollback-004-often`, and `tlb1135`.
All 42 compare their complete normalized baselines in both engines without
modifying upstream expected outputs. The newest 31 reviewed cases extend base
(+17), legacy (+7), tools (+4), l3build-latex3-format (+2), and
l3build-latex3-xparse (+1). Live pdfTeX and the native release binary execute
every declared pass and match all 31 complete normalized baselines: 21 use
evaluated typesetting, 14 review intentional diagnostic exits, six initialize
both formats in PDF output mode, and 24 grant case-local managed outputs. The
seven without managed outputs are `sockets-001`, `sockets-002`,
`utf8-test-002`, `tlb-multicol-006`, `m3keys008`, `m3show002`, and
`xparse009`. None requires `compare_final_pass`. The newest 51 reviewed cases
extend base (+26), lthooks (+11), lthooks2 (+5), tools (+3), and tools-search
(+6). Live pdfTeX and the native release binary execute every declared pass
and match all 51 complete normalized baselines: 43 use evaluated typesetting,
15 review intentional diagnostic exits, 31 initialize both formats in PDF
output mode, 29 use `compare_final_pass`, and all 51 grant case-local managed
outputs. The PDF-mode base cases include five generated `package-test*.sty`
files from `github-0408`; the tools-search `xr-newlabel` cases generate their
shared `test-aux*.aux` files. The newest four reviewed cases extend the
latex-lab OR (+3) and firstaid (+1) profiles. Live pdfTeX and the native
release binary execute every declared pass and match all four complete
normalized baselines; all four use evaluated typesetting, PDF output mode,
final-pass comparison, and case-local `.aux` grants. The newest 10 reviewed
base cases add generated package and input files plus `.vrb`, `.xxx`,
contents, list and auxiliary outputs. Live pdfTeX and the native release binary execute
every declared pass and match all 10 complete normalized baselines: five use
evaluated typesetting, three review intentional diagnostic exits, one
initializes both formats in PDF output mode, nine compare the final pass, and
all 10 grant case-local managed outputs. No upstream expected output was
modified. Batch 23 adds 10 reviewed cases extending base (+8), tools (+1), and
l3build-latex3-format (+1). Live pdfTeX and the native release binary execute
every declared pass and match all 10 complete normalized baselines: eight use
evaluated typesetting, five review intentional diagnostic exits, six use
`compare_final_pass`, and nine grant case-local managed outputs (`m3compare001`
grants none). Three base cases use the supplied AMSFonts `dummy` and `euler`
metrics; `github-1002` runs in PDF output mode. Batch 24 adds five reviewed
cases extending base (+1), ltcmd (+2), latex-lab float (+1), and latex-lab
footnote (+1) through xparse-configured profiles that stage the pinned
`xparse` and `graphics-def` support trees. Live pdfTeX and the native release
binary execute every declared pass and match all five complete normalized
baselines: three use evaluated typesetting, three review intentional
diagnostic exits, three use `compare_final_pass`, two initialize both formats
in PDF output mode, and three grant case-local managed outputs (`ltcmd006`
and `ltcmd007` grant none). Batch 25 adds one reviewed LaTeX3 macro case,
`m3fp-functions001`, to `l3build-latex3-format`. Live pdfTeX and the native
release binary execute its one DVI source-format pass, exit zero, complete the
exact frame and match the complete 30-line normalized baseline covering
user-defined floating-point functions and variables. It grants no managed
outputs and does not use typesetting, diagnostics or final-pass comparison.
Remaining upstream gaps include unreviewed
pass-1/pass-2 auxiliary message differences, rerun warnings, missing Latin
Modern metrics, wrapping differences, unsupported TeX or document features,
DVI-vs-PDF backend baseline differences, empty/non-contract root baselines,
and the other unadapted AMSMath, LaTeX3, LaTeX2e, l3build, latex-lab,
firstaid and draw cases. Remaining latex-lab transcript gaps include
non-detailed page-progress markers, active TeX box/rule/kern/glue/unpacking
errors, indirect `/ViewerPreferences` catalog references, residual tokens,
external unpinned packages such as `kantlipsum` and `footmisc` `perpage.sty`,
and further unsupported TeX/document features.

The adapter fingerprints source files, licenses, and configuration before
extraction and records them in the run's manifest. Fetching a fresh cache sets
`core.autocrlf=true` and `core.safecrlf=false` in the cache repository so the
catalog's byte counts and hashes reproduce the same checkout form on every
host while each repository's `.gitattributes` still decides which files stay
LF.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream --filter upstream.latex2e.tlb1498 --strict --reference --reference-bin D:/texlive/2026/bin/windows --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
blood run latech.scripts.conformance.main -- --suite upstream --case upstream.latex2e.github-0795.591640071832 --case upstream.latex2e.tlb1498.165ab3426771 --strict --reference --reference-bin D:/texlive/2026/bin/windows --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
```

These are local source/log contracts. Native initialization uses an explicit
512-million-token budget and can take around a minute. One invocation extracts
the pinned runtime and builds fresh native and reference formats once for cases
with identical setup inputs. Each engine runs a case's two passes in its own
directory. The report links to the shared setup record and each pass log.
Normal smoke and upstream runs without the explicit reference and input options
skip these jobs. Keep these source and log checks local.

The AMSMath adapter now replays 31 reviewed two-pass checks from the default
pdfTeX configuration in `required/amsmath/build.lua` and `build-config.lua`. It
runs the seven pinned DocStrip drivers with the pinned kernel's `docstrip.tex`
and stages the package files in each engine's job directory. Both engines use
the AMSFonts `cmextra`, `dummy` and `euler` metrics from the supplied TeX
installation. The setup record lists the package and metric hashes. Every pass must complete its exact
frame and the reviewed exit mode: cases reviewed as intentional diagnostics
require nonzero exits from both engines and native
`--interaction=nonstopmode`, while others require exit zero. Native replay uses
`--typeset` for reviewed layout cases and can replace only each case's own
`.aux` file. Existing reviewed cases compare every pass with the complete
normalized `.tlg` transcript; the seven newest cases declare
`compare_final_pass`, so they execute both passes but compare only the final
normalized transcript, matching upstream l3build's `checkruns` final-log
comparison after the first pass creates the auxiliary file. Four further
reviewed cases use evaluated typesetting and grant their own `.aux` files:
`github-1289` initializes PDF output mode, `github-amsmath-0049` and
`github-amsmath-0049b` run in DVI mode, and `github-amsmath-1815` reviews
final-pass comparison after its first pass adds the label rerun warning. One
two-pass `l3build-latex2e-amsmath-TU` case reviews `config-TU.lua`'s
conditional `tlb-lualatex-math-move` check under pdfTeX: both engines report
its engine-conditional skip log and match the complete original `.tlg` with
no managed outputs. The remaining TU cases remain inventory-only.

- `github-0793` measures the height of a two-line `multline*` display.
- `github-2025` measures the width of a `fleqn` `multline` display.
- `github-amsrobust-0123` compares 858 lines covering robust command
  expansion, including the literal `\nonscript` in a `\typeout` argument.
- `tlb-dots-001` checks the ellipsis selected in comma, binary operator, and
  implication contexts.
- `tlb-mathstrut-02` checks that starting math mode preserves box register 0.

The five initial baselines above matched TeX Live 2026 in both passes of each
engine. The multline boxes measured `30.60004pt` high and `345.0pt` wide,
respectively. The ellipsis contexts selected `ldots`, `cdots`, and `cdots`, and
box register 0 measured `0.0pt` wide both times. The newest 15 cases add
AMSMath documentation, `\binom`, `\intertext`, `\overset`/`\underset`, math-skip
and further diagnostic-recovery logs. Eleven use evaluated typesetting with
their own `.aux` grant, including two reviewed diagnostic-exit cases; two are
non-typeset diagnostic-exit logs, one combines diagnostics with a managed
`.aux` grant, and one is an ordinary log replay. All 20 match their complete
pinned baselines in both passes.

The newest seven add auxiliary-dependent final-pass reviews. The three
non-typeset logs `tlb-amsmath-load`, `github-0423` and `tlb-utex-001`, and the
four evaluated-typesetting documentation cases `amsldoc-1`, `amsldoc-2`,
`amsldoc-4` and `amsldoc-4-fleqn`, each grant only their own `.aux` file. Their
first passes create the auxiliary file and differ from the pinned baseline;
their final normalized pdfTeX and native transcripts match the complete
original `.tlg` exactly. The newest four add `github-1289` with PDF output
mode plus `github-amsmath-0049`, `github-amsmath-0049b` and
`github-amsmath-1815` in DVI mode; all four use evaluated typesetting and their
own `.aux` file, and the final `github-amsmath-1815` transcript matches after
the first pass's label rerun warning.

```powershell
blood run latech.scripts.conformance.main -- --suite upstream `
  --case upstream.latex2e.github-0793.571203dc1819 `
  --case upstream.latex2e.github-2025.c331f409f353 `
  --case upstream.latex2e.github-amsrobust-0123.ac07a57e7410 `
  --case upstream.latex2e.tlb-dots-001.58c3ff2efaee `
  --case upstream.latex2e.tlb-mathstrut-02.24e7eb6a2996 `
  --strict --reference --reference-bin D:/texlive/2026/bin/windows `
  --texmf-root D:/texlive/2026/texmf-dist --timeout 150 --binary target/release/latech.exe
```

The catalog lists 12 more default-configuration AMSMath cases that need
execution adapters (plus five search- and TU-configured cases). In the earlier
`99e5ec1` trial, native replay shipped a page in `amsldoc-6`, `github-0126`,
`github-amsmath-0716`, and `tlb-overunderset01`. Those baselines require a
`\showoutput` trace beginning with `Completed box being shipped out [1]`. The
reviewed typeset adapters above now match them. `github-amsmath-1815` is now
reviewed with `compare_final_pass`: its first pass adds the label rerun
warning and the final normalized pdfTeX and native transcripts match the
complete baseline.

Only `fetch` accesses the network. Sources stay in the ignored
`target/conformance/upstream` cache. The lock records full commits; the catalog
records source/baseline/configuration hashes and notices. Fetching never executes
upstream build scripts. Dirty or unexpected checkouts are rejected instead of
being reset. See [UPSTREAMS.md](../conformance/UPSTREAMS.md) for exact roots and
license handling. Additional CTAN package suites can be pinned through the same
mechanism; this initial snapshot is not the entire package ecosystem.

## Execution levels and results

| Result | Meaning |
| --- | --- |
| `PASS` | Declared semantic or PDF contract matched; its profile defines the scope |
| `REJECTED` | Deliberately invalid input was rejected and preservation checks matched |
| `UNSUPPORTED` | Execution, rendering or a deliberately tracked feature is incomplete |
| `UNADAPTED` | Upstream input exists, but its real protocol is not yet executable |
| `SKIP` | An explicitly requested oracle or rendering tool is unavailable |
| `FAIL` / `ERROR` | Contract mismatch or harness/input error |
| `TIMEOUT` / `LIMIT` | Bounded execution could not finish |

Deliberately rejected invalid input and unsupported cases do not increment
compiler compatibility passes. Complete intentional-diagnostic transcripts can
pass with a nonzero process exit only when their full expected contents match.
Scanning source, CLI exit zero and an empty log cannot establish success.
A source-format job leaving unexecuted document tokens is unsupported. Semantic
shipout does not prove PDF painting. Native PDF contracts check actual structure,
embedded fonts and extracted text; opt-in raster contracts inspect decoded
pixels. Several initial example contracts only require their heading text and
font embedding; those do not establish mathematical placement or complete page
content. The current optional raster check observes the first page's ink unless
a decoded pixel hash is explicitly supplied. Expand these contracts with
reviewed full-page references before treating them as layout compatibility.

Run the raster contract against a throwaway fixture using an explicitly
selected Poppler renderer. The compiler never invokes this program.

```sh
blood run latech.scripts.conformance.main -- --suite full \
  --case native-render-visible-hello --binary target/release/latech \
  --renderer /usr/bin/pdftoppm --strict
```

The report records the renderer version, command and resource limits. The
Blood image decoder accepts noninterlaced 8-bit gray, RGB and RGBA PNGs up to
25 million pixels. It hashes dimensions, channel count and decoded scanlines.
An absent renderer yields `SKIP`, which fails `--strict`.

Exact transcript contracts require the complete frame and body, even
when reference TeX intentionally exits nonzero.
The source execution commands `\show`, `\showthe`, and `\showtokens` continue
execution after reporting; the source CLI returns a nonzero status when the
completed job contains those diagnostic reports. See the
[diagnostic protocol](../conformance/fixtures/diagnostics/README.md) for exact
reference settings and transcript handling.

Reports and logs are written under `target/conformance/runs/<run-id>`, including
PIDs, exit codes, timings, contract observations and reference comparisons.
Every test gets an isolated workspace; input caches and expected results are
preserved. Process trees are owned and cleaned up, with time and output bounds.

## Longer local runs

```powershell
blood run latech.scripts.conformance.main -- --suite full --strict
blood run latech.scripts.conformance.main -- --suite full --filter diagnostic- --strict
blood run latech.scripts.conformance.main -- --suite smoke --reference --reference-bin D:/texlive/2026/bin/windows --strict
```

`--filter`, `--limit`, `--timeout`, `--binary` and `--run-id` select and bound work.
Use repeatable `--case <id>` options to select exact IDs from the suite.
The report lists those cases in catalog order.
The full suite currently reports compatibility gaps; its strict nonzero status
is intentional evidence of incomplete coverage. Do not update upstream expected
results to make it green. Add the missing adapter or compiler behavior, then
compare the actual output again.
The CLI's explicit `paragraph_end` token metadata identifies primitive aliases;
the reader checks its structured position, rather than guessing alias names or
reading markers from quoted source text. Ordinary emitted document text remains
an unsupported execution result in the token-inspection profile.
Both full and upstream selections require their catalog file; a missing catalog
is an error before any execution. Reports record the complete inventory and the
eligible, filtered and selected counts so a filtered run cannot imply full-suite
coverage. Smoke remains usable without the catalog or upstream cache.

A real-kernel article with a preexisting auxiliary file is separately opt-in:

```powershell
blood build latech.cli.main -o target/release/latech.exe
blood run latech.scripts.check_kernel.main -- --texmf-root D:/texlive/2026/texmf-dist
```

It permits an explicit 512-million-token initialization budget and a 150-second
per-process timeout, uses the supplied kernel/font metric files, and verifies
semantic shipout and auxiliary bytes. It is not part of smoke. Add
`--reference-bin D:/texlive/2026/bin/windows` to run the installed oracle as well.
External engines are verification tools and never provide native compiler output.

## GitHub Actions allowance

All substantial conformance, rendering, kernel and performance runs stay local.
There is no automatic full-suite workflow, cron schedule or remote run in this
change. Occasional explicitly selected GitHub checks can be added when needed;
keep those small and bounded. Local corpus fetching does not consume Actions
minutes. A reduced test subset cannot justify a compiler speed claim.

## Compatibility work order

1. Adapt the complete TRIP/e-TRIP protocols, including intentional diagnostics,
   special fonts, format restoration and DVI normalization. Extend diagnostics
   and recoverable error handling required by those protocols.
2. Execute unchanged LaTeX2e and expl3 cases with their actual test support files,
   engine-specific baselines and normalization rules. Keep package configuration
   and required assets attached to each case.
3. Connect semantic shipout to actual source-driven PDFs; verify every page,
   font face, rule and special with geometry, text and reviewed rendered images.
   Add multipass references, package graphics and representative real documents.
4. Extend recoverable parser/linter and framed LSP cases alongside each compiler
   family, including malformed sources, unsaved dependency edits and navigation.
5. Broaden the public WASM/TypeScript math suite with independently checked
   formula structure, metrics and visuals, plus native parity and buffer safety.
6. Add bounded generated-input and mutation campaigns for hangs, crashes and
   resource use, then measure representative supported workloads locally.

These are cumulative gates. Passing a reduced profile cannot replace the
remaining source, rendering, editor or math work.

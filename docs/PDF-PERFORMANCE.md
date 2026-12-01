# PDF output performance

The PDF writer reuses exact formatted glyph-command fragments within one render
and retains page-buffer capacity up to 1 MiB between pages. The bounded dvips
interpreter also retains its iterative task-stack and drained draw-queue capacity.
Font bindings, glyph validation, procedure execution, callbacks, quota charging,
paint order, positions and output commands retain their existing semantics.
There is no cross-document font or command cache.

## Local measurements, 2026-10-23

The baseline is commit `0ae6290a9619223730233d86150a071380fb07a6`, built with
Rust 1.92.0 for `x86_64-pc-windows-msvc`, release optimization, thin LTO and one
codegen unit. The workload is the complete existing 1,000-row alignment source:
20 shipped pages and 9,000 glyphs, with the same Computer Modern Type1 program.
Both modes preserve their entire output, including the actual `tex.pro`
procedure transport when selected.

| Scope | Before | After | Observed reduction |
| --- | ---: | ---: | ---: |
| Native complete PDF serialization | 4.6345 ms | 3.1328 ms | 32.4% |
| Complete PDF serialization through `tex.pro` | 42.1652 ms | 37.1778 ms | 11.8% |
| Native full CLI process | 42.1845 ms | 40.8721 ms | 3.1% |
| Full CLI process through `tex.pro` | 81.8108 ms | 76.1400 ms | 6.9% |

Serialization samples execute the source once and repeatedly render the same
immutable shipped pages with the same current font bindings. Each render still
performs its complete validation, font preparation/embedding and document/page
backend lifecycle. It is not a cached-PDF replay. Four alternating process
batches contain 480 native or 320 dvips renders per version. The table uses the
median of batch medians after five warmup renders per batch. Allocation counters
are disabled for these coordinated quiet-window timings.

Full CLI samples use the stock executables and include process creation,
startup, source execution, font reads, complete PDF generation and atomic file
publication. Fifteen alternating baseline/candidate pairs per mode retain all
observations; medians exclude the first two process observations. Warm native
ranges overlap: 40.99–52.94 ms before and 38.42–43.48 ms after. Dvips ranges are
79.07–87.64 ms and 73.90–82.19 ms. These are local observations for this standalone
workload, not a general engine speedup or cross-engine comparison. Kernel
initialization is absent from this source; real package jobs still spend tens of
seconds initializing the format. Earlier wrapper-level timings are retained in
the evidence but have 25 ms completion-polling steps and are not used for the
full CLI comparison above.

Separate allocator-instrumented observations explain the change:

| Complete render | Allocations before/after | Reallocations before/after | Requested bytes before/after |
| --- | ---: | ---: | ---: |
| Native | 1,142 / 1,106 | 373 / 127 | 4,111,472 / 2,668,471 |
| `tex.pro` | 212,725 / 185,486 | 27,595 / 27,252 | 30,380,848 / 12,278,972 |

Requested bytes are cumulative allocator requests, including reallocation
requests, not peak resident memory or measured copy traffic. Reused content is
copied into the final PDF once, as before. The 1 MiB retention cap releases an
outlier page buffer before painting later pages. Task and drawing reuse does
not change the existing logical VM allocation or execution budgets.

## Output and failure verification

Eight complete workloads produce byte-identical PDFs before and after: the
20-page native and dvips alignments, actual color/xcolor/pict2e/AMS documents,
the multi-font source example and a dense page larger than the retention cap
followed by a small page. All 52 pages preserve MediaBox and content streams,
font programs, widths and ToUnicode mappings. Poppler raw/layout text matches,
and all 104 before/after renders at 96 DPI have identical decoded RGB pixels.
The retained contact sheet was inspected manually. This preserves existing
oracle evidence; it does not establish new package or font-format support.

Five executed failure controls retain identical diagnostics and preserve both
existing PDF and managed AUX bytes: an unsupported default special, an undefined
PostScript procedure, the execution-step limit, the operand-stack limit and
unexpected page submission. Formatting, strict workspace Clippy, existing Rust
tests, native release builds and the WASM release build pass. No dependency,
new committed test or automatic CI job is added.

Local instrumentation, exact executable/source/input pins, commands, PIDs,
hashes, per-sample timings and output evidence are retained under
`target/pdf-perf-evidence/` in the isolated `perf-pdf-output` worktree.
`frozen.json`, `quiet/summary.json`, `precise-cli/summary.json`,
`verification/outputs.json` and `failures/results.json` identify the corresponding
observations. Every child process runs in an owned Windows job and is stopped
after completion. The temporary CLI wrapper and allocator instrumentation stay
outside production source.

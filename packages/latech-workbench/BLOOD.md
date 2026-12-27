# Browser packages in Blood

The Workbench, editor adapter and math renderer build separate WebAssembly
libraries. The adapter includes the Blood parser and linter. The renderer
contains the TeX interpreter, math layout and bundled font. Run these
commands from the workspace root with Blood 0.0.23.

```sh
blood run latech.workbench.assets.main
blood build latech-math --target wasm32 --emit cdylib -o packages/latech-math/dist/adapter.wasm
blood build latech-math-renderer --target wasm32 --emit cdylib -o packages/latech-math/latech_math.wasm
blood build latech-workbench --target wasm32 --emit cdylib -o packages/latech-workbench/workbench.wasm
```

The asset command creates the math distribution directory and copies the
public ES module, memory bridge and type declarations. No TypeScript compiler
is required. Serve the Workbench directory at `/workbench/` and the math
directory at `/latech-math/` on the same origin. Serve WebAssembly with the
`application/wasm` media type. The workspace web tool provides these routes.

```sh
blood run latech.scripts.web.main -- serve 4173
```

Open `http://127.0.0.1:4173/workbench/`. The math demo is at
`http://127.0.0.1:4173/latech-math/demo/`. Editing, source diagnostics,
Inspect source, SVG equations and local persistence work without a document
compiler. To include the full document engine, run
`blood run latech.scripts.web.main -- build workbench`. This builds all four
modules, including `packages/latech-math/latech_wasm.wasm`.

## Editor analysis

`createLatechAnalyzer()` creates an isolated instance of the already compiled
`dist/adapter.wasm` module. This module is also available as
`@latech/math/analysis-wasm`. The factory accepts an explicit v1 module or URL
for compatibility. The analyzer and the full document engine both implement
the slice ABI below. Editor requests need no extra download.

```json
{"operation":"analyze","source":"\\section{Notes}","includeTokens":true,"lint":{"L0011":"error"}}
```

The analyzer exports `latech_abi_version() = 1` and
`latech_analysis_projection_abi_version() = 1`. The latter opts into two
additional booleans. With `includeNodes: false`, the result has an empty
`nodes` array and each symbol includes its `scopeKind`. With
`includeSymbols: false`, the result has an empty `symbols` array. The engine
still resolves references for lint. The adapter can also project complete
results from engines without that capability.

The Blood entry point `latech.math.analyze(call: latech.math.Fields)` takes
the decoded request and returns a complete success envelope or raises
`latech.math.Error`. The full document engine dispatches analysis to
`latech.wasm.analyze`.
The parser uses raw source, with UTF-8 byte spans and UTF-16 line positions.
Its results describe editor syntax and do not execute TeX.

## Math rendering

`createLatechRenderer()` loads `latech_math.wasm`. The Workbench worker loads
this module on the first math request. Both the worker and demo can also
use the full engine if the separate renderer is missing. The dedicated
module exports the v1 slice interface below and accepts `renderMath`,
`rasterizeMath` and `rasterizeGlyph`.

```json
{"operation":"renderMath","source":"\\half{x}","options":{"displayMode":true,"macros":{"\\half":"\\frac{1}{2}#1"}}}
```

`latech.math.renderer.render(call: latech.math.Fields)` returns a JSON envelope
containing SVG, MathML, em dimensions and a source map. The adapter selects
the output requested by `renderToString`. Macro bodies become TeX definitions
in name order, with up to 1,024 definitions and 1 MiB total input. Source
spans count bytes in the combined text, including the macro preamble.
Subtract `inputOffset` for spans in the expression. Resolve an expansion's
`name` through that result's `sourceMap.names`. Core command IDs can differ
between builds.

The raster operations return a `binary` array of top-down straight-alpha
RGBA bytes alongside `result`. The host copies this to an independent
`Uint8Array`. The 32 MiB response limit counts the encoded JSON, including
the pixel array. The demo's Native pixels control uses this path directly.

The standalone renderer uses its bundled font. A full engine can resolve a
live font handle and call `latech.math.renderer.render_with_font(call, font)`
for any of these three operations. Pass the original decoded v1 request and
the borrowed `latech.core.font.Font`. The renderer leaves font ownership and
handle validation with the caller.

## Engine boundary

Load the module without imports and call its optional `__wasm_call_ctors()`
once per instance. The host checks `latech_abi_version() == 1` when exported.
The Blood transport uses exported `memory` and the following wasm32 functions.

```text
blood_alloc(size, 16) -> ptr
blood_free(ptr, size)
latech_dispatch(request_ptr, request_len, out_ptr, out_capacity) -> u32
```

The request is a UTF-8 encoded v1 JSON object with an `operation` field.
The result is the UTF-8 byte length of a complete JSON envelope. Zero means
failure. If the output does not fit, return the required length without
writing or committing side effects. The host retries once with that capacity,
refreshes memory views after allocation and execution, and frees both slices.

```json
{"ok":true,"result":{"pageCount":1},"binary":[37,80,68,70,45]}
{"ok":false,"error":{"code":"compile","message":"Missing input"}}
```

For binary output, the host accepts an array in `binary`, an array in the
corresponding result field (`pdf`, `dvi`, `bytes` or `rgba`), or the engine-owned
`latech_binary_ptr()` and `latech_binary_len()` pair. Keep that memory valid
through the host's slice frees and until the next engine request. Default
request and JSON response limits are 1 MiB and 32 MiB respectively.
`latech_max_input_len()` overrides the request limit.

The v1 shared-buffer transport uses `latech_input_begin`, `latech_input_ptr`,
`latech_execute`, `latech_output_ptr` and `latech_output_len`. Source-format
uploads, retained snapshots and supplied fonts require the additional v1
capability and buffer exports. These capabilities are opt-in.

The npm adapter sends math and analysis requests as JSON through
`latech_dispatch` on the shipped modules. The full engine also exports
`latech_execute_analysis_v3` for direct callers that read packed analysis
buffers. The npm adapter does not use this export or cache short expressions.

The two browser libraries use the same slice convention, with
`latech_adapter` for request planning and markup, and `latech_workbench` for
project, editor, worker and bundle operations. `latech_root_hint(ptr,len)`
scans a raw source buffer during folder import. It returns 2 for a likely
document, 1 for an include, or 0 otherwise. This lexical heuristic only
selects a default root.

## Browser and verification hosts

Blood's `pkg/ui` and `pkg/ui.web` render scenes to a canvas. The current editor
uses native textarea selection and accessibility, DOM controls, file pickers
and the browser's PDF viewer. Keeping those controls also preserves the
existing CSS, keyboard behavior and focus management.

The workbench sends paths, file sizes and request generations to Blood.
`transition` validates an edit before changing tabs or file maps. `schedule`
chooses when to save, analyze or compile, and `completion` distinguishes a
superseded request from a build whose source changed. `assemble` plans the
format capture and the inputs to retain. Reopening checks the saved name,
byte length and file count. Multiple virtual resources sharing one file
count separately toward job limits and share one browser read.

For editor diagnostics, Blood decides whether undefined labels need project
summaries. The browser sends the existing reference list, diagnostic codes
and UTF-8 byte offsets with each summary batch. When no more summaries are
pending, Blood returns the indices of the diagnostics to display. The
browser keeps the original messages and ranges.

| Location under packages | Responsibility |
| --- | --- |
| latech-math/src/index.js | Public ES API, sync calls after async loading, typed arrays, DOM insertion and handle lifetime |
| latech-math/src/wasm.js | Browser and Node module loading, memory ownership, UTF-8 envelopes, binary and font transfers |
| latech-math/demo/index.html | Inline demo controls, canvas, sample picker and PDF URLs |
| latech-math/test/parity.mjs | Node integration checks for the public ES API |
| latech-workbench/app.js | DOM bindings, timers, cancellation signals, saves, dialogs and PDF URLs |
| latech-workbench/engine/client.js | Worker lifetime, promises, structured cloning and retained handles |
| latech-workbench/engine/source-request.js | Workbench module loading and Blob sizes and deduplicated ArrayBuffer measurements |
| latech-workbench/engine/worker.js | Message queue, async module loading, worker-local handles, engine calls and result transfers |
| latech-workbench/ui/editor.js | Textarea, viewport, line index, selection, scrolling and visible DOM rows |
| latech-workbench/ui/icons.js | SVG templates and DOM creation |
| latech-workbench/ui/panels.js | Diagnostic, source and PDF panels, metadata and embedded viewer |
| latech-workbench/ui/project.js | File reads, locale collation, localStorage and IndexedDB |
| latech-workbench/ui/source-bundle.js | File and Blob reads, byte maps, captured formats and IndexedDB copies |

The two `.d.ts` files declare the math and worker APIs for consumers. They
contain no executable implementation.

## Verification

```sh
blood check packages/latech-math/ packages/latech-math/renderer/ packages/latech-workbench/
blood test packages/latech-math/ packages/latech-math/renderer/ packages/latech-workbench/ --engine native
blood test packages/latech-math/ packages/latech-math/renderer/ packages/latech-workbench/ --release
blood lint packages/latech-math/ packages/latech-math/renderer/ packages/latech-workbench/
node packages/latech-math/test/parity.mjs --bridge-only
node packages/latech-math/test/parity.mjs --renderer-only
LATECH_PARITY_LARGE=1 node packages/latech-math/test/parity.mjs
```

The default Node run has 23 checks. `--bridge-only` selects three of them,
`--renderer-only` runs three separate checks and `LATECH_PARITY_LARGE=1`
adds one large format upload to the default run.

The bridge-only checks exercise the Blood adapter, buffer lifetimes and
JSON responses and real editor analysis without a typesetting engine. The
renderer checks run real math, macro expansion, source mapping, accessible
markup, errors and buffer retries against the standalone Blood module. The
last command exercises the browser API under Node, including a comparison
of Blood analysis against the full module. It requires the full and math-only
engine artifacts alongside one another.
An optional first argument selects a separate full module for ABI comparisons.
Reference-module results verify the adapter and the editor analysis under test.

Compare the renderer with a local v1 math or full engine. Set
`REFERENCE_WASM` to the module path. The runner compares SVG, MathML,
complete pixel arrays, dimensions, source locations and error details.
It resolves expansion names through the corresponding command table before
comparison. It exits nonzero and lists any differing fields on failure.

```sh
node packages/latech-math/test/parity.mjs --compare-renderer "$REFERENCE_WASM"
```

Compare raw editor output with a local v1 reference analyzer or full engine.

```sh
git ls-files -z '*.tex' | xargs -0 node packages/latech-math/test/parity.mjs --compare-analysis "$REFERENCE_WASM"
```

The runner compares full output with tokens and projected output without
nodes. It reports the first different row per field, counts every mode per
file and exits nonzero on any mismatch.

For a browser check, open Reading notes, compile the root and inspect the
one-page preview. Edit a chapter, reload and verify that the active tab and
text persist. Import a project containing a matching PDF and an image, then
reopen it and check that the image was saved and the old PDF excluded.
Capture a format from an initialization bundle and reopen the saved copy
before testing another source-format compilation.

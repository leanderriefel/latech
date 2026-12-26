# Browser engine

`createEngineClient()` starts a browser module worker on first use. Call
`client.request(type, input)` for a result and `client.dispose()` to terminate
the worker and reject outstanding requests.

| Request type | Input | Result |
| --- | --- | --- |
| `probe` | None | Backend status and the capabilities `supportsSourcePdf`, `supportsSourceFormatHandles`, and `supportsSourceFormatCapture`. |
| `analyze` | `source`, optional `path` and `includeNodes` | Raw source analysis with symbols, syntax nodes, and editor diagnostics. This operation scans the active buffer using ordinary LaTeX categories. Set `includeNodes` to `false` to leave out the syntax nodes and receive the kind of each symbol's enclosing node as `scopeKind`. |
| `diagnose` | `source`, optional `path` | Editor diagnostics and path. When there are unresolved labels, also returns label references with byte offsets and a summary of label definitions and literal inputs. |
| `references` | `files`, up to 64 project paths and their text | A `summaries` object keyed by path. Each summary contains `labels` and `inputs`. Files that exceed the individual analyzer input limit or fail to parse are omitted. |
| `compile` | `source`, optional `path` and `files` | `pdf` as a transferred `Uint8Array`, page dimensions and count, compiler diagnostics, and the native `sourceMap` from the compatibility compiler. |
| `compile-source` | The adapter's `SourcePdfRequest` with an explicit saved Latech format and its virtual project resources | Transferred PDF, page metadata, input mode, diagnostics, native source map, and the format path and render backend in `profile`. |
| `make-source-format` | The adapter's `SourceFormatRequest` with initialization source and virtual dependencies | `CompiledSourceFormat` with transferred `.ltf` bytes, path, input mode, token count, and source map. |
| `math` | `source`, optional `path` and `displayMode` | SVG, MathML, metrics, and the native `sourceMap` from the expression renderer. |

From the repository root run `blood run latech.scripts.web.main -- build workbench`
and then `blood run latech.scripts.web.main -- serve`. The server exposes
`workbench.wasm` under `/workbench/` and the adapter's `dist/index.js`,
`dist/wasm.js`, `dist/adapter.wasm`, `latech_wasm.wasm` and `latech_math.wasm`
under `/latech-math/`. Analysis reuses the compiled adapter module. Workbench
uses a separate client for editor checks so a running build can keep using
its own worker. Each worker fetches and instantiates the WASM
once and reuses the successful instance. The worker retries a failed WASM
fetch or instantiation on the next job and replaces an instance after an
unexpected execution failure.

The direct worker API accepts `{ id, type, source, path?, files?, displayMode?, includeNodes? }`
for compatibility compilation, analysis, and math. Send `{ id, type: "probe" }`
for capabilities. Send `{ id, type: "make-source-format", request }` for initialization
or `{ id, type: "compile-source", request }` for source-format compilation.
Use a safe integer or a nonempty string of up to 128 characters
as the ID.
It replies with `{ id, ok: true, result }` or `{ id, ok: false, error }`.
Successful analysis, rendering, and PDF jobs include `path`, `diagnostics`, and
`backend: { id: "latech-wasm", label: "Latech WASM", state: "ready" }`.
The client rejects failed requests with an `EngineRequestError` that preserves
the worker error's message, code, diagnostics, optional source map, and backend
status. An initialization or unexpected execution failure reports backend state
`unavailable`. Compiler failures from a functioning instance report `ready`.

Project paths are case-sensitive and use canonical, project-relative paths
with forward slashes. The default path is `main.tex`. The engine compiles
`source` as that path and resolves includes from the supplied virtual text
files. Compatibility requests carry up to 1,024 auxiliary entries and 1 MiB
of UTF-8 text and paths. The WASM bridge also applies its own 1 MiB serialized
request limit.

Source-format compilation restores the supplied `format: { path, bytes }`
and takes all TeX and binary resources from the job. The adapter's
`SourcePdfRequest` describes the compiler inputs and binding options. Supply
class and package text in `files` and font, encoding, and PostScript resources
in `binaryFiles`. A successful source-format job reports
`profile: { mode: "source-format", formatPath, backend }` and has the native
diagnostic count in `diagnosticCount` alongside the warning diagnostics.
Use `rerun`, `maxPasses` or `bibtex` to enable
[automatic TeX passes](../../latech-math/README.md#source-format-pdfs).
The worker returns `passCount` for automatic builds. BibTeX jobs also return
`bibliography` and include its warnings in `diagnostics` with code
`bibtexWarning`.
Use the matching Wasm build. Older modules with source-format support may
reject the new options. Modules without it return `supportsSourcePdf: false`
and reject source-format requests with `sourcePdfUnavailable`.

The source-format job has a 64 MiB uploaded-data limit, a 1 MiB metadata
limit, a combined limit of 1,024 virtual text and binary files, and at most 256
`managedOutputs` paths matching the native `--managed-output` limit. The
worker client snapshots inputs through structured cloning, preserving the
caller's buffers. Byte views use unshared backing buffers. The client also
applies the 64 MiB limit to the sum of unique backing buffer sizes and source
text code-unit counts. Each compile starts from a fresh virtual project. The
source map reports TeX outputs. BibTeX outputs stay separate in `bibliography`.

Use `client.loadSourceFormat({ path, bytes })` or pass `{ path, file }` with a
local `Blob` to retain a format and compile jobs with its handle. The worker
reads the blob before decoding. Large bundles use this path so the workbench
can keep the selected file without a full JavaScript copy in the editor.
Retained snapshots over 64 MiB and up to 96 MiB use a dedicated format upload
on supported modules. Source and resources for those jobs share their own
64 MiB limit. Release the handle before replacing it and dispose the client to
terminate the worker.

Use a separate client for initialization if the current client retains a
format. Workbench does this so canceling a build can terminate the initialization
worker while the current bundle remains usable. A capture accepts up to 64 MiB
of inputs and returns up to 96 MiB of snapshot data. Supply `{ path, bytes }`
from the result to `loadSourceFormat`. See the [Workbench bundle instructions](../../../docs/WEB.md#create-a-format-in-the-browser).

Diagnostic spans are half-open UTF-8 byte offsets. Diagnostic ranges use
zero-based UTF-16 line and character positions. Compiler errors can include
the virtual dependency path, file-local span, and related notes. IDs correlate
requests with their replies. In an editor, check the project or buffer revision
before applying an asynchronous result to the displayed state.

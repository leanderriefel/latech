# Browser engine

`createEngineClient()` starts a browser module worker on first use. Call
`client.request(type, input)` for a result and `client.dispose()` to terminate
the worker and reject outstanding requests.

| Request type | Input | Result |
| --- | --- | --- |
| `analyze` | `source`, optional `path` | Raw source analysis with symbols, syntax nodes, and editor diagnostics. This operation scans the active buffer using ordinary LaTeX categories. |
| `compile` | `source`, optional `path` and `files` | `pdf` as a transferred `Uint8Array`, page dimensions and count, compiler diagnostics, and the native `sourceMap`. The current browser compiler uses the Latech WASM compatibility implementation. |
| `math` | `source`, optional `path` and `displayMode` | SVG, MathML, metrics, and the native `sourceMap` from the expression renderer. |

Build the adapter from the repository with `scripts/build-wasm.ps1`. Serve its
`dist/index.js` and `latech_wasm.wasm` under `/latech-math/` when the workbench
is mounted under `/workbench/`. The worker fetches and instantiates the WASM
once and reuses the successful instance. The worker retries a failed WASM
fetch or instantiation on the next job and replaces an instance after an
unexpected execution failure.

The worker's direct API accepts `{ id, type, source, path?, files?, displayMode? }`,
with a safe integer or a nonempty string of up to 128 characters as the ID.
It replies with `{ id, ok: true, result }` or `{ id, ok: false, error }`.
Successful results include `path`, `diagnostics`, and
`backend: { id: "latech-wasm", label: "Latech WASM", state: "ready" }`.
The client rejects failed requests with an `EngineRequestError` that preserves
the worker error's message, code, diagnostics, optional source map, and backend
status. An initialization or unexpected execution failure reports backend state
`unavailable`. Compiler failures from a functioning instance report `ready`.

Project paths are case-sensitive and use canonical, project-relative paths
with forward slashes. The default path is `main.tex`. The engine compiles
`source` as that path and resolves includes from the supplied virtual text
files. Each request carries up to 1,024 auxiliary entries and 1 MiB of UTF-8
text and paths. The WASM bridge also applies its own 1 MiB serialized request
limit. Source maps can report generated artifacts for the current job. Each
compile starts from a fresh virtual project.

Diagnostic spans are half-open UTF-8 byte offsets. Diagnostic ranges use
zero-based UTF-16 line and character positions. Compiler errors can include
the virtual dependency path, file-local span, and related notes. IDs correlate
requests with their replies. In an editor, check the project or buffer revision
before applying an asynchronous result to the displayed state.

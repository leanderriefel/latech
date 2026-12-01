# Source-kernel editor diagnostics

The native stdio LSP can execute one explicitly configured root with a saved
native TeX format. Build `latech-lsp` and create the format with `latech
make-format` as described in [SOURCE-PDF.md](SOURCE-PDF.md). Send this notification
after initialization, using the root URI exactly as it appears in `didOpen`:

```json
{
  "jsonrpc": "2.0",
  "method": "workspace/didChangeConfiguration",
  "params": {
    "settings": {
      "latech": {
        "sourceDiagnostics": {
          "rootUri": "file:///E:/project/main.tex",
          "format": "E:/project/latex.ltf",
          "includeDirectories": [],
          "texmfTrees": ["D:/texlive/2026/texmf-dist"],
          "managedOutputs": ["main.aux"],
          "maxTokens": 2000000
        }
      }
    }
  }
}
```

The root must be open. Its text comes from the current buffer, and resolvable
open file buffers override dependency files, including macro-generated inputs.
An unrelated unsaved buffer whose parent does not yet exist is not registered
as a filesystem overlay. Conflicting buffers for the same resolved file are
reported explicitly. Every accepted open, edit or close reschedules the selected
root, because the raw editor dependency graph cannot predict dynamic TeX inputs.
Unrelated roots retain the existing raw/editor-subset behavior.

Only `rootUri` and `format` are required. The format and include/tree directories
must be absolute local paths or file URIs. Managed outputs are exact paths,
relative to the root's parent or absolute, and grant the same read-then-replace
capability as `source-pdf --managed-output`. No generated files, AUX files, PDF,
or format are written by automatic diagnostics. Providers, input caches, overlays
and output grants are new for every execution. Destinations referring to the
selected format or an active `ls-R` index are refused even as staged outputs.

The selected format supplies the source input mode. Classic-byte physical spans
are mapped to UTF-8 display boundaries and then to LSP UTF-16 positions. Raw
syntax diagnostics are still published immediately, independently of TeX's
category-aware execution. Source-kernel diagnostics follow the existing 150 ms
debounce. Initialization-snapshot locations are identified as frozen context,
without linking their old ranges to potentially changed files on disk.

The compiler worker owns one decoded format and its immutable search indexes;
its `Rc` graph never crosses a thread boundary. The first job after configuration
loads and checks the native snapshot. Subsequent jobs reuse that exact context,
including a cached load failure. Resending settings creates a new profile
revision and reloads it. A watched-file notification for the configured format
or an active tree's `ls-R` also reloads the context. Other watched-file changes
execute with fresh inputs while retaining the format. Clients must send these
notifications or resend settings after external changes. Initialization source
changes do not rebuild a format; the caller must explicitly rebuild and reload
it. Native ABI, integrity and decoder limits are checked at load, as described in
[NATIVE-FORMAT.md](NATIVE-FORMAT.md).

There is one profile per LSP process. Sending `sourceDiagnostics: null` disables
it and releases the worker's cached context after any active job. Rejected
settings leave the previous profile active and send `window/logMessage`.
Superseded document generations cannot publish diagnostics or completion events.
An active execution is not cooperatively interrupted; its token budget bounds
execution, and its stale result is discarded. The default budget is 2,000,000
tokens; `maxTokens` may be an integer from 1 through 16,000,000. Profiles permit
at most 64 include directories, 16 search trees, 256 output grants and 64 KiB of
path strings, each at most 4096 bytes. Native decode, source, expansion, page and
provider limits remain in force. Reports retain at most 64 compiler notices and
eight related locations per diagnostic, with explicit omission notices.

After the full diagnostic publication, including a result with zero compiler
diagnostics, the server sends `latech/sourceDiagnosticsComplete`:

```json
{
  "uri": "file:///E:/project/main.tex",
  "version": 3,
  "generation": 9,
  "profileRevision": 1,
  "formatIdentity": "opaque native envelope identity",
  "inputMode": "classic-bytes",
  "succeeded": true,
  "diagnosticsPublished": true,
  "compilerDiagnosticCount": 0,
  "pages": 1,
  "omittedDiagnostics": 0
}
```

This fence permits measuring a whole framed editor operation from the accepted
edit through final diagnostic publication. `formatIdentity` is opaque metadata
from the validated envelope, not a filesystem dependency freshness check or an
authentication claim. It and `inputMode` are null when the job has no loaded
context, including snapshot-admission and context-load failures.
`succeeded` means semantic execution completed without reported compiler errors.
The job collects semantic pages without traversing display lists or loading font
programs, painting or rasterizing them; this does not establish PDF rendering
compatibility. Raw diagnostics may still be present. Publication admission
failures are logged and set `diagnosticsPublished` to false if the completion
frame itself can be admitted.

If the bounded snapshot queue cannot admit this source generation, the server
publishes a configuration diagnostic and a failed completion fence immediately.
The next edit or explicit settings refresh can retry admission. Existing raw-only
and article-subset queue deferral keeps its prior behavior.

The configured root's `latech.compile` command returns an explicit unsupported
error. Use `latech source-pdf --format` for PDF publication. Other roots keep the
existing explicit article-subset compile command. Navigation, rename, completion
and semantic tokens continue using the raw editor model; configuring source
execution does not claim that those features resolve arbitrary TeX expansion.

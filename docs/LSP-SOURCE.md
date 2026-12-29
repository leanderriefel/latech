# Source-kernel diagnostics and PDF compilation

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
          "texmfTrees": ["D:/texlive/2026/texmf-var", "D:/texlive/2026/texmf-dist"],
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

The diagnostic and explicit command workers each own a decoded format and
its immutable search indexes. Their `Rc` graphs stay on their respective threads.
The first source job on each worker loads and checks the native snapshot.
Subsequent jobs on that worker reuse the context, including a cached load
failure. Resending settings creates a new profile revision. A watched-file
notification for the configured format or an active tree's `ls-R` also creates
a revision. For other watched files, the workers keep the format and read fresh
inputs. Send these notifications or resend settings after external changes.
After changing initialization sources, rebuild and reload the snapshot.
To reuse a profile 2 snapshot, follow the
[upgrade instructions](NATIVE-FORMAT.md#reuse-a-profile-2-snapshot) and point
the LSP settings at the upgraded file.
The loader checks the native envelope, execution profiles, integrity, and decoder limits.
See [NATIVE-FORMAT.md](NATIVE-FORMAT.md).

There is one profile per LSP process. Sending `sourceDiagnostics: null` disables
it and releases the cached contexts after active jobs return. Rejected
settings leave the previous profile active and send `window/logMessage`.
Superseded document generations cannot publish diagnostics or completion events.
The worker checks for superseded generations during TeX execution and stops
stale jobs at [token checkpoints](EDITOR.md#compiler-diagnostics).
The default budget is 2,000,000 tokens. Set `maxTokens` to an integer from 1
through 16,000,000. Profiles permit
at most 64 include directories, 16 search trees, 256 output grants, and 64 KiB of
path and binding strings. Each string has a 4096-byte limit. Native decode, source, expansion, page and
provider limits remain in force. Reports retain at most 64 compiler notices and
eight related locations per diagnostic, with explicit omission notices.
Each report reuses line offsets for the same source snapshot. Two reads of
a generated file can have different contents and receive separate indexes.
The report retains up to 8 MiB of line offsets. Larger indexes can be
rebuilt when needed.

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

Go to Definition, hover and Find References can use
[executed macro calls](EDITOR.md#local-aliases-and-constructed-names) from
the last successful run of the current root, including calls in open
chapters. For a literal `\csname service\endcsname` call, select either
`service` or `\csname`. Rename, completion and semantic tokens use the raw
editor model.

## Compile a source PDF

Run `latech.compile` with the open root's URI and an absolute PDF output path.
The `texmfTrees` indexes can supply the backend's aggregate font map, PFBs,
encodings, [virtual fonts and their local metrics](SOURCE-PDF.md#tex-virtual-fonts), and dvips headers. Set any explicit overrides in the same
`sourceDiagnostics` object.
See the [command request and result](EDITOR.md).

| Setting | Value |
| --- | --- |
| `fontMap` | Object mapping a TeX font name, metric path, or `@<id>` to a Type1 PFB. |
| `encodings` | Optional object mapping the same font keys to explicit Type1 encoding files. |
| `unicodeMap` | Optional object mapping the same font keys to [UTF-8 glyph lists](SOURCE-PDF.md#font-bindings-and-text). Each line maps a glyph name to Unicode, for example `uniondisplay;22C3`. |
| `backend` | `native` by default, or `dvips` for supported PostScript specials. |
| `psHeaders` | With `dvips`, an object mapping header names such as `tex.pro` to explicit local files. |
| `eps` | With `dvips`, an object mapping exact `PSfile` names to explicit local EPS files. |
| `paper` | Optional dimensions and driver offsets in TeX scaled points, with the keys `widthSp`, `heightSp`, `offsetXSp`, and `offsetYSp`. Match any paper size declared by the job's dvips specials. |

Each map accepts up to 256 bindings. Resource paths can be absolute local
paths, local file URIs, or filenames resolved through the job's input search
order. Automatic diagnostics execute TeX, including bounding-box reads.
The compile command resolves the paint resources and runs PostScript through
the dvips backend. For stock `graphicx`, point the EPS grant at the same file TeX
reads for its bounding box. The backend can find `special.pro` in an indexed
tree or take an explicit `psHeaders` binding.
See [source PDF execution and rendering](SOURCE-PDF.md).

List every generated destination, including the root's AUX, in
`managedOutputs` to authorize publication. The command renders in memory and
validates the PDF and all generated destinations before writing. It refuses
destinations that collide with protected inputs, including the format, active
indexes, and paint resources. Replacement is atomic per file. A later
filesystem write failure can leave earlier replacements in place.

The command captures the open buffers and profile at acceptance. Later edits
leave that snapshot intact. If the profile is replaced, disabled, or reloaded
before publication begins, the command returns `ContentModified` (`-32801`).
Cancellation before publication also preserves the previous output. Roots
outside the configured profile use the article compiler.

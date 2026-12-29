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

The diagnostic worker loads and checks the native format once per profile
revision. It caches the decoded format or the load error. Each explicit
PDF command loads the format again and uses it for all passes of that export.
Resending settings creates a new profile revision. A watched-file
notification for the configured format or an active tree's `ls-R` also creates
a revision. Other watched files trigger fresh diagnostics with the same
format. Send these notifications or resend settings after external changes.
After changing initialization sources, rebuild and reload the snapshot.
To reuse a profile 2 snapshot, follow the
[upgrade instructions](NATIVE-FORMAT.md#reuse-a-profile-2-snapshot) and point
the LSP settings at the upgraded file.
The loader checks the native envelope, execution profiles, integrity, and decoder limits.
See [NATIVE-FORMAT.md](NATIVE-FORMAT.md).

There is one profile per LSP process. Sending `sourceDiagnostics: null` disables
it and releases the cached diagnostic context after active jobs return. Rejected
settings leave the previous profile active and send `window/logMessage`.
Superseded document generations cannot publish diagnostics or completion events.
The worker checks for superseded generations during TeX execution and stops
stale jobs at [token checkpoints](EDITOR.md#compiler-diagnostics).
Automatic diagnostics use `maxTokens`, an integer from 1 through 32,000,000.
The default is 2,000,000 tokens. [PDF commands](#compile-a-source-pdf) use
the same budget unless you set `maxPdfTokens`. If TeX exhausts the budget,
the error names the setting for that operation, its effective value and
the largest allowed value.

Profiles permit at most 64 include directories, 16 search trees, 256 output
grants, and 64 KiB of path and binding strings. Each string has a 4096-byte
limit. Native decode, source, expansion, page and provider limits remain in
force.

## Chapter warnings and errors

When a chapter produces a warning or error, the editor marks the
`\input` command in the root. Follow the link in `relatedInformation`
to the chapter's UTF-16 range.
If one open buffer supplied that text, the link uses its exact `didOpen`
URI, including symlinks and percent escapes. After you close the buffer,
diagnostics refer to the file on disk again.

If two buffers show the same file with identical text, the warning stays
visible at the root and Latech omits the ambiguous links. If their text
differs, Latech reports the conflict. These rules apply to automatic
source diagnostics. Explicit PDF exports keep their own diagnostics.

## Compiler warning limits

Automatic reports retain up to 64 compiler warnings and eight
related locations per diagnostic. If more warnings remain, the server adds
an omission notice. The server reports any fatal error even when the
warnings fill the quota.

Automatic diagnostics skip TeX input boundaries. They also skip LaTeX
release and class announcements and the initial missing root AUX notice
when the execution trace identifies the corresponding code in the saved
format. Other messages, including user writes, package warnings and
undefined references, still count toward the warning limit.
`omittedDiagnostics` counts only warnings beyond that limit.
`logMessageCount` counts the engine's separate log entries.
The [PDF command](#compile-a-source-pdf) still includes progress messages
in its `warnings` and `logMessages` arrays.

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
  "logMessageCount": 35,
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
If the command reports `TeX token budget exceeded`, you can raise its limit
without increasing the work on every edit. For example, add
`"maxPdfTokens": 32000000` to `sourceDiagnostics` to allow 32 million tokens
per TeX pass during export of the configured root. Automatic diagnostics can
still report a budget error when the export succeeds.

For native PDF export, include the indexed trees containing `pdftex.map`
and the font files in `texmfTrees`. In a standard TeX Live installation,
these are usually `texmf-var` and `texmf-dist`. The indexes also supply
encodings, [virtual fonts and their local metrics](SOURCE-PDF.md#tex-virtual-fonts).
Set overrides in the same `sourceDiagnostics` object. The
[command result](EDITOR.md) lists the files read in `binarySources`.

| Setting | Value |
| --- | --- |
| `maxPdfTokens` | Optional integer from 1 through 160,000,000. Defaults to `maxTokens`. All other resource limits still apply. |
| `maxPdfPasses` | Optional integer from 1 through 16. The default is one pass. Higher values enable [automatic reruns and native BibTeX](#export-the-research-paper). |
| `fontMap` | Object mapping a TeX font name, metric path, or `@<id>` to a Type1 PFB. |
| `encodings` | Optional object mapping the same font keys to explicit Type1 encoding files. |
| `unicodeMap` | Optional object mapping the same font keys to [UTF-8 glyph lists](SOURCE-PDF.md#font-bindings-and-text). Each line maps a glyph name to Unicode, for example `uniondisplay;22C3`. |
| `backend` | `native` by default, or [`dvips`](#export-with-dvips) for supported PostScript specials. |
| `psHeaders` | With `dvips`, map header names such as `tex.pro` to explicit local files. |
| `eps` | With `dvips`, map exact `PSfile` names to local EPS files. |
| `paper` | Optional dimensions and driver offsets in TeX scaled points, with the keys `widthSp`, `heightSp`, `offsetXSp`, and `offsetYSp`. |

Each map accepts up to 256 bindings. Resource paths can be absolute local
paths, local file URIs, or filenames resolved through the job's input search
order. Automatic diagnostics execute TeX, including bounding-box reads.
Only explicit compilation resolves the resources needed to paint the pages.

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

### Export the research paper

Open [main.tex](../examples/research-paper/main.tex) and use its document URI
as `rootUri` in the [source profile](#source-kernel-diagnostics-and-pdf-compilation).
Keep the saved format and both TeX Live trees. Add these settings to
`sourceDiagnostics` and run `latech.compile` once.

```json
{
  "managedOutputs": ["main.aux", "main.out"],
  "maxPdfTokens": 32000000,
  "maxPdfPasses": 6
}
```

With `maxPdfPasses` above one, the command feeds generated files back into
TeX in memory until they stop changing. When the AUX requests BibTeX,
Latech first looks for a supplied BBL in open buffers and on disk. If none
exists, it runs native BibTeX against the selected databases and style,
including unsaved edits.
The generated BBL stays in memory. To use an edited database when you
already have a BBL, move the BBL aside and close its buffer before exporting.
This mode does not run Biber.

For native PDF exports with multiple passes, Latech can save TeX state
near `\begin{document}` on the first pass. Before each rerun, it checks
the preamble's input requests against the new files, including the staged
AUX and BBL. If a lookup changes or TeX cannot save the state, Latech runs
the full source again. Resuming counts the tokens already spent on the
preamble toward that pass's limit. The saved state expires with the command.
See [export timings and memory use](PERFORMANCE.md#lsp-pdf-exports-on-2026-12-29).

Only the final pass is rendered and published. If the files still change
at the pass limit, or if TeX or BibTeX reports an error, the command leaves
previous outputs intact. Each pass gets the full `maxPdfTokens` budget.
Automatic diagnostics still run once with `maxTokens`.

To check the paper on each edit, also set `"maxTokens": 32000000` in
`sourceDiagnostics`. With the 2025-11-01 LaTeX kernel, a fresh copy reached
two pages at this setting and exhausted the budget at 16,000,000 tokens.
A higher budget allows more work per edit. The single diagnostic pass
does not run BibTeX or resolve references through reruns.

With the 2025-11-01 LaTeX kernel on Linux, a clean export of the paper
needed three passes. Its two-page PDF matched both `latech build` and
`latech source-pdf --bibtex` byte for byte, including all seven links.
The AUX and OUT files also matched `source-pdf`.

### Export with dvips

For a document that uses `\usepackage[dvips]{graphicx}`, set `\pdfoutput=0`
before `\documentclass` if the saved format defaults to PDF output. Keep
the same `latech.compile` request and PDF destination. Latech renders the
[supported specials](SOURCE-PDF.md#explicit-dvips-resources-and-native-procedure-transport)
in process.

To include `signal.eps` with `\includegraphics{signal.eps}`, add these
fields to the existing `sourceDiagnostics` profile.

```json
{
  "backend": "dvips",
  "eps": { "signal.eps": "signal.eps" }
}
```

Grant the same file that TeX reads for its bounding box. The command
looks up the dvips font map, font programs and headers such as `tex.pro`
and `special.pro` in the indexed trees. An explicit `psHeaders` mapping
overrides the indexed header. A bare `PSfile` special can also use a
program generated by the current job when its destination appears in
`managedOutputs`. Each PostScript resource is limited to 4 MiB and the
job can load up to 16 MiB in total.

# Editor server

`latech-lsp` is a stdio Language Server Protocol (LSP) server for LaTeX source. It
uses the core crate's recoverable raw-source syntax tree for editing features and
the separate, category-aware compiler for compile diagnostics. The editor view is
useful while a buffer is incomplete; it does not prove that the buffer compiles.

For automatic execution diagnostics with an explicitly saved source kernel, see
[LSP-SOURCE.md](LSP-SOURCE.md). That optional profile executes one selected root
with fresh job inputs and grants, retaining a worker-local decoded format.

Build it with `blood build --dev latech.lsp.main -o target/debug/latech-lsp`.
Configure your editor to
start `C:/path/to/latech/target/debug/latech-lsp.exe` on Windows, or the absolute
path to `target/debug/latech-lsp` on Unix, with no arguments. The process speaks
framed LSP JSON-RPC on stdin/stdout and writes logs to stderr. For example, in
an existing Neovim 0.11+ configuration on this Windows checkout:

```lua
vim.lsp.config('latech', {
  cmd = { 'C:/path/to/latech/target/debug/latech-lsp.exe' },
  filetypes = { 'tex', 'plaintex' },
})
vim.lsp.enable('latech')
```

The server advertises UTF-16 positions and incremental text synchronization
(`textDocumentSync.change = 2`) with open/close notifications. Changes within one
`didChange` batch apply in order. A stale version or invalid range rejects the
entire batch and leaves the prior buffer intact; the server logs rejected ranges
to stderr. A client can recover by sending a newer full-text replacement. Closing
a document clears its diagnostics and removes it from the server's open-buffer
index.

Local Blood packages implement the server's protocol, JSON codec, and stdio transport. Open
buffers are limited to 128 documents, 32 MiB per document, and 64 MiB total text.
An over-limit open or edit is logged to stderr and preserves the prior buffer
and version. Automatic analysis retains at most one pending snapshot per URI,
with a 64 MiB quota on unique shared text. Superseded and closed snapshots release
their reservations. If that queue is full, the raw diagnostics still publish;
the server logs that compiler analysis is deferred until another edit or an
explicit compile command.

Incoming and outgoing queues each admit at most eight frames and 64 MiB of JSON
body bytes. A frame body is limited to 64 MiB; decoded and emitted JSON also have
depth and node limits. Oversized responses return `RequestFailed` (`-32803`),
including after a successful PDF publication; a response-encoding failure does
not undo files already published. Diagnostic admission failures are logged to
stderr. Serialization and queue-space waits occur outside document-generation
and command-state locks. After waiting, compiler publication rechecks the current
generation atomically with queue admission. A single writer preserves admitted
frame order. Queue accounting excludes an in-flight reader/writer item and active
worker snapshots; it is not a measurement of process memory.

The native envelope decoder requires JSON-RPC `2.0`, structured parameters when
present, and signed 32-bit integer or string request IDs. Explicit null parameters
are accepted for existing clients. Numeric `-0` is canonicalized to ID `0`;
numeric and string IDs remain distinct. Duplicate object fields use their last
value. Recoverable invalid requests receive an error; invalid notifications and
malformed client responses do not receive replies. An invalid JSON body can be
followed by another valid frame, while invalid framing ends the connection.

| LSP feature | Current behavior |
| --- | --- |
| Diagnostics | Immediate raw syntax/lint diagnostics; a later compiler error for candidate article documents. Compiler trace notes appear as `relatedInformation`. |
| Hover and completion | Built-in and shared math command descriptions, document macro references, and local/imported definitions; command, environment, and label name completion. Custom macros and environments require a prior definition. Imports must be visible in every known inclusion order. Completion is suppressed inside comments and verbatim regions. |
| Definition, references, prepare rename, rename | Best-effort macros, labels, and environments across literal connected dependencies, plus input/package filename navigation. Rename returns versioned edits for open files and unversioned edits for unopened files. [Input aliases](#input-aliases-and-rename) can prevent a macro rename. |
| Document links | Filename ranges link directly to resolved local inputs, classes, and packages. |
| Document and workspace symbols | Sections, [Beamer frame titles](#beamer-frame-titles), macro and environment definitions, and labels. [Workspace search](#workspace-symbols) also finds citation keys in open buffers and local workspace files. |
| Selection and folding ranges | Raw syntax nesting and multiline regions; section folds end before the next heading of the same or higher level. Selection chains are capped at 64 nested ranges plus the document root. |
| Semantic tokens | Full and delta UTF-16 results for raw-source commands, comments, operators, and parameters. |
| Citation keys | Completion, definition, and references for literal citations, bibliography resources, and inline bibliography items. |
| Code actions | Quick fixes for unmatched braces, brackets, environment endings, and misplaced package loads. |
| `latech.compile` | Explicit PDF generation from captured open buffers on a bounded FIFO worker, to a caller-specified absolute output path. |

Semantic token deltas edit the previous result's encoded integer array. The
server sends full tokens when the previous result ID is unavailable. The cache
holds up to 64 results and up to 8 MiB of token data across documents. Full
replies near the JSON node limit omit the result ID.

## Command suggestions

Type a backslash to [list commands in scope](PERFORMANCE.md#command-completion-on-2026-12-29).
Accepting a suggestion replaces the whole command, including letters
after the cursor. A local definition can supply the details for an
existing name. Each name appears once. If more than 2,048 commands
match, the server returns the first 2,048 in sorted order and sets
`isIncomplete` so the client can ask again as you type.

## Document declarations

The editor recognizes the `New`, `Renew`, `Provide`, and `Declare` forms of
`DocumentCommand`, `ExpandableDocumentCommand`, and `DocumentEnvironment`.
On the last line, go to definition on `\shade` or either `notice` to select
the declared name. Hover shows the line and, for an import, the source URI.

```tex
\NewDocumentCommand{\shade}{O{red}m}{#1 #2}
\NewDocumentEnvironment{notice}{}{\begin{quote}}{\end{quote}}
\begin{notice}\shade{Example}\end{notice}
```

Use a literal command name, either bare or in braces, or a braced environment
name. The scanner treats signatures and replacement groups as templates, so
the `\begin` and `\end` in separate groups above do not open or close a source
environment. It does not validate argument specifications or execute declarations.

The scanner also indexes `\DeclareMathOperator` and `\DeclareMathOperator*`
with a literal command and a complete braced label. For example, declaring
`\DeclareMathOperator*{\argmax}{arg\,max}` makes `\argmax` available for
completion, navigation and rename. The label is a delayed template. If
another definition could change a reference when that template runs, the
server declines the rename. Reserved operator names and names beginning
with lowercase `end` are also excluded.

A `Provide` declaration leaves an earlier visible local definition in place.
Rename refuses `Renew` declarations and repeated definitions in one scope.
It also checks for name collisions with known commands, including the control
sequences associated with an environment, such as `\notice` and `\endnotice`.

## Cancelling document requests

Document symbols, folding ranges, selection ranges and full or delta semantic
tokens share a worker with room for eight requests, including the running
request. The server replies with `RequestFailed` (`-32803`) when all slots
are in use. Send `$/cancelRequest` with the original ID to release a slot.
Wait for `RequestCancelled` (`-32800`) or the original reply before reusing
the ID.

An edit, close or reload invalidates the document revision. A pending
result for that revision returns `ContentModified` (`-32801`), even if
the client reopened the file with the same version number. The worker
rechecks the revision and request at each attempt to queue a reply.
Cancellation cannot retract an admitted reply. The main thread still
applies edits and can refresh the project index before queuing a request.

For `textDocument/documentSymbol` on documents up to 8 KiB, the server
copies declaration kinds and source spans from the current parse. The
worker builds the outline from that snapshot and checks cancellation
between declarations. Larger documents and incomplete snapshots use
the worker's normal parsing path. Both paths use the same revision and
output limits.

Document workers also check cancellation while comparing cached semantic-token
layouts, refreshing token spans across edited text, encoding changed token runs,
stepping across long line-index gaps, and constructing symbol, folding and
selection replies. A cancelled or superseded build returns no partial frame;
previous semantic-token results stay valid. Cancellation remains cooperative.
A synchronous main-loop project request, a blocking filesystem or transport
call, an in-progress raw disk parse, a TeX parser or primitive call, response
serialization once it starts, and PDF layout, painting or rendering already in
progress are not interrupted mid-call.

## Beamer frame titles

The document outline and workspace search show literal frame titles.
In [the charging slides](../examples/charging-slides/main.tex), search
for “time constant” to jump to the first titled frame.
The frame folds once, from its opening command to its closing command.

```tex
\begin{frame}[label=charging]
  {One time constant}
  The capacitor reaches about 63 percent of its final voltage.
\end{frame}
\begin{frame}
  \frametitle[Timescale]{What sets the timescale?}
  The resistance and capacitance determine the time constant.
\end{frame}
```

A single line break or a comment can precede the title. A blank line
starts a paragraph, so a group after it stays in the body. For
`\frametitle`, put the command directly in the frame. The editor uses
the long title and selects just its text. It skips subtitles and titles
that require expanding commands or parsing nested groups. An unfinished
frame option cannot turn text after `\end{frame}` into a slide title.

Frames inside a template definition, its default arguments, or code
passed to `\addtobeamertemplate` stay out of the outline. For a named
choice such as `\setbeamertemplate{footline}[frame number]`, the next
group can contain a live slide. The editor uses earlier literal template
definitions in the same file to skip any arguments the choice takes.
It does not run templates or load definitions from a theme.

## Workspace symbols

`workspace/symbol` searches open buffers and the local folders supplied in
`initialize.workspaceFolders`. If that field is absent or null, the server uses
`rootUri`. An empty array selects no folders. The server accepts
`workspace/didChangeWorkspaceFolders` additions and removals. With no folders,
search still covers open documents, including unsaved ones.

Search includes UTF-8 `.tex`, `.ltx`, `.sty`, `.cls`, and `.bib` files.
It finds literal `\bibitem` and database entry keys. A match does not establish
that a document loads the file or can resolve the symbol. Citation navigation
and rename still use their own project scopes.

Queries match substrings after Unicode lowercasing. An empty query matches all
names. Results include the file URI and UTF-16 range and sort by lowercased
name, URI, then source position. The server returns at most 256 matches.
It sends a `window/logMessage` warning before a truncated or incomplete result.
For example, an unreadable file can leave a search incomplete even when the
query returns no matches.

Each search captures the current folders and open buffers. A worker checks
disk contents before answering, including on the first request. It reuses
symbols and ranges for unchanged text. Newly created, edited, and deleted
files appear on the next search even without watched-file notifications.
An open buffer replaces its disk copy and keeps the editor's URI. Closing it
restores the disk version if the file still belongs to the workspace.

Discovery skips symbolic links, Windows reparse points, and the `.git`, `.hg`,
`.svn`, `node_modules`, and `target` subdirectories. The server remembers up to
256 folders and searches the first 32 local paths in sorted order. It processes
every folder removal. If the client exceeds the storage limit, searches keep
the incomplete warning until the session ends. These limits apply per search.

| Resource | Limit |
| --- | --- |
| Workspace folders and traversal | 32 roots, 32 directory levels below each root, 16,384 directory entries in total |
| Closed files | 1,024 files, 1 MiB per file, 16 MiB in total |
| Raw TeX parsing on disk | 262,144 lexer tokens per file, 16 MiB of grouped text counting each enclosing brace group |
| Symbols | 8,192 declarations per file, 65,536 symbols and 16 MiB of names in total |
| Strings | 4,096 UTF-8 bytes per query or name, 8,192 bytes per URI |

The worker accepts three outstanding searches. A full queue returns
`RequestFailed` (`-32803`). Send `$/cancelRequest` with the original numeric
or string ID to cancel a queued or running search. The server frees the slot
and replies with `RequestCancelled` (`-32800`) without waiting for the worker.
Wait for the reply before reusing the ID.

Cancellation can still take effect while the first output frame waits for
queue space. Once the queue accepts the warning or, for searches without a
warning, the result, the server finishes that reply and ignores a late cancel.
Shutdown cancels outstanding searches that have yet to publish and queues
their cancellation replies before its own response.

The worker checks for cancellation between directory entries and files,
during the disk token limit check, while building symbol ranges, and while
matching names. A filesystem call, a parser call or a sort already in progress
can delay the next search. The request loop still captures open declarations
before it can process the next notification. A client that stops reading
can delay all replies.

## Configure raw-source warnings

Each rule defaults to `warning`. Use `off` to hide the warning or `error` to
make it fail `latech check`. These settings leave syntax errors, syntax fixes,
citation diagnostics, and compiler messages unchanged.

| Code | Warning |
| --- | --- |
| `L0003` | A category change makes later source structure approximate. |
| `L0010` | A label has multiple definitions. |
| `L0011` | A reference has no known label. |
| `L0012` | A scope repeats a command name with `\newcommand`, `\NewDocumentCommand`, `\NewExpandableDocumentCommand`, or either `\DeclareMathOperator` form. Definitions in mutually exclusive raw conditional branches, including balanced conditionals inside a delayed macro or environment body, local conditional aliases and helper switches, or in different `\IncludeInRelease` blocks of the same module are not duplicates. A `\WithSuffix` definition names a distinct literal suffix variant. |
| `L0015` | A package command appears outside the preamble. |
| `L0016` | A later load requests a new option for a package that rejects it. |
| `L0017` | The document explicitly loads `biblatex` and an incompatible package. |

Use one `--lint CODE=LEVEL` per override. The last setting for each code wins.
Unknown codes, fixed error codes, and invalid levels fail the command.

```sh
latech check chapter.tex --lint L0011=off --lint L0010=error
```

The CLI checks the named file. To resolve `L0011`, it follows literal braced
`\input` and `\include` paths under the directory containing that file. It tries up to
128 inputs, 32 levels deep and 8 MiB of included text. It follows source order
and stops at uncertain bindings, conditional code or unavailable inputs.
Labels found before that point still resolve references. Wasm
analyzes a single buffer. The language server also checks connected files.
To apply the same overrides to all open buffers, send this notification.

```json
{
  "jsonrpc": "2.0",
  "method": "workspace/didChangeConfiguration",
  "params": {
    "settings": { "latech": { "lint": { "L0011": "off", "L0010": "error" } } }
  }
}
```

The server replaces the full `lint` object and republishes diagnostics for
unsaved buffers when the policy changes. Send `"lint": {}` or `"lint": null`
to restore defaults. Omitting `lint` preserves the active settings. If any
entry is invalid, the server logs the error with `window/logMessage` and keeps
the previous lint settings.

In `@latech/math`, pass `engine.analyze(source, { lint: { L0011: "off", L0010: "error" } })`.
Each call starts with the defaults.

## Package warnings

The CLI, language server, and Wasm check one buffer at a time. These rules
recognize `article`, `book`, `letter`, and `report`. They follow direct,
literal declarations and stop at unfamiliar commands, including conditionals
and macro definitions. They skip nested groups and verbatim text. The raw
parser does not execute classes, expand aliases, or infer implicit loads.

- `L0015` flags the first `\usepackage` before `\documentclass`.
  `\RequirePackage` can precede the class. In the document body, this rule
  flags `\usepackage`, `\RequirePackage`, `\RequirePackageWithOptions`, and
  `\PassOptionsToPackage`.
  The language server can move one standalone `\usepackage` or
  `\RequirePackage` line just before `\begin{document}`. The fix preserves
  indentation, simple options, and the original line ending. It requires a
  complete document with only a class declaration in the preamble and plain
  text before a misplaced load in the body. It skips package lists, trailing
  comments, and version arguments. Disabling `L0015` hides this fix.
- `L0016` compares simple, comma-separated options for `amsmath`, `color`,
  `geometry`, `graphics`, `graphicx`, `hyperref`, `inputenc`, and `natbib`.
  For example, `\usepackage{graphicx}\usepackage[draft]{graphicx}`
  triggers a warning on the second `graphicx`. Put `draft` on the first
  load. A repeated subset of the original options is valid. The check skips
  packages with forwarded options and stops comparing after an unknown
  package, a pre-class load, or complex options. Packages such as `xcolor`
  can process new options on reload.
- `L0017` flags `biblatex` with `amsrefs`, `backref`, `bibtopic`, `bibunits`,
  `chapterbib`, `cite`, `multibib`, or `natbib`, in either order. The
  `natbib=true` option of `biblatex` alone does not trigger this warning.

## Citation keys

Open a root document to establish its directed bibliography scope. Literal
inputs contribute citation calls, bibliography filenames, and inline
`\bibitem` keys. A shared input can belong to multiple roots. Its definition
request returns a target when those roots agree on the same entry.
The configured source diagnostics root contributes its TeX include paths and
indexes, including when its text is on disk and only a child buffer is open.

The server uses the BibTeX job directory first, then explicit search directories,
then explicit TeX Live indexes. For additional search paths, send
`workspace/didChangeConfiguration` with
`settings.latech.bibliography.includeDirectories` and
`settings.latech.bibliography.texmfTrees` as arrays of absolute directories.
`\bibliography` accepts the implicit `.bib` suffix.
`\addbibresource` uses its literal local filename. Only supported literal
resource options participate in the editor index.

Open database buffers override matching disk files. Closing a buffer restores
disk selection. Watched-file updates refresh changed database snapshots.
Classic BibTeX lookup uses ASCII case folding and reports unique spelling
differences. Inline and BibLaTeX keys use their exact spelling. Ambiguous keys
report related definitions. Missing-key warnings require a complete scope.

Command completion includes citation and reference commands. A comma in a
multi-key reference triggers completion for the next key. Citation suggestions
include literal title, author and year when available and skip keys already
present in the list. An unfinished key can be completed without replacing
the prose that follows.

Hover over a unique citation key to see the literal title, authors, year or date
and source from the current bibliography snapshot. Unsaved fields update the
preview. A repeated field, a macro value or a concatenated expression is omitted.
Inline `\bibitem` entries show the source location.

## Compiler diagnostics

Raw diagnostics are published on each accepted open/change. A cached raw-source
hint recognizes a complete literal top-level `\documentclass` (including optional
arguments) followed by a direct `document` environment. Spaces and comments may
separate commands from their arguments, so `\begin {document}` and a comment
before `{document}` receive the same compiler check as `\begin{document}`.
Comments, verbatim text, nested arguments and macro-definition bodies do not
establish a document root. Conditional-only and macro-generated document starts
remain outside this conservative hint; use explicit `latech.compile` for them.
This hint assumes ordinary source categories and does not execute macros.
For a candidate, the server queues a category-aware compiler check after 150 ms
without another edit to that URI.
Only the newest generation may publish diagnostics. The server reports
compiler errors as `C0001` and nonfatal class and package messages as
`C0002`. For an error in an included file, it marks the input command
in the root and attaches the child location as related information.
The article compiler uses the physical child URI. With a configured
[source profile](LSP-SOURCE.md#chapter-warnings-and-errors), automatic
diagnostics link to the open chapter if a single buffer supplies its text.
Both compiler checks and explicit PDF exports read unsaved changes.

Class/package navigation follows literal `\documentclass`, `\LoadClass`,
`\LoadClassWithOptions`, `\usepackage`, `\RequirePackage`, and
`\RequirePackageWithOptions` dependencies. Balanced option/date arguments are
skipped as arguments rather than mistaken for project edges. Embedded kernel/class
sources have virtual `latech:` URIs in related locations. Explicit PDF results
include a `warnings` array with physical paths and file-local ranges.

Document links use the same project graph as filename navigation, with a separate
UTF-16 range for each filename in a package list. They also cover literal
`\input` and `\include` arguments. Open buffers take precedence over disk files.
Embedded resources, dynamic filenames, and unresolved paths are omitted.

Edits, closes, and watched-file notifications refresh connected article roots.
The diagnostic worker checks the document generation during TeX execution.
When an edit supersedes a check or the document closes, the worker stops at
the next token checkpoint and discards the result. A separate worker runs
explicit PDF commands in acceptance order. Both workers leave the request
loop available for editing and navigation.

To build a PDF from the editor's current in-memory text, first open the source
document in the LSP session, then send this exact JSON-RPC request (the output
directory must already exist):

```json
{
  "jsonrpc": "2.0",
  "id": 7,
  "method": "workspace/executeCommand",
  "params": {
    "command": "latech.compile",
    "arguments": [
      {
        "uri": "file:///C:/path/to/latech/examples/article.tex",
        "output": "file:///C:/path/to/latech/target/article.pdf"
      }
    ]
  }
}
```

`output` can also be an absolute local filesystem path. It is required; there
is no implicit PDF destination. On success the response has `uri` (output file
URI), `sourceUri`, `sourceVersion`, `pages`, and `bytes`. The server compiles and renders the
complete PDF in memory before writing the output file. It rejects a missing
open source, a relative or invalid output path, and an output path referring to
any input dependency (`InvalidParams`, JSON-RPC code `-32602`). Compile, render, and write
failures return `InternalError` (`-32603`); compile/render failures make no output
write. Native output uses a complete sibling temporary file before replacement.
Immediate TeX text output is also returned as generated-file metadata and
published by this explicit command after destination validation. All destinations
are checked before any write; replacement is atomic per file, and a later I/O
failure can leave earlier replacements in place. Debounced diagnostic compilation
does not publish staged files. Token-list assignments to `everyeof`/`everyjob`
are raw editor templates rather than immediately executed source structure.
There is no automatic PDF preview or watcher process; the server accepts client
`workspace/didChangeWatchedFiles` notifications.

The root configured in a [source profile](LSP-SOURCE.md#compile-a-source-pdf)
uses that profile's saved format. For native PDF export, include both the
TeX Live tree containing `fonts/map/pdftex/.../pdftex.map` and the tree
containing the font programs in `texmfTrees`. These are usually `texmf-var`
and `texmf-dist`. The command resolves fonts through the same
[font bindings](SOURCE-PDF.md#font-bindings-and-text) as the CLI.
Explicit `fontMap`, `encodings` and `unicodeMap` entries take precedence.
The result lists the loaded resources in `binarySources`. A missing required
resource fails the command before publication. Automatic diagnostics skip
font painting. Jobs with `\pdfoutput=0` can use the
[dvips backend for EPS and PostScript specials](LSP-SOURCE.md#export-with-dvips).

Changing, disabling, or reloading the profile before publication returns `-32801`
(`ContentModified`). An ordinary edit keeps the accepted command's buffer
snapshot.

An accepted explicit command captures the root buffer's text/version and all
current file-buffer overlays using shared immutable text. Later edits and closes
do not change that command's source. A subsequent command captures its own state;
disk-only inputs are read when its worker executes. `sourceVersion` identifies
the captured root revision. Cancel an unwanted request explicitly rather than
assuming a later edit cancels it.

Send `$/cancelRequest` with the original numeric or string `id` to cancel a
queued or running explicit command. If the server accepts cancellation before
publication, it replies once with `RequestCancelled` (`-32800`) and preserves
the previous PDF and auxiliary files. The reply does not wait for the command
worker or earlier jobs. Once publication begins, the server ignores a late
cancellation and reports the publication outcome. See the
[LSP cancellation contract](https://github.com/microsoft/language-server-protocol/blob/gh-pages/_specifications/lsp/3.17/specification.md#cancellation-support-).

Cancelling a queued command frees its slot and snapshot bytes immediately.
A cancelled running command keeps its slot and bytes until the worker drops
the snapshot. A file read, format load, layout or render already in progress
can delay the next command.

Both workers check for interruption as TeX consumes tokens, including during
macro expansion. The first token triggers a check. Subsequent checks run at
1,024-token intervals. A stream read can count a whole batch of tokens
before the next check. During native source paragraph layout, the solver
also checks each batch of 1,024 prefix widths and up to 1,024 candidate
line breaks. It stops before attempting another layout pass on cancellation.
The command worker also checks between setup, compilation, validation,
rendering and publication.

The command queue admits at most eight outstanding jobs. Each captured snapshot
has a 16 MiB text quota; outstanding snapshots together have a 64 MiB quota,
counting each job's captured text even when immutable storage is shared. Limit
failures return `RequestFailed` (`-32803`) without publishing files. Invalid
arguments remain `InvalidParams`; one `{uri, output}` argument is required.
Numeric and string request IDs remain distinct. An ID already assigned to an
active command is rejected. Clients must wait for its response before reusing it.

Shutdown stops command acceptance and suppresses pending diagnostic results.
The server cancels workspace searches and PDF commands that have yet to begin
publication. It queues their cancellation replies before the shutdown response.
Requests after the shutdown response receive `InvalidRequest`. On `exit`, the server waits
up to 250 ms for a cancelled search worker. It drains any search reply already
committed by a warning and joins the compiler and command workers.
An exit without shutdown reports failure after the same cleanup. A current
operation between cancellation checks can delay final process exit.
Both `shutdown` and `exit` accept absent or null parameters. A malformed shutdown
does not stop the server, and an exit notification with other parameters is
ignored. A normal handshake completes while the client keeps stdin open. On
failure, application workers stop and transport queues wake; threads blocked in
external input/output are detached because standard blocking IO cannot be
cancelled portably. A normal drain can still wait for a peer that stops reading.

Project refresh reuses raw dependency and declaration analysis for identical
immutable source text. A single accepted edit to one open buffer also reuses the
document's dependency edges, literal dependency spans and declaration indexes
when the syntax snapshot proves token, node and symbol identity, every changed
token is ordinary text, dependency spellings and document analysis flags are
unchanged, and cached disk metadata still validates every dependency path and
settled stamp. Full replacements, command, brace or argument edits, raw-operand
commands, dependency spelling changes, several edited open revisions and any
filesystem change fall back to a fresh traversal. Refresh still rereads
closed-file contents and newly created dependencies even without watcher
notifications when that fallback runs. Cache entries are pruned to the current
bounded project traversal. Cursor queries use the document's cached line index
while retaining strict UTF-16 column validation.

The raw editor scanner assumes ordinary LaTeX character categories and warns
where category-changing commands may make later structure approximate. It does
not execute macros, load packages, or reproduce the compiler's dynamic TeX
tokenization. Category-dependent syntax, including changed `$`, `%`, brace,
escape or active-character codes and expl3 or `\makeatletter` naming rules,
remains outside this scanner; recognized category-changing commands keep their
`L0003` approximation warning, and none of these forms is treated as fully
supported source structure. Literal declaration and reference symbols may
extend a control word through contiguous `@`, `_`, and `:` suffix characters,
or a `\@`, `\_`, or `\:` prefix, so distinct package or expl3 names do not
collapse to one short prefix. This symbol extent does not change token
categories or the approximation warning, and constructed declaration targets
such as `\newcommand\csname...` and expl3 expansion or constructed-name forms
(`\cs:w`, `\exp_not:c`, `\exp_after:wN`) remain templates rather than
literal definitions. Duplicate-command warnings distinguish definitions in
different branches of a raw conditional when its structure is balanced,
including literal `\if...\else...\fi` and `\ifcase...\or...\fi` forms,
`\newif` and
`\let` declarations (including braced and wrapper `\newif` forms, extended
alias names, and aliases of another conditional),
`\define@boolkey`, `\DeclareBoolOption` with a literal `\SetupKeyvalOptions`
prefix, `\FamilyBoolKey`, literal `\def`, LaTeX declaration, and expl3 helper
definitions whose replacement leaves a conditional opener active,
`\csname if...\endcsname`, literal `\csname fi\endcsname`,
`\csname else\endcsname`, and `\csname or\endcsname` conditional
delimiters, `\expandafter`-prefixed conditionals,
`\csname...\endcsname` conditional operands, and `\loop...\repeat` loops.
First test or name arguments of non-conditional `\ifthenelse` and `\ifundef`
forms, and conditional names declared through `\@ifdefinable`, are not live
branches. A literal `\WithSuffix` prefix distinguishes its literal suffix
variant from the base command and other suffix tokens; repeated identical
suffix variants still warn. Adjacent sibling `\ifnum` equality tests of the
same control sequence against different literal integers, and sibling `\ifx`
tests of the same control sequence against probes with different literal
definitions at that point (including probes updated by literal definitions
between tests), treat their true branches as mutually exclusive. The subject
must stay lexically unchanged between tests and in an earlier true branch;
else branches, repeated or canonicalized-equal keys, complex probe bodies,
non-adjacent tests, and non-equality comparisons keep the conservative
warning. In a top-level `\if...\fi` conditional, a branch
that reaches a literal `\endinput` (including `\expandafter`-prefixed forms)
ends input, so source after `\fi` belongs to the alternate path and does not
collide with definitions in the ended branch. Nested or brace-wrapped
`\endinput`, or `\endinput` in both branches, keeps the conservative warning.
A two-argument `\ifpdftex{...}{...}` macro, unknown conditionals followed by a
brace or bracket argument, a bare conditional token directly before a closing
brace in a template argument, and comment-carried conditional tokens in a raw
file stay outside block-conditioning recovery. A balanced fallback recognizes
other unknown `\if...` conditionals conservatively; unbalanced conditional
structure keeps the warnings. etoolbox computed-name definitions such as
`\csdef` keep parameter text and replacement bodies as templates, and expl3
variable declarations or alias commands such as `\tl_new:N` and
`\cs_new_eq:NN` do not hide a following definition. Delayed macro,
environment, and other protected body spans track
their own balanced raw conditionals for duplicate-command suppression without
exposing those branches to surrounding source; branches from an outer body do
not leak into a nested protected body, and malformed, unknown, or opaque
conditionals inside a body keep the conservative warnings. Balanced
`\IncludeInRelease` blocks with the same literal module name are
version-gated alternatives for one module, so definitions in different blocks
of that module are not duplicates; blocks with different or unparseable module
names stay independent, and repeated definitions within one block still warn.
Module arguments are read from source, so edits to a module refresh duplicate
analysis. No condition is evaluated.
Definitions, references, completion, symbols, folds, and quick
fixes are therefore best-effort source analysis. Delayed macro bodies,
parameter text, read/unexpanded operands, token-string arguments, and common
declaration templates remain source text rather than live environment, math,
or optional argument structure.
Environment and math delimiters do not match across brace-group boundaries: an
unmatched `\begin`, `\end`, math opener, or math closer inside a closed brace
group is recovered as deferred template text without a structural error, while
balanced structure inside arguments stays live, unclosed groups still report
their opening delimiter, and unmatched top-level delimiters keep their
diagnostics. This covers command and key-value templates, including split
environment and math fragments passed across arguments.

The scanner treats code inside `verbatim`, `verbatim*`, `Verbatim`, `lstlisting`,
`minted`, `comment`, `filecontents`, and `filecontents*` as literal text. Braces,
math delimiters, labels, and citations in these bodies have no effect on the
surrounding TeX.

After `\newminted{python}{linenos}`, the scanner treats `pythoncode` and
`pythoncode*` blocks in that file as literal text. With an explicit name,
`\newminted[snippet]{python}{}` declares `snippet` and `snippet*` instead.
The language and optional name can contain letters, digits, `-`, `_`, `+`,
`.`, and `:`. The final braced options argument must be complete. An unfinished
block reports a missing `\end` for the exact environment name.

The scanner activates custom names from `\DefineVerbatimEnvironment`,
`\lstnewenvironment`, `\lstdefinenewenvironment`, and `\newminted` in source
order. Examples in comments, verbatim bodies, and protected templates do
not register names. This analysis does not expand names, follow declarations
across files, or evaluate TeX grouping and conditionals.

The scanner treats a balanced, literal URL inside `\url{...}`, `\nolinkurl{...}`,
`\href{...}{text}`, or `\hyperref{...}{category}{name}{text}` as verbatim text.
For example, in `\href[page=2]{https://example.org/a%20b}{\ref{sec}}`,
`%20` stays in the URL and Go to Definition still works on `sec`. A percent
sign after the link starts a comment as usual. The scanner accepts simple
literal options on `\href`, balanced inner braces, and escaped punctuation.
It leaves unfinished arguments, destinations containing macro names, and
commands in protected templates to ordinary source analysis. The bracketed
`\hyperref[key]{text}` form still takes a [label](#label-lists-and-ranges).

Top-level `\endinput` and `\end{document}` end
structural scanning; strict-new definitions after the line containing an
unconditional top-level `\endinput` are excluded from duplicate-command
analysis, while same-line definitions and nested, brace-wrapped, conditional,
or operand uses stay conservative. Unclosed optional brackets are reported only
for recognized optional-argument commands. Accepted change batches update the
line index and raw syntax snapshot incrementally when the edit keeps token
boundaries and node structure; ordinary text edits can also reuse symbols, diagnostics,
citation spans, project dependency edges and declaration indexes. Edits that
introduce or remove commands, braces, delimiters or protected regions, change
raw command operands or alter arguments still rebuild the affected raw parse or
analysis. The debounced compiler check and explicit PDF command execute the
document again rather than resuming TeX state. The scanner identifies protected
commands before it collapses verbatim bodies.

Direct literal `\hbox{...}`, `\vbox{...}`, `\vtop{...}`, `\vcenter{...}`, `\vadjust{...}`,
`\vadjust pre{...}`, `\halign{...}` and `\valign{...}` bodies have independent raw
math-delimiter nests. An
`\insert` body is also recognized after a literal integer or one control-sequence
class operand. Math in these text lists cannot accidentally close an enclosing
formula. This
recognition does not expand aliases, parse computed box dimensions or model
execution modes. Adjustment and insertion completion and hover describe the compiler's
source-list migration behavior.
Visible definitions in the document and its imports take precedence over
built-in command suggestions. Completion and hover cover e-TeX paragraph
shape queries, last-line fitting, penalty arrays, discard lists, direction
controls and the group and conditional inspectors. The structural linter
leaves operand evaluation to execution diagnostics.

Horizontal-alignment completion and hover describe source templates, entry
scopes, row hooks and glue. Vertical-alignment hover describes real vertical
entries, shared heights and the horizontal-mode requirement. Overline hover
describes cramped nuclei, rule metrics and script attachment. Raw structure
recognition remains separate from category-aware compiler execution.
Math choice and centered-vertical-list completion and hover describe real branch
execution and style-dependent conversion. The raw scanner keeps all four choice
bodies as source structure; it does not select or execute a branch.
A bounded project graph follows literal, top-level `\input`, `\include`,
`\usepackage`, and `\RequirePackage` requests. Unopened documents are cached by
contents, current open overlays take precedence, and dependencies are reread on
requests, edits, and watched-file notifications. Filename definitions navigate to
the included document. Limits are 128 files, 8 MiB source, 32 edge depth, and 256
file instances. The graph does not scan directories or discover an unopened root;
open a main article to establish the project context.

### Input aliases and rename

In plain TeX, `\let\saved=\input{defs}\saved{chapter}` reads `chapter.tex`
through the alias. The filename link still points to `defs.tex`. TeX takes
`\input` as the source of the assignment and never reads that file.

For a top-level macro in a multi-file project, the server checks each
root that reaches the declaration and contains a literal `\let` or
`\csname` command in its input tree. If a recognized assignment makes
the read order uncertain, both `prepareRename` and `rename` return
`null`. Definitions, references and filename links still follow the
literal source. Labels and group-local macros keep their usual rename
rules. A second root that shares only an unrelated child does not
inherit the refusal.

The check follows direct assignments through literal inputs. A copy
keeps the meaning it had at assignment time. For example,
`\let\copy=\let` alone permits rename. After `\let\let=\relax`,
`\copy\saved=\input` still consumes `\input`. The server declines
rename if an assignment copies or replaces `\input`, has an unresolved
expanded target or runs out of operands. A child can take the missing
operand from its parent.

The scanner restores local bindings when a group ends. It recognizes
braces, plain TeX `\bgroup` and `\egroup`, `\begingroup` and
`\endgroup`, inline and display math, and `\left` and `\right`.
For example, after `\let\op=\let$x\let\op=\relax$`, `\op` again means
`\let`. The scanner distinguishes math shifts from quoted and escaped
dollars and follows direct copies of group commands. It declines rename
for unmatched groups, nesting beyond 128 groups and unsupported group
boundaries such as `\middle`.

Whitespace can supply a token. A blank line produces `\par`, even
at the start of an input file or after a line ending in a backslash.
A comment consumes its own line ending. The server declines rename
when a blank line interrupts an operand or could execute a rebound
`\par`. It also declines if a quote could consume a space after a
control symbol. In `\noexpand\string\let`, TeX suppresses `\string`
and the assignment still runs.

A backtick can introduce a character code. After `\let\s=\endinput`,
the assignment ``\count255=`\s`` stores 115, the code of `s`.
It never runs `\endinput`. The same backtick in ordinary text
leaves `\s` free to run. The scanner cannot always tell these uses
apart. It declines rename when the next character or single-character
command could change the read order or when the edit could change
the character code. A comment can separate the backtick and its
operand, even across files. The check also applies inside expanded
lists. For example, ``\message{\number`\s}`` prints the character
code. The scanner can decline a safe rename when it encounters a
backtick in a nested `\unexpanded` list.

The check assumes the usual TeX endline character. A backslash at
the end of a physical line names the same control symbol in LF, CRLF
and CR files, including across inputs. Trailing ASCII spaces disappear
before TeX reads that symbol. A tab or a comment after the backslash
can change its meaning. The server keeps the original source positions
for navigation and edits.

TeX applies `\endinput` when it next needs a physical line. Suppose
`pre.tex` contains `\let\stop=\endinput` and `defs.tex` starts with
`A` on line one and `\def\TeX{B}` on line two. In
`\input{pre}\stop\input{defs}\TeX`, TeX reads `A` and resumes the
caller. The server declines to rename `\TeX` because TeX skips the
declaration. If line one opens another file, the pending stop follows
that input and TeX can resume on line two of `defs.tex`.
After `\let\endinput=\relax`, the scanner continues past `\endinput`.

The braces around a token list can change how a binding behaves.
In `\uppercase{\let\op=\let}`, TeX removes the outer braces and
runs the assignment in the surrounding scope. In
`\uppercase{{\let\op=\let}}`, the inner braces make it local.
The scanner follows one such list for `\uppercase`, `\lowercase`
or a directly executed `\unexpanded`. It declines rename for nested
replays or an assignment that needs tokens beyond the list.

The scanner checks that a literal definition still defines a macro.
With `\let\s=\endinput`, `\def\unused{\s}` stores the token, but
`\edef\unused{\s}` expands it immediately. The same distinction
applies to `\gdef` and `\xdef`. Commands such as `\message`, `\mark`
and `\immediate\write16` expand their lists without running assignments
inside them. A plain `\write16{\s}` can wait until TeX ships the page.
The server declines rename when it sees a possible deferred stop.
It does not predict later changes to token meanings at shipout.

With `\let\!=\immediate`, the space in `\! \write16{\s}` ends
the prefix, so the write stays deferred. Without that space, or with
a comment that consumes the line ending directly after `\!`, the write
runs immediately. TeX ignores spaces after a control word such as
`\immediate` or its control-word alias.

This check can decline a safe rename for every top-level macro in a
root. The scanner records whether a definition takes arguments or
stores commands, math shifts or paragraph tokens. A call to such a
macro can change which commands run, so the server declines rename.
It also declines on unsupported token readers such as
`\afterassignment`, `\futurelet`, `\chardef`, `\font`, `\toks` and
`\detokenize`. These commands can consume or store tokens that
would otherwise run.

The scanner uses raw editor tokens, simple literal names and a single
`\expandafter` before an assignment. It does not execute macro bodies,
evaluate conditionals or follow changes to category codes or
`\endlinechar`. Format-specific active characters such as plain TeX's
form feed can introduce commands the scanner misses. A rename can still
change the output when the graph misses an input. For example, a child
can consume the parent's `\let` in `\let\input{defs}`. The editor
then sees an assignment target and can miss the link entirely.
The graph can also stop at a literal `\endinput` that TeX only copies
with `\let`. A file read both before and after a definition can bind
the same use differently on each visit.

### Label lists and ranges

Go to Definition, hover, references and completion understand individual
keys in literal lists such as `\cref{fig:left,fig:right}` and either endpoint
of `\Crefrange{eq:first}{eq:last}`. They also recognize type overrides such
as `\label[section]{sec:results}` and optional page notes in `\vpageref`.
Completion replaces the key under the cursor. A comma in `\ref{a,b}` is
part of one key. Rename refuses a new name that would split a list entry.
Computed arguments still require TeX execution.

Go to Definition, hover, references, completion and rename recognize literal
labels in `\hyperref[key]{text}`. Typing `[` triggers completion. Suggestions
include labels from input files and prefer a local definition of the same
name. Completion replaces the whole key, including any commas, and preserves
the link text. To complete a name containing `]`, put the key inside braces,
as in `\hyperref[{end]key}]{text}`. Rename refuses a name containing `]` if
any `\hyperref` use of that label lacks the protective braces. The external
URL form `\hyperref{url}{cat}{name}{text}` does not take a label.

### Local aliases and constructed names

The editor indexes literal `\let\alias=\original` definitions at their
declaration site. Hover, references and completion respect local scope.
Reassigning the original leaves the earlier alias in place.

For common package idioms such as
`\expandafter\def\csname Parent-4\endcsname{...}`, navigation selects
`Parent-4`. This also works for literal targets of `\let`, `\gdef`,
`\edef` and `\xdef` after `\expandafter`. Completion preserves the
delimiters. A name containing only ordinary letters can also be used
directly as a control word. Computed or whitespace-sensitive names,
character operands and ambiguous renames remain outside this raw analysis.

With a [source diagnostics profile](LSP-SOURCE.md), Go to Definition, hover,
and Find References can also use the last successful execution of the current
root document. The server typesets the document in memory, so the trace
includes calls in ordinary paragraphs and section headings.
For example, after `\def\suffix{ice}` and
`\expandafter\def\csname serv\suffix\endcsname{}`, a direct call to
`\service` jumps to the defining `\csname` token, hovers with the resolved
`\service` name, file basename, 1-based line, and a bounded definition-line
snippet, and reports executed call sites. An execution can settle which of
several definitions was active at the call site.

The same lookup works for a macro inside a replacement body, a forwarded
argument, or a computed name. For example, in
`\def\dispatch#1{\csname serv#1\endcsname}` followed by `\dispatch{ice}`,
Go to Definition, hover, and Find References on the opening `\csname` can
resolve `\service`. All recorded uses of that token must agree on the name
and definition. If the same body also creates `\server`, that token has no
single destination.

Calls in the root and its open inputs can resolve to definitions in those open
buffers or in closed UTF-8 disk inputs read during that execution. For example,
put the definitions of `\suffix` and `\service` above in `defs.tex` and a call
to `\service` in `chapter.tex`. After the root executes
`\input defs \input chapter`, Go to Definition and hover in `chapter.tex`
resolve to the defining `\csname` in `defs.tex`, whether `defs.tex` is open
with unsaved edits or closed on disk. Find References from either an executed
call site or an open definition site returns all unambiguous executed call
sites across open buffers that resolved to that definition (plus the
declaration site when `includeDeclaration` is true), deduplicated with
compatible raw-source matches and sorted deterministically.

For a literal call such as `\csname service\endcsname` in the chapter,
you can select either `service` or `\csname`. Hover highlights the selected
part. Find References lists the executed call once, at the opening
`\csname`. If repeated inputs bind that call to different definitions,
both selections report the ambiguity.

Each open input at either end must match exactly one current open buffer. A
closed target must remain unopened and match the exact size and content hash
read during execution; opening, editing, closing, or modifying that file on
disk invalidates execution-based definition, hover, and references until the
next execution. If the root reads an input more than once or binds a call to
definitions in different locations, all executions of the same call must agree
on the name and definition. Otherwise the server suppresses misleading static
results by returning `null` for definition and hover and `[]` for references.
Opening, editing or closing any buffer invalidates the execution index.

Navigation requests do not start a build. Failed runs and runs with more
than 32,768 distinct call sites across the open buffers fall back to source
analysis. Calls originating in closed inputs, non-UTF-8 closed inputs,
generated/pseudo/stream inputs, frozen initialization-snapshot sources,
untraced commands, and dynamic rename remain outside execution-based
navigation.

Scoped or conditional inputs, macro-generated filenames, category changes,
`\let` and constructed names can make cross-file bindings uncertain.
The server declines renames for known gaps in the project graph. Local
scopes still resolve through the recoverable syntax tree. Imported completion covers macros,
environments and literal labels. In a reference list such as `\cref{fig:a,sec:me}`
only the active key changes. The other keys and separators stay intact.
A framed session with the installed MIT thesis sample resolved chapter and
appendix citations, six chapter inputs and the bibliography. Unsaved edits
changed cross-file label targets immediately. Missing bare class or package
files can still permit read-only navigation through literal inputs. Workspace symbol search
uses a separate directory index. This source graph is not an execution
checkpoint cache or a complete TeX semantic database. The compiler's supported subset and PDF
limits are described in [the article profile](ARTICLE.md).

Manual framed-session verification on 2026-10-11: open/change/close and the
advertised capabilities worked; workspace symbols reflected edits and document
close; selection and folding ranges were returned; missing/relative outputs,
unopened sources, and same-source output paths were rejected. A PDF compiled
from the latest unsaved buffer contained `Omega` after replacing `Alpha`, and
`pdftotext` extracted the updated text. A separate compile created a one-page,
605,715-byte PDF containing `Editor session check.`; its owned LSP process PID
74812 exited with code 0 and empty stderr. A 20,000-level group buffer returned
a 65-range selection chain ending at the document root; section folds matched
four nested-heading regions. That LSP process PID 79836 exited with code 0.
Another framed session confirmed that completion excludes later or out-of-scope
definitions and comment/verbatim text while suggesting visible macros, labels,
and an open environment. Its LSP process PID 73640 exited with code 0.


Manual multi-file sessions on 2026-10-12 verified unopened TeX/package definitions,
input filename navigation, cross-file labels/references, versioned rename, local
scope shadows, unrelated-project isolation, ambiguous binding refusal, unsaved
changes, close restoring disk contents, and label diagnostic invalidation. An
included-file compile error used the exact parent input range plus the child
physical location. Explicit compilation used the latest multi-file overlays and
atomic output replacement. Owned LSP PIDs 26432, 34964, and 41004 exited with code 0.

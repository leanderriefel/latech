# TeX execution diagnostics

These project-authored fixtures check complete diagnostic transcripts from real
execution. They cover meanings and aliases, character-token categories, macro
parameters and prefixes, register values, balanced token capture, frozen
`\noexpand` meanings, live printing parameters, and nested input contexts.
`outer.tex` checks the meaning of an outer macro separately from the other
macro cases.

Run the bounded local contracts with no external TeX installation:

```powershell
blood run latech.scripts.conformance.main -- --manifest conformance/diagnostics.json --suite full --filter diagnostic- --strict
```

The same nine declarations are included in `conformance/cases.json`, so the
default full suite tracks them too. The Blood CLI at `3f0f6e4d` matched all
nine complete transcripts in the strict focused run. Rerun the manifest to
check a new revision against the same inputs and expectations.

The nine complete reference frames contain 105 intentional diagnostic reports.
`printing.tex` explicitly sets caret category 7 before its byte probes and
records `RAW-CODES=0,9,10,127,255` in the frame. This distinguishes actual byte
tokens from literal `^^` source text. It checks live newline-character handling
before escaped-byte printing, preservation through `\edef`, `\meaning`,
`\string` and token registers, and literal LF tokens separately from diagnostic
line breaks.

Each `.expected.txt` was independently obtained from pdfTeX
`3.141592653-2.6-1.40.29 (TeX Live 2026)` using:

```text
pdftex -ini -etex -interaction=batchmode -no-shell-escape -no-mktex=tfm -no-mktex=pk fixture.tex
```

The fixtures also explicitly execute `\batchmode`. This makes the reference
protocol's log output independent of terminal filename/line offsets. Reference
configuration is `error_line=79`, `half_error_line=50`, and `max_print_line=79`.
Capture the entire inclusive `START` through `END` frame from the resulting
`.log`, converting CRLF to LF only. Preserve blank lines, spaces, line wrapping,
every source location, and every token-stack context. There are no ignored
lines, stripped context fragments, or substring-only diagnostic checks.

The intentional `\show`, `\showthe`, and `\showtokens` reports set TeX's error
history, so a completed reference execution exits **1**. This does not permit
an incomplete log to pass: the runner requires the complete nonempty frame and
its exact expected contents. It also checks the native process exits nonzero.

The reference histories and semantics come from the pinned primary engine
sources `tex.web` (`show_whatever`, `print_meaning`, `the_toks`) and e-TeX's
`scan_general_text`/`show_tokens` changes in
`etexdir/etex.ch`. The diagnostic source-context implementation is specified by
`show_context` in `tex.web`; token printing is `print_cs`/`show_token_list`.

These cases check execution diagnostics only. They do not prove paragraph
layout, font loading, package compatibility, PDF rendering, interactive terminal
recovery, or complete engine compatibility. Baseline provenance and content
hashes are recorded in `reference.json`; no external source or font is needed
to execute this manifest.

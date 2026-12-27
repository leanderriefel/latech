# Source kernel, class, and package execution

The native PDF compiler initializes each document by executing
[`latech-kernel.ltx`](../assets/latex/latech-kernel.ltx) through its lazy catcode-aware
Rust TeX engine. This is an independently authored LaTeX2e bootstrap, not upstream
`latex.ltx`. Public macros delegate resource lifecycle services to Rust; ordinary
helper definitions execute and expand as TeX. The bundled
[`article.cls`](../assets/latex/article.cls) is also executable source and delegates
final page/layout settings to the native renderer.

Custom classes and packages are real input files. Their macro definitions,
assignments, conditions, input requests, and hooks execute in order. Compilation
does not discard package declarations or tokenize complete files ahead of their
category assignments. CLI, LSP compilation, and virtual-project WASM compilation
use this same runtime.

## Runnable example

```powershell
cargo build --workspace --locked
./target/debug/latech.exe compile examples/kernel/main.tex -o target/kernel.pdf
./target/debug/latech.exe trace examples/kernel/main.tex
./target/debug/latech.exe expand examples/kernel/main.tex --latex
./target/debug/latech.exe compile examples/measurements/main.tex -o target/measurements.pdf
./target/debug/latech.exe compile examples/boxes/main.tex -o target/native-boxes.pdf
./target/debug/latech.exe compile examples/execution/main.tex -o target/execution.pdf
./target/debug/latech.exe compile examples/expansion/main.tex -o target/expansion.pdf
./target/debug/latech.exe compile examples/splitting/main.tex -o target/splitting.pdf
```

`examples/kernel` includes a custom class inheriting article, nested packages,
passed/forwarded options, a counter, a custom environment, and lifecycle hooks.
The unchanged sources also compile with pdfLaTeX. Their text and state selections
match; font metrics, line breaking, margins, and other renderer details differ.

## Implemented execution

| Family | Implemented behavior |
| --- | --- |
| Bootstrap | Source macros for common public APIs, `\@empty`, selectors/gobblers, `\@namedef`, `\@nameuse`, `\@ifundefined`, and space-skipping `\@ifnextchar` using `\futurelet` |
| Classes | `\documentclass`, `\LoadClass`, `\LoadClassWithOptions`; one document class, nested inheritance, real `.cls` execution |
| Packages | `\usepackage`, `\RequirePackage`, `\RequirePackageWithOptions`; ordered comma lists and nested `.sty` execution |
| Identity | `\ProvidesClass`, `\ProvidesPackage`, `\ProvidesFile`; version metadata, `\ver@...`, current resource name/extension restoration |
| Options | `\PassOptionsToClass`, `\PassOptionsToPackage`, `\DeclareOption` and `*`, `\ExecuteOptions`, `\ProcessOptions` and `*`, `\CurrentOption`, `\OptionNotUsed` |
| Queries | Loaded/options/date checks: `\@ifclassloaded`, `\@ifpackageloaded`, `\@ifclasswith`, `\@ifpackagewith`, `\@ifclasslater`, `\@ifpackagelater`, `\@ptionlist`; modern `If...TF` aliases |
| Hooks | `\AtEndOfClass` / `\AtEndOfPackage` attach to the current resource; begin/end-document hooks run once in registration order |
| Messages | Class/package/generic Error, Warning, Info and NoLine warning variants; `\message`, `\errmessage`, `\typeout`; scoped literal `\errhelp` with source origins; bounded messages and fatal errors |
| Boolean flags | `\newif`, scoped true/false setters, global assignment prefixes expanding through setters |
| Conditionals | Existing `\ifx`, `\ifdefined`, `\ifnum`, true/false; `\if`, `\ifcat`, `\ifodd`, `\ifcase` / `\or`, nested skipping and aliases; `\unless` reverses an immediately following raw boolean conditional; canonical `Incomplete ...` and job-end cleanup diagnostics |
| Integer values | Count registers/aliases and arithmetic, `\numexpr` precedence/parentheses, rounded division and combined multiply/divide, `\number`, integer `\the`, `\romannumeral`; decimal, octal, uppercase hexadecimal, backtick character, chardef and catcode operands |
| Characters | `\char`, `\chardef`, `\string`, `\meaning`, `\detokenize`; conversions honor scoped `\escapechar`, including empty control sequence names; character codes use this engine's Unicode scalar model |
| Definition controls | `\protected`, `\long`, `\unexpanded`; protected definitions survive direct `\edef`/`\xdef` collection; `\noexpand` retains token identity with TeX's transient relax257 command; nested name/integer and explicit `\expandafter` scanners retain their expansion rules |
| Execution parameters | Scoped `\globaldefs` overrides assignment prefixes; scoped `\endlinechar` is captured when each physical input line is read; values outside 0–255 suppress its character |
| Execution tracing | `\tracingassigns` and `\tracingrestores` show local and global changes, reassignments and save-stack restoration. `\tracinggroups`, `\tracingifs`, `\tracingscantokens` and `\tracingnesting` expose group, branch and input boundaries. |
| Dimensions | Scaled-point `\dimen`, `\newdimen`, `\dimendef`, `\dimexpr`, `\ifdim`; exact physical units, current-font `em`/`ex`, internal operands, arithmetic and canonical `\the` output |
| Glue | `\skip`, `\muskip`, allocators/aliases, `\glueexpr`/`\muexpr`, stretch/shrink and `fil`/`fill`/`filll`, copying and arithmetic; `\newlength`, source `\setlength`/`\addtolength`. Register copies, unmodified expressions and unit conversions preserve allocation identity for scoped assignments. |
| Glue inspection | `\gluestretch`, `\glueshrink`, order queries, `\mutoglue`, `\gluetomu`; conversions reinterpret the stored unit values, following e-TeX |
| Input rewriting | Lazy classic `^^` ASCII/byte decoding, lowercase hexadecimal forms, repeated rewriting and control names; trailing physical spaces are removed before appending the line's endline character |
| Token registers | `\toks0`–`\toks32767`, `\newtoks`, `\toksdef`, copying, local/global assignments, `\the`; immutable shared buffers retain token catcodes and physical origins |
| Expanded lists | `\expanded`, protected definitions, `\unexpanded`, and literal token-register copies; closing-group and nested-scanner behavior retain the surrounding input |
| Character tables | Scoped `\lccode`, `\uccode`, `\mathcode`, `\delcode`; unexpanded case conversion preserves token categories and control names |
| Text streams | Numbered reads with lazy catcodes, literal `\readline`, `\ifeof`, immediate staged writes and closes, closed generated-file `\input`, `\newlinechar`, and `\inputlineno` |
| EOF hooks and rescanning | Scoped `\everyeof` runs once at natural physical or `\scantokens` EOF. Rescanned lines use live catcodes and `\endlinechar` with a synthetic source span linked to the call site. Forced physical EOF and terminal document checks suppress hooks. |
| Job metadata | Scoped year/month/day/time, expanded `\jobname`, frozen creation-date aliases, disabled shell-capability query, and experimental e-TeX compatibility metadata; validated host clocks can reproduce jobs |
| Source formats | Explicit INITEX dump capture, [versioned native snapshots](NATIVE-FORMAT.md), independent restored jobs and one-time `\everyjob` |
| String/file utilities | `\strcmp` and `\pdfstrcmp` compare expanded strings. `\filesize` and `\pdffilesize` query file byte lengths. `\mdfivesum` and `\pdfmdfivesum` hash expanded strings or raw file bytes. With pdfTeX compatibility, `\pdfescapestring`, `\pdfescapename`, `\pdfescapehex` and `\pdfunescapehex` convert expanded token lists to escaped bytes. |
| Fonts | `\font` with design size / `at` / `scaled`, stable font tokens, scoped selectors, `\fontname`, `\fontdimen`, `\hyphenchar`, `\skewchar`, and scoped defaults; native TFM loading and exact TeX fixed-point scaling; `\iffontchar` and `\fontcharwd` / `\fontcharht` / `\fontchardp` / `\fontcharic` inspect source TFM characters |
| Source math | Scoped family fonts, inline/display groups and hooks, paragraph/display continuation, equation numbers, encoded atoms, styles, mu spacing, scripts, TFM math ligatures/kerns, operators/limits, all six infix fractions, radicals, math accents, scoped left/right/middle fences, variable delimiter chains/recipes, shifted boxed fields, all four executed math-choice bodies and axis-centered internal vertical lists; remaining constructs reject explicitly |
| Boxes | Scoped `\setbox`, `\newbox`, destructive `\box`, independent-header `\copy`, `\wd`/`\ht`/`\dp` and box conditions; restricted `\hbox`/`\vbox`/`\vtop`, natural / `to` / `spread` packing; canonical strict/recovered box-specification diagnostics |
| Lists | Rules with running dimensions, kerns, finite/infinite glue, shifts, unpacking, `\lastbox`, vertical baseline glue / `\prevdepth`; horizontal spacefactor / sfcode, italic correction, TFM ligatures/kerns and `\noboundary`, with `\special` and `\noboundary` math-list behavior |
| Box hooks | Scoped `\everyhbox` / `\everyvbox` token registers execute inside the new box's group and retain source/catcode identity |
| Vertical splitting | `\vsplit` selects glue/kern/penalty breaks, packs to the requested height, prunes the remainder and inserts `\splittopskip`; `\splitmaxdepth` limits the returned depth. `\savingvdiscards` retains discarded material for `\pagediscards` and `\splitdiscards` |
| Delayed tokens | `\afterassignment` replays one raw token at genuine primitive assignment boundaries; scoped `\aftergroup` replays raw tokens after restoration |
| Marks | Classic/classed immutable expanded marks, real split and source-page retrieval, and retained source identities; native article page marks remain unsupported |
| Source pages | Source profiles build vertical pages, pack box 255, execute output groups and retain immutable shipouts; source PDF paints explicit Type1 bindings, while native article layout keeps its separate page model |
| Adjustments and insertions | Ordinary/pre `\vadjust` migrates immediate material from lines, direct hboxes and display formulas; `\insert0`–`\insert254` uses per-class page accounting, winning-break snapshots, splitting, class-box extraction and held-node replay, including `\holdinginserts` |
| Deferred output | Source profiles retain open/write/close nodes in lists and execute them in shipped-tree order; saved write tokens expand at shipout |
| Counters | `\newcounter`, `\setcounter`, `\addtocounter`, `\stepcounter`, `\value`, `\arabic`, `\roman`, `\Roman`, `\alph`, `\Alph`; `\newcounter{name}[parent]` registers hierarchical resets, and `\stepcounter` resets all direct and nested children while `\setcounter` and `\addtocounter` preserve them |

Assigning a nonzero `\lastskip` creates a fresh glue specification in Latech.
This can emit an additional restore trace when e-TeX reuses the last node's
specification.

Normal `\ProcessOptions` executes declared options in declaration order, then
unknown explicit options through the default handler. Its starred form follows
caller order. Global document-class options apply to packages that declare them;
unconsumed global options generate a warning at document start. `WithOptions`
uses the parent resource's options, bypassing its own pre-passed options.
Redundant requests are once-only; new explicit options for a loaded resource
produce an option-clash error. Recursive requests after `Provides...` reuse the
partially registered resource; cycles before registration fail.

Resource `@` categories and current-resource metadata restore across nested loads,
including source files ending immediately after optional/star argument scanners.
End-resource hooks run before that context restores. Loading classes/packages
inside an options section or after document start fails explicitly. Requested
file dates older than supplied metadata pass; insufficient/missing metadata yields
a visible warning. Dates accept validated `YYYY/MM/DD` or `YYYY-MM-DD`. Release
rollback/range syntax is unsupported. The bootstrap's format date describes this
native implementation and does not certify upstream-kernel compatibility.

`\the` replays token contents normally but preserves them unexpanded when read
directly by an `\edef`/`\xdef` replacement collector, including literal parameter
markers. Direct `\expandafter` chains queue the deferred tokens iteratively.
Chains deeper than 128 report a source error. Nested name and integer scanners
keep their own expansion rules. Token register copying snapshots the immutable current contents.

## File lookup and source analysis

The host provider resolves local resource files first. A missing `article.cls`
uses the embedded native article. Other missing resources fail; no package is
silently substituted and no network request is made. The embedded bootstrap is
fixed. CLI `compile`, `trace`, and `expand` accept up to 64 repeated `-I` directories.
An explicitly supplied upstream `article.cls` is executed and fails at the first
unsupported operation rather than falling back to the native one.

All resources enter `SourceMap::sources`. Physical file-local spans, include calls,
and macro definitions/calls remain available in errors and layout origins. Embedded
sources use `latech:` paths. `SourceMap::warnings` retains nonfatal execution
messages on successful and failed builds; native CLI, LSP diagnostics/compile
results, and TypeScript source maps expose them.

Binary font inputs use `InputProvider::load_binary` and
`SourceMap::binary_sources`; they never become text input frames. They resolve
relative to the actual loading source and configured directories, share cached
immutable bytes, and count against the input budget. TFM requests replace the
supplied filename extension with `.tfm`, following TeX; explicit `.ttf` is a
native extension. Font instances distinguish the requested filename area/stem
and size while sharing parsed physical data. No Metafont generation, external
font substitution, or downloads occur. CLI/LSP output replacement protects
binary inputs too. WASM/TypeScript virtual projects accept `binaryFiles` byte
arrays and expose located `binarySources` metadata.

The e-TeX font-character queries scan a font identity followed by an 8-bit
character number. Font aliases, current-font and math-family references preserve
the selected font. Dimensions use the instance's exact scaled TFM tables;
`\iffontchar` tests the character's width-index existence flag. An in-range
missing slot can therefore still return its stored height, depth or italic
correction. Out-of-range font slots and `\nullfont` return zero dimensions and
false existence; character numbers outside 0–255 fail explicitly. These queries
support TFM source fonts and `\nullfont`; resident TrueType queries remain
unsupported. They do not measure rendered glyph outlines.

Editor syntax analysis remains a recoverable raw-source scan. Literal `.cls`/`.sty`
dependency navigation follows class and package load commands, including balanced
options and trailing dates. The LSP compiler uses unsaved overlays; structural
linting and a successful raw scan do not establish execution compatibility.

## Remaining upstream blockers

This milestone is not a complete TeX format loader or LaTeX implementation.
An unchanged installed `iftex.sty` (2024/12/12 v1.0g) executes successfully. By default
its pdfTeX, XeTeX, and LuaTeX flags are false. Its `\ifetex` flag is true because it
tests for `\numexpr`; this capability probe does not establish full e-TeX support.
Executing its engine-requirement failure paths can reach missing I/O primitives.
Successfully loading a file does not establish support for every macro it defines.

The unchanged installed `amsgen.sty` now loads. Its executed dimension calculation,
token hook, primitive snapshot, optional/star/empty/lookahead helpers have been
manually compared with pdfLaTeX. Loading the package does not implement all macros
it defines: later uses can still require modes, boxes, font selection, or I/O.
Through the native bootstrap, the host-supplied standard article reaches its size
option file and stops at `\@setfontsize`. Through the captured real kernel it
now completes unchanged `article.cls`, `size11.clo` and the exercised NFSS setup,
including the class's `\onecolumn`/`\clearpage` path through real source page/output
execution. The observed current font is `cmr10 at 10.95pt`, text width 360 pt and
paper width 597.50787 pt, matching pdfLaTeX. This verifies class/preamble execution;
that fixture ends before `\begin{document}`. A separate rule-only document now
completes the actual document lifecycle and first-page backend hook at
`\end{document}`, retaining the backend's `\special` as an immutable whatsit.
It ships one semantic page and reads then rewrites an explicitly managed
`article.aux`; its text-width message and auxiliary bytes match reference TeX.
There are no residual executable document tokens in that fixture. The default
PDF backend rejects PostScript specials. The [dvips backend](SOURCE-PDF.md)
executes supported PostScript headers and paints explicitly mapped glyphs
and rules. Run the [opt-in kernel check](CONFORMANCE.md#longer-local-runs)
with `blood run latech.scripts.check_kernel.main -- --texmf-root <tree>`.
The upstream NFSS path resolves fonts and builds a strut using
`\setbox`, `\hbox`, and `\vrule`; these operations are not bypassed.
The unformatted initialization API runs upstream `latex.ltx` directly, loads its
complete expl3 source and constructs its tables from real Unicode data. With the
configured English pattern sources and upstream first-aid file it reaches
`latex.ltx:22466` (`\dump`). This run uses the kernel's English fallback because
the configured roots exclude Babel's `hyphen.cfg`. A separate
[stock TeX Live 2026 capture](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
executes unmodified `pdflatex.ini` with Babel and the installed multilingual
patterns. Capturing with `--pdftex-compat` lets expl3 select the PDF driver
without changes to an ordinary article. The real kernel's startup hook and
a metadata job also execute successfully in memory.

The default `build` command uses that driver for installed classes and
packages. The Greek Babel sample exercises TeX's numbered `\read` behavior.
An unmatched end-group character ends the returned value. The scanner
continues checking the rest of the line for invalid characters and outer
control sequences. This applies even when error recovery is disabled.
In a separate restored job, the actual kernel loads a custom class through
`\documentclass`, processes declared/default/requested options and runs its
end-of-class hook. Unchanged installed `iftex.sty`, `keyval.sty`, `amsgen.sty`,
`xparse.sty`, `expl3.sty` and `l3backend-dvips.def` load through the kernel's real
resource paths. Exercised key assignment, helper selection and xparse
optional/default arguments match pdfLaTeX. This verifies preamble source
execution; it does not verify all package macros or backend graphics operations.
The unchanged standard article class also loads these exercised packages in one
restored job, with matching class/font/dimension, key-value and xparse messages.
Use [native formats](NATIVE-FORMAT.md) to capture the real kernel and
restore it in a separate process. The `compile` command still uses the
independently authored article bootstrap. Use `source-pdf --format` to
execute a document with a captured kernel.
Still missing:

- Exact paragraph execution scheduling, unrestricted math modes, and
  complete font selection/NFSS painting with real font families and OpenType math metrics.
- Device/PDF interpretation of preserved backend specials and complete font
  selection beyond explicit metric/Type1 bindings.
- Full e-TeX primitive behavior,
  remaining math noad families and additional token/string conversions. Engine
  characters are Unicode scalars; this is not an 8-bit input-encoding emulation.
- Full document execution of modern kernel/expl3 hooks, complete class
  families, resource extension conventions, graphics and floats. The unchanged
  installed `biblatex.sty` loads in a restored job and a minimal `article`
  document with `backend=biber`, `\cite` and `\printbibliography` completes
  with Latech's [native Biber backend](SOURCE-PDF.md#resolve-references-and-bibliographies).
  The native CLI also supports multi-pass references and classic BibTeX. Full
  BibLaTeX package coverage and Biber parity remain open.

These gaps are reported rather than ignored. Renderer coverage is in
[ARTICLE.md](ARTICLE.md) and [MATH.md](MATH.md). Full compatibility and production
readiness remain work in progress.

## Unformatted initialization and file execution

`TexEngine::initialization_with_provider` and CLI `initex` start with genuine
unformatted catcodes: braces are ordinary characters until source changes them.
The profile contains primitive bindings rather than the native class/package
bootstrap. It stores scoped TeX integer, dimension, glue, and muglue format
parameters at distinct private indices, with INITEX defaults. User registers
remain 0–32767. Source page execution consumes its supported page parameters;
these additional parameters are not working paragraph/page controls in the
separate native article renderer.
The box splitting parameters `\splitmaxdepth` and `\splittopskip` are consumed
by restricted vertical lists and are available in both profiles.

`\everyjob` stores format tokens without executing them in the initialization job;
a restored format runs the saved hook once before its new job's tokens.
INITEX also stores the scoped `\everypar`, `\everymath`, `\everydisplay`,
`\everycr`, and `\output` token lists. They support ordinary literal assignment,
copying, aliases and `\the`. Source profiles consume `\output` in actual page
output groups; the other document hooks await their corresponding modes.
These are not working controls for the separate native article renderer.
Fresh nonempty braced `\output` assignments store canonical wrapper braces;
copying an existing token list does not wrap it again. Token-list RHS lookup
skips spaces and current relax commands before finding a group or internal list.
`\currentgrouplevel` is a read-only internal integer reflecting the shared TeX
group stack, including brace, explicit, frontend and restricted-box scopes.
The read-only `\currentiflevel`, `\currentiftype`, and `\currentifbranch`
inspect the active conditional stack. Type codes follow e-TeX's one-based
numbering and use a negative sign for `\unless`. The selected then and `\or`
branches report 1, the selected `\else` branch reports -1, and an unfinished
test operand scan reports 0. Outside a conditional all three values are 0.

With source error recovery enabled, TeX reports `Undefined control sequence`
when it expands an unbound name, including a name used for the first time.
It discards the offending control and resumes expansion. This also applies
to the second token of `\expandafter`. The built-in article frontend retains
its own command dispatch. A character with category 15 produces a separate
diagnostic and the scanner skips it.

The scanner repairs nonconsecutive macro parameter numbers, rejects a tenth
parameter and recognizes aliases of the parameter marker. When a paragraph
ends a non-long argument, TeX shows the argument collected so far, abandons
the call and reads the paragraph token again. These repairs require an
explicit recovery mode. Strict jobs still stop at the error.

When an outer macro interrupts a restricted scan, TeX saves the offending
token for later. The response depends on what the scanner was reading.

| Interrupted scan | Recovery |
| --- | --- |
| Skipped conditional branch | Report where skipping began and insert a frozen `\fi`. |
| Alignment preamble | Show the current template fragment and end the preamble with `\cr }`. |
| Macro definition or token register assignment | Show the partial list, substitute a space and insert a closing brace. |
| Macro argument | Substitute a space and insert `\par`. This can match a delimiter or abort the call. A mismatched literal prefix produces its own diagnostic. |

A conditional left incomplete by a skipped branch reports TeX's
`Incomplete <conditional>; all text was ignored after line <n>` in both strict
and recovering jobs. At a nested `\input` EOF or an outer interruption,
recovery inserts `\fi`, restores the parent input, and continues as TeX does.
At `\end`, open groups and conditionals no longer fail the job in strict mode:
both strict and recovering jobs report TeX's `(\end occurred inside a group at
level <n>)` with the group stack, and each
`(\end occurred when <conditional> on line <n> was incomplete)` in stack
order. `\end` or `\dump` in internal vertical mode reports the canonical
illegal-mode diagnostic and is discarded in recovery. At `\dump`, open
conditionals report the same cleanup messages and are not captured; open
groups report the cleanup messages before TeX's `You can't dump inside a
group` error.

If `\ifnum` or `\ifdim` lacks a comparison operator, recovery assumes
equality and reads the unexpected token as the start of the right operand.
An operator must have category code 12. Recovery also diagnoses stray
`\fi`, `\or`, `\else` and `\endcsname` tokens. If an unexpandable command
interrupts `\csname`, the engine constructs the name scanned so far and
executes the command after it.

The four e-TeX expression scanners share operator precedence and rounding.
In recovery mode, overflow is reported once at the end of the expression and
the result becomes zero. Parentheses share that error state. An explicit
nested expression has its own error state. The outer expression can keep
computing with the inner zero. Strict jobs stop on the arithmetic error.
Nested register indices use an iterative scanner with a depth limit of 128.

Outside an alignment, TeX reports and discards misplaced tabs, row endings,
`\span`, `\omit` and `\noalign`. When an assignment mixes math and normal
glue, recovery reports the incompatible units and treats one mu as one
point. Stretch and shrink orders survive the conversion.

Group-closer mismatches use TeX's canonical diagnostics in strict and
recovering jobs. A top-level extra `}` reports `Too many }'s` and an extra
`\endgroup` reports `Extra \endgroup`. A closing brace against an open
explicit group reports `Extra }, or forgotten \endgroup`. When `\endgroup`
meets a brace-like group such as a brace, box, insert, alignment, output,
math group, math choice or vcenter group, TeX reports `Missing } inserted`
and inserts the missing brace before retrying `\endgroup`; recovery discards
the resulting extra closers and continues. Closing a math shift with an open
group reports `Missing } inserted`, `Missing \endgroup inserted` or
`Missing \right. inserted` for brace-like, explicit or fence groups. An
extra closing brace in a formula or fence reports `Extra }, or forgotten $`
or `Extra }, or forgotten \right`. Strict jobs stop with the canonical
first error; recovery inserts the closing token, replays the pending token,
and continues. When `\begingroup` is the innermost open group, recovery
reports and discards a stray closing brace, keeping local assignments in
effect. The matching `\endgroup` restores the saved state and releases
pending `\aftergroup` tokens in order.

If a macro argument encounters an extra closing brace, TeX puts the brace
back and inserts `\par`. A parameter delimited by `\par` can therefore
complete. In a typeset job, a stray parameter character such as `#`
produces a mode-specific diagnostic. The scanner preserves byte offsets
for source navigation even when an error excerpt shows a decoded `^^`
sequence inside a control name.

A negative `\prevgraf` assignment leaves the previous count intact.
An invalid `\fontdimen` read returns `0.0pt` after the diagnostic. An
invalid write still scans its dimension so the following command can run.
Only the last loaded font can gain parameters, subject to storage limits.

An assignment to `\spacefactor` accepts 1 through 32767 in horizontal mode.
In recovery mode, an out-of-range value reports `Bad space factor` and
retains the previous value. The assignment still consumes any pending
`\afterassignment` token. Strict jobs stop at the invalid assignment.

`\afterassignment` keeps one global raw token and replays it after the next
supported TeX assignment. Constructed `\setbox` inserts it at box opening,
before everybox and body tokens; copied boxes complete after storage. Plain
boxes and openin/closein do not consume the pending token. `\aftergroup` keeps
raw tokens in order and replays them after scope restoration; top-level tokens
are consumed without being saved. Callback identities, categories and physical
origins survive delayed execution. Diagnostics show the backed-up list as
`<to be read again>` while tokens remain and `<recently read>` at the end.
Native compound definition, allocation, class/package and rendering helpers do
not yet expose LaTeX's intermediate source assignments. Pending callbacks are
not rejected there today; they remain pending until a later supported primitive
assignment, so those helpers do not yet match LaTeX timing. Metadata definition
helpers (`\title`, `\author`, `\date`) complete their pending callback after
their modeled `\gdef`. Executing source-defined replacements uses genuine
primitive boundaries. Native paragraph entry/end and math entry do not complete
assignments, so a pending callback remains pending across them until the next
supported primitive assignment. Their real LaTeX mode hooks are not executed.
Raw INITEX expansion and restricted-box glyphs keep their ordinary primitive
assignment semantics.
Source profiles' `\ifhmode`, `\ifvmode`, `\ifmmode`, and `\ifinner` query supported
outer vertical, output internal-vertical, restricted-box, source inline/display math and
opted-in source paragraph modes. They share conditional reversal,
aliases, skipping and noexpand semantics. Complete math remains unfinished;
these queries are not exposed as working
article mode controls.
Ordinary `initex` rejects disk `\dump` output explicitly. The opt-in in-memory
format API below consumes the real dump boundary. Formats retain tracing
parameters. Set `\tracingcommands=1` for executed commands, 2 to include
non-macro expansions and branch results, or 3 for commands following
prefixes. Diagnostics use the job's output budget. Positive `\tracingonline`
also routes trace events to the terminal outside batch mode. Full transcript
parity remains open. Stored `\mag` does not implement
`true` dimensions. `initex` accepts source setup and rejects document output.
Missing sources never fall back to the native article/bootstrap in this profile.
The global `\interactionmode` integer and `\batchmode`, `\nonstopmode`,
`\scrollmode`, `\errorstopmode` selectors retain their actual TeX assignment
semantics, including callbacks and ignoring group restoration/globaldefs.
Headless execution stops on explicit errors by default. Rust hosts can call
`TexEngine::enable_error_recovery` before execution. The corresponding
`--interaction=nonstopmode` and `--interaction=scrollmode` options apply to
`expand`, `initex`, `make-format`, `run-format`, `source-pdf` and `source-dvi`.
During recovery an invalid register number selects register zero for
counts, dimensions, glue, math glue, tokens, boxes and e-TeX mark classes.
An invalid `\interactionmode` leaves the previous mode in effect. See [source job recovery](SOURCE-PDF.md#geometry-publication-and-limits)
for math shifts, box and page operations, and the paragraph error limit.

`\creationdate` and `\pdfcreationdate` are aliases of one expandable primitive.
They return a frozen per-job PDF date string with Other-category characters.
Native defaults use the actual UTC instant, including seconds and `Z`; WASM's
clock-free fallback is `D:19700101000000Z`. A `JobClock` with just a date and minutes
returns `D:YYYYMMDDHHmm`. Call `with_seconds_and_offset` to add seconds and a
signed offset in minutes east of UTC. Zero uses `Z`. The JavaScript wrapper
includes both fields when reading the local clock. Ordinary TeX assignments to year/month/day/time
registers do not alter this frozen timestamp. `\shellescape` and
`\pdfshellescape` are aliases of a read-only internal integer returning zero:
this engine does not execute shell commands. These capability primitives do not
make the engine identify as pdfTeX or XeTeX.

## Select the pdfTeX compatibility target

For source initialization in classic-byte mode, call
`TexEngine::enable_pdftex_compatibility` before reading the first token.
The engine registers version, revision and banner primitives for packages
that choose a driver by engine identity. This choice locks the input mode
and leaves output mode under source control. The default engine keeps these
names undefined. See the [capture example](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format).

## Reusable in-memory formats

Rust callers create an initialization engine, call `enable_format_capture`
before consuming any tokens, execute through the actual `\dump`, then call
`capture_format` before draining its source map. `TexFormat::start_job` and
`start_job_with_provider` restore independent execution engines. Capture rejects
active groups, scanners, box builders, pending page contributions and native
output; conditionals still open at `\dump` report their cleanup diagnostic and
are not captured. Already shipped pages must be consumed first.
Missing dump and previously drained provenance are explicit errors. A `TexFormat`
is not a TeX Live `.fmt` codec, and cannot yet be saved to or loaded from disk.

Macro meanings, token/category/character tables, typed registers, fonts and
mutable font parameters, stored boxes, hyphenation tables and interaction mode
survive capture. Each new job owns its mutable state; immutable bodies, bytes
and box trees can be shared. Font/register edits in one job cannot change the
snapshot or another job. Streams, pending callbacks, page/split-mark state, scanner
and execution stacks, warning/output queues and work budgets begin fresh. Job
clocks and creation dates refresh before `\everyjob` executes. The first physical
input line is prepared before the hook, so its already fixed `\endlinechar`
survives changes made by that hook; tokenization remains lazy and catcode-aware.

Saved origins retain their offsets and control/expansion IDs. The new main
source is appended after the format's source snapshots, and `SourceMap.main_source`
identifies it; serialized compiler/editor maps expose the corresponding
`mainSource` index. File-local diagnostics continue to resolve old definitions
and new calls. The source format retains unformatted Unicode category defaults
and explicit byte-printing behavior; missing class/input files never use bundled
native fallbacks.

`initex` and `run-format` accept `--code-limits native|tex82|etex` to select
[numeric character and register bounds](NATIVE-FORMAT.md#numeric-code-limits).
A saved format supplies its own limits on replay.

CLI `run-format <init.tex> <job.tex> [-I directory] [--max-tokens count]`
initializes, captures and restores within one process, then prints the executed
job tokens and semantic shipout metadata. Token lines retain their original
control names and include `paragraph_end=true/false`, resolved from the current
primitive meaning. This identifies genuine aliases independently of their
spelling; macro-argument runaway checks still compare the literal paragraph
token. Each phase has its own finite token budget. Initialization text
outputs are made available to the new job through provider overlays, and output
destinations are validated only after both phases succeed. Failures preserve
existing files. Ordinary `initex` rejects shipped page material before publishing
outputs, because that inspection command does not serialize source-profile PDF pages. `run-format`
reports shipouts explicitly. This command does not connect source page/output
execution to
the native PDF compiler. `examples/format/init.tex` and `main.tex` provide a
portable example with no external font files.
The companion `pages.tex` runs an output routine over two semantic pages and a
deferred write; its page dimensions, marks and messages match e-TeX reference
execution. Run it with the same initialization file through `run-format`.

## Execution diagnostics

Source execution includes `\show`, `\showthe`, `\showbox`, `\showlists`, and e-TeX `\showtokens`.
These append ordered diagnostics with source provenance and continue the job.
Box and list inspection follows the live nesting and the `\showboxdepth` and
`\showboxbreadth` parameters. `\tracingonline` selects terminal or log output
for the listing. A positive value of the source parameter `\tracingoutput`
records each shipout's count registers and box listing before its deferred
writes. LaTeX's `\showoutput` enables this trace and sets the listing limits.
The headless transcript retains the listing, and the editor keeps shipout
traces out of its warning diagnostics.
Source jobs also record successful physical `\input` opens and closes in the
ordered transcript. Paths inside the job directory appear relative to its main
input. Batch mode retains the entries as log output. Batch mode also routes
recovered errors, `\show`/`\showthe` context, `\showlists` notices and runaway
previews to log output; nonstop and scroll mode restore terminal output.
Opted-in execution continues in nonstop, scroll, or batch mode after a
well-formed `\errmessage` or an out-of-range value for `\mathchar`,
`\mathchardef`, or `\font ... scaled`. The engine reports the bad value and
substitutes zero for a math character or 1000 for a font scale. It also reports a
missing index and uses register zero in `\countdef`, `\dimendef`, `\skipdef`,
`\muskipdef`, and `\toksdef`. An integer or dimension scan with a missing
number reports TeX's `Missing number, treated as zero`. Strict jobs stop at
that diagnostic; recovering jobs report it, substitute zero, and put the
offending token back into the input. This covers count, dimension, glue,
muglue, box and token register selectors; box dimensions; paragraph controls;
character tables; arithmetic and conditional operands; rule, kern and skip
dimensions; font scales; stream indices; and math, font, runtime and box
queries. Each missing scan reports in turn, so `\count\end` can report both
its register selector and its value. `\penalty`, `\number`, and
`\romannumeral` use the same path. An improper alphabetic constant uses the
character code of `0` (48) and replays the offending token.
`\the` and `\showthe`
consume an invalid operand, report TeX's ``You can't use `...' after \the``
message (including `the letter A` or `the character .` for character tokens
and `\relax` for a frozen `\noexpand` token), and use zero. Strict jobs stop
at that diagnostic; an undefined control expanded as the operand reports
`Undefined control sequence`. Invalid targets of `\advance`, `\multiply` and
`\divide` use the same canonical wording with the arithmetic command. For
stretch or shrink above `filll`, the engine reports each excess `l` and uses `filll`. A
standalone `\badness`, `\parshapeindent`, `\parshapelength`, `\parshapedimen`,
`\inputlineno`, `\lastpenalty`, `\lastkern`, `\lastskip`, `\lastnodetype`,
`\eTeXversion`, `\currentgrouplevel`, `\currentgrouptype`, `\currentiflevel`,
`\currentiftype`, `\currentifbranch`, `\pdfrandomseed`, `\pdfshellescape`,
`\pdflastximage`, another PDF-last query, expression primitive (`\numexpr`,
`\dimexpr`, `\glueexpr`, `\muexpr`), or glue/font query (`\gluestretch`,
`\glueshrink`, `\gluestretchorder`, `\glueshrinkorder`, `\mutoglue`,
`\gluetomu`, `\fontcharwd`, `\fontcharht`, `\fontchardp`, `\fontcharic`)
reports the current mode through TeX's illegal-mode diagnostic. Recovery
continues after the diagnostic; strict jobs stop with the same canonical
message. In source math lists the same diagnostic discards only the query and
resumes the formula; `\the`, `\number`, and `\showthe` still read these values.
In source jobs, an out-of-range stream index in
`\openin`, `\closein`, `\openout`, or `\ifeof` reports an error and uses stream
zero. For `\insert`, recovery uses class zero when the class is missing,
outside 0 through 255, or reserved for the output box (255). Each case
has its own diagnostic. A required opening brace for a math field or
construction, restricted box or discretionary fragment, insertion or
adjustment body, message or write text, hyphenation data, mark text,
token-register assignment (including `\output` and token-list hooks),
specials and pdfTeX whatsit token payloads, output routine execution,
expandable string utilities (`\strcmp`/`\pdfstrcmp`,
`\filesize`/`\pdffilesize`, and `\mdfivesum`/`\pdfmdfivesum`), token or
case conversions (`\expanded`, `\detokenize`, `\unexpanded`,
`\lowercase`, and `\uppercase`), or `\showtokens` reports TeX's
`Missing { inserted`. These scanners ignore `\relax` and temporary
relaxation tokens before seeking the brace. Strict jobs stop with that
canonical diagnostic; recovery supplies the brace, replays the first
token of the body, and reports the missing closing group through its
existing path. `\pdfximage` filename and attribute arguments still use
their dedicated diagnostics.

If a definition lacks a control sequence, TeX inserts a private target.
The public `\inaccessible` keeps its meaning. A misplaced prefix on a
nonassignment reports an error and replays the command. A definition-only
prefix on a different assignment is discarded, preserving `\global`.
A missing font identifier selects `\nullfont` and leaves the next token
available for execution.

Oversized decimal, octal and hexadecimal literals report `Number too big` once.
The scanner consumes the remaining digits and applies the sign to 2,147,483,647.
An overflowing `\multiply` or a `\divide` by zero leaves the entire register
unchanged, including glue stretch and shrink. A pending `\afterassignment`
still runs.

When `\unskip`, `\unkern`, `\unpenalty` or `\lastbox` cannot remove material
already passed to the outer page builder, recovery reports the invalid
operation and preserves the page. Pending contributions and inner lists
still allow normal removals.

Mode-sensitive box adjustments use TeX's illegal-mode path. `\raise` and
`\lower` require horizontal mode or a source math field, `\moveleft` and
`\moveright` require vertical mode, and `\vadjust` requires horizontal or math
mode. Inner-math `\halign` reports math mode, while an otherwise empty outer
display retains its alignment path. With recovery enabled, each reports the
canonical `You can't use ... in ... mode` diagnostic and discards the primitive
without scanning its operands or arguments, so the remaining input executes
normally. Strict jobs stop with that diagnostic. `\prevdepth`, `\spacefactor`
and inner-math `\lastbox` use the same canonical strict and recovered mode
diagnostics; `\valign` in math keeps its missing-math-shift recovery and uses
the canonical strict error. `\setlanguage` requires horizontal mode in both
strict and recovered jobs. Reading `\prevdepth` or `\spacefactor` in an
improper mode reports `Improper \prevdepth` or `Improper \spacefactor` in both
modes, substituting zero only on recovery. Vertical commands in restricted
horizontal boxes insert the missing closing brace during recovery and report
`Missing } inserted` in strict jobs, except for `\hrule`'s leaders diagnostic.
Improper leader glue, `\vsplit` of a horizontal box, incompatible unboxing in
math, and outer-page `\lastbox`, `\unskip`, `\unkern`, or `\unpenalty` removals
use their canonical TeX messages in strict jobs as well as recovered ones.
A required box specification after `\setbox<index>=` or `\shipout`, after a box
adjustment dimension (`\raise`, `\lower`, `\moveleft`, `\moveright`), or as
the first operand of `\leaders`, `\cleaders`, or `\xleaders` reports TeX's
`A <box> was supposed to be here`. These scanners skip `\relax` and temporary
relaxation tokens; nested box adjustments are not box specifications. Strict
jobs stop with that diagnostic. Recovery replays the offending token, aborts
only that assignment, shipout, leader or shift, and preserves the previous box
register value; a pending `\afterassignment` still runs.

The page builder reports a horizontal box in an insertion class and
discards it. It reports infinite shrink on an insertion class's `\skip` and
counts its shrink amount as finite for the page. The register keeps its
original value. The page builder also reports and discards an occupied box 255
before storing the selected page in that register. It also reports and discards
box 255 if an output routine leaves it occupied after group restoration. An
out-of-range scanned dimension reports an error and uses TeX's maximum
dimension with the scanned sign. If a token cannot start a dimension number,
recovery reports the error and uses zero. An unrecognized unit triggers a
separate diagnostic. TeX assumes `pt` for dimensions and ordinary glue, or
`mu` for math glue and math kerns. The rejected tokens remain in the input.

When reading or assigning `\textfont`, `\scriptfont` or `\scriptscriptfont`,
a missing family number or a value outside 0 through 15 reports an error.
In a recovery mode TeX continues with family zero. Strict jobs stop at the error.

If a symbol or extension font family lacks the
required dimensions, TeX reports the error and discards the current math list.
If a character uses an undefined `\textfont`, `\scriptfont`, or
`\scriptscriptfont`, recovery reports the family and character when the
formula closes. It clears only that character field. The surrounding spacing
and scripts remain. An undefined accent leaves its base intact.

If an assigned math font lacks the requested glyph, TeX clears that field
and keeps the rest of the atom. The same lookup handles accents, operators,
scripts and characters scanned for math ligatures. A missing accent leaves
its base intact. A nonpositive `\tracinglostchars` suppresses the warning.
Level 1 follows `\tracingonline`. Level 2 also reports the warning on the
terminal outside batch mode. Level 3 or higher reports an error with the
hexadecimal character code. Strict jobs stop there. Recovery continues with
the empty field.

The math-field scanner expands tokens and skips spaces and `\relax`.
A character, `\char`, `\mathchar`, `\delimiter` or a character definition can
supply a single field. Other input requires a braced subformula. Recovery
inserts a missing opening brace and reads the offending token again inside
the new group. A closing math shift, `\right` or `\middle` can supply a missing
right brace before the closing command runs. TeX restores local definitions
and runs `\aftergroup` tokens before looking up that command again.

A repeated superscript or subscript attaches to a new empty atom. Recovery
reports and ignores a misplaced `\limits`, `\nolimits` or `\displaylimits`.
An extra right brace at the outer level of a formula reports an error and
is discarded. The formula stays open until the closing math shift.

Each `\discretionary` argument runs in its own restricted horizontal list.
At the first invalid node, recovery reports and discards the rest of that
argument. In math mode, a nonempty third argument triggers a separate
diagnostic and is discarded. The first two arguments remain available at
a line break. Strict jobs stop at the first error.

When `\halign` starts inside an explicit group at the outer level of a
display, recovery inserts `\endgroup`. The engine runs any `\aftergroup`
tokens before looking up the alignment command again. If a formula precedes
the alignment in the display, recovery reports the error and discards that
formula.

Recovery substitutes zero for a missing `\setbox` register number. After a
display alignment, TeX scans the register and optional equals sign, reports
an improper `\setbox`, and leaves the box operand in the input. If the next
nonassignment token is not a math shift, recovery inserts `$$` and replays
the token in the resumed paragraph. The page builder can run the output
routine before that token executes. A single closing shift still triggers
the separate missing-second-shift diagnostic.

Outside math, recovery reports and ignores `\eqno` and `\leqno`. A missing
math delimiter inserts a null delimiter and preserves the offending token.
At the outer level of a formula, TeX scans the delimiter before reporting
and ignoring an unmatched `\right` or `\middle`. If a second infix fraction
occurs in the same math list, TeX scans its delimiters and thickness as
required, reports the ambiguity, and keeps building the first denominator.

For mismatched math groups, recovery supplies the missing closing token
and retries the original token after group restoration. A missing `\right`
gets a null delimiter. Alignment templates with no parameter get a `#` at
the end. TeX discards duplicate parameters and treats an extra alignment
tab or span beyond the last nonrepeating column as `\cr`.

Paragraphs report infinite shrinkage once and make the offending shrink order finite before finding line
breaks. An offending left or right skip is replaced at its current assignment
level. Specs held by other registers or packed boxes keep their values. An
ordinary font definition with an invalid at-size reports an error and uses 10pt.
If its TFM file is missing or malformed, the definition selects nullfont. The
live interaction value controls each error, so `\errorstopmode` restores immediate failure.
Reports include live input context and help.
`\errmessage` prints the expanded message and uses `\errhelp` when set.
The CLI includes the transcript in stderr diagnostics, including in batch mode;
log-only reports retain the `(log)` channel marker.
Terminal output and log-only writes retain their execution order and source
locations. Each job allows 4,096 log-only writes. Document jobs apply the
256-message count to structured warnings and informational diagnostics. All
retained notice text and expansion notes share a 16 MiB storage budget.
The stock `latexrelease` package uses log-only writes for its rollback decisions.
The 100th recoverable error terminates an opted-in job. Show commands use their
existing diagnostic budget. `TexEngine::diagnostic_count` exposes the job's error history,
and `SourceMap::recovered_errors` retains the reported errors.
Source CLI commands publish otherwise completed results and exit nonzero after
these diagnostics. Scanner failures, unsupported executed operations, and
resource limits still stop execution. Terminal prompts and print suppression
are unsupported. Token and value capture follows the expansion and category
rules. Diagnostics include live macro, argument, inserted and backed-up input
contexts, printing parameters and line cropping. The unchanged upstream
expanded-token transcript and nine local diagnostic transcripts match completely.
Unrestricted TeX recovery remains a compatibility gap.
The live `\ifincsname` conditional observes both nested csname scanners and
restores its previous state when each scan finishes. Macro meanings and `\ifx`
retain the actual category-6 parameter characters from their definitions.

Scoped `\outer` definitions retain their flags through `\let`, format capture,
macro meanings and `\ifx`. Scanner status restricts outer tokens in definitions,
macro arguments, skipped conditionals and balanced token lists. Nested scans
restore the enclosing status; physical file-end checks follow EOF hooks.
Normal inspection/noexpand exceptions and direct `\the` token-list copies retain
their execution behavior. This does not add interactive error recovery or
pdfTeX's separate late-special keyword semantics.

## Source pages and output routines

INITEX and restored source profiles have a vertical contribution list and page
builder, separate from native article layout. Boxes/rules, glue, kerns, penalties,
marks and deferred output nodes retain order. Building runs at TeX's actual
execution triggers, rather than after every appended node. The first box or rule
processed by a new page freezes `\vsize`, `\maxdepth` and `\topskip`; later
assignments affect the appropriate subsequent page. Break selection uses integer
badness, penalty costs, finite/infinite glue and latest-candidate ties. Held-over
material returns to the contribution list; the selected page is packed into box
255 and classed top/first/bottom marks advance with actual page contents.

A nonempty `\output` executes as an output group in internal vertical mode,
with normal-paragraph parameter resets and source provenance. Group restoration,
delayed group tokens and contribution resumption retain their execution order.
The routine must consume box 255. Unbalanced routines, output loops/dead-cycle
limits, unsupported material and resource exhaustion fail explicitly. End-of-job
page flushing replays the original stop token, preserving its meaning and origin.
`\pagegoal`, totals/stretch/shrink/depth, `\outputpenalty`, `\deadcycles`,
`\insertpenalties`, last-node queries and supported removal operations expose
the executed state. Math lists also accept assignments to the page dimensions,
`\deadcycles`, and `\insertpenalties`. These assignments update the page builder
without adding a math atom. Mode-independent runtime assignments execute in
source math lists too: `\year`, `\month`, `\day`, and `\time` retain the
math group's restoration boundary, while `\pdfsetrandomseed`,
`\interactionmode`, and the interaction selectors keep their global effect.

A math list retains each `\penalty` at its source position. `\lastpenalty`
reads the value at the tail. `\unpenalty`, `\unkern`, and `\unskip` each
remove only a matching tail node. In math, `\/` adds a zero-width kern.
When TeX converts inline math for a paragraph, `\binoppenalty` and
`\relpenalty` can add breaks after binary operators and relations. TeX skips
the automatic penalty at the end of the list or immediately before a penalty
or relation. A line that breaks at a penalty keeps that node before `\rightskip`.

The read-only `\lastnodetype` reports `-1` for an empty list or mode-zero write
rescanning, `0` for a glyph, `1` for an hbox, `2` for a vbox/vtop, `3` for a rule,
`5` for a mark, `7` for a ligature, `9` for whatsits including specials and
deferred output, `11` for glue, `12` for kerns and `13` for penalties.
Unsupported node families still require their own execution and IR support.
During buffered word scanning the logical tail is a character (`0`), so
last-penalty/kern/skip queries return zero. Completed ligatures become type `7`
after their word boundary; inspection does not prematurely terminate the word.

A positive `\savingvdiscards` preserves glue, kerns and penalties the
page builder would drop at the top of a page. An output routine can
reinsert them with `\pagediscards`. After `\vsplit`, `\splitdiscards`
reinserts the material removed from the top of the remainder. Each command
consumes its own list in order. A new split clears previous split discards.
Restoring a format preserves the parameter and starts with empty lists.
When a vertical split encounters infinite shrink, recovery reports the
offending glue and gives that occurrence finite shrink. Unvisited nodes
and independent copies retain the original value. Strict mode stops.

`\shipout` records an immutable `ShippedPage` with scaled-point dimensions,
the ten count registers, source origin and semantic box tree. Rust callers inspect `shipped_pages` or
consume `take_shipped_pages`. Shipout walks nested lists in order and executes
deferred open/write/close nodes. Filenames/stream indices and raw write tokens
are captured when the node is built; write tokens expand with current meanings
when shipped. Reused/copied boxes retain their nodes, and unshipped nodes do not
perform I/O. Write expansion uses TeX's temporary mode zero. Queries for
the current mode, the inner flag and the last penalty, kern or skip reflect
that context. Output bytes remain staged until the host checks for collisions
and the job succeeds. Native article compilation still rejects deferred output.

Reading `\spacefactor` requires horizontal mode. Reading `\prevdepth`
requires vertical mode. Both reads are invalid in math mode and during
deferred write expansion. Strict execution stops on an invalid read.
Recovery reports the error and substitutes the integer `0` for `\the`
or `\showthe`. A numeric scan gets a zero dimension, so a dimension
assignment needs no further unit.

Source-profile `\special` appends a zero-size whatsit before expanding its
operand, so last-node queries observe the actual special node. Its expanded
tokens are retained at creation and converted to bytes at shipout with the live
escape character and control-sequence printing rules. Raw byte characters are
preserved. Each shipped copy captures its own immutable payload, exposed by
`ShippedPage::specials`; this does not interpret backend instructions. Native
article PDF compilation explicitly rejects uninterpreted specials.

The same `\special` and `\special shipout` behavior is available inside a source
math list. The whatsit is a zero-size math passthrough, its operand expansion
sees node type `9` through `\lastnodetype`, and a deferred shipout payload
expands with the live meanings at output time. `\noboundary` is a no-op in math
mode. `\setlanguage` reports TeX's illegal-mode diagnostic and leaves its
following token unread when the current mode is math, display math, vertical or
internal vertical; with recovery enabled it continues after the diagnostic.
Read-only runtime and PDF-last queries use that same illegal-mode diagnostic in
math and after discarding the query continue the formula without adding a math
node. `\shipout` inside a source math list scans and ships its box through the
normal shipout path without adding a math node. Destructive operands consume the box
register, copies preserve it, and a constructed box body temporarily suspends
the math nest before the formula resumes. Outside source math, math-only
primitives and encoded math commands (`\overline`, `\underline`, `\mathchoice`,
`\vcenter`, atom classes, styles, fraction and limit controls,
`\left`/`\right`/`\middle`, `\mkern`/`\mskip`, `\nonscript`, `\mathaccent`,
`\radical`, `\delimiter`, `\mathchar`, and superscript/subscript scans) follow
TeX's missing-math-shift path: recovery inserts `$` and replays the command,
while strict jobs stop on `Missing $ inserted`. `\eqno` and `\leqno` outside
math and in inner math report TeX's illegal-mode diagnostic in both modes;
recovery discards the primitive and continues. Strict source math also uses
TeX's canonical messages for misplaced limit controls, missing delimiters,
double scripts, ambiguous fractions, and a missing second display shift. Other
mode-sensitive math commands retain their TeX diagnostics; inner-math `\halign`
reports its illegal-mode error and discards the primitive, while remaining
box/list operations and unrestricted page building still have explicit gaps.

`ShippedPage::display_list` returns bounded positioned `ShippedItem` values for
glyphs, rules and specials, retaining font identities, ligature components and
source origins. Coordinates are integer scaled points relative to the root
box's top-left, before paper/driver offsets; x increases right and y down.
Nested shifts, running rules and cumulative glue rounding are applied during
traversal. The portable position golden was independently captured from e-TeX
DVI, as documented in `conformance/fixtures/shipout/README.md`.

The standalone `Type1Font` reader validates segmented binary PFB programs,
preserves original clear/encrypted/trailer bytes, and exposes bounded literal
metadata and encoding tables without executing arbitrary PostScript.
`decode_program` decrypts eexec/lenIV data once, then executes named charstrings
lazily into exact cubic design paths, sidebearings and advance vectors.
Subroutines, standard flex design curves and seac composition execute with
explicit resource bounds. Native unhinted rasterization applies the complete
FontMatrix and shares the existing coverage renderer. Grid fitting, arbitrary
PostScript/OtherSubrs and unrestricted source-page font selection remain unfinished.
See [TYPE1.md](TYPE1.md) for the API, usable CLI and exact limits. The unchanged
CMR10 regression fixture retains its complete AMS license.

This is source page/output execution, not a complete unrestricted TeX
typesetter. Source paragraphs now build exact-width lines with optimal breaking,
shapes, explicit discretionary alternatives and proper mode/hook boundaries;
see [SOURCE-PDF.md](SOURCE-PDF.md). Source mathematical lists, migrating
adjustments and insertion classes connect to the same page builder. `source-pdf` turns
executed shipouts into real pages using explicit TFM/Type1/encoding bindings,
original embedded programs, logical Unicode and per-shipout driver offsets.
The optional bounded dvips backend executes explicitly supplied tex.pro and
header programs, then native page/paint procedures. Its real standard article
workloads include ordinary and mathematical text, stock `longtable` with
repeated headers and footers, and Hyperref with PDF links, destinations and a
flat outline. General PostScript, other special forms and full dvips batching
remain open. Unsupported operations fail before publication. [SOURCE-PDF.md](SOURCE-PDF.md)
documents the CLI and reusable Rust API. The native article pipeline remains separate.

Immediate stream writes are expanded, staged in memory, and visible to numbered
read streams within the same job. `SourceMap::generated_files` carries their paths,
text, and origins; `stream_sources` distinguishes data snapshots, while
`generated_sources` identifies executed snapshots of this job's staged outputs.
Closed generated sources shadow stale host contents and execute through normal
input frames, lazy catcodes and EOF hooks. Rewrites retain earlier snapshots and
macro origins. Lookup uses job-root output identity and TeX's default input
extension search: names ending in a known input suffix (`.tex`, `.fd`, `.cls`,
`.sty`, `.ldf`, `.clo`, `.def`, `.bbl`, `.aux`) match only as written, while
other names try `<name>.tex` before the exact name. Still-open output input
fails explicitly, because host stdio buffering does not define a portable
visible prefix.
Native jobs validate every destination and stage all files before publication.
A returned filesystem error triggers recovery of earlier outputs. Background
editor compilation and trace are read-only. See
[publication and recovery](SOURCE-PDF.md#geometry-publication-and-limits).

If a second `\input` terminates an unbraced filename, the first file runs
before TeX looks up the second command again. For example, a definition in
`first.tex` can change the meaning of the second `\input` in
`\input first\input second`. The same rule applies while scanning filenames
for numbered streams.

Input filename scanning discards quote characters, preserves spaces inside
quoted/braced names, balances interior category-1/2 characters and accepts other
character categories without executing them as document tokens. A control
sequence terminates an unbraced name even with an unmatched quote; missing
group/quoted EOF delimiters fail before loading a source. Internal grouped
trailing spaces remain filename content. Canonical Windows lookup currently
uses ordinary Windows path normalization for ordinary requests, even when the
parent/root is stored as a canonical verbatim identity. Explicitly verbatim
requests preserve their literal suffixes. Rust's standard path API normalizes
absent output destinations too, keeping collision checks consistent with lookup.

In recovery mode, a missing stream number becomes zero. A missing `to` in
`\read` leaves the target available to the assignment. When a numbered
read meets an outer command, recovery inserts a space and a closing brace
within the read. It checks the rest of the line for invalid characters.
The caller never executes the forbidden command. Literal `\readline` keeps
the input characters. An unbalanced write that closes early discards its
unexpanded tail.

Native article streams use UTF-8 text. INITEX byte-range printing uses TeX's
`^^` notation for nonprintable characters. Raw classic 8-bit input encoding is
still unfinished. Source profiles execute deferred open/write/close nodes at
shipout. Simultaneous writers to the same file, shell writes, and complete ordinary auxiliary-file
stabilization workflows remain compatibility gaps. Staged immediate
reads are unbuffered, rather than emulating a host C library's buffering.
By default, existing input dependencies remain protected against output
replacement. Source-format callers may explicitly declare exact replaceable job
artifacts through `InputProvider::managed_output`, `MemoryFiles::manage_output`,
`LocalFiles::manage_output` or repeatable CLI `--managed-output` arguments.
Earlier auxiliary text snapshots retain their source spans, while later reads
execute the staged replacement. Size-only metadata probes honor the same explicit
capability; byte-loaded fonts, saved-format dependencies, the main input and the
primary PDF remain protected. Suffixes never grant replacement permission.

Both MD5 names expand to 32 uppercase hexadecimal tokens with category
code 12. The braced string is fully expanded and printed with TeX's
string conversion rules. Classic-byte mode hashes the resulting bytes
including NUL. Unicode mode encodes the string as UTF-8 and hashes the
prefix before the first NUL. Expanded strings are limited to 1 MiB.

With pdfTeX compatibility, the four string conversions expand a braced
token list like `\special` and convert control sequences and characters with
TeX's current escape character. `\pdfescapehex` emits uppercase two-digit
hexadecimal bytes. `\pdfunescapehex` ignores non-hex bytes, accepts either
hex case and pads an odd trailing digit with a zero low nibble.
`\pdfescapename` drops NUL and escapes bytes outside 33–126 plus `#`, `%`,
`(`, `)`, `/`, `<`, `>`, `[`, `]`, `{` and `}` as `#XX`.
`\pdfescapestring` escapes `(`, `)` and `\` and writes three-digit octal
escapes for bytes outside 33–126. Classic-byte tokens retain their byte
values; Unicode scalars above U+00FF use the same UTF-8 byte conversion as
specials. Output bytes become category-12 tokens, except byte 0x20 becomes a
space token. Converted input bytes and output are each limited to 1 MiB.
These primitives are available only when pdfTeX compatibility was enabled or
restored from a saved format.

An optional case-insensitive `file` keyword selects raw file input. Both
modes end the filename at the first NUL. Classic-byte mode strips double
quotes and requires the resulting filename bytes to be valid UTF-8 for
the host. Unicode mode passes quotes through to the host. Input lookup follows the
same known-suffix rule: names ending in `.tex`, `.fd`, `.cls`, `.sty`, `.ldf`,
`.clo`, `.def`, `.bbl` or `.aux` stay exact, while other names try `<name>.tex`
before the bare name. Closed staged outputs supply the exact bytes that Latech
would publish,
including its LF line endings. A still-open staged output raises a
diagnostic. Missing files expand to no tokens. Empty files expand to the
MD5 of zero bytes. Physical checksum reads count against the job's
binary input limits. An explicit managed-output grant permits replacing
the previous file after a checksum query. A primary PDF, a retained
format input, or a file used as an ordinary binary resource stays protected.

On Windows the native provider reads the real DOS null device for `NUL`/`nul:`
and qualified aliases. On Unix, `/dev/null` has zero byte length, empty binary
contents, and empty text, matching pdfTeX's metadata, checksum, and input
probes; POSIX expl3 uses it to detect the platform. Verbatim paths and names
with extensions remain ordinary file probes; null-device output is explicitly
unsupported.

Macro arguments match token delimiters before paragraph rejection. A literal
`\par` may be a delimiter, while a `\par` alias is valid as a non-long argument.
Backtick integer lookahead expands the following token before consuming an
optional space. Shorthand definitions temporarily bind their targets to ordinary
relax while scanning values; font definitions temporarily bind to nullfont.
The separate noexpand command preserves the original control token in saved lists
and on back-input, but `\let`/`\futurelet` snapshot its current relax257 meaning.
Copied/protected token lists retain their own semantics and are not relax257.
An escaped character with category space retains that character's control-symbol
identity: `\~`, `\!`, and `\ ` stay distinct when the first two characters
have category 10. Following spacer tokens still follow TeX's skip-blanks state.

Character tables have classic byte defaults plus explicit Unicode case mappings.
The native article painter rejects table changes it cannot implement. The
source-typesetting path executes classic mathcodes through its real math list.
`\mathchardef`, its aliases, and `\mathchar` retain encoded class/family/slot
identity and select actual family-font slots in source math. The scoped
family tables, scripts, operators and limits use TFM metrics and parameters;
see [source mathematics](SOURCE-PDF.md#source-mathematics) for its runnable
example and remaining limits.
`\mathaccent`, `\delimiter` and `\radical` have distinct nonexpandable primitive
identities for source definitions, snapshots and meaning inspection. Delimiters
and radicals execute through the source math list with actual font metrics, as
do math accents with their skew/variant and script-transfer rules. The native
symbolic math renderer remains a separate frontend.

In source paragraphs and restricted horizontal lists, `\accent` takes the
accent glyph from the current font. Intervening assignments can select a
different font for the base character. The engine honors `\global` and
`\afterassignment` during that scan. In a formula, recovery reports a text
accent and processes it as `\mathaccent`.

Source math accepts `\vrule` with the usual rule dimensions. Explicit height
and depth contribute to the size of surrounding variable delimiters.

Source `\left`, `\right` and e-TeX `\middle` execute real delimiter groups.
Each middle boundary finishes its current fraction segment, unsaves that group
and starts the next one before queued `\aftergroup` tokens execute. The completed
fenced expression is an inner atom. `\currentgrouptype` reports the actual
modeled source groups: bottom/simple (0/1), ordinary/adjusted hbox (2/3),
vbox/vtop (4/5), alignment/noalign (6/7), output (8), math field (9), discretionary part (10), explicit
group (14), math shift for inline/display/equation numbers (15), and left/middle
group (16). Box group codes retain
the source context independently of their existing closure/mark handling. The
native frontend's artificial scope is modeled as simple group 1; this does not
claim implementation of every e-TeX group or semantic mode.

`\showgroups` reports the group stack with opening lines and the active
group's parameters. `\showifs` reports the conditional stack, including
the branches of nested `\ifcase` and `\unless` tests.

## Directional paragraphs and displays

Use `\parshapeindent` and `\parshapelength` to query a line. The flat
`\parshapedimen` index alternates between its indent and width. A positive
`\lastlinefit` scales the preceding line's finite glue adjustment
for an eligible final line. A value of 500 applies half the adjustment.
Values of 1000 or more apply the full adjustment. Scoped
`\interlinepenalties`, `\clubpenalties`, `\widowpenalties` and
`\displaywidowpenalties` control page breaks between lines.

Outer `$$` displays interrupt the current paragraph without resetting its shape,
use the packed final line for `\predisplaysize`, and initialize display width
and indentation before `\everydisplay` runs. Output routines suspend and
restore pending math independently of paragraph state. `\eqno` and `\leqno`
enter a separate text-style math group with `\everymath`; TeX's packing rules
place fitting or detached numbers and select normal/short display glue. Closing
the display resumes the horizontal paragraph without indentation or another
`\everypar`. Horizontal display alignments and migrating adjustment/insertion
material use their source execution paths described here.

With `\TeXXeTstate=1`, the pairs `\beginL` and `\endL`, or `\beginR` and
`\endR`, select explicit writing directions. Paragraph lines close and
reopen nested runs across breaks. The display uses the preceding line's
direction, margins and glue setting. In a right-to-left span, equation
numbers change sides and the math itself stays left-to-right. The engine
measures the visible end of each run without copying the line. Shipout
resolves the runs before placing glyphs, rules, leaders and specials and
executing deferred writes. This requires explicit direction controls.
Automatic Unicode bidi resolution and contextual shaping remain open in the
source TeX engine. The separate native article profile applies bounded
canonical combining-class ordering of accepted U+0300–036F marks followed by
default-feature GSUB substitutions (single, multiple, alternate, ligature,
contextual/chaining and reverse-chaining), GDEF glyph and mark classes with
nonzero lookup flags, horizontal GPOS `kern` pair positioning, GPOS `curs`
cursive entry/exit attachment with chain propagation and GPOS `mark`/`mkmk`
mark-to-base, mark-to-ligature and mark-to-mark attachment; see
[article text](ARTICLE.md#documents-and-text).

The native clock defaults to UTC. A provider can supply a validated `JobClock`;
the TypeScript wrapper supplies local wall-clock fields once per compile, and
direct WASM ABI requests without one use the epoch because the module has no
clock imports. The executing engine reports `\eTeXversion` 2 and `\eTeXrevision` .6,
including when restoring older snapshots. These values identify the language
target. A saved format retains the meanings it captured. Rebuild older
formats to pick up newly installed primitives. See the [e-TRIP
results and remaining gaps](CONFORMANCE.md).

## Source horizontal alignments

`\halign` executes raw preambles, independently scoped entries and real rows.
Template token categories and physical origins remain retained, with one-step
`\span` expansion during preamble scanning. The live raw scanner intercepts
cell delimiters across template, macro-argument and operand scanners; an
absorbed template end fails explicitly. `\omit`, spanning entries, periodic
preambles, captured `\tabskip`, `to`/`spread`, `\crcr`, `\everycr` and
`\noalign` use their TeX execution order. Alignment and noalign groups report
codes 6 and 7. A spanning entry retains its group until the real cell ends.

Rows remain unset while widths and span constraints are collected. Finalization
resolves null columns and spanning widths against the common prototype, then
uses the prototype glue ratio for every row. Effective span gaps retain their
individual integer rounding. Running rules, migrated adjustments, insertions,
marks and deferred writes retain their ordinary list behavior. An otherwise
empty outer display admits an alignment and resumes with its real indentation,
display skips, penalties and paragraph state.

The shifted final-rule behavior in TeX's display alignment follows the actual
linked tail: later material can become children of its rule wrapper while the
wrapper's dimensions stay unchanged. Transient aliases are resolved into
immutable trees when constructing, copying, capturing a format or shipping a
page. Retained pages and separate restored jobs cannot mutate each other.
Direct destructive unpacking of a still-live rule wrapper remains explicitly
unsupported. Existing nesting, node and token budgets apply.

`\valign` executes vertical entries in a horizontal alignment nest. It uses the
shared preamble, periodic-template, span and glue resolution paths, folds each
entry's depth into its height and resolves shared vertical extents. Vertical
mode starts a paragraph, including `\everypar`, before the backed-up primitive
executes. Math mode rejects this command. Entry paragraph resets, horizontal
`\noalign` material, running rules and retained immutable copies keep their
ordinary source-list semantics.

The unchanged installed article class now executes the exercised title,
multiple-author, tabular, paragraph-column, multicolumn and mathematical-array
paths. This does not establish support for arbitrary alignment or package
workloads. Manual evidence includes exact actual-pdfTeX DVI geometry and state
messages, successful real format dump/reload, invalid-output preservation,
source origins, immutable formats, exact token limits, and rendered PDF pages.
During initialization, explicit vertical boxes and alignment entries build their
paragraphs. Top-level paragraph layout requires the source-typesetting opt-in.

## Font metrics and restricted lists

The dependency-free TFM reader validates tables, character metrics, ligature/kern
programs, boundary programs, larger-character links and extensible recipes.
Scaling uses TeX's integer conversion, including its low-bit loss at large sizes;
font slant remains an unscaled parameter. Font parameter mutation is global,
and only the most recently loaded font can gain parameters, on reads or writes.
Aliased selectors share font state; frozen font tokens retain identity through
public binding changes. Missing TFM/nullfont glyphs produce located warnings and
no glyph node, while still affecting spacefactor and ligature boundaries.

Packing, register reads and glue setting retain scaled-point geometry. Empty
boxes remain distinct from void registers. Destructive reads obey assignment
levels, and intimate width/height/depth changes are global without repacking
children. Copies share immutable child lists but have independent headers.
Resident-font boxes paint through positioned PDF glyphs/rules; rules, glue and
empty boxes retain source placeholders that are never embedded as text glyphs.

`\vsplit` selects a TeX vertical break, packs the returned part to the requested
height with `\splitmaxdepth`, and replaces the source register at its existing
assignment level. Equal costs select the latest candidate. Glue/kern eligibility,
finite and infinite stretch, penalties, depth correction, leading discardables
and `\splittopskip` follow TeX's rules. The remainder is naturally packed with
the maximum dimension as its depth limit. Repacking does not run `\everyvbox`;
a surrounding `\setbox` completes its callback after updating both registers.
Infinite glue shrink encountered by selection is a located fatal error.

`\mark` and `\marks` capture live expanded lists and preserve protected/noexpanded
tokens, literal parameters and `\the` contents. Getters replay these normally,
so a protected command can resolve a later definition. Classes 0–32767 use sparse
storage; singular and plural primitives stay distinct while class zero shares
data. Each split clears previous results, including void/type-error cases, then
records only extracted top-level marks. Leading remainder marks survive pruning.
A direct hbox in a restricted vertical list migrates marks after the box; stored
and copied hboxes keep them internal. Source page execution updates genuine
classed top/first/bottom page marks. The separate native article profile still
rejects page mark queries and outer mark insertion.

TFM character codes are font-local bytes, not Unicode scalars. Metrics-only TFM
fonts can execute and be measured, but their boxes cannot be painted without a
matching visual face and encoding. Such painting fails explicitly. The source
PDF driver now accepts explicit Type1 program/encoding/Unicode bindings;
the native article box frontend continues to require its resident face. The
`latech-serif` face and its sizes use the document's embedded TrueType font.
Additional loaded TrueType faces have metrics but multi-face PDF painting is
still pending. Math and frontend style commands inside restricted boxes,
full math and adjustment lists, and unsupported mode/list combinations remain
unfinished. Native font profiles alone do not establish complete NFSS compatibility.

## Hyphenation data

INITEX executes `\patterns` and `\hyphenation`. Global language tables use current
lccodes, live macro expansion, period sentinels, alternating digit weights and
TeX's 63-symbol truncation. Protected macros expand in this scanner. Exceptions
override patterns, including an empty break list; later exceptions replace earlier
ones. A bad pattern token, zero lccode, or duplicate pattern stops execution by
default. With noninteractive recovery enabled, `\patterns` skips the bad token,
keeps a zero lccode as a boundary marker, or replaces the old pattern weights.
Each recovery reports an error.

When `\hyphenation` encounters a character with zero lowercase code,
recovery reports `Not a letter` and skips it. An improper token also
produces a diagnostic. In both cases the scanner keeps the rest of the
word, including explicit breaks. Strict execution stops at the error.

Effective table languages clamp values outside 1–255 to zero; the stored
`\language` integer stays unchanged.

The sparse sorted-edge trie is written from scratch. `hyphenation_points` returns
candidate UTF-8 byte offsets and immutable definition origins with normalized
1–63 minima; `hyphenation_statistics` reports storage. Queries do not freeze
construction. INITEX freezes the pattern trie when it enters its first
hyphenating paragraph pass or dumps a format. A later `\patterns` reports an
error. With noninteractive recovery enabled, the engine discards its unexpanded
argument and continues. `\hyphenation` can still load exceptions. Source
paragraphs identify eligible second-pass words after glue, including original
ligature components and TeX's 63-character prefix boundary. Font-aware
reconstitution executes actual lig/kern programs and synchronizes broken and
unbroken branches, including implicit boundaries and the 127-node replacement
limit. Lazy paragraph language transitions and explicit `\setlanguage` whatsits
capture normalized language/minima without changing the stored language
parameter. Box copying, unboxing and semantic shipout preserve these nonpainting
nodes. These tables persist in native format snapshots. Native article paragraphs
use their own layout path.
Storage is bounded at one million trie nodes and 100,000 exception words.

## Bounds and performance

Shared existing limits: 16 MiB accumulated text/binary input, 256 text source entries, 32 active
files, 128 execution-frame/conditional/scanner depth, two million raw token steps
for document execution and 64 million for initialization, and 4,096 consecutive
macro expansions without delivering a token to an execution scanner. Valid
assignments count as execution progress; both pure expansion and executed loops
remain bounded. `initex` and `expand` accept an explicit `--max-tokens` budget,
up to 1,024 million steps; input, storage, depth and loop guards still apply.
The CLI reports initialization consumption and open read-stream positions on
failure. Large real Unicode table construction needs an explicit larger budget.
Nested integer expression depth
is 32. The maximum literal integer magnitude is 2,147,483,647.
Scanned dimensions use 65,536 scaled points per TeX point and have a maximum
magnitude of 1,073,741,823 scaled points. Direct `\advance` operations can
store sums across the full signed 32-bit range. Sums outside this range stop
execution. Dimension and glue register indices run from 0 to 32,767.
Expressions can nest 32 levels deep. `true` units remain explicitly unsupported until magnification exists.
The article/math frontends supply resident font metrics for `em`/`ex`; font
measurements restore through TeX group undo. A font lacking usable x-height
reports an error when `ex` is requested. Raw expansion uses default CMR10
measurement values until the host configures them; it does not run the document
renderer’s font-selection operations.

Horizontal packing appends an `\overfullrule` marker when finite shrink
cannot absorb the excess width, the remainder exceeds `\hfuzz` and the
marker width is positive. Its height and depth follow the packed box.
Unboxing retains the marker. Measuring an alignment preamble and assigning
widths to unset cells do not create markers. Full overflow warning
diagnostics remain open.

Font faces/instances are capped at 1,024, parameters at 2,097,152 per font, and
parameter slots at 4,194,304 across a job. This permits actual expl3 font-backed
integer arrays while rejecting excessive storage with source locations. Selected font
sizes are positive and below 2,048pt. Active box construction and serialized
format graphs each allow 32 levels. Repacking existing boxes can produce
trees up to 40 levels deep at runtime. A PGFPlots legend inside a floating
figure can require 34 levels. The MSVC CLI reserves 8 MiB of stack so
unoptimized builds can report depth errors before exhausting the default
Windows stack. A library caller sets its own thread stack size.

Restricted lists allow 131,072 nodes and two million accumulated
node insertions. Painting additionally caps each box at 262,144 visited nodes
and each document at two million, including repeated visits to shared children.
These guards reject recursive/copy expansion explicitly rather than exhausting
the stack or allocating unbounded display lists.

Resource/passed-target counts and per-resource options/declarations are capped at
256; option/hook queues at 65,536 tokens; messages at 16 KiB; cumulative nonfatal
messages at 256 in document jobs and 4,096 during initialization. Token/count
register indices are 0–32767. Failures preserve existing
native output files.
Outstanding delayed `\aftergroup` tokens are capped at 262,144 across active
groups; raw categories and origins remain retained within that finite storage.

Names remain interned, macro/token bodies shared, and input lazy. Resource identity
uses hash lookup; no third-party dependency or external engine was added.
Macro definitions record which parameters their compiled bodies reference. An
unused mandatory undelimited argument still passes through the same category,
brace, paragraph, outer-command, provenance and token-budget checks, but its
tokens are not retained. Mixed argument lists share one empty token slice for
unused positions; bodies without references avoid the argument vector entirely.
Delimited operands and the first optional operand retain their existing capture
paths. Definitions, aliases and in-memory formats share the immutable usage mask.

Native CLI diagnostic batches lazily reuse line indexes by immutable source-file
identity, including expansion notes. Retained line-offset vector capacity is
limited to 4 MiB and 64 entries per batch; source text is borrowed and hash-table
metadata is additional. Oversized or excess snapshots use transient indexes.
This keeps distinct generated snapshots separate even when they share a path,
and preserves message order and output publication behavior.

Expansion provenance preserves call IDs in creation order. Native jobs share
exact macro definitions by name, byte span, and ancestry. WASM uses packed
inline records to fit dense definitions within its 36 MB trace budget. Each
arena counts packed records, wide span endpoints, and any definition lookup
against the space of one million unpacked records. Format snapshots store
expanded records and cap initialization provenance at one million entries.
Expansion provenance shares identical source contexts and reuses a completed
self tail context when no pending execution state refers to it. Live nested
calls retain distinct contexts.
Local macro/control, count, category and token-register assignments save one
original value per identity per scope. Nested groups save independently, and
global assignments update the saved values so later local changes restore the
latest global state. Repeated initialization table updates do not retain every
intermediate token array until group close.
Fonts can still be parsed once and reused by persistent callers. Source formats
can now be reused in memory; the native PDF bootstrap still executes on each
compile. Disk snapshots and incremental execution remain future work.
Measurements describe supported workloads only and establish
no speed advantage over a full LaTeX engine.

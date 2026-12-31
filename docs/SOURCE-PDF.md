# Executed source pages to PDF and DVI

`source-pdf` executes actual TeX source, retains its shipped boxes and paints
their positioned glyphs, rules, raster images, and imported PDF pages into a
deterministic PDF. The Blood implementation includes the tokenizer, expansion engine,
TFM interpreter, Type 1 reader and PDF writer. It runs without an external
TeX engine or font library.

Source paragraphs now use optimal TeX line breaking and genuine horizontal and
vertical mode transitions, with font-aware automatic hyphenation and captured
paragraph language transitions. Inline source mathematics now uses actual TeX
math lists and TFM family metrics. Outer displays integrate paragraph interruption,
equation numbers and page output. Complete mathematics, document execution and
backend specials remain open. The native `compile`
article profile is a separate frontend.
Successful editor scanning or semantic shipout does not establish PDF support.
Release archives are packaged and verified with
`blood run latech.scripts.release.main`; see [release packaging](RELEASES.md).

Source lists retain `\leaders`, `\cleaders` and `\xleaders` as ordinary glue
with an immutable box or rule pattern. Horizontal, vertical and math lists use
TeX's integer placement and rounding tolerance; rule leaders fill the complete
glue extent. Leader glue keeps its normal break, `\lastskip` and `\unskip`
behavior. Repeated boxes suppress deferred stream operations and retain each
executed special. Nonempty specials require a PDF backend that supports them.
Saved native formats retain the patterns and their shared box identities.

## Build a paper

```sh
latech build paper.tex
latech build "Field Report.tex" -o report.pdf
latech build paper.tex --texlive-root D:/texlive/2026 --verbose
```

Run `latech build` inside a project, pass a directory, or name the main file.
For a directory, Latech chooses `main.tex` or the only top-level `.tex` file.
If there is no `main.tex` and several files remain, name the main file explicitly.

Latech reads installed sources, metrics and fonts without launching TeX or
downloading packages. It checks `--texlive-root`, then `LATECH_TEXLIVE_ROOT`,
then TeX Live's `bin/<platform>` on `PATH`. An explicit installation root
must contain `texmf-var` and `texmf-dist` with their `ls-R` indexes. On
Linux it also recognizes Debian's split installation under `/var/lib/texmf`
and `/usr/share/texlive/texmf-dist`. Use `-I directory` for project resources.

In an installation, text and image searches prefer
LaTeX over generic TeX and follow `ls-R` order within each namespace. For
example, `ot1.cmap` resolves to the same file as in the local pdfLaTeX run.
Standalone `--texmf-tree` roots still report ambiguous matches. Font
resources retain the stricter lookup rules in both modes.
Only the installed trees participate in the stock
kernel capture. To choose a saved format, pass `--format saved.ltf`.

### Choose a build engine

```sh
latech build paper.tex --engine auto
latech build paper.tex --engine blood --no-cache
latech build paper.tex --dvi -o paper.dvi
```

`--engine` overrides `LATECH_ENGINE` for one invocation.

- `auto` is the Linux default. For standard PDF builds it tries the
  workspace's native CVM accelerator. If CVM fails or the generated files
  still change after three passes, Latech retries the document with Blood.
- `blood` selects the portable engine. It is the default on other platforms.
  Automatic mode uses it directly for DVI, saved formats, daemon jobs,
  `--verbose`, `--biber` and custom pass or token limits.
- `cvm` requires an eligible Linux PDF build. It reports an error if it
  cannot complete the job. Use this mode to check CVM compatibility.

CVM stages its passes in a private temporary directory. A normal build
leaves existing auxiliary files alone and reads a supplied BBL. This
includes [REVTeX jobs](#build-a-journal-article) that create a notes
database for BibTeX. Use `--bibtex` to rebuild and publish the BBL and
BLG alongside the PDF.
Set `LATECH_TIMINGS=1` to see which passes resumed a preamble, when
CVM ran BibTeX and why it retried with Blood.

### Check format reuse

Set `LATECH_BUILD_STATUS=1` for a short account of the work done on stderr.

```sh
LATECH_BUILD_STATUS=1 latech build paper.tex --fresh
LATECH_BUILD_STATUS=1 latech build paper.tex --no-cache
```

On Linux, look for `CVM format created` on the first run and
`CVM format reused` with the same 32-digit hexadecimal key on the second.
Blood reports `Blood format created` or `Blood format reused` when it
initializes a stock format. An automatic retry can report both engines.
Each successful native BibTeX run adds a line such as `CVM ran native BibTeX`.
A build that skips a step emits no status for it.

### Set the job clock

Both build engines use one clock across all passes. `SOURCE_DATE_EPOCH`
sets `\pdfcreationdate` from Unix seconds in UTC. Set `FORCE_SOURCE_DATE=1`
as well to give `\year`, `\month`, `\day` and `\time` that same date and
minute. Otherwise those registers use the local wall clock.

```sh
SOURCE_DATE_EPOCH=951827696 FORCE_SOURCE_DATE=1 latech build paper.tex
```

This sets `\pdfcreationdate` to `D:20000229123456Z` and `\time` to 754
minutes after midnight on 29 February 2000. CVM checks the clock values
the preamble used before restoring it. A changed value can require a new
preamble even if the source is unchanged. Explicit register assignments
in the document still take effect.

The stock LaTeX kernel saves the creation date in `\c_sys_timestamp_str`
at startup. CVM can [refresh that value](PERFORMANCE.md#cvm-preamble-reuse-on-2026-12-29)
on a private copy if the preamble never inspected it. A preamble that
copies the date with `\let` or `\edef` needs a fresh pass when it changes.

### Type 1 fonts in CVM

CVM embeds a subset of supported Computer Modern and CM-Super Type 1
programs. It keeps the glyphs used by the document, `.notdef`, hints and
all font subroutines. For composite programs that use `seac` or a font
layout the subsetter cannot verify, CVM keeps the full program.

For a subset with a recognized 256-entry encoding array, CVM also removes
entries for discarded glyphs. It checks glyph names after re-encoding
and keeps every original code for each retained name. If the encoding
uses a different layout or has duplicate or out-of-order codes, CVM
leaves the encoding unchanged.

### Font lists for pages and forms

CVM lists the fonts used by each page and each native `\pdfxform`.
Pages can share a font program even when their font lists differ.
When a page and a form refer to the same set of embedded fonts, CVM
can also share their font dictionary, including for escaped PDF names.
To inspect just the first page, run
`pdffonts -f 1 -l 1 paper.pdf`.

A raw PDF literal can refer to a font first typeset on a later page.
CVM keeps possible references, including names with PDF escapes. A
string that looks like a font selection can leave extra fonts in the
list. A form or Type 3 glyph in a raw `\pdfobj` stream can inherit its
caller’s fonts. When CVM sees a possible raw stream it keeps all fonts
available on every page and form. A metadata string like
`<< /Meta <<>> /Note (a stream of text) >>` keeps the per-page lists.
A literal `>> stream` sequence or a possible PDF comment before
`stream` can still retain extra fonts. Native PNG and JPEG images
do not trigger this fallback.

### Format and project caches

The first stock PDF build executes `pdflatex.ini`. A DVI build uses
`latex.ini`. The two engines keep separate formats. CVM keys its format
by the executable, initializer, TeX tree indexes and LaTeX kernel.
Blood checks the format, engine identity, tree order, indexes and
captured inputs. Use `--fresh` after changing the installation or adding
unindexed overrides. It rebuilds the stock format and skips project caches.
Use `--no-cache` to skip persistent preamble, auxiliary and finished-result
reuse while retaining the installed format. Neither flag prevents the
engine from sharing work across passes of the same build.

The default location is `%LOCALAPPDATA%/Latech/Cache` on Windows,
`~/Library/Caches/latech` on macOS and `$XDG_CACHE_HOME/latech` or
`~/.cache/latech` elsewhere. Set `LATECH_CACHE_DIR` to an absolute path
to move it. An empty value disables disk caching. Keep this location private.
On Linux, automatic Blood format reuse requires an unprivileged process, a mode
0700 format directory and a mode 0600 regular file with one link. On macOS,
use an explicit `--format` to reuse a saved snapshot.

On Windows the CLI calls the built-in Kernel32 and Advapi32 APIs because
POSIX permission bits cannot describe Windows access controls. It pins the
directory chain on a fixed local drive and rejects junctions and other
reparse points. It checks the owner and discretionary access list on the
cache root, its `formats` directory and the single-link file. Only the current
user, LocalSystem and the local Administrators group may own the objects or
receive access. The directories must pass permissions to child files.
The CLI checks these permissions again after reading the snapshot.
If it cannot establish private access, it captures the format in memory.
It never changes existing permissions. These checks cover the stock format
only. The Linux project output cache remains separate.

### Preamble reuse and timings

During a multi-pass `latech build --engine blood`, Latech can resume the interpreter
near `\begin{document}`. The literal text suggests where to take a snapshot.
TeX still processes every token under the active category codes. All
passes share one [job clock](#set-the-job-clock). A new build can reuse a saved preamble and
auxiliary files after a body edit. Set `LATECH_PREAMBLE_CACHE=0` to
disable persistent preamble and auxiliary reuse.

Before resuming, Latech checks the preamble's input requests in order
against the next pass. These include unsuccessful lookups, file contents
or sizes as requested, and output permissions. If an answer changes,
Latech restarts the pass from the format. It also runs a full pass if the
interpreter cannot stop safely or the input record exceeds 16,384 requests
or 32 MiB. The token budget includes work done before the snapshot.
`source-pdf --rerun` runs each pass in full.

If the first pass would repeat exactly, Latech can render it and count
the repeated pass toward `--max-passes`. To do so it must also validate
the remaining requests against the files just generated and the current
disk state. A changed input can make another execution necessary even
when the preamble still matches.

Set `LATECH_TIMINGS=1` to see setup, pass, rendering and publication
times on stderr. Look for `preamble validated` when Latech checks a
snapshot and `repeats pass` when it skips an execution. The reported
`build total` includes intermediate work such as BibTeX. It excludes
process startup, shutdown and the separately reported time to save
a finished result.

### Reuse finished builds

On Linux, set `LATECH_BUILD_CACHE=1` as an unprivileged user to let
`latech build --engine blood` save a successful PDF and its messages in the private
`results` directory under the cache root. Treat these files as private
project data. The directory uses mode 0700 and each entry uses mode
0600. A new result for the same source path replaces the previous one.
Each entry allows up to 128 MiB of PDF data, 8 MiB of metadata and
messages combined, and 65,536 watched paths.

An identical command can republish the PDF and replay the messages
without running TeX. Latech checks the source, flags, working directory,
executable and format identity, search roots, TeX tree indexes and output
permissions. It rechecks file identities and contents, including
bibliography inputs, and verifies that missing paths still fail the
same way. Touching a dependency or adding a local file that shadows an
installed one triggers a rebuild.
Automatic BibTeX, automatic Biber and supplied BBL files are eligible.

For the stock format, the snapshot must already exist and its change time
must be more than 50 ms old, or more than 3 seconds old for whole-second
timestamps. A fresh installation can therefore need one build to capture
the format and another to save the finished result. A hit checks the
private snapshot's identity without decoding it. An explicit `--format`
is decoded before the result check.

Latech compares the initial values of clock registers observed on any
pass. A document that prints `\time` can reuse a result only when the UTC
minute of the day matches. Reading an exact creation date prevents
reuse. The stock kernel may store its startup timestamp if nothing
consults it. A custom format has no such exemption.

`--fresh`, `--verbose`, forced `--bibtex` or `--biber`, explicit interaction
settings and the dvips backend bypass finished results. An output that is
a symbolic link or has multiple hard links also bypasses reuse. The usual
publication checks still apply.

With `LATECH_TIMINGS=1`, look for `Build result reused` and the number
of checked paths. The original pass count and bibliography messages can
appear even when no pass ran. See the
[local check](BLOOD-SCRIPTS.md#check-finished-build-reuse-on-linux)
and [measured costs](PERFORMANCE.md#linux-build-result-reuse-on-2026-12-27).

### References and bibliography

The default build reruns until generated files stabilize. It follows
bibliography instructions in generated AUX files and runs native classic
BibTeX in memory when the BBL is absent. A supplied BBL takes precedence,
even if it is stale. Use `--bibtex` to regenerate it and publish the BBL
and BLG. A successful build reports bibliography warnings once, after
convergence. Use `--verbose` to see the final style messages, engine
messages and expansion notes.
A location marked `[in memory]` names the version used during this build.
For example, a warning in a generated `.bbl` can point to a file that has
never been saved to disk.

The document budget defaults to 160 million raw tokens per pass. Adjust
`--max-tokens` and `--max-passes` for larger projects.

Only the PDF is published by default. Existing auxiliary files can supply
initial values. Generated files, including arbitrary `\openout` streams,
stay in memory. For a job that must write those files to disk, use
[`source-pdf` with explicit output grants](#resolve-references-and-bibliographies).
TeX output streams reject a symbolic link at the destination.

A class can read and rewrite a file it created during an earlier pass of
the same PDF-only build. This covers `elsarticle`'s `.spl` file for
`\biboptions`. Native BibTeX can also read a new database written by TeX,
such as the notes database produced by REVTeX. Automatic reuse is limited
to private files under the project root. It does not grant permission to
replace existing user inputs, editor buffers or bibliography styles.

## Build a journal article

With the classes, fonts and styles installed in TeX Live, run these from
the repository root.

```sh
latech build examples/thermal-ring
latech build examples/pulse-logger
latech build examples/lost-sample
```

The [thermal ring article](../examples/thermal-ring/main.tex) uses
`revtex4-2` in APS reprint mode. Its two columns contain numbered
equations, a ruled table and a diagram drawn with the original LaTeX
`picture` fonts. LaTeX constructs lines and circles from pieces of
`LINE10` and `LCIRCLE10` or their thick variants. With automatic Unicode
mapping, CVM wraps runs of these shapes in empty `/ActualText` spans.
MuPDF can otherwise copy the character codes as stray letters even when
the font maps them to empty strings. The diagram labels remain copyable, as do
glyphs with explicit nonempty [Unicode mappings](#map-pdf-glyphs-to-text).

An author's `/ActualText` covers the whole marked passage, including
shapes and calls to `\pdfrefxform`. CVM preserves the replacement string
and skips its automatic spans until the matching `EMC`. If a drawing
also appears outside that passage, CVM keeps separate form streams
for the two uses and shares the font programs.

CVM recognizes literal and hexadecimal replacement strings. It looks up
named property lists in the page or form resources, including indirect
dictionaries. Other marks, such as a tagged paragraph with an MCID,
still allow CVM to hide the shape codes. For an unmapped local Type 1
font, automatic suppression requires the standard LaTeX line or circle
coding scheme in the TFM.

On Linux, this article completes with `--engine cvm`. CVM keeps
`mainNotes.bib` in its temporary directory and passes it to native BibTeX
along with `references.bib`. If a project already has a file at the
generated database path, CVM reports the conflict and preserves the file.
To check the engine and pass count, run the following command twice.

```sh
LATECH_TIMINGS=1 latech build examples/thermal-ring --engine cvm
```

With a fresh cache, the first build took three passes and two BibTeX runs.
The next build took one pass and produced the same PDF bytes. Editing the
year in `references.bib` produced a PDF identical to a clean CVM build
of the edited paper. Both pages matched the [published
reference](showcase/thermal-ring/pdflatex.pdf) at 72 and 144 dpi.
The 11 links and 19 named destinations also matched. Extracted text
agreed with the Blood build.

The [pulse detector preprint](../examples/pulse-logger/main.tex) uses
`elsarticle` with two affiliations and `\biboptions{round}`. The citation
appears as `(1)` once the generated options file has been read.

Both examples matched TeX Live 2026 pdfLaTeX on page geometry, RGB pixels
at 72 and 144 dpi, bookmarks and link rectangles and destinations. The
preprint also matched on extracted text. In the [published REVTeX PDF](showcase/thermal-ring/pdflatex.pdf),
pdfLaTeX leaves five used `CMEX10` slots unmapped. Poppler reads four
control characters and two `b`s where Latech supplies parentheses,
brackets and combining circumflexes. The accents can still copy before
their base letters. The diagram also contributes stray characters in
the reference PDF.

The [sampling paper](../examples/lost-sample/main.tex) uses `acmart` in
`sigconf` mode. Its equations, table, seven links, bookmarks, text and XMP
metadata fields matched pdfLaTeX. The page matched at 72, 96, 144 and 288 dpi.
A separate `sigconf` project produced byte-identical PDFs in the CLI, Node
and Chromium with the same fonts, format and UTC timestamp. The web runs
used a local bundle of the installed class and its dependencies.

| Other local comparisons | Result |
| --- | --- |
| ACM `sample-sigconf` and `sample-manuscript` | The two original TeX Live samples ran in three passes each, including BibTeX, the Franklin PNG and the teaser PDF. All six conference pages and 11 manuscript pages matched at 120 dpi. Layout text, 176 link rectangles and targets, 183 named destinations and 60 bookmarks also matched. |
| IEEEtran and elsarticle | Ten projects, including the unmodified `bare_conf` and `bare_jrnl` files and all three Elsevier templates, matched on 22 pages at both resolutions, 20 links and bookmarks. Two examples extracted parentheses as ASCII where the reference returned control characters. |
| Springer `llncs` with `splncs04` | Both pages, 12 links, bookmark, text and pixels matched at both resolutions. |
| `amsart` | Two pages and eight links matched at 144 dpi. Extracted math symbols differed. |
| `scrartcl`, `memoir` and `letter` | Five pages, 11 links, six bookmarks, text and pixels matched at both resolutions. |

These checks cover representative documents. They do not establish parity
for all class options, fonts, journal submission workflows or package
combinations. With `\pdflastlink` available, the `sigconf` comparison also
matched all 1,031 bytes of the `.aux` file and all 420 bytes of `.out` in
both Node and Chromium.

## Use microtype

Run `latech build examples/rain-gauge` or add `\usepackage{microtype}` to
an article. The package can let punctuation extend into the margin and
slightly widen or narrow glyphs to improve spacing. In a group,
`\microtypesetup{expansion=false,protrusion=false}` turns both features
off until the group ends.

The [rain gauge note](../examples/rain-gauge/main.tex) matched pdfLaTeX
on both pages at 72 and 144 dpi, including the line breaks, text, page size,
title, authors and external link. In a reference build without `microtype`,
the second page grew from 21 to 24 extracted lines.

The engine reads `\lpcode`, `\rpcode` and `\efcode` for each loaded font.
Mode 1 of `\pdfprotrudechars` and `\pdfadjustspacing` affects final packing.
Modes 2 and higher also affect line selection. `\leftmarginkern` and
`\rightmarginkern` report the edge adjustments in a box. The PDF writer
scales glyph advances and text positions, including virtual font packets.
Fourteen small expansion jobs matched pdfTeX on all 1,457 painted glyph
origins and RGB pixels at 144 and 600 dpi.

Expansion requires a TFM font with `\pdffontexpand` and `autoexpand`.
The engine does not load separate expanded font files. Classic DVI names
expanded fonts `name+N` or `name-N` and sets their checksums to zero.
Supply the driver with the matching TFM metrics and font programs.
The engine executes `\partokencontext` and `\partokenname`, including the
paragraph handling used by `microtype` with numbered displays.

## Map PDF glyphs to text

CVM maps stock AMS symbols in the MSAM and MSBM Type 1 fonts at design
sizes 5 through 10. For example, `\boxdot` from `amssymb` copies as `⊡`.
By default the blackboard bold A copies as `A`. To copy it as `𝔸` without
changing the other fonts, put this line in the preamble.

```tex
\pdfglyphtounicode{tfm:msbm10/A}{1D538}
```

Use `\pdfglyphtounicode{A}{0041}` for a single scalar across fonts or
`\pdfglyphtounicode{ffi}{0066 0066 0069}` for a sequence. Definitions are
global. Font-specific definitions take precedence over general ones.
CVM follows Blood for malformed UTF-16 sequences and cleared font-specific
overrides. Text extraction can differ from pdfLaTeX in those cases.

The final value of `\pdfgentounicode` controls automatic mapping for the
whole job. Positive values enable it. Zero and negative values disable it,
even for pages already shipped. To exclude only the current font, use
`\pdfnobuiltintounicode\font`. When several sizes share a Type 1 resource,
the first size used to draw text determines whether the resource gets a map.

A package such as `cmap` can supply its own `/ToUnicode` stream through
`\pdffontattr`. The writer preserves that font's source character codes,
relocates its PDF references and skips the automatic map for that font.

In a 12-page sample covering the AMS fonts, all 1,506 character mappings
agreed with Blood. pdfLaTeX supplied mappings for 1,410 of those slots
and agreed on all 1,410. All 12 pages matched both references at 144 dpi.
Extracted text matched Blood and differed from pdfLaTeX.

## Query font sizes and include font characters

With `--pdftex-compat` or a format captured with it, `\pdffontsize <font>`
expands to the loaded font size in points using TeX's scaled-point
printing, such as `10.0pt` or `12.345pt`. It works in PDF and DVI mode and
rejects `\nullfont` with `\pdffontsize: invalid font identifier`.

The scoped integer `\pdfmovechars` is obsolete and starts at zero. When it
is positive and a PDF font is first used, Latech emits `Primitive
\pdfmovechars is obsolete.` and resets the current value to zero without
adding another group save entry. First use includes painting a glyph,
printing a fake space and marking characters with `\pdfincludechars`.
Subsequent uses of that font do not warn again, while a new font can warn
after a later positive assignment. Explicit DVI output does not warn and
keeps the assigned value. The integer survives formats, while the set of
initialized fonts resets for each job.

`\pdfincludechars <font> <general text>` marks bytes in the expanded text as
used glyphs of the font without appending anything to the current list.
It requires PDF output and rejects `\nullfont` with `\pdfincludechars:
invalid font identifier`. Bytes whose slots are absent from the font's TFM
are ignored. Marked glyphs appear in the PDF font widths and encoding even
when that font is never painted, producing an unreferenced font dictionary.
The markings merge across calls and persist across TeX groups for the job.
The state is job-local and is not dumped; format capture fails after PDF
font use or character inclusion, and recapture adds the bindings to older
snapshots.

## PDF links and color

The native PDF driver executes color stacks for device gray, RGB, CMYK
and named graphics states such as `/Fade gs`. Each state must resolve to
a valid `/ExtGState` resource on the page or form where it is painted.
Each stack operand accepts up to 256 tokens. The renderer tracks the color
through boxes and page boundaries. Unsupported color operators produce
a diagnostic. AMS symbol fonts MSAM and MSBM at sizes 5 through 10 use
font-specific Unicode mappings. Explicit `--unicode-map` overrides take
priority. Where physical TFM data is available, the Type 1 descriptor
uses its height and depth metrics for text selection, including math symbols.

`\pdfdest name{target}` defines a named destination in the PDF name tree.
`\pdfdest num number` defines a numeric destination for decimal identifiers
1 through 268435455 (2^28 minus 1). Numeric and named destinations occupy
separate namespaces: numeric `1` and named `1` or `num1` can coexist. Numeric
destinations are emitted as indirect destination arrays referenced directly by
link, bookmark and opening actions rather than placed in the `/Names` tree.
Zero and negative numbers fail as nonpositive identifiers, and definitions
above 268435455 fail as too large. The first definition of a duplicate numeric
or named target wins and later definitions are ignored with a warning.
`\pdfsuppresswarningdupdest` is a scoped integer parameter that defaults to 0.
A positive value at shipout suppresses that duplicate warning without changing
which definition is kept. Zero and negative values keep the warning, and
unresolved destination warnings are unaffected.

`\pdfdest struct <object> name{target}` and
`\pdfdest struct <object> num number` define structure destinations in a
separate namespace. The object number must name an emitted `/StructElem`
dictionary with `/S` and `/P`; the writer relocates it during source object
renumbering. Structure destinations accept the same views, `\pdfdestmargin`
and `\pdfsetmatrix` transforms as regular destinations, and duplicate
definitions use the same first-wins warning rules. A missing structure
destination warns and becomes a shared fixed `/Fit` destination using the
first page, matching pdfTeX.

`\pdfstartlink` and `\pdfendlink` place clickable rectangles across lines and
pages, with the current `\pdflinkmargin`. Supported actions include named,
numeric and local page jumps (`goto name{target}`, `goto num number` and
`goto page number {view}`), HTTP, HTTPS and mail links, and article-thread
actions (`thread [file {path}] name{target}` and `thread [file {path}] num number`). Numeric references
accept positive 32-bit TeX integers up to 2147483647; a missing reference
warns and becomes a shared fixed `/Fit` destination on the first page,
matching pdfTeX. `goto page` accepts a positive one-based TeX page number and
a standard opening view (`XYZ`, `Fit`, `FitB`, `FitH`, `FitV`, `FitBH`,
`FitBV` or `FitR`). The writer resolves the physical page to a page reference
array in `/D`, including forward references. A page beyond the shipped pages
warns with pdfTeX's page warning and falls back to a `/Fit` destination on the
first page. Beamer's navigation bar uses four named viewer commands. Latech
writes `GoToPage`, `GoBack`, `Find` and `GoForward` as `/Named` actions. Their
behavior depends on the viewer. Other viewer commands are rejected.
Destination views include XYZ, Fit, FitB, FitH, FitV, FitBH and FitBV.
Bare view names such as `/FitH` emitted by hyperref's `pdfstartview` are
accepted and preserved in opening actions and annotated links; partial operand
lists remain invalid. `\pdfdest name{target} fitr` and
`\pdfdest num number fitr` also accept optional `width`, `height` and `depth`
dimensions, in any order. The `/FitR`
rectangle extends right by `width`, up by `height` and down by `depth` from the
destination point. Omitted dimensions use the enclosing shipped box: remaining
width to its right edge, and distance to its top and bottom edges.
`\pdfdestmargin` is a scoped dimension that defaults to 0. It expands or
shrinks `/FitR` rectangles, and with an active `\pdfsetmatrix` it offsets the
transformed point views, matching pdfTeX.
`goto struct <name-or-num> <regular-target>` selects a structure destination
for a `goto name`, `goto num` or local `goto page` link, and
`\pdfoutline goto struct ...` does the same for a bookmark. The regular target
remains `/D`; the structure destination is shared as an indirect destination
array and referenced by `/SD` in the GoTo action. For a local page destination
the order is `goto struct <name-or-num> page number {view}`.
`goto file {path}` writes a `/GoToR` action with `/F` set to the PDF string
file name. It accepts `name{target}`, a remote page destination
`page number {view}` where the one-based TeX page number becomes a zero-based
PDF page index, and optional `struct {[<identifier-string> <view>]}`. The
remote `/SD` identifier must be a nonempty PDF string and the view uses the
standard opening-view grammar. `newwindow` and `nonewwindow` add
`/NewWindow true` or `/NewWindow false`; they require `file`. Combining
`file` and `num` is rejected because remote numeric destinations are
ambiguous. `\pdfoutline goto file ...` accepts the same action. Local
`goto page` without `file` emits a local `/GoTo` page action and accepts the
same optional local `struct` form.
PDF-management hyperref annotation attributes may also contain `/Subtype
/Link`, `/Contents` (a PDF string), `/StructParent` (a nonnegative integer),
and a direct `/A` URI, named, local `/GoTo`, `/GoToR`, `/Launch`, `/JavaScript`,
`/SetOCGState`, `/ResetForm`, `/SubmitForm` or `/Thread` action dictionary. A local
`/GoTo` action accepts `/D` as a nonempty PDF string
naming a local destination, a `[<page-ref> <view>]` array whose first
element is a generation-zero source page reference such as `\pdfpageref`, or
a generation-zero indirect reference to an emitted destination object whose
body is one of those two forms. The writer validates the referenced object and
preserves its indirect `/D` form while relocating it; optional `/Type /Action`
is accepted. It may also carry `/SD` as an inline
`[<StructElem-ref> <view>]` structure destination array or as a generation-zero
indirect reference to an emitted `[<StructElem-ref> <view>]` array object.
The writer validates and relocates the structure element reference and
preserves the inline or indirect form. A `/GoToR` action accepts `/F` (a
nonempty PDF string or generation-zero indirect reference to a FileSpec
object), `/D` (a nonempty PDF string, `[page-index view]` array, or
generation-zero indirect reference to an emitted object containing either
form), optional `/SD` and `/NewWindow`, and optional `/Type /Action`. A
`/Launch` action accepts `/F` as a nonempty direct PDF string or generation-zero FileSpec
reference, optional `/NewWindow` boolean, and an optional bounded `/Win`
dictionary containing `/F` (nonempty file string), `/P` (parameter string),
and `/O /Open` or `/O /Print`. `/URI` actions accept an optional `/IsMap`
boolean; the writer emits `/IsMap true` when set. A `/JavaScript` action
accepts `/JS` as a PDF string or as a generation-zero reference to an emitted
string or stream object, plus optional `/Next`. A `/SetOCGState` action accepts
`/State` as one or more `/ON`, `/OFF` or `/Toggle` name sequences, each followed
by one or more generation-zero references to emitted optional content group
objects with `/Type /OCG` and a nonempty string `/Name`, plus optional
`/PreserveRB` boolean and `/Next`. A `/ResetForm` action accepts optional
`/Fields` as an array of 1 through 1024 generation-zero references to emitted
objects and optional `/Flags` as 0 (include listed fields) or 1 (exclude them),
plus `/Next`. A `/SubmitForm` action requires `/F` as a URL file specification
dictionary with `/FS /URL` and a nonempty `/F` string, or a generation-zero
indirect reference to an emitted URL file specification object with that shape.
It accepts optional `/Fields` as an array of 1 through 1024 generation-zero
references to emitted objects, optional `/Flags` as a nonnegative 32-bit
integer, and `/Next`. The writer validates JavaScript script, OCG, ResetForm
and SubmitForm references, relocates indirect references through source object
renumbering and preserves group order, `/PreserveRB`, `/Fields`, `/Flags` and
URL file specification forms. `user{}` may be empty when `/A` is supplied in
the attributes. A non-empty user dictionary requires
`/Subtype /Link` or `/Subtype /Widget`. A `/Link` dictionary requires `/A`,
while a `/Widget` dictionary may omit `/A` and emit no annotation action. Both
subtypes accept the link annotation attributes accepted by `attr{}`
(`/Type /Annot`, `/Border`, `/C`, `/H`, `/F`, `/Contents` and
`/StructParent`), optional `/AA`, and merge them with `attr{}`. Conflicting
values, subtypes or additional-action dictionaries in `attr{}` and `user{}`
are rejected with a diagnostic. A widget dictionary also accepts arbitrary
validated PDF entries such as `/FT`, `/Ff`, `/T`, `/TU`, `/TM`, `/Q`, `/BS`,
`/MK`, `/DA`, `/DV`, `/V`, `/AS`, `/AP`, `/MaxLen` and `/P`; indirect
references in those entries are validated and relocated through source object
renumbering. A widget without `/A` emits no action. `/AA` on link and widget
annotations is bounded to 1 through 32 standard annotation events. These
`user{}` forms accept the same local `/GoTo`, `/GoToR`, `/Launch`,
`/JavaScript`, `/SetOCGState`, `/ResetForm` and `/SubmitForm` actions and support
hyperref `\begin{Form}` text fields, choice menus, checkboxes, push buttons,
reset buttons and `\Submit` buttons, including focus and blur actions.
`/A` may also be a generation-zero indirect object reference emitted by
hyperref's PDF-management links. The writer relocates both the annotation
action reference and action `/F` references to their final PDF object numbers.
The referenced action object must be a bounded `/GoTo`, `/URI`, `/Named`,
`/GoToR`, `/Launch`, `/JavaScript`, `/SetOCGState`, `/ResetForm`, `/SubmitForm`
or `/Thread` dictionary. A `/Thread` action requires `/S /Thread` and `/D` as
a nonempty thread name string, a positive numeric identifier up to 268435455
with `/F`, or a generation-zero indirect reference to an emitted source thread
dictionary. A local numeric thread references its emitted thread dictionary;
remote actions accept `/F` as a nonempty remote PDF file string or
generation-zero FileSpec reference. Optional `/B` is a generation-zero indirect
reference to an emitted source bead dictionary. The writer validates thread
objects (dictionary with optional `/Type /Thread` and a generation-zero `/F`
first-bead reference) and bead objects (dictionary with optional `/Type /Bead`,
generation-zero `/V`, `/N` and `/P` references, and a four-number `/R` array or
generation-zero array reference), preserves and relocates both forms, and
accepts the `thread file{...} num number` primitive form, emitting pdfTeX's
remote numeric `/D` integer. A missing local named or numeric thread reference
creates a fixed single-bead fallback thread covering the first page MediaBox
and logs a warning naming the missing destination once, while a remote `/F`
action or indirect thread reference does not require a local thread. Local `/GoTo` dictionaries support named destinations,
page-reference arrays, and inline or indirect `/SD` structure destinations;
`/URI` actions require an ASCII HTTP, HTTPS or mailto URI; `/Named` actions
accept the four bounded viewer commands; `/GoToR` and `/Launch` actions are
validated as above; `/JavaScript`, `/SetOCGState`, `/ResetForm` and
`/SubmitForm` validate their referenced script, OCG, field and URL file
specification objects. A referenced FileSpec object must be a dictionary with
`/Type /Filespec` when present and a nonempty `/F` string; a referenced
SubmitForm URL file specification must have `/FS /URL` and a nonempty `/F`
string.
Any accepted action dictionary may also carry `/Next` holding either one
action dictionary, an indirect action object reference, or an array of 1
through 64 action dictionaries and indirect references. Inline chain entries
are emitted inline and indirect references are relocated; the writer validates
all referenced actions recursively, including FileSpecs, destinations,
structure destinations and cycles. Chained actions are limited to 16 nesting
levels.
Dangling references, missing named destinations, wrong generations, malformed
actions, destination objects or FileSpecs, cycles, other link attributes,
malformed or out-of-bounds optional-content profiles and OCMD dictionaries,
arbitrary other actions and conflicting actions are rejected.

`\pdfoutline` bookmarks and `\pdfcatalog openaction` accept `goto page number
{view}`, `goto num number` and named targets. `\pdfoutline` also accepts
`thread [file {path}] name{target}` and `thread [file {path}] num number`
article-thread actions, and a user action dictionary as
`\pdfoutline user{<< ... >>} count n {title}`, where the dictionary is a bounded
`/GoTo`, `/URI`, `/Named`, `/GoToR`, `/Launch`, `/JavaScript`, `/SetOCGState`,
`/ResetForm`, `/SubmitForm` or `/Thread` action, with the same optional `/Next`
chains, URI `/IsMap` flag and indirect script, OCG, field, URL file and thread
references as link actions. Local `/GoTo` user outlines support named
destinations, page-reference arrays, emitted destination objects and inline or
indirect `/SD` structure destinations.
`\pdfsetmatrix` transforms link
rectangles and destinations for translation, scaling, rotation, reflection
and nested
`\pdfsave` and `\pdfrestore` stacks, including `\pdflinkmargin` and
`\pdfdestmargin`. Latech follows pdfTeX's annotation matrix and takes the
axis-aligned bounds of the transformed corners rounded to scaled points. Point
views transform their destination point, including XYZ, FitH, FitV, FitBH and
FitBV; Fit and FitB have no coordinates; and FitR transforms all four corners.
Raw `\pdfliteral` `cm`, `q` and `Q` operators do not change annotation
rectangles or destinations, also matching pdfTeX. Other arbitrary actions
remain open. `\pdfcatalog` validates supported dictionary entries and opening actions
before the writer emits them. The `\pdfcatalog{} openaction` command writes
an indirect `/S /GoTo` action object referenced from the catalog, matching
pdfTeX. Direct `/OpenAction` entries accept a page destination array
`[<page-ref> /View]`, a bounded action dictionary, or a generation-zero
indirect reference to an emitted action object. Direct action dictionaries
accept `/S /GoTo` as well as the bounded `/URI`, `/Named`, `/GoToR`, `/Launch`,
`/JavaScript`, `/SetOCGState`, `/ResetForm`, `/SubmitForm` and `/Thread`
actions above, with optional `/Type /Action` preserved and optional `/Next`
chains. A direct
`/GoTo` dictionary accepts `/D` as a page reference array, a nonempty named
destination string, or a generation-zero reference to an emitted destination
object as above, plus optional `/SD` as an inline destination array or a
generation-zero indirect reference to an emitted `[<StructElem-ref> <view>]`
array object. Page and `/SD` destination first elements must be generation-zero
indirect references; `\pdfpageref` supplies page references and structure
elements must be emitted `/StructElem` objects. The writer validates and
relocates inline `/SD` arrays and indirect `/SD` objects while preserving their
form. `/SD` requires PDF 2.0, and the writer resolves references through source
object renumbering. Direct non-`GoTo` opening actions validate and relocate
their FileSpec, JavaScript, OCG, form field and destination references like
other actions, including form field annotation references. A referenced catalog
action object may contain any supported action dictionary above, including
`/Next` chains, FileSpec references, destination objects and structure
destinations; the writer validates it recursively and emits the relocated
object reference. Arbitrary opening actions remain unsupported.
A catalog `/OCProperties` entry accepts a direct dictionary or a generation-zero
indirect reference to an emitted dictionary. It requires `/OCGs`, either a
direct array or a generation-zero reference to an emitted array object holding
unique references to emitted optional-content group objects with `/Type /OCG`
and a nonempty string `/Name`, and `/D`, either the default configuration
dictionary or a generation-zero reference to an emitted configuration object.
Configurations accept `/Name`, `/Intent` as one name or a nonempty array of
nonempty names, `/BaseState /ON` or `/OFF`, `/ON`, `/OFF`, nested `/Order`
reference arrays, `/RBGroups`, `/Locked`, `/ListMode /AllPages` or
`/VisiblePages`, and `/AS` usage applications with `/Event /View`, `/Print` or
`/Export`, `/OCGs`, and an optional `/Category` array of standard usage
category names (`/CreatorInfo`, `/Language`, `/Export`, `/Zoom`, `/Print`,
`/View`, `/User` and `/PageElement`). Each list field and usage `/OCGs` entry
accepts a direct array or a generation-zero reference to an emitted array
object of the corresponding shape. Optional `/Configs` is a
direct array whose entries are direct configuration dictionaries or
generation-zero references to emitted configuration objects. Every OCG
referenced by a configuration or usage application must also appear in
`/OCGs`. Configuration dictionaries, configuration arrays and group references
are validated and relocated, and `/OCProperties` requires PDF 1.5. Optional
content group dictionaries accept a direct `/Usage` dictionary with any
combination of `/View` (`/ViewState /ON` or `/OFF`), `/Print` (optional
`/PrintState` `/ON` or `/OFF` and nonempty `/Subtype` name), `/Export`
(`/ExportState` `/ON` or `/OFF`), `/Zoom` (one or both nonnegative numbers
`/min` and `/max` with `/min` at most `/max`), `/Language` (nonempty `/Lang`
string and optional `/Preferred` `/ON` or `/OFF`), `/User` (`/Type /Ind`,
`/Ttl` or `/Org`, and a nonempty `/Name` string or array of up to 64 nonempty
strings), `/PageElement` (`/Subtype /HF`, `/FG`, `/BG` or `/L`) and
`/CreatorInfo` (required nonempty `/Creator` string and `/Subtype` name, with
extra direct entries allowed). Unknown usage categories, malformed usage
fields and indirect references inside `/CreatorInfo` entries are rejected.
Optional content membership dictionaries (`/Type /OCMD`) are emitted as source
PDF objects or validated when used as marked-content property lists. An OCMD
requires `/Type /OCMD`; optional `/OCGs` is an OCG dictionary or array of OCG
dictionaries or generation-zero OCG references; optional `/P` is `/AllOn`,
`/AnyOn` (the default), `/AnyOff` or `/AllOff`; optional `/VE` is a PDF 1.6
visibility expression array whose first element is `/And`, `/Or` or `/Not`.
`/Not` takes exactly one operand, `/And` and `/Or` take at least one, and
operands are generation-zero references to emitted OCGs, direct OCG
dictionaries, or nested visibility expressions. Visibility nesting is limited
to 16 levels and 4096 operands. Referenced OCGs must be emitted `/Type /OCG`
objects with a nonempty `/Name`; an emitted OCMD object or inline marked-content
dictionary carrying `/VE` requires PDF 1.6, and an explicitly selected lower
version fails with a diagnostic.

A catalog `/AcroForm` entry accepts a direct dictionary or a generation-zero
indirect reference to an emitted dictionary. It requires `/Fields` as a
nonempty direct array of 1 through 4096 unique generation-zero references to
emitted annotations or field dictionaries, or a generation-zero indirect
reference to an emitted array object with that shape. An emitted field
dictionary may carry `/T` (a nonempty string), `/FT` (`/Btn`, `/Tx`, `/Ch` or
`/Sig`), `/Parent` and a `/Kids` array of 1 through 4096 unique generation-zero
field references. The writer walks each `/Fields` tree with a 32-level depth
limit and a 4096-node total limit. Child `/Parent` links must match their
containing field, top-level fields must not carry `/Parent`, cycles and
repeated references are rejected, and emitted widget annotations must not
declare a mismatched `/Parent`. Optional `/CO` calculation order uses the same
direct-array or indirect-object forms with unique generation-zero references
to terminal fields in `/Fields`. Optional `/XFA` accepts a generation-zero
reference to an emitted stream or an emitted object holding either a stream or
1 through 64 unique nonempty name/stream pairs, or a direct array of those
pairs. Packet names contain 1 through 255 bytes without NUL, and packet stream
references must name emitted PDF streams. `/XFA` requires PDF 1.5. Optional
`/DR` is a direct default resource dictionary with `/ExtGState`,
`/ColorSpace`, `/Pattern`, `/Shading`, `/XObject`, `/Font` or `/Properties`
subdictionaries whose values are nonempty names, dictionaries, arrays or
generation-zero indirect references, plus a `/ProcSet` array of 1 through 64
nonempty names. Each category dictionary may also be supplied through a
generation-zero indirect reference to an emitted dictionary with that shape.
Optional `/DA` is a PDF string, optional `/NeedAppearances` is a boolean,
optional `/SigFlags` is an integer from 0 through 3 using the PDF signature
flags for existing signatures and append-only mode, and optional `/Q` is 0, 1
or 2 for left, centered or right quadding. The writer validates every field
tree, calculation-order and XFA reference, each referenced resource category
dictionary, relocates direct and indirect field, XFA and resource references
through source object renumbering, and rejects missing, duplicate, dangling or
malformed entries. This accepts the `/Fields`, `/CO`, `/DR`, `/DA` and
`/NeedAppearances` shape emitted by hyperref's standard form setup and lets
real `ocgx2` mouse-trigger Widget annotations and hyperref `\begin{Form}`
widget links from `\pdfstartlink` register in the catalog `/AcroForm`.
Hierarchical field trees and XFA packet storage are preserved without
generating field appearances or processing XFA data.

A page or form `/Properties` resource dictionary can map names to optional
content groups or optional content membership dictionaries. In a `\pdfliteral`,
`/OC /name BDC` or `/OC/name BDC` opens a marked-content sequence when `name`
resolves through the active `/Properties` resource to an OCG dictionary with
`/Type /OCG` and a nonempty `/Name`, or to an OCMD dictionary whose `/OCGs`
and `/VE` references resolve to emitted OCG objects; `EMC` closes it. `/OC << ... >> BDC` also
accepts a bounded direct OCG or OCMD dictionary in the literal itself, with no
indirect references inside the direct dictionary. The writer validates the
resource against the shipped page or form and preserves literal order,
including nested marked-content scopes. OCG `/Usage` entries and usage
application categories are validated as described above.

`\pdfannot` appends an annotation using pdfTeX's `width`, `height` and `depth`
dimension spec followed by a braced PDF annotation dictionary. Omitted
dimensions use the containing shipped box: in a horizontal list, remaining
width and the box height and depth around the current baseline; in a vertical
list, the enclosing box width and top/bottom bounds. Fixed dimensions anchor at
the current point and `\pdfsetmatrix` transforms the rectangle like link
annotations, while `\pdflinkmargin` does not apply. The dictionary requires a
nonempty `/Subtype` name, accepts `/Type /Annot` when present, and generates
`/Rect` from the shipped position and dimensions. Top-level source entries
retain their original order and duplicate keys, with indirect references
relocated; nested dictionaries still require unique keys. Explicit `/Rect`
arrays of four finite numbers are preserved before the generated rectangle,
matching pdfTeX's raw output. Other entries are validated PDF values,
including widget and appearance entries such as `/F`, `/Ff`, `/FT`, `/AS`,
`/T`, `/BS` and `/AP`. `/A` and `/AA` accept direct action dictionaries or
generation-zero action object references using the supported action grammar
above, including `/ResetForm` and `/SubmitForm`; repeated `/A` entries and
repeated `/AA` dictionaries retain their relative order and are emitted before
the generated rectangle. `/AA` is a bounded dictionary of 1 through 32 standard annotation
events (`D`, `E`, `U`, `X`, `PO`, `PC`, `PV`, `PI`, `K`, `F`, `V`, `C`, `Fo`
and `Bl`). The braced operand is limited to 64 KiB. `\pdflastannot` returns the
last annotation's source object number. Annotations in copied boxes ship for
every copy, annotations inside repeated leaders are suppressed, and PDF forms
reject annotations, matching pdfTeX. Per-page and job annotation counts share
the 8191 and 65535 link limits. `\pdfannot` requires PDF output and recapture
of older formats for the new primitives; real `ocgx2`/`pdfbase` widget
annotations with `/ResetForm` or `/SubmitForm` actions and form appearance
resources are supported. Within each page `/Annots` array, generic `\pdfannot`
annotations are listed before link annotations regardless of source order, preserving
creation order within each group; this matches pdfTeX and keeps widget field
order stable. Real `ocgx2` mouse triggers using `D`, `E`, `U` or `X` widget
additional actions, `/SetOCGState` links and widget triggers, mouse-up links
and `/AcroForm` field registration are supported. Hyperref `\begin{Form}`
widget links using `\pdfstartlink user{}` emit their field dictionaries,
appearance references, action dictionaries, `/SubmitForm` submission buttons
(`/FS /URL` file specifications, fields and flags) and `/Fo`/`Bl` focus and blur
additional actions end to end.

`\pdfthread [rule dimensions] [attr {...}] name{identifier}` and `num number`
append one article-thread bead to the current horizontal or vertical list.
`\pdfstartthread` takes the same dimensions, attributes and identifier and
starts a vertical-list article thread; `\pdfendthread` ends the active thread.
An omitted width uses the containing box's right edge, an omitted height uses
its top edge, and an omitted depth uses its bottom edge. Explicit dimensions
anchor at the current position. Each `\pdfstartthread` appends its bead
immediately. When the active thread's depth is omitted, entering every later
vertical box at the same nesting level as the start appends another bead
covering that whole box, so start and end markers in sibling vboxes at the same
level produce one bead per intervening vbox, matching pdfTeX's article-thread
traversal. `\pdfendthread` trims the latest bead's bottom edge to its own
position when the active depth is omitted, then clears the active bead. The
marker nesting level must match: a mismatched `\pdfendthread` fails with
pdfTeX's nesting-level diagnostic, including when the active level persists
from an earlier page. An unmatched end at top-level nesting does nothing, and
an unmatched start keeps the bead's containing-box bounds. Nested starts do not
form a stack: the latest start replaces the active identifier, dimensions and
level, and its end clears only the latest active bead, matching pdfTeX. Threads
in horizontal lists at a start or end marker and threads inside PDF forms are
rejected. Repeated leaders suppress `\pdfthread` and `\pdfstartthread` beads.
`\pdfthreadmargin` is a scoped dimension that defaults to 0pt and expands or
shrinks bead rectangles like `\pdflinkmargin`; `\pdfsetmatrix` transforms
bead rectangles with annotation matrix semantics.
Identifier names and numbers share the destination identifier limits and
separate namespaces. `attr{...}` supplies raw validated thread dictionary
entries such as `/I` (and rejects `/F`, which the writer appends); when no
attribute dictionary is supplied, the thread dictionary gets
`/I << /Title (identifier) >>`. When several beads carry attributes, the latest
attribute dictionary supplied wins, while a bead without `attr{}` leaves
earlier attributes in place. Indirect references inside attributes are
relocated through source object renumbering. Beads with the same identifier are
linked in creation order in circular `/V` and `/N` chains with `/T`, `/P` and
`/R` records; `/T` is emitted only on the first bead of each chain, matching
pdfTeX. Each page with native beads gets a `/B` array of those bead
references, and the catalog gets a `/Threads` array of thread dictionaries
(newest thread first). Native bead `/R` rectangles are separate indirect arrays
while fallback fixed beads keep their `/R` inline, matching pdfTeX's object
forms. Fallback fixed beads created for unresolved thread actions are catalog
entries and are not added to the page `/B` array, matching pdfTeX. Each missing
local thread reference logs `PDF thread destination name{...}` or
`PDF thread destination num...` with `has been referenced but does not exist,
replaced by a fixed one` once, in reverse creation order; remote file and
indirect thread actions do not create fallback threads. Article-thread
primitives require PDF output and recapture older formats to enable the new
primitives and parameter.

`\pdfinfo` supplies document information, including Unicode strings, explicit
dates and the trapped flag. Later calls replace earlier values for the same
key. Repeating a key inside one dictionary is an error. No current date is
injected automatically. `\pdfsuppressptexinfo` is a scoped integer parameter
that defaults to 0; bit 1 omits the generated `PTEX.Fullbanner` or
`PTEX_Fullbanner` key while explicit `\pdfinfo` entries remain. Bits 2, 4 and
8 retain pdfTeX's masks for imported-PDF `PTEX.FileName`,
`PTEX.PageNumber` and `PTEX.InfoDict` fields. `\pdftrailerid` appends each braced seed to a job seed;
a nonempty accumulated seed writes both trailer `/ID` strings as its MD5
digest, while an empty seed omits `/ID`. A DVI-mode `\pdftrailerid` warns and
leaves the identifier policy unchanged. `\pdfmapfile{pdftex.map}` accepts the
native default indexed map; DVI mode fails, other map declarations fail
explicitly, and additional maps use `--dvips-map`.
`\pdfoutline` writes hierarchical bookmarks with `goto`, `thread` or bounded
`user{...}` action dictionaries, and accepts `/F`, `/C` and `/SE` outline
attributes. `/SE` accepts a generation-zero indirect reference to an emitted
`/StructElem` dictionary with `/S` and `/P`, or a direct `/StructElem`
dictionary with `/Type /StructElem`, a nonempty `/S` role name and a `/P`
reference. The writer validates the structure element, relocates source object
references in both forms, emits direct dictionaries inline and requires PDF
1.6 for the outline item. Recapture older formats to enable the new
primitives.

The native font mapper also recognizes regular and bold Latin Modern math
symbols, italic alphabets and extensible operators. T1 and TS1 text includes
German capital sharp S, old-style figures and compound word marks.

## Classic DVI output

Use `latech source-dvi` for a driver that accepts TeX version 2 DVI. It
runs the same source job and writes the final shipouts to a `.dvi` file
beside the input. This minimal job needs only a Computer Modern metric file.

```tex
\catcode123=1 \catcode125=2
\font\roman=cmr10 \roman
\count0=1
\shipout\hbox{Hello DVI!}
\end
```

Save the source as `hello.tex`. Put `cmr10.tfm` in the same directory or
supply its directory with `-I`. If TeX Live is installed, an indexed tree
also works.

```powershell
latech source-dvi hello.tex -o hello.dvi --texlive-root D:/texlive/2026
```

For LaTeX, use a saved format and set `\pdfoutput=0` before `\documentclass`
when the format defaults to PDF. A positive value at shipout is an error.

```powershell
latech source-dvi article.tex --format pdflatex.ltf --max-tokens 32000000 `
  --texlive-root D:/texlive/2026 --managed-output article.aux --rerun
```

DVI records the ten count registers at each shipout, the magnification,
positions, eight-bit TFM glyphs and rules. It preserves `\special` payloads
byte for byte. The downstream driver resolves fonts by their TeX names and
interprets specials. Supply that driver with the matching metrics and font
programs. The file contains no host font paths. Native image nodes, PDF
graphics operations and changing magnification fail explicitly.
The PDF-only map, paper, offset and backend options do not apply.

If a job finishes without errors and ships no pages, `source-dvi` exits
successfully and prints `No pages of output.` It publishes any generated
auxiliary files without creating or replacing the DVI file.

The default mode preserves earlier outputs on a fatal error. A single
`--interaction=nonstopmode` or `--interaction=scrollmode` run can write
recovered pages and return a nonzero status. Reruns require a stable pass
without errors. The [browser API](../packages/latech-math/README.md#source-format-dvi)
returns the same bytes from virtual inputs. For a job with no pages, it
returns an empty `dvi` byte array and sets `pageCount` to zero.
See the [DVI comparison
tool](CONFORMANCE.md#compare-classic-dvi-files) to inspect a file locally.

## Resolve references and bibliographies

Use `--rerun` for documents with labels, references or tables of contents.
For example, after [saving a stock PDF format](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format),
run this command from the document directory. Adjust the TeX Live path for
your installation.

```powershell
latech source-pdf book.tex --format pdflatex.ltf --max-tokens 32000000 `
  --texlive-root D:/texlive/2026 `
  --managed-output book.aux --managed-output book.toc --rerun -o book.pdf
```

Each pass starts a fresh engine from the same source and initial state.
Initialization runs once. The first pass can read existing auxiliary files.
Later passes see the preceding pass's generated files in memory before disk
inputs. Use a separate `--managed-output` for every auxiliary input that TeX
must replace. Paths are relative to the main input's directory. The PDF,
format, main source and ordinary binary resources cannot serve as replaceable
auxiliary inputs.

The command compares effective generated file names and contents after each
TeX pass. Files written by an earlier pass remain in that set if a later pass
does not rewrite them, matching TeX's on-disk state; a rewrite replaces the
file with its latest bytes. A document that produces no files can finish in
one pass. Otherwise two consecutive sets must match. Only the final pass
paints the PDF. The default
limit is six passes. `--max-passes N` enables reruns and sets a limit from 2
through 16. The token budget applies separately to each pass. Stable files
can still contain unresolved references, so check the final diagnostics.

For traditional BibTeX, use `--bibtex` instead of `--rerun`. It runs the native
bibliography processor on the job's generated AUX and any included AUX files
after each change. The database and style come from disk. The job's BBL and
BLG are staged alongside the TeX files. The next pass reads the new BBL.
The processor uses the usual minimum of two cross-references.

For BibLaTeX documents using Biber, use `--biber` instead of `--rerun`, or let
`latech build` choose the backend from the generated control file. The native
Biber backend reads the generated `job.bcf`, the selected BibTeX databases and
the standard BibLaTeX driver source maps, then stages a BibLaTeX `job.bbl`
(format version 3.3) and a deterministic `job.blg` for the next pass. It does
not launch an external `biber` command. The unchanged installed `biblatex.sty`
reads the BBL and formats citations and the bibliography. For the tested
BibLaTeX 3.21 control file (BCF 3.11), Latech's generated BCF and run XML
match the local pdfLaTeX/Biber reference byte-for-byte. Without `--biber`,
`latech build` uses an existing BBL on disk as supplied; `--biber` explicitly
rebuilds and publishes the BBL and BLG. The same processor is available
standalone:

```sh
latech biber main.bcf -I . --texlive-root /path/to/texlive
```

The native backend covers a bounded subset of BibLaTeX/Biber. It accepts
multiple refsections with per-section bibdata and citekeys merged from BCF
section nodes, multiple datalists per refsection, file bibtex datasources,
including bounded BSD-style glob expansion for `glob="true"` datasources, one
or more citekeys per section, `\nocite{*}` per section, and the standard
entry-type and field source maps. Glob patterns support `*`, `?`, `[...]`
classes (with `!` negation), `{a,b}` alternatives and POSIX backslash quoting.
Relative patterns search the control-file directory first and then include
directories, while absolute patterns expand directly; TeX Live trees are not
globbed. Wildcards do not match leading dots, do not recurse through `**`, and
do not traverse symlinked directories; matched non-regular files are rejected.
Matches are ordered deterministically with Biber's case-insensitive name order,
and the walk is bounded by pattern length, component count, alternatives,
visited entries and match count. A wildcard pattern with no matches reports an
error, while a literal `glob=true` name behaves like a normal missing-file
lookup as in Biber. BCF source-map expressions cover
`map_match`/`map_replace`, `map_matchi`, `map_notmatch`/`map_notmatchi`,
`map_matches`/`map_matchesi`, and capture references in `fieldvalue`. The
bounded expression grammar supports literals, character classes, groups,
alternation, anchors (including inline `m`/`s`/`x` flags), common Perl escapes
including `\h`, `\v`, `\R` and `\N`, greedy, lazy and possessive quantifiers,
atomic groups, positive and negative lookahead, bounded lookbehind up to 255
characters, numeric and named backreferences, named captures, relative
`\g{...}` references, and Unicode general-category or binary properties via
`\p`/`\P`; `\Q` and `\E` match literal `Q`/`E` as in Biber's interpolated Perl
patterns. Replacements support `$1`..`$9`, `$+{name}`, `$&`, `\x` escapes and
case controls such as `\L`. Source-map actions cover `map_origfieldval`,
`map_origfield`, `map_origentrytype`, `map_append`, `map_appendstrict`,
`map_notfield`, and `map_entry_null`. Maps also create and clone entries with
`map_entry_new`/`map_entry_newtype` and `map_entry_clone`, redirect field and
type actions to new entries with `map_entrytarget`, and include or cite
generated entries with `map_entry_nocite`. Generated and target keys expand
captures and, inside nonempty `map_foreach` iterations, `$MAPUNIQ` and
`$MAPUNIQVAL` (assigned deterministic `ltmap…` identifiers instead of
Biber's random ids); outside `foreach` those variables remain literal as in
Biber 2.21. Maps support `map_overwrite` at the `maps` and `map` levels,
`map_foreach` with `$MAPLOOP` substitution over explicit lists, entry fields
and BCF datafield sets, per-type/per-not-type/per-datasource/refsection
restrictions, and `cited`/`nocited`/`citedornocited`/`allnocited`/
`starnocited` conditions. Each datalist is sorted with its own
BCF sorting template, with the global sorting list written last as BibLaTeX
expects, and sections whose BCF declares no global entry datalist receive the
standard one as in Biber 2.21. BCF datalist filters support
`type`/`nottype`, `subtype`/`notsubtype`, `keyword`/`notkeyword`,
`field`/`notfield`, and disjunctive `filteror` groups, so `\printbiblist` and
`\DeclareBiblistFilter` lists select entries per datalist; keyword fields are
written as `\keyw` nodes. Names support BibTeX comma, von-part, suffix, braced
literal and `and others` forms; fields cover BibTeX lists, names, standard
literal fields, verbatim URI/DOI fields, `--` page ranges, numeric month names
and ISO calendar dates and intervals in `date`, `eventdate`, `origdate`
and `urldate`. Each endpoint supports year, month or day precision and
four-digit CE or negative BCE years. Empty endpoints mark unknown dates,
while `..` marks an open bound. Invalid or unsupported endpoints warn;
a valid start is retained when the end is invalid. Seasons, uncertain
or masked dates and timestamps remain unsupported. `@xdata` entries are read as dependencies
through the same source maps and omitted from output with other `skip_output`
entry types. Whole-entry `xdata={key,...}` references copy all resolved
datafields, including names, lists and split date parts but not derived date-era
or unknown-date flags, onto the referring entry in reference order, overriding local fields as
Biber does. Granular `xdata=key-field[-position]` references replace scalar,
list and name fields by whole value, list/name item or explicit position;
nesting is recursive, cycle detection reports an error, and missing entries,
non-`xdata` targets, missing fields and out-of-range positions warn, skip that
reference and append BBL `\warn` nodes. Standard default and `none` sorting
templates are implemented with deterministic text/numeric ordering. Missing
citekeys produce per-section warnings and `\missing{key}` nodes in the BBL, and
sections with no resolved entries are omitted. Empty filtered datalists are
omitted as in Biber 2.21. BCF versions other than 3.21, non-BibTeX
datasources, unsupported glob syntax or limits, and unsupported source map
expressions or actions are rejected or reported rather than silently accepted.
With `labeldateparts` enabled, the native backend supports standard
`authoryear` labels. It derives the label year from the configured date
sources, including date intervals and the `nodate` fallback. It distinguishes
authors by initials or given names and assigns `extradate` and `extraname`
numbers in each sorted list after checking for duplicates across the
refsection. Six multi-entry documents matched Biber 2.21 on BBL fields and
flags and produced identical extracted PDF text with BibLaTeX 3.21 and
pdfLaTeX 1.40.28.

With `labelalpha` enabled, the native backend supports the standard
`alphabetic` style and `anyt` sorting. It evaluates global and per-type
BCF `labelalphatemplate` rules, including ordered alternatives, shorthand
overrides, fixed-width substrings, name-count conditions, case conversion,
separators and literals. It respects `maxalphanames`, `minalphanames`,
`useprefix`, `alphaothers` and `sortalphaothers`. Each sorted datalist
numbers duplicate labels independently with `extraalpha`.

Ten multi-entry documents matched Biber 2.21 on 1,826 ordered BBL field
and flag lines and produced byte-identical extracted PDF text with
BibLaTeX 3.21 and pdfLaTeX 1.40.28. Variable-width label templates,
padding, name ranges and custom label name-part templates remain unsupported.

The native backend resolves `crossref` after source maps and XDATA and
before label generation and sorting. It applies BCF inheritance defaults,
type-pair exceptions, field mappings, `override_target`, `skip` and
per-entry `noinherit` field sets. Nested parents supply fields recursively.
`xref` links entries without copying fields. The `mincrossrefs` and
`minxrefs` thresholds count cited children independently in each refsection.
Missing parents warn and lose their dangling links. Circular inheritance
and exceeded dependency limits stop bibliography generation.

Eleven multi-entry documents matched Biber 2.21 on 89 entries, 754 BBL
field and flag lines and 49 reference strings. Their extracted PDF text
matched byte-for-byte with BibLaTeX 3.21 and pdfLaTeX 1.40.28. Custom
inheritance rules that suppress uniqueness tracking remain unsupported.

The native backend supports static `@set` entries with `entryset` and
dynamic sets declared with `\defbibentryset`. It resolves membership
separately in each refsection after source maps and XDATA, before
crossref counting and inheritance. The first surviving member supplies
missing sorting and label fields. Members retain their declared order
unless `sortsets` is enabled. Missing members warn and are omitted.
Sets accept up to 4,096 member positions, including duplicates.
Circular membership and exceeded dependency limits stop generation.

Fifty-two documents matched Biber 2.21 on ordered BBL fields, flags,
set links and warnings. Fifty produced byte-identical extracted PDF
text with BibLaTeX 3.21 and pdfLaTeX 1.40.28, including ten builds
through the native Latech PDF compiler.

Remaining gaps include custom extra-date scopes, expansion of ambiguous
truncated name lists, per-entry label overrides, annotations,
byte-identical name hashes, full Unicode collation and broader style coverage.
Unsupported Perl regular-expression features include recursive or conditional
patterns, code blocks, script-specific Unicode properties and `\G`.
Arbitrary external commands remain unsupported.

If TeX reports an error, bibliography processing fails, painting fails or the
pass limit is reached, the build leaves the previous PDF and auxiliary files
in place. A limit error names a file that changed. The single-pass command
and standalone `latech bibtex` remain available for inspecting intermediate
output. For virtual projects, see the [Workbench](WEB.md) and
[Wasm API](../packages/latech-math/README.md).

## Run the example

The example uses real Computer Modern regular, bold and italic font programs,
four font instances, ligatures, rules, two pages and captured page offsets.
Supply the metric and program files explicitly. For a local TeX Live layout:

```powershell
cargo build --release --workspace --locked
./target/release/latech source-pdf examples/source-pdf/main.tex `
  -I D:/texlive/2026/texmf-dist/fonts/tfm/public/cm `
  -I D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm `
  --font-map cmr10=cmr10.pfb `
  --font-map cmbx10=cmbx10.pfb `
  --font-map cmti10=cmti10.pfb `
  -o target/source-fonts.pdf
```

TeX Live is one source of font data, not a runtime requirement. Other directories
or absolute file paths work. The engine does not guess that a similarly named
PFB implements a TFM's character slots. It does not automatically download data.

### Choose a TeX Live installation

Pass `--texlive-root D:/texlive/2026` to `source-pdf`, `make-format`,
`run-format --format` or `bibtex`. Latech searches `texmf-var` first for generated
files such as the aggregate font map, then `texmf-dist` for packages, fonts,
encodings and other installed resources. Both directories must resolve inside
the installation and contain a valid `ls-R` filename database. Latech reads
the indexes directly. It does not launch TeX or search the system for an installation.

For a split installation, pass `--texmf-tree` for each indexed directory.
You can mix both options in search order. For example, put
`--texmf-tree D:/my-texmf` before `--texlive-root D:/texlive/2026` to search
a custom tree first. Latech keeps the first occurrence of each canonical
directory and accepts up to 16 distinct trees after expansion.

The document directory and explicit `-I` roots take precedence for TeX source
and metrics. Each tree searches `tex/latex` before `tex/generic` for text and
`fonts/tfm` for metrics. An equal-priority match to distinct files requires a
more specific path or `-I` root. Initialization and the document job share
the same indexes.

An installed configuration can select additional hyphenation languages. The
exercised default TeX Live tree reaches its ancient Greek patterns, which
currently fail on an unset lowercase code under the Unicode source profile.
For an English-only format, supply an explicit English hyphenation configuration
via `-I`. The tree lookup follows its directory database and the documented
LaTeX search order.

`--init init.tex` first executes unformatted initialization through `\dump`,
captures a format in memory, then runs the job independently. Saved font IDs,
metric data and dependency identities survive restoration. Without `--init` or `--format`,
the job starts with INITEX catcodes and zeroed format parameters. The example
therefore sets its grouping and macro-parameter catcodes explicitly.

The scoped integer `\pdfoutput` reads as zero before any assignment. Positive
values select native PDF output. An explicit nonpositive value requires
`--backend dvips`, which paints supported DVI operations into PDF. When the
register is unset at the first page or image registration, the host's configured
backend handles legacy source. Each shipout checks the integer fixed by the
first page or image registration. A saved format retains the register value,
and each restored job acquires its own output lock. PDF mode derives unspecified
paper dimensions from the shipped box and driver offsets.

## Set the PDF version

For a LaTeX document, place `\DocumentMetadata{lang=en-US}` before
`\documentclass` to use the installed kernel's PDF management and XMP.
The TeX Live 2026 example selects PDF 2.0.

In raw pdfTeX-compatible source, set `\pdfmajorversion=2` and
`\pdfminorversion=0` for PDF 2.0. For PDF 1.4 through 1.7, set the major
version to `1` and the minor version to `4` through `7`. Make assignments
before the first PDF page, `\pdfximage`, `\immediate\pdfobj` or
`\immediate\pdfxform`. The writer checks the pair at subsequent output
operations and at the end of the document. A saved format retains both
registers. Versions outside those ranges, late changes and versions too low
for the document produce errors.

Unassigned registers read as `1` and `4`. With no assignments or explicit
object streams the writer chooses PDF 1.7 or newer as required.

## Tag a PDF

Place `\DocumentMetadata{lang=en-US,testphase=phase-III}` before
`\documentclass` to request the installed kernel’s tagging support.
For the [article and list example](CONFORMANCE.md#base-classes-and-required-packages),
the package supplies the structure tree, parent tree, namespaces, role
mappings and marked content. Latech resolves deferred PDF objects and
checks the catalog’s `/MarkInfo` and `/StructTreeRoot` entries before
publication. Hyperref links and bookmarks under this profile use structure
destinations, annotation `/StructParent` records, `/SD` actions and a
structure opening action; Latech preserves those links when writing the tagged
PDF, including hyperref PDF-management external-file links whose annotation
`/A` points to an action object and whose `/GoToR` `/F` points to a FileSpec
object. Remote-file `/GoToR` actions can carry an identifier string and view
in their remote `/SD` array, or reference an emitted remote destination
object. Catalog opening actions can reference action and destination objects
or use the indirect object form emitted for hyperref's `pdfstartpage` and
`pdfstartview` settings. Local page bookmarks and direct local `/GoTo` actions
preserve page references and validated opening views. Bookmarks can also
reference emitted structure elements through indirect or direct `/SE` forms;
dvips `/OUT` pdfmarks can reference linked named structure elements with
`/SE {name}`, nested `/Count` bookmarks, and local `/GoTo` action `/SD`
arrays, while `/GoToR` actions support remote `/SD` identifier arrays. Catalog
`/AcroForm` field hierarchies and `/XFA` stream or packet-array references are
validated and relocated. A successful build alone cannot certify PDF/UA
compliance.

Save this example as `tide.tex` and run `latech build tide.tex`.
Use `pdfinfo -struct-text tide.pdf` to inspect the heading, paragraph,
list labels and item bodies in reading order.

```tex
\DocumentMetadata{lang=en-US,testphase=phase-III}
\documentclass{article}

\begin{document}
\section{Reading}The tide rose slightly.\begin{itemize}\item Low tide at noon.\item High tide at six.\end{itemize}
\end{document}
```

### Spaces in extracted text

Use `\pdfinterwordspaceon` to emit a space character for qualifying
horizontal gaps in PDF text. The decision uses the font’s interword
space and shrink at shipout. `\pdfinterwordspaceoff` disables automatic
insertion. `\pdffakespace` emits a space at the current position without
adding TeX glue or moving the next glyph. The writer uses the font’s
encoded blank when available and a separate blank glyph when needed.
The commands affect output in shipping order, including deferred forms.
Classic DVI rejects all three commands.

## Set coordinate precision

Assign `\pdfdecimaldigits` before the first shipout to control native PDF
coordinates. The writer limits the effective precision to 0 through 4
decimal places. The register keeps its assigned value for TeX queries.
A later assignment leaves output precision unchanged. With no assignment,
the register reads as 3 and the writer keeps its original precision.

With explicit coordinate precision, native text starts from a rounded
origin. The writer groups compatible glyphs in PDF `TJ` arrays and uses
relative adjustments for kerning and spacing. A line move uses `Td` relative
to the previous rounded line origin. Glyph advances and spacing adjustments
leave that origin unchanged. Font sizes use four decimal places. The first painted size of a TeX font determines its PDF widths,
rounded to a tenth of a thousandth of an em. Each size uses its own advances
to calculate spacing. Two TeX fonts can share a Type 1 program while using
different metrics or encodings.

Text groups end at graphics and text extraction boundaries. Custom special
handlers still receive individual glyphs. At low precision, thin rules can
become device hairlines. The writer rejects a page dimension that rounds
to zero.

`\pdfpkresolution` is a scoped integer. The first PDF page or immediate
form fixes the [bitmap resolution](#pk-bitmap-fonts). In explicit PDF mode
a zero value becomes 72. The effective value is clamped to 72–8000 dpi.
Vector fonts are unaffected. Latech does not read custom `texmf.cnf`
resolution overrides.

## Compress PDF output

Set both controls before the first PDF output operation. This example
writes a PDF 1.7 page with compressed page data, an object stream, and a
cross-reference stream.

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfminorversion=7
\pdfobjcompresslevel=2
\pdfcompresslevel=9
\shipout\hbox{\vrule width20bp height10bp depth0pt}
\end
```

`\pdfobjcompresslevel` controls which objects the writer packs. The first
PDF output operation fixes the policy for the document. A nonpositive
level keeps the classic cross-reference table. Level 1 packs native
objects, level 2 also packs imported objects, and level 3 or higher also
packs the document information dictionary. Stream objects remain separate.
Packing requires PDF 1.5 or later. A positive level with an unset minor
version uses the TeX default of 1.4. At 1.4 the engine warns and disables
object streams.

`\pdfcompresslevel` controls the bytes inside generated streams. Levels
1 through 9 enable Flate compression with increasing search effort. Zero
and negative values disable it. Values above 9 fail when used. An unset
register reads as 9 but leaves the writer's existing output uncompressed.
Assign the level explicitly to enable compression. Imported streams and
JPEG images retain their original encoding.

Page data uses the level in effect at shipout. Full object streams close
after 100 members and use the level of their last member. Final partial
batches and the cross-reference stream use the end-of-job level. The
number of objects emitted per page can differ from pdfTeX, so a change
mid-document can affect a different batch.

## Draw with TikZ and PGF

With TeX Live 2026 on your path, try the [velocity graph](../examples/source-latex/tikz.tex).

```powershell
latech build examples/source-latex/tikz.tex -o trip.pdf
```

Latech executes the installed `standalone` class, TikZ and PGF. The example
uses two shaded triangles to show how a round trip can have zero displacement
and a distance of 16 metres. The PDF contains vector paths and selectable
text. If you supply your own `.ltf`, [capture it again](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
to include the new PDF primitives.

The graph matched pdfLaTeX at 72, 144, 216 and 300 dpi. Another 18 examples
using `article` and `standalone` matched at 144 dpi in page geometry,
extracted text and pixels. They covered PGF paths, labeled nodes and arrows,
scaled and rotated scopes, a PGFPlots graph, an electrical circuit, shading,
patterns, opacity and transparency groups.

For a graph with a legend, build the [charging curve](../examples/charging-curve/main.tex).
PGFPlots reads two series from [charging.csv](../examples/charging-curve/charging.csv).
Change the samples and rebuild the folder to update both curves.

```powershell
latech build examples/charging-curve -o charging-curve.pdf
```

The document includes a numbered figure and a clickable reference.
The builder repeats the run to resolve the figure number.

## Build a Beamer presentation

Run `latech build examples/charging-slides -o slides.pdf` to compile
[three frames](../examples/charging-slides/main.tex) into five pages.
Advance from page 2 to page 3 to reveal the first time constant. On the
last page, the return button links back to the annotated graph.

The native PDF matched pdfLaTeX in extracted text and pixels on all five
pages at 144 dpi. The 104 annotation rectangles and actions matched,
including 20 viewer commands, as did all 14 named destinations. This
comparison checked the files. Each PDF viewer decides which commands it
implements.

`\pdfsetmatrix` link rectangles and destinations follow pdfTeX's annotation
matrix stack across `\pdfsave` and `\pdfrestore`, including translation,
scaling and rotation. Coordinates use double precision. Raw `\pdfliteral`
transforms do not change PDF annotation rectangles or destinations, matching
pdfTeX. Arbitrary actions remain open.

The [WASM library](../packages/latech-math/README.md#stock-classes-and-packages)
also compiled this deck in two passes with a supplied stock format.
Its PDF matched the native file byte for byte.

## PDF drawing operations

The native writer accepts positioned, `direct` and `page` forms of
`\pdfliteral` for paths, clipping, color, line styles, graphics state,
text rendering modes and coordinate transforms. It checks named graphics
states, shadings and pattern selections against the page or form resources.
Unsupported operators and missing resources produce errors. Use TeX for
labels. Raw text-showing operators such as `Tj` and `TJ` and arbitrary PDF
programs are outside the literal grammar. The `Tr` operator accepts an
integral text rendering mode from 0 through 7 as a bounded graphics-state
change, enabling real `ocgx2` `ocgcolorlinks` clipping sequences such as
`q 7 Tr ... re f ... 0 Tr Q`. The writer preserves their order with
surrounding text runs and rendered content. A soft mask can paint on a page
or within a form. Its target
must be a transparency group. Luminosity masks need a device color space.
A mask group and the forms it paints cannot activate another mask.
Externalization through shell commands is unavailable.

Classic DVI cannot encode shipped PDF forms, objects, page attributes or
resources. The DVI command reports their source location and leaves the
previous output intact.

### Deferred PDF literals and links

`\pdfliteral shipout` stores the tokens for expansion when the box ships.
Use `shipout direct` or `shipout page` to select the corresponding coordinate
mode. Each shipped copy expands its own tokens. This also applies to
leaders and to content shipped into a form.

The native writer accepts `/Artifact BMC`, tagged runs such as
`/P << /MCID 0 >> BDC` and their closing `EMC`. A `BDC` property
dictionary preserves its direct operand bytes and accepts string entries
`/ActualText`, `/Alt`, `/E` and `/Lang`, a name `/Type`, an unsigned
`/MCID`, and nested direct dictionaries, arrays, names, strings, numbers,
booleans and `null`. The writer validates the direct property-list
grammar, bounded nesting and entry counts before emission; indirect
references in direct property dictionaries and malformed values fail with
an `invalid marked content` diagnostic. The `/OC` resource-name form accepts
both `/OC /name BDC` and `/OC/name BDC`, without requiring whitespace between
the tag and the property name. Each page or form must balance
its own marks, with at most 256 nested levels. An MCID must be a
nonnegative integer no larger than 2147483647 and unique within that
stream. These operators alone do not create a structure tree or establish
accessible PDF conformance.

`\pdfrunninglinkoff` suspends automatic continuation of an active link onto
subsequent lines. `\pdfrunninglinkon` resumes it. A three-line paragraph
with the middle line disabled matched both pdfTeX link rectangles.
Explicit links in repeated leaders follow each painted copy. Two probes
differ from pdfTeX, which repeated oversized rectangles in those examples.
Limits are 8,191 rectangles per page, 65,535 per job and 16 MiB for targets.

## Escape PDF strings and names

With `--pdftex-compat` or a format captured with it, `\pdfescapestring`,
`\pdfescapename`, `\pdfescapehex` and `\pdfunescapehex` convert expanded
token lists like `\special`. `\pdfescapehex` emits uppercase hexadecimal
bytes. `\pdfunescapehex` ignores non-hex bytes, accepts either case and pads
an odd trailing digit with a zero low nibble. `\pdfescapename` drops NUL and
escapes bytes outside 33–126 plus the PDF name delimiters as `#XX`.
`\pdfescapestring` escapes `(`, `)` and `\` and writes three-digit octal
escapes for bytes outside 33–126. Classic-byte tokens retain their byte
values; output bytes become category-12 tokens, except byte 0x20 becomes a
space token. Converted input bytes and output are each limited to 1 MiB.
Recapture older formats to add the bindings.

## Add PDF objects and page resources

`\pdfpageref 2` expands to the source object number for physical page 2,
even before that page ships. The writer resolves that reference to the
actual page in the PDF. Source numbers can differ from pdfTeX's after
shipout. A nonpositive page number fails. A query for an unshipped page
warns at the end of the job. A dangling reference inside a PDF object fails.

Use the native backend with `--pdftex-compat` or a format built with that
option. This example registers an extended graphics state and rotates the
page. Declaring the resource alone leaves the rule opaque.

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfobj reserveobjnum
\edef\state{\the\pdflastobj}
\pdfobj useobjnum \state {<< /Type /ExtGState /ca .75 >>}
\def\space{ }
\edef\setup{\pdfpageresources={/ExtGState << /Fade \state\space 0 R >>}}
\setup
\pdfpageattr={/Rotate 90}
\shipout\hbox{\pdfrefobj\state\vrule width20bp height10bp depth0pt}
\end
```

`\pdfobj reserveobjnum` reserves a number. `\pdflastobj` returns the latest
object number. `\pdflastlink` returns the most recently allocated link
number or zero before the first link. A reference to a copied link resolves
to the first shipped annotation. Define the reserved object with `\pdfobj useobjnum`. A shipped
`\pdfrefobj` writes a deferred object once. Use `\immediate\pdfobj` to write
it at definition time. A dictionary reference alone cannot trigger a
deferred object or form.

`\pdfobj` takes one PDF value. Use `\pdfobj stream {data}` to generate a
stream. Put `attr {...}` before the data to supply stream dictionary
entries. Use `file {path}` in place of the value or data to read bytes
from a file. Latech calculates `/Length` for generated streams. With Flate
compression enabled, explicit `/Filter` or `/DecodeParms` entries cause
an error. Latech does not interpret commands inside user-supplied streams.

`\pdfpageattr` and `\pdfpageresources` supply dictionary entries without
the outer `<< >>`. Shipout reads the stored tokens without expanding them.
The example uses `\edef` to insert the number before assignment. Objects,
images, and forms share a limit of 4,096 registrations per job. Latech maps
`n 0 R` references to the final numbers of emitted objects, registered
images, and shipped forms. It preserves strings and stream data. Unknown
numbers, nonzero generations, duplicate keys, and conflicts with generated
entries fail. For example, a custom `/XObject` dictionary cannot replace
one the writer needs for an image on the same page.

`\pdfpagesattr` supplies dictionary entries for the root page tree `/Pages`
object without the outer `<< >>`. It is a scoped token-list parameter like
`\pdfpageattr`, but the PDF writer reads its final value when the job
finishes, so every page inherits the resulting page-tree attributes. The
stored tokens are printed without expansion. Entries are parsed as one PDF
dictionary and `n 0 R` references use the same source object resolution as
`\pdfpageattr`. Unknown numbers, nonzero generations, duplicate keys, and
conflicts with the reserved `/Type`, `/Count`, `/Kids` or `/Parent`
page-tree entries fail. Explicit DVI output ignores the parameter, while
classic DVI rendering rejects nonempty page-tree attributes. Recapture older
formats to add the binding.

### Embed a PDF/A output intent

Supply an RGB ICC profile as `screen.icc` alongside the source file. This
example attaches the profile to the document catalog with `--pdftex-compat`.

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1 \pdfminorversion=7
\def\space{ }
\immediate\pdfobj stream attr{/N 3 /Alternate /DeviceRGB} file{screen.icc}
\pdfcatalog{/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1
  /OutputConditionIdentifier (sRGB) /Info (sRGB screen)
  /DestOutputProfile \the\pdflastobj\space 0 R >>]}
\shipout\hbox{\vrule width20bp height10bp}
\end
```

In pdfmark, supply the ICC bytes as a PostScript string named `profile`.
Successive string writes append to the stream.

```postscript
mark /_objdef {icc} /type /stream /OBJ pdfmark
mark {icc} << /N 3 /Alternate /DeviceRGB >> /PUT pdfmark
mark {icc} profile /PUT pdfmark
mark {Catalog} << /OutputIntents [<< /S /GTS_PDFA1
  /OutputConditionIdentifier (sRGB) /Info (sRGB screen)
  /DestOutputProfile {icc} >>] >> /PUT pdfmark
```

Both backends accept one `/GTS_PDFA1` dictionary in `/OutputIntents`.
The array and dictionary can each be direct or indirect. The dictionary
requires a nonempty `/OutputConditionIdentifier` string and an indirect
`/DestOutputProfile` stream. Optional entries are `/Type /OutputIntent`
and the strings `/OutputCondition`, `/RegistryName`, and `/Info`.

The stream requires `/N 1` for gray, `/N 3` for RGB, or `/N 4` for CMYK.
An optional `/Alternate` must name the matching device color space.
Native streams can be raw or Flate-compressed. The decoded limit is 16 MiB.
Latech checks the ICC header, monitor or printer class, color space,
connection space, and tag bounds. ICC 2.0 through 2.2 require PDF 1.4.
ICC 2.3, 2.4, and 4.0 require PDF 1.5. ICC 4.1 requires PDF 1.6, and ICC
4.2 requires PDF 1.7.

Latech rejects other intent types, multiple intents, and unsupported keys.
It does not evaluate ICC transforms, check page colors against the profile,
or generate PDF/A or PDF/UA identification metadata. An output intent
alone does not establish conformance to either standard. Importing pages
from PDFs with `/OutputIntents` remains unsupported.

## Save positions

With `--pdftex-compat` or a format captured with it, `\pdfsavepos` inserts a
zero-size whatsit into the current TeX list. When its page or form ships,
pdfTeX updates the read-only integer registers `\pdflastxpos` and
`\pdflastypos`. Both start at zero. Use `\the\pdflastxpos`,
`\number\pdflastypos` or another internal-integer context; a standalone query
reports the usual illegal-mode diagnostic. A deferred `\write` after the
whatsit in the same list sees the position recorded at shipout.

Coordinates are TeX scaled points from the page or form frame. On a page, X is
the effective horizontal origin plus the position from the left edge, and Y is
the page height minus the effective vertical origin and the distance down from
the top. The effective origins combine `\pdfhorigin`/`\pdfvorigin` (or the
native fallback) with `\hoffset`/`\voffset`. A zero `\pdfpagewidth` or
`\pdfpageheight` follows the shipped extent plus twice the corresponding
offset; a legacy page without pdfTeX dimensions uses the native A4 fallback.
Forms use local coordinates with X from the left edge and Y from
`height + depth` minus the distance down. `\pdfsavepos` paints nothing, so
PDF content and classic DVI output are unchanged.

The page list is traversed before its referenced forms. A form records its
position once when first shipped; an immediate form records it when
`\pdfxform` runs. Leaders process each repeated copy. In explicit DVI mode
(`\pdfoutput=0`), positions include TeX's one-inch DVI origin (4,736,286
scaled points) and `\hoffset`/`\voffset`. This example records a page position
in a deferred write:

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfpagewidth=300bp \pdfpageheight=200bp
\pdfhorigin=20bp \pdfvorigin=30bp
\immediate\openout0=savepos.aux
\setbox0=\hbox{\kern11bp\pdfsavepos
  \write0{P=\the\pdflastxpos,\the\pdflastypos}}
\shipout\box0
\immediate\closeout0
\end
```

The deferred write expands during shipout and records `P=2039234,10919773`.
Recapture older formats without pdfTeX compatibility metadata to add these
bindings; pdfTeX-compatible snapshots add them on load.

## Place a PNG or JPEG image

Save this source as `figure.tex` beside `figure.png`. To place a JPEG, use its
filename in the `\pdfximage` argument.

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfximage width 72pt {figure.png}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end
```

```powershell
./target/release/latech source-pdf figure.tex -o target/with-image.pdf
```

Omit the dimensions to use the image's physical pixel density or the TeX
fallback resolution. JPEG density comes from a JFIF or Exif marker immediately
after the start marker. Use `\pdfimageresolution` to set the fallback.
`\pdflastximage` identifies an image registration in the current job. Keep
definitions in a saved format and register their images when running the
document.

The PDF backend preserves PNG grayscale, RGB, indexed color and transparency.
For a supported PNG `iCCP` chunk it embeds the profile and rendering intent
in the PDF. It checks the header, color model, tag boundaries and a 16 MiB
limit on the decompressed profile. PDF readers apply the color transform.
A PNG with only `gAMA` or `cHRM` color information still requires an sRGB
or ICC declaration.
It embeds the original bytes of 8-bit baseline, extended sequential, and
progressive JPEGs with grayscale, RGB, or CMYK color. For Workbench or the WASM
API, include the image in `binaryFiles`. The compiler reports a diagnostic for
unsupported color profiles.

Use `\pdfximage attr {/Interpolate true}{figure.png}` to request
interpolation when a PDF viewer scales the image. An explicit `false`
disables the request. An omitted setting leaves the entry out of the
PDF. The writer preserves these settings for PNG, JPEG and imported PDF
pages. It keeps generated soft masks separate. Other raster attributes
produce a diagnostic. In Rust, handle `SourceImage::RasterWithInterpolation`
for images that specify the flag. Images without it still use
`SourceImage::Raster`.

## Include a page from a PDF

Save this source as `figure.tex` beside `chapter.pdf`. It places the last page
using its CropBox.

```tex
\catcode123=1 \catcode125=2
\pdfoutput=1
\pdfximage {chapter.pdf}
\pdfximage page \pdflastximagepages cropbox {chapter.pdf}
\shipout\hbox{\pdfrefximage\pdflastximage}
\end
```

```powershell
./target/release/latech source-pdf figure.tex --offset-sp 0 0 -o target/with-page.pdf
```

PDF page numbers start at 1. The default selection is page 1 and its CropBox.
Use `mediabox`, `cropbox`, `bleedbox`, `trimbox`, or `artbox` before the filename.
Latech respects the source page's rotation, which must be a multiple of 90
degrees. To size the image box, put `width`, `height`, or `depth` before the page
selection. `\pdflastximagepages` reads as zero before any image registration, then
reports the source PDF's page count or 1 for a PNG or JPEG.

With `--pdftex-compat` or a format captured with it, the scoped integer
parameter `\pdfpagebox` changes the default page box used by `\pdfximage` when
the image has no explicit box keyword. Its values match pdfTeX: 0 keeps the
CropBox default, 1 selects MediaBox, 2 CropBox, 3 BleedBox, 4 TrimBox and 5
ArtBox. An explicit page-box keyword overrides `\pdfpagebox`, and the image
keeps the box selected when `\pdfximage` runs even if the parameter changes
before shipout. Other values fail a PDF inclusion with `unknown value of
pagebox spec (N)`; raster images ignore the default and still reject explicit
page-box keywords. `\pdfpagebox` is separate from `\pdfpagesattr`, which sets
the output document's page-tree dictionaries.

The obsolete pdfTeX integer parameters `\pdfforcepagebox` and
`\pdfoptionalwaysusepdfpagebox` are available under the same compatibility
mode and also start at zero. At each `\pdfximage`, a nonzero
`\pdfoptionalwaysusepdfpagebox` emits `PDF inclusion: Primitive
\pdfoptionalwaysusepdfpagebox is obsolete; use \pdfpagebox instead.`, copies
its value into `\pdfforcepagebox`, and resets itself to zero. A positive
`\pdfforcepagebox` then overrides both an explicit page-box keyword and
`\pdfpagebox`, emitting `PDF inclusion: Primitive \pdfforcepagebox is obsolete;
use \pdfpagebox instead.` once per job unless the optionalways warning already
silenced it. Nonpositive values are ignored; an unknown positive value still
fails with `unknown value of pagebox spec (N)`. Both are scoped TeX integer
parameters whose values survive dumps. Their transfer updates the current
values directly as pdfTeX does, while the warning state resets in every job.
Raster images ignore the selected box but still process the aliases, transfers
and warnings when `\pdfximage` runs.

Under the same compatibility mode, the scoped integer
`\pdfinclusionerrorlevel` controls how an included PDF whose effective version
is newer than the selected output version is reported. A positive value fails
`\pdfximage` with `PDF inclusion: found PDF version <1.7>, but at most version
<1.4> allowed`; zero emits that message as a warning and continues; a negative
value suppresses both. The selected output version comes from
`\pdfmajorversion` and `\pdfminorversion` when either is assigned, with the
other defaulting to 1 or 4, or PDF 1.7 when neither is assigned and the writer
starts from its default version. Each `\pdfximage`
checks the PDF version, including repeated inclusions of the same file. In
compatibility mode the writer keeps the selected output version after a
warning instead of failing on the imported Form version, matching pdfTeX. The
obsolete integer `\pdfoptionpdfinclusionerrorlevel` starts at zero. At each
`\pdfximage`, any nonzero value emits `PDF inclusion: Primitive
\pdfoptionpdfinclusionerrorlevel is obsolete; use \pdfinclusionerrorlevel
instead.`, copies itself into `\pdfinclusionerrorlevel`, and resets itself to
zero. That transfer also happens for raster inclusions, and negative values
warn and transfer as well. Both integers are scoped and survive dumps; their
transfers update current values directly like pdfTeX's obsolete page-box
aliases.

The scoped integer `\pdfsuppresswarningpagegroup` also starts at zero. When a
shipped page directly places more than one included PDF page that carries a
page `/Group`, Latech emits `PDF inclusion: multiple pdfs with page group
included in a single page` once per job unless the parameter is nonzero at that
shipout. Included PDF pages nested inside `\pdfxform` forms do not trigger the
page warning. The parameter survives dumps, while the one-per-job warning
state resets for each job. Without pdfTeX compatibility, Latech does not emit
this page-group warning and keeps its stricter imported PDF version check.

With the same compatibility mode, the scoped dimension parameter
`\pdfpxdimen` sets the `px` unit for dimension and glue scanning. It starts at
65,782 scaled points (displayed as `1.00375pt`), pdfTeX's one-bp default, and is
independent of `\pdfimageresolution` and `\pdfpkresolution`. For example,
`\pdfpxdimen=1in \divide\pdfpxdimen by 96` makes `1200px` equal
`59203200` scaled points (`903.36914pt`). The parameter also works in explicit
DVI mode because it participates in ordinary TeX dimension arithmetic. Without
pdfTeX compatibility, `px` remains an illegal unit.

Native PDF mode imports the drawing commands, fonts, and transparency as a
Form XObject. It reads unencrypted PDF 1.0 through 1.7 and PDF 2.0 with classic
cross-reference tables or streams, including incremental updates and
Flate-compressed object streams. For hybrid files, Latech searches the
current table, its supplemental stream, then earlier revisions.

The newer of an input PDF's header and catalog versions determines the
version required to embed its page. When the writer selects PDF 2.0, it also
includes a trailer file identifier.
Encrypted PDFs, named page selections, and paint resources that depend on
unsupported catalog features produce diagnostics. For Workbench or the WASM
API, supply the source PDF in `binaryFiles`.

## Scale or rotate PDF content

Use `\pdfsave` and `\pdfrestore` to delimit a graphics state on a
shipped page. `\pdfsetmatrix{a b c d}` takes four space-separated
decimal coefficients and applies them around the current TeX reference
point. Later glyphs, rules, and images paint through that matrix. TeX
box dimensions continue to control layout.

This example paints a 36 pt image at 1.5 times its original size. The
zero-width box keeps the save and restore at the same reference point.

```tex
\catcode123=1 \catcode125=2
\pdfximage width 36pt {figure.png}
\shipout\hbox{\pdfsave\pdfsetmatrix{1.5 0 0 1.5}
  \hbox to 0pt{\pdfrefximage\pdflastximage\hss}\pdfrestore}
\end
```

Compile this source with the same `source-pdf` command as the PNG example.

## Use the stock LaTeX PDF graphics driver

Capture the [stock TeX Live format](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
with `--pdftex-compat` to let LaTeX select the pdfTeX driver. The same
option works on `source-pdf` with a fresh source job or `--init`. It selects
classic-byte input. With `--format`, the snapshot supplies these settings.

To select the driver on every job while keeping Latech's default identity,
use this custom `pdf-init.tex` initialization source. The saved job hook
selects expl3's pdfTeX backend before LaTeX reads the class.

```tex
\pdfoutput=1
\begingroup
\catcode123=1 \catcode125=2
\global\everyjob{\RequirePackage[backend=pdftex]{expl3}}
\endgroup
\input latex.ltx
```

Pass `--input-mode classic-bytes` to `make-format` for this installed kernel.
Supply the TeX Live tree and the English-only hyphenation configuration
described above. Build the saved format with the same Latech core revision
used by the CLI, LSP, or WASM runtime.

With that format, an article that loads stock `graphicx` can use
`\includegraphics[page=2,pagebox=trimbox]{chapter.pdf}`. Use `width` and `angle`
to scale and rotate included PDF, PNG, or JPEG images. For PDF input, the
driver supplies a transparency group. A group declared by the PDF page takes
precedence. With a fresh pdfTeX-compatible format, `viewport,clip` and
`trim,clip` use PDF Form XObjects for cropped figures.

`\pdfxform` consumes a non-void TeX box register. `\pdflastxform`
identifies the resulting form and `\pdfrefxform` inserts a reference.
Copies share a stream with its own fonts, images, bounding box and
color state. CVM can also emit a [version for a marked
passage](#build-a-journal-article). The handle is local to the job and
can differ from the final PDF object number.
Use `\pdfxform attr {...} resources {...} 0` to add
dictionary entries to the form and its local resources for box 0. Both
operands are optional. The
[object and resource rules](#add-pdf-objects-and-page-resources) also
apply to forms. Use `\immediate\pdfxform` when a dictionary provides
the only reference to the form. Links inside forms remain unsupported.

Supply the font programs and grant the document's auxiliary outputs when
running `source-pdf`.

## Save initialization for later processes

`make-format` executes initialization through `\dump` with the same provider
policy as `source-pdf --init`, then saves a bounded native snapshot:

```powershell
./target/release/latech make-format init.tex -I tex-inputs -o saved.ltf
./target/release/latech source-pdf job.tex --format saved.ltf -I tex-inputs `
  --font-map cmr10=fonts/cmr10.pfb -o job.pdf
```

The default saved filename replaces the initialization filename's extension
with `.ltf`. `--format` and `--init` are mutually exclusive. Loading a format
does not execute initialization again or replay its staged outputs/messages.
`make-format` publishes any successful initialization text outputs once, along
with the snapshot. All destinations are validated and staged before publication.
If a later installation fails, the host attempts to restore earlier files.
The format file itself, current tree databases and retained initialization
inputs remain protected against later job PDF or auxiliary output collisions.
Fresh `--init` outputs retain their initialization-phase ownership while all
combined destinations and current job dependencies are checked before writing.

Latech native snapshots use a [versioned format and execution profiles](NATIVE-FORMAT.md).
Reads are capped at 256 MiB. Invalid, truncated, corrupt, trailing or
incompatible data fails before publication.
The selected file contains frozen initialization sources, font metrics and
definitions. It is not automatically refreshed when those dependencies change;
run `make-format` again to adopt changed initialization inputs. Newly read job
files still use the current command's provider.

Search roots, file providers and output grants are supplied afresh for every
job. `-I` remains ordered after parent-relative lookup. `--texmf-tree DIR`
explicitly parses `DIR/ls-R`: text searches `tex/latex` then `tex/generic`,
and binary TFM metrics search `fonts/tfm`, after ordinary roots. Names match
the database exactly; equally ranked distinct existing files require an
explicit directory or tree-relative filename. Missing listed files are skipped,
unlisted files are not discovered, and selected canonical paths must remain
inside the tree. This bounded policy uses only the supplied indexes. Both
`make-format` and `source-pdf` support these trees. `source-pdf` also uses them
for the indexed font and dvips header lookups below. The graphic file search accepts indexed
PDF, PNG, JPG and JPEG files under `tex/latex` and `tex/generic` in that
order. TeX source reads still exclude these binary files.

`--input-mode classic-bytes` selects the classic TeX input boundary for both
initialization and its restored job: each physical byte is a character
0..255 before lazy `^^` decoding and category lookup. Use this with unchanged
8-bit LaTeX kernels and their `inputenc`/UTF-8 macros. The default `unicode` mode
continues to read Unicode scalar values for existing native and extended uses.
Already scanned macro tokens retain their values and categories in both modes.
Formats retain their selected mode and reject a conflicting override.

For `source-pdf` and `source-dvi`, `--code-limits native|tex82|etex` selects
[numeric character and register bounds](NATIVE-FORMAT.md#numeric-code-limits)
separately. Fresh jobs and `--init` default to `native`. Jobs using `--format`
inherit the saved limits and reject conflicting values. The TypeScript/WASM
source API accepts the same choices as `codeLimits` on `makeSourceFormat`.
Saved-format jobs inherit the choice and accept a matching `codeLimits`
assertion; a conflicting value fails with a `ParseError` code `options` before
execution.

Classic mode also accepts non-UTF-8 main files, includes and numbered read
streams through the physical-source provider API. `MemoryFiles::insert_bytes`
supplies the same input boundary for virtual files. Execution retains every
original byte; it never guesses an encoding or scans a transcoded display.
Unicode mode and the existing text provider APIs remain strict UTF-8.

Source maps keep physical bytes and spans separately from display text. A
non-UTF-8 snapshot displays valid UTF-8 runs unchanged and invalid bytes as
`^^hh`, with an indexed mapping to valid Unicode diagnostic positions. The
16 MiB physical input limit bounds its display to at most 64 MiB and its
byte-to-display index to approximately 3 MiB. UTF-8 snapshots keep the original
shared-string path without that index. Native formats retain the physical
bytes and rebuild the display index under the decoder's allocation budget.
Generated outputs remain bounded text/`^^` output, not arbitrary binary writes.

## Explicit dvips resources and native procedure transport

LaTeX uses `\special{}` as an empty marker for link targets in vertical mode.
The native PDF backend paints nothing for empty specials. It validates dvips
`papersize=width,height` declarations and warns once per document that they have
no effect on native PDF dimensions. For example, `standalone` sets
`\pdfpagewidth` and `\pdfpageheight` before emitting a matching special.
Native PDF uses those registers even if the special gives a different size.
Malformed declarations remain errors, and other nonempty specials are errors
unless they use the bounded native color/background forms below.
DVI retains the original special bytes.

The native backend executes bounded dvips color and background specials directly,
without `--backend dvips` or an external `color.pro`. `color push ...`,
`color pop` and global `color ...` resets maintain a nested device-color stack
that persists across pages. Pops reapply the preceding color without restoring
other graphics state, and popping the baseline is a no-op. Supported color
programs are numeric `gray`/`grey`, `rgb` and `cmyk` forms, the standard dvips
named table including `Black`, `White`, `Red` and the other `color.pro` names,
and quoted programs containing one `setgray`, `setrgbcolor` or `setcmykcolor`
operation. Numeric components are finite and clamped to 0..1.

`background ...` declarations are prescanned so the last declaration on a page
paints that whole page behind content and persists to later pages. `background
White` and `background "newpath clip` (emitted by `\nopagecolor`) clear the
background for that page and later pages; an empty declaration leaves it intact.
Each page replays its entry foreground color. Every color update sets both
nonstroking and stroking Gray, RGB or CMYK PDF color, so glyphs, filled rules
and thin stroked rules inherit the current color.

HSB, arbitrary PostScript color programs, `ps:` programs, headers and other
nonempty specials remain explicit errors. Bounds are a 128-entry color stack,
64 KiB per color program, 120 bytes per background declaration and a 16 MiB
cumulative color-plan allocation budget.

Select `--backend dvips` to execute
PostScript resources and transport supported graphics into the native PDF writer.
The renderer resolves `tex.pro`, `special.pro`, `color.pro`, and headers requested
by shipped specials through the supplied `ls-R` indexes under `dvips/`.
Indexed header filenames must end in `.pro`. To override a header, supply an
exact, case-sensitive `--ps-header name=path` binding, for example
`--ps-header l3backend-dvips.pro=D:/texlive/2026/texmf-dist/dvips/l3backend/l3backend-dvips.pro`.
Use the same option to supply headers when compiling without a TeX Live tree.
The bounded PostScript VM parses and executes the selected files and has no
filesystem, process, or network access.

Header specials are prescanned across all shipped pages in encounter order and
deduplicated by exact requested name. Their optional `pre`/resource/`post` code
executes before page one. The actual `tex.pro` procedures `@start`, `bop`, `a`,
`p`, `v` and `eop` then execute, including supported start/page/end hooks. Glyphs
use the caller's embedded Type1 program and actual program advances; positioning
and graphics changes made by executed procedures affect the PDF. Rules pass
through the actual rule procedures and image matrix. Save/restore covers local
dictionary, procedure, array and string aliases, graphics state and clipping.
The driver uses a scaled-point device grid, preserving native source precision.
Each source glyph is positioned through `a` and painted through `p` separately.
This native protocol does not reproduce dvips's string batching/compression;
resources that depend on that driver protocol need additional implementation.

The supported language includes bounded dictionaries, arrays, strings, procedures,
stack/arithmetic operations, conditionals and iteration, affine matrices, paths,
fill, native path strokes, clipping, device gray/RGB/CMYK colors and bounded string/procedure image
masks whose data sources do not change graphics state. Restoring a font from a
different source glyph capability is rejected. General PostScript font creation
and selection, executable strings, external IO, systemdict enumeration, arbitrary
page splitting and other special forms remain unsupported.
Unknown operations fail when executed; an uncalled stored procedure may contain
unresolved names. Successfully loading a resource is not evidence that every
procedure it defines is implemented. This is a finite native backend, not general
PostScript or complete dvips compatibility.

Strokes retain cubic curves and the path's device coordinates. At stroke time,
the backend maps that path into the current user space and emits a native PDF
stroke under the full current affine matrix. This preserves the transformed pen
under nonuniform scale, shear and reflection, including paths built under
changing matrices. Line width (including zero-width hairlines), caps, joins,
miter limits and dash patterns are saved graphics state; their corresponding
queries are supported. `currentdash` returns the original array alias, while
painting uses the numeric pattern captured by `setdash`. A nonempty stroke
requires an invertible stroke-time matrix. `strokepath`, stroke adjustment,
flatness setters and arbitrary PostScript font stroking remain unsupported.

Page `ps:` programs position through the actual `a` procedure before and after
execution. `ps::` programs continue from the current point without positioning;
`ps::[begin]` and `ps::[nobreak]` position once before execution, and
`ps::[end]` continues without positioning. Quote specials execute the actual
`special.pro` procedures
`@beginspecial`, `@setspecial` and `@endspecial`; supply that program explicitly
with `--ps-header special.pro=D:/texlive/2026/texmf-dist/dvips/base/special.pro`.
It is loaded after explicit headers, matching dvips's prescan ordering. Raw
programs may preserve save state across adjacent specials, as used by pict2e.
Draws carry their VM page-submission index; painting after a page's `showpage`
is rejected instead of being appended to that already submitted native page.
The `plotfile` and shell-command specials are unsupported.

With `--backend dvips` and no configured dimensions, the last shipped
`papersize=width,height` special sets the size of every page. This is the
special emitted by the stock `geometry` package with its `dvips` driver.
If either axis is configured, every declaration must match the configured pair,
using A4 for an omitted axis. A mismatch reports the required scaled-point pair.
Dimensions use dvips's integer unit conversion and decimal precision. Each
dimension must have an explicit unit. Both converted dimensions must be
positive and at most 14,400 big points.

Inline `!` prologs execute in the bounded VM before page one. With `special.pro`
and the ordinary color and backend resources, stock `hyperref` in dvips mode
can emit internal links, HTTP/HTTPS/mailto links, named destinations, nested
bookmarks, document metadata and opening views. An `/OUT` bookmark accepts a
named `/Dest`, including the bookmark package's explicit `/Action /GoTo`
form, and `/SE {name}` referencing a linked named `/StructElem` object. Its
optional signed 32-bit `/Count` gives the number of immediate child bookmarks
in the following `/OUT` entries: positive counts open the parent, negative
counts close it, and an omitted or zero count is a leaf. The PostScript writer
validates that every declared child count is satisfied and emits the PDF outline hierarchy
with `/First`, `/Last`, `/Next`, `/Prev`, `/Parent` and signed visible-descendant
`/Count` records. `/C` or `/Color` supplies three RGB components in `0..1`,
`/F` supplies nonnegative 32-bit outline flags, and combining `/C` with `/Color`
is rejected. The backend accepts `/Fit` and `/XYZ` legacy view forms and
three-number annotation borders. Link annotations and bookmarks accept bounded
inline action dictionaries for local `/GoTo`, `/URI`, `/Named`, `/GoToR`,
`/Launch`, `/JavaScript`, `/SetOCGState`, `/ResetForm`, `/SubmitForm` and
article `/Thread` actions. Action dictionaries accept `/S` or `/Subtype` (not
both), an optional `/Type /Action` preserved in the output, and `/Next` holding
one action dictionary or `{name}` action reference, or an array of 1 through 64
action dictionaries or `{name}` references, with chains at most 16 action
dictionaries deep; inline chains are written inline while named action
references are written as indirect object references. An action dictionary can
also be declared as a named dictionary with `/OBJ` and `/PUT`; `/ANN` and `/OUT`
`/Action {name}` references, `/Next {name}` entries, nested `/Next` references
inside named actions, and catalog `/OpenAction {name}` then emit that relocated
action object. Named action objects are validated for type, cycle and depth
limits, reachability from an action, and their own named OCG, form field, URL
file specification and `/SD` structure targets.
`/GoTo` requires `/D` naming a destination declared by `/DEST` and accepts
optional inline `/SD [{StructElem} view]` referencing a named `/StructElem`
linked through `/StructTreeRoot` `/K`; the writer relocates it to the emitted
structure element's indirect reference. `/URI` requires an ASCII HTTP, HTTPS or
mailto `/URI` and accepts an optional boolean `/IsMap`. `/Named` accepts
`GoToPage`, `GoBack`, `Find` and `GoForward` in `/N`. `/GoToR` requires a
nonempty file string `/F` and `/D` as a destination name or a zero-based
`[page-index view]` array, with optional `/NewWindow` boolean and optional
remote structure destination `/SD [(identifier) view]` whose identifier is a
nonempty byte string. Remote structure destinations and local `/SD` views use
the standard opening-view grammar. `/Launch` requires `/F` and accepts optional
`/NewWindow` and a bounded `/Win` dictionary with optional nonempty `/F`, `/P`
and `/O /Open|/Print`. `/JavaScript` requires a byte-string `/JS`.
`/SetOCGState` requires `/State` as one or more `/ON`, `/OFF` or `/Toggle` name
sequences, each followed by one or more named `{name}` references to named
`/Type /OCG` dictionaries defined with `/OBJ` and
`/PUT << /Type /OCG /Name (...) >>`, plus optional boolean `/PreserveRB`. The
writer emits each referenced OCG as an indirect PDF object with `/Type /OCG`
and `/Name`, validates the named references and preserves group order and
`/PreserveRB`. `/ResetForm` accepts optional `/Flags` 0 or 1 and optional `/Fields`
as an array of 1 through 1024 named `{name}` references to form field
dictionaries. `/SubmitForm` requires `/F` as a direct URL file specification
dictionary with `/FS /URL` and a nonempty `/F` string, or a named `{name}`
reference to a named URL file specification dictionary
`<< /FS /URL /F (...) >>`, accepts optional `/Fields` with the same bounds and
named references, and accepts optional nonnegative 32-bit `/Flags`.
Named OCG, URL file specification and form field objects are declared through
`/OBJ` and `/PUT`; form field dictionaries support optional `/T` (nonempty PDF
text string), `/FT` (`/Btn`, `/Tx`, `/Ch` or `/Sig`), `/Ff` (nonnegative 32-bit
integer), `/V` and `/DV` (PDF text string or nonempty name), `/DA` (byte string),
`/Q` (0, 1 or 2) and `/MaxLen` (nonnegative 32-bit integer), require `/T` or
`/FT`, reject unknown keys and may not contain `/Type`. Named OCG, URL file
specification and field objects are relocated through the writer's object
numbering and validated for type and reachability. Named `/SD`
targets participate in the `/Next` chain grammar, require a catalog structure
tree, and must be linked `/StructElem` objects. Unsupported action subtypes,
other action keys, empty or malformed views, empty `/Next` arrays, malformed
structure destinations and arbitrary actions remain rejected. `/ANN` accepts
Link, Widget and other non-Link annotation subtypes. A non-Link annotation
requires `/Rect`, accepts optional transformed `/Border` and `/C` or `/Color`,
and accepts optional `/Action` or `/A` as a bounded action dictionary,
`{name}` action object reference or `/Article` action with `/Dest` and optional
`/File`. Optional `/AA` supplies 1 through 32 standard annotation
additional-action events (`D`, `E`, `U`, `X`, `PO`, `PC`, `PV`, `PI`, `K`, `F`,
`V`, `C`, `Fo` and `Bl`) with action dictionaries or `{name}` action object
references. Non-Link annotations may omit the action, and their `/A` and `/AA`
actions participate in the same `/Next` chain grammar, named action objects and
thread lookup as link annotations. Remaining annotation keys are written as
bounded direct PDF values: `Color`, `Title` and `ModDate` map to `/C`, `/T` and
`/M`, aliases cannot be combined or duplicated, `/Type` is reserved, and values
may contain null, booleans, integers, finite reals, literal names, byte strings,
literal arrays and dictionaries up to 16 levels deep and 64 KiB per annotation.
Object references or executable arrays inside direct values are rejected.
Named `_objdef`/`StructParent` annotations also work for non-Link subtypes and
emit `/StructParent`. Non-Link annotations share the generic page `/Annots`
group before Link annotations, preserving creation order within each group.
`/BP`/`/EP` appearance-capture procedures and arbitrary actions
remain unsupported through PostScript pdfmark; direct inline OCG/OCMD property
dictionaries in `/BDC`, named OCG and OCMD properties, named OCG `/Usage`
dictionaries, named `/OCProperties` and configuration dictionaries, `/OC`
marked-content sequences and catalog `/OCProperties` are supported as described
below. Form action `/Fields` arrays and named action object
references participate in `/ANN` link and non-Link annotations, `/OUT`
bookmarks, catalog `/OpenAction` and recursive `/Next` chains.

`/ANN` also accepts `/Subtype /Widget` annotations. A widget requires `/Rect`,
accepts the same `/Border`, `/C` or `/Color`, `/Action` or `/A` and `/AA` forms
as other annotations, and may be named with `_objdef` alone for `/AcroForm`
registration or `_objdef` with `/StructParent` for structure ownership. Widget
field entries `/FT` (`/Btn`, `/Tx`, `/Ch` or `/Sig`), `/Ff` and `/MaxLen`
(nonnegative 32-bit integers), `/Q` (0, 1 or 2), `/F` (nonnegative flags), `/T`
(nonempty string), `/TU`, `/TM` and `/DA` (strings), `/V` and `/DV` (string or
literal name), `/AS` (appearance state name), `/H` (`/N`, `/I`, `/O` or `/P`),
`/BS` and `/MK` (dictionaries), and remaining direct PDF entries are validated
and written as direct PDF values. `/P` must be `{ThisPage}` or `{PageN}` naming
the active page and emits that page's indirect reference. `/AP` is a dictionary
with `/N`, `/R` or `/D` entries; each entry is a `{name}` reference to a Form
XObject appearance stream or a nonempty dictionary mapping up to 256 appearance
state names to `{name}` stream references. When `/AS` is present with a state
dictionary under `/AP /N`, its state must exist in that dictionary. Appearance
streams are named `/stream` objects given `/Type /XObject /Subtype /Form
/BBox [...]`, optional `/Matrix [6 numbers]`, `/FormType 1` and `/Resources`
via `/PUT`, and nonempty content via one or more byte-string `/PUT` writes.
`/BBox` must have positive extents; `/Resources` accepts `/ExtGState`,
`/ColorSpace`, `/Pattern`, `/Shading`, `/XObject`, `/Font` and `/Properties`
direct dictionaries of bounded PDF values, an optional `/ProcSet` name array,
and `/Font` entries that reference named `/Type /Font` dictionaries. Font
dictionaries require `/Type /Font`, `/Subtype /Type1` and `/BaseFont`, and
accept optional `/Name` and `/Encoding` names. Referenced appearance streams,
fonts and widgets are
validated and relocated; missing, wrong-type and unreachable appearance
streams, fonts and widgets are rejected.

Catalog `/PUT {Catalog} << /AcroForm ... >>` accepts a direct AcroForm
dictionary or a `{name}` reference to a named dictionary declared with `/OBJ`
and `/PUT` (a named dictionary with `/Fields` and only AcroForm keys, or
`/Type /AcroForm`). It requires `/Fields` as a direct array or `{name}` array
reference of 1 through 4096 unique named `/Subtype /Widget` annotations;
optional `/CO` uses the same array or named-array form and must contain only
fields listed in `/Fields`. Optional `/DR` is a resource dictionary with the
same categories and font references as form appearance resources. Optional
`/DA` is a string, `/NeedAppearances` a boolean, `/SigFlags` an integer from 0
through 3 and `/Q` 0, 1 or 2. Named field arrays are populated with
`/PUTINTERVAL` or `/APPEND`; Widget annotations, names, appearance streams and
fonts are relocated through writer object numbering. The writer preserves
`/Fields`, `/CO`, `/DR`, `/DA`, `/NeedAppearances`, `/SigFlags` and `/Q`, and
rejects missing, duplicate, dangling, wrong-type and unreachable entries.
Named `/array` objects are declared with `/OBJ` and
`/type /array`; `mark {array} index [ {name} ... ] /PUTINTERVAL pdfmark`
writes one or more references at the given zero-based index and
`mark {array} {name} /APPEND pdfmark` appends one reference at the current
length. Both require named object references, preserve sparse
`/PUTINTERVAL` slots for the consuming validator, and share the 65,536-entry
named array bound. Repeating the same field with `/APPEND` is still rejected
by AcroForm uniqueness checks. PostScript
pdfmark does not generate field appearances or process signatures/XFA;
appearance streams are supplied explicitly.

Article threads use `/ARTICLE` pdfmark beads with a required `/Title` byte
string (1 through 255 bytes), a required four-number `/Rect`, and an optional
one-based `/Page`. A bead without `/Page` must run on an active page; a bead
with `/Page` may appear anywhere in the document and contributes to that page's
`/B` array. Beads with the same `/Title` join one circular `/V`/`/N` chain with
`/P` page and `/R` rectangle records, and only the first bead of the chain
carries `/T`, matching pdfTeX's thread object forms. The optional `/Page` and
`/B` page arrays are resolved after page shipping, including forward and
backward references. The catalog `/Threads` array lists pdfmark threads in
creation order, so article index zero is the first distinct title encountered.
Any bead may carry `Author`, `Subject`, `Keywords`, `Creator`, `Producer`,
`CreationDate`, `ModDate`, `Trapped /True|/False|/Unknown`, and extra ASCII
text metadata names (up to 64 bytes, excluding dictionaries as values) in the
thread `/I` information dictionary. Metadata keys from later beads merge into
the thread dictionary, replacing earlier values for the same key while keeping
unmentioned keys.
`/Action /Article` accepts `/Dest` as the thread title byte string or a
nonnegative zero-based article index, plus an optional `/File` remote PDF file
string. `/ANN` link annotations and `/OUT` bookmarks accept that article
action, and also accept a `/Thread` action dictionary as
`<< /Subtype /Thread /D ... [/F (file)] [/B bead] [/Next ...] >>` or the same
form with `/S /Thread` and optional `/Type /Action` (preserved). Local title
and index actions resolve to declared article threads and emit the article
title string or thread dictionary reference; remote `/File` actions emit `/F`
and the string or integer index without creating fallback threads. `/B` accepts
either a nonnegative zero-based bead index or a `{name}` reference to a named
`/Type /Bead` dictionary declared with `/OBJ` and `/PUT`. A local direct bead
index must be smaller than the destination article thread's bead count, while
remote `/File` actions keep integer indices without a local range check. An
indirect bead reference cannot combine with `/File`, is emitted as a relocated
indirect object reference, and must name a validated `/Type /Bead` dictionary
with `/V` and `/N` `{name}` bead references, `/P {PageN}` on a shipped page, a
four-number `/R` array and optional `/T {name}`. Named bead dictionaries and
their `/V`/`/N` chains are validated for type, references, page range and
reachability. `/Thread` actions also participate in the shared `/Next` chain
grammar above. Mixing pdfmark article beads with native `\pdfthread` marks is
rejected.

During setup before the first paint or page, `setpagedevice` accepts `/DocumentUUID` and
`/InstanceUUID` strings containing 1–39 ASCII letters, digits, periods,
underscores or hyphens. `currentpagedevice` supports `get` and `known`
for these two keys. When the input supplies no catalog metadata, an explicit
`/DocumentUUID` writes an XML metadata stream with `xmpMM:DocumentID` equal
to `uuid:` followed by the assigned value.
`/InstanceUUID` is available for PostScript readback. This matches the fields
Ghostscript 10.07.0 generates for these settings in default PDF 1.7 output.
The PDF trailer ID is independent of the two device settings. Page-time
device changes require additional support.

Given a PostScript byte string `packet` containing the document's XMP,
declare a named stream, write its payload and attributes, and attach it
to the catalog.

```postscript
mark /_objdef {xmp} /type /stream /OBJ pdfmark
mark {xmp} packet /PUT pdfmark
mark {xmp} << /Type /Metadata /Subtype /XML >> /PUT pdfmark
mark {Catalog} << /Metadata {xmp} >> /PUT pdfmark
```

Successive string writes append their evaluated bytes in order. The metadata
attributes may precede the data,
and the catalog may refer to a stream declared later. The stream must have a
nonempty payload and both attributes before publication. The backend preserves
the packet bytes supplied by the producer, including XML whitespace and a BOM.
This explicit stream takes precedence over UUID-generated metadata.

Use `mark {Catalog} << /Lang (en-GB) /PageMode /UseOutlines >> /PUT pdfmark`
to declare British English and request the outlines panel. `/Lang` accepts a
PDF text string containing a syntactically well-formed language tag or an
explicit empty string for unknown language. The writer emits the ASCII tag
with the supplied case. `/PageMode` accepts `/UseNone`, `/UseOutlines`,
`/UseThumbs`, `/FullScreen`, `/UseOC`, and `/UseAttachments`. The last value
assigned to each key takes effect. `/DOCVIEW` and catalog `/PUT` share the
same page mode. [PDF 1.7 catalog specification](https://udp.adobe.io/document-services/docs/assets/35e4369068f86065372c18787171a17e/PDF_ISO_32000-1.pdf#page=82) · [RFC 5646 language tags](https://www.rfc-editor.org/rfc/rfc5646#section-2.1)

Set `/OpenAction` to an explicit page destination such as `[{Page1} /Fit]`,
to a dictionary with `/S /GoTo` and a required `/D`, or to a named action object
reference such as `{openAction}`. A GoTo `/D` accepts
an explicit page destination or a name or byte string declared through
`/DEST`. The writer uses a byte string to reference the named destination.
A GoTo can also specify `/SD [{element} /Fit]`.
That target must be a structure element reachable through `/StructTreeRoot`
and `/K`. Page and structure destinations each accept `/Fit` or `/XYZ`.
The final `/SD` requires PDF 2.0. `/DOCVIEW` with `/Page` and `/View` and a
catalog `/OpenAction` assignment both replace the previous opening action.
A page mode update leaves the opening action in place.

Set `/PageLabels` to a number tree. A flat tree can use
`mark {Catalog} << /PageLabels << /Nums [0 << /S /D >>] >> >> /PUT pdfmark`.
Each key starts a label range at a zero-based page index. Keys are unique,
ascend in source order, start at zero, and fall within the shipped pages.
A label dictionary can use decimal `/D`, uppercase or lowercase Roman
numerals `/R` or `/r`, or uppercase or lowercase letters `/A` or `/a`.
`/P` supplies a PDF text prefix. Omitting `/S` yields the prefix alone,
or an empty label when `/P` is absent. `/St` sets a positive starting
number and defaults to 1.

A root can also reference a named dictionary. Each `/Kids` entry references
a named child with `/Limits` equal to its lowest and highest keys. The
root has no `/Limits`. Child ranges are disjoint and ordered. A `/Nums`
value can be a direct or named label dictionary. [PDF page-label rules](https://pdf-issues.pdfa.org/32000-2-2020/clause12.html#H12.4.2)

The dvips backend can attach associated files to a PDF 2.0 catalog. Declare
an `/EmbeddedFile` stream with a MIME `/Subtype` and `/Params` containing its
`/ModDate`, `/Size`, and `/CheckSum`. The payload write has the form
`mark {stream} (basename) (r) file /PUT pdfmark`. It uses the original bytes
of a uniquely named input read by TeX's file checksum primitive in the same
job. The file must have been available through the job's input search. The
backend checks the declared length and 16-byte digest against that read.
`/ModDate` uses PDF date syntax, with optional trailing date and time fields
and the final apostrophe used by stock pdfTeX. Each payload is limited to
4 MiB.

A named `/Filespec` dictionary supplies `/F`, `/UF`, and `/AFRelationship
/Supplement`. `/UF` is a PDF text string containing a bare filename. Its
`/EF` dictionary points both names to the same embedded stream. Fill a named
array of FileSpec references with `/PUTINTERVAL` or `/APPEND` and
attach it with `mark {Catalog} << /AF {files} >> /PUT pdfmark`. The catalog
keeps that order. Each attached FileSpec and stream must be complete, and
`/AF` must resolve to a named array without empty slots or duplicate references.

On an active page, `pdfmark` can open a marked-content sequence with
`mark /tag /BMC pdfmark` or `mark /tag << /MCID 0 >> /BDC pdfmark`.
`mark /EMC pdfmark` closes the innermost sequence. Glyphs, rules and
PostScript painting retain their order inside each sequence. Each page must
close its sequences and use each nonnegative integer MCID at most once.
`mark /OC {name} /BDC pdfmark` opens an optional-content marked-content
sequence for a named `/Type /OCG` or `/Type /OCMD` dictionary declared with
`/OBJ` and `/PUT`; the writer emits the object once as a relocated indirect
reference and maps it through the page `/Resources /Properties` dictionary.
`mark /OC << ... >> /BDC pdfmark` instead accepts a bounded direct OCG or OCMD
property dictionary in the `/BDC` operand. Direct OCG dictionaries require
`/Type /OCG`, a nonempty `/Name` byte string and optional `/Usage`; direct
OCMD dictionaries use the OCMD grammar below, including nested direct
`/Type /OCG` dictionaries in `/OCGs` and `/VE`. The writer validates the
dictionary and its references, writes it as a direct inline entry in the page
`/Resources /Properties` dictionary with referenced OCG objects relocated,
requires PDF 1.5 for OC marked content and requires PDF 1.6 for `/VE`. A
non-`/OC` direct `/BDC` dictionary still accepts only an integer `/MCID`.
Direct tagged property dictionaries in `\pdfliteral` content streams are also
supported. Source PDF optional-content marked content uses `/OC /name BDC` or
`/OC/name BDC` with an OCG or OCMD `/Properties` entry, or a direct OCG or OCMD
dictionary in `/OC << ... >> BDC`, and is described in
[PDF links and color](#pdf-links-and-color).

Named `/Type /OCG` dictionaries require a nonempty `/Name` byte string and
accept an optional direct `/Usage` dictionary. Supported usage categories are:

- `/View << /ViewState /ON|/OFF >>`.
- `/Print << [/PrintState /ON|/OFF] [/Subtype /name] >>`.
- `/Export << /ExportState /ON|/OFF >>`.
- `/Zoom << [/min n] [/max n] >>` with finite nonnegative bounds, at least one
  bound and `/min` no greater than `/max`.
- `/Language << /Lang (...) [/Preferred /ON|/OFF] >>`.
- `/User << /Type /Ind|/Ttl|/Org /Name string-or-string-array >>` with 1
  through 64 nonempty strings.
- `/PageElement << /Subtype /HF|/FG|/BG|/L >>`.
- `/CreatorInfo << /Creator (...) /Subtype /name ... >>` whose additional
  entries contain direct PDF values without object references.

Unknown categories and entries are rejected. An OCG `/Usage` dictionary
requires PDF 1.5 and is emitted with its `/Type /OCG` object.

Named OCMD dictionaries require `/Type /OCMD` and accept optional `/OCGs` as
a `{name}` reference to an OCG or named OCG array, a direct `/Type /OCG`
dictionary, or an array of `{name}` OCG references and direct `/Type /OCG`
dictionaries; optional `/P` as `/AllOn`, `/AnyOn`, `/AnyOff` or `/AllOff`; and
optional `/VE` as a nested visibility expression using `/And`, `/Or` and
`/Not` with `{name}` OCG operands, direct `/Type /OCG` dictionaries, or nested
expressions, at most 16 levels deep and 4096 operands. Direct inline OCMD
dictionaries in `/BDC` use the same grammar. `/OC` marked content requires
PDF 1.5, and a `/VE` expression requires PDF 1.6.

A catalog `/PUT {Catalog} << /OCProperties ... >>` assignment accepts a direct
dictionary or a `{name}` reference to a named `/OCProperties` dictionary
declared with `/OBJ` and `/PUT`. It requires `/OCGs` as an array or named array
of unique `{name}` OCG references and `/D` as a configuration dictionary or a
`{name}` reference to a named configuration dictionary; optional `/Configs` is
an array of configuration dictionaries or `{name}` configuration references.
Configurations are direct dictionaries or named dictionaries declared with
`/OBJ` and `/PUT`, and accept `/Name`, `/Intent` as a name or nonempty
name array, `/BaseState /ON|/OFF`, `/ON`, `/OFF` and `/Locked` reference lists,
`/Order` as nested arrays or a named OCG array, `/RBGroups` as groups of direct
or named OCG arrays, `/ListMode /AllPages|/VisiblePages`, and `/AS` usage
applications with `/Event /View|/Print|/Export`, `/OCGs` and an optional
`/Category` array of standard usage categories. Named arrays are populated with
`/PUTINTERVAL` or `/APPEND`. An empty named configuration dictionary is accepted. Every
referenced OCG must be a named `/Type /OCG` dictionary with a nonempty `/Name`,
lists in configurations and usage applications must contain only OCGs listed
in `/OCGs`, named configuration objects must be reachable from `/OCProperties`
`/D` or `/Configs`, and `/OCProperties` requires PDF 1.5.

To link marked content into a document structure tree, declare named
dictionaries with `mark /_objdef {name} /type /dict /OBJ pdfmark` and give
each dictionary one body with `/PUT`. Bodies can refer to objects declared
later.

- Set `/StructParents` on `{ThisPage}`, optionally with `/Tabs /S`.
- Give the `/StructTreeRoot` its top-level children in `/K` and its number
  tree in `/ParentTree`. Each `/StructElem` names its role in `/S`, its parent
  in `/P`, and its children in reading order in `/K`.
- Roles without `/NS` use the root's direct or named `/RoleMap`. Fill it with
  name pairs such as `<< /CustomHeading /H1 >>`. Every mapping chain must
  terminate at a standard PDF 1.7 role. The writer preserves the original
  role names and map entries.
- A content child such as `<< /Type /MCR /Pg {Page1} /MCID 0 >>` refers
  to marked content in the page stream. The parent tree accepts a flat
  `/Nums` array or nested `/Kids` references. Each child declares its exact
  key range in `/Limits`. Page keys map to direct or named arrays of
  structure element references indexed by MCID. Use `null` for unused slots
  in direct arrays. Annotation keys map directly to their owning structure
  elements. The writer checks ownership across all leaves and limits the
  tree to 65,536 named nodes and 65,536 aggregate page-array slots.
- Give identified structure elements a byte-string `/ID`. The root's `/IDTree`
  maps each ID to the matching element in the `/K` hierarchy. A name tree node
  contains either `/Names` key-reference pairs or `/Kids` references in byte-key
  order. Non-root nodes declare their first and last byte keys with `/Limits`.
- A named link annotation pairs `/_objdef {link}` with an integer
  `/StructParent` in its `/ANN` mark. Its `/Border` values use PDF points.
  Give its owning element a `/K`
  reference to a named `<< /Type /OBJR /Obj {link} /Pg {Page1} >>`
  dictionary. Map the annotation's `/StructParent` key to the owning
  element in `/Nums`. The annotation must belong to the referenced page.
- Attach a named `/ClassMap` to the root to define shared structure attributes.
  Supported attributes are table `/ColSpan` and `/Scope` and layout `/TextAlign`.
  Each class contains a dictionary or an ordered array of dictionaries.
  A structure element selects classes by name in `/C`. The writer keeps the
  order of a class list and requires every class name to exist in the map.
- Point `{Catalog}` at the named `/StructTreeRoot`.
- A `/OUT` pdfmark bookmark accepts `/SE {name}` referencing a named
  `/StructElem` that is linked through `/StructTreeRoot` `/K`. The writer
  validates the target and emits its relocated indirect `/SE` reference.

Before publishing, the writer follows the tree, checks child and parent
links in both directions, and verifies each content reference against the
page's emitted MCIDs and parent-tree entry. The writer rejects a parent-tree
entry that links an artifact to a structure element. Missing or unreachable
objects, cycles and conflicting ownership also fail the job.
A linked MCID cannot contain paint owned by a nested artifact or another
MCID. Structure readers can attribute that paint to the enclosing element.
Nested scopes that add no paint and ordinary BMC tags that inherit their
enclosing scope's ownership are supported.

Set `/MarkInfo` in a `{Catalog}` `/PUT` using a direct dictionary or a
named `/dict` reference. Native `\pdfcatalog` accepts a direct dictionary
or a generation-zero object reference. Both accept the optional boolean
entries `/Marked`, `/UserProperties` and `/Suspects`. The latter two
require PDF 1.6 or newer. PDF 2.0 deprecates `/Suspects`.

Set `/Marked true` only when the document follows Tagged PDF conventions.
Latech requires a valid `/StructTreeRoot` and rejects pdfmark paint outside
structured content or an `/Artifact`. Omitting `/MarkInfo` leaves it absent.
A structure tree alone does not declare the document tagged.

The pdfmark catalog also accepts `/Lang` and a direct or named
`/ViewerPreferences` dictionary with boolean `/DisplayDocTitle`.

Latech checks the supported structure links and preserves the author's
tagging declaration. Shipout can lose semantic spaces at word and line
breaks. These checks do not establish PDF/UA conformance. Artifact
records reachable only through `/IDTree`, attribute revisions, and other
stream types remain unsupported.

### PDF 2.0 structure namespaces

Declare a namespace dictionary with a text-string `/NS` and, optionally,
`/Type /Namespace`. The root's `/Namespaces` array lists references to these
dictionaries. An element selects its dictionary with an indirect `/NS`
reference. The writer accepts a direct root array or a named `/array`
created with `/OBJ`. Fill a named array with
`mark {namespaces} 0 [{pdf17} {pdf20} {custom}] /PUTINTERVAL pdfmark`.
Writes replace entries at the supplied zero-based index. Every slot must
contain a namespace reference when the array is linked.

A namespace can reference or contain a `/RoleMapNS` dictionary. A bare name
target such as `/BlockQuote` selects the standard PDF 1.7 namespace. A tuple
such as `[/Title {pdf20}]` selects a particular namespace dictionary.
Mappings may cross namespaces and must resolve to a supported standard
role. The PDF keeps the original element `/S` and `/NS`, the namespace array
order, and each map. Namespace `/NS` strings preserve their PDFDocEncoding,
BOM-marked UTF-16BE, or BOM-marked UTF-8 bytes.

A root namespace array activates the per-file PDF 2.0 header and trailer
`/ID`. Documents using PDF 2.0 roles require a single `/Document` element under
`/StructTreeRoot`. The writer diagnoses namespace `/Schema`, unresolved MathML
roles, and mapping chains that return to an earlier explicit namespace.
PDF 2.0 files with these structure links are subject to the same `/MarkInfo`
and artifact ownership limits.

Stock `graphicx` with its `dvips` driver can include plain ASCII EPSF
figures. Grant each requested `PSfile` name with `--eps figure.eps=figure.eps`
and supply the actual `special.pro` header. The name is case-sensitive and
quoted names can contain spaces. The CLI and LSP resolve mapped paths through
their normal resource search order. TeX reads bounding-box metadata through
its input provider, so point the grant at the same EPS file visible to the
source job. A saved format needs the same per-job resource grants. The job
protects each resolved EPS file from replacement by its PDF or generated
outputs. LSP and browser profiles specify these grants in their `eps` maps.

The backend runs one inclusion at its position in the shipped page. It passes
the bounding box, sizing, offsets, scaling, rotation and clipping options to
`special.pro` in the order they appear. Each placement executes the EPS in
an isolated PostScript VM with the transform and clip produced by the real
`@setspecial`. Each placement starts from fresh dictionaries, even when it
reuses the same cached EPS bytes. `special.pro` suppresses ordinary `showpage`
calls. The VM rejects direct calls to the underlying page operator.

EPS supports bounded paths, colors, clipping, affine transforms, procedures,
one-bit `imagemask` stencils, 5-operand grayscale `image` rasters, and
7-operand single-source `colorimage` rasters (`multiproc = false`, 1, 3, or 4
components for `/DeviceGray`, `/DeviceRGB`, and `/DeviceCMYK`). `imagemask`
paints in the current color, painting 1 bits with `true` polarity and 0 bits
with `false` polarity. `image` and `colorimage` support 1, 2, 4, and 8 bits
per component and emit native PDF `/Image` XObjects placed with the
PostScript-to-PDF image matrix transform and active clipping path. Each row
starts on a byte boundary. Supply all rows in one string or a procedure that
leaves one string on the stack without changing graphics state. `image` and
`colorimage` require exact sample byte counts matching the padded row stride
times height. The procedure can use `exit` only for loops it starts. The VM
limits strings to 65,535 bytes and each dimension to 1 through 16,384 pixels.
It rejects masks and images requiring more than 1 MiB of row data, caps dvips
pages at 4,096 image XObjects per document, and charges one step per pixel
against the shared one-million-step budget.

Incremental data sources, dictionary-form `image`, multi-source `colorimage`
(`multiproc = true`), 12-bit sample depth, text and font programs, binary EPS
and DSC data sections are unsupported. Each figure must define the PostScript
procedures it uses outside the supported language. Unknown executed operations
fail with the EPS name at the source special.

A bare dvips `PSfile` can include PostScript written by the current TeX job.
Grant its path with the CLI's `--managed-output` option or the LSP and browser
profiles' `managedOutputs` list, and supply `special.pro`. The backend executes
the final staged text at the page special, including writes made after
shipout. A managed path with no staged output raises an error. An explicit
EPS grant for the same special name takes precedence.

With `--backend dvips`, color specials execute through the supplied `color.pro`;
authorize it with
`--ps-header color.pro=D:/texlive/2026/texmf-dist/dvips/base/color.pro`. It follows
explicit headers and `special.pro` in the prescan resource order. Numeric gray,
RGB and CMYK commands and named colors execute that resource's actual
procedures. The default native backend instead interprets the bounded numeric,
named and quoted color forms directly, as described under
[explicit dvips resources](#explicit-dvips-resources-and-native-procedure-transport). `color push`, `color pop` and global color resets retain a separate
stack of command strings. Pops reexecute the preceding command without
restoring the path, current point, matrix or other graphics state. The stack
persists across pages independently of PostScript save/restore; popping its
baseline is a no-op. Each page reexecutes its prescanned entry color, except
the literal default `Black`, after the actual `bop` procedure.

Background declarations are prescanned: the last declaration on a page paints
that whole page and persists to later pages. Background programs execute under
`gsave`, followed by `clippath fill grestore`; `White` and an absent background
require no paint. The native page rectangle and empty clip have exact
`clippath` representations. Reconstructing other clip intersections as paths
is explicitly unsupported. Ordinary intersected clipping still paints through
PDF clipping operators. Colors affect glyphs, rules, fills, strokes and masks;
`currentgray`, `currentrgbcolor` and `currentcmykcolor` expose the supported
device-color conversions. HSB and custom color-space/transfer operators remain
unsupported when executed. Color programs with comments, embedded line breaks
or NUL bytes require unsupported driver stream/stack behavior and are rejected.

Limits include 64 distinct headers and 64 distinct EPS names, 4 MiB per
resource, 16 MiB of combined resource bytes, 16 MiB of cumulative VM
allocation, one million parser/execution steps,
4,096 operands/dash entries and 128 execution/dictionary/graphics frames. The existing bounded
display-list cache remains independent. Color plans have their own 16 MiB
cumulative allocation budget, a 128-entry stack, 64 KiB command limit and
120-byte background limit; multipart model commands also retain dvips's
100-byte command-buffer check. Backend failure preserves existing PDF
and managed auxiliary files, just like source execution failure.

`examples/source-latex/main.tex` is a document for the actual upstream kernel
and standard article class. Its initialization source inputs the supplied
`latex.ltx`; the native engine executes the kernel, class, paragraphs, inline
math, display and output routine. With a local TeX Live data directory, run:

```powershell
$texData = 'D:/texlive/2026/texmf-dist'
$roots = @('tex/latex/base', 'tex/latex/l3kernel', 'tex/latex/firstaid',
  'fonts/tfm/public/cm', 'fonts/tfm/public/latex-fonts', 'tex/generic/hyphen',
  'tex/generic/unicode-data', 'tex/generic/iftex', 'tex/latex/amsmath',
  'tex/latex/graphics', 'tex/latex/l3packages/xparse', 'tex/latex/l3backend')
$inputArgs = @($roots | ForEach-Object { '-I'; "$texData/$_" })
$fontNames = @('cmr10','cmr7','cmr5','cmmi10','cmmi7','cmmi5',
  'cmsy10','cmsy7','cmsy5','cmex10','cmbx10','cmti10')
$fontArgs = @($fontNames | ForEach-Object {
  '--font-map'; "$_=$texData/fonts/type1/public/amsfonts/cm/$_.pfb"
})
./target/release/latech source-pdf examples/source-latex/main.tex `
  --init examples/source-latex/init.tex @inputArgs @fontArgs `
  --max-tokens 512000000 --backend dvips `
  --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
  --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
  --managed-output main.aux -o target/upstream-article.pdf
```

The include directories supply data files; the compile does not invoke an
external TeX or PostScript engine. This article uses the explicit larger token
budget to run initialization with `--init`. To reuse that work, save the same
initialization with `make-format` and pass its snapshot with `--format`.

With a saved classic-byte LaTeX format, run the standard [`book` example](../examples/source-latex/book.tex)
twice. The first run writes the labels, citations, and table of contents. The
second run reads those files and resolves the references.

```powershell
$texData = 'D:/texlive/2026/texmf-dist'
foreach ($pass in 1..2) {
  ./target/release/latech source-pdf examples/source-latex/book.tex `
    --format target/latex.ltf --input-mode classic-bytes --texmf-tree $texData `
    -I "$texData/fonts/type1/public/amsfonts/cm" `
    --dvips-map "$texData/fonts/map/dvips/amsfonts/cm.map" `
    --max-tokens 512000000 --backend dvips --paper-sp 39158276 55380990 `
    --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
    --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
    --managed-output book.aux --managed-output book.toc -o target/upstream-book.pdf
  if ($LASTEXITCODE -ne 0) { throw "Book pass $pass failed" }
}
```

The actual class footnote example uses six additional small-size font bindings:

```powershell
$noteFontArgs = @($fontArgs) + @('cmr8','cmr6','cmmi8','cmmi6','cmsy8','cmsy6' |
  ForEach-Object { '--font-map'; "$_=$texData/fonts/type1/public/amsfonts/cm/$_.pfb" })
./target/release/latech source-pdf examples/source-latex/footnotes.tex `
  --init examples/source-latex/init.tex @inputArgs @noteFontArgs `
  --max-tokens 512000000 --backend dvips `
  --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
  --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
  --managed-output footnotes.aux -o target/upstream-footnotes.pdf
```

This executes both standard footnote marks, real insertion material and the
actual class output routine, including its rule, numbered display and footer.

The article's default itemize bullet uses a TC font. The public itemize example
therefore supplies its actual metric, CM-Super program and TS1 encoding:

```powershell
./target/release/latech source-pdf examples/source-latex/itemize.tex `
  --init examples/source-latex/init.tex @inputArgs @fontArgs `
  -I "$texData/fonts/tfm/jknappen/ec" `
  --font-map "tcrm1000=$texData/fonts/type1/public/cm-super/sfrm1000.pfb" `
  --encoding "tcrm1000=$texData/fonts/enc/dvips/cm-super/cm-super-ts1.enc" `
  --max-tokens 512000000 --backend dvips `
  --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
  --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
  --managed-output itemize.aux -o target/upstream-itemize.pdf
```

This is an explicit font/encoding capability, consistent with the installed
driver's map. It does not assume that the metric's name identifies a matching
program or that the program's built-in encoding supplies the TS1 slots.

The unchanged upstream `pict2e` package can draw the public picture example.
Add its input directories and the actual special procedure resource:

```powershell
$pictureRoots = @('tex/latex/pict2e', 'tex/latex/graphics-def',
  'tex/latex/graphics-cfg')
$pictureArgs = @($pictureRoots | ForEach-Object { '-I'; "$texData/$_" })
./target/release/latech source-pdf examples/source-latex/pict2e.tex `
  --init examples/source-latex/init.tex @inputArgs @pictureArgs @fontArgs `
  --max-tokens 512000000 --backend dvips `
  --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
  --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
  --ps-header "special.pro=$texData/dvips/base/special.pro" `
  --paper-sp 40258437 52099151 --managed-output pict2e.aux `
  -o target/upstream-pict2e.pdf
```

Those explicit dimensions match the letter-paper declaration emitted by the
installed driver. A different declaration reports its required pair instead
of silently changing the PDF geometry. The example exercises line, quadratic
Bezier, polyline and polygon painting through the package's actual PostScript
programs. It establishes this workload's support; other package graphics still
need their own execution and rendering verification.

The unchanged `color` and `xcolor` packages also have runnable three-page
examples with nested text colors, colored rules, page backgrounds and background
removal. They build through the default native backend with `latech build
examples/source-latex/color.tex` and `latech build
examples/source-latex/xcolor.tex`. Reuse `$texData`, `$inputArgs` and `$fontArgs`
above to execute their actual PostScript driver resources with `--backend dvips`:

```powershell
$colorRoots = @('tex/latex/graphics-def', 'tex/latex/graphics-cfg',
  'tex/latex/xcolor')
$colorArgs = @($colorRoots | ForEach-Object { '-I'; "$texData/$_" })
foreach ($name in @('color', 'xcolor')) {
  ./target/release/latech source-pdf "examples/source-latex/$name.tex" `
    --init examples/source-latex/init.tex @inputArgs @colorArgs @fontArgs `
    --max-tokens 512000000 --backend dvips `
    --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
    --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
    --ps-header "special.pro=$texData/dvips/base/special.pro" `
    --ps-header "color.pro=$texData/dvips/base/color.pro" `
    --paper-sp 40258437 52099151 --managed-output "$name.aux" `
    -o "target/upstream-$name.pdf"
}
```

The package files and PostScript resources execute unchanged. The documented
device-color and graphics limits still apply to other package workloads.

Run the [Hyperref example](../examples/source-latex/hyperref.tex) twice to
populate its internal link and bookmark. Start with a current `.ltf` initialized
from an installed LaTeX tree and an English hyphenation configuration as described
above. Copy the example to a writable job directory for its AUX and OUT files.

```powershell
$texData = 'D:/texlive/2026/texmf-dist'
$cm = "$texData/fonts/type1/public/amsfonts/cm"
foreach ($pass in 1, 2) {
  ./target/release/latech source-pdf target/hyperref/job.tex `
    --format target/hyperref/kernel.ltf --texmf-tree $texData --backend dvips `
    --max-tokens 16000000 `
    --font-map "cmr10=$cm/cmr10.pfb" --font-map "cmbx12=$cm/cmbx12.pfb" `
    --font-map "cmr12=$cm/cmr12.pfb" `
    --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
    --ps-header "special.pro=$texData/dvips/base/special.pro" `
    --ps-header "color.pro=$texData/dvips/base/color.pro" `
    --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
    --paper-sp 39158274 55380987 --managed-output job.aux --managed-output job.out `
    -o target/hyperref/job.pdf
  if ($LASTEXITCODE) { break }
}
```

The [longtable example](../examples/source-latex/longtable.tex) produces a
four-page table with a list of tables, repeated headings, and distinct
continuation and final footers. Keep the example's AUX and LOT files between
passes. Use an installed LaTeX format captured by the same Latech build.

```powershell
$texData = 'D:/texlive/2026/texmf-dist'
$cm = "$texData/fonts/type1/public/amsfonts/cm"
New-Item -ItemType Directory -Force target/longtable | Out-Null
Copy-Item examples/source-latex/longtable.tex target/longtable/table.tex
foreach ($pass in 1, 2, 3) {
  ./target/release/latech source-pdf target/longtable/table.tex `
    --format target/longtable/kernel.ltf --texmf-tree $texData --backend dvips `
    --max-tokens 16000000 `
    --font-map "cmr10=$cm/cmr10.pfb" --font-map "cmbx12=$cm/cmbx12.pfb" `
    --font-map "cmr12=$cm/cmr12.pfb" --font-map "cmbx10=$cm/cmbx10.pfb" `
    --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
    --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
    --paper-sp 39158276 55380990 --managed-output table.aux --managed-output table.lot `
    -o target/longtable/table.pdf
  if ($LASTEXITCODE) { break }
}
```

## Ordinary paragraphs

The paragraph example needs only the regular font data:

```powershell
./target/release/latech source-pdf examples/source-paragraphs/main.tex `
  -I D:/texlive/2026/texmf-dist/fonts/tfm/public/cm `
  -I D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm `
  --font-map cmr10=cmr10.pfb -o target/source-paragraphs.pdf
```

Letters enter unrestricted horizontal mode. `\indent`, `\noindent`, `\par`,
blank lines, paragraph-ending vertical operations, vertical-box closure and
the source end primitive follow their actual mode boundaries. Paragraph hooks
execute after the initial indentation box has been inserted. When starting an
outer paragraph triggers page output, its horizontal state survives the output
routine and resumes before the already queued `\everypar` tokens. Restricted
hboxes remain a distinct mode and ignore paragraph endings.

Line selection uses integer TeX badness, four fitness classes, demerits, forced
and prohibited penalties, looseness and emergency stretch. It optimizes the
whole paragraph. `\hsize`, hanging indentation and repeated `\parshape` entries
participate in selection; glyph metrics, glue and initial indentation retain
their construction-time values. `\prevgraf` addresses the nearest enclosing
vertical nest. Lines become exact-width boxes with baseline/line-skip glue and
club, widow, broken and interline penalties, then enter the page builder.

Literal font hyphens and `\discretionary{pre}{post}{replace}` retain genuine
discretionary nodes. `\-` uses the current font's hyphen slot. Untaken breaks
paint replacement material; taken breaks paint pre/post fragments with their
own metrics and glyph origins. Fragment scopes and restricted modes are real;
the `\everyhbox` hook does not run for discretionary fragments.

Pattern/exception tables supply automatic breaks on the hyphenating pass.
Reconstitution advances the original and broken font programs until their
original-character cursors synchronize, retaining actual ligatures, kerns,
punctuation and implicit font boundaries. It preserves TeX's 63-letter word
prefix and 127-node discretionary replacement boundaries. Missing hyphen
glyphs still permit a discretionary break. Work and allocation limits fail
explicitly; they never select an approximate layout. Remaining math noad
families, vertical alignments, e-TeX penalty arrays, last-line fitting, protrusion and font expansion also remain open.
This is not complete TeX paragraph compatibility. Token-inspection APIs retain
their emitted-token contract; Rust callers select ordinary source layout with
`TexEngine::enable_source_typesetting`. `source-pdf` selects it automatically.
`paragraph_statistics` reports successful-pass work separately from scanner
token counts; it is not a full-job or comparative speed measurement.

`examples/source-hyphenation/main.tex` is another runnable source job using the
same font bindings. It loads small, explicitly authored patterns and exceptions
and exercises breaks through actual Computer Modern ligatures. It is not a
complete English pattern distribution. The current pass prepares eligible word
alternatives before optimal selection; exact TeX attempt/trace and resource-error
timing remain separate compatibility work.

Inside an ordinary paragraph, changing `\language` inserts a language whatsit
lazily before the next source character. Its payload captures the current
`\lefthyphenmin` and `\righthyphenmin`; changing minima alone does not insert a
node. Group restoration can therefore create another transition at the next
character. The hyphenating pass consumes those nodes while scanning for words;
a transition within letters ends that candidate prefix.

`\setlanguage<number>` explicitly appends a whatsit in either horizontal mode,
even for the same normalized language, and captures the current minima. It leaves
the `\language` parameter unchanged, so a later ordinary source character may
restore that parameter's language. It is rejected in vertical mode. Language
nodes survive box copying/unboxing and appear as nonpainting
`ShippedItem::Language` entries, with captured source origins and positions.
They consume no width and emit no PDF marks.

## Vertical adjustments

`\vadjust{...}` executes a scoped internal vertical list from horizontal or math
mode. Its immediate vertical material migrates after its owning paragraph line
or directly adjusted hbox. The body resets paragraph parameters locally and
preserves source origins, marks and deferred operations. Nested stored boxes
remain opaque; copying a stored box does not release its adjustment, while
unboxing its horizontal contents into a subsequently adjusted list does.

The pdfTeX-compatible optional `pre` keyword puts material before paragraph lines
and direct adjusted hboxes, before their baseline glue is appended. Display
formulas collect their adjustments independently: ordinary material follows the
formula and equation number, followed by pre material. Migration does not change
the enclosing list's saved previous depth. These are list operations rather than
painted boxes.

```powershell
./target/release/latech source-pdf examples/source-adjustments/main.tex `
  -I D:/texlive/2026/texmf-dist/fonts/tfm/public/cm `
  -I D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm `
  --font-map cmr10=cmr10.pfb -o target/source-adjustments.pdf
```

## Insertion classes

`\insert<number>{...}` builds a scoped internal vertical list for classes
0 through 254. Box 255 remains reserved for page output. Immediate insertion
nodes migrate from paragraph lines, adjusted hboxes and display formulas;
nested stored boxes remain opaque until unpacked into a migrating list.

The page builder tracks each class's existing box, `\skip`, `\count` scaling
and `\dimen` limit. It preserves per-class state at the winning page break,
including when a later insertion caused the final break. Splitting shares the
native `\vsplit` selector, using captured `\splitmaxdepth` and `\splittopskip`
without changing split marks. Selected material enters the class box for the
output routine to consume. Held insertions resume before output-routine
material, followed by old contributions.

Positive `\holdinginserts` keeps insertion nodes in box 255, where they do not
paint. During output, `\insertpenalties` reports held insertion nodes; during
page planning it accumulates split/float costs. The output routine decides
where class boxes appear. The separate native article frontend's footnote
commands remain an independent feature.

`examples/source-insertions/main.tex` uses two insertion classes, three numbered
footnotes with split continuations, an output routine, inline/display math and
page numbers. Use the font bindings shown below, also adding
`--font-map cmbx10=$cmPfb/cmbx10.pfb`, and select this source with `source-pdf`.

## Source alignments

Source `\halign` constructs real template-driven rows, including spans,
`\omit`, periodic preambles, `\tabskip`, `to`/`spread`, `\everycr`, and
`\noalign`. Nested boxes, mathematical cells, paragraph columns, running rules,
source adjustments and deferred writes use the same execution and packing
paths as ordinary source lists. Empty outer displays support alignment-specific
placement and paragraph resumption. Copies, formats and shipouts retain
immutable geometry and physical source origins, including TeX's shifted
final-rule display tail behavior. Direct destructive unpacking of a still-live
shifted rule wrapper fails explicitly.

Source `\valign` uses the same template and span execution with vertical entries
and shared resolved heights. It creates columns in the enclosing horizontal
list, folds entry depth into height, and preserves running rules, paragraph
entries and mode-specific `\noalign` behavior. Vertical mode starts a paragraph
before executing the alignment, including its `\everypar` hook. Math mode
rejects `\valign` as actual TeX does; a mathematical cell inside an ordinary
vertical entry can use its own math list.

[`examples/source-valign/main.tex`](../examples/source-valign/main.tex) is a
standalone original TeX job showing columns, running rules, a fixed vertical
target, paragraph entries and stored copies. It needs `cmr10.tfm`, `cmbx10.tfm`
and explicit `cmr10`/`cmbx10` Type1 font bindings through the same `source-pdf`
command; no LaTeX initialization is required.

[`examples/source-latex/alignments.tex`](../examples/source-latex/alignments.tex)
uses unchanged article title/authors, ruled and spanning tables, paragraph
columns, stored table copies, mathematical arrays and a footnote. Use the
upstream-kernel initialization, input roots and dvips header configuration for
`examples/source-latex/main.tex`, adding all Computer Modern programs needed by
the title and note:

```powershell
$alignmentFonts = @(Get-ChildItem "$texData/fonts/type1/public/amsfonts/cm/*.pfb" |
  ForEach-Object { '--font-map'; "$($_.BaseName)=$($_.FullName)" })
./target/release/latech source-pdf examples/source-latex/alignments.tex `
  --init examples/source-latex/init.tex @inputArgs @alignmentFonts `
  --max-tokens 512000000 --backend dvips `
  --ps-header "tex.pro=$texData/dvips/base/tex.pro" `
  --ps-header "l3backend-dvips.pro=$texData/dvips/l3backend/l3backend-dvips.pro" `
  --managed-output alignments.aux -o target/upstream-alignments.pdf
```

Both pages were manually viewed and matched actual pdfTeX at every glyph/rule
position, every normalized 144 dpi pixel, normal/raw text extraction bytes and
AUX bytes. This is a verified workload, not complete alignment or LaTeX coverage.

## Source mathematics

`examples/source-math/main.tex` is an unformatted source job with ordinary
paragraphs, scripts, grouped nuclei, Greek letters and local style changes.
Supply all ten real family fonts explicitly:

```powershell
$cmTfm = 'D:/texlive/2026/texmf-dist/fonts/tfm/public/cm'
$cmPfb = 'D:/texlive/2026/texmf-dist/fonts/type1/public/amsfonts/cm'
$fontArgs = @()
foreach ($face in @('cmr10','cmr7','cmr5','cmmi10','cmmi7','cmmi5','cmsy10','cmsy7','cmsy5','cmex10')) {
  $fontArgs += @('--font-map', "$face=$cmPfb/$face.pfb")
}
./target/release/latech source-pdf examples/source-math/main.tex `
  -I $cmTfm @fontArgs -o target/source-math.pdf
```

The three `\textfont`, `\scriptfont` and `\scriptscriptfont` tables each contain
16 families. Assignments, queries and font-parameter access follow scope and
global-prefix rules, and independent jobs restored from a format retain their
own mutable state. Inline entry saves the enclosing mode, locally resets `\fam`
and runs `\everymath` before expanding the first formula token. Math groups,
math-active characters, encoded aliases and scoped assignments execute through
the ordinary tokenizer and expander.

The math list supports eight atom classes, contextual binary normalization,
four styles and their cramped forms, nested fields, superscripts and subscripts,
ordinary/mu glue and kerns, and the TFM math ligature/kern program. Operators use
actual next-larger glyphs, axis and italic parameters, exact reboxing and the
five extension-font limit spacings. `\limits`, `\nolimits` and `\displaylimits`
modify the immediately preceding operator. Display style can be selected within
inline math and is selected automatically by outer `$$` displays.

Explicit control-space (`\ `) is an unexpandable TeX command, including through
`\let` aliases. In source math it appends ordinary interword glue from the
current text font or `\spaceskip`, without mu scaling or sentence-space
adjustments; ordinary source spaces remain ignored in math. Its command identity
survives aliasing and later rebinding of the original control sequence.

The horizontal fixed skips `\hfil`, `\hfill`, `\hss` and `\hfilneg` also
execute in source math lists. They retain ordinary-point glue specifications:
zero width with one `fil`, one `fill`, one `fil` stretch and shrink, or negative
one `fil` stretch, respectively. `\lastskip` retains the complete specification,
and conversion preserves it across styles for normal box packing. Vertical
skips remain invalid in a math list.

Math boundaries retain `\mathsurround`, control eligible paragraph breaks and
prevent automatic hyphenation inside formulas. Closing inline math restores
scope and resets the enclosing space factor to 1000. Symbol/extension family
parameter requirements and finite nesting/work limits are validated explicitly.
Unimplemented math-list operations fail instead of disappearing.

All six infix fraction forms execute: `\over`, `\atop`, `\above` and their
`withdelims` variants. Each math list retains its own incomplete numerator while
the denominator is collected; a second infix operation at the same level is an
ambiguity error. `\above` accepts an explicit signed rule thickness. The rule,
clearances, axis and numerator/denominator styles come from actual TFM parameters,
including cramped styles and integer rounding.

Variable delimiters search small and large fields through the configured font
sizes and next-larger chains, retaining the largest available fallback. Real TFM
recipes assemble top, repeat, middle and bottom pieces when needed. Missing
candidates are skipped during this search; a null result retains
`\nulldelimiterspace`. Each assembled delimiter contributes its initial logical
slot once, with empty ownership on the other pieces. Explicit delimiter tokens
retain their own physical origins, distinct from the fraction rule's origin.
Outside a delimiter scanner, `\delimiter` uses its encoded small math character.

`\hbox`, `\vbox`, `\vtop`, box registers and vertical splits can supply math
nuclei. `\raise` and `\lower` retain actual shifts. Box packing specifications
are scanned in the enclosing math mode; the body then enters its own restricted
mode, runs the existing hooks and can contain ordinary text and nested inline
math. The enclosing numerator/denominator state survives this transition.
An unbraced script box still requires braces, as in TeX's math-field scanner.

Horizontal `\unhbox` and `\unhcopy` scan their register in math mode and do
nothing when it is void, preserving adjacent math ligatures. This permits the
actual kernel's `\leavevmode` in footnote marks. A nonvoid register still fails,
including an allocated box with no contents. Vertical unboxing remains invalid
in math, and a void operation cannot bypass the unbraced script-field grammar.

`\mathchoice` executes all four braced bodies in separate math-choice groups.
Local assignments restore between bodies; global assignments and other immediate
effects run even in bodies that will not be selected. Conversion selects the
display, text, script or scriptscript list for the current style, including its
cramped form, and splices that list into the surrounding conversion. Selected
style changes, atom spacing and following TFM ligatures therefore retain their
ordinary context. Deferred open/write/close nodes survive only in the selected
list and expand their writes separately when each stored copy is shipped.

`\vcenter` scans an optional `to` or `spread` specification and then constructs
a real internal vertical list. It resets paragraph settings locally, runs
`\everyvbox`, retains `\aftergroup` timing and packs with unconstrained final
depth, as TeX's `vpack` does. Math conversion centers the completed box on the
selected symbol font's axis with TeX's integer rounding; scripts attach to the
resulting ordinary atom. Nested paragraphs, adjustments, insertions, stored
boxes and inline mathematics use their existing execution paths. Selected
material retains its physical source origins through both operations.

`examples/source-math/constructions.tex` combines all four styles, immediate
branch side effects, centered vertical lists with scripts and fractions,
numbered displays and real insertion-class footnotes across three pages. Reuse
the twelve Computer Modern font bindings from the upstream article command:

```powershell
./target/release/latech source-pdf examples/source-math/constructions.tex `
  -I "$texData/fonts/tfm/public/cm" @fontArgs -o target/source-constructions.pdf
```

The companion `examples/source-math/fractions.tex` uses all six fraction forms
through real source macros. Reuse the ten font bindings above and supply its
explicit parenthesis Unicode map, resolved beside the job source:

```powershell
./target/release/latech source-pdf examples/source-math/fractions.tex `
  -I $cmTfm @fontArgs --unicode-map cmex10=fraction-symbols.txt `
  -o target/source-fractions.pdf
```

The mapping names actual CMEX Type1 variants; it does not alter their metrics,
glyph selection or original font programs. No external format or macro package
is needed for this example.

`\radical` scans a numeric 27-bit delimiter code followed by one math field.
Unlike a fraction delimiter scanner, this numeric operand does not consult
`\delcode`. The nucleus uses the current cramped style; actual symbol/extension
font parameters and the selected sign's metrics determine the overbar and
clearance. Larger variants and extensible recipes use the same real TFM search
as fraction delimiters. The sign contributes its initial logical slot once,
including when many pieces paint it. The sign and rule retain the radical
primitive's origin; radicand and script origins remain independent.

Scripts after the scanned field attach to the radical: `\sqrt x^2` differs from
`\sqrt{x^2}` when the source defines `\def\sqrt{\radical"270370 }`. Nesting
radicals and fractions, scoped family changes and braced box nuclei use the
ordinary source execution path. An unbraced radical used as a script or as
another radical's direct field requires braces, following TeX's field scanner.

The runnable `examples/source-math/radicals.tex` defines that macro from scratch
and uses the same ten font bindings:

```powershell
./target/release/latech source-pdf examples/source-math/radicals.tex `
  -I $cmTfm @fontArgs --unicode-map cmex10=radical-symbols.txt `
  -o target/source-radicals.pdf
```

Its explicit mapping assigns the actual CMEX radical variants to U+221A.
Metrics, variant selection and font programs remain unchanged.

`\overline` is a source TeX primitive with its canonical `\meaning`, including
through `\let` aliases. It scans one character or a scoped braced math field.
The field is converted in the current cramped style, with a running rule and
clearance of three times the selected extension font's rule thickness; an
additional rule-thickness kern sits above the rule. Scripts following the field
attach to the completed ordinary atom in the enclosing style. Nested overlines,
fractions and box nuclei retain their existing source execution and origins;
the new rule retains the overline token's physical origin. This does not add
other missing primitives or establish complete `amsmath` compatibility.

`\underline` is the corresponding source math primitive, retaining its canonical
`\meaning` through aliases. Its nucleus uses the current style, including the
current cramped state. A real vertical box contains the cleaned nucleus, a
clearance of three extension-font rule thicknesses and a running rule. Its
height stays equal to the nucleus height; its depth includes the rule and an
additional thickness below it. Scripts attach to the completed ordinary atom.
Rule metrics use the current size's actual extension font when the math list is
converted, including changes made while scanning the formula. Nucleus, script
and rule origins survive stored boxes and format restoration. Text-mode
`\underline` requires a format-provided macro, as in LaTeX; the raw primitive is
math-only.

`\mathaccent` scans a 15-bit accent code and one math field. The encoded family
is used unless a variable-family code selects an in-range current `\fam`.
Accents measure the cramped bare nucleus, follow the chosen font's width-limited
next-larger chain and apply actual skew-character kerns from the nucleus font.
The accent keeps zero box width while the resulting atom retains its nucleus
width and height. Selected variants contribute their initial logical accent
slot once and retain the primitive's physical source origin.

Scripts on a direct character nucleus move inside the accent. A single plain
group such as `{x}` collapses to that character field; `{x_i}` stays a subformula.
A lone accent group used as an ordinary nucleus is spliced into its parent, so
later scripts still attach to the accent. A missing accent glyph in an assigned
TFM font leaves the nucleus intact. Other missing math characters leave
empty fields. Text, hyphens and math share the source job's
`\tracinglostchars` setting. Level 1 follows the usual online tracing
setting. Level 2 also reports it on the terminal outside
batch mode. Nonpositive levels suppress it. Level 3 or higher raises an
error that stops a strict job. Recovery modes continue without the missing glyph.
Undefined families and non-TFM fonts have separate diagnostics.

The runnable `examples/source-math/accents.tex` defines the accent macros from
scratch. It uses the same ten font bindings, with explicit wide-accent and
vector glyph mappings resolved beside the source:

```powershell
./target/release/latech source-pdf examples/source-math/accents.tex `
  -I $cmTfm @fontArgs --unicode-map cmex10=accent-symbols.txt `
  --unicode-map cmmi10=accent-symbols.txt `
  --unicode-map cmmi7=accent-symbols.txt --unicode-map cmmi5=accent-symbols.txt `
  -o target/source-accents.pdf
```

`\left` and `\right` form a scoped source-math inner atom, which can receive
scripts. e-TeX `\middle` finishes the current segment, restores its assignments
and starts a new fence scope before queued `\aftergroup` tokens run. Each segment
can contain its own infix fraction. Delimiter operands expand in the current
enclosing scope before those transitions. Undefined controls retain their
undefined-command diagnostic and expansion trace; a frozen `\noexpand` control
retains temporary-relax behavior while the scanner seeks its operand.

All boundaries use the entire converted body's height and depth, excluding
the fences themselves. The original containing style supplies the axis and
resumes at middle/right boundaries; conversion retains separate style changes
for glyph selection and inter-atom spacing. The target uses TeX's integer
divide-before-multiply delimiter-factor calculation and shortfall, then the
existing real TFM variant/recipe search. Null delimiters retain their configured
width. Each painted delimiter contributes its initial logical character once,
and its pieces retain the actual boundary token's source origin.

The runnable `examples/source-math/fences.tex` combines nesting, scripts,
segmented fractions, null and middle delimiters, style/family restoration and
tall font recipes:

```powershell
./target/release/latech source-pdf examples/source-math/fences.tex `
  -I $cmTfm @fontArgs --unicode-map cmex10=fence-symbols.txt `
  -o target/source-fences.pdf
```

Its explicit Unicode map names actual CMEX variants and pieces. Missing,
unmatched or unfinished delimiter groups fail before output publication.
`\currentgrouptype` exposes modeled source group codes, including alignment/noalign 6/7, math field 9,
vcenter 12, math choice 13, math shift 15 for inline/displays/equation numbers
and fence group 16; it is independent of `\currentgrouplevel`.

## Source displays and equation numbers

`$$` in unrestricted horizontal mode ends the preceding paragraph line list
without resetting its hanging indentation or `\parshape`. The visible final
line and its active glue order determine `\predisplaysize`; the next shaped
line determines `\displaywidth` and `\displayindent`. Entry locally resets
`\fam`, establishes the math-shift group, and queues `\everydisplay`. If page
output is needed first, the pending display survives the output routine,
including nested math in that callback. A restricted hbox retains TeX's inline
interpretation of adjacent math shifts.

`\eqno` and `\leqno` start a separate text-style equation-number group and run
`\everymath`. Formula and number scopes close in TeX's order; closing-shift
expansion sees the correct semantic nest. Packing uses actual formula shrink
orders, symbol-font quad, signed centering, number width and first-glue rules.
Numbers that cannot fit, including zero-width numbers, occupy separate lines.
The configured pre/post penalties and normal/short display skips enter the
vertical list in order. Displays have no inline math-surround boundaries.

The paragraph resumes without indentation, `\parskip` or another `\everypar`,
retains its shape and advances `\prevgraf` by three. Closing skips at most one
expanded spacer; a backed-up frozen token retains its temporary meaning and
source origin. Formula, equation-number, boxed-field and included-source glyphs
retain independent provenance through fresh and restored-format jobs.

The runnable example combines centered formulas, both number sides, operator
limits, segmented fences and hanging paragraph continuation:

```powershell
./target/release/latech source-pdf examples/source-math/displays.tex `
  -I $cmTfm @fontArgs --unicode-map cmex10=display-symbols.txt `
  -o target/source-displays.pdf
```

It uses the ten font bindings above. Its explicit map adds logical summation
characters without changing the actual extension-font programs or geometry.
Horizontal display alignments use the template execution described above.
TeXXeT is not implemented. Adjustments and insertion
classes use the source page builder described above. General backend PostScript
specials and unrestricted standard-class PDF production remain compatibility work.

## Font bindings and text

`--font-map tex-name=program.pfb` binds the executed font to its visual program.
The key can also be its exact canonical TFM input path or `@<font-id>`; font ID
takes precedence, then metric path, then font name. The font's original program
encoding is used unless `--encoding tex-name=font.enc` supplies another one.
Supported encoding files are named literal vectors with exactly 256 PostScript
glyph names, optionally `readonly`, followed by `def`. Computed encodings and
additional executable PostScript are rejected.

Use either explicitly supplied maps or the installed aggregate to bind supported
Type1 programs and encodings. For example, compile the two-page source with
the indexed TeX Live resources:

```powershell
./target/release/latech source-pdf examples/source-pdf/main.tex `
  --texmf-tree D:/texlive/2026/texmf-var `
  --texmf-tree D:/texlive/2026/texmf-dist `
  -o target/source-fonts.pdf
```

Map selection uses the exact case-sensitive TFM name retained by execution.
An explicit program binding wins in the order `@id`, canonical metric path,
then font name and uses its intrinsic or explicitly supplied encoding. For
other fonts the renderer first checks the repeatable `--dvips-map file.map`
inputs. For any remaining font, the native backend checks `pdftex.map` under
`fonts/map/pdftex` and the dvips backend checks `psfonts.map` under
`fonts/map/dvips` in the supplied tree order. A selected record must provide one
downloadable PFB with a matching internal `/FontName`. It may also provide one
literal encoding vector used by an exact `VectorName ReEncodeFont` operation.
`--encoding` can override that vector independently; a map-supplied vector must
declare the requested name and pass the existing 256-entry parser. The glyph
name/Unicode policy is unchanged.

The parser follows dvips first-column comments, case-sensitive names, quoted
PostScript fields and `<`, `<<`, `<[` download prefixes, including whitespace
after a prefix. Both font download forms retain the complete original PFB.
Downloads in explicit maps check job and `-I` paths before searching the
indexes. Downloads in the indexed aggregate use the supplied indexes only.
The typed tree search looks for `.pfb` and `.PFB` files under `fonts/type1` and
`.enc` files under `fonts/enc`. Loaded resources count toward the job dependency
budget and receive output-collision protection. The host consults no
`updmap.cfg`, environment paths, recursive directory scan, or kpathsea process.

Only selected records undergo semantic validation. Unselected transforms,
resident fonts or other unsupported records do not prevent using a normal
installed aggregate map. A selected duplicate key, missing entry/file, resident
font, PFA/OpenType program, generic header, multiple program/vector downloads,
synthetic transform, computed vector or other PostScript code fails explicitly.
Supply up to 16 explicit maps, with a combined limit of 64 MiB. The indexed
lookup loads at most one aggregate. Each file is limited to 16 MiB and each
map group to 262,144 records. Selected records are limited to 65,535 bytes.
Selected names and filenames must be UTF-8 and at most 1024 bytes. This support
rejects arbitrary font-map PostScript.

The syntax comes from the [dvips manual, section 6.4](https://tug.ctan.org/systems/doc/dvips/dvips.html#psfonts_002emap).

Adobe's pinned Glyph List algorithm supplies Unicode text from actual glyph
names, including suffixes, composed names and `uni`/`u` names. Its strict variant
requires every component to resolve. Zapf names are used only for the exact
`ZapfDingbats` font context.

For the Computer Modern math families, a second lookup handles names missing
from the Adobe list. It uses the embedded Type 1 program's PostScript name.
The supported programs are CMEX 7–10, CMMI 5–10 and 12, and CMMIB, CMSY
and CMBSY 5–10. Fixed sizes of an operator or delimiter share its logical
character. For example, `summationtext` and `summationdisplay` both produce
`∑`. This changes text extraction without substituting glyph outlines or
altering TeX metrics. The seven jobs in `examples/source-math` work with
these fonts without separate Unicode files. The explicit mappings shown
above take precedence and can still customize extraction.

Unknown names require an explicit Unicode mapping:

```text
customGlyph;0041 1F600
anotherGlyph;0066 0069
```

Pass this UTF-8 file with `--unicode-map tex-name=glyphlist.txt`. Blank lines and
whole-line `#` comments are allowed; duplicate names, empty text and invalid
Unicode scalars fail. Mapping text cannot fabricate a missing font glyph.
All three binding options share the same key precedence.

The Type 1 reader recognizes binary helpers by their literal procedure
bodies. Bitstream Charter declares its reader and assignment helper in
`userdict` with `put` before opening `/Private`. Inside the private dictionary
the helpers use `def`. The reader rejects unknown binary procedures. It
does not run a PostScript interpreter to discover their behavior.

The Blood PDF writer subsets Type 1 programs, keeping the original
charstrings of the retained glyphs. [CVM also supports Type 1
subsetting](#type-1-fonts-in-cvm). Both preserve TFM glyph positions,
sizes, kerning and glue independently of the program's PDF widths. Different
logical texts for one outline receive distinct PDF codes. More than 256 such
keys use additional font banks sharing the program. Reused program bindings
share decoding and embedding.

For map-selected fonts the native driver expands the standard Latin ligatures
`ff`, `fi`, `fl`, `ffi` and `ffl` to letters even for direct slots. It uses
the glyph's Unicode mapping for recognized punctuation ligatures, including
dashes and quotation marks, when the glyph owns the matching text. Explicit
Unicode overrides take priority. For an explicit PFB binding a composed
`fi` retains its source letters and a direct slot can still map to U+FB01.

The shipped glyph API preserves `None` for a direct slot and an explicit optional
component list for ligature ownership, including every original character's
physical source origin. An empty owned list means that the retained/insertion
glyph paints without contributing another logical character. The PDF writer
uses an empty `ActualText` marked-content sequence for that case; it does not
emit an empty ToUnicode destination or guess text from the inserted glyph name.
This follows the replacement-text mechanism in section 14.9.4 of the
[PDF specification](https://opensource.adobe.com/dc-acrobat-sdk-docs/standards/pdfstandards/pdf/PDF32000_2008.pdf).
Poppler's extractor honors this override. The installed pypdf extractor ignores
empty ActualText and still falls back to inserted glyph names; empty ownership
therefore depends on reader support for replacement text. Nonempty original
ligature sequences remain ordinary ToUnicode mappings.

### PK bitmap fonts

The native PDF backend embeds the used glyphs of a supplied PK file as
Type 3 image masks. Supply the TFM as usual. A document using `lhr10`
at its design size with `\pdfpkresolution=600` can use `lhr10.600pk` next
to the source or in an `-I` directory. To bind another path explicitly,
pass `--font-map lhr10=fonts/lhr10.600pk`.

For an unmapped physical font, Latech looks for `name.<dpi>pk` and then
`name.pk` in local roots and indexed `fonts/pk` directories. The target dpi
is the fixed resolution multiplied by the requested size divided by the
design size, rounded to the nearest integer. A selected file must match
the requested resolution, design size, nonzero checksums and used TFM widths.
A bad or missing explicit binding fails the build. Latech never invokes
Metafont to create a missing file.

PK slots carry font-local bytes. To give slot 130 a Unicode value, put
`a130;0412` in a UTF-8 glyph list and pass `--unicode-map lhr10=glyphs.txt`.
A Type 1 encoding override cannot be used with a bitmap font. The decoder
accepts packed runs and raw bitmaps with horizontal escapement. Each file
and its decoded masks have separate 16 MiB limits. The job allows 64 MiB
of decoded PK resources.

### TeX virtual fonts

A virtual font supplies a short DVI program for each character. TeX lays out
the paragraph using the outer font's TFM. The driver plays the selected
program at the character origin, then resumes at the position TeX chose.
For example, the following article uses Times with the T1 encoding, a
multi-glyph ligature, a composed accent and a character drawn with rules.

```tex
\documentclass{article}
\usepackage[T1]{fontenc}
\usepackage{times}
\begin{document}
AV office fi \u{A} \textvisiblespace{}
\end{document}
```

Save it as `job.tex` and use a [stock format](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format).

```powershell
latech source-pdf job.tex --format pdflatex.ltf --texlive-root D:/texlive/2026 --max-tokens 32000000 --managed-output job.aux
```

An explicit PFB or matching map entry takes precedence. Without one, the
driver searches for `ptmr8t.vf` by basename in the job directory, include
directories and supplied `fonts/vf` indexes. Its local font `ptmr8r` needs
`ptmr8r.tfm` and a paint binding. TeX Live's map selects `utmr8a.pfb` and
`8r.enc`. Apply encoding and glyph-name overrides to the physical font.
The source map records the resources actually read and publication protects
them from replacement. The browser library uses the same packet engine on
caller-supplied bytes.

The driver parses short and long packets for 8-bit TFM slots. It validates
design sizes, nonzero checksums and used widths, scales movement registers
and rules in TeX units, and handles local font changes, nested packets,
push, pop, set and put. Each used packet is compiled once per font instance.
Some virtual fonts draw a rule for a missing glyph. When the packet consists
of that rule and a standard missing-glyph warning, Latech paints the rule
and records the first use of that font, slot and glyph in the source map.
The CLI, language server and browser library report up to 256 distinct
warnings per job. Exceeding that limit fails the job. A warning does not
supply an outline or Unicode text for the missing character.

Other specials follow the selected backend's policy. A packet cannot select
the document paper size. Direct composites can extract as separate physical
accent and base characters. A virtual packet assigns text to the individual
physical glyphs it paints. Two hyphens that become a single mapped en dash
extract as that dash. A glyph inserted without text contributes no characters.

The driver accepts simple local font names with an empty area field.
It limits each file to 4,096 local definitions, each packet stack to
1,024 levels and nesting to 16 virtual instances. Each job allows 1,024
local instances, 64 MiB of VF and local metric bytes including copied
specials, one million packet instructions and 262,144 cached marks. Both
original and expanded display lists count against the two-million-item
limit independently. Cycles, malformed packets and missing dependencies
stop publication.

## Variable TrueType fonts

`Font::parse` accepts TrueType `glyf` variable fonts and uses their default
instance. `Font::with_variation` selects user-scale axis coordinates, and
`Font::with_named_instance` selects an `fvar` named instance by subfamily or
PostScript name. When no `fvar` instance matches, the same lookup resolves
`STAT` axis-value labels (formats 1 through 4) into axis coordinates and uses
the elided fallback name for default coordinates. `VariationAxis` and
`VariationInstance` expose the axis ranges, defaults and `fvar` instances. Axis
values are clamped to their declared ranges. Unspecified axes retain their
defaults. Unknown axes, duplicate axes, missing named instances and unsupported
tables fail explicitly.

The `math`, `glyph`, `font-metrics` and `compile` commands expose the same
selection:

```sh
latech glyph A --font Quicksand.ttf --variation wght=700 -o bold-A.svg
latech glyph A --font Quicksand.ttf --instance Bold -o bold-A.png --size 96
latech math formula.tex --font Quicksand.ttf --variation wght=550 -o math.png --size 64
latech font-metrics --font Literata.ttf --variation opsz=72
latech compile paper.tex --font Quicksand.ttf --instance Bold -o paper.pdf
```

`font-metrics` prints the selected horizontal metric values as `Name: value`
lines. Later lines contain ascender, descender, line gap, clipping ascent and
descent, caret rise, run and offset, cap height, x-height, subscript and
superscript sizes and offsets, strikeout size and position, underline
thickness and position. When `vhea` is present it also prints
`VerticalAscender`, `VerticalDescender`, `VerticalLineGap`,
`VerticalCaretSlopeRise`, `VerticalCaretSlopeRun` and `VerticalCaretOffset`.
When `gasp` is present it prints `GaspRangeNMaxPPEM` and `GaspRangeNBehavior`
lines for each range.

`--variation axis=value` is repeatable. `--instance` selects one `fvar` named
instance, or a `STAT` axis-value label when no `fvar` instance matches, and
cannot be combined with `--variation`. Without a supplied font the bundled
Libertinus face is used unchanged.

The supported variation profile is bounded:

- `fvar` version 1.0 (up to 64 axes and 1,024 named instances), optional `avar`
  version 1.0 or version 2.0, `gvar` version 1.0, optional `HVAR` version 1.0,
  optional `VVAR` version 1.0, optional `MVAR` version 1.0, optional `cvar`
  version 1.0 and optional `STAT` version 1.0 through 1.2.
- `STAT` is bounded to 256 design axes and 4,096 axis-value tables. Formats 1,
  2, 3 and 4 are parsed with reserved flags and malformed ranges rejected.
  Named selection matches the requested label against non-older-sibling axis
  values: format 1 and 3 use their value, format 2 uses its nominal value,
  format 4 combines its axes and takes precedence over single-axis entries, and
  axes absent from `fvar` are ignored. Duplicate labels with conflicting
  coordinates fail as ambiguous. The elided fallback name resolves to the
  default coordinates.
- Coordinate normalization follows the OpenType 16.16 to 2.14 conversion,
  including `avar` version 1.0 segment maps. `avar` version 2.0 adds its
  8-byte tail with optional format 0 `DeltaSetIndexMap` and format 1
  `ItemVariationStore` offsets. Segment-mapped coordinates are quantized to
  2.14, evaluated against the store's regions, scaled by four and rounded
  toward positive infinity in 16.16 before the final 2.14 conversion; adjusted
  coordinates are clamped to normalized `-1` through `1`. A zero map offset
  uses each axis index directly and a zero store offset applies no
  variation-store delta. Malformed versions, truncated tails, offsets,
  maps, stores and delta-set indexes fail explicitly. `gvar` applies
  scalar-weighted tuple deltas for shared and embedded peak tuples, intermediate
  regions, shared or private packed point lists, all-points lists, packed
  8/16-bit deltas and contour IUP interpolation for simple glyphs. Composite
  glyph variation deltas adjust XY-offset components per the specification and
  ignore point-attached component deltas. Phantom-point deltas update
  side-bearing origin geometry.
- `HVAR` uses an ItemVariationStore format 1 and optional format 0
  DeltaSetIndexMap subtables for advance widths, left side bearings and right
  side bearings. Scaled advance deltas are applied to `hmtx`, rounded to the
  nearest font unit and must remain in the unsigned 16-bit range. When `HVAR`
  is present its advance deltas take precedence for all glyphs, including
  composites with `USE_MY_METRICS`. Side-bearing maps adjust the base left
  bearing from `hmtx` and the base right bearing derived from the base advance,
  left bearing and `glyf` bounding-box width; missing maps keep their base
  values. Scaled side-bearing deltas are rounded to the nearest integer with
  half values toward positive infinity and rejected outside the signed 16-bit
  range. Malformed versions, headers, offsets, stores, maps, outer/inner
  delta-set indexes and side-bearing overflows fail explicitly. When `HVAR` is
  absent, non-default advances are derived from the `gvar` left and right
  phantom-point X deltas, added to the base `hmtx` advance, rounded to the
  nearest integer with half values toward positive infinity and validated
  against the unsigned 16-bit range. Composite glyphs with `USE_MY_METRICS`
  inherit the referenced component's varied advance in that case, including
  recursive metric inheritance and cycle checks. Variable TrueType fonts
  without `HVAR` therefore select non-default instances using their varied
  outlines and phantom-point advances. `Font::horizontal_side_bearings` exposes
  the resulting per-glyph left and right values.
- `VVAR` uses a bounded ItemVariationStore format 1 with optional format 0
  DeltaSetIndexMap subtables for advance heights, top side bearings and bottom
  side bearings. A missing advance-height map uses implicit glyph IDs; a
  missing side-bearing map keeps that base side bearing. Scaled advance-height
  deltas are added to base `vmtx` advances, rounded to the nearest integer with
  half values toward positive infinity, clamped to zero when negative and
  rejected above the unsigned 16-bit range. Top side-bearing deltas adjust the
  `vmtx` top bearing; bottom side-bearing deltas adjust the base bottom bearing
  derived from the advance height, top bearing and glyph bounding-box height.
  Both are rounded half toward positive infinity and rejected outside the
  signed 16-bit range. `VVAR` requires `vhea` and `vmtx`; malformed versions,
  headers, offsets, stores, maps and delta-set indexes fail explicitly.
  Vertical-origin mapping subtables are rejected explicitly because they apply
  only to CFF2/VORG vertical origins. When `VVAR` is absent, non-default
  vertical advances are derived from `gvar` top and bottom phantom-point Y
  deltas, with composite `USE_MY_METRICS` inheritance and cycle checks like the
  horizontal fallback; vertical side bearings remain at their base `vmtx`
  values in that fallback. `Font::vertical_advance` and
  `Font::vertical_side_bearings` expose the resulting per-glyph values.
- `cvar` version 1.0 varies signed 16-bit `cvt ` entries using a bounded
  tuple variation store with at most 4,095 tuple headers and 8,000,000
  point-delta operations. Embedded peak tuples are mandatory; intermediate
  regions, shared and private packed point lists, zero point counts covering
  all CVTs, cumulative repeated point indexes and packed 8/16-bit delta runs
  follow the common tuple format.
  Scaled deltas are summed per CVT entry, added to the base FWORD, rounded to
  nearest with half values toward positive infinity and rejected outside the
  signed 16-bit range. `cvar` requires both `fvar` and `cvt `; malformed
  versions, counts, flags, offsets, tuple headers, point indexes, packed data
  sizes, trailing data and overflows fail explicitly. `Font::cvt_values`
  exposes the varied entries, while hint bytecode execution remains
  unsupported.
- `MVAR` uses a bounded ItemVariationStore format 1 with up to 4,096 strictly
  ordered `valueTag` records and `valueRecordSize >= 8`. Scaled deltas are
  rounded to the nearest integer with half values toward positive infinity and
  must remain in each metric's range. The supported standard horizontal tags
  adjust their base values in `Font` and `font-metrics`: `hasc` (ascender),
  `hdsc` (descender), `hlgp` (line gap), `hcla`/`hcld` (OS/2 clipping ascent
  and descent), `hcrs`/`hcrn`/`hcof` (caret slope and offset), `xhgt`/`cpht`
  (x-height and cap height), `sbxs`, `sbys`, `sbxo`, `sbyo`, `spxs`, `spys`,
  `spxo`, `spyo` (subscript and superscript metrics), `strs`/`stro`
  (strikeout) and `unds`/`undo` (underline). Vertical tags `vasc`, `vdsc`,
  `vlgp`, `vcrs`, `vcrn` and `vcof` adjust the corresponding `vhea` values and
  require a `vhea` table. `gsp0` through `gsp9` adjust `gasp` `rangeMaxPPEM`
  values; they require a `gasp` table, may only address ranges before the
  final `0xFFFF` sentinel, and must keep the ranges strictly increasing.
  Malformed `gasp` headers, versions, lengths, reserved behavior flags, range
  order and missing sentinels fail explicitly. `Font::vertical_metrics` and
  `Font::gasp_ranges` expose the varied values. Other MVAR tags are parsed and
  ignored.
- `gvar` work is limited per glyph (4,095 tuple headers and 8,000,000
  point-tuple operations), alongside the existing glyph point, contour,
  composite and raster budgets.

`compile --font` uses the varied outlines, advances and MVAR horizontal metrics
for document layout and PDF embedding. For a variable font, the PDF writer
materializes a static TrueType subset for the `.notdef` and used glyphs: it
flattens each varied outline into simple `glyf` contours rounded to integer
design units, writes varied `hmtx` advances and `lsb == xMin`, recomputes
`head` bounds and the `loca`/`hhea`/`maxp` fields, rewrites varied horizontal
metrics in the subset's `hhea`, OS/2 and `post` tables, and names the subset
with the selected coordinates. PDF descriptor ascent, descent and cap height
use the varied values. The emitted program omits `fvar`, `gvar`, `HVAR`,
`VVAR`, `MVAR`, `cvar`, `avar`, `STAT`, `cvt `, composite glyph records and
hinting instructions. PDF widths use the varied advances. An OS/2 `fsType`
no-subsetting flag (`0x0100`) rejects this materialized static embedding rather
than emitting a modified font program.

`glyph` and `math` render the varied design outlines directly with the native
unhinted rasterizer. `font-metrics` continues to print font-wide `vhea`/`MVAR`
vertical metrics, while per-glyph horizontal and vertical advances and side
bearings are available through `Font::horizontal_side_bearings`,
`Font::vertical_advance` and `Font::vertical_side_bearings`. Remaining
variation support is explicitly unclaimed: unsupported CFF2 variation maps,
`VVAR` vertical-origin mappings, `GSUB`/`GPOS` feature variations and
composite point-attached `gvar` deltas. Font-wide metrics without a supported MVAR tag
remain at their default values; `gasp` behavior flags are exposed but the
native rasterizer remains unhinted, and `cvar` entries are exposed through
`Font::cvt_values` without being referenced by hint instructions. TrueType hint
instructions are still not executed or grid-fitted, and the static PDF
instance also drops hinting programs and composite structure. General shaping,
bidi, variation selectors and MATH table variation remain separate work.

## Variable CFF2 fonts

`compile --font` accepts supported OpenType CFF2 faces at default,
named and explicit axis coordinates. It embeds the selected outlines
as a static CID-keyed CFF1 subset with varied advances, instance bounds
and Unicode mappings. See [CFF2 instances](CFF.md#cff2-instances)
for examples and limits.

Remaining variation work includes unsupported CFF2 variation maps,
`VVAR` vertical-origin mappings, `GSUB`/`GPOS` feature variations,
composite point-attached `gvar` deltas and hint execution.

## Geometry, publication and limits

The default paper is A4, with a one-TeX-inch driver origin. When either
`\pdfpagewidth` or `\pdfpageheight` has an active assignment at a native shipout,
the page uses those TeX dimension parameters. Both parameters start at zero.
A zero axis uses the corresponding box extent plus twice the effective offset.
The vertical extent includes box depth.

Native PDF shipout applies `\mag` to source paper dimensions and to the
placement and size of page content. This scales the driver origin and the
captured `\hoffset` and `\voffset` together. Dimensions scanned with
`true` units compensate for magnification during TeX execution. Display-list
coordinates remain logical scaled points relative to the shipped box.

`--paper-sp width height` overrides the physical paper dimensions in integer
scaled points. The A4 fallback also has a fixed physical size.
`--offset-sp x y` sets the fallback origin in logical scaled points. An
assignment to `\pdfhorigin` or `\pdfvorigin` takes precedence for that axis
in native PDF output. Rebuild a format captured before these primitives were
available to use them in a restored job.
The dvips backend requires `\mag=1000` and uses A4 when neither the caller
nor a shipped `papersize` special supplies dimensions.

The default native backend accepts bounded color and background specials and
rejects other nonempty source specials before publication. With
`--backend dvips`, granted or indexed headers execute their actual PostScript
programs and supported paint procedures. This includes the real LaTeX backend's
`header=l3backend-dvips.pro`; the request is never discarded to render an article.
Page `ps:` and quote programs and paper declarations use the bounded protocol
described above. Other special forms remain unsupported.
Rust backend authors can explicitly
implement `SourceSpecialHandler`; a successful handler must implement the complete
special and lifecycle it accepts.

Only metric-backed Type1 source fonts are currently supported. Resident
TrueType source bindings, stroked Type1 fonts, zero vertical FontMatrix scale,
general PostScript and arbitrary package graphics remain unsupported. The
native outline API has its own limits in [TYPE1.md](TYPE1.md). Fonts are embedded
whole. Set `\pdfcompresslevel` to compress the Type 1 program. Source font
subsetting remains open.

Missing required glyphs, Unicode, font bindings and unsupported document output fail.
Finite limits cover source and resource bytes, tokens, pages, display items,
Unicode sequences and PDF content. `--max-tokens` sets an explicit finite
execution budget for each phase. `--managed-output path` declares a replaceable
auxiliary file, relative to the job directory. Initial format sources, executed
job inputs, metric/program/encoding/Unicode byte dependencies and the main PDF
remain protected against collisions.
Fresh `--init` can publish its own staged auxiliary files, including the
kernel's `texsys.aux` probe. The CLI checks these outputs against dependencies
from both phases. Document outputs cannot replace retained initialization inputs.

Rendering and destination validation finish before publication. A failed render
preserves the previous PDF and auxiliary files. Native jobs with multiple outputs
stage every file before changing any destination. Each replacement installs a
complete file. Moving the previous file to a sibling backup can briefly leave its
name vacant.

After a returned filesystem failure, Latech attempts to restore the previous
files in reverse order. A conflict, access error, or uncertain file identity
can prevent recovery. The error names any retained recovery files. Windows
restores with a move that refuses occupied names. Other platforms link the
backup to the vacant path and keep the recovery link. A file is restored when
its move or link succeeds. The recovery link keeps the file available if
another process later replaces the output path. While both names refer to the
same file, in-place edits affect both. If the filesystem or permissions prevent
linking, Latech preserves the backup and reports incomplete rollback. Forward
moves on those platforms still check for a vacant name before renaming, leaving
a short race with concurrent writers.

If the process exits during publication, the destination files and sibling
backups can reflect a partial update. After successful publication, the CLI
warns about any backup left during cleanup. LSP includes these warnings in the
compile response's `publicationWarnings` field.

Latech compares file identity, bytes, and available metadata during rollback.
The metadata check covers Windows file attributes and Unix mode, owner, and
group. ACL-only or extended-attribute-only changes can escape detection.

Multi-file publication requires regular files at existing destinations. It
rejects final symlinks presented to the host and checks the resolved parent
before each move. For a single output, Latech retains its sibling-file
replacement behavior.

`--interaction=nonstopmode` or `--interaction=scrollmode` enables
headless continuation after a well-formed `\errmessage`, an out-of-range value
for `\mathchar`, `\mathchardef`, or `\font ... scaled`, a missing register index
in a shorthand definition, a missing operand in an integer assignment or in
`\number` or `\romannumeral`, a glue order above `filll`, a standalone last-item
query, a horizontal box in an insertion class, infinite shrink on an insertion
skip, an occupied box 255 before page output or after an output routine, or an
out-of-range scanned dimension. The page builder discards a horizontal class
box and keeps the
insertion material. It counts infinite
shrink from an insertion `\skip` as finite when it first encounters the class on
a page. The `\skip` register keeps its original value. The page builder discards
any old box 255 before storing the selected page there. When an output routine
leaves box 255 occupied, the page builder discards that box and resumes with held
insertions and the output routine's contributions.

During source typesetting, recovery can insert a missing math shift before a
script or a math-only command. A paragraph ending or a vertical skip inside
math can close the formula. The original token runs again after the shift,
so a definition changed by `\everymath` or `\aftergroup` still takes effect.

If a box or `\message` lacks its opening brace, recovery inserts the brace
and reads the unexpected token as part of the body. For example,
`\setbox0=\hbox tt}` keeps both letters even though the first `t` could
have started the keyword `to`. Strict mode stops at the missing brace.

A vertical skip inside an `\hbox` can close the box early. A misplaced
`\hrule` instead produces an error and leaves the box open. If a leader box
or rule lacks the required skip, the engine discards the leader and puts
the unexpected token back. An omitted `to` in `\vsplit` allows the dimension
scan to continue. Splitting a horizontal box leaves its register intact.

A packed box can exceed `\maxdimen` even though each scanned dimension
fits. Shipout checks the page extents before running deferred operations.
In recovery mode the engine reports and discards an oversized page, resets
`\deadcycles` and continues to the next page. Overflow of the signed
packing arithmetic remains fatal.

The page builder makes infinite shrink finite on the glue it accepts.
Discarded glue at the top of a page and the original skip register stay
untouched. TeX stops at 100 errors since the last completed paragraph.
A display interruption or a stray `\par` in vertical mode does not reset
the count. The job still reports all earlier errors, and the token and
diagnostic byte limits apply across paragraphs.

A completed opt-in job can publish PDF and auxiliary files and returns a nonzero
status when it issued an error. Format initialization uses the default
fail-fast policy. A fatal execution error preserves existing outputs.
TeX show commands also return a nonzero status after publication.

The reusable Rust APIs are `TexEngine::font_snapshot`, `ShippedPage::display_list`,
and `latech_pdf::render_source`. They have no filesystem or process access.
The snapshot retains actual font identity and shared metric/program data. See
[verification evidence](VERIFICATION.md) for manual reference comparisons.

`latech_pdf::SourcePdfPages` owns immutable shipouts and reuses their display
lists across font discovery and rendering. `new`, `pages`, `display_list`,
`render` and `render_with_specials` expose that path; the CLI uses it directly.
The existing render functions keep their signatures and also reuse lists
between their own passes. The cache retains at most 16 MiB of vector capacity,
including cache slots and all glyph-component vectors. Pages that do not fit
are traversed again without retaining or cloning their display lists. This
trades bounded live memory for fewer traversals and allocations; it does not
change item limits, source origins, special callbacks or output publication.

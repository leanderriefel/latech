# Native persistent TeX formats

`TexFormat::to_bytes` and `TexFormat::from_bytes` save and load a captured native
source format across processes. Initialization executes ordinary source through
an explicitly enabled `\dump`. Loading restores that state directly; it does
not execute initialization source, launch TeX or load the native article kernel.
The host chooses an explicit format file and owns publication policy.

A format is a frozen snapshot. Editing an initialization dependency does not
silently select a different format or rebuild an existing one. The caller must
decide when its source or binary dependencies require fresh initialization.

## Build the TeX Live pdflatex format

Run these commands in a fresh writable directory with the release binary on
your PATH. Copy the initialization file so that the kernel can write
`texsys.aux` beside it. Set `$texlive` to your installation directory.

```powershell
$texlive = 'D:/texlive/2026'
Copy-Item -LiteralPath "$texlive/texmf-dist/tex/latex/tex-ini-files/pdflatex.ini" -Destination ./pdflatex.ini
latech make-format pdflatex.ini --pdftex-compat --max-tokens 512000000 `
  --texlive-root $texlive -o pdflatex.ltf
```

For separate trees, replace `--texlive-root $texlive` with
`--texmf-tree $var --texmf-tree $dist`. Set `$var` and `$dist` to the directories
with the generated and distribution indexes. See
[TeX Live search order](SOURCE-PDF.md#choose-a-tex-live-installation).

The TeX Live 2026 run read the installed PDF configuration, kernel,
Babel hyphenation patterns and first-aid code through the kernel's own
`\dump`. It consumed about 511 million initialization tokens and saved 262 source
snapshots. The token budget covers this particular installation. Other
language sets can change the work required.

Save this as `article.tex`.

```tex
\documentclass{article}
\begin{document}
\section{An ordinary document}
This paragraph includes a formula, $a^2+b^2=c^2$, and a second line.
\end{document}
```

```powershell
latech source-pdf article.tex --format pdflatex.ltf `
  --texlive-root $texlive --managed-output article.aux `
  --max-tokens 32000000 -o article.pdf
```

### How LaTeX chooses the driver

`--pdftex-compat` selects classic-byte input and exposes the pdfTeX identity
before any initialization source runs. The read-only integer
`\pdftexversion` returns 140. The expandable `\pdftexrevision` returns
the digits 29. The expandable `\pdftexbanner` identifies Latech and the
pdfTeX 1.40.29 compatibility target. These values let the installed expl3
kernel identify the driver. Package code can still require unsupported
primitives. The job's `\pdfoutput` controls PDF versus DVI selection.

The same option enables `\ifpdfabsnum` and `\ifpdfabsdim` for comparisons
of absolute values and the `nd` and `nc` dimension units. The format retains
these bindings, including aliases and redefinitions.
The CLI, language server, and browser inherit them on replay. To enable
this behavior on an older snapshot, recapture it. Passing
`--pdftex-compat` with `--format` or `--input-mode unicode` is an error.

Formats built with `--input-mode classic-bytes` alone keep Latech's default
engine identity. In PDF mode the installed expl3 kernel then chooses LuaTeX.
Use `\documentclass[pdftex]{article}` or compile a wrapper in the same
directory to select the driver explicitly. Grant the wrapper's AUX filename
and any other outputs the job needs.

```tex
\ExplSyntaxOn\sys_load_backend:n{pdftex}\ExplSyntaxOff
\input{original.tex}
```

## Numeric code limits

`--code-limits native|tex82|etex` selects numeric bounds independently of
source decoding and `--pdftex-compat`. It leaves the primitive set unchanged.
Classic `tex82` saves local assignments even when the value is unchanged.
The other profiles retain the prior assignment level for equal values.
The `tex82` and `etex` profiles record batch-mode messages and writes as
log-only events. Both report compact shipout notices.
With `\tracingoutput` off, the log records a compact page number such as
`[12.0.-5]`. With tracing on, the detailed listing omits e-TeX's
`, display` annotation. Use `build --verbose` to see compact notices.

| Choice | Character table indexes | User register indexes |
| --- | --- | --- |
| `native` (default) | Native Unicode rules | 0 through 32767 |
| `tex82` | 0 through 255 | 0 through 255 |
| `etex` | 0 through 255 | 0 through 32767 |

`initex`, `make-format`, `run-format`, `source-pdf` and `source-dvi` accept
this option. The [`@latech/math`](../packages/latech-math/README.md#create-and-save-a-tex-format)
source API exposes the same selection through `codeLimits` on format capture
and checks a supplied value against the saved limits on source jobs. For
example, the following command combines classic-byte input with 8-bit numeric
bounds.

```sh
latech make-format init.tex --input-mode classic-bytes --code-limits tex82 -o plain.ltf
```

A format retains its limits for every job, including reruns. With `--format`,
omit `--code-limits` or pass the saved choice. A conflicting value stops the
job before execution. The automatic `build` command does not accept this option.

## Capture with TeX error recovery

`make-format` stops on the first error by default. Pass
`--interaction=nonstopmode` or `--interaction=scrollmode` to enable the same
initialization recovery as `initex`. If execution reaches a valid `\dump`,
Latech saves the format and returns exit status 1 when it reports a recovered
error. A fatal initialization error leaves the previous format and staged
outputs on disk untouched. Later jobs need their own recovery opt-in.

## Replay a source job

Use the saved format when checking TeX execution or comparing upstream logs.
The command takes the input mode from the format and prints any residual
expanded tokens to stdout. Source messages and the count of shipped semantic
pages go to stderr. The command can publish managed auxiliary files.
Use `source-pdf` to paint and write the PDF.

Add `--typeset` to the saved-format command to run the same paragraph layout,
page builder, and shipout used by `source-pdf`. This checks source execution
and publishes authorized auxiliary files without loading visual font programs
or writing a PDF. Leftover document tokens are errors in this mode.

```powershell
./target/release/latech run-format --format target/latex.ltf job.tex `
  --texmf-tree D:/texlive/2026/texmf-dist --managed-output job.aux `
  --max-tokens 16000000
```

Each replay takes its include directories, tree indexes, and output grants from
the command line. It protects the format and input files from generated writes.
Use `run-format init.tex job.tex` to run a fresh initialization and job in the
same process.

Pass `--interaction=nonstopmode` or `--interaction=scrollmode` to keep running
after a well-formed `\errmessage`, an out-of-range value for `\mathchar`,
`\mathchardef`, or `\font ... scaled`, a missing register index in a shorthand
definition, a missing operand in an integer assignment or in `\number` or
`\romannumeral`, a glue order above `filll`, a standalone last-item query, a
horizontal box in an insertion class, infinite shrink on an insertion skip,
an occupied box 255 before page output or after an output routine, or an
out-of-range scanned dimension.
A completed replay can publish authorized auxiliary files and exits with
status 1 when it reports a recovered error.

## Retained state and job boundaries

The native encoding retains the current format's character/category tables,
control meanings and aliases, protected/outer/parameterized macro definitions,
registers and hooks, validated font metrics and mutable parameters, math font
families, hyphenation data, paragraph shape and immutable stored box graphs.
Stored nodes retain deferred writes and specials as TeX data. They execute only
when a later job consumes or ships their particular occurrence.

Original text snapshots, global physical byte spans, control IDs, binary-input
identities and expansion-arena edges retain their exact addresses and ordering.
Frozen conditional and alignment controls keep their original IDs. Ordinary
control sequences can have the same printed names and remain independently
accessible through the public name interner. An alias made by `\futurelet`
also keeps its captured alignment meaning.
Unicode and classic byte input modes are explicit saved state. Byte-mode origins
can address arbitrary source bytes, including non-UTF-8 snapshots. Original
bytes are serialized; escaped Unicode display text and its byte-position index
are reconstructed under the decoder's allocation budget. UTF-8 snapshots keep
their ordinary shared text representation. Display positions remain separate
from exact physical provenance.

Graph IDs preserve sharing by allocation identity, including equal objects that
were distinct in the captured state. Loading allocates each shared object once
and reuses it through `Rc`; it does not flatten shared trees or deduplicate by
content. This is a checked owned decoder, not memory mapping or a zero-copy claim.

Job clocks, providers, search roots, managed-output grants, open streams,
execution stacks, pending output, notices and staged generated files are not
serialized. A new job refreshes its clock, obtains a new provider and queues its
one-time `everyjob` hook. Source code that expanded a date into a macro during
initialization retains that ordinary macro text. Earlier snapshots remain
provenance and protected inputs; their old stream/generated roles grant no
permission to overwrite them in a later job.

## Wire format and compatibility

Versions 5 and 6 use fixed-width little-endian fields and explicit primitive
opcodes. The 76-byte header contains the native signature, wire version
(`u32`), capture and replay profiles (two `u32` values), producer fingerprint
(32 lowercase hexadecimal bytes), payload length (`u64`), and a 16-byte
checksum over the preceding header fields and payload.

New snapshots use version 6. The checksum uses
[MurmurHash3_x64_128](https://github.com/aappleby/smhasher/blob/master/src/MurmurHash3.cpp)
with seed zero. Its input is the first 60 header bytes followed immediately
by the payload. Both 64-bit words use little-endian byte order on all targets,
including WebAssembly. Version 5 retains its original bytewise checksum.
The decoder verifies the checksum before it reads the saved state.

The capture profile identifies the contract for state saved at `\dump`.
The replay profile identifies how the engine executes jobs from that state.
New captures use profile 3 for both. They retain separate glyph metadata for
text ligatures and math provenance, display box labels, and null-font identifiers
from recovered font assignments. Profile 3 also changes job diagnostics and
error recovery. When a change affects saved state or replay, the reader must
keep the older contract or require a new profile. Primitive registration order
has no effect on existing wire opcodes.

For native code limits, the payload still starts with the input-mode byte
(0 or 1). In profile 3, a leading 2 or 3 selects TeX82 or e-TeX numeric
limits and the next byte gives the input mode. The decoder validates
stored aliases and register and character tables under the saved bounds.
A reader that only accepts 0 or 1 rejects the prefixed formats.

An alignment template ends with a private expandable token. Its expansion
has a different identity and can pass through a macro argument. A format
that saves this second identity uses opcode 469. Existing formats keep
their original opcode assignments, and loading a format does not create
the new identity. A user definition named `\endtemplate` stays separate.

Opcodes 470–472 encode `\savingvdiscards`, `\pagediscards` and `\splitdiscards`.
They are optional in older snapshots. Recapture a format to use these primitives
if it predates them. The scoped integer survives a dump. The discarded nodes
belong to the current job and do not enter the snapshot.

Optional profile 3 opcodes 473–488 cover `\lastlinefit`, TeXXeT direction
controls, four paragraph penalty arrays, three paragraph shape queries,
`\showifs` and `\showgroups`. Saved boxes can contain direction boundaries.
Restoring a job resets `\TeXXeTstate` to zero and preserves the order of
runs in saved boxes. A snapshot with the four penalty primitive labels
also carries a `PENS` section with up to 32,767 entries per array. The
decoder rejects missing, truncated or oversized sections. Formats that
predate these labels keep their existing encoding and bindings.

Optional profile 3 opcodes 489–502 cover the two absolute comparisons,
`\pdfcolorstack`, `\pdfcolorstackinit`, `\pdflinkmargin`, `\pdfcatalog`,
`\pdfstartlink`, `\pdfendlink`, `\pdfdest`, `\pdfinfo`, `\pdfoutline`,
`\pdfxform`, `\pdfrefxform` and `\pdflastxform`. A saved box may include
color operations. Capturing boxes with positioned links is unsupported.

With `--pdftex-compat`, profile 3 opcodes 503–507 encode `\pdfobj`,
`\pdfrefobj`, `\pdflastobj`, `\pdfpageresources`, and `\pdfpageattr` in
that order. The reader accepts older snapshots without this group. If any
label is present, all five must have their canonical names. Aliases and
redefinitions survive replay, as do the two page token lists. Object
numbers belong to the current job. A reserved or defined PDF object
prevents `\dump`. Opcode 508 encodes `\pdfliteral` independently of the group.

Opcodes 509–518 cover `\pdfmatch`, `\pdflastmatch` and the eight
[font expansion and margin controls](SOURCE-PDF.md#use-microtype).
Create a new format to add these primitives to an older snapshot. Aliases
and redefinitions survive a dump. The last match and per-font code tables
reset between jobs.

Opcodes 519–524 encode `\pdfglyphtounicode`, `\pdfgentounicode`,
`\partokencontext`, `\partokenname`, `\pdffontattr` and
`\pdfnobuiltintounicode` in order. A format retains glyph definitions and
the paragraph token settings. Font dictionary attributes and per-font
exclusions from automatic Unicode mapping apply to the current job only.
Opcode 525 adds `\pdflastlink`. Link numbers share the PDF object namespace
and reset on the next job. Opcodes 526 and 527 add `\pdfrunninglinkoff`
and `\pdfrunninglinkon`. Opcode 528 adds the scoped `\pdfmajorversion`
register. Opcode 529 adds expandable `\pdfpageref`. The object numbers it
reserves apply to the current job. Opcodes 530–532 encode
`\pdfinterwordspaceon`, `\pdfinterwordspaceoff` and `\pdffakespace`.
The space switch starts off for each new job.
Optional profile 3 opcodes 533–536 encode `\pdfescapestring`,
`\pdfescapename`, `\pdfescapehex` and `\pdfunescapehex` in that order.
They expand a braced token list like `\special` and convert it through
TeX's token-string printing. `\pdfescapehex` writes uppercase hexadecimal
bytes; `\pdfunescapehex` ignores non-hex bytes, accepts either case and
pads an odd trailing digit with a zero low nibble. `\pdfescapename` drops
NUL and escapes control, high or PDF-name delimiter bytes as `#XX`;
`\pdfescapestring` escapes parentheses/backslash and writes three-digit
octal escapes outside printable ASCII. Output bytes become category-12
tokens, except byte 0x20 becomes a space token. Converted input bytes and
output are limited to 1 MiB. Aliases and redefinitions survive a dump;
recapture older formats to add these bindings.
Opcode 537 adds the scoped integer `\pdfsuppresswarningdupdest`; opcode 538
adds the scoped `\pdfdestmargin` dimension. Their values survive a dump;
captures without an assignment leave them at 0. Opcodes 539 and 540 encode
`\pdfannot` and `\pdflastannot`. Optional profile 3 opcodes 541–543 add
`\pdfmapfile`, `\pdftrailerid` and the scoped integer
`\pdfsuppressptexinfo`. Trailer identifier state is job-local and retained in
preamble checkpoints; the other two values follow ordinary format and job
state.
Optional profile 3 opcode 548 encodes the scoped token-list parameter
`\pdfpagesattr`. Its value survives a dump and is read when the PDF finishes.
Captures without an assignment leave the page tree unchanged; recapture older
formats to add this binding.
Optional profile 3 opcodes 549–551 encode `\pdfsavepos`, `\pdflastxpos` and
`\pdflastypos` in that order. Saved boxes retain the save-position whatsit as
box tag 20, and preamble page checkpoints retain it as contribution tag 4.
The last position resets to zero for each new job. Aliases and redefinitions
survive a dump; pdfTeX-compatible snapshots from before these opcodes add the
bindings on load, while other older snapshots require recapture.
Optional profile 3 opcodes 552 and 553 encode `\pdfpagebox` and `\pdfpxdimen`
in that order. Their scoped values survive a dump, and a page-box selection
used by `\pdfximage` is retained in saved image registrations. pdfTeX-compatible
snapshots from before these opcodes add the bindings on load, while other older
snapshots require recapture.
Optional profile 3 opcodes 554 and 555 encode `\pdfforcepagebox` and
`\pdfoptionalwaysusepdfpagebox` in that order. Their scoped integer values
survive a dump, while the one-per-job page-box warning state resets on each
run. pdfTeX-compatible snapshots from before these opcodes add the bindings on
load, while other older snapshots require recapture.
Optional profile 3 opcodes 556–558 encode `\pdfinclusionerrorlevel`,
`\pdfoptionpdfinclusionerrorlevel` and `\pdfsuppresswarningpagegroup` in that
order. Their scoped integer values survive a dump, while the one-per-job
page-group warning state resets on each run. pdfTeX-compatible snapshots from
before these opcodes add the bindings on load, while other older snapshots
require recapture.
Optional profile 3 opcodes 559–561 encode `\pdffontsize`, `\pdfmovechars` and
`\pdfincludechars` in that order. `\pdfmovechars` is a scoped integer whose
value survives a dump, while PDF font-use and character-inclusion state stays
job-local and blocks format capture. pdfTeX-compatible snapshots from before
these opcodes add the bindings on load, while other older snapshots require
recapture.

When an older snapshot lacks both a primitive label and a saved binding,
the reader adds the raw space commands, `\pdfmajorversion`,
`\pdfsuppresswarningdupdest`, `\pdfsuppressptexinfo`, `\pdfmapfile`,
`\pdftrailerid` and `\pdfdestmargin`. It also adds `\pdfpageref`,
`\pdfsavepos`, `\pdflastxpos`, `\pdflastypos`, `\pdfpagebox`, `\pdfpxdimen`,
`\pdfforcepagebox`, `\pdfoptionalwaysusepdfpagebox`,
`\pdfinclusionerrorlevel`, `\pdfoptionpdfinclusionerrorlevel`,
`\pdfsuppresswarningpagegroup`, `\pdffontsize`, `\pdfmovechars` and
`\pdfincludechars` under the same conditions
in pdfTeX compatibility mode. Existing
definitions and deliberate removals survive replay. Recapture the format to
rebuild aliases made during kernel initialization.

`\pdfmatch` matches byte patterns with grouping, character classes,
alternatives, anchors, repetitions, `icase` and `subcount`. Slot 0
holds the whole match. `\pdflastmatch` returns the byte offset and
matched bytes. For example, `\pdfmatch{([a-z]+)}{12abc}` expands to
`1` and `\pdflastmatch1` then returns `2->abc`. Work and capture limits
bound the search. Backreferences to variable-length repeated groups
return an explicit unsupported error.

New captures also retain the PDF version, origin, object packing, stream
compression, coordinate precision, and PK resolution primitives and their
assignments. Older snapshots keep their original command set after an
upgrade. Capture the initialization source again to make new primitives
available.

The producer fingerprint records the original core source, workspace and
core manifests, and embedded assets. It stays with the snapshot when
rewritten. For versions 5 and 6, the reader checks compatibility using
the capture and replay profiles.

### Migrate a version 5 snapshot

You can still open a version 5 snapshot with replay profile 3. To use the
faster checksum without repeating initialization, write a separate copy.

```sh
latech migrate-format saved.ltf -o migrated.ltf
```

The new file uses version 6 and keeps the original producer and both profiles.
Keep the original file for readers that only support version 5. Migration
changes the stored identity and adds no new primitives.

The automatic `latech build` cache has a separate freshness check. Latech
rebuilds that cache when the engine fingerprint changes. Use `migrate-format`
only for explicit `.ltf` files.

### Reuse a profile 2 snapshot

Use an explicit upgrade to keep eligible saved state and run future jobs with
profile 3 behavior. A job that needs the original replay behavior can use its
original snapshot and a profile 2 engine.

```powershell
./target/release/latech upgrade-format saved.ltf -o upgraded.ltf
```

The command accepts version 5 and 6 snapshots with capture profile 2 and
replay profile 2 or 3. It also accepts version 4 snapshots from
commit `8a7faa0c52baf68303808871cbd14e0027b9b788`
with producer fingerprint `4164d810463daf2ac36b919b7fc6d630`. That version 4
build uses profile 2 state and behavior. Upgrading it also translates its
registration-order primitive IDs to stable wire opcodes. Other version 4
builds require a fresh capture.

The upgrade preserves the original state, producer fingerprint, object sharing
and document-local IDs. It runs without executing initialization or TeX jobs.
The resulting version 6 file records capture profile 2 and replay profile 3.
It keeps historical horizontal boxes unmarked in diagnostics. Profile 2 used
one glyph tag for both text ligatures and math provenance, so the upgrade
rejects snapshots with that tag, including empty component arrays. Use
`make-format` with the original initialization source if the saved state cannot
be upgraded or if you need it to reflect profile 3 initialization behavior.

The CLI, LSP and WASM check upgrade eligibility each time a profile 2 capture is
opened for profile 3 replay. Both `upgrade-format` and `migrate-format` require
an explicit output. They protect the original snapshot and retained input
paths from replacement.

## Decoder bounds

The decoder rejects unknown tags, unsupported versions or profiles, truncated
or trailing data, inconsistent lengths, duplicate identities, invalid references,
forward/cyclic graph edges and invalid source accounting. It reserves bounded
storage before filling collections. Limits include 256 MiB of encoded bytes,
512 MiB of cumulative decoded allocation requests, two million shared objects,
32 box levels and two million expanded box node operations. Source snapshots have
separate limits of 4,096 physical input snapshots and 4,096 `\scantokens` snapshots.
The saved source records retain that distinction even when a provider assigns a
physical input the same display path as a synthetic snapshot. Both kinds share
the same 16 MiB input budget. Existing module-specific limits still apply.

Saved signed numeric storage has the conservative envelope `[-2^60, 2^60]`.
Validated TFM fix-words at the maximum font size are below `2^39` scaled points;
the existing two-million-node allowance remains below this wider envelope.
Literal scanner limits alone are insufficient for saved values because internal
font and box measurements can bypass literal conversion. Selected glue partial
sums are checked, and fraction spacing uses wide intermediates before validating
final dimensions. Values are rejected explicitly rather than clamped.

The integrity check detects accidental corruption; it is not an authentication
signature. A format contains executable TeX definitions and hooks. They run under
the new job's provider capabilities and ordinary execution/resource budgets.

## Stock TeX format interoperability

These native bytes are distinct from a TeX Live `.fmt` file. Stock TeX's dump is
an engine-specific memory image containing a string pool, dynamic memory,
equivalence/hash tables, font data and hyphenation tables. Its loader checks
engine constants, ranges and a closing check word. e-TeX and pdfTeX add their own
state and build-specific layout requirements. The pinned upstream comparison is
[TeX's dump/load implementation](https://github.com/TeX-Live/texlive-source/blob/544286103e6eaf1d161ebd40524a972d20b2b726/texk/web2c/tex.web).

The current native loader rejects stock `.fmt` signatures clearly. A future
importer must name an exact upstream engine/build profile, validate its complete
memory graph and translate every supported meaning, token, font and list node.
Stock images also lack this engine's authored source-provenance graph: an import
must identify that limitation or supply a separately validated source manifest.
Such an importer must remain an explicit adapter with its own conformance cases;
it cannot be inferred by changing a filename extension or replaying a reduced
initialization source.

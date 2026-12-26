# Local document and package matrix

`latech.scripts.check_document_matrix.main` runs a bounded local matrix of representative
LaTeX documents, installed base classes, package examples, native compiler
documents and deliberate rejections. It compiles each case with an explicit
release binary, inspects the actual PDF, and compares the output with a local
reference engine when requested. It never builds a binary, downloads
inputs or starts a scheduled or CI job. The matrix is a bounded compatibility
check, not a complete package ecosystem or journal-template audit.

The [strict Linux replay at `bb2646ee`](#full-replay-after-scaled-font-fixes)
passed all 135 valid cases and confirmed both expected rejections. Three
documented comparison exceptions remain.

## Quick local run

Build the CLI first. Use explicit local paths for the comparison tools.

```sh
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.check_document_matrix.main -- \
  --binary target/release/latech \
  --texlive-root /path/to/texlive \
  --reference-bin /path/to/pdflatex \
  --renderer /path/to/pdftoppm --pdftotext /path/to/pdftotext \
  --case class-article --strict --output target/document-matrix
blood test scripts/src/conformance/verify_document_matrix_tests.blood --engine native
```

`--binary` is required and is never built implicitly. `--reference-bin` selects
the `pdflatex` executable or its containing directory. Without it, reference
cases report `SKIP`. Successful reference jobs also require both
`--renderer` and `--pdftotext`. Expected rejections need neither. The
report records the binary and reference paths, SHA-256 hashes and the reference
version. `--texlive-root` passes an explicit TeX Live root to `build` cases.
Use repeatable `--texmf-tree` options for split installations where fonts or
classes live in an additional indexed tree. `latech build` can reuse its
normal warm format cache. Set `LATECH_CACHE_DIR` to isolate it.

To replay a trusted [Blood snapshot](NATIVE-FORMAT.md) from the same
TeX installation, pass `--format` to the runner with the same TeX trees
used to create it. This option applies only to native `build` jobs.
Native `compile` and reference commands keep their usual arguments.

```sh
blood run latech.scripts.check_document_matrix.main -- \
  --binary target/release/latech --format target/pdflatex.ltf \
  --texlive-root /path/to/texlive --reference-bin /path/to/pdflatex \
  --renderer /path/to/pdftoppm --pdftotext /path/to/pdftotext \
  --case package-needspace --strict --output target/matrix-saved
```

Only the command line can supply a snapshot. Matrix entries cannot override
it. The runner checks the version, payload length and checksum before any
job starts. The CLI validates the saved TeX state when it loads the file.
The report records the resolved snapshot path, size, SHA-256 and exact
per-case commands. The runner checks the snapshot hash again before
writing the report. Omit `--format` for the default build path.

The snapshot retains original source paths, including the path to its
initialization file. A copy of the snapshot alone cannot grant access
to those paths. Run with an account that can traverse the recorded
directories and read the files, or create a fresh snapshot in an accessible
tree. In the Linux replay, a separate unprivileged account could read the
copied snapshot but failed to resolve the original `pdflatex.ini`. The
successful replay used the original account with a temporary home and cache.

The Blood runner uses the PDF package for document structure. It runs
Poppler's `pdftoppm` and `pdftotext` on temporary copies of fixture PDFs
and records both versions. It uses `pdftotext -raw` for local text fragments
and `pdftotext -layout` for page-by-page comparisons with the reference.
These tools run only in the verification script. The
[historical checker](https://github.com/leanderriefel/latech/blob/3f0caf692f1d8b2182a764badd80c23d575f26e9/scripts/check-document-matrix.py)
and its [matching manifest](https://github.com/leanderriefel/latech/blob/3f0caf692f1d8b2182a764badd80c23d575f26e9/conformance/document-matrix.json)
preserve the PyMuPDF baseline. Its text order, page coordinates, pixel
hashes and [link counts](#beamer-link-counts) can differ. The old Windows
timeout path invoked `taskkill.exe /T /F`. The Blood runner owns a process
group and aborts it on timeout. [Native process tests](BLOOD-SCRIPTS.md#native-process-verification)
verified Windows Job Object cleanup on timeout and after normal parent exit.
The Blood self-checks exercise the tracked manifest, filesystem boundaries,
comparison tolerances, summary fields and strict exit behavior without
requiring a TeX installation.

Selection and bounds are explicit:

- `--case <id>` selects exact case IDs and may be repeated.
- `--filter <substring>` filters over case ID, group and description.
- `--limit <count>` bounds the selected cases.
- `--timeout <seconds>` caps every compiler or reference process.
- `--render-dpi <dpi>` selects the raster comparison resolution, default 72.
- `--strict` makes any skipped case return a nonzero status.
- `--quiet` suppresses per-case progress lines while keeping the summary.
- `--output <directory>` receives `report.json`, `summary.txt` and per-case
  PDFs and logs under `cases/<id>/`; work directories are removed after each
  case. The default is `target/document-matrix`.

The command returns 0 when no case fails, 1 when a case fails or `--strict`
rejects a skip, and 2 for a missing or malformed manifest, missing input,
missing explicit tools or an invalid selection. Manifest and input checks run
before any case executes. A filtered or limited report records the manifest
total, selected count and selection options so a subset cannot imply complete
matrix coverage.

## Manifest

`conformance/document-matrix.json` is the tracked manifest, with fixture
sources and a small PNG asset under `conformance/fixtures/document-matrix/`.
It uses schema version 1: `{ "version": 1, "description": "...", "cases": [...] }`.
Paths are repository-relative POSIX paths. Every case names a `.tex` source
directly inside an existing workspace directory; workspaces must not contain
symlinks. Unknown keys, duplicate IDs, invalid regexes, malformed geometry,
reserved runner options and missing inputs are manifest errors.

A case contains:

- `id`: unique identifier using letters, digits, periods, hyphens and
  underscores.
- `group`: coverage group such as `real-document`, `base-class`, `package`,
  `native-document` or `rejection`.
- `profile`: `build` or `compile`. `build` invokes the prebuilt `latech build`
  driver with the selected TeX Live inputs; `compile` invokes the native
  article compiler.
- `path` and `workspace`: the source and its copied job directory.
- `expect`: explicit output expectations. Successful cases require `pages`
  and one or more `text` fragments. They may also declare `geometry`
  (`page_size_pt`, `page_sizes_pt` or `rotations`), exact `links`,
  `bookmarks` and `fonts_embedded` checks, required stdout/stderr `patterns`,
  or an exact output `sha256`. Rejection cases declare `exit: "nonzero"` and
  at least one diagnostic `patterns` entry; exit alone never counts as a
  rejection pass.
- `reference` (optional): `engine: "pdflatex"`, bounded `passes` (1 through
  8, default 2), optional `bibtex`, optional rejection `expect_exit` and
  `patterns`, and optional `ignore` entries mapping a comparison check to a
  written reason.
- Optional `description`, `options`, `timeout` and `skip`. Options are argument
  lists without shell interpretation and cannot override runner-controlled
  output, TeX tree or format flags. `skip` requires a nonempty reason.

## What a result proves

For every successful compilation the runner requires a readable, unrepaired,
unencrypted PDF with at least one page. It then checks the actual page count,
extracted text fragments, requested page geometry and rotations, embedded
fonts, link and bookmark counts, and any pinned SHA-256 output hash. Text
fragments must occur in PDF content order. The runner joins the extracted
pages and collapses whitespace in the text and each fragment to single
spaces. It records the normalized content digest as `content_text_sha256`.
The existing `text_sha256` and page excerpts still describe the layout view.
Native `compile` cases pin exact output hashes because their inputs and
bundled fonts need no external TeX tree. An intentional change in compiler
output requires reviewing and updating that expectation.

Reference cases run `pdflatex -no-shell-escape -interaction=nonstopmode
-halt-on-error` in a separate copied workspace for the declared number of
passes, with optional `bibtex` steps between passes. Reference builds set a
fixed `SOURCE_DATE_EPOCH` and `FORCE_SOURCE_DATE=1` so repeated reference runs
are deterministic. The runner observes the reference PDF with the same rules
and compares page count, page boxes and rotations, normalized page text,
normalized link rectangles and destinations, outline entries, font names and
embedding, and decoded RGB renders at the selected resolution. Comparison
tolerances are small numeric tolerances for page geometry, link rectangles and
destinations.

An `ignore` entry is not silent: the runner still computes and records the
difference, fails when any non-ignored check differs, lists the ignored check
and reason in the case result, summary and reference counts, and treats the
reference result as matched-with-ignored rather than a plain match. The current
manifest uses that mechanism for the [REVTeX text extraction
difference](#revtex-text-extraction) in `document-thermal-ring`. The runner
still compares geometry, fonts, links, bookmarks and rendered pixels.
For `source-color` and `source-xcolor`, the manifest excludes only the
rendered pixels because pdfLaTeX ignores the dvips color and background
specials that the native source backend paints. The runner still compares
text, pages, geometry and fonts.

Statuses are counted explicitly:

| Status | Meaning |
| --- | --- |
| `PASS` | Compilation and every declared check matched; required reference comparison matched or matched with an explicitly ignored difference |
| `REJECTED` | Invalid or obsolete input failed with the declared diagnostic, and a declared reference rejection matched |
| `SKIP` | Manifest skip, unavailable optional reference tool, unavailable PDF inspection tool or missing reference BibTeX tool, with the exact reason |
| `FAIL` | Timeout, log limit, nonzero exit, invalid PDF, missing output, unexpected expectation mismatch or unexpected reference difference |

The report also counts individual reference comparisons (`matched`,
`matched-with-ignored`, `rejected`, `different`, `failed`, `skipped`,
`ignored-checks`) and provides per-group totals. Logs are bounded and process
timeouts stop the owned process group. Reports record the actual output PDF
hash; a document that embeds the job clock, such as the ACM XMP creation date,
can change raw PDF bytes between runs while every checked page, text, geometry,
link, font and render observation stays identical.

## Measured Blood results

The Linux release CLI at `351150fe` ran all 137 cases in isolated workspaces
with TeX Live 2025, pdfTeX 1.40.28, Poppler 26.01.0 and 72 dpi renders.
The initial run used the indexed `texmf-var` and `texmf-dist` trees. It
passed 27 cases, confirmed both rejection contracts and failed 108 cases.
There were no skips. The strict command exited 1.

| Group | Passed | Expected rejection | Failed |
| --- | ---: | ---: | ---: |
| Real documents | 2 | 0 | 13 |
| Base classes | 1 | 0 | 20 |
| Packages | 23 | 0 | 71 |
| Native documents | 1 | 0 | 4 |
| Rejections | 0 | 2 | 0 |

Of the 50 cases that reached the reference engine, 24 matched all checks,
two matched with the documented color exceptions and one confirmed the
expected rejection. The other 23 differed only in rendered pixels. Another
79 cases stopped during native compilation. Six more produced PDFs that
failed their local expectations. Four differed from archived byte hashes,
`package-listings` had extra spaces in the extracted code and
`package-needspace` produced one page instead of two.

A second complete run added an indexed tree with the CM-Super and Latin
Modern fonts through `--texmf-tree`. Only `package-paralist` changed its
failure reason. It found `sfrm1000.pfb`, compiled successfully and differed
from the reference only in its rendered pixels. This raised the number
of reference comparisons to 51 and left all case statuses unchanged.

A focused rerun at `709dba4f` covered the six cases that had stopped at
`\pdfobj` or its expl3 alias. The PGFPlots article, Beamer slides,
standalone TikZ graph and `tcolorbox` stopped during PGF resource setup
with an assignment error after `\global`. Both LaTeX Lab cases reached
`\pdfglyphtounicode` in `tagpdf.sty`. All six still failed during
compilation, before any comparison with the reference.

The cold `package-needspace` job at `275a2a84` and the saved-format
job at `606a1c1a` used identical release binaries. Each produced the
expected two pages in two passes and an identical 27,078-byte PDF
(SHA-256 `2d5e3dd70ed7b94de1bbe907f5d40940e6a1fbd8fa784eb9081e5db837cdd47f`).
The saved format was 27,419,101 bytes with SHA-256
`f6cb800f20b37b946ab240811d4a352247a70bd31be6be8095f1afe74c07bf9d`.
Both runs passed the local expectations and differed from pdfTeX in
rendered pixels on page 1. Both therefore remained strict failures.

The full `606a1c1a` rerun used the saved format for all 131 `build`
commands. The six `compile` commands ran without it. All 137 case statuses
held at 27 passes, two expected rejections and 108 failures, with no skips.
The strict run exited 1. Of the 108 failures, 77 stopped in compilation,
four failed archived PDF byte checks and one failed the listings text
check. The remaining 26 differed only in rendered pixels.

Two more cases reached reference comparison than in the earlier run with
the additional font tree. Alongside `package-needspace`, the two-column
`class-article-options` now produced a PDF that passed all local checks.
Of 53 reference comparisons, 24 matched, two matched with documented
exceptions, one confirmed an expected rejection and 26 differed.

The four PGF cases passed resource setup and stopped at `\pdfcolorstack`.
The LaTeX Lab metadata case reached `\tex_pdfrunninglinkoff:D` and the
table case stopped on unsupported box material. Six jobs advanced from
`\pdflinkmargin` to `\pdfcatalog`, including the research paper and REVTeX
paper.

### Source math

Two further complete runs used the same saved format, TeX trees and
renderer. Each confirmed both expected rejections, skipped no cases and
returned strict exit 1. Every PDF produced by the preceding run remained
byte-identical in the next run.

| CLI revision | Native PDFs | Reference comparisons | Passed | Failed |
| --- | ---: | ---: | ---: | ---: |
| `606a1c1a` | 58 | 53 | 27 | 108 |
| `02c0a585` with inline math | 88 | 77 | 36 | 99 |
| `ea4d9b18` with display math | 91 | 80 | 36 | 99 |

The nine new passes were the `proc` and `minimal` classes and the `url`,
`dcolumn`, `threeparttable`, `xurl`, `cellspace`, `datetime` and `endnotes`
packages. Display math let `source-main`, `package-bm` and `package-upref`
produce one-page PDFs. All three passed the local checks and differed
from pdfTeX only in rendered pixels.

At `ea4d9b18`, 44 jobs failed during compilation, 11 failed local output
checks, 42 differed only in rendered pixels and two (`supertabular` and
`xtab`) differed in both text and pixels. Of 16 cases that previously
stopped at a math shift, 12 produced PDFs and four passed.

Across the full matrix, three jobs still required `\over`
(`source-alignments`, `class-report` and
`package-amsmath`). The `braket` case needed `\mathaccent` and
`chngcntr` needed `\vadjust`.

### Focused checks after pdfTeX regular expression support

The `f02058a2` release reran 11 cases with the same format, including
the four that had stopped while reading a number or dimension. All four
advanced. The `amsproc` class produced a 78,409-byte, one-page PDF in
two passes and differed from pdfTeX only in rendered pixels. The
`IEEEtran` example reached `\vadjust` on line 8.

Both projects that had stopped in `microtype.cfg` passed that point.
`document-lost-sample` reached `\pdfcolorstack` in `xcolor.sty` line 1461.
`document-rain-gauge` stopped at `\MT@protrudechars` on line 12 of
`main.tex`. The microtype driver aliases that command to `\pdfprotrudechars`.

The four earlier PDFs remained byte-identical. The focused run passed
`native-article` and `class-minimal`, failed nine cases and skipped none.
The strict command exited 1.

### Images and table alignment

The Linux release runs at `4f0faa3f` and `578d5908` used the same saved
stock format, TeX Live 2025 trees, pdfTeX 1.40.28 and Poppler 26.01.0.
The new snapshot was 27,418,957 bytes (SHA-256
`9aab929b2e3f1775f6824378f273ad1ad977d03602382c28ecac542eaf911682`).
All 131 native `build` jobs used it. The six `compile` jobs ran without it.

| Release CLI and manifest | PDFs | Pages | Reference comparisons | Passed | Expected rejections | Failed | Skipped |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `4f0faa3f` | 132 | 186 | 119 | 47 | 2 | 88 | 0 |
| `578d5908` with the original 84-link check | 135 | 193 | 121 | 48 | 2 | 87 | 0 |
| `578d5908` with the corrected 104-link check | 135 | 193 | 122 | 48 | 2 | 87 | 0 |

All three strict runs exited 1. In the last run, **all 135 valid cases
compiled**. Of the 87 failures, nine missed expected text, four differed
from pinned PDF hashes, 68 differed only in rendered pixels, five differed
in text and pixels and the REVTeX paper differed in links and pixels.
Of 122 reference comparisons, 45 matched every check, two matched with
documented exceptions, one confirmed an expected rejection and 74 differed.

At `4f0faa3f`, 11 cases moved from failure to pass since `ea4d9b18`.
They were the standalone TikZ example and the `booktabs-siunitx`,
`longtable`, `color`, `hhline`, `rotating`, `colortbl`, `tocloft`,
`arydshln`, `dashrule` and `adjustbox` package cases. Three jobs still
failed to compile. All three produced PDFs at `578d5908`. All 47 previous
passes held. Of the earlier 132 PDFs, 129 remained byte-identical.
Only dates and identifiers changed in the ACM and two LaTeX Lab PDFs.

- **Numeric table.** `package-booktabs-siunitx-ls` passed. The one-page
  table with an `S` column matched pdfLaTeX in extracted text and rendered
  pixels at 72 and 144 dpi.
- **Image inclusion.** `package-graphicx` failed only the pixel comparison.
  Each engine placed the same 16 × 8 RGB image twice, once rotated.
  All four extracted images matched the original RGB samples. The 21
  differing pixels at 72 dpi were in the text above the images, in rows
  151–156 counting from zero. The first image began in row 167.
- **Beamer.** `document-charging-slides` produced five pages in two passes.
  With the [link count corrected](#beamer-link-counts), the only failing
  comparison was rendered pixels. At 72 dpi the differences by page were
  0, 0, 13, 28 and 53 pixels. All five pages had byte-identical
  `pdftotext -layout` output.

### Beamer link counts

The Blood runner counts every `/Subtype /Link` annotation. The
[pinned pdfLaTeX deck](showcase/charging-slides/pdflatex.pdf), a fresh
two-pass pdfLaTeX run and the native deck each contained **104** links
(20, 20, 20, 22 and 22 by page). PyMuPDF 1.28.0's `Page.get_links()`,
used by the historical Python check, reported **84** on the same files.
It omitted four `/Named` navigation actions on each page, one each for
`/GoToPage`, `/GoBack`, `/Find` and `/GoForward`. The manifest now expects
104. The archived Python manifest expected 84.

The 82 `/GoTo`, 20 `/Named` and two `/URI` actions matched in page order,
rectangles, action kinds, names, targets and resolved destinations.
Pages 4 and 5 each contain a jump to `charging<2>` and a link to the
[PGF package](https://ctan.org/pkg/pgf).

**PDF dictionary difference.** On pages 4 and 5 the two native URI
action dictionaries omit the optional `/Type /Action` entry present in
both pdfLaTeX references. The comparator checks the bounds, action kind
and target. It does not check this key.

### Native article hash verification

The full runs above predate the `native-hello` hash correction. Commit
`b30b8c6d` changed “native Rust article profile” to “native Blood article
profile” in [hello.tex](../examples/hello.tex). In separate clean directories,
the [preserved Linux release](RELEASES.md#platform-verification-status)
(SHA-256 `180081c820d28eba798f169f7342c1f6a0d4682cda95104c3b37a4daab4f701d`)
and the Blood release CLI at `578d5908` each ran
`latech compile hello.tex -o latech.pdf` on both revisions of the source.
Both produced the original pinned PDF on the `3f0caf69` input. Both produced
the same 26,657-byte PDF on the updated input, with SHA-256
`c153e8c838fef8a653331f6ed7d8a7ccf8eafbc5cd55dcd3384a58e86b8e5f98`.
It has one 612 × 792 pt page, embedded Libertinus Serif and both expected
text fragments.

The preserved release reproduced all five original hashes on the archived
inputs. After updating only the hello hash, a strict rerun of the five
`native-document` cases at `578d5908` passed `native-hello` and
`native-article` and exited 1. The unchanged hashes for `native-project`,
`native-kernel` and `native-mathematics` still failed. In each PDF only
the first page's content stream differed, starting at a numbered heading.

### Text extraction audit

At `578d5908` the local fragment check missed 11 fragments across nine
cases using Poppler 26.01.0 with `-layout`. All 11 were also missing from
the corresponding fresh two-pass pdfLaTeX extractions. For instance, the
`array` table placed the adjacent column's `17` between two lines of one
description. The IEEEtran equation appeared as `a=b+c` in both PDFs.

With `pdftotext -raw`, all 434 expected fragments matched across 135
native PDFs. All 423 matched across 130 pdfLaTeX PDFs, including those
nine fresh references. PyMuPDF 1.28.0's `Page.get_text()` from the archived
verification method passed the same checks after whitespace normalization.
The switch to content order kept every fragment and every comparison of
normalized page layouts intact.

Two strict replays selected the same 15 cases with the same format, tools
and manifest. At `578d5908` every layout digest and RGB hash matched its
original observation. All nine cases now reached reference comparison.
`array`, `tabularx`, `makecell` and `tabulary` passed. The other five
differed only in rendered pixels.

At `52b82814`, `supertabular` and `xtab` also matched, bringing the subset
to six passes. The ACM paper, source alignments and `amsmath` matched
in text and still differed in pixels. Both runs exited 1. In the second
run, eight cases differed only in pixels and the REVTeX paper differed
in links and pixels with its documented text exception.

### Full replay after the font and article fixes

The Linux release CLI at `736b5885` (source tree `07c5704e`) and the
`cc88bb9d` verifier ran all 137 cases with the [same saved format and
reference tools](#images-and-table-alignment). **58 passed, two rejected
input as expected, 77 failed and none were skipped.** Strict mode exited 1.
All 135 valid cases compiled to 193 pages. All 434 expected text fragments
matched, and all five native article PDFs matched the preserved release
byte for byte on the current inputs.

All 48 earlier passes held. Ten more cases passed since the 104-link
`578d5908` run. Four tables passed after correcting [fragment extraction](#text-extraction-audit).
The `supertabular` and `xtab` cases now kept rows 38 and 33 respectively
on page 1. The updated [hello hash](#native-article-hash-verification)
accounted for one pass. Shaping adjacent runs with the same resolved style
together restored the original hashes for `native-project`, `native-kernel`
and `native-mathematics`.

Of 131 reference checks, 51 matched every comparison, two matched with
documented exceptions, one confirmed an expected rejection and 77 differed.
All 130 reference PDFs matched the earlier 121 and the nine independently
generated references byte for byte. At 72 dpi, 81 of the same 177 pages
matched in RGB, up from 77. Four of the nine newly compared pages matched,
bringing the total to **85 of 186**. Only the two multipage tables changed
their native RGB output.

The ACM paper, source alignments and `amsmath` now matched in extracted
text. All three still differed in pixels. **76 failures involved only
pixels.** The remaining case, `document-thermal-ring`, differed in pixels
and in two links to equation 5 on page 1. All 11 link rectangles matched.
The two destination x coordinates were 383.380 versus 383.657 PDF points,
outside the 0.25-point tolerance. This run predates the ordinary math
pair kerning fix at `11b35261`.

### Full replay after PDF text positioning

The Linux release CLI at `0dcda905` (source tree `e548b5db`) passed **130
of 137 cases**. Two inputs were rejected as expected, five failed and none
were skipped. Strict mode exited 1. This run used the same `cc88bb9d`
verifier, manifest, [saved format and tools](#images-and-table-alignment)
as `736b5885`. It retained all 58 earlier passes and added 72.

All 135 valid cases compiled to 193 pages. All 434 expected text fragments
matched and all five native article PDFs matched their pinned bytes.
Of 131 reference checks, 123 matched every comparison, two matched with
the existing color exceptions, one confirmed a rejection and five differed
only in rendered pixels. All 130 reference PDFs were byte-identical to the
previous run.

At 72 dpi, **175 of 186 pages** matched in RGB, up from 85. Independent
renders confirmed all 90 new matches and no losses. Five of the 11 differing
pages came from the existing `source-color` and `source-xcolor` exceptions.
The other six pages account for all five failures.

| Case | Page | Differing pixels at 72 dpi | Differing pixels at 144 dpi |
| --- | --- | ---: | ---: |
| `document-rain-gauge` | 1, 2 | 246, 117 | 876, 731 |
| `document-thermal-ring` | 1 | 30 | 210 |
| `document-lost-sample` | 1 | 117 | 848 |
| `source-book` | 7 | 53 | 155 |
| `package-titlesec` | 1 | 52 | 95 |

Two experiments on copies of the generated PDFs isolated these differences.
The counts above use the original files. The 144 dpi column comes from
rendering the affected pages again.

- Changing one CMBX12 width per PDF fixed the REVTeX title (`s`, 443.8 to
  443.7), the book heading (`v`, 593.8 to 593.7) and the styled heading
  (`y`, 593.8 to 593.7). The reference width of `s` was 443.8 in the book,
  so the correction depends on the font instance.
- Grouping the horizontally scaled glyphs into `TJ` runs with the reference
  spacing fixed both rain-gauge pages. The font, size, scale, starting
  position and glyph codes stayed the same. In the ACM paper, grouping
  reduced the differences to 38 pixels at 72 dpi and 88 at 144 dpi.
  Correcting 11 CMR7 widths from 569.4 to 569.5 as well brought both
  counts to zero. Changing those widths alone left both counts unchanged.

All 11 REVTeX link rectangles and destinations now matched exactly. Both
links to equation 5 landed at (383.657, 187.663) PDF points. The existing
text exception still applied. Six CMEX10 glyphs extracted differently,
including delimiters and accents. The
[four gallery projects](BLOOD-SCRIPTS.md#gallery-reference-verification)
also ran in fresh workspaces at 144 dpi.

### Full replay after scaled font fixes

The Linux release CLI at `bb2646ee` completed all 137 cases in strict mode
with exit 0. **135 passed, two rejected input as expected, none failed and
none were skipped.** All 15 real documents, 21 class cases, 94 package
cases and five native documents passed. The compiler produced 193 pages,
matched all 434 expected text fragments and preserved all five pinned
native article PDFs byte for byte.

All three releases used the same `cc88bb9d` verifier, manifest,
[saved format and reference tools](#images-and-table-alignment).
The 130 reference PDFs were byte-identical across the three runs.

| Release CLI | Passed | Expected rejections | Failed | Skipped | Exact RGB pages at 72 dpi |
| --- | ---: | ---: | ---: | ---: | ---: |
| `736b5885` | 58 | 2 | 77 | 0 | 85 / 186 |
| `0dcda905` | 130 | 2 | 5 | 0 | 175 / 186 |
| `bb2646ee` | 135 | 2 | 0 | 0 | 181 / 186 |

Every earlier pass and RGB match held. Of 131 reference checks, 127
matched every comparison, three matched with [existing exceptions](#what-a-result-proves)
and one confirmed a rejection. Independent renders found differences
only on the three `source-color` pages and the first two `source-xcolor`
pages. Latech paints the dvips color specials that pdfLaTeX ignores.
Independent text extraction matched 129 of 130 reference PDFs in both
content order and normalized page layout. The [REVTeX text
exception](#revtex-text-extraction) remained. All 11 links and the renders
of both pages matched.

The width and text-run fixes at `9c43491c` resolved the five
[previous failures](#full-replay-after-pdf-text-positioning). The generated
PDFs matched pdfLaTeX on all 19 pages at both 72 and 144 dpi. The six
previously differing pages also matched the earlier diagnostic copies.
The three CMBX12 and 11 CMR7 widths matched the reference. The rain-gauge
paper used 26 and 18 horizontally scaled text runs on its two pages.
The ACM paper used 39. All of their starting positions matched pdfLaTeX.
The [fresh gallery run](BLOOD-SCRIPTS.md#gallery-reference-verification)
matched all nine pages at both resolutions.

The tested source tree was `c363d443552b813981c56b75125fb819f418f5e2`.
The SHA-256 of the release CLI was
`c8d1f00e378478e7ef86166b132fd3ab0d724a13c5b642c6a14704351a430006`.

### REVTeX text extraction

The [thermal ring article](../examples/thermal-ring/main.tex) loads neither
`cmap` nor `mmap`. pdfLaTeX generates the `TeX-cmex10-builtin-0`
`/ToUnicode` map, which omits five slots used in the article. For hexadecimal
slots `10`, `11`, `14` and `15`, Poppler extracts control characters from the
reference where Latech supplies `(`, `)`, `[` and `]`. Slot `62` occurs twice.
Poppler extracts `b` from the reference and a combining circumflex (U+0302)
from Latech.

In the [article's diagram](SOURCE-PDF.md#build-a-journal-article), Latech
uses seven empty `/ActualText` spans to keep 12 `LCIRCLE10` picture glyphs
out of extracted text. Poppler reads the reference glyphs as punctuation
and letters.

On a diagnostic copy, removing the five mappings and seven spans made
the output of `pdftotext -raw` byte-identical to the reference. Matching
`-layout` also required the reference `/Ascent` and `/Descent` values
for both fonts. Both pages still matched at 72 and 144 dpi, with unchanged
geometry and links. Latech keeps its mappings and spans so readers can
copy the math without picking up stray characters from the diagram.

## Current coverage and limits

The tracked manifest contains 137 cases:

- 15 real documents from `examples/`: a multi-file research article, microtype
  note, REVTeX paper, Elsevier preprint, ACM paper, PGFPlots article, Beamer
  deck, standalone TikZ graph, source-latex main, footnotes, alignments, 13-page
  book, itemize, dvips color and dvips xcolor examples.
- 21 class cases: the ten installed base classes `article`, `report`, `book`,
  `letter`, `proc`, `minimal`, `slides`, `ltxdoc`, `ltxguide` and `ltnews`,
  `amsart`, `amsbook` and `amsproc` AMS class cases covering article, book and
  proceedings layouts with titles, abstracts, sections and theorems, an
  `article` option case using 11-point two-column letter layout, extended-size
  `extarticle` and `extreport` cases, KOMA-Script `scrartcl`, `memoir`, the
  cropped `standalone` class, `IEEEtran` and `llncs` lecture-notes layout.
- 93 package families (94 cases): AMS math and symbols, `acronym`, `adjustbox`,
  `afterpage`, `alltt`, `amsthm`, `appendix`, `array`, `arydshln`, Babel English,
  `blindtext`, `bm`, Booktabs with `siunitx` in `lr` and `S` columns, `braket`,
  `calc`, `caption`, `cellspace`, `chngcntr`, `cite`, `cleveref`, `color`,
  `colortbl`, `comment`, `csquotes`, `dashrule`, `datetime`, `dcolumn`, `doi`,
  `emptypage`, `endnotes`, `enumerate`, `enumitem`, `epigraph`, `etoolbox`,
  `fancybox`, `fancyhdr`, `fancyvrb`, `fix-cm`, `flafter`, `float`, `footmisc`,
  `framed`, `geometry`, `graphicx`, `hhline`, `hyperref`, `ifthen`, `ifthenx`,
  `indentfirst`, LaTeX lab metadata and table modules, `lastpage`, `lipsum`,
  `listings`, `longtable`, `lscape`, `makecell`, `mdframed`, `multicol`,
  `multirow`, `natbib`, `needspace`, `paralist`, `parskip`, `ragged2e`,
  `rotating`, `setspace`, `shortvrb`, `subcaption`, `subfig`, `supertabular`,
  `tabularx`, `tabulary`, `tcolorbox`, `textcase`, `theorem`, `threeparttable`,
  `titlesec`, `titletoc`, `titling`, `tocbibind`, `tocloft`, `trig`, `upref`,
  `url`, `varioref`, `verbatim`, `wrapfig`, `xcolor`, `xspace`, `xstring`,
  `xtab` and `xurl`.
- 5 native compiler documents covering a hello document, the two-page article
  profile, a multi-file project, a custom class with local packages and
  mathematics.
- 2 rejection cases: an undefined native command and the obsolete `amstex`
  package rejected by both drivers.

Each case runs in an isolated copy of its workspace and takes seconds on a
warm format cache. Missing catalog or input files fail before execution, and
an unexpected PDF, text, geometry, link, outline, font, render or hash
difference fails the run with recorded artifacts for inspection.

This matrix does not establish complete LaTeX or package compatibility.
`source2edoc` is not in the matrix because the local TeX Live tree lacks the
`lmodern.sty` package that its `l3doc` base requires, so neither engine can run
a reference case here. Full upstream transcript adapters, TRIP/e-TRIP, complete
package-family coverage including Cyrillic/encoding jobs that need locally
generated metrics, arbitrary class options, complex multi-pass bibliographies
and cross-platform runs remain separate work in the conformance suite and
tracker. Do not update expected
hashes or add ignore reasons to make a run green without reviewing the actual
PDF difference.

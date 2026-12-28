# Pinned upstream conformance inputs

The native Blood compiler runs independently of these repositories. They supply
test inputs, expected results and protocol documentation. Fetching does not
execute their build scripts or GitHub Actions.

Run these commands locally from the repository root:

```powershell
blood run latech.scripts.conformance_corpus.main -- fetch
blood run latech.scripts.conformance_corpus.main -- verify
blood run latech.scripts.conformance_corpus.main -- catalog
blood run latech.scripts.conformance.main -- --suite upstream
```

Only `fetch` accesses the network. Normal compiler and conformance runs are
offline. The optional reference-engine flag in the runner explicitly enables an
installed external oracle; it never supplies native compiler output.

`upstreams.lock.json` records full commits and exact primary repository URLs.
`upstream.json` records source and baseline SHA-256 values, revisions, licenses,
configuration-file identities and selected pdfTeX baselines. The ignored cache is
`target/conformance/upstream/<id>`. Sparse checkout is configured before the first
checkout; TeX Live's unrelated source trees are not materialized. Root licenses,
configuration and ancestor files remain available. Local edits, other remotes or
other commits cause an explicit refusal. The fetcher never resets or cleans a
checkout. It records every owned Git PID and bounds command time and log size.

The [reviewed adapter plans](../scripts/upstream-plans.json) pin the normalized
lock digest, the allowed test paths, required runtime file patterns, pass
counts and per-test options. Each suite's `trees` entries are zero-based
indices into the top-level `trees` list. Review the plan when changing the
lock. The catalog generator discovers inputs from the selected checkouts and
computes all metadata and hashes from those files. It writes CRLF line endings
to `upstream.json`. Git preserves those bytes on every platform. To inspect
one upstream without changing the checked-in catalog, use
`--upstream latex2e --output target/latex2e.json`.
Allow for shared runtime inputs from the other pinned checkouts.

LaTeX2e, LaTeX3 and l3build use the LPPL and individual source notices. TeX Live
contains several licenses: preserve the Knuth/e-TeX files unchanged, their own
notices, the pdfTeX GPL and permissive/public-domain test script notices. Cached
notice files and their hashes appear in the catalog. Do not replace these notices
with the native project's license or edit upstream expected results to hide gaps.

Every discovered `.lvt` or `.pvt` input has an inventory entry. `.lvt` uses the
engine-specific `.pdftex.tlg` baseline when present, otherwise `.tlg`. `.pvt`
similarly uses `.pdftex.tpf` or `.tpf`. A `.lve` is an expectation-generating input,
not a separate ordinary case. Lua configuration metadata is preserved without
executing it: configurations, dependencies, helper roots, exclusions, multiple
runs and normalization must be implemented by the corresponding execution
adapter. Discovery alone does not establish that a test ran or passed.

## Reviewed adapters

The catalog has 963 reviewed adapters and 998 entries awaiting adapters.

[Batch 31 and its replay commands](../docs/CONFORMANCE.md#replay-the-35-cases-in-batch-31)
cover 32 LaTeX2e cases at `04688cfa` and three LaTeX3 cases at `519a404a`.
The existing pinned trees supply all 35 jobs. The batch adds 22 hook
cases, six class tests, three AMSMath spacing tests, the tools case
`github-0106` and the drawing tests `m3draw003`, `m3draw004` and `m3draw007`.
All 46 normalized log pairs matched between engines, and the 35 final
logs matched the original baselines. All 23 final and 15 intermediate
`.aux` pairs matched, including the two external files that `github-0106`
creates with `filecontents`.

[Batch 30 and its replay commands](../docs/CONFORMANCE.md#replay-the-23-cases-in-batch-30)
cover 23 LaTeX2e cases at `04688cfa`. All 48 normalized log pairs matched
between engines. The 23 final logs matched the complete pinned baselines.
The replay also checked 21 final and 22 intermediate pairs of `.aux` files.

The new jobs use the existing pinned trees for xparse, graphics, AMSMath
and tools. Six cases also use installed packages. Their plans pin the
following files by path and SHA-256 under `--texmf-root`. The repository
does not redistribute these files.

| Cases | Installed file under `tex/latex/` | Version | License |
| --- | --- | --- | --- |
| `github-0360` | `etoolbox/etoolbox.sty` | 2.5m | LPPL 1.3c or later |
| Both firstaid cases | `cleveref/cleveref.sty` | 0.21.4 | LPPL 1.2 or later |
| All three footnote cases | `footmisc/footmisc.sty` | 7.0b | LPPL 1.3c or later |
| Footnote `footmisc-005` | `bigfoot/perpage.sty` | 2.0 | GPL v2 (bigfoot) |
| `footmisc-007-rollback` | `footmisc/footmisc-2011-06-06.sty` | 5.5b | LPPL 1.3c or later |

[Batch 29 and its replay commands](../docs/CONFORMANCE.md#replay-the-25-cases-in-batch-29)
cover 17 one-pass LaTeX3 and eight two-pass LaTeX2e cases. All 33 log
pairs matched the original baselines, and all 17 generated `.aux` pairs
matched. Nine LaTeX3 cases use the pinned `pdflatex.ini`. The three
`l3draw` cases use the package's own DocStrip driver and sources. The
eight LaTeX2e cases enable `tracing_online` in the reviewed plan so both
engines include box diagnostics on the terminal as well as in the log.

[Batch 28 and its replay commands](../docs/CONFORMANCE.md#replay-the-20-footmisc-cases-in-batch-28)
cover ten single-column and ten two-column LaTeX2e cases for footnote and
float placement. Both passes must match the complete pinned log.

These 20 jobs use the installed `tex/latex/footmisc/footmisc.sty` from
`--texmf-root` (v7.0b, 2025-05-09, LPPL 1.3c or later). The suite's
`texmf_packages` list pins the relative path and SHA-256 digest. The runner
checks the file before setup and verifies the copy in each engine's job
directory. A missing file produces `SKIP` and a different digest produces
`FAIL`. Both stop a strict run from passing. Other jobs keep their original
package sets. The repository does not redistribute the installed file.

[Batch 27 and its replay commands](../docs/CONFORMANCE.md#replay-the-19-cases-in-batch-27)
cover 11 LaTeX2e release rollbacks, two other base cases, three hook cases
and three LaTeX3 regular expression cases. The rollback jobs stage the
pinned `latex2e/support/glyphtounicode.tex` beside each test input. The
format runner preserves inline TeX messages before passing the transcript
to the unchanged l3build normalizer.

TRIP and e-TRIP are separate multi-stage protocol entries. They require special
font PL/TFM roundtrips, initialization and format restoration, deliberate-error
transcripts, generated-file checks and DVItype comparison using documented
normalization. Compiling `trip.tex` once and checking an exit code is not a TRIP
pass. The original scripts, manuals, configuration and master outputs are retained.

The pdfTeX `expanded` entry has an adapter for its complete pinned transcript;
missing diagnostic or execution features remain failures or unsupported results.
The l3build `testfiles-plain/plain-pdftex.lvt` entry has a reviewed `config-plain`
adapter. Opt in with `--reference --texmf-root <local texmf-dist>` and optionally
`--reference-bin <local TeX bin>`. It uses unchanged pinned docstrip input and
configuration support, real plain-format initialization and the actual pinned
upstream log normalizer. Both native and live pdfTeX transcripts must match the
original complete `.tlg`; recorded intentional-diagnostic exits are required.
Runtime/support hashes protect the code executed by the adapter. Installed plain,
hyphenation, docstrip and font-metric inputs are identified in its report. This
bounded source/log contract does not claim general l3build or PDF compatibility.

The unchanged LaTeX3 `l3kernel/testfiles-plain/m3plain002.lvt` also uses
`l3build-plain` with the same opt-in flags. Its catalog records the pinned
DocStrip, kernel, regression support, Unicode, and normalizer file sets. Both
engines must report the single group-loading error, continue past `TIMO`, exit
1, and match the complete original `.tlg`. See the
[local replay command](../docs/CONFORMANCE.md#pinned-upstream-inputs).

The `l3build-latex3-format` adapter uses the pinned LaTeX3 vendor kernel and
fresh DocStrip extraction for one-pass DVI or PDF source replay. The catalog
records the original tests, pdfTeX baselines, initialization files,
regression support, Unicode data and licenses. Diagnostic cases require
matching nonzero exits and complete recovered-error transcripts. Other
cases require exit zero. Every transcript must match the full original
normalized log. Of the 169 kernel tests, 166 use DVI mode and three use
PDF mode (`m3box001`, `m3pdf001` and `m3text003`).

Earlier additions include five macro cases with evaluated native typesetting
and reviewed diagnostic exits. The `m3keys008` and `m3show002` cases run
without typesetting or managed outputs. Of 32 further diagnostic cases, 31
run without typesetting, `m3skip005` uses evaluated typesetting, and all 32 match
complete recovered-error baselines under the reviewed `max_print_line=9999`
environment without managed outputs. The non-typeset `m3fp-functions001`
case covers user-defined floating-point functions and variables, exits zero,
grants no managed outputs, and matches its complete original 30-line normalized
`.tlg`. [Batch 26](../docs/CONFORMANCE.md#replay-the-15-latex3-kernel-cases-in-batch-26)
adds 15 one-pass cases for floating-point arithmetic, color conversion, keys,
messages, random numbers, variable inspection and formatting. Three require
exit zero and 12 require intentional diagnostics. Only `m3show003` uses
native typesetting. None grants permission to replace generated files.

The reviewed LaTeX2e base cases use their pinned kernel, firstaid, expl3,
Unicode, and validation support. The `l3build-latex2e-base` adapter verifies
and extracts one runtime for cases with identical inputs in a run. It stages
the base `checksuppfiles` support set without `regression-test.cfg` and uses
base, AMSFonts `cmextra`, and `jknappen/ec` metrics from the supplied TeX
installation. It builds fresh native and reference formats from that runtime.
Each engine runs two passes per case and must match the complete original
baseline; reviewed diagnostic cases require nonzero exits and others zero.
Cases reviewed for layout use native `--typeset` replay. A case that requires
persistent native outputs receives permission to replace only its declared
generated package, class, input, or `.aux` files. The newest 38 base cases
review `compare_final_pass`: both engines still execute both passes and check
frames, exit modes and case-local managed outputs, then require the final
normalized transcript to match the complete `.tlg` after the first pass
creates its auxiliary or generated files. The newest 17 add UTF-8/inputenc
decoding and rollback, `\DeclareUppercaseMapping`, `\listfiles`, `\nofiles`,
and a Unicode `föö.tex` `filecontents` case: 14 use PDF output mode, 15 grant
case-local managed outputs, and `github-0415` compares only the final pass.
A further 17 base cases add `github-0049`, `github-0049b`, `github-0060`,
`github-0593`, `github-0687`, `github-0710`, `github-1028`, `github-1756`,
`sockets-001`, `sockets-002`, `tlb-rollback-003`, `tlb0150`, `tlb0320`,
`tlb1519`, `tlb1647`, `tlb4023`, and `tnfss7`: 13 use evaluated typesetting,
seven recover intentional diagnostic exits, two initialize in PDF output mode,
and 15 grant case-local managed outputs, including generated `mypkg.sty`,
`testpackage.sty`, and five `testpkg-rb003` styles; `sockets-001` and
`sockets-002` grant no managed output. A further 26 base cases add 17
DVI-mode cases (`tlb-latexrelease-rollback-003-often`, `tlb0027a`,
`tlb0027b`, `tlb0057`, `tlb0057-2015`, `tlb0152`, `tlb0427`, `tlb0574`,
`tlb1352`, `tlb1503`, `tlb1903`, `vlatex02`, `vlatex03-2015`,
`vlatex06-2015`, `vtl2e02`, `vtl2e03-2015`, `vtl2e06`) and nine PDF-mode
cases (`aliasctr-test-base`, `aliasctr-test-resets`, `github-0408`,
`github-0825`, `github-1638`, `properties-001`, `properties-002-multiply`,
`sx172785`, `tlb1378`): 24 use evaluated typesetting, eight recover
intentional diagnostic exits, 23 compare the final pass, and all 26 grant
case-local managed outputs, including five `package-test*.sty` files from
`github-0408`. The newest 10 base cases add generated-file and include
fixtures (`github-0022`, `github-0022b`, `github-0052`, `github-0238`,
`github-0256`, `github-0864`, `github-0864a`, `tlb2140`, `vlatex05`, and
`vtl2e05`): five use evaluated typesetting, three recover intentional
diagnostic exits, one initializes in PDF output mode, nine compare the final
pass, and all ten grant case-local managed outputs for their generated
`.sty`, `.tex`, `.vrb`, `.xxx`, `.toc`, `.lof`, and `.aux` files.
See the exact cases and local opt-in commands in
[CONFORMANCE.md](../docs/CONFORMANCE.md#pinned-upstream-inputs).

The `l3build-latex2e-1run`, `l3build-latex2e-lthooks`,
`l3build-latex2e-ltcmd`, and `l3build-latex2e-lttemplates` adapters replay 108
reviewed one-pass cases from the pinned `config-1run.lua`,
`config-lthooks.lua`, `config-ltcmd.lua`, and `config-lttemplates.lua` base
configurations. The `l3build-latex2e-lthooks2` adapter adds 13 reviewed
two-pass cases from `config-lthooks2.lua` and its helper tree. Each catalog
entry records its exact `base/build.lua + build-config.lua + config`
combination, run count, and nested or support-directory file set. The base,
lthooks, and lthooks2 profiles stage the declared `checksuppfiles` support,
including `test2e.tex` without `regression-test.cfg`, so cases using
`regression-test.tex` retain the upstream l3build header. Both engines must
complete every declared pass and match the complete original normalized
`.tlg`. Reviewed diagnostic cases require nonzero exits. The 60 cases using
native `--typeset` include 35 in lthooks, nine in ltcmd, seven in lttemplates
and nine in lthooks2. An earlier group of 19 added diagnostic transcripts
with complete recovered-error baselines under the reviewed
`max_print_line=9999` environment: six in lthooks, seven in ltcmd and six in
lttemplates; all grant only their own `.aux` files except `github-2139`,
`ltcmd008`, `ltcmdhooks-003`, `ltcmdhooks-011` and `lthooks-023`, which grant
no managed output. Eleven further PDF-mode lthooks cases add `filehook-003`,
`github-0387`, `ltcmdhooks-005`, `ltcmdhooks-005a`, `lthooks-008`,
`lthooks-010`, `lthooks-013`, `lthooks-020`, `lthooks-021`, `shipout-002`,
and `shipout-005`: five use evaluated typesetting, `ltcmdhooks-005`,
`ltcmdhooks-005a`, and `lthooks-010` recover intentional diagnostics, and each
grants only its own `.aux` file. Five further PDF-mode lthooks2 cases add
`ltpara-003`, `shipout2-006`, `shipout2-010`, `shipout2-014`, and
`shipout2-016`: all five use evaluated typesetting with case-local `.aux`
grants, `shipout2-016` recovers an intentional diagnostic exit, and
`shipout2-006`, `shipout2-010`, and `shipout2-014` compare the final pass
after creating their auxiliary files.
Three more base configurations add four `config-doc.lua` cases with the pinned
tools package, 16 `config-legacy.lua` cases with the pinned cyrillic package,
and three `config-search.lua` cases with the declared base support set. The
newest `github-0621` search case reviews final-pass comparison for its
generated `.aux` file. The newest seven legacy cases add `github-0484`,
`github-0723`, `github-0762`, `tl2e7`, `tlb-textcomp-001`,
`tlb-textcomp-002`, and `utf8-test-002`; six use evaluated typesetting, two
recover intentional diagnostics, four use PDF output mode, and six grant only
their own `.aux` file. The
`l3build-latex2e-firstaid` adapter replays three two-pass firstaid cases with
the declared pinned amsmath and tools dependencies. The two cleveref cases
use PDF mode and compare the final pass after writing labels. The
`l3build-latex2e-cyrillic` adapter adds one reviewed two-pass case from the
pinned cyrillic configuration with its generated DocStrip files. Other
configurations remain inventory-only.

Twelve `l3build-latex2e-latex-lab` profiles cover the default
`required/latex-lab` configuration and `config-footnote.lua`,
`config-math.lua`, `config-block.lua`, `config-sec.lua`,
`config-table-pdftex.lua`, `config-float.lua`, `config-bib.lua`,
`config-minipage.lua`, `config-toc.lua`, `config-OR.lua`, and
`config-firstaid.lua`. They extract the pinned latex-lab, amsmath, tools, and
graphics DocStrip packages, stage the base `checksuppfiles` set with
`supp-pdf.mkii` and the pinned tagpdf, pdfmanagement, and mwe trees, and
include the math, bib, and toc test support directories. These twelve profiles
cover 106 cases. Of those, 103 grant case-local outputs, 103 use evaluated
typesetting, 70 compare only the final pass, 99 select PDF output mode and
ten require diagnostic exits. The two additional xparse profiles bring the
latex-lab total to 108 cases.

PDF-mode jobs stage the pinned `pdftexconfig.tex` and add the supplied
`public/pdftex` metric directory. Both engines load the PDF configuration
and kernel with `max_print_line=9999`. The native engine also uses
`--pdftex-compat`. Earlier PDF-mode cases with evaluated typesetting include
`new-or-001` (diagnostic exit, no managed output), `footmisc-twocol-floats-000`
(own `.aux`, every pass matches), `footnote-patches-failed` (diagnostic exit,
final-pass comparison), `tagging-762` and `tagging-809` (final-pass comparison
after matching an `.aux`), `blocks-key-handling` (diagnostic exit with its
`.aux`), and `blocks-verbatim-03` (final-pass comparison after the first pass
creates its `.aux`). The newest 19 add 18 evaluated-typesetting footnote
transcripts and one minipage transcript; 18 grant their own `.aux` files,
12 use final-pass comparison, and `footmisc-symbols-001` and
`footmisc-symbols-002` review intentional diagnostic exits. The newest four
PDF-mode cases add three output-routine profile transcripts
(`footmisc-005-tagging-off`, `footmisc-005`, and `tagging-001`) and one
firstaid profile transcript (`test-amsthm-835`); all four use evaluated
typesetting, final-pass comparison, and their own `.aux` grants. Other
latex-lab configurations remain inventory-only.

The `l3build-latex2e-amsmath` adapter uses the same transcript and exit-mode
checks under AMSMath's default pdfTeX configuration. Its catalog records the
pinned bundle sources, configuration, and license notice. Both engines use
package files extracted from those sources. The setup record lists their
hashes. The newest seven reviewed cases declare `compare_final_pass` for
auxiliary-dependent logs: both engines execute both passes and check frames and
exit modes, then compare the final normalized transcript with the complete
original `.tlg`, matching l3build's final-run comparison after pass one creates
the case's `.aux` file. Four further cases use evaluated typesetting and their
own `.aux` files: `github-1289` in PDF output mode, `github-amsmath-0049` and
`github-amsmath-0049b` in DVI mode, and `github-amsmath-1815` with
final-pass comparison after its first pass adds a label rerun warning.

The `l3build-latex2e-tools` adapter extracts the pinned tools DocStrip drivers
and installs their declared generated package and support files, then replays
56 reviewed cases in three passes each with the repository support set and
`required/tools/testfiles/support`. The `github-1682` job also extracts
`amstext` from the pinned AMSMath sources for use with `calc`.
The `l3build-latex2e-graphics` adapter
extracts both pinned graphics DocStrip drivers, including `mathcolor.ltx` and
the driver definitions, stages `required/graphics/testfiles/support`, and
replays 19 reviewed two-pass cases, including `github-0178` with evaluated
typesetting, an intentional diagnostic exit and its own `.aux` grant. Both use
the base `checksuppfiles` support
and supplied metrics; complete normalized `.tlg` frames, diagnostic exit modes,
typeset replay and case-local managed outputs are checked as for the base
suite. The newest tools and graphics cases include evaluated-typeset and
diagnostic-exit logs and a generated `graph-test.1` managed output. The newest
`tlb3476` tools case uses evaluated native typesetting, recovers intentional
diagnostics, and grants only its own `.aux` file. Four further tools cases add
`github-0131` and `tlb-multicol-eisuke` (evaluated typesetting, own `.aux`
grants), `github-2112` (intentional diagnostic exit, own `.aux` grant), and
`tlb-multicol-006` (intentional diagnostic exit, no managed output). Three
further tools cases add `github-1128` and `github-1245` with evaluated
typesetting, PDF output mode and their own `.aux` grants, plus `tlb4159` with
evaluated typesetting, its own `.aux` grant, and `compare_final_pass` after its
first pass creates the auxiliary file. Another
four tools cases (`tlb-multicol-002`, `tlb-multicol-004`, `tlb2131`,
`tlb4173`) declare `compare_final_pass` for auxiliary-dependent reruns: both
engines execute all three passes and check frames, exits and case-local `.aux`
grants, then compare the final normalized transcript with the complete
original `.tlg`. Two further three-pass tools configurations replay reviewed
cases: `l3build-latex2e-tools-search` stages the pinned tools, amsmath and
graphics DocStrip packages for eight reviewed cases; `tlb2563` uses PDF output
mode and grants its own `.aux` and `.idx` outputs, and six further cases add
`tlb-varioref-001` and `tlb-varioref-002` (evaluated typesetting, own `.aux`
grants, final-pass comparison), `tlb2968` (evaluated typesetting, PDF output
mode, own `.aux` and `.idx` grants), and `xr-newlabel-1`,
`xr-newlabel-1-v5`, and `xr-newlabel-5` (evaluated typesetting, intentional
diagnostic exits, PDF output mode, generated `test-aux*.aux` plus case `.aux`
grants). The
`l3build-latex2e-tools-legacy` adapter stages the pinned tools and cyrillic
packages for `github-0212`. Both use the base checksuppfiles set and review
evaluated typesetting and case-local managed outputs; `xr-properties-6` and
`github-0212` also review diagnostic exits.

The reviewed `l3build-latex3-xparse`, `l3build-latex3-xtemplate`,
`l3build-latex3-xfp`, `l3build-latex3-l3keys2e`, `l3build-latex3-l3draw` and
`l3build-latex3-xcoffins` adapters extract their pinned package DocStrip
drivers, install the declared package files into each job workspace, use the
pinned LaTeX3 vendor kernel and replay one reviewed pass per case. The
newest `xparse002` case uses evaluated typesetting with a reviewed diagnostic
exit. Nine further cases (`xparse001`, `xparse003`, `xparse004`, `xparse005`,
`xparse006`, `xtemplate001`, `xtemplate003`, `xtemplate004`, and `d3dvisvgm`)
use evaluated typesetting with reviewed diagnostic exits; all grant only their
own `.aux` files except `xparse006`, which grants no managed output. The newest
`xparse009` case is a non-typeset diagnostic-exit transcript with no managed
output. The
`l3build-latex3-backend` adapter uses `l3kernel/config-backend.lua`
and the pinned backend support tree for three DVI-mode and three PDF-mode
diagnostic cases. The catalog pins every inspected source, configuration,
runtime tree and baseline. Other cases in these modules remain unadapted.

The six `l3build-example-*` adapters replay the pinned `Simple-Flat`,
`Simple-Tree`, `Bundle-Flat` and `Bundle-Tree` example tests in one DVI
source-format pass each. They extract `regression-test.tex` from the pinned
`l3build.ins`/`l3build.dtx`, extract the example package with its own DocStrip
driver, and compare the complete normalized `.tlg`. The `l3build-testfiles`
adapter replays `testfiles/02-OMIT.lvt` in one pass with the root `build.lua`,
the pinned regression-test extraction, and `testfiles/support/regression-test.cfg`.
The remaining l3build PDF, tagging, context and root baseline cases remain
inventory-only.

The image and paragraph-token protocols remain explicit gaps until their real
protocols are adapted. Helper fonts, images and output fixtures are supporting
assets, not extra compiler pass counts. Entries without an adapter are reported
as `UNADAPTED` by the runner and cannot count as compiler compatibility passes.

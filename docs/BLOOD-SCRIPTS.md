# Local verification tools

Run these commands from the workspace root with Blood. The compiler and
editor operate independently of the verification tools. The flags
`--reference` and `--renderer` select local comparison programs for isolated
fixtures. The paired comparison command also requires an explicit
TeX Live binary directory. Only the corpus `fetch` command needs network
access.

```sh
blood build --dev latech.cli.main -o target/debug/latech
blood build --dev latech.lsp.main -o target/debug/latech-lsp
blood run latech.scripts.conformance.main -- --suite smoke --strict
blood run latech.scripts.check_frontends.main -- --only lsp
blood test scripts/src/conformance --engine native
```

For Windows, append `.exe` to executable output paths. Each table lists a
command name for `blood run latech.scripts.<name>.main -- --help` or a path
for `blood test scripts/src/conformance/<file> --engine native`.

## Commands moved to Blood

| Former script | Blood command or test | Purpose |
| --- | --- | --- |
| `inspect_dvi.py` | `inspect_dvi`, `dvi_exact_pdf` | DVI positions and a separate comparison PDF |
| `inspect_source_pdf.py` | `inspect_source_pdf` | Native source PDF structure and paint checks |
| `check-packages.py` | `packages` | Local packaging and import probes |
| `check-frontends.py` | `check_frontends` | Framed LSP sessions and Node checks of a supplied WASM build |
| `check-kernel.py` | `check_kernel` | Kernel contracts using a supplied TeX tree |
| `conformance.py` | `conformance` | Stage local and upstream inputs, run bounded jobs and validate compatibility contracts |
| `verify_conformance.py` | `verify_conformance_tests.blood`, `l3build_tests.blood`, `raster_tests.blood`, `host_tests.blood` | Verify staging, job ownership, comparisons, reports and exit status |
| `conformance-corpus.py` | `conformance_corpus` | Explicit fetch, offline verification and catalog generation from pinned checkouts |
| `compare-engines.py` | `compare` | [Paired warm builds](PERFORMANCE.md#reproduce-the-comparison) of pinned local examples and offline archive replay |
| `compare_oracle.py` | `compare` | Blood PDF structure, Poppler layout and full-page RGB fingerprints at 72 and 144 dpi |
| `check-allocations.py` | `check_allocations` | Measure restored-build allocation requests and bytes |
| `test_check_allocations.py` | `budgets_tests.blood -k allocation` | Allocation report and budget contracts |
| `check-memory.py` | `check_memory` | [Peak RSS or Windows working set and private commit](PERFORMANCE.md#native-cli-memory-and-allocation-budgets) |
| `test_check_memory.py` | `budgets_tests.blood` | Peak memory accounting and limit checks |
| `check-cross-platform.py` | `check_cross_platform` | Run the [15 local host checks](CONFORMANCE.md#cross-platform-regression-checks) |
| `test_check_cross_platform.py` | `cross_platform_tests.blood` | Host plans, report accounting and executable validation |
| `check-trip.py` | `check_trip`, `trip_filters.blood` | TRIP and e-TRIP protocol evidence, filters and transcript comparison |
| `verify_document_matrix.py` | `verify_document_matrix_tests.blood` | Check the [matrix](DOCUMENT-MATRIX.md) inventory, manifest validation, PDF comparisons, summaries, selection and strict exits |
| `check-document-matrix.py` | `check_document_matrix` | [Document and package comparisons](DOCUMENT-MATRIX.md#quick-local-run) with explicit reference tools |
| `showcase.py` | `showcase` | [Four-engine gallery runs](showcase/README.md#run-the-four-engines), timing, verification and local publication |
| `showcase_pdf.py` | `showcase` | PDF structure, layout, 144 dpi RGB and preview generation with `--preview-dir` |
| `publish-showcase.py` | `showcase` | [Verify archived rounds and publish locally](showcase/README.md#verify-and-publish-locally) with `--verify-run` and `--from-run` |
| `build-wasm.ps1` | `web` | [Build browser modules](WEB.md) with `build workbench`, `build fast` or `build all` |

## Native process verification

See [conformance](CONFORMANCE.md), [pinned corpus inputs](../conformance/UPSTREAMS.md),
[gallery refresh](showcase/README.md#refresh-locally) and [package checks](PACKAGES.md)
for tool-specific setup and evidence requirements.

Run `blood test scripts/src/conformance/host_tests.blood --engine native`
on each host. Linux uses `/bin/sh`, `/bin/sleep` and procfs. Windows uses
PowerShell to start a bounded child, then checks both PIDs independently of
the runner's report. Both platforms passed the timeout and successful-parent
exit cases on 2026-12-26. Linux also checks the log limits.

On Windows, Blood creates a suspended process and assigns it to a Job Object
before resuming it. The denial test injects a failure at the standard
library's combined spawn and assignment boundary. It checks that the command
leaves no marker, then runs the same command successfully as a control.
The cleanup tests use real Job Objects. The denial test simulates the OS error.
Native macOS memory measurements still need a run with `--rss-mib`.

## Check finished build reuse on Linux

Run this from the repository root as an unprivileged user with a release
`latech` on `PATH` and an [indexed TeX Live installation](SOURCE-PDF.md#build-a-paper).
Use a private local filesystem with regular `ls-R` files. The check copies
the paper into a temporary directory so the original inputs stay intact.

```sh
(
  set -eu
  probe=$(mktemp -d)
  printf 'Scratch directory %s\n' "$probe"
  cp -R examples/research-paper "$probe/paper"
  export LATECH_CACHE_DIR="$probe/cache" LATECH_BUILD_CACHE=1 LATECH_TIMINGS=1
  cd "$probe/paper"
  latech build main.tex
  latech build main.tex
  cp main.pdf "$probe/saved.pdf"
  latech build main.tex
  cmp main.pdf "$probe/saved.pdf"
  touch refs.bib
  latech build main.tex
  cmp main.pdf "$probe/saved.pdf"
)
```

The first build prepares the stock format. The second should report
`Build result saved`. The third should report `Build result reused`
without any `Pass 1 execution` line. The pass count and BibTeX notice
come from the earlier build. Touching the bibliography should trigger
three passes again. Both `cmp` checks should succeed. On filesystems with
whole-second timestamps, allow more than three seconds after capturing
the format before the second build. Remove the printed scratch directory
when done.

See [eligibility and limits](SOURCE-PDF.md#reuse-finished-builds) and
[paired timings and memory checks](PERFORMANCE.md#linux-build-result-reuse-on-2026-12-27).

## Web build and package checks

Build all five WebAssembly modules and check both npm packages from the
repository root. Choose a fresh artifact directory for each offline pack.

```sh
blood run latech.scripts.web.main -- build all
blood run latech.scripts.packages.main -- --artifacts target/package-check
node packages/latech-math/test/parity.mjs
LATECH_PARITY_LARGE=1 node packages/latech-math/test/parity.mjs
node packages/latech-math/test/parity.mjs --compare-renderer packages/latech-math/latech_wasm.wasm
node packages/latech-fast-math/bench/features.mjs
```

On 2026-12-27 the Linux build at
[`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8)
passed both [offline package checks](PACKAGES.md). All nine files in
`@latech/math` and five in `@latech/fast-math` matched the local build
byte for byte. Both packages remain private and need a code license and
a license file before publication.

Blood passed 103 focused native tests and three Fast Math corpus tests.
The checker and linter reported no findings. Node 26.15.1 passed 23 default
checks and 24 with `LATECH_PARITY_LARGE=1`. The bridge and renderer
each passed three standalone checks. All six analysis comparisons
and 2,228 Fast Math assertions passed.

The standalone renderer matched the full engine in all 148 comparisons,
including error codes and messages for invalid raster settings.
All five WebAssembly modules loaded without imports. The full engine kept
all 56 exports and its 16 ABI version functions each returned 1. It passed
five [frontend checks](CONFORMANCE.md) and matched the native CLI's
32,069-byte PDF byte for byte on the editor fixture.

The [Workbench preview](WEB.md) served eleven files byte for byte.
Chromium 159 and Firefox 159 verified PDF output, explicit map loading
and identical DVI bytes for inline and retained formats. In both browsers,
three macro expansion cases reproduced the same PDF and 1,838-byte
journal with either format. Both browsers and Node also passed three
new delimiter cases. Inline and retained formats produced identical
523-byte PDFs and identical 116-byte DVI files. Twelve Fast Math cases
matched the expected XML for empty rows and unbraced `\relax` arguments.
Each browser passed four raster comparisons and 20 invalid-input checks.
The local server stopped after verification.

All 74 files in the local verification manifest passed their SHA-256
checks. The manifest digest was
`0e726e34c61276d54684742d9e42f8febc28905d76bb1f55a1ee718cf8e37ff4`.
Compared with the [previous build](https://github.com/leanderriefel/latech/blob/63f8e0563b396fb6c70c207df00a3fc05ee6426f/docs/BLOOD-SCRIPTS.md#web-build-and-package-checks),
the standalone renderer, full engine and Fast Math modules changed.
The other seven runtime files matched byte for byte.

<details>
<summary>Web files and npm archives verified at a0778e51</summary>

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `packages/latech-math/dist/adapter.wasm` | 602,625 | `6e4415dbefe576bb5da3f1c2cb06402f76dcdf521a5e15834845fdb99b0611fb` |
| `packages/latech-math/dist/index.d.ts` | 16,900 | `ff2431e2d0079cf416a88bfee3bf6077faa6b39c8fe24feae2f737886aad142b` |
| `packages/latech-math/dist/index.js` | 10,900 | `3114afce475fc6d88aea34a0c4c3e08d10e1fcecfc07d48b7a3f312690a9a511` |
| `packages/latech-math/dist/wasm.js` | 5,986 | `8357c4cd86c110589d35f70c3bfe788f1e4f93b2fab1d4191a0554a6373af5bb` |
| `packages/latech-math/latech_math.wasm` | 4,238,094 | `b10140118211016b1edd59e05885b5d22b8f47d3445b2c221df129527ebfc7bf` |
| `packages/latech-math/latech_wasm.wasm` | 9,505,322 | `dcced7ce6de4b0e118bef2834603cefe5be974532607b9b7c4a3c4165f0cfaeb` |
| `packages/latech-workbench/workbench.wasm` | 422,767 | `bffbbf2138ed86a15fd349ca08a83d9defac467f7dffb416eddc3440f7e956c9` |
| `packages/latech-fast-math/dist/fast-math.wasm` | 796,325 | `b5182c1d0da4dd9a3ce24da110e426e4b14c94677cca5a5dc3e6f403566caf09` |
| `packages/latech-fast-math/dist/index.d.ts` | 820 | `edda299be8559380f0e64125f597cfd89509b38bba6bff424fa1bc65e7ed1273` |
| `packages/latech-fast-math/dist/index.js` | 2,800 | `c237b133b87a967925e7949189c3ceb99683832f8d24d4564d956b6cb87e7d56` |
| `latech-fast-math-0.1.0.tgz` | 316,974 | `407b0ae393c39882099787fa9e1061138b447bce6ff07962dd3b72598d57ebe4` |
| `latech-math-0.1.0.tgz` | 5,470,132 | `fc80c2373d169f8e07bb4fbecaeef9aa706984092d08ce0365e01c5f68790ad7` |

</details>

## Fast Math comparison

Fast Math passed all 88 native package tests and 2,228 feature assertions.
Compared with `319fb204`, the 38,972 differential cases retained the same
12,468 MathML results and 26,504 errors, including messages and positions.
The WASM module measures 834,109 bytes with zero imports and six exports.
The [symbol lookup measurements](PERFORMANCE.md#fast-math-symbol-lookup-on-2026-12-29)
compare warm renders and fresh Node processes.

The optional [KaTeX 0.19.1 comparison](../packages/latech-fast-math/README.md#feature-checks)
first differs at index 21066 (zero-based). In
`\def\a#1#2{#1#2\show}\text{q \a x \rule[ 1pt ]{1em}{2pt} r} y`,
Fast Math omits the text `2pt` after the rule. A separate diagnostic run
continued through the full list.

| Comparison | Passed | Failed | Total |
| --- | ---: | ---: | ---: |
| Normalized MathML by expression and display mode | 55,377 | 1,285 | 56,662 |
| Both engines reject the input | 5,809 | 558 | 6,367 |

Fast Math produced a different tree for 850 valid pairs and rejected 435.
The rejection comparison counts any exception from KaTeX, including 47
exceptions outside its usual parse errors.

### Boxed math in text arguments

A text command takes one token or a braced group. In
`\text{\text\boxed x b}`, the inner `\text` gets only `\boxed`.
Fast Math reports the missing box content at UTF-16 offset 11.
Both `\text{\boxed x}` and `\text{\text{\boxed x} b}` render.

In text mode, `\TextOrMath` selects its first argument. In
`\text{\TextOrMath{\text\boxed x}{q}}`, the error is at offset 23.
In `\text{\TextOrMath\text{\text\boxed x}{\boxed x}\text\boxed y}`,
the selected `\text` takes the group after the ignored branch. The
final `\boxed` is incomplete at offset 52.

The renderer checks the original tokens after an otherwise successful
parse, including any infix restyling. Existing errors take precedence.
The check follows literal text commands, `\fbox` and `\reflectbox`
through opening groups. It can enter a grouped first choice or skip
the two groups following a selected text command. It stops at a closing
brace, a math shift or an unsupported command along that path.

The check skips expressions with definitions, `\expandafter`,
`\noexpand` or combining marks attached to braces or percent signs.
It also skips expressions containing a `\verb` token or a control word
starting with `\verb@`. KaTeX can read `@` as a verbatim delimiter in
`\verb@abc@`, while Fast Math reads the whole control word. An apparent
box inside verbatim text can therefore belong to an ignored branch.

A complete replacement such as `\def\a{\boxed x}\text{\text\a}`
still renders. Some incomplete boxes remain accepted, including those
after unrelated commands. If a skipped group and a later text command
both contain incomplete boxes, Fast Math can report the later one.
Branch rendering is unchanged. For example,
`\text{\TextOrMath\text{\boxed z}{\boxed x}}` can still show the unused
`z` where KaTeX shows `x`.

Native and offline-installed WASM agreed on the following comparisons
with `319fb204`. Every changed result was a new rejection of an input
that KaTeX 0.19.1 also rejected. Existing errors kept their messages
and UTF-16 offsets.

| Expression and option pairs | Pairs checked | New rejections | Same offset as KaTeX | Invalid inputs still rendered |
| --- | ---: | ---: | ---: | ---: |
| Archived comparisons | 1,045,559 | 13,646 | 13,352 | 107,688 |
| Nested choices and verbatim text | 51,006 | 6,026 | 4,944 | 12,380 |
| Delimiters, text commands and nesting limits | 29,204 | 2,758 | 2,758 | 11,750 |

These sets overlap. The archive includes the 38,972 frozen outcomes
checked against the previous release alone.

### Text spacing after boxed

In `\def\a{x}\text{pre \a \boxed{q} post} y`, Fast Math now keeps the
space before `post`. Compared with `a6bc0d21`, 16 more pinned pairs match
KaTeX, including index 20860. All other pinned results stayed identical.
A separate comparison of 9,546 pairs with boxes and expansion controls
gained 720 matches and lost none. The 638 earlier `\show` cases kept
their exact output in both native and installed WASM builds.

The lexer records which spaces belong to the text before macros can hide
the preceding token. For `\def\a#1{\boxed{#1}}`, the control word in
`\text{\a\alpha b}` consumes the space before `b`. In
`\text{\a{\alpha} b}`, the closing brace separates the space from `\alpha`.
Likewise, `\text{\boxed{x}\show\alpha b}` has no gap, while
`\text{\boxed{x}\show\# b}` keeps one.

The correction applies in text mode when an ordinary space starts a run
that leads directly to an ASCII letter or digit in the same source.
It skips synthetic argument ends and expressions where `\show` consumes
a brace or comment marker, or an alias captures an argument end.
Comments, escaped whitespace and gaps across expansions can still
produce different spacing from KaTeX.

### Empty rule shifts

Fast Math rejects `\rule[]{1pt}{2pt}` at the closing bracket. Omit the
brackets or write `[0pt]` for zero shift. Empty width and height groups
still mean zero.

Compared with `36e643e3`, Fast Math rejected 47 more invalid pairs in the
63,029-pair comparison. All 47 contained `[]` and raised a KaTeX parse
error. Every other result, error message and position stayed the same.

The parser distinguishes empty brackets from content removed during
expansion. This preserves the zero shift in `\rule[\def\a{0pt}]{1em}{2pt}`.
Fast Math can still miss a nonzero shift inside a definition or accept a
macro that expands to nothing. It still rejects some valid grouped heights
such as `\rule1em2{pt}`.

### Text spacing after show

In `\def\a#1{\show #1}\text{a \relax \a x b} y`, the space after
`x` survives expansion. Fast Math now emits two nonbreaking spaces
between `a` and `b`. Only the space immediately after `\relax` belongs
to the control word.

In `a6bc0d21`, six more pinned pairs matched KaTeX than in `5bb1fa8f`. The three
expressions use `\a x b`, `\a{x} b` and `\a x y b` in both modes. All
other pinned results stayed identical, including the 47 empty rule shifts.
Separate, overlapping comparisons gained 52 matches in 44,496 boundary
pairs and 116 in 48,198 pairs with text controls, macros and malformed
input. Both retained every previous match. All outputs and diagnostics
for invalid inputs stayed identical.

The fix covers one `\show` in braced text. The shown character and
the nearest text on either side must be ASCII letters or digits.
A local definition or a color declaration can still suppress the space.
For example, Fast Math joins `a` and `b` in both
`\text{a\relax\show x b\def\y{y}}` and `\text{\color{red}a\relax\show x b}`.
Fast Math skips the correction when a macro stores the space in an
expanded definition or a consumed brace shifts the group boundary.
Escaped spaces and repeated controls can still differ from KaTeX.

The length parser still reports the error at `b` in this example.
The zero-based offset is 19 for `\kern` and 20 for `\hskip`.

```tex
\text{\kern\show%
 b}
```

When `\show` consumes the closing brace in `\text{a \show} y`, the spaces
on either side stay separate. Fast Math now renders the same two nonbreaking
spaces as `\text{a~~y}`. Without the space after the brace, `\text{a \show}y`
produces one. The same rule applies when a macro supplies `\show`.

Compared with `8abd4ef8`, eight more expression and mode pairs matched KaTeX.
All eight used `\def\a#1{\show}` with a braced or unbraced argument.
The rejection results stayed the same. A saved alias such as
`\let\a\show` can still behave differently.

A separate comparison covered 15,120 pairs with nested text, fonts, fractions
and macro arguments. Of 8,250 valid pairs, 6,990 matched KaTeX, including
960 new matches. Fast Math rejected the same 6,120 of 6,870 invalid pairs.
Of the 750 invalid pairs it still rendered, 240 produced different output.
Native and WASM agreed on all 15,120 results.

### Protecting macro calls from expansion

Between `27ce6311` and `8e866408`, eight more pairs matched and six more
invalid pairs failed as expected. The changes cover `\noexpand` before thin
spaces, macro arguments after a length, and unbraced arguments to
`\sqrt`, `\mathord` and `\mathop`. All 6,191 prior errors kept the same
message and position. Native and WASM results agreed on all 63,029 pairs.

A separate manual comparison used 6,830 pairs with symbols, aliases,
local macros, dimensions and argument boundaries. Of the 5,862 valid
pairs, 5,802 matched KaTeX, including 1,322 new matches. Fast Math
rejected 958 of the 968 invalid pairs, including 222 new rejections.
No prior matches were lost. Some combinations of `\dots` and `\let`
aliases still differ. Ten invalid pairs with unbraced macro lengths
still render. Both builds agreed on every result and error.

### Font resets and macro arguments

Compared with `6dd66744`, `\mathnormal` now matches KaTeX on 36 more
pairs. It rendered 22 previously rejected inputs and corrected the
grouping of 14 others. Native and WASM agreed on all 63,029 results and
errors. No previous match or rejection was lost.

A separate manual check covered 1,080 combinations of font resets,
macro expansions, surrounding commands and display modes. It compared
normalized trees and token fonts. Of 852 valid pairs, 836 matched,
including 406 new matches. The 16 differences involved `\boldsymbol`
around an expression with a plus sign. Both engines rejected the
remaining 228 pairs, including 130 that Fast Math previously accepted.

### Spacing in scripts and modular arithmetic

Compared with `41abefc3`, 18 more pairs matched KaTeX. The two other
changed results corrected the width of `\enskip` above a right arrow.
All 20 changed results matched the normalized tree and the widths of
the visible `mspace` elements. For `\bmod`, all 154 valid pairs matched
on those measures and both engines rejected the other 26. Native and
WASM agreed on all 63,029 results and errors.

### Space widths and ellipses in optional arguments

Compared with `a971d79d`, the 63,029 pinned results and errors stayed
identical in both native and WASM builds. A separate manual check varied
font sizes, explicit styles, scripts, fractions, root indices, arrow labels
and tables. All 6,764 valid pairs matched KaTeX on normalized trees and
visible space widths. This fixes 384 differences in `\quad` widths and 70
extra spaces after `\dots` in root indices. Both engines rejected the other
16 pairs.

A further check covered 8,272 combinations of dimensions, nesting,
ellipsis commands and delimiters. All 8,096 valid pairs matched, including
3,686 new matches. Fast Math still accepted 64 of the 176 inputs that
KaTeX rejected. These include unbraced nested optional arguments such as
`\sqrt[\sqrt[1+\dots]{z}]{x}`.

### Declaration scope in sets and fractions

Compared with `54cd67ac`, 22 more pairs matched KaTeX. All 28 changed
outputs matched after normalization. Native and WASM produced the same
result or error on all 63,029 pairs. Every prior match and rejection held.

A separate manual check covered 2,704 combinations of expressions and
display modes. It varied declarations inside sets and bra-ket notation,
infix fractions, nested bold symbols and negation. All normalized trees
matched, including 1,472 that differed before. Normalization skips
attributes. Comparing token text and `mathvariant` separately, 2,288
matched. The other 416 involved explicit italics or the font of an inner
vertical bar. Neither comparison lost a previous match.

### Text font declarations through `54cd67ac`

Compared with `0c13e84d`, 24 more expression and mode pairs matched.
All 34 changed MathML results matched the reference, including attributes.
Ten already agreed after normalization. Native and WASM agreed on all
63,029 pairs. Every previous match and rejection held.

A separate manual check compared text content and `mathvariant` in 2,600
expressions. It nested two commands from `\text`, `\textit`, `\textup`,
`\textbf`, `\textmd`, `\textsf`, `\textrm`, `\texttt`, `\textnormal` and `\emph`. Each pair
wrapped `A` or `a--b`, either alone or with one of `\rm`, `\it`, `\tt`, `\bf`,
`\sf` and `\cal` in the outer or inner group. All 2,600 matched KaTeX.

### Single-token arguments through `0c13e84d`

The 38,972 differential cases from `88376971` kept the same outcomes.
In 40 cases the parser reported `Unexpected \right` instead of asking
for a grouped argument to `\right`. Error positions stayed the same.
Compared with `88376971`, the single-token argument change recovered 348
valid pairs and corrected another 140 trees. For example, `\sout\enskip x`
now strikes only the space. Fast Math rejected 359 more invalid inputs.
Every previous match and rejection held. Native and WASM agreed on all
63,029 pairs, including the 847 changes.

### Font switches through `88376971`

Compared with `08039fac`, 416 previously rejected pairs matched after the
font declaration change. Native and WASM produced identical MathML for
all 416. All 6,367 invalid cases kept the same output or the same error
and position.

### Text spacing through `08039fac`

Compared with `a4fb8e8a`, 706 valid pairs
changed and all 706 now match. Ten involved adjacent text or a nonbreaking
space. The other 696 involved spaces around `\show`, `\expandafter` or
`\noexpand`, including spaces from the calling expression.

Fast Math preserved the messages and positions of all 5,393 previous
rejections and rejected four more invalid inputs. Of the 970 invalid
inputs it still accepts, five produced different markup. An XML parser
accepted every changed MathML string.

### Earlier comparisons through `f952c828`

Compared with `91247928`, the `\genfrac` delimiter fix recovered 18 pairs
with no losses. Only those 18 outputs changed, adding 1,260 bytes in total.
The cumulative gain over `9becb5e5` was 36 pairs with no losses.
Each range includes both inline and display mode.

| Cases | New renders | Changed renders | Result |
| --- | ---: | ---: | --- |
| 6786–6787 | 0 | 2 | `\braket{\operatorname{a|b}}` places the name and application symbol directly between the fences. |
| 6796–6799 | 0 | 4 | `\Braket` and `\Set` preserve the middle fence inside an operator name. |
| 6802–6809, 7470–7471 | 10 | 0 | After the first separator in `\Set` or `\set`, later bars in text stay literal. |
| 6884–6885 | 0 | 2 | In `1{2}_3^4`, both scripts attach to `2` alone. |
| 6982–6989 | 0 | 8 | `\genfrac` keeps the upper and lower corner command names as fence text. |
| 7038–7041, 7126–7127 | 0 | 6 | `\genfrac` ignores closing atoms on the left and opening atoms on the right. |
| 7084–7085, 7132–7133 | 0 | 4 | Comments and `\relax` no longer hide a fraction delimiter. |

Across the differential, parity and rejection lists, 68,847 of 68,883
outputs matched `9becb5e5` byte for byte. The 26 changed renders added
1,270 bytes. The ten new renders added 3,930 bytes, a net increase of 5,200
bytes. An XML parser found the same 66 invalid outputs in all three
builds and no new failures.

The prefix fix at `4c3d02af` matched 51,569 expression and mode pairs.
Grouped operator labels fixed 26 pairs at `902216a9`.
At `3837e84b`, support for `\operatornamewithlimits`, literal limit controls
and single-token labels fixed another 441. Text character codes, combining
accents and bold punctuation recovered 28 more at `b206f1f2`. At `c1ab47df`,
scanning unbraced arguments and preserving spaces across macro boundaries
recovered 571 cases involving `\nonumber` or `\notag` and 180 with fixed
accents. The `\TextOrMath` script and `\edef` spacing fixes recovered four.
At `e80b125f`, AMS ellipses and spacing in stacked labels recovered 240
more, reaching 53,059 matches. At `09e7267a`, named spaces, explicit lengths
in text and spaces after `\hspace*` recovered another 174. Distinguishing
binary operators and relations from delimiters in `\@binrel` and preserving
nested math classes recovered 42 more at `4e95b1bc`. Replacing the default
spacing on grouped numeric separators recovered another four. Keeping an
empty `mrow` for `\text{\html@mathml{x}{}}` and `\text{\html@mathml{x}{\relax}}`
fixed both expressions in inline and display mode. Treating an unbraced
`\relax` as an empty argument to `\cancel`, `\hat`, `\overline` and `\underline`
recovered eight more pairs at `a0778e51`. Counting only top-level elements
when grouping a named operator fixed 46 pairs involving `\varlimsup` at
`79da016b`. Giving decorated limits one script base and restoring
style-dependent placement after `\nolimits` fixed another 14 pairs at
`e824b2ce`. Recognizing built-in names such as `\colorbox` and `\mathbin`
in declarations fixed 30 `\renewcommand` cases in both inline and display
mode, adding 60 matches at `02d3985c`. Keeping consecutive Unicode
superscript digits together across a comment recovered two more matches
at `e404ed48`. Reading space delimiters in `\text{a\verb a b}` recovered
both modes. Merging empty `\verb` runs with adjacent monospace text
recovered ten more pairs at `e68d50dc`. Native tests also confirm that a
backslash at the end of a comment leaves the next line intact. Leaving
`mphantom` empty for `\text{\phantom\relax}` recovered both inline and display
mode at `3e84a7f2`. Collapsing whitespace after text accents and using an
empty row for an empty base recovered six more pairs at `2e5cde85`.
At `52c140c3`, scanning the text argument after a braced `\raisebox` size
recovered 38 pairs. Skipping spaces after a `\let` target recovered four
more. At `e24cd9ab`, scanning math arguments before expansion recovered
another 118 pairs without losing any previous matches, reaching 53,593.

An independent XML check found no duplicate attributes in 10,340 generated
cases covering nested classes, delimiters and numeric separators. The
previous build at `979588a6` emitted duplicate spacing attributes in 2,220
of those cases. At `e24cd9ab`, an XML parser checked 68,873 outputs across the
comparison corpora. Of these, 68,755 matched `52c140c3` byte for byte.
All 88 new renders and 30 changed outputs matched KaTeX's normalized
MathML. Each range includes inline and display mode.

| Cases | New | Changed | Result |
| --- | ---: | ---: | --- |
| 6634–6635, 6652–6653, 6656–6657 | 6 | 0 | A trailing `\let x` leaves the denominator of `\genfrac{[}{]}{1pt}{0}{1}{\let x}` and the bodies of `\hphantom` and `\smash` empty. |
| 12748–12753, 12862–12867, 13140–13145, 13254–13259, 14964–14969, 15154–15159, 15652–15657, 15842–15847 | 20 | 28 | Direct and macro-expanded `\expandafter` and `\noexpand` leave `\smash` or an indexed root empty. A following `x` or `{2}` stays outside. |
| 13532–13537, 13646–13651, 14604–14605, 16336–16341, 16526–16531 | 24 | 2 | Direct and macro-expanded `\show` consume the argument boundary. Following tokens become part of the `\smash` body or radicand. |
| 14698–14703 | 6 | 0 | In `\genfrac`, `\expandafter` and `\noexpand` leave the numerator empty. A denominator of `\show` takes the following `x`. |
| 21502–21509, 21700–21707, 21882–21889, 22064–22071 | 32 | 0 | When a macro produces `\smash\show` in text, the rest of the enclosing text group becomes the `\smash` body. |

The same 66 outputs still contain characters XML disallows, including NUL.

## Gallery reference verification

Blood verified the source, PDF and preview hashes of both the
[2026-12-12 gallery](https://github.com/leanderriefel/latech/tree/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/docs/showcase)
and the [2026-12-26 gallery](https://github.com/leanderriefel/latech/tree/2825ac8ac01330d8aabeeb46bbe2be2be2f98ea4/docs/showcase).
Each check inspected 16 PDFs with
`--artifacts-only --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext`.
Use `--directory` to select an extracted copy of the older gallery.

The [historical runner and publisher](https://github.com/leanderriefel/latech/tree/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/scripts)
used [PyMuPDF 1.28.0](https://github.com/leanderriefel/latech/blob/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/scripts/showcase_pdf.py).
That revision preserves the original extraction order, link counting and
raster hashes. Blood checks the archived PDF bytes, dimensions, bookmarks
and historical link counts. It makes fresh Poppler observations and only
compares those digests with reports from the same inspection method.

### Gallery scenarios on 2027-01-01

We measured [`fc4d0256`](https://github.com/leanderriefel/latech/commit/fc4d0256061fbe5a66f7261dbbf9c11a18f01875)
on one [Boat](https://boat.dev) sandbox. The [gallery](showcase/README.md#build-times)
and [full tables](BENCHMARKS.md#gallery-builds) use only those five rounds.
The [December 31 gallery](https://github.com/leanderriefel/latech/tree/9d27b237d55bdeb1edbff4992538f55fb8c39d0c/docs/showcase)
measured `b9a9039c` on a different machine. Comparing the two reports
cannot isolate the effect of compiler changes.

The sandbox had four AMD EPYC virtual CPUs and 7.7 GiB of RAM. We used
Ubuntu 26.04 in a container on an Ubuntu 24.04 x86-64 host. The unprivileged
runner and its children shared logical CPU 2 at nice level 19. We held the
[sandbox lock](showcase/README.md#run-the-four-engines) for the full series.
In the four seconds before the run, the machine was 1.0% busy and CPU 2
was 0.7% busy. A virtual machine can still experience scheduling delays.

We built the release CLI and runner from a clean checkout with Blood
0.0.23 (build `304e45c1`, store `ce5d0f30`) and Clang and LLD 21.1.8.
The [raw report](showcase/results.json) records the inputs, edited source
hashes, tool versions, commands, build order, format hashes and samples.

| File | SHA-256 |
| --- | --- |
| Latech | `e9a3af509f0f04d6d6c0275cfd2053788e62cfad2075acfd9edb05ef98d24121` |
| Gallery runner | `ecdb2b6484154b7f63c0a199771679af5256b62c45989423e6c20c4ab96a4516` |
| Runner output before preview metadata | `74e5dd04eaaf968887a40587b726d5202a9056f2ff9991a61bafd93fe4987f27` |
| Published [results.json](showcase/results.json) | `ae748e0df5c24a1cc542e60b0e5334600aa6deb6ebdc94b2b5e25af71ffdded6` |

#### What setup time includes

All four engines used the same indexed TeX Live 2025/Debian tree.
Ubuntu supplied `texlive-binaries` version `2025.20250727.75242+ds-5build1`
and TeX Live packages version `2025.20260124-1`. We copied
`/usr/share/texlive/texmf-dist` and `/var/lib/texmf` into one root as
`texmf-dist` and `texmf-var`. We added the distribution files from
`texlive-luatex` and `texlive-xetex` and the Latin Modern OpenType fonts,
then rebuilt both indexes with `mktexlsr`. `TEXMFCNF` selected that root.
pdfLaTeX and LuaLaTeX had installed formats. The split installation
had XeTeX and `xdvipdfmx` but no `xelatex` launcher. We used
`--private-xelatex` to prepare a format once before timing.

Each of the 80 first-use builds got a fresh home, XDG user directories,
TeX user tree and Latech cache. Installed software, fonts, system caches
and the OS page cache remained available. Latech created its CVM format
inside each of its 20 first-use builds. The references started with
their formats ready. The asymmetric comparison also gives each reference
warm user caches. It pairs existing samples by round.

In a separate diagnostic run on Boat, [CVM setup](../crates/latech-cli/src/source/cvm.blood)
took 2.15 to 2.42 seconds on first use and 2 to 3 milliseconds on a
clean build with warm tools. Across the four first uses, process CPU
time ranged from 97% to 100% of wall time. The three reference engines
also used over 99% of one CPU during the REVTeX first-use checks. Those
diagnostics used `LATECH_TIMINGS=1` and are excluded from the tables.

#### What the builds did

All 558 commands succeeded. We kept all 240 timed builds and verified
48 untimed builds. Each paper and engine had one clean warmup, an edit
and a further pass to confirm convergence. Warm clean builds used fresh
project paths and warm tools. Latech reused the format from the first
warmup. Each edit changed the source in place and kept the clean build's
outputs and auxiliary state. The live document clock remained enabled.

First use and clean builds took two TeX passes, or three for REVTeX.
Latech ran native BibTeX twice on REVTeX. The references ran BibTeX
once after pass one. Each edit took one TeX pass without BibTeX.
The [edits](showcase/README.md#method) leave citations and page counts
unchanged. A larger edit could require more passes.

We checked all 20 timed Latech edits against the saved preamble headers,
file times and build records. ACM rounds 4 and 5 crossed a second.
The creation timestamps in the PDFs changed, which invalidated the
saved preambles. Those edits took 174.96 and 202.35 ms, including
recapture. The other three took 60.43 to 68.18 ms. None of the five
REVTeX edits crossed a minute or replaced the preamble. Its slowest
edit took 120.82 ms. The timed commands did not log preamble hits.

#### What matched in the PDFs

Replay checked all 288 PDFs, which had 239 distinct SHA-256 hashes.
A separate check matched the command records, source edits, inherited
files, format hashes and executable hashes. It verified layout text,
fonts and 72 full-page RGB rasters for the 32 original and edited outputs.

For both versions of the papers, Latech and pdfLaTeX matched in page
dimensions, font lists, 124 links, 14 bookmarks and all nine pages of
RGB pixels at 144 dpi. All four engines linked the REVTeX citation to
Fourier's bibliography entry on page 2. Poppler's `-layout` text matched
between Latech and pdfLaTeX on the other three papers. Its default
reading order differed on ACM and Beamer as well.

Compared with the December 31 PDFs, MuPDF 1.28.7 extracted 12 fewer
stray diagram characters from each Latech REVTeX version after
[the picture fix](https://github.com/leanderriefel/latech/commit/591c65f68433603e10b72eeda7d572f740271b95).
The diagram labels remained. Poppler's [REVTeX layout text](DOCUMENT-MATRIX.md#revtex-text-extraction)
still differs from pdfLaTeX around math delimiters, accents and the
diagram. The pixel match does not establish text or accessibility parity.

XeLaTeX and LuaLaTeX produced different pixels and link positions from
Latech on every paper. The ACM installation lacked Libertine, Inconsolata
and NewTX Math. Latech and pdfLaTeX used Computer Modern for text, while
XeLaTeX and LuaLaTeX used Latin Modern. XeLaTeX rounded the slide box
to 453.54 by 255.12 points, compared with 453.543 by 255.118.
On both REVTeX versions, XeLaTeX produced no bookmarks. The other
three engines produced seven each. The timings therefore describe the
wait for each engine's own settled output.

### Four-engine run on 2026-12-29

The [archived gallery](https://github.com/leanderriefel/latech/tree/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase) measured the default Linux build at
[`b070e31f`](https://github.com/leanderriefel/latech/commit/b070e31f67412f5afa19faa89f68573b4a10279d).
The release builds of the CLI and runner used Blood 0.0.23
(build `304e45c1`, store `ce5d0f30`). Their source inputs match tree
`b5ee996d894b352ca749d18feb5d784827fdf9ea`. The unprivileged runner and
its children shared logical CPU 5 at nice level 19 on an eight-vCPU Linux
x86-64 AMD EPYC-Rome VM. It used TeX Live 2025/Debian and a private
XeLaTeX format. The [measured ranges](https://github.com/leanderriefel/latech/blob/319fb204b24defc07705b2292a1cf34058496ca6/docs/BENCHMARKS.md#complete-gallery-builds)
cover five rounds in fresh directories. We left `LATECH_BUILD_CACHE` unset.

| File | SHA-256 |
| --- | --- |
| Latech | `52e687ca934f214784a607dafa7ee09ba25d99de1341b32aa1711118e58702aa` |
| Gallery runner | `d6b5df9808e3d6fa3c58a1d2549f1724e4b617fb2d03cf84612aa5b25ccc16db` |
| Runner output before adding preview metadata | `e48173702290d6c4471ab7526f7252de8cfce55267a6983cf1cb7ab4dc7142cf` |
| Published [results.json](https://github.com/leanderriefel/latech/blob/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase/results.json) | `ca597f8b5286603aaa6efca5e0ea0622daf0ef37505b148cc2f9bfe73712e192` |

CVM completed all four projects. PGFPlots, Beamer and ACM each took
two passes. REVTeX took three passes and two native BibTeX runs. All
timed rounds reused the CVM format. The separate PGFPlots first use
took 4.565 seconds. It created a second CVM format and wrote the same
PDF as the warmup. The report records both format hashes.

All 97 builds succeeded. We checked 277 command records across 16 warmups,
80 timed builds and one first use. `--verify-run` inspected 81 distinct
PDFs. The 65 files whose bytes changed still matched their own warmups
in structure, layout text and rendered pixels. A separate Poppler 26.01.0
check reproduced all 36 page hashes at 144 dpi and all 16 text digests.
[Output comparisons](BENCHMARKS.md#gallery-method-and-output-checks)
cover the remaining differences from pdfLaTeX.

The six sources are unchanged from the [preceding run](https://github.com/leanderriefel/latech/blob/b070e31f67412f5afa19faa89f68573b4a10279d/docs/showcase/results.json).
Fifteen of the 16 document and engine pairs kept the same PDF observations.
The second page of the Latech REVTeX PDF now lists 15 fonts instead of 10.
Its structure digest changed. Text, pixels, links and bookmarks matched
the earlier Latech build on both pages.

### Four-engine run on 2026-12-27

The [published gallery](https://github.com/leanderriefel/latech/blob/3263a869b08a1b8d94efddc50aef3199f07e09a5/docs/showcase/README.md) contains 16 PDFs and previews
from the [Linux release CLI](RELEASES.md#linux-x86-64) at
[`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8)
and three TeX Live engines. Blood 0.0.23 (build `304e45c1`, store `ce5d0f30`)
built the CLI and gallery runner from tree `29db44a9d8ce3c4f38854570abce2d5c9e76b968`.

| File | SHA-256 |
| --- | --- |
| Latech | `b9a20c7b9fbd54087f1e375bc8550881a76a825e803ade951926b792974c3cba` |
| Gallery runner | `63cc3812e43a5700d7f21c3a0a7795c2e4ad8fca14d9331de390f1d182b2981e` |
| Runner output before adding preview metadata | `515cdb093b317bfac49eeec9b8161848d52e597023d2b7a9bafe4230b4faea40` |
| Published `results.json` | `579789daabb361968b00952d3517162d21cb20990b4b92747da53780d8a45e46` |

The [published results](https://github.com/leanderriefel/latech/blob/3263a869b08a1b8d94efddc50aef3199f07e09a5/docs/showcase/results.json) include executable hashes, six
input hashes, page observations and every measured build time. The table
shows median wall time in milliseconds across five complete builds per
engine and project. The starting engine rotated each round.

| Project | Latech | pdfLaTeX | XeLaTeX | LuaLaTeX |
| --- | ---: | ---: | ---: | ---: |
| `charging-curve` | 2640.610 | 1148.013 | 1302.560 | 1991.637 |
| `charging-slides` | 3394.963 | 1427.243 | 1621.645 | 2380.705 |
| `lost-sample` | 1866.678 | 1159.725 | 5887.424 | 7074.852 |
| `thermal-ring` | 1441.575 | 881.320 | 1178.692 | 2475.081 |

All 97 builds succeeded. The runner verified 16 warmups, 80 measured
builds and a separate first use with an empty Latech format cache. The
PGFPlots first use took 22.719 seconds and produced the same format bytes
as the initial warmup. We cleared `LATECH_BUILD_CACHE` for the whole run.
An independent check counted 277 commands across the 97 builds.

`--verify-run` inspected 81 distinct PDFs, including
65 that differed in bytes from their warmup. Each repeated build matched
its own engine's page structure, layout and full-page RGB. After
`--from-run`, `--check` with both Poppler tools verified all 16 published
PDFs and their previews against the recorded hashes. All 16 sets of
PDF observations matched the previous gallery.

Latech matched pdfLaTeX on all nine pages at 144 dpi and on all 124 links
and 14 bookmarks. Independent `pdftoppm -cropbox` renders confirmed every
RGB hash across all 36 pages from the four engines. `pdftotext -layout`
matched between Latech and pdfLaTeX except for the
[REVTeX delimiters, accents and diagram](DOCUMENT-MATRIX.md#revtex-text-extraction).
The Beamer PDFs used the same six font names. Latech embedded two CMSS8
objects and pdfLaTeX embedded one. For the ACM paper, all four engines
warned that Libertine, Inconsolata and NewTX Math were unavailable.
Latech and pdfLaTeX used Computer Modern. XeLaTeX and LuaLaTeX used
Latin Modern for text.

pdfLaTeX had the shortest [build times](https://github.com/leanderriefel/latech/blob/3263a869b08a1b8d94efddc50aef3199f07e09a5/docs/showcase/README.md#build-times)
on each project. Latech finished sooner in 15 of 60 paired comparisons.
It finished ahead of XeLaTeX and LuaLaTeX on ACM and ahead of LuaLaTeX
on REVTeX in all five rounds.

The Linux runner and its children shared vCPU 5 at nice 19 on an
eight-vCPU AMD EPYC-Rome KVM guest with 15.2 GiB of RAM, Ubuntu
26.04.1 LTS and Linux 7.0.0-38-generic. Other work ran on the host.
One-minute load went from 0.90 to 1.14 over 08:33:49–08:39:09 UTC.
GNU Time reported 320.07 seconds elapsed, 99% of one CPU, 270.45 MiB
peak RSS and 44 major page faults for the whole run.

### Paired paper builds on 2026-12-27

The [paper harness](../benchmarks/compiler-a0778e51.md) used the same
CLI and CPU from 08:31:28.420472127 to 08:33:16.07650368 UTC. It measured
Latech and pdfLaTeX separately on the research and ACM papers. Each task
used one warmup pair and six scored pairs with alternating launch order.
The [resource tables](BENCHMARKS.md#paper-builds-and-resource-use) separate
settled single passes from complete builds. pdfLaTeX finished sooner in
all 24 scored pairs. With an empty format cache, the separate first use
on the research paper took Latech 20.891 seconds.

| Task | Latech median (ms) | pdfLaTeX median (ms) |
| --- | ---: | ---: |
| Research paper, complete build | 1207.968 | 1118.702 |
| Research paper, settled single pass | 771.596 | 374.612 |
| ACM paper, complete build | 1866.538 | 1134.185 |
| ACM paper, settled single pass | 1381.592 | 585.661 |

All 57 builds matched the reference page sizes, text in layout order,
links, outlines and RGB at 144 dpi. An independent check reconciled
92 command receipts with the [recorded runs](../benchmarks/compiler-a0778e51.json)
and verified unchanged auxiliary files across all 28 single passes.

### Earlier compatibility checks

The [previous Linux gallery](https://github.com/leanderriefel/latech/tree/5a3e97c863b051ce229d34c15bf224cac88c63a9/docs/showcase)
and [paper run](../benchmarks/compiler-098148b1.md) used `098148b1`.
The [gallery](https://github.com/leanderriefel/latech/tree/883d237510f9d8093bc6dd0a8af514bc36fdbc67/docs/showcase)
and [paper measurements](../benchmarks/compiler-d14ed7c3.md) used the
`d14ed7c3` CLI. The [earlier gallery](https://github.com/leanderriefel/latech/tree/c429dcf1e033c3e7bde98f2e17de778622c29570/docs/showcase)
and [paper run](../benchmarks/compiler-2825ac8a.md) used `2825ac8a`.
The [Beamer profiles](https://github.com/leanderriefel/latech/blob/d14ed7c3b0f77cf3d6e89851c8e366a24f24450b/docs/BLOOD-SCRIPTS.md#four-engine-run-on-2026-12-27)
cover `2825ac8a` and `e260d363`.
The [historical Windows run](https://github.com/leanderriefel/latech/tree/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/docs/showcase)
used another host, TeX Live 2026 and PyMuPDF.

The Linux `--references-only --private-xelatex` run verified all 12 reference
warmups on the four pinned projects. Each engine produced 1, 5, 1 and 2
pages respectively for the PGFPlots paper, Beamer slides, ACM paper and
REVTeX paper. The 42 commands included 27 TeX passes, six BibTeX passes
and nine XDV conversions. These checks cover the references only.

The native CLI at `e6eb217b` stopped during stock format initialization
at `glyphtounicode.tex` line 7. The [document matrix](DOCUMENT-MATRIX.md#measured-blood-results)
at `606a1c1a` replayed a stock format successfully. All six gallery
input files matched the reference run's SHA-256 hashes. The PGFPlots paper
and Beamer slides stopped at `\pdfcolorstack` in `xcolor.sty` line 1461.
The ACM paper stopped at a number or dimension scan in `microtype.cfg`
line 70 and the REVTeX paper at `\pdfcatalog`. A focused rerun at
`f02058a2` moved the ACM paper past `microtype.cfg` to the same
`\pdfcolorstack` error as the PGFPlots paper and Beamer slides. The
REVTeX result held. None produced a native PDF in those runs.

The [saved-format matrix](DOCUMENT-MATRIX.md#images-and-table-alignment)
at `4f0faa3f` produced native PDFs for three projects. Beamer still
stopped at `\pdfimage`. At `578d5908` all four projects compiled with
the expected page counts and the six input hashes still matched the
reference run. Each failed at least one comparison against pdfLaTeX.

| Project | Native pages | TeX passes | Differences counted as failures |
| --- | ---: | ---: | --- |
| PGFPlots paper | 1 | 2 | Rendered pixels |
| Beamer slides | 5 | 2 | Rendered pixels on pages 3–5 at 72 dpi, after [counting all link annotations](DOCUMENT-MATRIX.md#beamer-link-counts) |
| ACM paper | 1 | 2 | Text and rendered pixels |
| REVTeX paper | 2 | 3 | Links and rendered pixels. The documented text exception still applies. |

The [full replay at `736b5885`](DOCUMENT-MATRIX.md#full-replay-after-the-font-and-article-fixes)
preserved all four page and pass counts. The ACM paper now matched in text.
At 72 dpi, the PGFPlots paper differed in 192 pixels, Beamer in 0, 0, 13,
28 and 53 pixels by page, the ACM paper in 243 and REVTeX in 2,140 and
1,227. Two REVTeX links still differed in their destination x coordinates
on this build, which predates the math kerning fix.

The [replay at `0dcda905`](DOCUMENT-MATRIX.md#full-replay-after-pdf-text-positioning)
kept the same page and pass counts. The PGFPlots paper and all five Beamer
slides matched every comparison at both resolutions. The ACM and REVTeX
papers still failed the pixel comparison. All 11 REVTeX links matched,
including the two destinations for equation 5.

| Project | Differing pixels at 72 dpi by page | Differing pixels at 144 dpi by page |
| --- | --- | --- |
| PGFPlots paper | 0 | 0 |
| Beamer slides | 0, 0, 0, 0, 0 | 0, 0, 0, 0, 0 |
| ACM paper | 117 | 848 |
| REVTeX paper | 30, 0 | 210, 0 |

The 144 dpi run compiled all four projects again in fresh workspaces.
Seven of nine pages matched in RGB. Rendering those PDFs at 72 dpi
reproduced every native and reference page hash from the full run.
Only the ACM PDF changed bytes between builds, in its XMP metadata.

At [`bb2646ee`](DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes),
**all four projects passed** in the full 72 dpi run and a fresh strict
144 dpi run. All six source input hashes matched the published gallery.
The four projects kept their page and pass counts. Independent renders
matched pdfLaTeX on all nine pages at both resolutions, including the ACM
and REVTeX pages that previously differed. All 11 REVTeX links matched.
The only remaining gallery exception covers REVTeX text extraction.
The ACM PDF again varied only in XMP metadata between builds.

These earlier checks used saved formats and did not update the gallery.

### Local reference installation

The reference warmups used TeX Live 2025, pdfTeX 1.40.28, XeTeX 0.999997,
xdvipdfmx 20250410, LuaHBTeX 1.22.0, BibTeX 0.99d and Poppler 26.01.0.
The measured run used the same reference versions and private setup.
`TEXMFCNF` selected a temporary TeX tree with indexed `texmf-dist` and
`texmf-var` directories, Latin Modern fonts and the Lua font loader.
pdfLaTeX and LuaLaTeX used prebuilt formats from `texmf-var`.
Blood records executable hashes and versions in the published report.
The installed distribution lacked the XeLaTeX format and Lua font loader.
The private format used `xelatex.ini` with SHA-256
`f5899dd0570a114b89e6e78f48b885e78fe26857376c26cc4c394eb5c607e6bc`.
The Lua reference used data extracted from the signed-index Ubuntu package
`texlive-luatex=2025.20260124-1` (36,639,996 bytes, SHA-256
`e4f16717b3a249eb5d6e5cec0a2a63120367172a9b1e7404581b8b642a835059`).
The verification ran as an unprivileged user.
The gallery command never downloads or installs a package. These external
programs and data serve only as explicit local comparisons, outside the
compiler and document libraries.

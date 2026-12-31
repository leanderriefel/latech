# Performance work

The target is the fastest complete implementation we can build. Correct source
execution, rendering, editor behavior and finite resource limits remain the
acceptance gates for every optimization. A smaller accepted language, discarded
source tracking, reduced raster quality or an early unsupported error is not a
performance improvement.

## Engineering history

For comparisons with other programs on real documents, see the
[external benchmarks](BENCHMARKS.md). Earlier revision, parser, layout,
cache and profile-guided optimization experiments remain here for
engineering reference. The two small CLI reports cover
[5279b3ac](BLOOD-BENCHMARKS-5279b3ac.md) ([samples](../benchmarks/blood-5279b3ac.tsv))
and [ec91cc55](BLOOD-BENCHMARKS-ec91cc55.md) ([samples](../benchmarks/blood-ec91cc55.tsv)).
The [parser](../benchmarks/parser-877f57ea.tsv) and
[layout](../benchmarks/layout-4f873bc2.tsv) samples cover individual components.

## Warm builds with smaller CVM frames on 2026-12-31

With the PDF emitter from `591c65f6`, **Beamer saved 14.95 ms per warm
clean build and 5.44 ms per edit** in the median pair with a fixed
document clock. PGFPlots was inconclusive. REVTeX clean builds may
have slowed slightly. We compared each Latech revision with and without
the frame change. These measurements cannot establish full
recovery against `d6358166` or a lead over another engine.

CVM now uses the same slot for a pushed-back token in a token frame
and the end-of-line value in a source frame. The parameter count and
scanner state fit in bytes. On x86-64 each frame shrank from 80 to 64
bytes, reducing the space reserved for 16,384 frames by 256 KiB per VM.
Clang 21 can index the stack with one shift and initialize the count
and flags together.

### Matched builds on `591c65f6`

We built both CLIs with Blood 0.0.23 in release mode. The only engine
change was the frame layout and reset. Both sides of each pair ran on
the same logical CPU of a shared eight-vCPU AMD EPYC-Rome Linux VM. We timed
`latech build main.tex --texlive-root …` from launch to exit, excluding
project setup and output checks. A warm clean build used a fresh project
and an existing user format. Each edit changed `main.tex` in place and
kept the PDF, auxiliary files and preamble cache from that build.

We fixed the document clock with `SOURCE_DATE_EPOCH=1798725600` and
`FORCE_SOURCE_DATE=1`. Format creation used the live clock. We ran 48
pairs per project across four logical CPUs. After reviewing those results,
we ran 32 more with the starting order reversed. Each release ran first
40 times per project. We kept every observation.

The table gives median paired changes in milliseconds and sign-test
intervals for the median. Negative means faster with smaller frames.
“Faster” counts pairs with a shorter elapsed time. The intervals have
at least 95% nominal coverage for independent continuous pairs. Treat
them as descriptive given the shared host, repeated runs, follow-up
measurements and multiple comparisons. The two releases had overlapping
elapsed time ranges for every project and stage.

| Project | Clean change in ms (interval) | Faster | Edit change in ms (interval) | Faster |
| --- | ---: | ---: | ---: | ---: |
| PGFPlots | −1.97 (−8.53 to +2.66) | 43/80 | −0.83 (−2.91 to +0.70) | 44/80 |
| Beamer | −14.95 (−20.81 to −8.59) | 54/80 | −5.44 (−8.18 to −3.86) | 60/80 |
| ACM | −7.83 (−9.78 to −0.86) | 50/80 | −1.24 (−3.63 to +1.33) | 45/80 |
| REVTeX | +1.29 (−4.90 to +5.69) | 37/80 | −0.06 (−1.17 to +1.00) | 40/80 |
| All four | −4.98 (−8.48 to −1.30) | 184/320 | −1.41 (−2.29 to −0.63) | 189/320 |

Across all four projects, the median paired percentage change was
−1.59% for warm clean builds and −2.03% for edits. We calculated the
percentage change within each pair before taking the median.
Clean changes ranged from −112.83 to +185.17 ms and edits
from −55.72 to +61.62 ms.

Beamer improved in both orders and both series. Clean savings fell
from 16.78 to 11.45 ms. The clean interval for the repeat included zero,
and one CPU showed almost no clean change across both series (+0.02%).
Edit savings rose from 4.49 to 8.36 ms. PGFPlots clean builds went
from 1.03 ms slower to 3.10 ms faster. REVTeX clean builds had a small
median loss in both series and a mean loss of 2.74 ms overall. The
median rose 1.11% with the baseline first and fell 1.60% with it last.

The builds mostly occupied one CPU. The median ratio of process CPU
time to elapsed time was 99% for warm clean builds and 96% for edits.
In the largest clean loss, Beamer took 636 ms but used only 465 ms of
CPU time.
Eight separate Beamer clean pairs under `perf stat` showed 1.39% fewer
user instructions but 1.83% more user cycles at the median. The counters
alone cannot explain the wall time change.

### Live clock on `591c65f6`

Six pairs per project started with independent empty user, format and
project caches. The OS page cache and installed TeX indexes remained
available. First use improved in 20 of 24 pairs, with a median change
of −108.18 ms (−3.01%, range −490.41 to +75.05 ms). The sign-test
interval was −143.36 to −37.20 ms. Subsequent warm clean builds changed
by −4.38 ms (14/24 faster) and edits by −3.42 ms (16/24 faster).
Both warm intervals included zero. The mean edit cost rose 2.78 ms.
Beamer won all six clean builds and edits, while PGFPlots lost four
clean builds and five edits.

The fixed-clock ACM clean gain did not hold in 32 additional live pairs.
Clean builds took 1.86 ms longer in the median pair (15/32 faster).
Edits split evenly (16/32 faster), with a median change of −0.38 ms
and a mean of +4.37 ms (range −211.04 to +247.34 ms).
A one-second clock change can force ACM to rebuild its preamble. Between
clean build and edit, PDF timestamps changed only for the smaller-frame
release in seven pairs and only for the baseline in six. There was no
stable ACM edit gain.

Both releases read each other's formats. Fixed-clock PDFs matched byte
for byte. Only ACM metadata varied with the live clock. Text, 144 dpi
MuPDF and Poppler renders, links, citations, generated files, pass counts,
BibTeX runs and diagnostics agreed. All 32,903 direct comparisons of
status, token charges and output matched, including redefined `\relax`
at 1,486 charges. A separate stock format capture recorded 183,413 hits
and 485,710,823 token charges.

### Earlier trial on `3f0ade4f`

The original trial used the same frame change on `3f0ade4f`, before
`591c65f6` changed REVTeX text extraction. These results are separate
from the measurements above. Each pair ran on one of four logical CPUs
of the same shared eight-vCPU AMD EPYC-Rome VM. Each release ran before
the other in 44 of 88 rounds per project. The 24-round Beamer and ACM
repeat used all six orders of three releases, including `d6358166`.
That control was built at `4762cf7c`, which had identical compiler sources.
The table shows medians and full ranges of fixed-clock paired changes.

| Project | Clean change in ms (range) | Faster | Edit change in ms (range) | Faster |
| --- | ---: | ---: | ---: | ---: |
| PGFPlots | −12.36 (−106.00 to +58.83) | 61/88 | −1.78 (−38.71 to +60.81) | 56/88 |
| Beamer | −10.43 (−177.63 to +72.59) | 58/88 | −2.82 (−69.01 to +147.15) | 59/88 |
| ACM | −2.01 (−99.51 to +87.01) | 47/88 | −0.57 (−55.64 to +34.64) | 48/88 |
| REVTeX | +0.68 (−27.66 to +84.50) | 42/88 | −0.15 (−22.40 to +29.32) | 45/88 |

Across 352 fixed-clock pairs per stage, warm clean builds saved
5.08 ms (1.74%) and edits saved 1.20 ms (1.63%). The smaller frames
won 208 pairs at each stage. The median gains on PGFPlots and Beamer
held in both orders. ACM and REVTeX showed no clear improvement.

For Beamer clean builds, the 95% sign-test interval for the median
paired change was −20.31 to −2.92 ms (95.78% nominal coverage).
Treat it as descriptive because repeated runs on a shared host can be
correlated. The median paired reduction on Beamer clean builds was
1.07% when the smaller-frame release ran before the baseline and 2.84%
when it ran after the baseline. In the three-release repeat, `3f0ade4f`
itself beat `d6358166` by 0.36% in the median Beamer clean pair. The
smaller frames saved 2.19% against the same control in that repeat.

In eight separate Beamer clean comparisons the smaller frame cut user
instructions by 1.39% in the median pair, but user cycles rose 0.63%.
Adding only the frame flag and reset from `3f0ade4f` to `d6358166`
increased the instruction count by 0.007%. The rest of the original
change added 0.34%. Moving the definition reader out of line changed
the generated assignment code and cut instructions by 0.49% against
`3f0ade4f` without a clear cycle saving. These controls leave the
original slowdown partly unexplained.

With the live clock, first use changed by −22.28 ms (−0.66%, 16/24
faster, range −291.62 to +288.68 ms). Warm clean builds changed by
−3.78 ms (14/24 faster). Edits saved 2.28 ms at the median but cost
4.98 ms more on average. In 32 more live ACM pairs the median edit
cost rose 0.86 ms and the mean rose 29.56 ms.

## Repeated expansions during format creation on 2026-12-31

The first PDF arrived **719 ms sooner** in the median pair. The new
release won all 24 pairs by 536–944 ms, with a mean saving of 734 ms.
The median paired reduction was 17.26% in both wall and CPU time. It was
17.60% in wall time with the baseline first and 16.70% in the opposite order.
The 95th percentile dropped from 4,300 to 3,577 ms. First use still
takes over three seconds on this machine.

| Project | Baseline (ms) | New (ms) | Median paired change (ms) |
| --- | ---: | ---: | ---: |
| PGFPlots | 4,101 (4,064–4,191) | 3,377 (3,233–3,453) | −729 |
| Beamer | 4,258 (4,174–4,355) | 3,554 (3,471–3,595) | −725 |
| ACM | 4,177 (4,110–4,262) | 3,418 (3,327–3,514) | −749 |
| REVTeX | 4,039 (3,898–4,250) | 3,319 (3,250–3,478) | −687 |

The table shows medians and ranges from six alternating pairs per project.
The baseline release at `4762cf7c` has the same compiler sources and
assets as `d6358166`. Both Blood 0.0.23 releases ran on one logical
CPU of a shared Linux x86-64 VM with eight AMD EPYC-Rome vCPUs. Each
`latech build main.tex --texlive-root …` ran from launch to exit with
a fresh home, XDG directories, TeX user tree, Latech cache and project
copy. Installed TeX Live files and OS caches remained available.

A profile of stock format creation put 20.5% of sampled user cycles
in macro argument handling and 16.0% in token expansion. Sampling
every 4,096 charged tokens traced 96% of the samples to the LaTeX3
Unicode table setup. Expanding one temporary comma list 192,403 times
accounted for 93.6 million of the 485.7 million token charges.

CVM now remembers up to 64 expanded definitions during bootstrap.
It checks the exact macro suffix, character argument, escape character
and reachable command bindings, including skipped branches. Operations
that may read mutable registers or have side effects use the full scan.
A hit still charges the original token budget and stores a new definition
in the current scope. The table adds 52 KiB to the VM and expires with
it. During one capture 183,413 hits avoided rescanning 88.3 million
tokens. The token charges and pool size stayed the same.

In two separate pairs, format creation used 20.4% and 21.1% fewer
user cycles. Both pairs used 21.3% fewer instructions. All four
format images from that minute matched byte for byte.

Each first build was followed by a clean build with warm caches and a
real source edit with auxiliary files retained. Median paired wall times
rose 0.60% for clean builds and 1.30% for edits. Beamer clean builds
rose 3.10% and ACM clean builds rose 3.86%. All six ACM edits were slower.
Two lost 184 and 193 ms when only the new release crossed a second
boundary between the clean build and edit, as confirmed by PDF timestamps.
The four other losses ranged from 1 to 9 ms.

With the document clock fixed, 12 more pairs per project gave pooled
median increases of 5.56 ms (1.79%) for warm clean builds and 0.63 ms
(1.07%) for edits. Beamer clean builds cost 9.25 ms more. In 32 more
pairs on a second CPU, Beamer clean builds again slowed down, by
14.59 ms (3.21%) in the median pair. The new release won 8 of 32.
The penalty varied with order, from 0.25% with the baseline first
to 4.32% with the new release first. Median CPU time rose 2.80%.
Beamer edits split 15 wins to 17 losses. ACM edits split evenly,
with a median increase of 0.35 ms. The warm Beamer slowdown appeared
in all three runs, though its size remains uncertain. In four further
pairs, clean Beamer builds used a median 0.35% more instructions and
3.56% more user cycles. The cycle changes ranged from −4% to +19%.
Those counts leave most of the slowdown unexplained.

Both releases read each other's formats. Moving the clock forward
one second forced both to recapture the ACM preamble. A minute forced
all four projects to recapture. Pass counts, native BibTeX runs and
diagnostics agreed. PDFs matched apart from ACM timestamps and the
XMP instance ID, and matched byte for byte with the clock fixed.
Text, links and 144 dpi renders agreed. All 21,738 comparisons across
125 macro inputs matched on status, token charges and output. They
include rebinding `\relax`, which a pending conditional can insert
even if the definition never mentions it.

## First builds with fewer calls to the slow token reader on 2026-12-31

The median paired saving was **173 ms (4.04%)** across 24 pairs of
builds with empty user caches. The new release won 19 pairs. It saved
4.04% with the old release first and 3.35% with the order reversed.
The median paired CPU saving was 3.73%. Beamer showed no clear improvement.

| Project | Previous (ms) | New (ms) | Median paired change (ms) | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| PGFPlots | 4,282 (4,211–4,387) | 4,082 (4,014–4,204) | −205 | 6/6 |
| Beamer | 4,376 (4,290–4,505) | 4,370 (4,191–4,447) | +2 | 3/6 |
| ACM | 4,275 (4,201–4,634) | 4,189 (4,081–4,329) | −142 | 6/6 |
| REVTeX | 4,179 (4,054–4,265) | 4,055 (4,009–4,172) | −138 | 4/6 |

Each row shows medians and ranges for six alternating pairs against
`ede0abed`. The paired column takes the median of the individual time
differences. Each new user built the same unmodified gallery project
with `latech build main.tex --texlive-root …`. The clock ran from process
launch through PDF publication and exit. Each sample started with a fresh
home, XDG directories, TeX user tree, Latech cache and output directory.
Installed TeX Live files and OS caches remained available. Blood 0.0.23
release builds ran on one logical CPU of a shared Linux x86-64 VM with
eight AMD EPYC-Rome vCPUs. Individual pairs ranged from 331 ms faster to
157 ms slower. First use still takes about four seconds.

During a separate format capture, 48.5 million of 96.4 million calls to
CVM's slow token reader started on an exhausted token frame. The fast
reader now pops those frames and continues with the next token, reducing
calls to the slow reader to 56.0 million. File boundaries, outer-command
handling across frames and the shipout end marker still follow the
original paths. Both versions charged 485,710,820 tokens at 14:07 UTC and
485,710,823 at 14:28 UTC on the same day.

In two separate pairs, format creation used 5.0% and 5.9% fewer user
cycles despite executing 2.3% more instructions. The slow reader's
share of sampled cycles fell from 14.7% to 8.2%. Some work moved into
callers. Two separate PGFPlots first builds used 3.5% and 3.4% fewer
user cycles. Their warm and edited controls executed about 3% more
instructions, with mixed cycle counts.

The new release won 12 of 24 warm clean builds and 12 of 24 edits. In
three ACM pairs, the recorded launch times suggest only the new release
crossed a second boundary before the edit. The ACM edit median rose from
96 to 259 ms. Advancing the clock by one second forced both releases to
recapture the ACM preamble. A minute forced all four projects to do so.
No measured sample was removed. With the clock fixed, 12 additional pairs
per project gave pooled median changes of +0.18% for warm builds and
+0.16% for edits. REVTeX edits rose 0.41 ms in those controls, with six
wins per side. These runs show no reliable overall warm or edit benefit.

Both releases read each other's formats. Format bytes agreed apart from
the minute register. All 144 primary builds matched on diagnostics,
passes and bibliography runs. REVTeX took three passes and two native
BibTeX runs from clean sources, then one pass after the edit. The PDFs
agreed apart from ACM timestamps and the XMP instance ID. They matched
byte for byte at a fixed clock. Rendered pages at 144 dpi, text and
link destinations matched. All 9,079 budget comparisons on 118 macro
inputs agreed on status, charged tokens and output. Another 168 reader
checks covered frame boundaries, including the shipout marker.

## First PDF with empty user caches on 2026-12-31

Across 24 paired first builds, the median saving was **114 ms**. The median
of the paired percentage reductions was **2.64%**. The new build finished
first in 21 pairs, including seven of eight in each of three batches.
First use still takes about four seconds. The table shows median wall time
and range in milliseconds for six pairs per project against `6507b656`.

| Project | Previous (ms) | New (ms) | Faster pairs |
| --- | ---: | ---: | ---: |
| PGFPlots | 4,398 (4,300–4,466) | 4,200 (4,066–4,339) | 6/6 |
| Beamer | 4,459 (4,339–4,732) | 4,407 (4,328–4,576) | 4/6 |
| ACM | 4,384 (4,280–4,418) | 4,281 (4,253–4,394) | 6/6 |
| REVTeX | 4,283 (4,204–4,529) | 4,181 (4,015–4,366) | 5/6 |

In a separate PGFPlots profile, CVM setup took 4.62 s of the 5.35 s
command. During stock format creation, 19% of sampled user cycles went
to macro argument processing, 16% to the slow token reader and 13% to
braced groups.

CVM now copies a flat argument directly when a braced group contains
only a forwarded parameter such as `{#1}`. This handled 11.1 million of
23.5 million groups during format creation. Nested groups, outer commands,
forbidden paragraph breaks and scans near resource limits still use the
ordinary scanner. Both releases charged 485,710,823 tokens. In two
separate pairs, format creation executed 4.3% fewer user instructions.

Blood 0.0.23 release builds alternated order on one logical CPU of a shared
Linux x86-64 VM with eight AMD EPYC-Rome vCPUs. Each sample timed a new
`latech build main.tex --texlive-root …` process through exit, including
format creation, all passes and PDF publication. Each started with fresh
gallery inputs and an empty home, XDG cache, user TeX tree and Latech cache.
Installed TeX Live files and OS caches remained available. The median paired
reduction was 2.15% with the old release first and 3.35% with it second.
The small samples limit conclusions about individual projects.

Each user then built a fresh copy and edited it in place. The new build
won 14 of 24 warm pairs and 15 of 24 edits. Beamer warm medians rose
from 460 to 468 ms. ACM edits ranged from 82 to 259 ms. Advancing the
clock by one second prevented preamble reuse in both releases for ACM.
With a fixed clock and 24 additional pairs per project, the median paired
time rose 0.41% for warm builds and 0.69% for edits across the four
projects. A small warm cost remains possible.

Both releases created the format on first use and reused it unchanged.
Format contents agreed apart from the minute of day. Pass counts and
diagnostics matched, including three passes and two native BibTeX runs
for REVTeX. Rendered pages, text, references and links matched. The only
PDF differences were ACM timestamps and the XMP instance ID. With the
clock fixed, the PDFs matched byte for byte. Varying token budgets on 17
macro examples gave the same status, token charges and output in all
1,123 comparisons.

## First PDF export after LSP diagnostics on 2026-12-29

The [research paper](LSP-SOURCE.md#export-the-research-paper) took
**218 ms instead of 528 ms** for the first one-pass export. That PDF
still had unresolved references. The first export with bibliography and
stable references took **521 ms instead of 876 ms**. Both commands
finished sooner in all six pairs, including when adding the time to open
the paper and finish diagnostics.

Five instrumented runs of `668aa9e7` spent a median 332 ms (309–351)
executing 11,942,324 preamble tokens, 61% of the first one-pass command.
The body took 118 ms, format loading 35 ms and painting 9 ms. Diagnostics
had already executed and saved the preamble. In `a0b068c1` the PDF worker
can read that snapshot. An overlapping edit can temporarily require a
second copy.

This requires a native preamble that diagnostics retained after more than
two million tokens. Set both `maxTokens` and `maxPdfTokens` to 32 million
to reproduce the paper run. A larger PDF budget alone bypasses reuse.
The command loads the format and checks its identity, the profile revision
and the root document generation. Each pass rechecks the recorded inputs
before resuming. A mismatch falls back to fresh execution. The server
still runs the body, handles generated files and bibliography, loads fonts,
paints the PDF and validates publication.

| Time in ms | Before (`668aa9e7`) | After (`a0b068c1`) |
| --- | ---: | ---: |
| Paper open, one-pass setting | 701 (655–762) | 717 (672–765) |
| First body edit before export | 320 (316–355) | 316 (302–354) |
| Next two body edits | 321 (315–341) | 317 (303–343) |
| First unsaved chapter edit | 317 (308–348) | 325 (315–337) |
| Next two chapter edits | 317 (312–325) | 313 (301–319) |
| First one-pass export | 528 (497–574) | 218 (209–243) |
| Open plus first one-pass export | 1227 (1177–1336) | 933 (911–989) |
| Repeat one-pass export | 514 (499–575) | 192 (183–205) |
| Body edit after repeat | 321 (304–341) | 313 (302–331) |
| One-pass export after edit | 534 (482–566) | 197 (183–203) |
| Paper open, automatic reruns | 684 (667–709) | 723 (687–760) |
| First three-pass export | 876 (849–1009) | 521 (502–665) |
| Open plus first three-pass export | 1567 (1531–1691) | 1243 (1192–1425) |
| Three-pass export after edit | 808 (770–919) | 496 (459–527) |
| Small article open | 229 (226–235) | 228 (220–242) |
| Small article edit before export | 191 (186–218) | 194 (191–201) |
| Small article first one-pass export | 87 (79–92) | 83 (75–96) |
| Small article repeat one-pass export | 64 (61–77) | 66 (61–70) |
| Small article one-pass export after edit | 63 (62–67) | 69 (63–76) |
| Small article automatic reruns | 123 (117–137) | 124 (114–136) |
| Small article automatic reruns after edit | 103 (95–120) | 105 (97–115) |

Each row shows the median (range) of six alternating pairs of fresh
release servers on the [same setup](#automatic-lsp-diagnostics-on-2026-12-29).
The client timed commands through the decoded reply and diagnostics
through `latech/sourceDiagnosticsComplete`, including the 150 ms debounce.
Sums add both intervals within each session. Repeat commands kept AUX
and OUT and removed the PDF. The next command followed an unsaved body
edit. The two follow-up edits use each session’s median. Sample standard
deviation for the first export fell from 29 to 13 ms for one pass and
rose from 59 to 64 ms for three passes.

Opening took longer in all six automatic export pairs. Across those
and 12 more identical opens preceding edit-only sessions, the medians
were 690 and 691 ms. Five separate pairs with `perf stat` showed a small
cost on open (3.167 to 3.203 billion user-mode instructions) and the
first body edit (871 to 880 million). The first one-pass command fell
from 3.149 to 1.079 billion and the three-pass command from 4.718 to
2.578 billion. Opening plus one-pass export fell from 6.315 to 4.282
billion. The small article spent only 1 ms in the preamble and retained
no diagnostic snapshot. Its edited one-pass export took longer in five
pairs and rose from 404 to 407 million instructions.

| Server memory in MiB | Peak before | Peak after | Resident before | Resident after |
| --- | ---: | ---: | ---: | ---: |
| Paper open | 99.0 | 99.1 | 88.8 | 88.8 |
| After 24 edits | 104.3 | 104.3 | 103.7 | 103.7 |
| First one-pass export | 151.1 | 149.5 | 150.0 | 148.3 |
| Edited one-pass export | 171.3 | 163.9 | 170.2 | 162.6 |
| First three-pass export | 186.6 | 161.9 | 183.3 | 159.9 |
| Edited three-pass export | 202.5 | 175.7 | 199.0 | 173.7 |
| First small article export | 92.6 | 92.7 | 92.1 | 92.1 |

Peak is the median high-water mark through the reply. Resident memory
is sampled at completion. The [24-edit sequence](#lsp-preamble-memory-on-2026-12-29)
ended with six body edits during which resident memory varied by at most
16 KiB per session on both builds.

Complete framed sessions and all PDF, AUX and OUT files matched byte for
byte across 94 release pairs, including three pilot pairs excluded from
timings. The CLI reproduced the stable PDFs and auxiliary files. Checks
included changed or missing preamble inputs, replaced and corrupt formats,
AUX and BBL changes between passes, unequal token budgets, overlapping
edits, cancellation and errors in unsaved chapters.

A separate check of the previous memory change (`ab0fb87d` to the source
in `668aa9e7`) found no repeatable one-pass slowdown. Twelve pairs gave
543 ms (484–596) before and 532 ms (508–627) after. Paired differences
ranged from −33 to +94 ms and eight were faster. Both used about 3.149
billion instructions in five separate pairs.

## LSP preamble memory on 2026-12-29

Peak memory on opening the [research paper](LSP-SOURCE.md#export-the-research-paper)
fell from **109.2 to 99.0 MiB**. A separate allocation trace showed that
saving the preamble allocated 32.8 MiB in 17 ms, including 10.3 MiB for
copies of tokens and source text already in the loaded format. The server
now checks those values at capture and restores them from the same format
on each resume. A format identity mismatch forces a fresh job.

| Server memory in MiB | Before (`ab0fb87d`) | After (`cba42819`) |
| --- | ---: | ---: |
| Open paper, peak | 109.2 (108.6–109.4) | 99.0 (98.8–99.0) |
| Open paper, resident | 99.1 (98.6–99.2) | 88.7 (88.6–88.8) |
| First body edit, peak | 111.5 (111.1–111.6) | 101.3 (101.2–101.4) |
| After 24 edits, peak | 114.7 (114.3–117.9) | 104.8 (104.6–105.0) |
| After 24 edits, resident | 114.0 (113.6–117.3) | 104.2 (103.9–104.3) |
| First three-pass export, peak | 206.8 (206.6–206.9) | 186.3 (186.1–186.4) |
| Edited export, peak | 216.8 (216.3–217.1) | 201.6 (201.5–201.7) |

| Time in ms | Before | After |
| --- | ---: | ---: |
| Open paper | 712 (651–746) | 707 (687–789) |
| First body edit | 322 (312–355) | 322 (311–345) |
| Repeated body edits | 323 (312–336) | 319 (305–332) |
| First unsaved chapter edit | 319 (293–338) | 314 (300–327) |
| Repeated chapter edits | 320 (307–336) | 312 (301–326) |
| Small article edit after export | 194 (185–201) | 197 (192–208) |
| Paper edit after export | 325 (316–337) | 317 (307–334) |
| One-pass export | 552 (511–610) | 524 (512–545) |
| First three-pass export | 879 (853–921) | 867 (829–923) |
| Three-pass export after edit | 830 (783–865) | 824 (758–870) |

These are medians (ranges) for six alternating pairs of fresh release
servers per case using the [setup below](#automatic-lsp-diagnostics-on-2026-12-29).
Diagnostic times include the 150 ms debounce. The first body and chapter
edits followed open directly, before any export. Repeated edits
use each session’s median for edits two and three. The 24-edit sessions
changed the body 12 times, replaced the title six times, then changed the
body six more times. Peak is the server’s high-water mark through each
reply. Resident memory is sampled at completion.

Memory fell in all six paper pairs. Opening time varied too much to claim
a speedup. In six separate pairs, median user-mode instructions rose from
3.161 to 3.166 billion on open and from 4.715 to 4.722 billion for the
edited export. The first body edit stayed near 870 million. Five of six
small article edits took longer despite similar instruction counts.

The longer first replacement in the 24-edit sessions took 311 ms (302–339)
before and 321 ms (307–338) after. Ten follow-up pairs split evenly, with
paired changes from −37 to +22 ms. Median minor page faults fell from
about 26,882 to 24,249 on open and rose from 3,391 to 3,395 on the first edit.

Complete framed replies and PDF, AUX and OUT files matched byte for byte.
Automatic exports needed three passes before and after the edit. The CLI
reproduced the same files. Checks covered changed inputs, a truncated
and restored format, macro lookahead, unsaved chapter errors, navigation
and budget recovery.

## Automatic LSP diagnostics on 2026-12-29

On the [research paper](LSP-SOURCE.md#export-the-research-paper), automatic
diagnostics after an unsaved body edit took **325 ms** instead of 620 ms.
All six root edits and all six chapter edits finished sooner. Opening
the paper took 10 ms longer at the median and raised peak server memory
from 74.7 to 109.2 MiB. The small article saw little change.

| Time to `latech/sourceDiagnosticsComplete` | Before (`e675449d`) | After (`ab86e518`) |
| --- | ---: | ---: |
| Paper, open | 673 ms (654–693) | 683 ms (677–703) |
| Paper, edit after export | 620 ms (606–660) | 325 ms (306–349) |
| Paper with unsaved chapter, open | 663 ms (648–691) | 687 ms (671–715) |
| Edit chapter without exporting | 634 ms (607–657) | 318 ms (305–320) |
| Small article, open | 226 ms (220–235) | 229 ms (223–245) |
| Small article, edit after export | 193 ms (191–196) | 190 ms (186–198) |

The table gives medians and ranges for six alternating pairs of fresh
release servers per case on an AMD EPYC-Rome Linux VM. Each server used
the same two virtual CPUs, Blood 0.0.23, TeX Live 2025 inputs, saved
format and a limit of 32 million tokens. A framed stdio client timed each
notification from sending the open or change through decoding the
completion message, including the 150 ms debounce. The root edit changed
“A short paragraph” to “Our short paragraph” after the first export,
keeping its AUX and OUT. The chapter edit moved two warnings in an
unsaved CRLF buffer. The small article changed “Hello” to “Welcome”.

A separate instrumented baseline spent 326 of 475 ms after the debounce
executing 11.94 million preamble tokens on the root edit. The small
article spent 1 ms on 5,283 tokens. The native diagnostics worker can keep
one snapshot for preambles exceeding two million tokens. Reuse requires
identical physical lines through TeX's last read, including lookahead,
and matching results for every recorded input query. The source map allows
1 MiB of growth. A change beyond that reserve or a length change after a
root file-size query starts a fresh job. A hit still runs the body and
rebuilds diagnostics and definitions with the original resource limits.

In six separate pairs, median user-mode instructions rose from 3.130 to
3.162 billion on open and fell from 2.961 billion to 860 million on the
root edit. Median peak memory through the chapter edit rose from 78.0 to
111.5 MiB. Through the second paper export it rose from 188.3 to
216.4 MiB. The small article stayed near 100 MiB through both exports.

| Paper export after diagnostics | Before | After |
| --- | ---: | ---: |
| First, one pass | 526 ms (500–566) | 530 ms (496–549) |
| First, three passes | 871 ms (822–942) | 859 ms (804–931) |
| Unsaved edit, three passes | 799 ms (781–898) | 830 ms (786–914) |

The same client timed each command through the complete reply. Five of
six edited exports took longer, with paired changes from −62 to +126 ms.
In six separate pairs, median user-mode instructions for the edited
export fell slightly from 4.728 to 4.715 billion. A small export slowdown
remains possible.

Summing the two measured intervals for each edit and its export gave a
median of 1,436 ms before and 1,144 ms after, lower in all six pairs.
Complete framed sessions and every PDF, AUX and OUT matched byte for byte.
Both servers reported 12 compiler diagnostics on opening the paper and
three after the edit. Both three-pass exports returned 73 warnings and
239 log messages. The one-pass export still had unresolved references.
Separate checks covered macro lookahead, changed disk and overlay inputs,
resource limits, error recovery, UTF-16 positions and definition lookup.

## LSP PDF exports on 2026-12-29

The [research paper](LSP-SOURCE.md#export-the-research-paper) took about
half a second less to export when the server reused the TeX preamble
within one `latech.compile` command. Both builds ran three passes and
processed the bibliography twice. The single-pass control was slower.

| Export | Before (`33e74c7b`) | After (`4cf81f8f`) | Median change |
| --- | ---: | ---: | ---: |
| First export, no AUX or OUT | 1,719 ms (1,639–1,875) | 1,161 ms (1,151–1,259) | −32.4% |
| Unsaved body edit, previous AUX and OUT | 1,718 ms (1,665–1,795) | 1,130 ms (1,041–1,260) | −34.2% |
| First export with `maxPdfPasses: 1` | 773 ms (749–802) | 833 ms (819–898) | +7.8% |

Each row gives the median and range of six release pairs with alternating
server order. All six pairs in each row moved in the same direction.
Median peak server memory rose from 140 to 171 MiB through the first
three-pass export and from 151 to 187 MiB through the edit. These process
high-water marks include automatic diagnostics. Single-pass exports skip
capture.

The Python client used framed stdio on a shared eight-CPU Linux x86-64
AMD EPYC-Rome VM with Blood 0.0.23 and TeX Live 2025. Each side started
a fresh server with the same saved format and warm OS file cache.
The [source profile](LSP-SOURCE.md#export-the-research-paper) allowed
32 million tokens for both analysis and export, with a six-pass limit
except in the control. After the first export the client changed
“A short paragraph” to “Our short paragraph” in memory and removed the PDF.
Timing began after `latech/sourceDiagnosticsComplete` and covered sending
the command through decoding the response. It excludes server startup,
format creation and automatic analysis.

First-export median server CPU time fell from 1,700 to 1,140 ms.
A separate file trace showed that validation still reopened the packages
on both reruns. The server avoided repeating TeX execution for those
inputs. It still processed the body and painted the final pages.

Every pair matched on PDF, AUX and OUT bytes, diagnostics and the complete
command response. Each three-pass export returned 73 warnings and 239 log
messages with matching locations. Separate documents that checked for
the AUX or BBL in the preamble saw each file appear on a later pass.
The server also preserved prior output on cancellation before publication,
profile changes, token exhaustion and failure to stabilize within two passes.

### Independent export measurements

A second run used the same release binaries and format on the same VM.
The client and server shared two fixed virtual CPUs. Server order
alternated within each workload. PDF, AUX and OUT bytes and all response
fields matched within every timed pair.

| Export | Pairs | Before, median (range) | After, median (range) | Median peak server memory |
| --- | ---: | ---: | ---: | ---: |
| First, three passes | 6 | 1,735 ms (1,643–1,800) | 1,193 ms (1,144–1,227) | 141 to 172 MiB |
| Unsaved edit, three passes | 6 | 1,691 ms (1,663–1,715) | 1,104 ms (1,062–1,245) | 159 to 188 MiB |
| First, one pass | 12 | 782 ms (750–831) | 844 ms (803–877) | 126 to 127 MiB |

Both three-pass exports improved in every pair. The one-pass command
slowed in all 12 pairs, by a median of 52 ms per pair. Its PDF still had
unresolved references in both builds.

Automatic diagnostics precede the timed command and include debounce.
On opening the one-pass project, the median changed from 683 ms (655–731)
to 682 ms (658–762). After the unsaved edit in the three-pass sessions,
diagnostics took longer in all six pairs. The median rose from 635 ms
(610–649) to 674 ms (634–684).

Most of the extra work in the one-pass command came after publication.
In six separate pairs, Linux `perf stat` counted a median of 5.742 billion
user-mode instructions before the change and 6.174 billion after it.
In another six pairs, counting from the first filesystem notification
that the PDF existed through the reply gave 2.669 and 3.090 billion.
Notification and counter startup delays make this split approximate.

An instruction profile pointed to repeated line indexing and UTF-16
conversion while the server built source locations for the reply.
The compiler emitted different code for the character loop in each build.
The profile does not establish how much each change cost. These results
cover one paper with hundreds of log messages and warnings.

### Reusing line indexes in the export reply

Reusing line indexes cut median one-pass export time by 33%, reversing
the earlier slowdown. Locations in the same reply now share each source
snapshot's line starts and UTF-16 counts.
The server retains up to 64 indexes with at most 4 MiB of index buffers.
It computes other locations on demand and drops all indexes after the reply.

| Export | Before (`aed89e92`) | After (`5fb58e95`) | Median peak server memory |
| --- | ---: | ---: | ---: |
| First, one pass | 834 ms (822–919) | 556 ms (529–620) | 126.9 to 126.8 MiB |
| First, three passes | 1,168 ms (1,144–1,274) | 865 ms (835–896) | 172.5 to 172.4 MiB |
| Unsaved edit, three passes | 1,113 ms (1,075–1,220) | 838 ms (789–860) | 188.3 to 188.1 MiB |

Each row gives the median and range of six alternating release pairs.
The client used the same paper, saved format, two virtual CPUs and timing
boundaries as the independent run. The archived baseline binary came from
the same Blood sources as `aed89e92`. All 18 commands finished sooner.
Peak memory includes earlier diagnostics and exports in the same process.
Automatic diagnostics after the edit took 617 ms (609–665) before and
639 ms (620–661) after, with mixed results across pairs.

Six separate one-pass pairs counted a median of 6.174 billion user-mode
instructions before and 3.184 billion after. In six more pairs, the
approximate count from PDF publication through the reply fell from
3.090 billion to 100 million. Almost all the remaining work precedes
publication. These measurements cover a paper with hundreds of source
locations per reply.

The complete framed diagnostics and command replies matched byte for
byte, as did each PDF, AUX and OUT. Both servers returned 239 log messages
and 85 warnings for one pass or 73 for three passes. The one-pass PDF
still had unresolved references. Separate checks matched UTF-16 ranges
after an emoji and an accented character on CRLF lines, links to unsaved
chapter warnings and errors, and warnings from 75 distinct included files.

## Command completion on 2026-12-29

Typing a backslash can bring up every command in scope. In the
[research paper](../examples/research-paper), that meant 875 suggestions
and a 200,708-byte JSON response. The server locates the command with a
binary search, sorts the names and writes each suggestion directly
into the reply. All suggestions share the same replacement range.

| Median over 28 pairs | `7ec11d25` | `33e74c7b` | Faster pairs |
| --- | ---: | ---: | ---: |
| First backslash | 2.621 ms | 1.634 ms | 28/28 |
| Same request after navigation and citation queries | 2.191 ms | 1.357 ms | 28/28 |
| Cursor after the backslash in an existing command | 2.026 ms | 1.313 ms | 28/28 |
| Two-character prefix `\r` | 144.6 µs | 132.7 µs | 21/28 |
| One match for `\ref` | 71.6 µs | 76.9 µs | 7/28 |

A Python client opened the root and two chapters in each fresh Blood
0.0.23 release server. Client and server shared logical CPU 6 on a Linux
x86-64 AMD EPYC-Rome virtual machine. Two warmup pairs preceded the
measured pairs. Build order alternated. Timings run from sending a request
through receipt of the complete body and exclude client JSON parsing
and display. Each session returned 36 identical response and notification
bodies for the same request order. Long lists benefited most.
The request for a single match was slower in this session.

Two separate runs checked shorter lists and late positions in a file.
Each used 18 alternating pairs after two warmup pairs.

- For each of ten command prefixes, the client sent ten requests.
  We averaged the ten median times in each session. The median of
  these averages fell from 101.2 to 87.6 µs. The new server was
  faster in 16 pairs.
  Repeated requests for `\ref` alone were close at 63.7 and 63.1 µs.
  All 152 response and notification bodies per session matched.
- Adding 600 paragraphs and a citation to the main file brought it to
  641 lines. Near the end of the file, label completion fell from
  117.7 to 95.0 µs and the six matches for `\re` took 118.6 µs,
  down from 141.2 µs. Both were faster in 17 pairs. Citation completion
  split evenly across the pairs. All 81 bodies per session matched.

## Fast Math symbol lookup on 2026-12-29

Fast Math looks up commands and Unicode symbols in 25 sorted tables.
Revision `6c3e85df` compares the leading UTF-8 byte first. Only keys
with the same leading byte need a full string comparison. All 1,916
table keys were nonempty and in byte order.

| Warm render, µs | Before | After | Median paired time saved | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| Compact | 3.124 | 2.908 | 5.1% | 17/20 |
| Mixed | 10.287 | 9.385 | 8.1% | 20/20 |
| Dense | 40.676 | 37.418 | 7.4% | 18/20 |
| Edited formula | 12.623 | 11.351 | 9.8% | 20/20 |
| Large | 845.912 | 804.603 | 4.7% | 18/20 |

The baseline used the package at `388377bc`. The two Blood 0.0.23 WASM
builds differed only in lookup. On a shared x86-64 Linux VM, 20 fresh
Node 26.15.1 processes ran on CPU 6 with the compile cache disabled.
Each process warmed both builds and alternated their order over eight
batches. The time columns give the median of the process medians.
The percentages use the change within each pair.

The first three rows use the [package workloads](../packages/latech-fast-math/bench/).
The edit row cycles through ten exponents in a fraction with a square
root, in inline and display mode. Large inputs include a sum of 64
fractions, a 16 by 8 matrix and 128 macro calls. Times cover complete
MathML strings and exclude browser layout. Across the 20 pairs, the
edited formula took 11.823–16.549 µs before and 10.753–13.183 µs after.

In 24 more pairs, each build ran in a fresh process with a warm
filesystem. Import and the first render together took a median 14.43 ms
before and 14.67 ms after, with the new build faster in 8 of 24 pairs.
The warm improvement did not carry over to startup in this run.

The module grew by 1,988 bytes to 826,902 bytes. All 63,029 inputs
from the [KaTeX comparison](BLOOD-SCRIPTS.md#fast-math-comparison)
retained the same MathML or error message and position in both native
and WASM builds. This checks equivalence to the prior Fast Math release.
The existing KaTeX differences remain open.

## Document outlines on 2026-12-29

The [language server](EDITOR.md#cancelling-document-requests) reuses the
current parse for document outlines up to 8 KiB. In the [research
paper](../examples/research-paper), a client opened the root and two
chapters, changed one unsaved chapter twelve times and requested all three
outlines after each edit. It also checked alias navigation, diagnostics
and workspace search.

| Median over 32 pairs | `6d7cc305` | `ebb13b1a` | Faster pairs |
| --- | ---: | ---: | ---: |
| Outline request, median of 36 per session | 135.6 µs | 93.8 µs | 32/32 |
| Whole session, including server startup and shutdown | 20.69 ms | 18.33 ms | 30/32 |

Both the client and the Blood 0.0.23 release server ran on CPU 6 of a
shared Linux x86-64 VM with a warm filesystem. Each pair alternated
which release ran first. All 87 decoded messages per session matched.
The median paired saving per outline was 40.4 µs. A separate 60-pair
run on CPU 5 measured 42.5 µs. With the same chapter padded to 8,193
bytes, both releases parsed it on the worker and timings were similar.
These measurements exclude compiler diagnostics and PDF export.

## Skipping conditional branches in CVM on 2026-12-29

CVM can now scan consecutive tokens in a skipped macro branch without
returning to the input stack for each token. Parameter substitution, outer
commands and token limits still use the ordinary scanner when needed.
Profiling the [Beamer slides](../examples/charging-slides/main.tex) found
11.6 million skipped tokens in 32.7 million token reads across two passes.

The table compares `8e866408` and `db6c7add` on those five slides. Each cell
shows median wall time in milliseconds with the observed range. The last
column counts pairs where the new build finished first.

| CPU placement | Previous (ms) | New (ms) | Faster pairs |
| --- | ---: | ---: | ---: |
| Pinned to CPU 6 | 497.7 (465.8–553.2) | 465.1 (431.5–521.9) | 14/16 |
| OS scheduling | 481.3 (463.6–502.3) | 471.3 (447.9–517.0) | 10/16 |

Each pair alternated build order within its CPU group on a shared Linux
x86-64 VM with eight AMD EPYC-Rome vCPUs. Blood 0.0.23 release builds ran
as fresh CLI processes with a fixed job clock and `--engine cvm --no-cache`.
Both reused their stock format and resumed the preamble on pass two.
All 64 PDFs were byte-identical. The median time saved per pair was
23.8 ms pinned and 8.6 ms under OS scheduling. The latter result varied
too much to establish a consistent gain. Separate body edits also showed
no clear improvement.

The two releases agreed byte for byte on 22 documents covering 62 pages.
Seven conditional examples at token budgets from 0 through 80 also
produced the same status, token count and output in all 567 comparisons.

## Native PDF streams on 2026-12-29

The native encoder can store a run of literal bytes inside a compressed
stream when fixed Huffman codes would cost more. This helps with Type 1
fonts, where a compressible header can precede a large block of binary data.

Compared with `0a856ab1`, the 16 PDFs in a local comparison used 71,989
fewer bytes in total. Of 238 Flate streams, 106 shrank and none grew.
All streams decoded to the same bytes. Poppler and MuPDF each produced
identical before and after pixels at 144 dpi on all 35 pages. Text, links,
page boxes, destinations and outlines also matched.

| Project | Previous bytes | New bytes | Bytes saved |
| --- | ---: | ---: | ---: |
| PGFPlots | 82,020 | 78,853 | 3,167 |
| Beamer | 94,842 | 92,279 | 2,563 |
| ACM | 185,726 | 179,336 | 6,390 |
| REVTeX | 197,679 | 190,161 | 7,518 |

Both release builds used Blood 0.0.23, a fixed job clock and
`--engine cvm --no-cache` on Linux. Scalar and AVX2 builds of the
encoder agreed on all 238 streams and 1,460 additional inputs and
compression levels. Both code paths ran on the same x86-64 host.

An earlier build showed a possible Beamer slowdown. It did not recur
in an independent repeat or in 32 alternating pairs with the integrated
build, half pinned to one logical CPU. Timings varied even between runs
of the same binary. These measurements establish the size reduction
only. The [gallery](showcase/README.md) records its own measured revision.

## TeX source snapshots on 2026-12-29

Blood copies large source strings at their actual length when it starts a
job from a saved format or preamble. The format reader can keep a validated
UTF-8 decompression buffer as the source text. The expander packs each
macro substitution into one word and can reuse a finished caller's space
when forwarding an argument.

These Linux x86-64 measurements compare `0022443b` with the same CLI after
the [TeX changes](https://github.com/leanderriefel/latech/commit/8cc9c8e79efdf2d25a9fdd2757d6889e19290377).
Each row shows medians per complete build. Allocated bytes include memory
released during the build. Peak RSS records the largest resident set.

| Example | Previous bytes | New bytes | Reduction | Allocation count | Peak RSS, KiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| `research-paper` | 274,576,614 | 253,586,507 | 7.64% | 292,462 → 292,332 | 97,748 → 95,376 |
| `lost-sample` | 291,108,995 | 273,834,463 | 5.93% | 327,461 → 327,252 | 106,440 → 105,716 |
| `hello` | 107,909,390 | 92,501,084 | 14.28% | 60,772 → 60,719 | 70,252 → 67,152 |

Both Blood 0.0.23 release builds ran on one logical CPU of an AMD EPYC-Rome.
Each process used `build --engine blood --no-cache`, the same stock pdfLaTeX
snapshot, a fixed UTC job clock and a fresh output path. The preamble and
finished PDF caches were off and the token limit was 512 million.
The first binary to run alternated across pairs. Blood counted allocations
in five pairs per example. GNU time measured peak RSS in seven separate
pairs per example without allocation profiling. All PDFs and diagnostics matched
within each example, including the three-pass paper with native BibTeX.
On both builds the ACM example warned about missing Libertine, Inconsolata
and newtxmath packages, and epstopdf reported disabled shell escape.

The memory result depends on the command. Seven pairs of single-pass
`source-pdf` jobs on Hello produced identical PDF and AUX bytes, with median
peak RSS of 39,092 and 39,104 KiB respectively. The saving on a two-pass
build did not carry over to that case. No elapsed time claim follows from
these measurements.

## CVM preamble reuse on 2026-12-29

The stock LaTeX kernel stores a creation timestamp before opening the main
source. Discarding the entire preamble each time that value changed made
ordinary edits pay for kernel and package work again. CVM can now update
the saved timestamp if the preamble left it unread. A direct date expansion
or a lookup of the stored value still makes a changed date invalidate the
snapshot. A changed minute, day, month or year can also require a restart.

Two Linux x86-64 release builds used the same [job clock](SOURCE-PDF.md#set-the-job-clock).
The first invalidated the preamble on every timestamp change. The second
refreshed the unused value. The article printed its date, time and kernel
timestamp in the body. The [PGFPlots example](../examples/charging-curve/main.tex)
used the original CSV data.

| Input | Clock | Invalidate, ms | Refresh, ms | Refresh faster |
| --- | --- | ---: | ---: | ---: |
| Article | Fixed | 15.602 | 15.437 | 6/12 |
| Article | Advance one second | 24.778 | 15.263 | 12/12 |
| PGFPlots | Fixed | 67.348 | 67.989 | 4/12 |
| PGFPlots | Advance one second | 247.874 | 67.978 | 12/12 |

Blood 0.0.23 built both versions. Each row gives median wall time over 12
alternating pairs after three warmup pairs on one logical CPU. Both sides
ran `latech build main.tex --engine cvm` with warm caches, timing and status
output enabled and `FORCE_SOURCE_DATE=1`. Each measured process executed
one TeX pass. The advancing runs incremented `SOURCE_DATE_EPOCH` within one
minute. All 48 measured pairs produced byte-identical PDFs. These runs
show no consistent gain with a fixed clock.

## Linux build result reuse on 2026-12-27

On the [research paper](../examples/research-paper/main.tex), an unchanged
`latech build` validated 282 paths and republished the PDF in **10.940 ms**
at the median, down 35.1%. Touching `refs.bib` still required three TeX
passes and about 1.5 seconds. The improvement applies to
[finished results](SOURCE-PDF.md#reuse-finished-builds). Body edits still
run TeX.

The baseline was `15b59782` and the candidate was `86223491`, integrated
as `32e12eae`. Both release binaries used Blood 0.0.23. The candidate checks
the result before parsing the TeX tree indexes and opens an explicit
format once. The runs alternated on one logical CPU of a shared eight-CPU
Linux x86-64 host with one Blood thread and an unprivileged user. Each
binary started with its own copy of the same prepared format and indexes.
Both used `LATECH_BUILD_CACHE=1` and `LATECH_TIMINGS=1`. Each scenario
excluded one warmup pair.

| Research paper scenario | Pairs | Baseline ms | Candidate ms | Median peak RSS in KiB, before → after |
| --- | ---: | ---: | ---: | ---: |
| Unchanged, no TeX passes | 20 | 16.855 (16.27–18.96) | 10.940 (10.62–13.05) | 12,494 → 9,236 |
| Touched `refs.bib`, three passes | 6 | 1496.010 (1437.49–1532.57) | 1498.415 (1467.43–1524.22) | 194,044 → 194,104 |
| Explicit `--format`, three passes | 6 | 1516.975 (1460.27–1567.45) | 1474.570 (1402.56–1494.16) | 195,136 → 194,008 |

Times are medians with ranges from the CLI's monotonic clock. They include
saving the result after publication when applicable and exclude process
startup and shutdown. With an explicit format, median setup fell from
105.91 to 75.73 ms. Total time ranges overlap for both three-pass cases.
All 70 invocations, including warmups, matched on stdout, diagnostics
apart from timings, and the two-page PDF with SHA-256
`43e1f062a22aede2d1a9080c2194ec0e4861b489ba89cce7dc22b4889b6f6f6d`.

### Memory checks

The [standard memory checks](#native-cli-memory-and-allocation-budgets)
disable the result cache. Both binaries passed all 35 compile and 10
format restore runs. Candidate peak RSS reached 14,405,632 bytes on
compile and 144,556,032 bytes on restore, just 144 KiB below the 138 MiB
restore limit. With caching enabled, five fresh `--format` runs each for
`main` and `book` produced no cache hits. Peak RSS fell from 148,213,760
to 144,334,848 bytes. The baseline exceeded the same limit on all ten
runs, the candidate on none. The PDFs matched the standard checks.

### Earlier changes to eligibility

These separate tests compared unchanged builds where only the candidate
could reuse the PDF. Each row gives the median of six runs per binary.

| Project | Change | Measured revisions | Baseline ms | Candidate ms |
| --- | --- | --- | ---: | ---: |
| `main` | Track observed clock values and validate the stock format | `2c473d81` → `0c8d888f` | 252.42 | 14.95 |
| `book` | Same as `main` | `2c473d81` → `0c8d888f` | 408.665 | 14.625 |
| `research-paper` | Track automatic BibTeX inputs | `aef95d8b` → `1ad7299e` | 1532.335 | 17.045 |

The clock and format changes landed as `f1876177` and `f6374f58`.
The bibliography change landed as `15b59782`. To observe the distinction
between a hit and a rebuild, run the
[local cache check](BLOOD-SCRIPTS.md#check-finished-build-reuse-on-linux).

## Linux benchmarks for 2d59d6a on 2026-12-25

The six standard builds had overlapping timing ranges on this host.
pdfLaTeX finished the PGFPlots paper, Beamer slides and ACM paper sooner
in every pair. The largest document favored Latech, but its extracted
math text differed. This run does not establish a general engine speedup.

The revision was `2d59d6ae4f0c8c2052ae42da0d83bb6b026a443a`.
The shared KVM guest had eight AMD EPYC-Rome vCPUs and 15.2 GiB of RAM.
It ran Ubuntu 26.04.1, Linux 7.0.0-38-generic, x86-64. Heavy jobs shared
an exclusive lock. Other users and the hypervisor could still affect the
results. All tables give medians with minimum and maximum in parentheses.
The ratio is the median of the left time divided by the right time within
each pair. Wins count pairs in which the right side finished sooner.
The order reversed on successive pairs. Small differences inside the
observed spread are inconclusive.

### Clean builds with warm formats

Each build started in a fresh directory with only the source files.
The timer covers all processes through PDF publication and exit. It
excludes copying inputs, checking output and one warmup pair per project.
Latech used the ordinary Rust 1.92.0 thin-LTO release with no optional
build cache. The reference used pdfTeX 1.40.28 from TeX Live 2025/Debian
with LaTeX2e 2025-11-01 and BibTeX 0.99d. Both used the same indexed
TeX Live tree. Verification used PyMuPDF 2.3 and Poppler 26.01.0.
The one-minute load average was 1.6 to 2.1 at the run boundaries.

| Project | pdfLaTeX ms | Latech ms | Ratio | Latech wins |
| --- | ---: | ---: | ---: | ---: |
| main | 152.9 (143.7-174.0) | 156.8 (150.1-164.3) | 0.99x | 3/6 |
| footnotes | 156.9 (151.9-171.1) | 156.8 (153.2-182.1) | 0.99x | 2/6 |
| alignments | 176.0 (161.1-206.2) | 173.8 (156.9-203.0) | 1.05x | 5/6 |
| book | 222.1 (202.8-228.5) | 203.4 (189.7-239.8) | 1.04x | 5/6 |
| longtable | 161.8 (152.2-178.1) | 175.3 (169.1-195.2) | 0.92x | 0/6 |
| research-paper | 1120.6 (1080.8-1143.7) | 1059.4 (1042.2-1107.1) | 1.06x | 5/6 |
| rain-gauge | 514.4 (506.4-595.8) | 569.1 (560.0-595.0) | 0.90x | 1/6 |
| charging-curve | 1155.4 (1090.3-1214.4) | 1372.0 (1310.3-1418.0) | 0.84x | 0/6 |
| charging-slides | 1489.5 (1447.0-1543.7) | 2112.9 (2085.6-2265.0) | 0.70x | 0/6 |
| lost-sample | 1196.0 (1147.6-1218.8) | 1770.7 (1684.0-1851.1) | 0.67x | 0/6 |

All 32 pages in these ten projects matched on every run. The checks
covered `pdftotext -layout`, page boxes and rotation, font names and
embedding, links, bookmarks and RGB pixels at 72 and 144 dpi. This permits
different PDF encodings. Both engines warned about missing Libertine,
Inconsolata and NewTX math packages for `lost-sample` and used fallback
fonts. Its seven Latech PDF hashes differed. The other nine projects
produced byte-identical Latech PDFs across runs.

Two projects matched on every check except extracted text. The strict
runner rejected `thermal-ring` during warmup. A separate run checked each
engine against its own warmup and compared the two fingerprints outside
the timer. The timings below describe those outputs only.

| Project | pdfLaTeX ms | Latech ms | Ratio | Latech wins |
| --- | ---: | ---: | ---: | ---: |
| thermal-ring | 907.0 (843.7-943.4) | 1132.9 (1089.5-1174.5) | 0.81x | 0/6 |
| 196-page book | 3039.6 (2909.7-3120.6) | 2681.0 (2627.1-2783.8) | 1.13x | 6/6 |

In `thermal-ring` the differences included delimiters and symbols in the
diagram. The local 521,982-byte book has 12 chapters and 72 numbered
displays. Latech preserved integral and summation symbols where the
reference extracted `R` and `P`. The two-pass probe had unsettled
references and was discarded. The book, `thermal-ring` and
`research-paper` took three TeX passes. Both papers ran BibTeX between
passes. All other projects took two TeX passes.

Separate `LATECH_TIMINGS=1` runs put setup at 93 of 174 ms for `main`.
For `charging-slides`, execution took 1,408 and 617 ms in the two passes.
Rendering and publication took 8 ms of 2,125 ms. In separate
`perf record -F 799 -e cycles:u` profiles, `next_expanded_token_in` and
`next_raw` together accounted for 21.5% of user cycles on the slides and
22.3% on `research-paper`. The profiles had 1,850 and 994 samples and
lost none. The larger builds spent most of their time executing TeX.

To check an existing comparison directory, run the Blood verifier. It checks
the recorded commands, input and PDF hashes, pass schedules, paired timings
and complete stored fingerprints. Add `--renderer` to independently compare
the full pages of each distinct PDF at 72 and 144 dpi. The verifier stages
private fixture copies and reports the Poppler version. It compares all
new frames to the first run rendered by the same tool. Historical PyMuPDF
fingerprints remain separate because the two engines can rasterize text
differently. With `--renderer`, you can add `--pdftotext` to recheck the
exact `pdftotext -layout` output against the stored layout digests. Both
programs are explicit, bounded external verification tools. Neither runs in
the compiler or library.

```sh
blood run latech.scripts.compare.main -- --from-run target/standard
blood run latech.scripts.compare.main -- --from-run target/papers --renderer /usr/bin/pdftoppm
blood run latech.scripts.compare.main -- --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --native-pdf docs/showcase/charging-curve/latech.pdf \
  --reference-pdf docs/showcase/charging-curve/pdflatex.pdf
```

The two-file command checks RGB equality and optionally layout equality.
Its JSON lists every page, resolution, width, height and SHA-256 digest of
the RGB samples. It also reports tool versions and layout hashes when
requested. This check covers neither link destinations nor fonts. A difference
or failed verification exits 1. Invalid option combinations exit 2.

To collect new paired timings, use the [local setup](#reproduce-the-comparison)
and a new output directory for each run. These examples use a split
installation. Set `TEXMFCNF` to the configuration for the shared indexed tree.

```sh
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.compare.main -- --cli target/release/latech --pairs 6 \
  --texlive-bin /usr/bin --renderer /usr/bin/pdftoppm \
  --pdftotext /usr/bin/pdftotext --output target/standard
blood run latech.scripts.compare.main -- --cli target/release/latech --pairs 6 \
  --texlive-bin /usr/bin --renderer /usr/bin/pdftoppm \
  --pdftotext /usr/bin/pdftotext --output target/papers \
  --projects rain-gauge charging-curve charging-slides lost-sample
```

<details>
<summary>SHA-256 digests for the Linux benchmarks</summary>

| Artifact | SHA-256 |
| --- | --- |
| Latech CLI | `66b10a9d57ddffd42d9509753e81598d4a18bf71afb8fa16eba2c5738e2ab89b` |
| pdfLaTeX | `66e620849de29cac371189d60d7a74a00c4f294b4dc5a8ea6668afcf8d33e9cd` |
| BibTeX | `7e288eda89cf6dae504ea22b81c0177499110fe3915c1c41096aa735daac7649` |
| pdftotext | `4f7ead0d77e5ed9016f7af415eabf65a3a9ff20d72e51c6d1437677895f3100f` |
| 196-page source | `e7e919fb47454882107f7f4305f7f937766b0bccd0982a950772f35b6796dbee` |

</details>

## Profile-guided CLI builds on 2026-12-24

The measurements below are from the pre-migration Rust baseline. The Blood
entry point (`blood run latech.scripts.optimized.main -- --output dist/latech`)
preserves the training and rebuild flow, targeting `latech.cli.main` once that
Blood CLI target is available. Historically, the builder recorded which code
runs while building example documents, then compiled again with those counts.
The source and the output did not change, and an ordinary release build was not
affected.

The baseline is `03a0325`. The candidate is `33dfcfb` built by the script. Eight
alternating pairs of clean default builds ran under the shared benchmark lock on
the 8-CPU host. Times are median wall milliseconds with ranges.

| Project | In training | Before | After | Paired |
| --- | --- | ---: | ---: | ---: |
| research-paper | no | 1142.5 (1077-1192) | 975.7 (945-1057) | 1.13x |
| book | no | 272.5 (253-296) | 230.2 (226-246) | 1.13x |
| charging-curve | no | 1750.3 (1680-1791) | 1484.6 (1410-1522) | 1.19x |
| charging-slides | no | 2458.1 (2351-2511) | 2086.7 (1987-2146) | 1.17x |
| rain-gauge | yes | 619.9 (598-670) | 534.6 (504-554) | 1.15x |
| thermal-ring | yes | 1230.4 (1182-1300) | 1094.6 (1038-1120) | 1.15x |

The candidate won 8/8 in every row. An ordinary build of `33dfcfb` stayed within
3% of the baseline, so the gain comes from the profile. Against that ordinary
build, edited builds with the opt-in cache improved 1.11x on `research-paper`
(5/6) and 1.17x on `charging-slides` (6/6).

Other commands did not become slower beyond noise in six pairs each. A long
native article compiled 1.10x faster (6/6). BibTeX with 5,000 entries (4/6),
token listing (4/6), source checks (3/6) and glyph images (3/6) had overlapping
ranges.

All 125 default parity cases matched the baseline. The executable shrank from
12,453,664 to 11,990,328 bytes. Its SHA-256 is `34fa7dc5e130e2ca…`, against
`bfe25320bc01192e…` for the ordinary build. The interpreter still limits these
builds, and its profile is flat.

Two allocator settings were tried and dropped. Huge pages made builds 6-19%
slower, and keeping freed memory gained about 1%.

## Opt-in build cache results, side-by-side passes and PGF clocks on 2026-12-23

These changes apply only with `LATECH_BUILD_CACHE=1`. A build whose inputs are
unchanged now republishes the stored PDF without starting an engine. An edited
build starts its later passes from the files that the previous build generated
and keeps each one only if the pass before it produced those same files. A
preamble checkpoint now records how PGF seeded its random numbers from the
clock, so a build in a later minute can use it.

The baseline is `03a0325` and the candidate is `33dfcfb` before its rebase, which
changed only Fast Math and this file. Alternating pairs ran under the shared
benchmark lock on the 8-CPU host. Both binaries used the opt-in cache. Times are
median wall milliseconds for a whole process, with ranges.

| Project | Edited before | Edited after | Paired | Unchanged before | Unchanged after | Paired |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| research-paper | 807.6 (793-865) | 528.2 (505-646) | 1.54x | 507.6 | 6.7 | 77.2x |
| rain-gauge | 436.9 (411-469) | 387.1 (370-403) | 1.14x | 388.1 | 5.4 | 71.7x |
| thermal-ring | 1292.4 (1224-1405) | 662.0 (610-741) | 1.96x | 634.6 | 7.3 | 87.6x |
| charging-curve | 1347.1 (1306-1373) | 912.4 (881-947) | 1.48x | 910.2 | 6.7 | 137.4x |
| charging-slides | 1868.2 (1812-3008) | 1173.2 (1112-1258) | 1.64x | 1089.4 | 6.3 | 173.5x |
| lost-sample | 1823.2 (1745-1912) | 1386.2 (1350-1434) | 1.31x | 1753.3 | 1399.4 | 1.29x |
| book | | | | 291.1 | 5.5 | 51.2x |

Every edited run changed the text of the document. The candidate won all eight
pairs in every row. `lost-sample` reads the exact time, so its result is never
stored and its output differs between any two runs, including two baseline runs.

With every run in a later minute, six pairs each, `research-paper` fell from
800.6 to 519.9 ms, `thermal-ring` from 1277.0 to 679.4, `charging-curve` from
2276.0 (2089-2390) to 940.3 (863-1038) and `charging-slides` from 2919.1
(2815-3033) to 1159.9 (1128-1269), all 6/6.

Passes that run together need more memory. An edited `research-paper` build
peaked at 469 MB, up from 167 MB. Loading the format, checking and decoding the
checkpoint, and one pass over the body now limit edited builds.

With a fixed clock, 125 default and 125 cached cases matched the baseline in PDF,
auxiliary files, messages and exit status. In 125 edited cases one differed only
in a PDF left behind by an earlier case. The CLI SHA-256 changed from
`520c6a303601bc79…` to `bfe25320bc01192e…`.

## Native math rendering and source TeX math lists on 2026-12-25

The bare expression renderer skips TeX engine setup for the subset of
inputs the bootstrap tokenizer can handle directly. More complex inputs use
the existing execution path. Layout records positions in a shared buffer
and writes the requested markup after placement. Each face can reuse
decoded outlines and a bounded amount of raster coverage. Reusing an
outline or coverage still consumes the original work budget.

These release runs compare `2d59d6a` with `e329e2b8` on an eight-CPU Linux
host with Rust 1.92. Each of seven alternating process pairs warmed the
inputs, calibrated the iteration count over eight milliseconds and took
the median of five measurements. Times are microseconds per batch with
ranges. All listed cases completed with matching output hashes, zero
errors and seven wins in seven pairs.

| Native library input | Before | After | Speedup |
| --- | ---: | ---: | ---: |
| 154 expressions, SVG and MathML | 7094.0 (6347.3-7819.4) | 1470.6 (1367.0-1978.1) | 4.82x |
| 154 expressions preceded by 12 macro definitions | 15401.9 (14441.5-18129.7) | 3114.0 (2885.3-3633.4) | 4.95x |
| Nested fractions and radicals, depth five | 630.8 (554.9-675.3) | 161.0 (146.7-196.7) | 3.92x |
| 12 × 12 matrix | 1230.0 (1073.4-1804.1) | 269.3 (262.6-429.9) | 4.57x |
| 24 aligned rows | 1233.3 (1085.0-1536.2) | 310.9 (279.0-395.1) | 3.97x |
| Labeled arrows and accents | 580.1 (553.7-819.8) | 142.0 (134.8-206.0) | 4.08x |
| CJK, already parsed font | 580.6 (565.3-856.5) | 15.7 (15.4-16.6) | 36.94x |
| CJK, retained uploaded bytes | 1684.4 (1621.6-2393.0) | 16.2 (15.4-20.5) | 104.14x |
| 154 expressions, repeated 48 px/em raster | 71877.0 (68746.3-77434.5) | 8018.1 (7740.2-10171.4) | 8.96x |
| 154 expressions, changing raster sizes near 48 px/em | 70156.3 (68042.3-71658.7) | 34356.6 (33719.3-36085.2) | 2.04x |
| Five complex formulas, changing sizes near 32 px/em | 11147.5 (8886.7-13340.4) | 7632.1 (6933.1-10683.0) | 1.46x |
| Five complex formulas at 200 px/em | 70446.9 (68162.6-74219.2) | 26911.1 (25712.8-29120.1) | 2.62x |

The CJK request using retained bytes used to parse the uploaded font on
every call. With an already parsed font on both sides, the remaining gain
comes largely from reusing glyph work. Repeating the same transforms
also benefits rasterization. Varying the size between batches exercises
fresh coverage. The 154-expression vector batch went from 33,817 allocation
calls to 3,169 and the matrix from 7,797 to 39.

An in-process comparison of the two vector formats against requesting
only one on the same candidate took 1.504 → 0.899 ms per 154 expressions
for MathML and 1.584 → 1.392 ms for SVG. Both won 13 of 13 alternating pairs.
The selected string, dimensions and source map matched for every input.

The CLI measurements below include process startup and writing the result.
An initial 11-pair source PDF run put the scripts case at 41.123 → 42.855 ms
with five wins. A follow-up pinned both programs to one CPU and ran 21
alternating pairs for every workload. Each source job typesets 850 horizontal
boxes with Computer Modern. The engine now keeps first-pass math material
in one buffer, reuses the packer's dimension checks and builds single-glyph
script boxes directly. The table shows median milliseconds and ranges.
Every output matched byte for byte.

| CLI input | Before | After | Wins |
| --- | ---: | ---: | ---: |
| Script boxes, PDF | 35.356 (34.138-44.689) | 34.163 (32.433-41.994) | 18/21 |
| Fractions, PDF | 44.592 (40.158-51.889) | 42.404 (39.612-46.998) | 15/21 |
| Fences, PDF | 46.552 (44.395-53.703) | 43.441 (40.668-54.625) | 19/21 |
| Plain math, PDF | 21.248 (20.004-24.251) | 20.807 (19.670-21.735) | 14/21 |
| Script boxes, DVI | 26.673 (21.867-34.403) | 23.510 (18.908-31.965) | 18/21 |
| Fractions, DVI | 29.310 (25.629-48.337) | 27.222 (24.774-42.836) | 19/21 |
| Fences, DVI | 29.632 (27.411-35.158) | 26.179 (24.593-35.592) | 20/21 |
| Plain math, DVI | 15.166 (13.576-22.121) | 14.622 (13.045-21.259) | 16/21 |
| Small example, SVG | 3.719 (3.537-4.644) | 3.745 (3.423-5.173) | 8/21 |
| Small example, MathML | 4.132 (3.622-5.528) | 4.269 (3.424-4.973) | 16/21 |
| Matrix, SVG | 6.774 (5.200-7.963) | 4.536 (3.316-5.129) | 21/21 |
| Matrix, MathML | 5.056 (4.552-7.422) | 3.185 (2.724-4.538) | 21/21 |
| Matrix, PNG | 23.044 (20.930-28.327) | 18.188 (16.960-20.849) | 21/21 |
| Aligned rows, SVG | 4.859 (4.086-6.454) | 3.270 (2.957-4.023) | 21/21 |
| 64-paragraph article, PDF | 10.543 (8.264-12.781) | 8.530 (7.558-12.371) | 18/21 |

Startup dominated the short vector examples and their timings overlapped.
The larger matrix and alignment cases consistently improved. The remaining
hot paths include SVG number formatting, MathML serialization and the rasterizer’s
edge tracing and sweeps for new transforms.

The differential corpus compared 54,009 vector and raster results across
three fonts, including source maps, raw pixels and 20,966 matched errors.
A separate article check compared 1,000 results, including 250 matched
errors. The source DVI checks included 1,024 generated formulas plus
operators, styles, accents, fences and malformed expressions.

### WebAssembly rendering

The full engine grew from 8,264,131 to 8,372,964 bytes. The new
`createLatechRenderer()` entry point loads 4,092,784 bytes for math and font
operations. The analysis module grew from 438,950 to 439,543 bytes.

In Node 26.15.1, the bridge now sends text without a JSON envelope when
the same limits can be enforced. Repeated short expressions can hit the
per-instance string cache. All other cases below add a changing numeric
suffix to avoid returning an earlier string. The following measurements
compare the two full engines in microseconds per call, with nine alternating
pairs, nine candidate wins on each row and matching outputs.

| Request | Before | After | Speedup |
| --- | ---: | ---: | ---: |
| Changing strings | 152.765 (143.346-179.400) | 34.786 (27.336-42.703) | 4.39x |
| Changing matrix | 2370.135 (2235.540-2651.639) | 502.910 (485.558-524.678) | 4.71x |
| Changing strings and 12 macros | 313.874 (285.583-334.689) | 52.172 (46.047-73.994) | 6.02x |
| Exact string repeats | 127.714 (122.793-131.995) | 0.548 (0.418-0.725) | 233.06x |
| SVG, MathML and source maps | 148.128 (144.972-155.027) | 50.928 (46.315-53.602) | 2.91x |
| RGBA and source maps at 16 px/em | 520.148 (495.705-572.944) | 125.570 (111.084-152.518) | 4.14x |
| Supplied CJK font and source map | 1836.523 (1788.842-1893.871) | 57.698 (49.638-95.214) | 31.83x |

In 15 fresh Node processes per module, loading from bytes already in memory
and producing the first fraction fell from 41.068 ms to 28.860 ms with the
full engine and 19.712 ms with the renderer. Both won all 15 pairs. Loading
alone rose from 18.259 to 19.744 ms for the full engine. The first raster
call immediately after that fraction also cost more, 2.187 to 6.701 ms.
When raster was the first operation, load plus raster fell from 43.225 ms
to 35.965 ms for the full engine (13/15) and 27.240 ms for the renderer
(15/15). Neither startup test includes network transfer or DOM rendering.

## Fast Math direct rendering of plain runs and macros on 2026-12-23

The Fast Math TypeScript renderer now writes most formulas in one pass. A run
of plain atoms, scripts, spacing, math choices and simple text goes straight to
MathML, and lists carry bit summaries of their shape instead of being scanned
again. Commands are resolved through a larger learned table. Macro expansion
copies source ranges into a new string and falls back to the token expander for
definitions it cannot copy. Common built-in macros have stored expansions, and
source positions are computed only for errors. After a formula has needed
expansion, the next 64 are searched for a macro before the first pass. Rare
commands, tables and symbol sets load when first used.

The caches are bounded and hold commands, symbols and one macro preamble. There
is no cache of whole formulas.

The baseline is `03a0325` and the candidate is `e40dc1d`. Alternating pairs ran
on a shared 8-CPU host with load 3.7-5.5, in Node 26.15.1 (seven pairs) and
headless Chromium 159 (five pairs). Times are median microseconds for each
formula, with ranges in parentheses for Node. "Insert" includes setting
`innerHTML`; "layout" also includes the browser's layout.

| Workload | Node `renderToString` before | After | Node | Chromium string | Insert | Layout |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| compact | 1.778 (1.71-2.24) | 0.335 (0.32-0.35) | 5.31x | 5.10x | 1.18x | 1.45x |
| mixed | 9.601 (9.31-9.96) | 1.401 (1.28-1.56) | 6.85x | 6.98x | 1.54x | 1.01x |
| dense | 51.39 (48.26-55.56) | 4.926 (4.75-5.45) | 10.43x | 11.19x | 1.59x | 1.05x |
| distinct | 23.83 (22.64-29.71) | 3.054 (2.91-3.30) | 7.80x | 9.20x | 1.46x | 1.09x |
| tables | 8.427 (8.24-9.07) | 2.298 (2.22-2.39) | 3.67x | 3.58x | 1.45x | 1.05x |
| grid | 441.6 (422.3-491.6) | 82.96 (77.41-92.82) | 5.32x | 4.83x | 1.27x | 0.97x |
| list | 1322.9 (1218.0-1359.3) | 102.8 (99.2-113.0) | 12.87x | 12.69x | 1.43x | 1.07x |
| spacing | 20.70 (19.66-22.79) | 2.267 (2.04-3.09) | 9.13x | 8.70x | 2.37x | 1.18x |
| macros | 19.79 (19.09-20.91) | 3.498 (3.33-3.58) | 5.66x | 5.25x | 1.90x | 1.24x |
| preamble | 125.9 (121.0-158.1) | 8.466 (8.14-9.66) | 14.87x | 14.09x | 3.59x | 1.41x |
| repeated | 826.6 (787.4-882.4) | 141.0 (139.8-146.3) | 5.86x | 5.91x | 1.88x | 1.07x |
| text | 7.800 (7.39-11.16) | 1.901 (1.81-2.12) | 4.10x | 4.21x | 1.69x | 1.04x |
| nested | 27.71 (26.37-29.82) | 2.882 (2.54-3.18) | 9.61x | 8.38x | 2.26x | 1.20x |
| features | 6.013 (5.65-6.67) | 1.217 (1.10-1.59) | 4.94x | 4.92x | 1.30x | 0.97x |
| errors | 10.74 (9.79-12.97) | 11.48 (10.42-12.55) | 0.94x | 1.26x | | |

Every valid workload was faster in all string and insert pairs. Rejected
formulas were slower in six of seven Node pairs and faster in all five Chromium
pairs. Most layout results are close to noise, and grid and features won only
two of five.

In 15 fresh Node processes, loading the module fell from 17.1 to 12.4 ms, the
first formula from 3.83 to 2.43 ms and the total from 29.1 to 19.4 ms, all
15/15. Importing the module and rendering 143 different formulas once fell from
48.0 to 34.2 ms over 21 runs. Chromium's import changed from 15.2 to 13.6 ms with
overlapping ranges. The emitted module grew from 518,368 to 604,842 bytes.

Outputs and errors, with positions, matched the baseline on a 61,976-formula
corpus and 400,000 random formulas. A further 1.2 million renders of random
macro sources, 461,659 expansion cases and 10,162 formulas around the macro work
limit also matched. The KaTeX 0.19.1 comparison matched 56,662 expression/mode
pairs and 6,367 rejections, and all 2,228 feature assertions passed. The module
SHA-256 changed from `d7807ac48b312870…` to `8b7132cdba34d153…`.

## Retained source jobs with a changing clock on 2026-12-25

The fixed clock in the December 24 measurements let the compiler reuse
saved state. Advancing the clock by a second between edits used to discard
that work. The compiler now compares the changes that TeX startup makes to
the loaded format at both times. It refreshes unobserved values on a copy
of the saved state. A read of a changed clock value, a changed input or a
different startup result can force an earlier restart.

Node 26.15.1 ran the release builds of `2d59d6a` and `6dba534` on a shared
eight-CPU host. Each case used three warm-up pairs followed by nine pairs
in alternating order. Times in milliseconds include the bridge and output
copy. Both arms retained the same stock pdfLaTeX format and received the
same edited article, input files, fonts and clock on each call.

| Edit | Before, median (range) | After, median (range) | Median paired | Wins |
| --- | ---: | ---: | ---: | ---: |
| One page, fixed clock | 16.7 (15.2–18.3) | 16.2 (15.3–18.8) | 0.98× | 3/9 |
| One page, new second | 116.8 (104.2–137.3) | 22.6 (21.1–26.9) | 4.94× | 9/9 |
| One page, new minute | 102.5 (97.4–121.0) | 26.3 (20.5–135.9) | 3.84× | 8/9 |
| 34 pages, near the start, new second | 343.2 (319.4–383.3) | 245.0 (224.9–270.7) | 1.41× | 9/9 |
| 34 pages, middle, new second | 345.2 (327.3–394.2) | 143.4 (137.0–170.2) | 2.41× | 9/9 |
| 34 pages, end, new second | 362.4 (323.3–443.2) | 34.8 (31.7–46.1) | 10.20× | 9/9 |
| Same end edit with reruns | 641.9 (581.9–684.1) | 46.2 (44.1–51.7) | 13.90× | 9/9 |
| Preamble edit, new second | 105.3 (97.5–118.1) | 107.6 (103.3–140.4) | 0.96× | 3/9 |

PDF or DVI bytes and job metadata matched across 264 calls. Another 120
random edits matched, including errors. One regression found during testing
involved a preamble that asked for the main file's size. An edit that
changes the size now invalidates that point even if all the text it read
is unchanged. After all 11 cases the WASM heaps measured 151.6 and 107.8 MiB.

Headless Chromium 159 also matched all 80 PDF results and their metadata.
With a new second between edits, the short job fell from 107.8 to 23.4 ms
and the 34-page end edit from 375.9 to 35.7 ms. Both won seven of seven
pairs. Native restoration of a persisted preamble also checks format startup.
In a separate test of that step alone, the median fell from 67.0 to 33.8 ms
in seven pairs. The checkpoint payload after the producer header, generated
auxiliary file, token counts and origins matched.

With the same module changes, diagnostics-only callers can also pass
`includeSymbols: false`. With nodes omitted on both sides, the median time
for an edit in `amsldoc` fell from 0.435 to 0.250 ms in 13 alternating pairs.
All 1,972 calls over six inputs returned matching diagnostics. Compressing
address relocations in stripped builds brought the full module from
8,264,131 to 8,007,394 bytes and the analyzer from 438,950 to 421,503 bytes.

Cold startup showed no consistent improvement. In nine fresh Node pairs,
importing the full module and analyzing the first 20,000 characters of
`amsldoc` took 78.9 and 86.0 ms. A repeat with 25 pairs measured 77.4 and
78.2 ms. With gzip the full module shrank by only 11,329 bytes. Pacing
the server at 20 Mbit/s with 20 ms per request gave 1,282 and 1,278 ms
for the full module and 152 and 148 ms for the analyzer in Chromium.

The Workbench comparison used the baseline WASM and adapter on both
sides to isolate editor changes. Checking 400 included files took eight
worker requests instead of 401. In five alternating Chromium pairs, the
median time after dispatch fell from 195.2 to 71.8 ms. A diagnostic during
a PDF build took 20.2 ms, down from 284.9 ms. Keystroke to paint in a
94 KiB file fell from 20.2 to 4.1 ms with the frame rate cap disabled.
All three won every pair. Opening a 434 KiB file was mixed at 109.3 and
103.7 ms. The two versions agreed on the PDF, saved project, diagnostic
text and editor state. All 35 screenshots in a separate session matched.
With the other Workbench changes in place, batching tab saves reduced the
median switch time in a 1,025-file project from 27.4 to 5.8 ms in five pairs.

## WASM analysis, incremental source jobs and an analysis-only module on 2026-12-24

An analysis now builds its syntax tree in one pass over interned names. It
returns packed rows, and the TypeScript decoder builds nodes, symbols and tokens
only when they are read. A separate analysis-only module serves editors.

With a retained format, a source job continues from an earlier job's state. It
resumes at the furthest captured point whose preceding text and recorded inputs
still match: the end of the preamble, the edited line or paragraph, or one of
several paragraphs that divide the document. Reruns within a job do the same.
Job messages use a compact table, and compressed page streams are reused.

The baseline is `03a0325` and the candidate is `cc40f7a`. Alternating pairs ran
on a shared 8-CPU host with load 2.5-3.0, in Node 26.15.1 and headless Chromium
159. Times are median milliseconds, with ranges in parentheses.

| Chromium analysis (nine pairs) | Before | After | Median paired |
| --- | ---: | ---: | ---: |
| short paper | 0.106 (0.092-0.109) | 0.027 (0.020-0.035) | 3.79x |
| usrguide | 6.54 (6.26-9.25) | 0.91 (0.78-1.08) | 7.37x |
| amsldoc | 10.89 (10.60-11.56) | 1.20 (1.13-1.46) | 9.16x |
| amsldoc with tokens | 12.24 (11.55-13.73) | 2.03 (1.66-2.53) | 6.44x |
| typing in amsldoc | 11.60 (10.90-12.70) | 1.49 (1.31-1.98) | 8.23x |
| typing in a large project | 9.53 (8.88-11.42) | 2.76 (2.50-3.62) | 3.55x |
| amsldoc, nodes unread | 10.68 (10.51-11.06) | 0.74 (0.59-0.88) | 14.64x |
| 720 KB non-BMP comment | 6.44 (6.16-7.23) | 4.36 (4.20-6.30) | 1.46x |

All 27 workloads won 9/9 pairs. The comment is the smallest gain.

In Node, all 27 workloads also won 9/9 pairs. Median paired gains ran from 1.32x
for the comment to 22.33x for amsldoc with its nodes unread; amsldoc gained
5.02x and typing in the large project 1.85x. Both builds share one heap in these
runs, so each can pay for collecting the other's results.

| Source job after an edit (Node, 15 pairs) | Before | After | Median paired |
| --- | ---: | ---: | ---: |
| short document | 123.7 (109.8-148.0) | 15.2 (13.3-20.5) | 8.27x |
| short document, reruns | 217.6 (197.7-234.1) | 22.6 (21.2-26.3) | 9.64x |
| short document, DVI | 114.1 (108.2-139.6) | 11.5 (10.6-12.5) | 10.10x |
| long document, near the start | 358.4 (329.7-441.2) | 241.7 (226.6-281.1) | 1.45x |
| long document, middle | 349.9 (329.7-384.1) | 138.1 (129.5-150.6) | 2.53x |
| long document, end | 339.1 (327.7-363.3) | 30.2 (28.8-38.0) | 11.14x |
| long document, end, reruns | 661.9 (606.9-693.9) | 36.6 (34.3-38.5) | 18.09x |
| long document, new place each time | 351.0 (329.9-432.4) | 188.8 (141.4-228.1) | 1.99x |
| preamble | 123.1 (113.1-149.0) | 102.0 (91.2-116.6) | 1.22x |

All pairs won. The text after an edit still runs again, so edits near the start
of a long document gain least. Retained states raised WASM memory after these
cases from 67.1 to 109.4 MiB. `compilePdf`, math layout and raster stayed within
2% of the baseline in 25 pairs.

The full module fell from 8,491,491 to 8,160,827 bytes, so Chromium can compile
it synchronously. The analysis module has 438,950 bytes. The time from a cold
start to the first analysis of a 20 KB source fell from 83.0 to 53.6 ms in Node,
from 99.4 to 33.9 ms in Chromium over loopback, and from 1,364 to 155 ms over a
simulated 20 Mbit/s link, all 9/9.

Results were equal in 2,734 analysis cases, including 224 errors, and every
benchmark compared output. Unit tests compare 160 random edits
in each of three job modes against cold jobs.

## Stock format cache ownership and permission validation on 2026-12-19

The stock pdflatex format cache accepted any regular file at its cache path and
saved new files through the ordinary output writer, so its permissions followed
the process umask and a cache file owned by another user or with group/other
access could still be loaded. Format cache roots are now created with mode 0700
and format files are written atomically with mode 0600 on Unix. Restore rejects
Unix format files with group or other permissions or roots with group or other
write permission, and on Linux requires both paths to be owned by the current
user. Rejected files fall back to a fresh capture; an unsafe root keeps the job
in memory and still publishes the same PDF.

Real CLI jobs against a synthetic stock TeX Live tree produced identical PDF
SHA-256 `3f28cae8a847dbe4…` for private, unsafe-file, unsafe-root and
wrong-owner cache fixtures before and after the change. Before, all four used
the cached format. After, only the private fixture reused it: the unsafe-file
and wrong-owner fixtures recaptured and replaced the cache with a 0600 file owned
by the current user, and the 0777 root recaptured in memory with the existing
cache-saving warning. The focused stock-cache unit test, 20 `build_cache`
integration tests, 12 `input_journal` tests, `cargo fmt --check` and strict
workspace Clippy all passed.

## PDF output, fonts and native PGF macros on 2026-12-24

PDF output now embeds PNG scanlines without decoding and compressing them again,
subsets Type 1 programs, stops searching for matches in random font data, looks
up the font map by hashed name, and sizes each page list from the page before.
The CLI leaves the last pass's object graphs to process exit. The engine runs
PGF's number and key parsers, `\@ifnextchar` and expl3's case changer natively.
It recognizes them by a fingerprint of every definition they rely on. Changed
definitions, tracing and unsupported input run the original macros.

The baseline is `03a0325`. All builds are Rust 1.92 thin-LTO releases on the
shared 8-CPU x86-64 Linux host, in alternating pairs under the benchmark lock
with warm format caches and TeX Live 2025. Times are median wall milliseconds
for a whole default build, with ranges.

PDF changes without native macros or the page list change, 11 pairs. This candidate
(`4187a7fe296b8996…`) was built before the work was split into commits:

| Document | Before | After | Paired |
| --- | ---: | ---: | ---: |
| 24-bit PNG photographs | 446 | 272 | 1.64x |
| Two photographs | 436 | 309 | 1.41x |

Rendering and publishing the PNG document fell from 55.5 to 5.0 ms. Both builds now peak at
81 MB, down from 106 and 101 MB. Total times of documents without photographs
did not change measurably, but their PDFs are 55 to 70% smaller with subset
fonts: `charging-curve` fell from 239,464 to 70,712 bytes and `research-paper`
from 372,657 to 128,937.

Native macros at `4dda32d`, against the PDF changes above. The candidate also has
the page list change, which saves about 10 ms on the book and nothing elsewhere:

| Document | Before | After | Median ratio | Wins |
| --- | ---: | ---: | ---: | ---: |
| 196-page book | 5807.9 (5529-6383) | 2608.7 (2586-2728) | 2.23x | 9/9 |
| TikZ pictures | 904.4 (836-929) | 718.0 (695-813) | 1.26x | 9/9 |
| charging-curve | 1720.8 (1629-1761) | 1402.4 (1374-1425) | 1.23x | 9/9 |
| charging-slides | 2417.5 (2297-2499) | 2126.0 (2024-2238) | 1.14x | 9/9 |
| thermal-ring | 1243.5 (1195-1370) | 1146.0 (1087-1171) | 1.09x | 9/9 |
| research-paper | 1106.4 (1045-1189) | 1114.0 (1059-1167) | 0.99x | 8/15 |
| lost-sample | 1720.8 (1660-1771) | 1741.4 (1674-1893) | 0.99x | 4/15 |
| rain-gauge | 578.9 (564-646) | 594.3 (545-629) | 0.97x | 5/15 |

The last three gain nothing. They execute 0.2 to 0.9% fewer user instructions,
and a comparison of one binary with itself on this host differed by up to 3%.

Page text positions, links, outlines and rendered pixels of 14 documents matched
the baseline after the PDF changes. The native macros then left 13 of those PDFs
byte-identical. `lost-sample` differed only in its XMP timestamps, as two runs of
one binary do. Three trace documents with 1,951 lines, covering numbers, keys and
case changes, also matched the baseline. Inside native macros, error traces list
fewer "while expanding" steps. The CLI SHA-256 changed from `4cdbb1d4f70d3e84…`
to `aa24662b701722d7…`.

## Frame-token emission and provenance lookups on 2026-12-19

Expanded token reads now emit plain tokens already stored in replacement,
argument and replay frames (characters, spaces, font identifiers and math
characters) directly in `next_expanded_token_in` instead of routing them
through the generic raw-token dispatcher. The fast path preserves frozen
replay dispatch, expansion trace origins, finished-frame diagnostic
retention, token-budget and cancellation checks and the expansion-cycle
counter, while leaving File frames, Control/Active dispatch, parameters,
alignment, lookahead and depth limits on the existing path. Format provenance
restore and job-time trace recording now index the 4,096-entry recent
definition cache with a fixed bit mask rather than a dynamic modulo, reuse
the vacant slot found while probing so new definitions avoid a second hash
probe, record inserted definitions in the recent cache, and store
`ControlNames` lengths explicitly instead of walking the last page and `Rc`
header for every name-ID bounds check. Native format bytes, logical trace
rows and IDs, limits and execution behavior are unchanged. The accepted
change is `4dd90f4`, merged as `415375e`.

Deterministic pinned `perf stat instructions:u` counts fell on every fixture:
main 867,116,934→858,336,270 (-1.01%), footnotes 903,866,614→894,885,589
(-0.99%), alignments 909,110,094→900,494,061 (-0.95%), book
1,444,358,422→1,429,819,251 (-1.01%), longtable 977,101,114→968,220,618
(-0.91%) and research-paper 6,659,156,811→6,576,626,212 (-1.24%); user
branches fell 0.61–1.13%. Two windows of 15 alternating pinned release pairs
on one logical CPU, with 30–1,005 ms total ranges and shared-host load 1.2–2.9,
gave overlapping ranges on every fixture. Combined paired wall medians leaned
lower, matching CPU medians, but ranges and per-window signs varied:

| Fixture | Median wall baseline → candidate | Paired median | Wins |
| --- | ---: | ---: | ---: |
| [Article](../examples/source-latex/main.tex) | 165.65→163.82 ms | -3.08% | 17/30 |
| [Footnotes](../examples/source-latex/footnotes.tex) | 174.51→171.47 ms | -1.43% | 19/30 |
| [Alignments](../examples/source-latex/alignments.tex) | 180.45→171.93 ms | -2.76% | 22/30 |
| [Book](../examples/source-latex/book.tex) | 267.83→258.44 ms | -2.54% | 22/30 |
| [Long table](../examples/source-latex/longtable.tex) | 187.37→183.32 ms | -2.69% | 19/30 |
| [Paper with BibTeX](../examples/research-paper/main.tex) | 1135.73→1115.47 ms | -2.18% | 22/30 |

All 180 timed runs matched baseline PDF, stdout, stderr and exit-code hashes.
A separate `TexFormat::from_bytes` probe (327,790 expansion traces, 29,238
names) preserved byte-identical re-encoding and across 11 alternating process
pairs measured 44.902→44.201 ms median run time, -0.481 ms paired median
(6/11, overlapping ranges), with five-load `instructions:u`
2,651,443,653→2,630,661,942 (-0.78%). Added tests cover cached name lengths
across pages and clones, masked recent-cache collisions and wide definition
ends, and body/argument frame-token origins; 99 unit tests, focused
provenance/input/dispatch/preamble/snapshot integration suites, 20 CLI build
cache tests, formatting and strict Clippy passed.

Limits: only Linux x86-64 native release CLI builds were timed, with unrelated
workers active; wall ranges overlap and small differences should not be read
as isolated speedups beyond the deterministic instruction/branch reduction.
The fast path only covers plain tokens already in frames, so source scanning,
argument collection and control-sequence dispatch remain dominant. Format
decode alone improves modestly (about 0.5 ms); `ControlNames` retains 8 extra
bytes per source map, the recent cache stays 16 KiB per job and no new heap
allocations were added. A prototype that generalized frame-token removal into
`next_raw` was discarded because it added about 0.04% instructions without a
repeatable wall gain. Browser/WASM timings were not measured here.

## PDF Flate decoding, streaming validation and predictor reuse on 2026-12-17

PDF Flate decoding now builds compact two-level Huffman tables (10-bit
literal/length root, 9-bit distance root, 128-entry code-length table) and
decodes blocks through a fast 64-bit bit buffer with direct literal/length
pair handling and 8/16-byte overlap copies. A per-import scratch cache reuses
the tables and a 65,816-byte sliding window across xref and page streams;
unpredicted Flate page-content validation streams through the window without
materializing decoded bytes. PNG predictor reversal, xref-index decoding and
Adler-32 update loops were also specialized. The accepted change is `06554c5`.

Final-tree release CLI page imports, nine alternating pinned pairs against the
previous main, all with identical PDF/stdout/stderr hashes: deck-packed
22.86→21.73 ms (-8.32% paired, 7/9), deck-classic 21.35→19.65 ms (-9.62%,
7/9), trans-packed 9.86→9.42 ms (-6.85%, 8/9), wide-packed 19.30→17.47 ms
(-7.02%, 7/9) and heavy-classic 24.06→20.90 ms (-14.09%, 9/9); single-packed
was -3.99% (5/9, noisy) and figures +2.35% (1/9, noisy). Seven-pair stage
probes reproduced the decode gains: deck-packed select 8.10→6.48 ms (-20.0%,
7/7), heavy-classic select 12.65→9.13 ms (-27.8%, 7/7), trans-packed tree
183.9→148.1 µs (-19.5%, 7/7) and select 1026.7→849.7 µs (-17.2%, 7/7), and
wide-packed select 13.62→11.16 ms (-18.1%, 7/7) with encode 22.25→20.40 ms
(-8.3%, 6/7); every probe digest matched. Full handout and talk document
builds were neutral within noise over five pairs (+1.69% and +2.67% medians,
1/5 and 0/5 lower, identical outputs). Limits: `InflateScratch` retains about
78 KiB (65,816-byte window plus 12 KiB of tables and bookkeeping) per active
PDF import object, allocated lazily and dropped with the importer; the release
CLI grew about 38 KiB (9,713,824→9,753,096 bytes). Error strings, work and
decode budgets, and output bytes are unchanged.

## WebAssembly scalar glyph raster paths and bounded edge reuse on 2026-12-17

Portable WebAssembly builds without `sse2`, `neon` or `simd128` now use the
scalar span accumulator and direct alpha output loop, avoiding slowed
`f32::max`/`f32::min` calls and block packing while native builds keep the
existing four-pixel block paths. Row-edge updates reuse ended slots with a
bounded scan and avoid `f32::max` in edge setup, cutting retired instructions
on native probes. The accepted change is `5459281`; an older worker branch
(`807d9ca`) bundled the already-landed `269d50d` wave and was not applied
wholesale.

Fifteen alternating pinned Node/WASM pairs against the previous main
measured rgba 162.6→121.4 ms (-24.86% paired, 15/15), glyph 170.6→125.1 ms
(-27.56%, 15/15), fraction 105.6→86.2 ms (-14.98%, 15/15) and CFF
27.3→24.1 ms (-16.10%, 14/15), all with identical warm output hashes. The
native probes were wall-neutral within noise across 20 pairs (rgba -0.16%,
png +0.10%, glyph -0.30%, fraction -0.49%, curve -1.79%, overlapping ranges
and 7–10/20 lower), while deterministic retired instructions fell 0.97% rgba,
0.70% png, 1.16% glyph, 1.36% fraction and 0.56% curve with identical
outputs. The WASM binary shrank 624 bytes (6,524,758→6,524,134) and the native
CLI grew 264 bytes; allocation and scratch storage are unchanged. Limits: the
scalar path applies only to targets lacking the named SIMD features, and NEON
block-path behavior was not measured on this x86-64 host.

## TeX input frames, count storage and slice scans on 2026-12-17

TeX execution now stores low count registers and integer parameters directly
with a sparse fallback for the remaining indices, caches the paragraph control
id, and shrinks `InputFrame` to 64 bytes by boxing file and alignment-template
payloads, inlining up to two macro arguments and using 32-bit body indices.
Binding lookups use outer/parameter/conditional bitmaps and watch masks, and
specialized slice scanners handle grouped and delimited arguments, skipped
conditionals, balanced bodies and unexpanded replacement bodies. Native format
bytes and execution behavior stay unchanged. The accepted change is `ece9631`.

Seven alternating pinned release pairs measured warm builds against the
previous main: rain-gauge 581.2→536.9 ms (-5.79% paired, 7/7),
research-paper 811.8→761.1 ms (-6.28%, 7/7), charging-slides 1758.4→1679.3 ms
(-6.13%, 6/7) and thermal-ring 609.6→583.7 ms (-4.97%, 6/7). Retired
instructions fell 6.28–9.69% (all 7/7), cycles fell 6.06–6.52%, and CPU
savings matched wall; branch misses rose 0.8–3.5% (about 0.1–0.2 million) on
the example builds. A synthetic execution probe fell 714.7→575.7 ms
(-19.74%, 7/7) with instructions -22.62%, branch misses -25.54% and CPU
matching wall. Peak RSS increased 0.3–0.4 MiB (0/7 lower), reflecting the
16.5 KiB larger binary and inline count tables (~2.6 KiB per engine/clone).
Identical PDF/stdout/stderr and work-directory hashes held for every timed
pair.

## TeX register maps and recent-definition cache on 2026-12-17

Engine-internal maps keyed by bounded register numbers and save-stack keys now
use a lightweight hasher, and the recent-definition probe cache grew from 512
to 4,096 entries in a boxed slice. Native format decoding accepts the chosen
map hasher; encoded format bytes and execution behavior stay unchanged. The
accepted change is `6895caf`.

Five alternating pinned release pairs measured warm builds: rain-gauge
561.5→524.7 ms (-4.75% paired, 4/5), research-paper 870.6→807.1 ms (-6.84%,
5/5) and charging-slides 2008.3→1853.6 ms (-7.77%, 5/5). Retired instructions
fell 3.19–6.08% and cycles 4.48–7.87% (all 5/5), with CPU savings matching
wall and peak RSS within 0.25%. A 3-pair merged-binary check confirmed
charging-slides wall -9.69% (3/3), research-paper -3.99% (2/3), rain-gauge
-2.72% (2/3, noisy) and instructions -3.79/-3.17/-6.08% (all 3/3). Identical
PDF/stdout/stderr hashes held for every pair, and the token-level differential
runner matched 14,256 executions, 6,622 errors, 31,393 output tokens and
27,005 expansion records exactly. Formatting, strict Clippy, workspace tests,
release/WASM/TypeScript builds, 12/12 frontend contracts, strict smoke and
the conformance verifier passed. Limits: the definition probe cache retains
about 14 KiB more per source map (boxed so moves stay cheap), and the rain
wall sample showed overlapping ranges.

## LSP settled dependency validation and borrowed response streaming on 2026-12-17

Project refresh now caches settled disk metadata (`len`, modified, device,
inode, ctime) only after files are at least 50 ms old, validates unchanged
open/disk/missing dependency sets through a bounded Linux `ValidatedRefresh`
table (128 files, 512 missing), caches canonical parent directories, skips
refresh for open-document code actions, reuses include edges for bibliography
refresh, and stores sorted connected components. Workspace indexing reuses
parsed file snapshots for matching settled metadata, and completions and
folding ranges serialize directly through borrowed `View` values (with
`latech-json` fast `bool`, `u32` and plain-string emission) instead of building
owned JSON trees. The accepted commits are `7823f3c` and `7a17d35`, merged as
`999b4be` and `0f34b2f`.

Seven alternating pinned pairs on the 61-file project measured hover
1.570→0.447 ms (7/7, -71.2% paired), second hover 1.301→0.222 ms (-82.6%),
completion 3.671→1.313 ms (-64.1%), second completion 3.200→1.014 ms
(-68.9%), label completion 1.823→0.593 ms (-67.7%) and 1.596→0.380 ms
(-76.2%), references 1.754→0.720 ms (-59.2%) and 1.508→0.447 ms (-69.3%), and
definition 1.564→0.450 ms (-72.0%) and 1.306→0.236 ms (-80.7%), all 7/7 with
identical bodies. Hardware counters over 250 requests fell from 2,961M to
1,369M instructions (-53.8%), 1,582M to 956M cycles (-39.5%), 582M to 279M
branches (-52.0%) and 7.39M to 5.11M branch misses (-30.9%); warm hover
syscalls fell 880→66 (0 `openat`, 0 file reads, 3 `readlink`). Workspace
symbols improved 0.597→0.303 ms on 61 files (7/7, -49.5%) and 1.585→1.259 ms
on the 12-file paper with 737 KB bibliography (7/7, -18.4%).

Across the eight-fixture matrix, research-paper completion 0.624→0.227 ms
(-63.6%), hover 0.496→0.185 ms (-57.6%), definition 0.449→0.139 ms (-68.9%),
references 0.494→0.235 ms (-52.5%), folding 1.931→1.258 ms (-32.9%), edit1
2.410→2.183 ms (6/7) and edit2 2.176→1.818 ms (6/7); dense completion
1.361→0.804 ms (-41.7%); large folding 1.784→1.313 ms (-27.4%) and edit1
2.919→2.311 ms (-15.9%); kernel folding 3.258→2.631 ms (-22.7%); AMS
completion 0.421→0.309 ms (-27.0%) and symbols 1.342→1.063 ms (-20.8%); long
completion 0.357→0.220 ms (-38.3%); Unicode completion 0.231→0.174 ms
(-21.8%), edit1 1.482→1.196 ms and references 5.018→4.173 ms; warnings edit1
2.194→1.743 ms and edit2 2.048→1.806 ms. Full 20-edit sessions improved
research-paper 42.880→33.314 ms (7/7, -22.3%), warnings 49.017→41.877 ms
(7/7, -14.6%) and large 56.156→53.171 ms (6/7, -5.3%), with dense overlapping
(5/7). A separate merged-binary 3-pair check reproduced open-to-diagnostics
22.332→20.001 ms (-18.5%), change-to-diagnostics 3.391→2.702 ms (-20.3%),
folding 1.622→1.247 ms (-24.1%) and symbols 1.521→1.285 ms (-13.3%).

All 13 focused/randomized differential harnesses matched byte-for-byte,
including 100,002 bodies from random include graphs, 4,379 project-edit
bodies, cancellation, UTF-16, limits, history and concurrency; 321 workspace
tests and formatting/strict Clippy passed, along with 12/12 final-tree
frontend contracts, release/WASM/TypeScript builds, strict smoke and the
conformance verifier. Limits: the validated-refresh and canonical-directory
fast paths are Linux-only (other targets fall back to normal provider
validation while keeping indexing/serialization gains); recently modified
files are re-read until timestamps are at least 50 ms settled; remaining
61-file hover cost is mostly 62 `statx` metadata checks plus IPC, and
completion cost is now dominated by `read_before`, item sorting and frame
emission; host-load noise affects small unchanged operations.

## Fast Math scripts, tables and macro scopes on 2026-12-17

Fast Math now fast-paths bare and braced script arguments (including
multi-digit braced integers and combined sub/superscripts), emits plain table
rows and cells without intermediate buffers unless rules or spacing require
them, resolves table environments through a lazy 10 KiB name trie, and runs
macro expansion with lazily built control maps, flat indexed scope storage,
inline comment scanning and precomputed macro/argument work. Public TypeScript
declarations, resource limits and outputs are unchanged. The accepted commit
is `060c577`, merged as `aaa6d87`.

Fifteen alternating Node pairs measured paired median reductions of scripts
26.1% (15/15), repeated 23.5% (14/15), errors 19.3% (15/15), tables 13.4%
(14/15), grids 5.9% (13/15) and macro-heavy 10.4% (11/15, overlapping ranges);
varied 4,096-formula pairs improved scripts 13.1% (14/15) and macros 8.4%
(14/15). Node corpus 4.2% (8/15), browser corpus 3.2% (10/15), lists 2.4%
(9/15) and expressions -4.4% (4/15) were noisy/overlapping. Fifteen
Chromium pairs measured tables 15.7% (15/15), repeated 17.5% (15/15), browser
corpus 12.5% (14/15), scripts 15.7% (13/15), node corpus 5.0% (12/15), errors
8.5% (11/15), macro-heavy 7.6% (11/15), expressions 5.1% (11/15), lists 1.5%
(11/15) and overlapping layout -3.1% (7/15). A separate 7-pair merged-binary
check confirmed macro-heavy -15.0% (7/7), tables -13.1% (7/7), errors -18.7%
(7/7), repeated -21.5% (7/7) and scripts -25.9% (7/7), while Node expressions
were slightly slower (+5.5% median, 2/7) and ordinary corpora overlapped.

Cold startup across 80 alternating pairs stayed neutral, module-load heap
fell 631→581 KB with unchanged 128 KB buffers, and emitted JS grew
102,696→116,415 bytes. Official MathML-only KaTeX 0.19.1 ratios were 46.48×
compact, 28.76× mixed and 26.55× dense. All 38,972 differential expressions,
78,400 exhaustive cases, 25,672 boundary cases, 120,000 seeded fuzz cases, 774
targeted cases and 630 Chromium DOM/layout checks matched baseline exactly,
with byte-identical declarations. Limits: Node ordinary-corpus and expression
results overlap or slightly regress in some windows; lazy table setup adds
10 KiB only when tables are first parsed; forced browser layout remains
DOM-bound and unchanged.

## Fast Math learned command lookup on 2026-12-17

The Fast Math parser now resolves control names through a learned trie:
letter commands transition through a bounded `Uint16Array` state table and
single-symbol commands through a lookup table, caching each known command's
atom and kind once. Known commands are learned on first use up to the
1,024-state bound; unknown commands still take the original error path, and
`\frac` keeps its plain-fraction special case. Public TypeScript declarations
are unchanged. The accepted change is `772852a`.

Seven alternating pinned pairs on the merged build measured node corpus
1.649→1.466 µs (5/7, -11.1% median), browser corpus 1.699→1.508 µs (7/7,
-11.3%), tables 1.998→1.767 µs (6/7, -11.6%) and expressions
82.630→61.213 µs (7/7, -25.9%). Macro-heavy 4.143→4.188 µs (4/7), errors
12.762→12.959 µs (2/7), grids 22.752→22.707 µs, repeated 81.25→80.40 µs,
scripts 48.54→47.41 µs and lists 50.38→47.38 µs (3/7) had overlapping ranges
or noisy mixed results. Parity hashes matched across the full corpus
(11,838 rendered / 27,134 rejected expressions), the 23,610-ok / 54,790-error
exhaustive run, browser checks and 944 bridge/WASM calls per combination.
TypeScript declarations matched baseline byte-for-byte. Limits: Node/Chromium
timings remain sensitive to host load, a minority of error/macro workloads
showed small regressions, and the learned lookup adds bounded module storage.

## Streaming glyph raster cuts and packed coverage on 2026-12-17

Glyph rasterization now merges sample heights and critical vertices through a
streaming `RowCuts` iterator instead of building and sorting a per-row cut
vector, accumulates coverage in four-pixel blocks, reuses ended row-edge slots
instead of retaining and appending, computes alpha levels with direct
half-up bit rounding, and packs RGBA rows in 16-byte blocks. Work-budget
charges, winding errors and RGBA bytes stay identical. The accepted change is
`269d50d`.

Seven alternating pinned micro pairs on all 2,731 bundled glyphs measured
cycles 275.03→237.41 M (-12.8%, 7/7), retired instructions 670.73→658.98 M
(-1.75%, 7/7), branch misses 2.76→1.58 M (-43.0%, 7/7) and median time
83.07→71.88 ms (-14.0%, 7/7). Three alternating pairs of native math raster
measured RGBA 82.59→72.31 ms (-12.7%, 3/3) and PNG 131.71→111.95 ms (-15.0%,
3/3) with identical output hashes. Differential testing matched exact RGBA,
error strings and remaining work on 80,000 random polygon/budget runs, 40,000
tie-boundary runs and 200,000 stress-budget runs; 944 bridge/WASM calls in
each of three module combinations matched hash `d4fa69d1…`. Formatting, strict
Clippy, workspace tests, release/WASM/TypeScript builds, 12/12 frontend
contracts, strict smoke and the conformance verifier passed. Limits: timing
scope is the bundled glyph and math raster harnesses; full-document rendering
was not separately benchmarked here.

## TeX raw-run scanning for skipped branches and arguments on 2026-12-17

Skipped conditional text and macro-argument scanning now offer plain tokens
directly from the current macro-body or argument frame in a bounded run,
falling back to `next_raw` at outer commands, parameters, frame boundaries,
alignment, lookahead and paragraph-runaway checks. Parsing helpers avoid
repeated token-to-key and paragraph-name lookups. The accepted change is
`7f9408a`, merged as `f3de335`.

Five alternating pinned release pairs on warm example builds measured wall
medians: rain-gauge 598.7→564.2 ms (5/5, -2.28% paired), research-paper
899.8→830.6 ms (5/5, -6.95%), charging-slides 1933.5→1868.6 ms (5/5, -5.28%)
and thermal-ring 623.2→607.0 ms (4/5, -2.89%). Retired instructions fell
12.12–13.09% and cycles 2.53–7.04% across all four (all 5/5); branch misses
rose 1.05–8.76%, and peak RSS stayed within about 1 MiB. A separate 3-pair
check on the merged binary confirmed wall savings of 10.24%, 5.13% and 7.78%
on rain-gauge, research-paper and charging-slides (all 3/3) with identical PDF
and stream hashes. The token-level differential runner matched 14,256
executions including 6,622 fatal errors, 31,393 output tokens, 27,005
expansion records and complete source/diagnostic records. Formatting, strict
workspace Clippy, workspace tests, release/WASM/TypeScript builds, 12/12
frontend contracts, strict smoke and the conformance verifier passed. Limits:
saved instructions translate to smaller wall gains; only Linux warm examples
were measured; branch misses increased even while cycles fell.

## LSP per-request project bindings and span-shift relocation on 2026-12-17

The language server no longer builds full declaration and reading-order symbol
indexes on the first request after an edit. Project bindings are resolved per
request by scanning the component's stored declarations for the requested
names, deriving cross-file visibility from include positions alone, sharing
candidate and reading-limit work within one request, and canonicalizing the
requested path once. When an edit preserves token and node indexes, the syntax
snapshot now returns a `PreservedSyntax` shift mapping; nodes, syntax regions
and symbol lookup bounds move with the edit, and only nodes reaching past the
first changed token are revisited. The accepted commits are `638d3a3` and
`e2c891f`, merged as `9084508` and `29a3696`.

Alternating pinned release pairs against `a16ff66` measured first requests
after an edit: large completion 0.342→0.225 ms (7/7, -34%), large hover
0.311→0.157 ms (7/7, -50%), kernel hover 0.260→0.158 ms (5/5, -39%), paper
section hover 0.634→0.581 ms (5/5, -8%), paper hover 1.175→0.620 ms (5/5,
-47%), paper definition 1.002→0.470 ms (5/5, -53%), 61-file hover
3.398→1.517 ms (7/7, -55%), 61-file completion 5.141→1.520 ms (7/7, -32%) and
61-file references 3.971→1.778 ms (7/7, -55%). Edit-to-diagnostics improved
on large 3.251→2.350 ms (7/7, -28%), Unicode 2.032→1.285 ms (7/7, -37%),
research paper 2.965→2.300 ms (5/5, -22%), long lines 0.654→0.578 ms (6/7,
-12%) and kernel 38.318→36.747 ms (5/5, -4%); dense, warnings and AMS edits
were neutral. Some single-sample rows were noisy (for example long/Unicode
semantic-token delta and selection ranges), while a 20-edit sequence showed
the Unicode delta faster in 9/9 pairs; selection ranges were not resampled.
On a project over the 8 MiB limit, peak memory stayed 752→710 MB with equal
response bodies. A separate 3-pair check on the merged binary reproduced the
first-use gains (large hover -50%, paper hover -48%, paper definition -45%)
and 20–28% edit-to-diagnostics reductions.

Response bodies matched the baseline byte-for-byte across all 13 focused
scripts, including cancellation, UTF-16, limits, history and project
differentials: 100,002 bodies from random include graphs and 4,379 bodies from
project edits matched, and an additional merged-binary spot run matched 13,344
include-graph bodies and 1,609 project-edit bodies. Formatting, strict Clippy,
workspace tests, 12/12 frontend contracts, release/WASM/TypeScript builds,
strict smoke and the conformance verifier passed. Limits: kernel edits still
reparse the whole file (~37 ms); repeated requests in multi-file projects are
mostly unchanged because disk refresh dominates; the near-32 MB stress case
was not run (baseline previously exceeded available memory); the baseline's
gap resolving `\newcommand` from included files was left unchanged.

## Default build repeated-pass elimination on 2026-12-17

Default `latech build` jobs with up-to-date auxiliary files now render pass 1
and count the proven repeated pass without executing it again. The input
journal now continues after the preamble checkpoint, bounded by the existing
16,384 requests and 32 MiB. After pass 1, Latech repeats its requests in order
against the provider prepared for pass 2; equal answers make pass 2 identical,
while any mismatch, failed lookup, journal overflow, automatic random-seed
read, interaction mode, `LATECH_BUILD_CACHE=1`, or non-`build` source job runs
the normal second pass. Messages, pass counts, limits, BibTeX work and
publication checks are unchanged; `LATECH_TIMINGS=1` adds a "Pass 2 repeats
pass 1" line. The accepted change is `35273f9`, merged as `1dfdced`.

Fifteen alternating pinned release pairs per project measured warm build wall
medians: rain-gauge 686.3→580.6 ms (15/15, -16.0% paired median),
research-paper 1112.3→893.2 ms (15/15, -20.1%), charging-slides
2820.1→1965.0 ms (15/15, -29.7%) and thermal-ring 1040.6→628.9 ms (15/15,
-39.1%), with matching CPU reductions and identical PDF/stdout/stderr hashes.
Clean-directory builds showed no reliable change (rain-gauge -0.7% 9/15,
research-paper +0.5% 5/15, charging-slides +0.1% 7/15, thermal-ring -1.9%
11/15); retired instructions rose at most 0.08%, proving the differences were
noise. Peak RSS stayed within about 1.5 MiB on clean builds and fell 4 MiB on
warm charging-slides. A separate 3-pair check on the merged binary reproduced
warm savings of 13.7%, 18.3%, 28.6% and 37.0% respectively (2/3 to 3/3 wins).

A 125-case differential run compared exit codes, stdout, stderr and every
output file hash/mode with the clock frozen: 0 differences, 42 cases skipping
pass 2, and all negative cases (stale or missing AUX, edited sources, automatic
random seed, BibTeX with missing BBL, broken bibliography, oscillating AUX,
token limits, TeX errors, interaction mode, journal overflow and read-only or
symlinked outputs) matched. Limits: clean directories do not benefit because
`latech build` keeps its auxiliary files in memory; BibTeX projects need an
existing BBL; only Linux was benchmarked.

## Workbench visible-line highlight blocks and worker-side syntax scopes on 2026-12-17

The browser workbench now splits highlighted source into 16-line blocks and
toggles `content-visibility` for blocks intersecting the visible range, so
edits replace only touched blocks and off-screen tokens are not laid out or
painted. `--active-y` moved from the editor container to the active-line
marker, avoiding per-scroll restyling of every token. Analysis requests accept
an optional `includeNodes: false` that omits syntax nodes and returns each
symbol's enclosing node kind as `scopeKind`; the default response is unchanged.
The accepted commits are `9ed4da5` and `c496820`, merged as `2122b40` and
`f9ab16a`, with `dee9329` keeping `referenceSummary` compatible with callers
that still supply nodes.

Twelve alternating pairs pinned to CPUs 6 and 7 on a 600-line, 44 KB file in a
512-file project measured 12-character typing 589.2→200.0 ms (2.95×), opening
the large file 75.3→38.9 ms (1.94×), longest frame gap after typing 61.6→27.9
ms (2.21×) and 30 scroll steps 651.3→516.0 ms (1.26×), with no errors. One
trace per side attributed typing main-thread work 559→186 ms and scrolling
619→292 ms; interactive steps are now close to one 60 Hz frame each. Startup,
tree, project open, file switching, panels, compile, source-format jobs and
small-file typing showed no measurable change in overlapping ranges.

Proof hashes for fixture, tree, syntax, diagnostics, PDF, response and status
were identical across all 24 runs (syntax hashed after removing block wrappers
present only in markup), and the syntax hash matched the earlier `e8d7dac`
evidence. A seeded 440-step edit/scroll/switch/resize run matched screenshots,
markup, caret, Problems panel and browser storage; 40 scroll jumps and 10 pane
enlargements showed no unhighlighted visible line in the same frame. Default
and `includeNodes: true` analysis hashes stayed identical, and cross-file
reference diagnostics matched. JavaScript syntax checks and strict TypeScript
checks passed. Limits: only headless Chromium was measured (browsers without
`content-visibility` render correctly but lose most of the gain); the text box
still lays out the full source on each keystroke (about 5 ms here); find-in-page
is expected to stop matching the hidden duplicate text but was not separately
tested; files over 100,000 characters remain uncolored.

## LSP edit windows, lazy project indexes and syntax region reuse on 2026-12-17

The language server now splices line-start and ASCII flags around edited
windows instead of rescanning the whole document, encodes published
diagnostics from borrowed fields, and builds cross-file declaration and
reading-order indexes only when a request needs them. Citation diagnostics keep
per-source checks only while the database revision, mode and exact key
spellings still match. When an edit preserves token kinds, node ranges and
command spellings, syntax regions and dependency-command positions are
relocated in place. The accepted commits are `b9e3fc6`, `cb43225` and `6ca4ff0`,
merged as `52b3468`, `f9ca893` and `028b174`.

Seven alternating pinned release pairs on the 301,661-byte, 4,256-line mixed
fixture measured open-to-diagnostics 21.402→19.069 ms (7/7, -8.83% paired
median), accepted edit-to-diagnostics 5.148→3.062 ms (7/7, -40.53%), second
edit-to-diagnostics 5.250→3.015 ms (7/7, -39.95%), folding ranges 1.553→1.454 ms
(6/7, -3.61%) and full semantic tokens 2.333→2.131 ms (6/7, -8.70%).
Initialize, document symbols, selection, cached delta and cached
delta-after-edit were neutral within overlapping ranges. The first hover that
needs a deferred index paid its build time: section hover 0.104→0.206 ms (0/7)
and macro hover 0.124→0.201 ms (1/7), while the following warm reference hover
was 0.119→0.112 ms (4/7, -12.21% paired) and definition calls were neutral.

Seven alternating pairs per mode across eight fixtures measured edit-operation
medians: research paper 6.519→2.923 ms and second edit 6.305→2.979 ms (both
7/7), dense citations 2.227→1.043 and 2.533→1.278 ms (7/7), large 5.460→3.113
and 5.932→3.411 ms (7/7), Unicode 2.655→1.795 and 2.627→1.983 ms (7/7), AMS
4.276→3.606 and 4.501→3.807 ms (7/7), kernel 41.109→35.690 and 40.936→34.827
ms (7/7), long lines 1.527→0.628 and 1.728→0.901 ms (7/7) and warnings
3.589→2.018 and 4.311→1.878 ms (7/7). Warning-fixture open improved
5.902→3.978 ms (7/7) and long-line open 4.979→4.297 ms (7/7); other open
ranges overlapped or reversed without a reliable pattern. Deferred indexes
also shifted first-use cost to completion on two fixtures (large 0.294→0.469
ms, 0/7; long lines 0.408→0.705 ms, 1/7) and hover (kernel 0.105→0.166 ms,
0/7); warmed requests after that were neutral or faster.

A 20-edit sequence with semantic-token deltas measured per-edit medians
5.101→2.218 ms on the paper (5/5; combined sequence excluding the initial full
token response 102.93→44.90 ms, 5/5), dense 2.166→1.007 ms (combined
43.62→20.61 ms), warnings 3.417→2.253 ms (combined 69.25→46.77 ms) and large
6.079→3.743 ms (combined 122.48→78.50 ms), all 5/5. Delta response medians
stayed near 0.2 ms with overlapping ranges.

Every observed response body matched baseline byte-for-byte across the pinned
pairs and the focused harnesses for cancellation, stale versions, oversized
output, UTF-16 edits, invalid batches, multiple documents, history replay and
budget limits. A randomized project differential over 8 seeds and 80 steps
matched 4,379 bodies per binary with citation and lint diagnostic codes
covered. Formatting, strict Clippy, workspace tests, 12/12 frontend contracts,
release/WASM builds, strict smoke and the conformance verifier passed. The
near-32 MB whole-document stress script was not completed: the baseline server
reached about 3.5 GiB RSS and was killed by the kernel OOM limit in the
available memory, so no claim is made there.

## PDF import xref, shared converted objects and content validation on 2026-12-17

PDF import now keeps one ordered xref row index with a sorted straggler map
instead of hash maps, stores parsed objects beside their rows, shares each
converted source object body between imported pages of one input while charging
page slots and falling back near limits, validates Flate page-content streams
without retaining their decoded bytes, scans unescaped names and integers in
one pass, and writes encoded integers directly. The accepted commits are
`20f3e81`, `a49f246`, `ed4cb9f`, `faa00ff`, `cf7e76f` and `b6cb3af`, merged as
`32a6734`, `0436c12`, `6e25021`, `2162cf6`, `559251b` and `1f3ad70`.

Nine alternating pinned release pairs on core 5 ran fresh `latech source-pdf`
jobs with identical output paths, separate caches and `--offset-sp 0 0`.
Deck imports improved packed 110.44→24.50 ms (9/9, -77.41% paired median),
classic 106.77→22.99 ms (9/9, -78.64%), transparency packed 21.83→9.23 ms
(9/9, -54.03%) and transparency classic 20.29→10.61 ms (9/9, -49.27%). Object
and buffer sharing improved heavy classic 22.85→21.26 ms (9/9, -7.48%), wide
packed 20.15→17.72 ms (8/9, -11.83%) and wide classic 15.21→13.43 ms (9/9,
-13.14%). Figures improved 26.55→24.84 ms (7/9, -4.62%, ranges overlapping
near the extremes). Single-page packed 4.58→4.73 ms (5/9), single-page classic
4.61→4.78 ms (4/9) and repeated-page 10.90→10.83 ms (5/9) were neutral within
noise. All PDF, stdout and stderr hashes matched on every pair.

A second 25-pair window on core 6 confirmed 300-page deck packed 111.94→23.59
ms (25/25, -78.70%), deck classic 110.09→23.17 ms (25/25, -78.89%), 80
transparent imports 21.16→8.94 ms (25/25, -56.65%), 2,000-object packed
20.83→17.85 ms (24/25, -13.58%), classic 15.86→13.51 ms (25/25, -14.16%),
large page contents 24.83→21.88 ms (23/25, -13.78%), 40 figures 26.54→23.86 ms
(23/25, -9.57%), single page 5.62→5.29 ms (19/25, overlapping ranges) and the
same page imported 400 times 10.51→10.47 ms (16/25, inconclusive). Separate
15-pair stage probes measured deck page selection and copying 66.99→8.20 ms
(15/15), freeing 10.66→0.70 ms (15/15), xref opening 2.29→1.39 ms (15/15),
page tree 9.54→7.14 ms (15/15) and one-figure page selection 204→149 µs
(15/15). On the deck, allocation requests fell 276,195→43,014, retired
instructions 517M→101M and peak memory 52.5→12.4 MB; peak memory rose about
0.4–0.7 MB on three smaller fixtures. A real 40-page pdfLaTeX Beamer file
selected pages in about 5.3→2.1 ms over three alternating runs. Remaining
import cost is led by decompression (about a third of the deck job) and host
file discovery (about 8%).

Two complete LaTeX document jobs importing these pages stayed neutral because
TeX execution dominates: handout 413.14→415.01 ms (3/5, ranges overlapping)
and talk 1981.12→1976.96 ms (4/5), with identical final PDFs and streams.
The 16-case error/edge harness matched error messages, exit codes, pages,
box sizes, AUX facts and PDF hashes; the final stage probe matched 100
differential checks, and 34 revision, hybrid, object-stream and sparse
mutation cases with up to 20,000-edit batches matched. Formatting, strict Clippy, workspace tests,
release/WASM builds, 12/12 frontend contracts, strict smoke and the
conformance verifier passed. Encrypted PDFs, annotations and unsupported paint
features retain their explicit rejections.

## Workbench incremental highlighting and active-file updates on 2026-12-17

The browser workbench now updates only changed highlighted source DOM ranges,
switches the active file without rebuilding the whole project tree, caches
icon templates/tree buttons and shortens path-conflict checks. The accepted
changes to `app.js`, `ui/editor.js`, `ui/icons.js` and `ui/project.js` were
merged as `e8d7dac`.

Ten alternating pairs in headless Chromium measured median interaction times:
switching across 12 files 448.8→27.25 ms, typing/analysis highlight burst
983.3→559.15 ms, project tree update 70.55→53.20 ms, file open
101.70→81.15 ms, startup 214.95→204.20 ms and 20 panel switches
7.90→7.15 ms. Separate compile was 29.8→33.0 ms and isolated analysis
270.1→296.6 ms (mixed/noisy), source5 ~30.8→30.1 ms and sourceSubmit5
8.8→9.25 ms; no claim is made for those unchanged paths. Every run's proof
hashes (fixture, tree, syntax, PDF, response, caret/diagnostics/status) were
identical between baseline and candidate across all 10 pairs per side, JS
syntax checks and 12/12 frontend contracts passed.

## Cumulative warm-build progress on 2026-12-17

A checkpointed cumulative comparison measured the frozen start-of-session
baseline `0c6dc37` against merged `922843b` (all accepted engine/PDF/font/math
wins, without `LATECH_BUILD_CACHE`) on core 0 with separate warmed format
caches, identical output path and alternating pair order. Five pairs were run
for three fixtures and three for charging-slides.

| Workload | Baseline median (range) | Candidate median (range) | Paired saving | Wins |
| --- | ---: | ---: | ---: | ---: |
| Rain Gauge | 1047.94 ms (1027.24–1260.58) | 699.85 ms (682.31–779.99) | 33.22% | 5/5 |
| Research Paper | 2052.58 ms (1995.33–2119.57) | 1342.10 ms (1308.17–1359.80) | 34.44% | 5/5 |
| Charging Slides | 4155.42 ms (4125.55–4468.43) | 2899.78 ms (2837.42–2905.66) | 31.22% | 3/3 |
| Thermal Ring | 2176.09 ms (2061.83–2250.39) | 1429.99 ms (1414.11–1468.26) | 33.86% | 5/5 |

Every PDF hash matched baseline (`b4ca8159…`, `753a664b…`, `fd811ca2…`,
`50627aa5…`) and stdout/stderr streams matched. This is the default-engine
warm path; the separate opt-in cache measurements above remain additional.

## Glyph edge-start linkage while sorting vertices sixth wave on 2026-12-17

Glyph rasterization now links edge starts while sorting vertex heights instead
of performing per-edge binary searches, preserving coverage arithmetic and
work charges. The accepted change is `fcc43a5`, merged as `12fe1e7`.

Thirty alternating pinned release pairs per workload measured native glyphs
95.55→91.77 ms (23/30, -4.18%), Node/WASM RGBA 138.33→133.50 ms (21/30,
-2.80%), Node glyphs 140.92→135.92 ms (22/30, -4.33%) and Node fractional
94.82→89.72 ms (23/30, -6.34%); native RGBA 84.10→84.42 ms (16/30, +0.59%) and
PNG (15/30) were inconclusive in the primary window. An extended 30-pair
native counter run measured 2.16% fewer cycles/3.12% fewer instructions; Node
used 5.32%/2.94% fewer. Bucket/row setup fell from 13.0% to 3.9% of isolated
native samples; coverage/spans remain 66.06% native and 48.67% Node. Peak
affected native scratch rose 56,056→60,512 bytes and the standalone WASM glyph
batch used one extra 64 KiB page (formula memory unchanged). All output hashes
and 320,000 differential cases matched; formatting, strict Clippy, 300
workspace tests, release WASM/TypeScript 5.8.3, 12 frontend contracts, smoke
and bridge compatibility passed.

## Glyph edge-start height indexing fifth wave on 2026-12-17

Glyph rasterization now indexes edge starts by vertex height, reducing
active-list scans while preserving coverage arithmetic and work charges. The
accepted change is `a45e566`, merged as `e62342d`.

Alternating pinned release pairs against `f9f5697` measured native RGBA
103.61→88.33 ms (15/15, -15.50%), native PNG 146.59→132.59 ms (15/15, -9.02%),
all bundled glyphs 120.45→95.89 ms (15/15, -21.38%), fractional glyphs
69.60→49.75 ms (14/15, -26.24%), Type 1 35.49→33.17 ms (14/15, -7.07%),
Node/WASM RGBA 144.86→133.82 ms (27/30, -7.44%), Node glyphs 148.33→139.89 ms
(24/30, -6.35%) and Node fractional 97.16→89.66 ms (24/30, -7.55%); Node CFF
was inconclusive (13/30, +1.31%). Native RGBA used 14.88% fewer cycles/9.27%
fewer instructions (7/7 counters) and Node used 8.98%/6.87% fewer. All output
hashes and 280,000 differential cases matched; formatting, strict Clippy, 289
workspace tests, release WASM/TypeScript 5.8.3, 12 frontend contracts, smoke
and bridge compatibility passed. Coverage/span filling remains 68.51% of
native RGBA and 50.17% of Node samples; vertex bucket lookup now merits
profiling.

## Native math row storage and SVG transform reuse fifth wave on 2026-12-17

Math layout now reserves row storage and avoids discarded number/operator
markup, while SVG emission shares source escaping and reuses exact transform
text within each SVG. The accepted change is `366a4ed`, merged as `ab2e238`.

Across 21 alternating pinned release pairs, native complete SVG improved
7.156→6.434 ms (17/21, -11.15% median paired), flat expressions
5.495→4.233 ms (20/21), scripts 4.435→3.504 ms (21/21), fractions
2.880→2.460 ms (19/21), macros 6.938→6.015 ms (20/21) and Node/WASM SVG
23.996→22.355 ms (18/21, -4.94%). Raster results were inconclusive; WASM grew
1,738 bytes. Native SVG instructions fell 54.660M→47.364M (9/9) and
allocations 39,390→33,355 per batch; layout fell 2.662→2.284 ms and
glyph/rule emission 1.468→1.071 ms, with sequential path hashing ~1.27 ms.
Exact SVG/RGBA/PNG/Node hashes (`957d0824…`, `3cd9ef78…`, `eec6a7dc…`,
`35954b38…`, `0bd0c7d1…`), 831 public API comparisons and 4,096 seeded WASM
cases matched. Formatting, strict Clippy, 290 workspace tests, release
WASM/TypeScript, 12 frontend contracts and strict smoke passed; full
conformance retains 33 skips/1,928 unadapted/one unsupported case.

## WASM analysis label indexing and direct decode fourth wave on 2026-12-17

The WASM bridge now resolves analysis label IDs by kind instead of repeatedly
scanning previous kinds while preserving first-seen order, moves owned symbol
names and diagnostic messages into responses, skips building a full line index
when metadata positions are empty, thresholds short decimal field lengths, and
decodes diagnostic/symbol rows at fixed DataView offsets in TypeScript. Public
types, wire format and logical limits are unchanged.

Node public pairs against `922843b`: report 0.936→0.847 ms (-9.4%, 25/25),
numbers 0.930→0.840 ms (-9.7%, 23/25), diagnostics 0.122→0.112 ms (-7.7%,
22/25), Unicode 0.0259→0.0243 ms (-6.3%, 20/25), bulk 3.331→2.469 ms (-25.9%,
25/25), bulk Unicode 5.824→4.373 ms (-24.9%, 25/25); paper/macro/many/article/
error were small/inconclusive. Chromium pairs improved report 0.849→0.736 ms
(-13.4%, 16/19), numbers 0.807→0.693 ms (-14.1%, 18/19), paper 0.099→0.091 ms
(-8.6%, 16/19), diagnostics 0.120→0.111 ms (-7.9%, 15/19), bulk 7.329→4.571 ms
(-37.6%, 19/19) and bulk Unicode 8.643→5.757 ms (-33.4%, 19/19). Cold/follow-up
article timing was noisy/inconclusive. 757 Node differential cases plus 16
Chromium fixtures matched across all four bridge/WASM combinations, exact 32
MiB acceptance/+3-byte rejection, PDFs/source maps/text/pixels, and 12 frontend
contracts passed. WASM grew 2,662 bytes and emitted JS 417 bytes; Node report
metadata stage fell 29.69→14.56 µs in the separate probe while Rust execution
was 620→541 µs.

## LSP semantic token storage reuse and batched integers on 2026-12-17

Semantic-token caches now reuse token storage across edits, retain displaced
words for historical results and batch small JSON integers, preserving
eviction/output limits. The accepted change is `e622461`, merged as `782e5ae`.

Pinned alternating release pairs versus `3179c37` measured 301 kB post-edit
delta 1.102→0.462 ms (13/13), expanded paper delta 0.533→0.302 ms (11/13),
citation-heavy delta 0.341→0.246 ms (12/13), repeated full 1.004→0.750 ms
(30/30), dense replacement 0.883→0.729 ms (26/30) and 20-edit session
127.994→123.667 ms (8/13, mixed). Each edit/delta requested 2.30 MB fewer
bytes at unchanged allocation count; minor faults fell 360→0 on first delta
and 113→0 on subsequent deltas. The Unicode session was initially slower then
improved in 16/21 quieter pairs; symbols/references were neutral. Formatting,
strict Clippy, 293 workspace tests, 7/7 LSP frontend contracts, smoke/verifier
and 3,146 timed + 8,628 differential replay bodies per binary matched (delta
SHA-256 `3c0e6b8d…`, repeated-full `2928135b…`). Parsing, dependency discovery
and document rebuilding remain the largest session costs; historical IDs
across multiple length-changing edits can require one full reconstruction.

## Compact TeX body reads through expanded list scanning on 2026-12-17

The TeX execution engine now eliminates intermediate token copies during macro
body scanning by aligning raw/expanded result types and inlining the body
reader; the undefined-control diagnostic is boxed. The accepted change is
`304c1bd`, merged as `a928a82`.

Pinned alternating release pairs against `c5ecea1` with document cache
disabled measured cycles/token: rain-gauge 184.98→177.62 (-4.05%, 6/7),
research-paper 168.68→155.35 (-7.65%, 7/7), charging-slides 176.90→165.48
(-5.85%, 7/7), fresh kernel+rain-gauge 152.27→148.06 (-2.59%, 5/5) and a
definition probe 188.59→145.75 (-23.71%, 7/7). Median wall time fell
800→760 ms, 1,582→1,431 ms, 3,026→2,804 ms and 23.49→22.80 s respectively;
rain-gauge preamble fell 376→349 ms and research-paper 581→549 ms. Repeated
body-pass results were mixed; macro/primitive controls were inconclusive
(+0.91%/+2.05% paired regressions) and allocations were essentially unchanged.
Formatting, strict Clippy, 286 workspace tests, native/WASM builds, 14,256
differential executions (6,622 errors) plus 1,486 malformed-format rejections,
1,985 conformance outcomes, PDF/AUX/diagnostics/18 rendered images and kernel
payload SHA-256 `d154fe2e…` matched. `next_raw` remains 19–23% of samples,
followed by expansion dispatch at 9–12%.

## LSP borrowed-data direct JSON response writer on 2026-12-17

Large LSP response types (semantic token slices, document symbols and literal
references) are now encoded directly from borrowed data by a bounded writer
that preserves JSON limits, escaping, framing and admission checks. The
accepted change is `685e1d7`, merged as `3bba060`.

Across 13 alternating pinned release pairs, repeated full semantic tokens
improved 68%, dense delta 69%, document symbols 55% and references 47%;
repeated-full allocation requests fell from ~7.83 MB to 469 KB per response.
Small post-edit deltas sometimes slowed 0.1–0.5 ms, implicated in allocator
history/minor page faults; longer edit sessions were mixed. Integer emission
and measurement now account for ~89% of sampled repeated-full CPU. Formatting,
strict Clippy, 287 workspace tests, 7/7 LSP frontend contracts, smoke/verifier
and 3,146 matrix + 2,496 hot + 5,081 differential replay bodies per binary
matched (repeated-full SHA-256 `2928135b…`); an independent stale-error/
diagnostics-ordering race reproduced on baseline as well.

## Native format source-span validation streaming on 2026-12-17

Native format restore now streamlines source-span validation/relocation while
preserving cross-source origin checks. The accepted change is `91e3986`,
merged as `8ec20fa`.

Against `dfdc022`, stock decode medians were 50.33→49.03 ms (27/41) and the
minimal CLI setup 78.63→78.43 ms (54/101); rain-gauge setup 82.90→81.08 ms
(8/13), research-paper 79.81→80.51 ms (4/9) and charging-slides 80.57→85.61 ms
(3/7) were mostly overlapping/inconclusive. The complete minimal CLI build
retired 10.65 million fewer instructions in all 15 hardware-counter pairs;
allocation counts/bytes were unchanged. Remaining setup cost is dominated by
format decoding and reading the 38 MB snapshot. Formatting, strict Clippy, 286
workspace tests, release builds, strict smoke, all 1,985 conformance outcomes
and nine rendered example pages matched; added tests cover cross-source
origins and damaged/stale cache inputs.

## BibTeX in-loop builtins and tail-call depth on 2026-12-17

BibTeX builtins and variable accesses now execute directly in the interpreter
loop, and tail calls reuse the current interpreter depth. Accepted commits
`2f825ea` and `c028e4c` were merged as `453f852` and `2fc99eb`.

Against `c5ecea1`, paired release medians improved: 2,750 plain style iteration
74.18→53.12 ms (13/13, -27.60%), 3,850 plain iteration 100.10→82.84 ms
(10/11), 2,750 plain CLI 100.81→84.81 ms (12/13, -12.65%), abbrv
100.01→81.76 ms (9/9), unsrt 71.75→61.60 ms (22/25), alpha 112.81→96.36 ms
(9/9), 3,850 plain CLI 132.63→111.24 ms (9/9), 990 name-heavy 59.13→51.67 ms
(8/9), 2,750 crossref-heavy 106.41→87.32 ms (9/9), 110-entry bibliography stage
7.68→6.25 ms (11/11, -17.31%) and complete 110-entry build 358.71→342.72 ms
(16/24, -4.65%). Complete research-paper was inconclusive (1459.63→1419.98 ms,
2/5). Plain retired 13.66% fewer instructions and 46.45% fewer branch misses
across 11/11 counter pairs; allocation counts/bytes were identical. Formatting,
strict Clippy, 286 workspace tests, 1,040 differential cases, 1,985 conformance
outcomes, exact BBL/BLG/AUX/PDF/stdout/stderr and 12 rendered pages matched.
Interpreter/builtins remain 32.99% combined sampled cost.

## Fast Math symbol/fence reuse and list dispatch fourth wave on 2026-12-17

Fast Math now simplifies list dispatch, precomputes symbol/fence markup and
reuses macro argument storage; the compiled module shrank 589 bytes. The
accepted change is `ee1b9b0`, merged as `b5de060`.

Warm paired Node measurements reduced median µs/call: ordinary 1.777→1.659
(-7.2%, 39/45), browser corpus 1.831→1.694 (-7.4%, 39/45), long lists
57.130→43.271 (-22.6%, 44/45), large expressions 87.733→78.204 (-10.6%,
41/45), repeated macros 92.292→83.031 (-10.2%, 40/45) and error mix
14.432→13.100 (-10.9%, 42/45); Chromium reductions were 4.9%, 4.7%, 17.2%,
5.9%, 12.7% and 10.6% respectively. All 21,692 differential outcomes, 78,400
exhaustive cases, 120,000 seeded fuzz results and 25,672 boundary results
matched; Chromium matched all 630 workload entries and 160 normalized KaTeX
0.19.1 comparisons; official Node ratios were 33.66× compact, 21.15× mixed and
20.36× dense. TypeScript 5.1.6/5.9.3, strict Clippy, 278 workspace tests,
native/WASM builds, smoke and 12 frontend contracts passed. `readList` remains
23.3% of ordinary Node samples and string consumption ~30%; cold startup,
short macro-heavy formulas, small tables and forced layout were inconclusive.

## LSP UTF-16 range reuse and diagnostics grouping on 2026-12-17

LSP response construction now reuses UTF-16 positions across ordered ranges,
groups references by document and eliminates a diagnostics deep copy. The
accepted change is `4d415b1`, merged as `9c9ad5d`.

Pinned alternating release pairs on generated long Unicode lines measured
document symbols 112.27→9.99 ms (15/15), references 56.00→2.41 ms (15/15) and
edit diagnostics 26.37→3.30 ms (15/15); on the 301 kB mixed fixture each edit
saved 1,480 allocation calls and 87,061 requested bytes. Ordinary-document
latency remained inconclusive. Formatting, strict Clippy, builds, 276
workspace tests, 7/7 LSP frontend contracts, smoke/verifier and 4,702 timed
response bodies plus 5,040 differential responses per binary matched exactly.
Repeated full token responses still spend ~49% sampled CPU in JSON emission,
24% dropping JSON values and 22% constructing token values; no semantic-token
speedup is claimed. A standalone direct writer halved serialization time but
requires out-of-scope wire-crate changes; slower token-scanning experiments
were reverted.

## BibTeX value/concatenation buffers and byte-slice style strings on 2026-12-17

BibTeX database/name parsing now reuses value and concatenation buffers and
reduces name allocations, with a single borrowed byte-slice path for style
strings replacing extra generic `new_text` specializations. Accepted commits
`d86484b`, `308da8c` and `f857303` were merged as `8591606`, `2b84061` and
`482fa43`.

Against `7a6d6ad`, paired release measurements improved 2,750-entry plain
107.41→102.31 ms (23/33), abbrv 106.11→98.03 ms (13/17), unsrt 78.16→75.03 ms
(12/17), alpha 127.09→116.49 ms (14/17), 3,850-entry plain 151.25→136.05 ms
(12/13) and isolated 110-entry 3.559→3.359 ms (15/15, -6.45%); 2,750 isolated
improved 6.87% (14/15) and 3,850 isolated 10.30% (11/11) in the final follow-up.
Plain allocation requests fell 36% (734,641→468,587). The initial small-build
regression from code-placement/branch-prediction shifts was traced to three
`new_text` specializations; sharing one byte-slice path cut 1,456 executable
bytes and changed branch misses from +4.01% to −0.24% with 0.217% fewer
instructions across 50 counter pairs. The final 110-entry full-build paired
95% interval spans −1.40% to +1.17% (356.43→357.47 ms, 70/136 wins), so no
whole-paper speedup is claimed; style dispatch remains 47.74% of bibliography
cycles and TeX execution dominates complete builds. Formatting, strict Clippy,
270 workspace tests, release/WASM builds, 877 differential cases, 1,985
conformance outcomes, exact BBL/BLG/AUX/PDF/stdout/stderr hashes and 12
rendered pages matched.

## PDF 16-bit stencil packing and indexed palette emission on 2026-12-17

PDF image embedding now specializes 16-bit grayscale/RGB color-key stencil
packing and writes indexed palettes directly into PDF objects. The accepted
change is `fe9bdeb`, merged as `73b6001`.

Nine alternating pinned release pairs against `1b5d7f0` measured 12-panel atlas
build 449.02→375.13 ms (9/9, -14.58% paired whole-build median), atlas
render/publish 106.71→48.77 ms (9/9), XObject generation 103.67→44.88 ms (9/9),
RGB16 stencil packing 6.04→2.01 ms (9/9) and 120-palette formatting
2.10→0.17 ms (9/9). Palette allocation requests fell 9,893→9,533 (284,520
fewer requested bytes; mixed fixture +690 bytes). DEFLATE consumed 30.50 ms of
the remaining 44.88 ms atlas image-writing stage; mixed/repeated-image builds
remained inconclusive. All 15 PDFs/four AUX files matched exactly, 228 rendered
pages matched text/pixels at 72/144 dpi, and 924 objects/658 streams/44 soft
masks/16 JPEG payloads/84 independent stencils matched. Workspace tests,
formatting, strict Clippy, native/WASM builds, smoke and 1,985 conformance
outcomes passed.

## Borrowed raw tokens in expansion dispatch on 2026-12-17

Expansion dispatch now borrows raw tokens instead of making two intermediate
stack copies; a separate frame/argument rewrite that regressed scanner and
nested replay was discarded. The accepted change is `711f1c9`, merged as
`a69df5e`.

Alternating pinned release pairs against `31d95c1` measured cycles/executed raw
token: fresh kernel+rain-gauge 159.52→152.41 (5/5), macro loop 398.10→364.80
(7/7), primitive loop 234.01→232.23 (5/7), warm rain-gauge 193.26→187.73 (6/7),
research-paper 170.80→165.45 (6/7), charging-slides 179.43→177.33 (5/7) and
physical scanner neutral (237.49→237.61, 3/7). Fresh median wall fell
24.640→23.597 s (CPU 24.520→23.490 s). Kernel branch misses rose 5.43% and
median peak RSS rose 560/612 KiB on macro/scanner workloads; allocation counts
were effectively unchanged. `next_raw` is 22.11% of fresh samples,
`next_expanded_token_in` fell 16.49%→12.02%. Formatting, strict Clippy, 262
workspace tests, release/WASM builds, 13,533 differential cases (6,210 errors)
plus 1,486 malformed-format rejections, 94 timed executions, 18 rendered page
images, 1,985 conformance outcomes and kernel payload SHA-256 `d154fe2e…`
matched.

## Type 1 decryption and charstring operand second wave on 2026-12-17

Type 1 decryption now processes paired bytes more efficiently, parses
integers with bounded operand storage, short-number dispatch is tuned and
OtherSubrs handling is streamlined. The accepted change is `5e19fe3`, merged
as `9d047a6`.

On 36 alternating pinned release runs (36 fonts), eexec decryption
1.288→1.159 ms (9/9, -10.7%), charstring decryption 1.111→1.033 ms (9/9,
-7.1%), program decode 5.736→5.347 ms (11/11, -6.5%), glyph outlines
5.760→5.158 ms (9/11, -12.3%), parse+decode+outline 13.864→12.946 ms (10/11,
-7.5%) and PDF font preparation 7.388→7.014 ms (10/11, -4.8%). Outline
allocations fell 16,906→9,458 (-44.1%); retired instructions/cycles/branches
fell 13.0%/11.8%/18.5%. Whole-document speedup was inconclusive (research-
paper/thermal-ring 3/7 wins each; source-pdf 11/21). All 271 workspace tests,
formatting, strict Clippy, release/WASM/TypeScript, frontend contracts, strict
smoke and 1,985 conformance outcomes matched; 1,327 installed PFBs (299,311
outlines, 9,437,048 commands, 205 expected glyph errors), 32,508 charstring
mutations, 5,502 malformed PFB mutations, four PDFs/three AUX/six rendered
pages matched. Decryption remains 15.05% of source-pdf samples and interpreter
dispatch 60.18% of isolated outline samples.

## Incremental semantic symbols, diagnostics and citations on 2026-12-17

Token-boundary-preserving edits now retain symbols, reference bindings,
diagnostics and lazily collected citation spans; edits that could change
semantic interpretation still trigger fresh analysis. The accepted change is
`1f8b268`, merged as `a3956f5`.

Fifteen alternating pinned release pairs measured edit-to-diagnostics:
301 kB mixed 8.633→5.655 ms (15/15), expanded research paper 7.366→5.712 ms
(14/15), 5,000 separate citations 2.906→2.227 ms (15/15) and one 5,000-key
list 1.416→1.397 ms (10/15, inconclusive). Direct reparse plus citation access
improved 4.221→1.568 ms (mixed), 1.826→0.640 ms (paper) and 0.922→0.277 ms
(separate citations), all 15/15. A single long citation list regressed
0.237→0.258 ms in direct testing, some fallback batches were slower, and
AMS/kernel needed full parsing; semantic-token/document-symbol requests showed
no reliable gain. All 262 workspace tests, strict Clippy, formatting, builds,
7 LSP frontend contracts, 600,000 randomized/targeted comparisons, 16,904
corpus edits, 8,544 audit files/45 reproducers and 6,978 timed response bodies
matched; JSON emission/UTF-16 conversion remain significant costs.

## PDF font metadata and object-offset emission on 2026-12-17

PDF font metadata, ToUnicode CMaps, width/encoding tables, stream assembly and
object/xref offsets are now written directly. The accepted change is `ff0d0ce`,
merged as `19c0074`.

Five alternating pinned pairs measured CPU medians: 36-font metadata
627.69→438.15 µs (5/5; wall 636.24→455.51 µs; allocations 1,877→583),
research-paper font metadata 211.81→129.48 µs (5/5), thermal-ring
303.15→197.82 µs (5/5), charging-slides 124.22→76.18 µs (4/5), math/symbols
132.14→91.69 µs (5/5), packed object assembly 90.13→52.62 µs (5/5) and classic
finalization 232.75→152.77 µs (5/5). Full-build improvement was inconclusive:
across 15 pinned 36-font pairs median paired CPU fell 0.85% while elapsed time
rose 2.7%; compression still consumed 12.07 ms of 13.43 ms serialization CPU,
and resource dictionary construction (~6 µs) was unchanged. All 11 PDFs and
nine AUX files matched across 2,993 objects, 231 streams and 21 rendered pages;
formatting, strict Clippy, 262 workspace tests, native/WASM builds and smoke/
local conformance passed. CFF coverage used name-keyed Latin Modern (no
CID-keyed CJK font available).

## DEFLATE short-match specialization and 32-bit flushing on 2026-12-17

The DEFLATE encoder now specializes short-stream matching, filters two-byte
prefixes, skips candidates that cannot extend the best match and flushes 32
bits at once. The accepted change is `da48cb2`, merged as `cea6ec2`.

Nine alternating pinned release pairs against `82d06d9` measured compression:
36 fonts 12.675→9.160 ms (9/9), research-paper 4.194→3.099 ms (9/9),
thermal-ring 5.955→4.156 ms (9/9), charging-slides 2.146→1.556 ms (9/9),
20-page 0.620→0.500 ms (9/9) and image 7.446→6.952 ms (7/9). The 36-font
render-and-publish stage improved 33.62→28.57 ms single-core (7/7) and
28.58→24.19 ms four-core (6/7); whole-build latency remained inconclusive
because TeX execution dominates. Formatting, strict Clippy, 260 workspace
tests, native/WASM builds, 8,500 differential cases, 187 exact compressed
streams, six PDF/AUX comparisons, 32 rendered pages and 1,985 conformance
outcomes matched; allocation counts/bytes were identical.

## In-place outer-command validation in raw token reads on 2026-12-17

Raw token reads now validate outer commands in place, avoiding a full token
copy on successful reads while recovery retains the original origin and
expansion trace. The accepted change is `31d95c1`, merged as `1e51bc7`.

Pinned alternating release pairs against `46b9bfe` measured cycles/token:
fresh kernel+rain-gauge 184.10→156.92 (-14.57%, 5/5), warm rain-gauge
201.61→172.82 (-12.80%, 7/7), research-paper 182.71→157.71 (-12.93%, 7/7),
charging-slides 199.93→175.83 (-12.00%, 7/7), primitive loop 254.46→235.28
(-7.90%, 7/7), macro loop 435.56→417.34 (-2.77%, 6/7) and physical scanner
254.32→234.48 (-7.86%, 7/7). Fresh end-to-end wall fell 28.63→24.19 s
(CPU 28.27→24.08 s; kernel setup ~27.75→23.41 s). Allocations were
essentially unchanged and peak RSS rose slightly on several workloads; shared
host contention affected wall variance. `next_raw` fell from 35.44% to 22.67%
of kernel profile samples; frame dispatch/parameter handling remain prominent
followed by `next_expanded_token_in` at 16.87%. Formatting, strict Clippy, 256
workspace tests, release/WASM builds, 10,377 differential cases (6,042 errors)
plus 1,486 malformed-format rejections, 94 timed output hashes, nine rendered
pages and 1,985 conformance outcomes matched; fixed-clock payload SHA-256
`d154fe2e…` and cross-envelope decode/re-encode matched.

## Incremental LSP syntax reuse on 2026-12-17

The LSP now reuses raw syntax when an edit preserves token/node boundaries,
shifting spans with checked arithmetic, refreshing semantic analysis and
falling back to full parsing whenever equivalence cannot be established. The
accepted change is `4a2623b`, merged as `65b9141`.

Pinned alternating release pairs against `bfbafbf` measured character-edit to
diagnostics: mixed 301 kB 15.11→9.13 ms (9/9), expanded paper 8.71→6.73 ms
(8/9) and 5,000-citation project 4.01→2.94 ms (9/9); a 15-pair confirmation
measured direct reparse 8.22→2.77 ms (15/15) and 68-word batch 14.53→9.15 ms
(15/15). Whole-line edits and both TeX package fixtures fell back to full
parsing; broad replacement batches that forced fallback were 5.2% slower in a
confirmation, and semantic-token/symbol requests showed no consistent gain.
All 400,000 randomized comparisons and 16,904 corpus edit comparisons matched
fresh parsing, all 8,544 audit files/45 reproducers retained identical CLI
outcomes, 5,004 ordered differential response bodies matched, and 253
workspace tests/7 LSP frontend contracts/formatting/strict Clippy/smoke/
verifier passed. Citation extraction and symbol analysis remain the largest
measured costs.

## WASM first-request compilation and allocation reduction on 2026-12-17

Lazy WASM first-request code and name-list allocations were reduced without
changing TypeScript declarations or binary interfaces. The accepted change is
`fdbbc00`, merged as `12471ab`.

First article PDF allocations fell 6,395→5,352 (-16.3%) and second paper
analysis allocations 574→101 (-82.4%); V8 compiled 19,473 fewer WASM body
bytes for first PDF and 24,442 fewer for first analysis; release WASM shrank
6,474,873→6,474,247 bytes. Primed Node second paper analysis improved
0.269→0.207 ms (14/14); cold setup/first PDF were inconclusive (Node setup
30.83→30.75 ms 15/32, Node first PDF 112.55→113.06 ms 19/32, Chromium sync
setup 31.10→30.75 ms 14/24, first PDF 84.45→85.75 ms 9/24), with core TeX
execution and lazy V8 compilation remaining limiters. Formatting, strict
Clippy, 251 workspace tests, native/WASM builds, TypeScript, 12 frontend
contracts, 2,560 differential executions, exact limits/recovery, PDF
extraction/rendering and conformance outcomes passed.

## TeX outer control lookup filtering and scanned-name reuse on 2026-12-17

Outer control lookups now skip impossible binding searches with a conservative
64-bit filter, reuse bounded `\ifcsname` buffers and avoid temporary
active-character strings while preserving watched clock/timestamp reads,
binding restoration and serialized state. The accepted change is `25b816f`,
merged as `a24785f`.

Alternating release pairs measured wide binding lookup 188.08→176.94
cycles/token (9/9, -5.22% paired cycles; wall 506→476 ms), warm research-paper
190.94→185.63 cycles/token (5/5 wall 1682→1627 ms) and warm slides
200.36→197.65 (4/5); primitive-heavy 267.39→265.73 (4/7), macro 430.35→416.92
(4/7), fresh kernel 183.52→182.28 (3/5) and rain-gauge neutral (2/5) were
inconclusive, though every real-document pair retired fewer instructions.
Formatting, strict Clippy, 255 workspace tests, release CLI/WASM, 10,377
differential executions, 1,486 malformed-format rejections, 1,985 conformance
outcomes, nine rendered pages and byte-identical kernel payload
`d154fe2e…`/cross-envelope re-encoding passed.

## Fast Math macro expansion third wave on 2026-12-17

Fast Math now optimizes macro tokenization/lookup, single-token groups and
isolated ASCII scripts while preserving public declarations and exact output.
The accepted change is `90a21a9`, merged as `ca5dc98`.

Across 45 paired Node batches, macro-heavy rendering improved 4.989→4.491 µs
(10.3%, 40/45), error-mix 18.143→15.574 µs (13.1%, 43/45), large grids
26.474→23.265 µs (10.0%, 39/45) and repeated macros 131.748→111.438 µs
(19.8%, 42/45); ordinary/browser corpora, tables, scripts and cold startup
were inconclusive. Chromium repeated-macro batches improved 108.375→86.625 µs
(19.8%, 28/30), macro-heavy 4.202→3.719 µs (15.8%, 26/30) and errors
20.759→19.149 µs (7.9%, 23/30), while forced layout was noisy/inconclusive.
21,366 differential results (13,122 errors) and 78,400 exhaustive cases
matched; Chromium matched 622 workload entries and KaTeX 0.19.1 normalized
outputs; official Node ratios were 34.60× compact, 19.93× mixed and 21.63×
dense. Formatting, strict Clippy, 250 workspace tests, release builds, smoke
and 12 frontend contracts passed. `readList` remains 24.7% of ordinary CPU
samples; compiled module grew 1,654 bytes.

## WASM analysis-location packing and expansion metadata reuse on 2026-12-17

Analysis responses now send packed binary locations, intern symbol kinds,
borrow binary views during reconstruction and reuse a private command snapshot;
PDF responses deduplicate repeated main-source expansion metadata. The accepted
change is `070ac63`, merged as `7a4a434`.

Alternating pinned release pairs measured report analysis 2.023→1.156 ms in
Node (21/21, -43%) and 1.844→0.900 ms in Chromium (13/13, -51%);
research-paper analysis 0.289→0.148 ms (20/21) and 0.249→0.113 ms (13/13);
lexer-heavy numbers 1.305→0.910 ms (19/21) and 1.167→0.778 ms (13/13);
diagnostics 0.315→0.130 ms (21/21); Unicode 0.123→0.033 ms (21/21). Macro PDF
improved 3–4% (2.796→2.592 ms in longer Chromium batches, 16/21) with JSON
18,434→5,934 bytes; 48-file and article PDF/cold startup had no reliable gain
and synchronous Chromium cold setup showed a possible 5–6 ms regression.
All 244 Rust tests, 555 differential cases across four bridge/WASM
combinations, 32 MiB limit recovery, public declarations, PDF bytes,
extracted text/pixels, formatting, strict Clippy, release WASM/TypeScript and
12 frontend contracts passed. WASM grew 9,300 bytes.

## Six-byte initialization provenance slots on 2026-12-17

Initialization provenance slots now pack trace IDs and hash fingerprints into
six bytes (from eight) while preserving exact identity comparisons. The
accepted change is `01f3c06`, merged as `429d781`.

Macro-heavy peak RSS fell 21,956→20,304 KiB (13/13 pairs) with 4,194,288 fewer
cumulative allocated bytes; kernel table allocation fell 2,097,136 bytes and
one-million-entry allocation fell 8,388,592 bytes. No general speedup was
established: macro wall 439.98→443.63 ms (6/13), primitive 400.09→394.96 ms
(3/13), kernel 30,032→28,639 ms (4/5), rain-gauge 898.14→882.97 ms (2/5),
research-paper 1659.52→1691.79 ms (2/5) and slides 3514.76→3511.39 ms (4/5);
macro instructions rose 1.38% and warm RSS was slightly higher despite equal
allocation counts/bytes. A standalone 16-byte body prototype passed 1,764
boundary combinations but was withheld because its shared-body handle changes
decoder allocation accounting. Formatting, strict Clippy, 242 workspace tests,
native/WASM releases, 10,365 differential executions, 1,486 malformed-format
rejections, exact round-trips/format payload SHA-256 `d154fe2e…`, 1,985
conformance outcomes and nine rendered pages matched. `next_raw` remains
35.97% of kernel samples.

## LSP ordered-edit UTF-16 reuse on 2026-12-17

LSP now reuses UTF-16 offsets across ordered edits in one change batch while
preserving atomic validation, CRLF handling and replacement semantics. The
accepted change is `88e7ed1`, merged as `ab74ef5`.

Eleven alternating pinned release pairs measured first-edit-to-diagnostics:
mixed 68 descending edits 35.34→14.53 ms (11/11), 68 ascending edits
35.57→14.46 ms (11/11), citation project 21.66→9.21 ms (11/11), amsmath.sty
12.34→4.92 ms (11/11) and latex.ltx 102.57→43.86 ms (11/11); single-edit was
15.75→14.46 ms (13/17, mostly overlapping). Large ordered batches improved
57–63%; open/unrelated request timing overlaps. All 3,510 timed bodies and
5,012 differential frames matched exactly (combined response-row SHA-256
`87590ab0…`); 243 workspace tests, formatting, strict Clippy, release builds,
7/7 LSP frontend contracts, smoke and conformance/verifier passed. A syntax-
node reuse experiment that slowed cold opens was discarded. Remaining limiter
is syntax reparsing/tree/symbol/citation analysis; JSON emission and teardown
dominate repeated full semantic responses.

## TeX PDF literal operands and special payload allocation on 2026-12-17

TeX PDF literal parsing now handles short decimals directly and special
payloads reserve bounded storage up front without changing PDF serialization.
The accepted change is `addb8a5`, merged as `8f04113`.

Eleven alternating pinned release pairs against `4d4425d` measured paths
58.922→46.427 ms (10/11, -21.65% wall; CPU -23.25%), matrices 61.505→46.653 ms
(11/11, -22.13%; CPU -23.17%), paper-size specials 26.462→24.067 ms (10/11,
-8.40%) and long DVI specials 110.719→107.310 ms (8/11, -2.54%). Literal
visitation improved 36.8–37.1%; allocation pairs eliminated 180,000 long-
special reallocations and 38,400 paper-size reallocations without higher peak
heap. Real-project results were inconclusive: charging-slides 1.54% faster in
full runs but 2.24% slower with timing instrumentation, research-paper
unchanged, thermal-ring wall 3.77% slower while CPU improved 0.27%; token
processing remains dominant. All 235 workspace tests, 576,000 numeric
comparisons, 10,433 TeX differential cases, exact PDF/AUX/streams, 52 rendered
pages (2,202 link records), seven WASM PDF fixtures, formatting/strict Clippy
and conformance outcomes matched.

## Glyph outline active-crossing reuse fourth wave on 2026-12-17

Glyph rasterization now reuses active crossings across rows, retires spent
edges and computes the last covered pixel more efficiently. The accepted
change is `34fe841`, merged as `d8a289e`.

Alternating pinned release pairs against `4d6e4c4` measured native RGBA
105.21→100.15 ms (19/22, -4.20%), Node/WASM RGBA 151.49→146.32 ms (17/22,
-2.13%), native all-glyphs 121.15→111.72 ms (11/11, -8.27%), native fractional
66.88→63.31 ms (10/11, -5.84%) and Node fractional 101.06→94.84 ms (11/11,
-5.58%); PNG 150.18→146.73 ms (14/22) was inconclusive. Native RGBA
instructions fell 2.18% and cycles 4.91% (7/7 each); Node instructions fell
2.43% (7/7). Coverage/span filling remains 68.31% of native and 54.95% of Node
samples. Byte-identical outputs matched across all 154 expressions, 2,731
glyphs, 1,188 Type 1 renders, extra math fonts/colors, 280,000 synthetic
comparisons and bridge-limit recovery; formatting, strict Clippy, 230 tests,
release WASM/TypeScript, 12 frontend contracts, smoke and conformance outcomes
passed (existing unadapted/unsupported full-conformance gaps remain).

## Preamble reuse across UTC minutes on 2026-12-17

The opt-in build cache now checks the clock registers used across all
passes. Isolated startup replay can refresh LaTeX's hour, minute and
timestamp bindings when all other state, including token counts, agrees.
Changes in startup token cost can still force a miss.

Five alternating pinned release pairs per example compared against
`ef6d474` with warm formats. The CLI's UTC clock advanced from 12:20:59
to a different minute on each warm run. Wall and process CPU timings
used real elapsed time. Both caches hit 15/20 times, up from 0/20.
Each hit ran one execution and preserved the logical pass count.

| Example | Median warm wall (ms) | CPU (ms) | Wall wins | Logical passes |
|---|---:|---:|---:|---:|
| rain-gauge | 1,066 → 440 | 1,037 → 434 | 5/5 | 2 |
| research-paper | 1,972 → 674 | 1,909 → 656 | 5/5 | 3 |
| charging-slides | 3,997 → 4,033 | 3,880 → 3,898 | 1/5 | 2 |
| thermal-ring | 1,990 → 853 | 1,951 → 821 | 5/5 | 3 |

Charging Slides missed because PGF uses `\time` to seed its random
generator. Its cold median also rose from 3,768 to 3,829 ms (0/5 wins).
Cold results varied across projects. On hits, median auxiliary validation
took 36–82 ms, prefix validation 28–59 ms and decode 83–105 ms. A warm
Rain Gauge profile put cache hashing and raw token scanning at about 14%
of cycles each. PDF, AUX, generated files, stdout, diagnostics and untimed
stderr matched across the four projects. A separate natural clock run
confirmed both hits across a UTC minute on Rain Gauge.

The additional binding checks also run with caching disabled. Seven
alternating pairs measured 0.39% more instructions on a macro workload
and 2.02% more on Charging Slides. Wall times overlapped on both.

## Running-clock preamble cache verification on 2026-12-17

Format startup now tracks on-request accesses to the startup timestamp
binding in a format so the opt-in cache can verify isolated startup states at
the old and new timestamps, refresh the literal timestamp macro while
preserving origins, and invalidate eligibility if the timestamp is accessed
again later. The accepted changes are `3a07aeb` and `8309845`, merged as
`695e0ab` and `ffdf570`.

Five alternating pinned release pairs per example on running wall clocks gave
median wall time (baseline→candidate, cache opt-in): rain-gauge 1,301→569 ms
(5/5), research-paper 2,361→861 ms (5/5), charging-slides 4,288→1,673 ms (5/5,
4/5 hits) and thermal-ring 2,297→968 ms (4/5, 4/5 hits); CPU medians fell
1,148→475, 2,166→768, 4,097→1,563 and 2,141→893 ms. Both caches hit 18/20
times versus zero baseline hits; all 20 fixed-clock pairs hit. PDF/AUX/
generated/stdout/stderr hashes matched. Cache-disabled probes added 0.24%
(macro) and 0.36% (slides) instructions, with cycle changes −0.09% and −1.25%.
Formatting, strict Clippy, 223 workspace tests, strict smoke and all 1,985
conformance outcomes matched. At that revision the opt-in cache
(`LATECH_BUILD_CACHE=1`) required the same UTC minute.

## Hyphenation exception keys and unreachable pattern starts on 2026-12-17

The hyphenation matcher now borrows exception keys, skips trie starts beyond
the last permitted break and shares ordered point emission across both trie
representations. The accepted change is `87d2866`, merged as `e6229f0`.

Alternating pinned release pairs against `df23bcf` measured direct-trie
matching over 128k queries 89.77→78.80 ms (27/30), decoded-trie matching
60.33→54.80 ms (23/30), 42-page matching 13.26→12.40 ms (7/7), 42-page
hyphenation 34.49→33.40 ms (7/7) and 42-page full CLI 468.25→462.47 ms
(8/14, inconclusive). The 42-page workload eliminated 7,752 allocations and
222,944 requested bytes; isolated matching/format operations executed 7.4%
fewer instructions in all seven counter pairs. Instrumented pattern-load time
regressed in seven pairs and uninstrumented initialization was mixed, so
whole-build speedup is not claimed; a multilingual slowdown did not reproduce
in 15 follow-up pairs. All 225 workspace tests, 1,985 conformance outcomes, 66
rendered pages, AUX/source maps/diagnostics, 384 differential paragraphs and
saved-format round-trips matched; formatting, strict Clippy and native/WASM
releases passed. `next_raw` remains 20–32% of sampled cycles.

## Exact decimal PDF content operands on 2026-12-17

PDF content-stream drawing now formats short decimal operands directly when
they round-trip exactly, preserving signed zero and falling back to Rust
formatting otherwise. The accepted change is `9854638`, merged as `c59235c`.

Pinned release CPU pairs measured drawing stages: 11,200 image placements
5.055→2.704 ms (7/7), mixed graphics 11.846→7.357 ms (7/7), colored table
1.336→0.888 ms (7/7) and thermal-ring 0.528→0.489 ms (5/5). Whole-build wins
remain inconclusive under concurrent load; charging-slides, research-paper and
large PNG showed no clear drawing improvement, and DEFLATE remains the main
PDF serialization cost. All 300 timed builds matched reference outputs; nine
fixtures matched across 47 rendered pages, 459 PDF objects and 162 streams;
14 additional CLI cases (8 expected errors), formatting, strict Clippy, 225
workspace tests, WASM checks, smoke and the verifier passed. Allocation counts
were effectively unchanged.

## Macro argument streaming and delimited-slice capture on 2026-12-17

Argument replay now yields the first token directly, and delimited argument
collection captures the inner token slice without rescanning or shifting
tokens. The accepted change is `0237693`, merged as `be21a8d`.

Pinned alternating release pairs against frozen `d823e2b` measured median user
cycles per raw token: delimited 230.01→176.74 (-21.52%, 7/7), deep nesting
146.87→128.22 (-12.72%, 7/7), nine arguments 312.22→281.54 (-9.09%, 7/7),
mixed macros 447.12→429.47 (-3.84%, 6/7), primitive 269.21→259.11 (-3.58%,
7/7), fresh kernel 206.00→193.07 (-6.84%, 5/5), rain-gauge 222.48→210.19
(-5.69%, 7/7), research-paper 200.19→187.88 (-8.31%, 7/7) and
charging-slides 211.02→201.24 (-5.32%, 7/7). Fresh-kernel CPU median fell
30.88→29.39 s. Separate warm repeats confirmed wall reductions of 7.78%
(rain-gauge) and 3.71% (charging-slides). Token-register replay regressed
1.43–2.35%; peak RSS stayed within 40 KiB across synthetic workloads.
All 10,365 differential executions matched (diagnostics, origins, traces,
budgets, cancellation), all three PDFs and nine rendered pages matched, and
fixed-clock kernel payload SHA-256 `d154fe2e…` matched. Formatting, strict
Clippy, 223 workspace tests and release/WASM builds passed. Remaining limiter:
`next_raw` at 37.69% of kernel samples and expansion provenance at 35.79% of
mixed macro execution.

## TeX alignment cells and math-list allocation on 2026-12-17

TeX alignment finishing now reuses naturally fitting cells when contents
remain valid and reserves row storage; math-list conversion reduces temporary
allocations and moves lists into their output. The accepted change is
`7bf8e42`, merged as `156c0d8`.

Eleven alternating pinned release pairs measured grid finishing 14.62→9.22 ms
(11/11), mixed spans 8.83→6.25 ms (11/11), vertical finishing 5.00→2.73 ms
(10/11) and AMS finishing 4.07→3.18 ms (5/5); formula conversion 8.25→8.14 ms
(6/11) was inconclusive. Grid finishing allocations fell 48,350→17,142 and
requested bytes 28.5M→8.8M; formula conversion allocations fell
73,480→63,360. Full-build wins were mixed: grid 107.62→99.38 ms (9/11), mixed
spans 72.88→66.51 ms (8/11), vertical 59.61→55.51 ms (9/11), formula
47.31→44.72 ms (8/11), AMS 583.76→574.35 ms (3/5) and 42-page control
460.60→446.57 ms (3/5); 18-page table pooled median was 0.8% slower with
overlapping ranges (398.43→401.58 ms, 8/21), thermal-ring/research-paper were
unchanged/inconclusive, so no whole-paper speedup is claimed. Formatting,
strict Clippy, 215 workspace tests, native/WASM releases, all 1,985
conformance outcomes, 249 differential jobs (36 expected errors), four
cancellation checks, 19 source maps/14 AUX outputs and 191 rendered pages
matched; geometry was cross-checked against e-TeX DVI output.

## Local provider path resolution and input reads on 2026-12-17

The Linux local provider now avoids redundant path-walk canonicalization for
candidates already confirmed absent and reuses bounded read buffers, with no
persistent resolution cache. The accepted change is `bd4c769`, merged as
`7386ba3`.

Eleven alternating pinned release pairs measured isolated provider wall
245.41→177.26 ms (11/11, -30.48%) and CPU 244.55→176.47 ms (11/11); missing
inputs 11.10→2.62 ms, indexed tree 27.29→19.02 ms, staged inputs 33.02→8.77 ms
and journal replay 66.53→55.21 ms all improved 10–11/11. Whole-document wall
remained inconclusive (rain-gauge 907.73→914.49 ms 3/6; research-paper
1837.78→1812.81 ms 4/6; charging-slides 3628→3626 ms 2/6; thermal-ring
1895→1872 ms 4/6). Charging-slides reduced `readlink` calls 23,260→17,613 and
reads 3,088→1,495 with identical bytes/open order; thermal-ring added 64
`statx` calls. Token execution remains the main limiter; warm preamble replay
is 0.094–0.214% of whole-build time. All 209 workspace tests, formatting,
strict Clippy, debug/release builds, smoke/conformance verifier, four PDF/AUX
outputs and 11 rendered pages matched. Linux x86-64 only was measured.

## CFF font parsing and Type 2 charstring decoding on 2026-12-17

CFF INDEX/DICT and Type 2 charstring decoding now use single-pass INDEX
decoding, bounded duplicate-identifier bitsets and a separate fixed 48-slot
operand stack from path construction. The accepted change is `09e248a`, merged
as `c8fb605`.

Eleven alternating pinned release pairs measured CFF parse 3.717→1.885 ms
(11/11), font load 4.133→2.332 ms (11/11), Type 2 decode 260.534→126.424 ms
(11/11) and complete load+outlines 316.126→175.805 ms (11/11, -44.4%).
Combined allocation requests fell 3,418,016→471,222, cumulative requested bytes
560,978,681→400,309,053. Whole CLI timings remained inconclusive (CFF PDF
4.438→4.282 ms 13/21; Type 1 6.571→6.535 ms 9/21). Differential checks matched
13,251 table mutations/truncations, 71,452 charstrings (51,804 errors), exact
outline/metric hashes (`57240220…`), both PDFs/AUX/rendered pages/glyph
PNG/SVG/WASM parity, 212 workspace tests, strict Clippy, native/WASM builds and
conformance. Interpreter dispatch remains 48% of public-outline samples but
only ~2.06% of a complete CFF compile; synthetic CID/custom-encoding coverage
was used beyond installed name-keyed fonts.

## TeX ligature-source ranges and shaping second pass on 2026-12-17

Glyph shaping now tracks contiguous ligature source ranges as word indices,
materializes surviving ligatures once and reuses decoded kern amounts; empty
word flushes bypass shaping and box node appends retain checked arithmetic.
Accepted commits `3134e84` and `9f596d3` were merged as `9fb8ba6` and
`2be60a0` (an initial batching change that caused a research-paper slowdown
was removed).

Alternating pinned release pairs measured shaping-stage savings across 35/36
pairs: 42-page text 13.991→10.028 ms (-24.1%), ligature-heavy 15.463→11.457 ms
(-28.0%), math/table 7.957→5.979 ms (-22.4%), research-paper 0.632→0.509 ms
(-17.0%), thermal-ring 1.274→1.044 ms and rain-gauge 0.466→0.388 ms. The
follow-up research-paper full-CLI check against `17c6361` showed no
reproduced wall regression (16 alternating pairs, median paired 0.034%
saving; instructions -0.055% and branches -0.066% in 28/28 pairs), while a small
cycle regression remained possible (+0.740%, 11/28) and branch-miss differences
were inconclusive. Direct-boxing speedup disappeared after removing batching.
All 193 workspace tests, formatting, strict Clippy, native/WASM/TypeScript,
12 frontend contracts, all 1,985 conformance statuses, PDFs/source maps and 86
rendered pages matched. `next_raw` remains the dominant LaTeX cost.

## Initialization provenance trace-ID index on 2026-12-17

Format-initialization provenance now indexes origins by 8-byte trace-ID slots
instead of 32-byte entries, verifying full origins against the immutable arena
on hash matches; public types, format wire encoding and allocation limits are
unchanged. The accepted change is `2f63ff3`, merged as `2b132ab`.

Alternating pinned release pairs measured macro-heavy wall 578→416 ms (9/9),
with macro-heavy peak RSS down 63% (60,416→22,372 KiB) and cumulative
requested allocation down 86.9M→34.5M bytes. Fresh kernel RSS fell
99,336→97,084 KiB in all five pairs with 26.2M fewer allocated bytes; primitive,
scanner and warm-example walls were inconclusive (rain-gauge 931→934 ms 2/5,
research-paper 1827→1802 ms 2/5, slides 3596→3610 ms 1/5). All 8,850
differential executions and 1,486 malformed-format rejections matched, fresh
snapshots re-encoded byte-for-byte with identical 38,009,203-byte payload
SHA-256 `d154fe2e…`, nine rendered pages matched, and formatting/strict
Clippy/202 tests/release WASM/WASM checks passed. A 16-byte token prototype was
withheld because overflow accounting and shared-body behavior were unproved;
`next_raw` remains about 34% of kernel samples.

## Raw syntax definition indexing and symbol analysis on 2026-12-17

The raw editor parser now indexes definitions once, reuses label spans and
scans `\let` operands and verbatim regions in source order. The accepted
change is `2393d7a`, merged as `2e6083d`.

Fifteen alternating pinned release pairs measured direct reparse medians:
301 kB mixed 8.895→8.225 ms (15/15), expanded paper 3.729→2.968 ms (15/15),
amsmath.sty 4.337→2.969 ms (15/15) and latex.ltx 45.069→32.245 ms (15/15).
All 8,544 audited files and 45 minimized reproducers retained identical CLI
output/exit statuses; the direct differential matched 37,502,323 tokens,
41,111,830 nodes, 6,253,828 symbols and 33,106 diagnostics (audit SHA-256
`ba3e6df1…`). Formatting, strict Clippy, 206 workspace tests, native/WASM,
TypeScript, 12 frontend contracts, smoke and conformance passed. A 5,000-key
citation list retained a ~0.02 ms edit regression in longer measurements;
isolated citation extraction/handler changes were inconclusive; AMS/kernel
reparse cumulative allocated bytes rose slightly. Node construction/teardown,
lexing and kernel fallback tokenization remain the main parser costs; 303
audited error-bearing files remain known false positives.

## Glyph outline edge reuse third wave on 2026-12-17

Glyph outline rasterization now reuses active edges between sampled vertex
heights while preserving intersection arithmetic, winding and work charges.
The accepted change is `ddc41bd`, merged as `6d222a9`.

Eleven alternating pinned release pairs against `c36ac83` measured median
batch times: native RGBA 126.51→109.62 ms (11/11, -14.13%), native PNG
161.20→150.30 ms (10/11, -7.34%), native glyphs 143.05→121.89 ms (10/11,
-14.87%), fractional glyphs 77.85→66.48 ms (11/11, -12.76%), Node/WASM RGBA
181.33→155.17 ms (11/11, -11.39%), Node glyphs 177.54→158.88 ms (11/11,
-7.78%) and fractional Node 107.80→98.83 ms (11/11, -6.74%). Native RGBA
instructions fell 12.09% and cycles 16.06%. Exact hashes matched for RGBA,
PNG, all 2,731 glyphs, fractional sizes, cubic outlines and extended math
fonts; 80,000 differential runs, 944 cases across all four bridge/WASM
combinations, formatting, strict Clippy, 205 workspace tests, release
WASM/TypeScript, 12 frontend contracts and conformance outcomes passed.
Coverage/span filling remains 69.18% of native RGBA samples and 55.2% of Node
samples; full conformance still has existing unadapted/unsupported gaps.

## Page-builder queued contributions on 2026-12-17

The page builder now keeps unread contributions queued across page breaks
instead of copying the remaining list on every break, eliminating quadratic
work when a large `\unvbox` supplies many pages. The accepted change is
`93ab3bf`, merged as `90f16e9`.

On a 400-page stress fixture, nine alternating pinned pairs measured CLI wall
244.50→86.33 ms (9/9), page-builder stage 164.71→6.72 ms (9/9) and break
handling 79.29→0.030 ms (9/9), with break allocation requests 400→0 and
cumulative requested bytes 655,720,208→0. Across six ordinary documents,
break handling improved in 30/30 pairs, eliminating 533 allocations and
546,000 requested bytes per combined run; full-command results were mixed and
no general compilation speedup is claimed (token processing remains the
dominant 17.7–33.9% sampled cost). All 199 workspace tests, formatting, strict
Clippy, release/WASM builds, 12 frontend contracts, all 1,985 conformance
statuses, 97 differential CLI checks, 91 rendered pages and exact PDF/AUX/
source-map/diagnostic streams matched. TypeScript 5.8.3 passed; existing 5.9.3
`BufferSource` mismatch reproduced on baseline.

## Native math layout temporary-allocation reduction on 2026-12-17

Native math layout now removes transient command-name copies, glyph markup
intermediates, atom-index allocations and repeated spacing formatting. The
accepted change is `5d38111`, merged as `f2d2d29`.

Fifteen alternating pinned release pairs against frozen `71a093b` measured
complete SVG 8.793→7.663 ms (14/15, -13.89% paired time), flat expressions
6.489→5.515 ms (12/15, -15.33%), scripts 5.589→4.661 ms (13/15, -14.87%),
fractions 3.659→3.050 ms (14/15, -17.46%) and macros 8.359→7.828 ms (13/15,
-11.46%); shared layout stage fell 3.367→2.409 ms for SVG and 4.505→3.510 ms
for raster (11/11 each), and SVG instructions fell 11.84%. Raster/PNG changes
were inconclusive (1–2%) and the raster experiment was reverted. Exact SVG
`957d0824…`, RGBA `3cd9ef78…` and PNG `eec6a7dc…` hashes matched, plus 2,116
additional layout cases, 28 expected errors, 2,731 bundled glyphs and 80
explicit MATH-font outputs. Formatting, strict Clippy, 201 workspace tests,
native/WASM/TypeScript, 12 frontend contracts, smoke and pinned conformance
passed. Coverage/span fill remains 73.9% of raster CPU; full conformance still
has existing unadapted/unsupported coverage gaps.

## WASM analysis rows and compact PDF responses on 2026-12-17

Small nonnegative JSON integers now write directly into inline storage;
analysis rows transfer in binary with compact symbol/diagnostic ranges; and
PDF responses send compact source files and shared main-file expansion spans
under the existing negotiated bridge compatibility. Accepted commits
`9f08bb5`, `cd6f1b6` and `c631b90` were merged as `2990838`, `fa1df40` and
`d86468b`.

Chromium paired trials measured report analysis 8.47→2.50 ms, paper analysis
0.66→0.30 ms, macro-heavy PDF 4.31→3.54 ms and 48-file PDF 2.32→1.97 ms.
All 465 differential cases matched across all four old/new WASM and
TypeScript combinations (aggregate SHA-256 `d438e3c1…`); public declarations,
PDF bytes, extracted text and pixels matched, and exact 32 MiB limit
enforcement/recovery passed. Formatting, strict Clippy, 190 Rust tests,
release WASM/TypeScript, 12 frontend contracts and strict smoke passed.
Remaining costs are JS syntax reconstruction, residual JSON processing and
core TeX execution; cold starts and simple article compilation showed no
consistent improvement, and WASM grew 13,140 bytes.

## Raw token dispatch and macro-origin second wave on 2026-12-17

Raw frame dispatch was simplified and token results forwarded through outer
checks, while initialization macro expansion now hashes compact exact origins
instead of retaining large identity keys. Accepted commits `871874b`,
`01f5a45` and `8553b0a` were merged as `b97a6a7`, `426e349` and `a5e3113`.

Pinned release pairs against `19d2ecb` measured macro-heavy expansion
672→590 ms and 748.9→643.5 cycles/token (7/7, -19.69% paired cycle saving),
with median peak memory down 44.9% from 109,520 to 60,388 KiB. Primitive,
scanner, rain-gauge, research-paper, charging-slides and fresh-kernel
cycles/token changes were small/inconclusive (-0.93% to +1.46%), but
instructions decreased in all 47 measured pairs (including -3.39% kernel
capture and about -2% warm projects). All 8,850 differential executions
matched (5,500 errors), fixed-clock capture matched 466,881,287 tokens and the
38,009,203-byte format payload with SHA-256 `d154fe2e…`, three projects
produced identical PDFs/AUX/diagnostics, and all nine rendered pages matched
text/pixels at two resolutions. Formatting, strict Clippy, 186 workspace
tests, WASM release, smoke and diagnostic cases passed. Remaining limiter is
`next_raw` at 33.60% of kernel samples. The explicit frame tag adds eight
bytes per frame within the existing 128-frame depth limit; the provenance win
applies to initialization mode.

## Paragraph scan reduction and shared hyphenation fragments on 2026-12-17

Paragraph processing removes redundant scans, passes hyphenation masks
directly into reconstruction and shares immutable empty discretionary
fragments without changing solver arithmetic or active-state selection. The
accepted change is `0b2c47c`, merged as `1d8344e`.

Eleven alternating pinned release pairs against frozen `a7f5e44` measured
paragraph medians and allocation reductions: 42-page text 44.93→43.64 ms
(11/11, -38.9% allocations), math/table 37.51→34.51 ms (10/11, -40.3%),
thermal-ring 4.80→4.50 ms (10/11, -30.3%) and research-paper 0.92→0.93 ms
(4/11, near noise). Candidate preparation improved in all 44 pairs and
hyphenation reconstruction in 32/33. Full-build medians improved 478.13→
458.41 ms on text and 422.72→408.54 ms on math/table with overlapping ranges,
so end-to-end speedup is not established. All 190 workspace tests, formatting,
strict Clippy and native/WASM releases passed; all 1,985 conformance outcomes,
64 rendered PDF pages, AUX/source maps/streams and 634 differential paragraphs
with failure/allocation tests matched. Remaining layout limiter is
`next_raw` (20–34% of sampled cycles) and hyphenation within paragraphs.

## TFM metrics, scaling and font-name parsing on 2026-12-17

TFM tables decode directly from byte slices, metric scaling uses exact integer
shifts, and bundled TrueType/Adobe glyph-name parsing allocates less.
The accepted change is `0305c6d`, merged as `17f7bda`.

Nine alternating pinned release pairs against frozen `159d367` measured batch
medians: TFM parsing 177.42→149.16 ms (8/9), TFM scaling 117.20→32.68 ms
(9/9, 3.59×), ligature/kern query 134.16→116.09 ms (9/9), bundled TrueType
parsing 110.33→80.97 ms (9/9) and Adobe glyph names 95.45→68.97 ms (9/9).
Parsing 45 fonts dropped from 470 allocations/89,680 requested bytes to
425/87,796. Whole-build fixture ranges overlapped and raw token scanning
accounted for 24–33% of samples; standalone glyph lookup, CFF latency and
actual shaping showed no attributable change. Differential checks matched
2,932 TFMs, 5,320,809 scaled glyphs, 2,972,205 pair queries and 214,544
mutations; all five PDFs, four AUX files, stdout/stderr, 14 rendered pages and
frozen format round-trip matched. Formatting, strict workspace Clippy, 192
workspace tests, WASM release and conformance smoke/verifier passed.

## LSP citation diagnostics and scanning on 2026-12-17

Citation group scanning now searches forward from the current token sibling
instead of rescanning from the start, and LSP diagnostics reuse the active
bibliography index plus a bounded case-folding buffer before building
definitions. Accepted changes `fb0ffd0` and `1d263f9` were merged as `f0311c7`
and `dccabb6`.

Seventeen alternating pinned release pairs measured edit-to-diagnostics:
expanded research paper 10.997→9.425 ms (14/17), 5,000 separate citations
5.361→3.766 ms (16/17), 5,000 keys in one call 2.156→1.463 ms (17/17),
incomplete project 1.736→1.344 ms (17/17), diagnostic limit 1.252→1.239 ms
(inconclusive); paper open improved 29.045→25.987 ms (14/17). A separate
11-pair citation-key-edit replay improved paper 11.279→9.031 ms, dense calls
5.457→3.572 ms and long lists 2.225→1.467 ms, all 11/11. Every timed response
hash matched; 6,375 additional frames matched byte-for-byte, 2,612 matched
per-URI diagnostic order and 562 direct syntax comparisons matched. Formatting,
strict Clippy, 189 workspace tests, native/WASM builds, TypeScript 5.1.6,
12/12 frontend contracts, strict smoke and 25 verifier checks passed. TypeScript
5.9.3 hit the known unrelated `BufferSource` mismatch. Raw parsing/symbol
construction remains the main paper limiter; package checks were under 1 µs
and left unchanged. A discarded lookup variant regressed incomplete projects
by 41%; the retained implementation fixes it.

## Native format and checkpoint decode second wave on 2026-12-17

Token/origin decoding in native formats was optimized, uncommon validation
paths isolated, and byte-identical checkpoint source text reused without
changing allocation charges or object identity. The accepted change is
`db6fb1f`, merged as `de3a2ab`.

Pinned release pairs against frozen `19d2ecb` measured: stock decode
56.79→52.90 ms (17/21), checkpoint restore 65.90→61.11 ms (15/21), stock CLI
89.84→86.00 ms (18/25), article PDF 157.97→152.74 ms (12/13), checkpoint
validation+restore 102.19→100.09 ms (28/39) and warm build 403.15→385.60 ms
(12/13). Stock and checkpoint instruction counts fell 11.7% and 12.6%;
checkpoint restore eliminated 53 allocations and 5,140,816 requested bytes.
Provider validation rose 35.81→37.59 ms despite unchanged provider code;
small CLI cases were inconclusive. Four format roundtrips, checkpoint payloads,
malformed diagnostics, PDF/AUX/stdout/stderr, extracted text and rendered
pixels matched. Formatting, strict workspace/WASM Clippy, 185 workspace tests
and strict smoke passed; full upstream conformance was not rerun. Binding
reconstruction, expansion traces and checksum remain significant costs.

## Fast Math table/markup reuse second wave on 2026-12-17

The standalone Fast Math TypeScript renderer now reuses table-cell storage,
precomputes static MathML wrappers/script tags, and consumes single-token
macro delimiters in one scan while keeping public TypeScript declarations
byte-identical. The accepted change is `1dcc379`, merged as `2dcc16c`.

Pinned alternating pairs against frozen `f19a1d50` measured median µs/call:
ordinary Node 1.928→1.912 (2.94%, 23/34), browser corpus 1.962→1.890 (4.56%,
25/34), macro-heavy 5.020→4.809 (3.30%, 24/34), tables 2.517→2.470 (7.32%,
24/34), error mix 19.335→17.466 (9.74%, 28/34), large grids 41.149→39.050
(5.08%, 24/34), repeated macros 198.317→188.397 (6.36%, 30/34), scripts
79.109→76.162 (5.54%, 26/34) and Chromium strings 1.629→1.508 (6.89%, 14/15).
Ordinary Node, cold startup and forced layout were inconclusive; compiled
module grew 1,316 bytes. 16,822 differential cases matched exactly (10,334
errors; MathML hash `332b5b6b…`, errors `54acc49e…`); Chromium matched all
160 frozen MathML/dimension outputs and KaTeX 0.19.1 normalized outputs;
official Node KaTeX ratios were 32.05× compact, 20.55× mixed and 21.80× dense.
TypeScript builds, Rust/WASM checks, smoke and 12 frontend contracts passed.
Remaining hotspots are `readList` (22.7% of ordinary CPU samples), macro
resolution/tokenization, error construction and browser layout.

## LSP bibliography indexing and editor-work deferral on 2026-12-17

The LSP now indexes bibliography keys in source-stable order instead of
rescanning/re-sorting on each request, computes citation/label position work
with reduced UTF-16 scans, defers editor work until needed, and trims command
completion scanning. The accepted change is `0842e93`, merged as `cd6545c`.

Fifteen alternating pinned release pairs measured: sorted bibliography open
39.752→22.702 ms (15/15), sorted edit 35.582→20.029 ms (15/15), shuffled open
47.680→30.452 ms (14/15), shuffled edit 45.936→25.414 ms (15/15), dense
citation edit 61.889→3.818 ms (15/15) and 301 kB command completion
1.428→0.341 ms (14/15). An independent 11-pair warm run confirmed command
completion (multi-file 1.809→1.303 ms, citation 1.735→1.466 ms, label
2.003→1.689 ms). Every timed response matched byte-for-byte plus 5,841
differential frames; per-file diagnostic sequences matched (baseline itself
varies cross-file order with three files open). Formatting, strict Clippy,
187 workspace tests, 7/7 LSP frontend contracts, smoke and verifier passed.
Raw syntax/symbol/citation scanning remains dominant on ordinary edits, and
other request paths were inconclusive under concurrent load.

## WASM compilePdf and analysis bridge on 2026-12-17

The public WASM bridge now skips ASCII prefixes when validating UTF-8 uploads
and negotiates optional compact syntax/token/expansion records with verified
control-name reuse, while keeping the original full-response ABI for legacy
consumers and counting omitted data toward all 32 MiB logical limits. The
accepted changes are `74a8801` and `3d1e205`, merged as `37babb2` and
`86ffbf0`.

Fifteen alternating pinned release Node pairs against `9484527` measured:
report analysis 18.09→9.22 ms (15/15; JSON 790,771→376,561 bytes), paper
analysis 1.31→0.74 ms (15/15), macro-heavy PDF 5.52→3.86 ms (15/15; JSON
129,019→37,511 bytes), 48-file PDF 2.33→1.95 ms (15/15) and large ASCII upload
7.04→3.68 ms (15/15). Chromium confirmed report/paper/macro-heavy gains in
9/9 pairs each. All four old/new bridge and WASM combinations matched across
463 cases including 24 errors; exact 32 MiB logical output succeeded, +3 bytes
rejected, and the next request recovered. Six rendered pages matched text at
72/144 dpi. Complete response corpus SHA-256 `47c3972f…`, article PDF
`892c1902…`, macro PDF `41cd235b…`. Formatting, strict Clippy, 166 workspace
tests, release WASM/TypeScript, 12 frontend contracts, smoke and verifier
passed. Cold startup and raster controls were inconclusive; report analysis
remains limited by numeric formatting/JSON work, macro PDF by TeX execution,
and WASM grew 9,624 bytes.

## Cross-process preamble snapshot cache on 2026-12-17

The opt-in native preamble cache (`LATECH_BUILD_CACHE=1`) adds a distinct
versioned/checksummed/bounded `LTCHK`-style checkpoint codec and disk store:
it replays exact host observations against a fresh provider, validates the
main-source prefix/line tail and clock/random dependencies, resumes at the
post-preamble boundary, and rejects unsupported engine states or corrupt/
mismatched entries back to the normal build. Checkpoints relocate spans for
the current source with checked arithmetic while preserving source IDs and
byte accounting; default behavior still persists no project state. Accepted
commits `4b6652a` and `8de8418` were merged as `5b9c0f4` and `31b7a46`.

With a fixed job clock, six alternating pairs measured warm wall time:
rain-gauge 810→442 ms (6/6), research-paper 1253→624 ms (6/6),
charging-slides 2646→1525 ms (6/6) and thermal-ring 912→861 ms (4/6), with
warm CPU 797→416, 1236→612, 2633→1459 and 910→846 ms. Validation+decode took
about 104/119/181/71 ms. Cold capture added cost (960→1175, 1881→2060,
4041→4188, 2012→2325 ms). With a running clock all four stock example builds
missed because the stock kernel observes the second-resolution creation
timestamp; a clock-independent fixture hit across seconds. Body edits after
the checkpoint still hit. PDFs/generated files/bibliography/stdout/diagnostics
matched across all tested builds, 161 workspace tests passed (including new
checkpoint/cache regressions), formatting/Strict Clippy natively/WASM and
conformance smoke passed. Linux-only private storage and conservative state
rejection remain limitations.

## Raw-source parser performance recovery on 2026-12-17

The raw syntax parser now speculatively collapses built-in verbatim regions in
one tokenization pass (falling back to the safe protected/custom-verbatim
pipeline when needed), reuses command-token indices across protection/body/
symbol/category passes, reuses symbol-name allocations across reparses, and
removes hot literal-argument allocations and string searches. The accepted
change is `dbb163e`, merged as `a3922bf`.

Direct parse benchmarks against the pre-fix baseline improved fresh parse
11.822→10.248 ms (9/9, -12.26%), reused-tree `reparse` 11.354→9.392 ms (9/9,
-19.09%) and instructions per 100 parses 8.8747→7.8342 billion (-11.7%). The
8,544-file raw-syntax audit had 0 diagnostic/exit diffs versus the structural
fix baseline, with all 12 raw-syntax tests passing. An independent 7-pair
framed LSP rerun of merged `a3922bf` (raw-parser recovery plus LSP span reuse)
against the pre-raw-fix `8078abe` binary had byte-identical bodies and gave:
change-to-diagnostics 18.017→16.292 ms (6/7, -12.05%), full semantic tokens
14.882→9.323 ms (7/7, -35.75%), delta after edit 1.574→1.074 ms (7/7, -27.45%,
recovering the earlier regression), hover/definition 0.31–0.40→0.14–0.19 ms
(7/7, -53 to -62%), selection batch 1.341→1.227 ms (4/7, -8.54%) and folding
2.036→1.833 ms (5/7, -6.17%). Open-to-diagnostics remained noisy/inconclusive
(24.207→23.896 ms, 3/7, -1.25%). Eight known raw-structure false positives
remain documented in [VERIFICATION.md](VERIFICATION.md).

## PDF content-stream and paint generation on 2026-12-17

Native PDF text positioning reuses measured glyph metrics and dvips map
lookups use indexed font-resource tracking, preserving exact stream bytes and
object order. The accepted change is `fdd42e6`, merged as `b49e636`.

Eleven alternating pinned release pairs measured 20-page drawing
3.099→2.492 ms (10/11, -19.6%), table drawing 1.442→1.316 ms (11/11, -8.7%)
and dvips font-map indexing 1.006→0.603 ms (11/11, -40.1%), with missing-font
map 0.931→0.567 ms (11/11). Whole-build timings were mixed and 36-font paint
regressed 2.7% in paired medians; compression dominates image/font
serialization while TeX execution remains the overall limiter. All 168
benchmark builds matched PDF/diagnostic output exactly, 38 rendered pages
matched at both resolutions, 201 compressed streams and malformed/4-core
cases passed, and 175 workspace tests, strict Clippy, native/WASM, 12
frontend contracts and smoke passed.

## JPEG scan inspection and PNG row decoding on 2026-12-17

JPEG structure inspection now scans entropy-coded segments without decoding
pixels, while PNG decoding uses faster Paeth/filter row paths, direct
grayscale-alpha and RGBA16 handling, and table-driven checksums; encoding keeps
CRC and row behavior byte-identical. The accepted change is `fdb49de`, merged
as `8f14e58`.

Alternating release pairs pinned to core 3 measured: JPEG baseline inspection
117.11→19.25 µs (11/11), progressive inspection 103.15→14.37 µs (11/11), PNG
Paeth 5.74→3.91 ms (11/11), Adam7 6.08→3.99 ms (11/11), RGBA16 11.94→7.95 ms
(11/11), grayscale-alpha 5.13→1.92 ms (11/11) and noise encoding 1.76→1.52 ms
(11/11). Direct PDF CPU fell 76.53→66.23 ms (21/21), warm article build wall
462.04→441.70 ms (25/33) and two-pass execution stage 297.42→281.49 ms
(31/33); PDF publication was unchanged. Compressible PNG encoding and tiny
PNGs were inconclusive/noisy. All 16,777,216 Paeth triples and 52,586
mutation/truncation probes matched, 167 workspace tests and new tests against
frozen baseline passed, both PDFs were byte-identical and 13 rendered pages
matched at 144 dpi. JPEG pixel decoding belongs to the PDF reader; DEFLATE
remains the primary measured codec limiter. CRC tables grew 8 KiB with
unchanged allocation counts.

## Native BibTeX style execution on 2026-12-17

The native BibTeX interpreter now borrows compiled style functions and source
locations, avoids redundant symbol allocations and inlines stack operations
in optimized builds. The accepted change is `8384380`, merged as `6f8c887`.

On large 2,750-entry databases, alternating release pairs measured plain style
121.14→105.96 ms (28/33 wins), abbrv 115.53→103.68 ms (26/33) and unsrt
84.38→74.11 ms (29/33), roughly 10–12% faster. Small-document bibliography
stage 8.687→8.649 ms was near noise, research-paper bibliography
1.150→1.131 ms (4/7), and full-build wall results remained inconclusive
(research-paper 1909.5→1900.7 ms 3/7; 110-entry document 414.4→433.9 ms 4/9)
because TeX execution dominates and the two bibliography calls are ~0.06% of
the three-pass paper. All 705 differential jobs matched including failures,
AUX/BBL/BLG/PDF/stdout/stderr hashes matched, and 12 rendered pages matched
text/pixels at 72/144 dpi. Workspace tests and conformance checks passed.

## Native LSP semantic span reuse and symbol lookup index on 2026-12-17

Semantic-token deltas now reuse verified token spans and layout metadata up
to a 2 MiB per-document retention bound, and LSP symbol/hover/definition
lookups use an indexed structure instead of repeated scans. Uncached
revisions still scan raw tokens, and cancellation/version/transport behavior
is unchanged. The accepted change is `c2f4858`, merged as `0afbf2a`.

Twenty-one alternating pinned release pairs against `e6bd5632` on the
301,661-byte framed fixture measured: full semantic tokens 13.897→8.762 ms
(21/21), delta after edit 1.428→0.920 ms (19/21, repairing the earlier
small-request tradeoff), folding ranges 2.014→1.629 ms (20/21), macro hover
0.409→0.187 ms (21/21), label definition 0.376→0.165 ms (21/21) and
references 2.941→2.153 ms (10/10). Cached delta stayed within noise
0.173→0.174 ms (12/21) and combined edit-to-delta showed no reliable
improvement because raw syntax/citation analysis dominates accepted edits.
All measured responses matched byte-for-byte across every pair plus 3,321
additional differential frames covering cancellation, UTF-16, stale versions,
reopening, multiple documents, oversized inputs and edited examples
(transcript SHA-256 `ba8081df…`). Formatting, strict Clippy, 148 workspace
tests, 7/7 release LSP frontend contracts, strict smoke and conformance
verifier passed.

## Single-core Type 1 parsing and glyph decoding on 2026-12-17

Type 1 PFB parsing and glyph decoding now eliminate redundant dictionary
scans and charstring copies, process encrypted bytes in pairs, and reduce
per-glyph allocation overhead. The accepted change is `08dcec4`, merged as
`96acc6b`.

Single-core alternating pinned release pairs against `c4ed979` measured: 36-font
PFB parse 1.115→0.926 ms (9/9), program decode 7.605→5.601 ms (9/9), combined
parse+decode 9.202→6.728 ms (9/9, -26.9%), 4,752 glyph outlines 6.920→5.720 ms
(8/9), PDF font preparation 11.041→7.473 ms (9/9), PDF paint 35.350→28.575 ms
(8/9) and direct `source-pdf` 24.153→21.689 ms (19/21). Research-paper font
preparation improved 3.315→2.599 ms (5/5) and thermal-ring 4.063→3.186 ms
(4/5). Combined allocation calls fell 44,230→31,793 and heap-total bytes
7,564,550→5,791,643 with unchanged peak heap (stack peak +4,000 bytes). Full
warm LaTeX builds and rasterization remained inconclusive because TeX
execution and raster coverage dominate. All 151 workspace tests, strict
Clippy, conformance smoke/verifier, native/WASM/TypeScript, 12 frontend
contracts, 1,327 installed PFB files plus 5,502 malformed probes and 5,965
glyph comparisons matched baseline, and seven rendered pages matched text and
pixels. The bundled math renderer uses a separate TrueType path; no WASM
speedup is claimed.

## Second-wave math raster coverage and SVG emission on 2026-12-17

Glyph coverage now accumulates simple spans directly and reuses sample
offsets, SVG coordinates/origins are written with exact fixed-precision
formatting instead of generic formatters, and WASM math-map compaction checks
shared control-name pages while omitting verified prefixes. The accepted
commits are `196fea8`, `cb29a0a` and `43e0778`, merged as `2b52ca0`, `c968097`
and `5b8d646`.

Warm alternating pinned pairs against the frozen pre-change baseline measured:
native SVG 10.90→8.55 ms (9/9, -22.00%), native RGBA 138.35→124.01 ms (8/9,
-10.79%), native glyphs 78.89→67.61 ms (9/9, -13.35%), Node SVG 33.31→26.05 ms
(11/11, -19.38%), Node RGBA 174.61→163.87 ms (11/11, -6.32%), Node glyphs
94.99→86.08 ms (11/11, -10.15%), Chromium SVG 32.43→26.23 ms (9/9, -16.31%)
and Chromium RGBA 184.30→181.47 ms (7/9, -3.02%). All measured output hashes
matched, including 2,731 bundled glyphs, 1,188 Type 1 renders, colored raster
and PNG results; legacy bridge combinations and the 32 MiB logical output
boundary matched. Formatting, strict Clippy, 148 workspace tests, release
WASM/TypeScript, 12 frontend contracts and strict smoke passed. Coverage and
span composition remain the principal raster cost (58.8% of Node samples);
SVG response/JSON work remains significant, and the WASM artifact grew 3,625
bytes. Strict full upstream conformance remains incomplete with existing
coverage gaps.

## Raw TeX frame advancement on 2026-12-16

Raw frame advancement is unified across body/argument/replay/token-list frames,
uncommon transitions are isolated out of line, and scanner-context cloning is
deferred until error recovery. Outer validation paths were trimmed in step
with the scanner tests. The accepted change is `68a3d75`, merged as `e73e814`.

Seven alternating pinned release pairs against `6d3f48f` gave cycles/token
savings: kernel capture 223.54→208.06 (-7.76%, 5/5), primitive-heavy
302.69→279.20 (-9.39%, 7/7), rain-gauge 234.61→223.05 (-5.69%, 6/7),
research-paper 221.21→208.30 (-5.65%, 7/7) and charging-slides 227.12→209.59
(-8.77%, 7/7). Macro-heavy (0.93%, 5/7) and scanner-only (-0.98%, 2/7) were
inconclusive. Kernel setup fell 32.73→30.43 s (14.26→15.34 million tokens/s);
warm full-process paired wall savings were 4.75%, 3.48% and 9.49%, and an
independent research-paper repeat confirmed -2.36% wall across 7/7 pairs.
All 4,902 differential cases matched (errors, traces, origins, recovery,
cancellation), fixed-clock kernel capture matched 466,881,287 tokens with
payload SHA-256 `d154fe2e…`, and nine rendered pages/PDFs/AUX/stdout/stderr
matched. Remaining kernel limiter is `next_raw` at 34.34% of samples plus 3.77%
in argument entry; physical source scanning is under 0.3%.

## Parallel Type 1 PDF stream compression on 2026-12-16

PDF serialization now compresses independent Type 1 font program streams on up
to four bounded scoped workers, committing results in deterministic font order
and falling back inline for small jobs (threshold eight unique programs and
256 KiB), single-core, WASM and failed thread starts. Compression is capped at
64 programs and 2 MiB per batch; serialization order and exact compressed bytes
are unchanged. The accepted change is `4563cab`, merged as `6f2b277`.

Five alternating four-core pairs measured compression wall time: 36-font
synthetic 12.396→7.256 ms (5/5), research-paper 4.814→3.164 ms (4/5) and
thermal-ring 5.998→3.831 ms (4/5), saving 50–55% wall time at 15–23% extra CPU.
On the 36-font fixture serialization 13.958→9.385 ms, paint 28.647→23.172 ms
and render-through-publication 34.300→28.570 ms all won 5/5. Whole-build wall
time remained inconclusive because TeX token processing dominates. All 288
builds matched output hashes/work counts, 187 compressed streams decoded
exactly, 32 rendered pages matched text/pixels at 72/144 dpi, and forced total
or partial thread-start failures preserved output. Formatting, strict Clippy,
136 workspace tests, conformance smoke/verifier, WASM/TypeScript and 12
frontend contracts passed.

## Native format decode and validation on 2026-12-16

The native v6 format decoder now reduces per-value overhead, reads format
payloads with bounded reused buffers, speeds binding reconstruction and
checksum scanning, and trims trace/format decode allocations while preserving
exact checksum/acceptance checks, allocation limits, malformed-origin
rejection and wire bytes. The accepted change is `603f26e`, merged as `6118be5`.

On alternating pinned release pairs: stock format decode fell 63.86→52.77 ms
(19/19, median paired -16.6%), stock CLI replay 98.54→85.39 ms (19/19,
-12.33%), bindings reconstruction 24.91→17.30 ms (15/15), checksum
6.59→5.80 ms (12/15), plain decode 1.38→1.29 ms (16/19) and source-PDF load
170.46→162.44 ms (8/11, overlapping ranges). Cumulative allocation requests
fell 90.79→80.64 MB; peak CLI RSS rose 288 KiB. Six new regression tests cover
envelope limits, malformed/truncated payloads and round-trip identity;
differential checks matched 1,663 lines including 1,486 rejection diagnostics,
all format round-trips, PDFs, AUX files, output streams, rendered pixels and
24 local conformance outcomes matched. Tiny formats showed inconclusive gains
and about 1 µs higher job setup; bounded file reads, binding/trace packing and
checksum remain the main costs. Linux release results; full upstream
conformance was not rerun for this change.

## Layout word-shaping and paragraph scratch reuse on 2026-12-16

Box word shaping and paragraph line breaking now reuse per-job scratch
structures with bounded retained capacity (64 KiB word-buffer cap, 256 KiB
paragraph-buffer cap), moving glyph buffers instead of cloning and returning
scratch state on every completion/error path. The accepted change is `8cb9f68`,
merged as `b95544d`.

Alternating pinned pairs on Linux x86-64 with Rust 1.92 release builds gave:
allocation requests and requested bytes dropped on thermal-ring 18,368→3,781
(-67.6%, stage 7.13→6.66 ms, 4/6 wins), research-paper 4,165→544 (-62.9%,
1.93→1.67 ms, 6/6), 42-page text 273,894→58,926 (-71.2%, 67.93→59.49 ms, 6/6)
and math/table 208,390→48,500 (-67.9%, 53.68→46.35 ms, 6/6). The 42-page full
CLI wall improved 507→487 ms winning 20/22 pairs; math/table was 12/22 and both
articles were inconclusive because token reading dominates. Isolated packing
regressed 0.7 ms on the large fixture, within the lower overall paragraph
time. All 64 pages matched byte-for-byte (PDFs, generated files, source maps,
stdout, stderr, extracted text and raster output at both resolutions), 17
injected allocation failures and 250 generated paragraphs passed isolation,
and all 109 workspace tests plus conformance outcomes were preserved.

## Resolved TeX meaning dispatch on 2026-12-16

The main token loop now carries one resolved copyable action from expansion
into execution instead of repeatedly classifying tokens and cloning `Meaning`
for each control token; only expanding macros clone `Rc<Macro>`. Mode-specific
math, paragraph and alignment helpers retain their independent lookups. The
accepted change is `6536bb7`, merged as `2cc2dea`.

Seven alternating pinned release pairs against `8421ae8` measured primitive-
heavy execution 462→367 ms (7/7, -18.93% paired median; 8.32→10.48 million raw
tokens/s, cycles/token 371→298), macro-heavy 763→674 ms (7/7, -12.80%; 3.40→
3.85 million tokens/s, cycles/token 862→749), rain-gauge 983→954 ms (5/7,
-2.90%), research-paper 2000→1927 ms (5/7, -5.26%) and charging-slides
4206→4028 ms (7/7, -4.59%). Fresh kernel capture was inconclusive (33629→34473
ms, 2/5; user cycles -0.42%) because raw token reading remains 37.79% of
kernel samples. All 3,135 differential executions matched (10,845 tokens,
78,304 expansion records, 666 fatal errors), eight new dispatch tests passed
against baseline, all PDFs/AUX/stdout/stderr and nine rendered pages matched,
and fixed-clock kernel payload matched 466,881,287 initialization tokens with
SHA-256 `d154fe2e…`.

## Native and WASM math rendering on 2026-12-16

Three changes landed: `3e9c666` caches exact SVG paths/bounds/points for bundled
glyphs per immutable slot and indexes raster edge buckets by starting row
(expiring after both boundaries, preserving vertices/samples/work charges);
`1b461dd` adds optional `latech_execute_math_v1` prefix reuse for the verified
1,045-entry bootstrap control-name prefix while keeping the original ABI,
counting omitted bytes/nodes toward the full response limits and returning
independently mutable name arrays; and `548ffe7` adapts the prefix serialization
to the shared `ControlNames` snapshot storage.

On AMD EPYC-Rome with Rust 1.92 release, Node 26.15, TypeScript 5.8.3 and
HeadlessChrome 159, pinned alternating pairs on the 154-expression corpus gave:
native SVG 29.752→19.091 ms (9/9, -35.97%), native RGBA 157.375→147.722 ms
(9/9, -6.92%, ranges overlap), Node SVG 86.032→47.415 ms (11/11, -46.58%),
Node RGBA 238.528→206.398 ms (10/11, -13.39%), Chromium SVG 92.1→51.7 ms
(7/7, -43.87%) and Chromium RGBA 226.4→197.6 ms (6/7, -12.72%). Compact WASM
responses fell from 4,131,786 to 2,152,885 bytes (-47.89%); JSON parse dropped
14.254→4.062 ms (9/9) and execute including serialization 53.089→37.286 ms
(9/9). All complete output hashes matched (`35954b38…` SVG, `0bd0c7d1…` RGBA);
780 public-API paired comparisons, all bundled glyphs and 1,188 Type 1 renders
matched exactly, and old/new bridge/WASM compatibility combinations matched.
Remaining raster time is `outline_coverage` (55.7% of candidate samples), and
the bundled glyph cache retains memory for the process/instance lifetime; cold
first-call latency is not improved (and pays initialization in fresh modules).

## DEFLATE match pruning for PDF streams on 2026-12-16

The PDF DEFLATE encoder now stores spare metadata bits in existing hash entries
to skip impossible match searches without changing search depth, compressed
bytes, or memory limits. The accepted change is `1f51195`, merged as `683e5fc`.

Five alternating pinned release pairs measured compression time: research-paper
7.308→4.310 ms (5/5, -45.3%), thermal-ring 9.820→5.500 ms (5/5, -41.9%),
charging-slides 3.543→1.994 ms (5/5, -43.1%), 36-font 22.823→13.950 ms (4/5,
-37.7%) and 20-page 0.998→0.647 ms (5/5, -34.8%); image 8.405→7.860 ms (3/5,
inconclusive). Four-core research-paper serialization fell 8.385→4.839 ms
(5/5). Whole-build walls remained inconclusive (research-paper single-core
1939→1930 ms, 3/5; four-core increased under concurrent load) because TeX
execution dominates. All 160 measured builds matched PDF/AUX/stdout/stderr
hashes, 4,500 differential codec cases matched, and 32 rendered pages matched
text and pixels at 72/144 dpi. Serialization/compression remain bounded by
single-core hash/match search and stream assembly.

## Opt-in auxiliary generated-file fixed point cache on 2026-12-16

`LATECH_BUILD_CACHE=1` enables a bounded, checksummed, private, atomically
written cache of stable generated-file sets and exact input observations for
native multi-pass builds (`334af26`, merged as `ace52d9`). On a validated hit
it seeds pass 1 with the recorded fixed point and accepts the speculative pass
only when the complete effective generated set and diagnostics match; any
mismatch, unsupported environment, corrupt entry, clock/random ambiguity or
validation failure discards state and runs the ordinary unseeded build. Default
behavior is unchanged and records no project state to disk; WASM parity is not
implemented.

With the job clock frozen (stock kernel reads creation time down to seconds),
six alternating release trials gave warm-cache wall medians: rain-gauge
1029→872 ms (5/6, -14.4%), charging-slides 3977→2841 ms (6/6, -28.3%),
research-paper 1936→1352 ms (6/6, -30.8%) and thermal-ring 2041→949 ms
(6/6, -53.5%), with validation 38–80 ms and 2/3/3/2 executions reduced to 1.
Cold recording added 0–43 ms. Under a real wall clock all four documents
correctly missed because the kernel's second-resolution creation timestamp
differs between runs, so this first version is useful for reproducible/fixed
clock environments rather than ordinary repeated builds. All 72 measured
processes succeeded with byte-identical PDFs/AUX/stdout/stderr, and 108 tests
(including 12 cache integration tests) plus conformance smoke passed. Reusing
ordinary real-time builds without weakening clock semantics remains open.

## Control-name and font-state sharing at restore and fork on 2026-12-16

Control names now live in shared immutable 128-name pages; appending detaches
only the partial final page, and restoring/forking shares the page directory
with copy-on-write semantics. Scaled font metrics are shared and parameter
arrays detach on first write. The public `SourceMap.names` field now exposes
`ControlNames` (indexing, `get`, `len`, `is_empty`, `push` and `iter` remain
available). Format encoding still writes names by ID and font dimensions by
value; budgets include page storage and reference headers.

The accepted change is `a7b7346`, merged as `720b5fc`. On Linux KVM AMD
EPYC-Rome with Rust 1.92 release builds pinned to core 4 and six alternating
pairs, combined setup (`start_job_with_source` + checkpoint capture + resume)
fell from 21.51 to 3.89 ms on rain-gauge (-80.4%, 6/6), 23.62 to 5.60 ms on
research-paper (-77.1%, 6/6), and 28.33 to 9.38 ms on charging-slides (-68.2%,
6/6). Job-start allocation requests dropped from 29,954 to 442; peak RSS fell
3.7%, 11.3% and 12.4% respectively. Warm CLI wall wins were 5/6, 4/6 and 3/6
respectively and remain inconclusive due host contention. All PDF/AUX/stdout/
stderr hashes matched (`b4ca8159…`, `753a664b…`, `fd811ca2…`), nine pages matched
extracted text and pixels at 72/144 dpi, 1,026 page-boundary synthetic append
checks passed, and format round trips were byte-identical apart from producer
headers. Remaining setup costs are expansion-provenance copies and name-index
duplication at first new-name insertion.

## Preamble input journal replay on 2026-12-16

The input journal now shares adjacent request strings and reserves bounded read
buffers, while the Linux local provider skips canonicalization for freshly
confirmed absent entries. Validation still replays every observation in
order against a cloned empty-cache provider, preserves negative/path/size/
content/output semantics and the 16,384-request / 32 MiB limits, and commits
only on success.

The accepted change is `cf58b28`, merged as `ab9de62`. Three workloads with
`LATECH_TIMINGS=1` and alternating release pairs measured: research-paper
validation 5.41→4.20 ms (9/9, median paired -22.66%), charging-slides
9.02→6.99 ms (9/9, -18.53%) and thermal-ring 2.24→1.66 ms (8/9, -23.96%),
26 of 27 pairs faster. Warm CLI walls remained inconclusive (research-paper
1965→1964 ms 4/9; charging-slides 3986→3989 ms 5/9; thermal-ring 2035→2017 ms
8/9) because validation was only 0.11–0.27% of baseline wall time. A traced
slide build retained all 156 ordered file opens and 2,759,908 bytes while
reducing `readlink` calls from 9,952 to 6,283 and `read` calls from 1,628 to
486. All PDF/stdout/diagnostic hashes matched (`753a664b`, `fd811ca2`,
`50627aa5` PDFs), all nine pages rendered and extracted text, and a two-pass
fixture still detected newly generated AUX content. All workspace tests
(including the new 248-line replay contract test), strict Clippy, smoke
conformance (25 checks plus Windows-only skip) and hashes passed.

## TeX ASCII source scanning and active-meaning lookup on 2026-12-16

The execution scanner now has direct ASCII/classic-byte fast paths that carry
the decoded category through scanning and consume ASCII letter runs within the
current physical line, while retaining rewriting and synthetic-endline paths.
ASCII active meanings live in a lazy copy-on-write table with direct indexed
lookup; non-ASCII active meanings remain in the hash table and format records
stay sorted and byte-compatible.

The accepted change is `a16dd69`, merged as `baa8669`. On Linux x86-64
AMD EPYC-Rome with Rust 1.92 thin-LTO release builds pinned to core 4, nine
alternating pairs measured: kernel scanner 185.67→154.51 ms (8/9 wins, median
paired -15.85%; 23.28→27.98 million tokens/s, cycles -14.93% in 9/9), control
words 127.45→78.57 ms (8/9, -39.60%; cycles -45.19% in 9/9), active lookup
206.42→148.16 ms (9/9, -28.77%; cycles -27.87% in 9/9), and plain ASCII
151.70→153.31 ms (5/9, inconclusive; cycles -4.42%). Production expansion
loops improved 3415→1129 ms (7/7, -67.54%) for active aliases and 363→236 ms
(7/7, -37.00%) for control-word aliases. Full warm builds had overlapping
ranges: rain-gauge 1012→1018 ms (2/7), research-paper 1974→1946 ms (4/7),
charging-slides 3993→3955 ms (5/7). All 832 differential cases (7,501 tokens,
238 errors) matched exact token kinds, origins, source bytes, physical/display
mappings, diagnostics, expansions and counts; four format round-trips were
byte-identical; PDFs and diagnostics matched. The dense ASCII table charges
its actual allocation on format decode, which can raise the minimum custom
allocation boundary for sparse active bindings relative to the old hash map.
Remaining warm-build time is dominated by macro token dispatch
(`next_raw` ~30–33% of samples), not physical character scanning.

## Provenance definition cache on 2026-12-16

The proposed ordinary-job expansion-trace interning prototype was rejected:
it failed recursion and saved-token/box liveness regressions, losing invocation
records and six recursive diagnostic notes. The accepted optimization instead
expands the definition lookup cache from 32 to 512 entries while preserving
invocation identity and exact trace semantics (at the cost of 1,920 inline bytes
per index). The accepted change is `0edbc27`, merged as `ac65f11`.

On alternating pairs against the frozen `6f5fa5d` baseline, 128-macro CLI
workloads improved 391→364 ms (9/9; 7.09% paired median end-to-end), and
recording improved 19.52→11.72 ms (16/17). Research-paper recording improved
18.00→15.23 ms (16/17, -14.70%) by avoiding 209,021 full definition lookups,
while full paper CLI remained inconclusive (1963→1966 ms, 11/22) and single
macro CLI 726→724 ms (11/22). Seven source-map/trace captures, PDFs, stdout,
stderr and recursive diagnostics matched byte-for-byte (`3a6d3e15`/`753a664b`
PDF prefixes). Peak CLI RSS stayed within 1.1 MiB of baseline, allocation and
trace-limit boundaries matched, and all workspace, WASM, frontend (12) and
smoke-conformance checks passed. Remaining execution time is dominated by
`next_raw` (32.87% of candidate paper samples).

## Parallel Type 1 program decoding on 2026-12-16

PDF font preparation now decodes independent immutable Type 1 programs in a
bounded scoped-thread pool (at most four cores, triggered at eight distinct
programs, capped at 64 unique faces and 4 MiB of program bytes before bitmap
or stroke fonts). Resource resolution, encoding and virtual-font dependencies,
glyph validation, byte charges, error precedence and object allocation remain
ordered; worker-creation failure falls back to inline decoding, and WASM
stays sequential. The accepted change is `a469650`, merged as `6fb01ee`.

Five alternating release pairs with four allowed cores (CPUs 4–7) on Linux
x86-64 AMD EPYC-Rome measured: thermal-ring prepare 4.220→3.294 ms (5/5,
-21.2%), paint 20.214→17.766 ms (5/5, -12.1%), publish 29.730→26.830 ms
(5/5, -9.8%); research-paper prepare 3.356→2.939 ms (4/5, -14.8%), paint
17.280→15.507 ms (4/5, -19.5%), publish 28.940→26.310 ms (5/5, -19.1%);
charging-slides showed no consistent gain (six programs, below the trigger).
A 36-font synthetic document improved prepare 9.322→7.241 ms (5/5, -26.7%)
and isolated PDF serialization wall 30.924→25.383 ms (18/21 pairs); full
build wall was inconclusive. Stock single-core (CPU 5) paired medians stayed
within ±0.6%. An independent 5-pair merged-binary synthetic full-build check
confirmed byte-identical PDF/stdout hashes (`19808ddd…`, `f530c4b4…`), while
whole-process wall remained inconclusive (306.8→309.3 ms, 3/5 wins) because
TeX execution dominates. Verification covered forced worker-creation failure,
competing malformed programs, earlier glyph errors, embedded-font byte
limits, ten page pixel/text comparisons and all workspace/frontend/conformance
checks. The limiter is now TeX execution; the change trades multi-core CPU for
font-stage wall time only on multi-font documents. TypeScript 5.9 hit an
existing unrelated `BufferSource` type error; 5.8.3 passed.

## TeX Live index cache and streaming format validation on 2026-12-16

The host now caches the parsed TeX Live `ls-R` directory/index structure in a
private versioned atomic file under the cache directory, keyed by the
canonical tree root, host/package version, and exact `ls-R` length plus
content hash. The cache stores only tagged record indices into the live
database (no paths or filesystem observations); validation checks header
identity, file size/type, source prefix hashes, record kinds, directory-entry
limits, namespace indexing and insertion order, and falls back to ordinary
parsing on any mismatch or corruption. The loader shares one `ls-R` read/hash
with format freshness validation where possible, and `Stock::fingerprint`
streams each retained format source in 16 KiB chunks with a reusable buffer
instead of allocating full files.

The accepted commit is `2dbff2b`, merged as `941a7b9`. On Linux x86-64
AMD EPYC-Rome with Rust 1.92 release builds pinned to core 6, alternating
baseline/candidate pairs after warmup gave:

| Measurement | Baseline median (range) ms | Candidate median (range) ms | Wins |
| --- | ---: | ---: | ---: |
| Isolated tree loading | 4.24 (4.07–6.53) | 3.17 (3.03–4.31) | 17/17 |
| Isolated stock fingerprint | 4.26 (4.02–6.66) | 2.89 (2.77–3.66) | 17/17 |
| Combined isolated stages | 8.63 (8.09–13.19) | 6.12 (5.87–7.97) | 17/17 |
| Saved-format fresh-process probe | 15.33 (13.76–24.85) | 14.23 (12.50–18.28) | 25/31 |

An independent 7-pair rerun of the stage harness confirmed identical tree
statistics and fingerprint output: tree loading 4.35→3.15 ms (7/7, median
paired -25.2%), fingerprint 4.22→2.94 ms (7/7, -31.8%), combined 8.68→6.07 ms
(7/7, -28.3%). `strace` counted four `ls-R` opens before and two after,
saving 529,925 bytes of source reads while adding 65,310 bytes of index reads.
The probe's output PDF/stdout hashes matched; no regression was found in
negative diagnostic cases, malformed/over-limit `ls-R`, or reverse format
compatibility. Whole-document wall time was inconclusive (rain-gauge
1039→1031 ms, 4/9 wins; research-paper 2038→2039 ms, 5/14 wins) because these
stages are under 1% of a warm build and concurrent agent load dominated wall
jitter. The remaining fixed cost is format decoding and TeX execution; Linux
only was measured.

## TeX hyphenation, glyph shaping and fixed-Huffman encoding on 2026-12-16

The TeX layout path now reuses shaped-word buffers, avoids per-word glyph
clones and hyphenation stack-array initialization, caches decoded wide trie
transitions with a bounded ASCII table, uses lightweight reconstruction
letters and break masks, avoids duplicate TFM glyph lookups and ligature
lookup rebuilding, and precomputes DEFLATE fixed-Huffman symbols and inlines
bit-writer paths. The accepted change is `5401f98`, merged as `47c40ce`.

The worker benchmarked thin-LTO release binaries on core 1 with 7 alternating
pairs. `thermal-ring` median wall time went from 2207.49 ms (range
2106.23–2374.54) to 2144.43 ms (2085.61–2263.43), +76.08 ms median pair
saving (+3.52%), 6/7 wins. A constructed 42-page layout workload went from
2965.57 ms (2751.62–3418.38) to 2914.21 ms (2766.32–2995.14), +51.36 ms
(+1.73%), 5/7 wins. `charging-slides` was inconclusive: 4161.37→4213.95 ms
with overlapping ranges and 1/7 wins (-0.55%). All PDFs were byte-identical
(`thermal-ring` `50627aa5…`, `charging-slides` `fd811ca2…`, heavy layout
`51ca5048…`).

An independent 5-pair rerun of the merged `47c40ce` binary against the frozen
pre-change binary under much heavier concurrent agent load measured
`thermal-ring` 2043.77→2045.49 ms (ranges 1996.23–2134.49 and 2013.38–2139.94,
1/5 wins, median paired -1.29%); a separate same-output-path parity pair
confirmed byte-identical PDF, stdout and stderr. The noisy rerun does not
reproduce the small reported win and is recorded as inconclusive on this host;
the worker's isolated thermal-ring/heavy measurements remain the positive
evidence. The limiter is single-core interpreter/execution time, which
dominates both workloads.

## TeX token dispatch and fast body frames on 2026-12-16

The TeX execution engine now returns boxed errors from hot token readers so the
successful `Result` stack ABI is smaller, hashes expansion-provenance
definitions with a deterministic fast hash instead of SipHash, adds inline
hints to format decoder primitives, and fast-paths `Body`, `Argument` and
`Replay` input frames in `next_raw_inner` while preserving frame, trace and
frozen semantics.

The baseline was `bf07139`; the accepted commits are `540abd2` and `8b8cc6b`.
On Linux x86-64 AMD EPYC-Rome with Rust 1.92, thin LTO, one codegen unit and
`taskset -c 0`, seven alternating release pairs with separate pre-warmed caches
per binary (the format producer stamp rotates when core sources change) gave
median CLI wall time for `examples/rain-gauge` of 1044.3 ms (range
1029.6–1081.7) to 985.3 ms (975.2–1038.9), 7/7 wins and a +55.9 ms median pair
delta; `examples/charging-slides` went from 4454.4 ms (4095.2–5225.1) to
4429.1 ms (3949.6–4988.2), 6/7 wins, +185.9 ms median pair delta. The frame
follow-up alone was measured against `540abd2`: rain-gauge 1012.7→990.6 ms
(4/7 wins, +19.6 ms) and charging-slides 3958.4→3921.3 ms (6/7, +57.4 ms).
Three alternating `LATECH_TIMINGS=1` pairs attributed rain-gauge setup
104.6→95.7 ms, preamble 565.9→524.7 ms, pass-1 execution 727.4→679.0 ms,
pass-2 169.5→159.6 ms and render/publish 18.1→16.5 ms. All output PDFs,
stdout and stderr matched byte-for-byte (`rain-gauge` PDF `b4ca8159…`, slides
PDF `fd811ca2…`).

An independent 5-pair rerun compared the merged `17d5ac5` binary with the
frozen `0c6dc37` baseline on core 0 with fresh warmed caches: rain-gauge
1103.81→1018.88 ms (range 1058.29–1163.99→943.41–1046.05), 5/5 wins, median
paired reduction 10.86%; charging-slides 4307.00→4160.52 ms
(4139.19–4581.50→3769.80–4585.71), 3/5 wins, median paired reduction 3.40%.
Both PDFs were byte-identical. The limiter remains single-core token dispatch
and expansion plus format decode; concurrent agents made the slides run noisy.

## JSON codec parsing and serialization on 2026-12-16

The JSON codec now stores short number lexemes inline in the same 24-byte
`Number`, scans strings with 8-byte word checks, takes an escape-free
one-pass path, avoids libc `memcpy` calls for bounded copies, adds scalar
array and number fast paths, and serializes escapes, bytes and numbers with
specialized writes while keeping the measure-first output limit and error
order contract.

The accepted change is `5b77d83`, based on the pre-change codec. On Linux
x86-64 with thin LTO, 9 alternating pairs pinned to core 7 (each result is the
median of five internal batches, load average 7.24 before and 6.15 after due
to other agents) produced:

| Workload | Bytes | Parse base→candidate | Parse wins | Serialize base→candidate | Serialize wins |
| --- | ---: | --- | ---: | --- | ---: |
| semantic_tokens_384k | 393218 | 9746.65→3228.20 µs (+201.9%) | 9/9 | 1985.89→1461.94 µs (+35.8%) | 9/9 |
| diagnostics_notes | 162957 | 1216.14→897.86 µs (+35.4%) | 9/9 | 548.32→334.17 µs (+64.1%) | 9/9 |
| wasm_source_map | 120609 | 661.78→470.47 µs (+40.7%) | 9/9 | 381.62→166.99 µs (+128.5%) | 9/9 |
| nested_mixed | 77747 | 725.62→581.81 µs (+24.7%) | 9/9 | 248.86→179.86 µs (+38.4%) | 9/9 |
| escaped_unicode | 57452 | 202.25→144.37 µs (+40.1%) | 9/9 | 175.11→61.21 µs (+186.1%) | 9/9 |
| small_request | 252 | 1.17→0.96 µs (+21.5%) | 9/9 | 0.80→0.48 µs (+68.0%) | 9/9 |

An independent 5-pair rerun on a fresh build of the merged source confirmed:
semantic_tokens parse 9871.84→3181.72 µs (5/5) and serialize 1916.37→1430.69 µs
(5/5); diagnostics parse 1160.00→928.98 µs (4/5) and serialize 562.15→332.16 µs
(5/5); source-map parse 673.39→481.73 µs and serialize 374.84→163.93 µs (5/5
each); nested parse 746.49→578.09 µs and serialize 244.21→184.40 µs (5/5);
escaped parse 204.44→142.47 µs and serialize 172.53→61.38 µs (5/5); small
request parse 1.12→0.95 µs and serialize 0.81→0.48 µs (5/5). Baseline and
candidate matched across 2005 records including malformed inputs, limit
sweeps, depth/node limits, error kinds and offsets, and duplicate keys; all
emitted JSON files were byte-identical. Six focused integration tests cover
number boundaries, escape scanning, Unicode, error offsets and parse/serialize
limits. The limiter is single-core CPU time, chiefly string/delimiter scanning
and serializer sink writes.

## Native LSP buffer reuse and raw syntax speedup on 2026-12-16

The native LSP now reparses into a reused `SyntaxTree` allocation, reuses
sorted syntax lookup structures instead of repeated hash lookups, compacts
bracket mates and avoids discarded label/environment argument allocations,
tracks ASCII-line flags for a fast UTF-16 position/range path, reuses line
indexes in semantic-token spans and deltas, drops per-command dependency
hashing and the full brace pre-scan, shrinks walk events and fast-paths
article-candidate rejection.

The accepted change is `8078abe`. The worker ran 9 alternating pairs pinned to
core 3 against the frozen baseline on a 301,661-byte, 4,256-line fixture with
macros, verbatim, labels, references and Unicode. All observed
response and notification JSON bodies were byte-identical. Open to raw
diagnostics fell from 34.531 to 27.500 ms (8/9 wins, median paired -24.40%),
accepted edit to diagnostics from 34.861 to 18.526 ms (9/9, -48.59%), a second
edit from 32.574 to 17.741 ms (9/9, -45.35%), and `latech check` on the 300 kB
source from 30.75 to 24.93 ms (9/9, -18.55%). Document symbols were
4.878→4.848 ms (6/9); repeated cached semantic-token deltas measured about
13–14 ms on both builds with no gap, while the cold first full response was
slower in the worker's run.

An independent 7-pair framed rerun compared the merged-tree binary with the
frozen baseline on core 1; all response bodies matched across every pair.
Initialize 2.183→1.990 ms (6/7, +6.20%), open to diagnostics 34.129→22.914 ms
(7/7, +31.97%), edit to diagnostics 33.475→17.116 ms (7/7, +48.74%), second
edit 32.099→17.365 ms (7/7, +46.02%), document symbols 4.593→4.115 ms (6/7,
+7.77%), and full semantic tokens 17.853→14.454 ms (7/7, +19.20%). Tiny
requests were noisy or slightly slower this run: folding ranges
1.862→1.911 ms (1/7), cached delta 0.155→0.180 ms (3/7), selection batch
1.198→1.176 ms (4/7), hover/definition 0.29–0.39→0.32–0.40 ms mostly 1–3/7,
and semantic-token delta after edit 1.224→1.507 ms (1/7, -19.22%). The
after-edit delta direction also appeared in the worker's run (1.304→1.454 ms,
2/9), so it is recorded as a possible small-request tradeoff to investigate;
the full edit path saves about 16 ms per accepted change. Differential
`syntax` and `check` output matched the frozen baseline on 78 repository files
plus 11 edge-case buffers, and framed cancellation/invalid-edit tests passed.

## PNG and DEFLATE codec hot paths on 2026-12-16

The codec changes replace byte-at-a-time CRC folding with the slicing-by-8
table, split RGBA8 colour/alpha samples in a single loop during PNG decode,
preallocate the inflate output buffer, copy overlapping DEFLATE matches
in place with doubling, batch 32-bit bitrefill, and inline the common Huffman
success path while keeping a cold slow path. The accepted change is `fe97a28`.

On Linux x86-64 with 9 alternating pairs pinned to core 6 (10 samples per side
including warmup), all output hashes stayed byte-identical:

| Case | Baseline median (range) | Final median (range) | Delta | Wins |
| --- | ---: | ---: | ---: | ---: |
| `encode_png_rgba` noise | 4116.2 (3907.8–6268.4) µs | 1939.7 (1820.4–2147.7) µs | -52.9% | 10/10 |
| `encode_png_rgba` gradient | 15487.2 (14182.4–18192.3) µs | 13068.7 (12560.9–16107.1) µs | -15.6% | 9/10 |
| `encode_png_rgba` math | 404.0 (384.0–437.6) µs | 373.8 (359.8–405.1) µs | -7.5% | 10/10 |
| `decode_png` math | 1301.6 (1114.6–1588.9) µs | 502.9 (470.9–605.5) µs | -61.4% | 10/10 |
| `decode_png` gradient adaptive | 19066.1 (18366.3–23266.1) µs | 6565.7 (6339.0–7450.6) µs | -65.6% | 10/10 |
| `decode_png` filters cycle | 5500.3 (5397.6–7040.0) µs | 2415.0 (2333.9–2856.0) µs | -56.1% | 10/10 |
| `decode_png` noise | 6202.6 (6065.3–7018.0) µs | 2340.1 (2292.6–3342.4) µs | -62.3% | 10/10 |
| DEFLATE inflate fixed | 10232.5 (9814.4–13776.1) µs | 7284.2 (6950.6–14887.8) µs | -28.8% | 9/10 |
| DEFLATE inflate dynamic | 7122.4 (6958.3–10466.9) µs | 5513.7 (5199.9–7988.5) µs | -22.6% | 10/10 |
| DEFLATE inflate wave | 4595.2 (4266.2–5059.1) µs | 3584.2 (3299.7–4208.0) µs | -22.0% | 10/10 |

An independent 3-pair rerun on fresh builds confirmed identical case hashes
and parity (`roundtrips=17 rejections=29 malformed_digest=47c058c4d78c5aa5`):
noise PNG encode 4075.46→1896.91 µs (-53.46%, 4/4 including warmup),
gradient encode 15517.45→13281.72 µs (-14.41%, 4/4), math encode
402.34→366.97 µs (-8.79%, 4/4), decode math 1333.08→497.10 µs (-62.71%,
4/4), decode gradient adaptive 18846.69→6592.80 µs (-65.02%, 4/4), decode
filters cycle 5566.29→2392.74 µs (-57.01%, 4/4), decode noise 6215.09→2466.74
µs (-60.31%, 4/4), inflate fixed 10190.72→7180.77 µs (-29.54%, 4/4), dynamic
7599.04→5628.15 µs (-25.94%, 4/4), and wave 4524.62→3421.19 µs (-24.39%,
4/4). The unchanged DEFLATE compressor showed only small binary-layout/load
differences in the rerun (within about ±5–8%). The remaining codec limiter is
per-byte filter/unfilter and Huffman symbol work.

## Fast Math parsing and macro expansion on 2026-12-16

The standalone TypeScript renderer now uses direct ASCII, brace and control
dispatch in its parser, inlined scanner loops and whitespace checks, single
lookup command kinds, reused table-cell storage, lazy macro error-position
mapping, object-backed macro scopes, shared empty token arrays, single-token
delimiter matching and allocation-free argument collection for zero-parameter
macros. The public API, exact MathML strings and error messages/positions did
not change.

The baseline was `bf07139`; the accepted change is `795baa2`. On Linux x86-64
AMD EPYC-Rome, Node 26.15 and TypeScript 5.1.6, the worker ran 15 alternating
baseline/candidate pairs on `nice -n -20 taskset -c 5` after three warmup pairs.
Warm `renderToString` per-call medians (µs, range and wins) were: 144 Node
inputs 2.036→1.840 (1.858–2.380→1.706–2.353, 12/15, paired median −12.1%);
160 browser inputs 2.074→1.928 (1.841–2.660→1.663–2.467, 10/15, −6.0%);
30-formula macro workload 6.109→5.419 (5.274–6.951→4.816–6.932, 13/15,
−13.4%); 190-error workload 23.369→20.782 (21.058–29.393→18.858–25.363,
13/15, −10.4%); tables were inconclusive (2.416→2.380 over 21 pairs, 11/21
wins, paired median +0.8%). The worker's harness also compared 11,142 fuzz
results and 4,343 targeted boundary results including 32,768/32,769 source
lengths and 62–66 nesting limits with exact output/error parity.

An independent 7-pair rerun on the merged build (`packages/latech-fast-math/dist/index.js`
SHA-256 `d872d59e…fc95783`) after rebuilding TypeScript measured: macro-heavy
6.017→5.355 µs (7/7 wins, −11.0% medians), errors 23.338→20.883 µs (6/7,
−10.5%), tables 2.452→2.315 µs (5/7, −5.6%), browser corpus 2.112→2.038 µs
(6/7, −3.5%) and Node corpus 2.076→1.999 µs (5/7, −3.7%); all five output and
error hashes matched. The official KaTeX 0.19.1 comparison passed and measured
LaTech p50 speed ratios 30.68× on compact, 18.65× on mixed and 17.61× on dense
workloads (output checksum 2703607082) while concurrent agents ran on the
host. Remaining time is limited by single-core parsing and string/GC work in
ordinary inputs and macro resolution/expansion in macro-heavy inputs.

## Native article PDF serialization on 2026-12-16

The native article writer now formats fixed-precision PDF numbers directly,
caches ASCII glyph codes, reuses identical TJ space displacements, and avoids
repeated font-size measurement work. The profile contained exact decimal
formatting for `{:.5}` and `{:.8}` with a fallback to Rust formatting for
out-of-range values, so the output contract remained byte-identical.

The baseline was `bf07139`; the accepted change is `ac3edbb`. The fixtures
`/tmp/opencode/perf-core4/plain160.tex` (179,203 bytes, 37 pages, 1,236,853-byte
PDF) and `math_table.tex` (56,368 bytes, 15 pages, 570,265-byte PDF) were run on
Linux x86-64 AMD EPYC-Rome with `taskset -c 4` and thin-LTO release builds.
The worker ran 11 alternating pairs with concurrent agents on other cores. In
the in-process harness, plain PDF render fell from 8.373 ms (range 7.730–13.342)
to 2.236 ms (2.124–2.526), winning 11/11 pairs and reducing median paired time
by 74.4%. Math/table PDF render fell from 4.293 ms (3.980–6.353) to 1.353 ms
(1.249–1.664), 11/11 wins and 68.6% lower paired time. Isolated 30-iteration
serialization gave 8.498 to 2.080 ms for plain and 4.589 to 1.256 ms for math
(11/11 wins each). `Font::parse(BUNDLED_FONT)` fell from 53.42 to 46.66 µs
(11/11 wins, 13.7% lower paired time). Complete in-process compile-plus-render
medians fell from 45.1 to 37.3 ms for plain and 18.7 to 15.8 ms for math.

An independent 7-pair CLI rerun under heavier concurrent load measured plain
parse/layout 72.731→62.023 ms (6/7 faster, median paired −13.4%), PDF
20.072→5.795 ms (7/7 faster, −70.6%), total 89.313→68.833 ms (−24.2%), and wall
95.698→73.055 ms (−24.5%); math PDF 7.808→2.634 ms (7/7 faster, −65.2%) and
total 32.140→26.944 ms (−15.0%). Both sides produced byte-identical PDF hashes
for each fixture (`37a59502…40ab6` plain, `69027e98…0bc4d` math). The worker
also checked 31 compile examples (13 byte-identical successes and 18 identical
errors), two CFF fonts, Type 1 glyph PNGs, and a 20,000-value fixed-format unit
test. Remaining render time is limited by content-stream hex encoding and
vector assembly; complete compile time remains limited by TeX token streaming.

## Beamer preamble reuse on 2026-12-12

The [five-page slide deck](../examples/charging-slides/main.tex) now
reuses its preamble, including PDF icons loaded by the default theme.
The second pass checks all prior input requests. Pages already selected
from an imported file can share decoded data. The host also avoids
resolving a canonical path twice during one lookup.

Compared with [2c6b920](https://github.com/leanderriefel/latech/commit/2c6b9209df9a057cb51bae3ad8e8eb4f4e7cb205),
median wall time for `latech build main.tex` fell from 6,997 ms
(6,822–7,549) to 5,693 ms (5,373–5,815). The new build finished first
in all five pairs. The median paired reductions were 19.6% for elapsed
time and 20.2% for process cycles. The PDF, stdout and stderr were
byte-identical across all runs. The PDF had 176,648 bytes.

This run used the Windows desktop and method below, including fresh
directories, warm formats, one discarded pair, alternating order and
logical CPU 14. Other work ran concurrently. Compare the two binaries
within this run. The same baseline took longer in the earlier run.

## Build and editor latency on 2026-12-12

The target is millisecond latency and ultimately 10–100× lower latency
than other engines for equivalent work. Full PDF builds still take seconds.
The paired results here compare [2c6b920](https://github.com/leanderriefel/latech/commit/2c6b9209df9a057cb51bae3ad8e8eb4f4e7cb205) with [30b06f3](https://github.com/leanderriefel/latech/commit/30b06f374a83864cd9e6c6a7888fdcf27ec264e7).
See the [gallery](showcase/README.md#build-times) for a separate, earlier
comparison with three other engines.

### End-to-end PDF builds

| Project | Previous median ms (range) | New median ms (range) | Median paired time saved | Faster pairs |
| --- | ---: | ---: | ---: | ---: |
| [Rain Gauge](../examples/rain-gauge/main.tex) | 2564 (2332–2784) | 1586 (1436–1737) | 38.4% | 5/5 |
| [PGFPlots paper](../examples/charging-curve/main.tex) | 6010 (5826–6266) | 4119 (3909–4361) | 29.4% | 5/5 |
| [Beamer slides](../examples/charging-slides/main.tex) | 9473 (8196–10002) | 8538 (6937–8791) | 10.8% | 5/5 |

Both release binaries ran `latech build main.tex` in fresh directories
with their own warmed automatic LaTeX formats. The timer covered process
launch through exit, including two passes and writing the PDF. Each
project had a warmup pair and five measured pairs in alternating order.
The PDF, stdout and stderr matched byte for byte on every run. Checks
outside the timer also verified the page count, extracted text and
absence of PDF repairs.

The runs used one logical CPU (14) at below-normal priority on a Ryzen 9
3900X desktop running Windows with TeX Live 2026. Other local work ran
concurrently. The first automatic format capture is a separate cost.
One first-use run on the sample article took
49.9 seconds including initialization, both passes and output.

The compiler can [resume a checked preamble](SOURCE-PDF.md#preamble-reuse-and-timings)
on later passes of the same job. The paper and the plot reused their
preambles. The slides read external PDFs during setup and ran two full
passes in this comparison. The compiler also reuses short argument
allocations once no expansion or diagnostic references them, shares
saved hyphenation data, and avoids repeated span and font lookups.

### Interactive requests

Median elapsed milliseconds for an already open document, from sending
the request through reading the complete response frame. These times
exclude server startup, client JSON decoding and editor rendering.

| Request | 91 kB mixed source, before → after | [Thermal Ring](../examples/thermal-ring/main.tex), before → after |
| --- | ---: | ---: |
| Single selection | 1.102 → 0.173 | 0.714 → 0.170 |
| Batch of 160 or 16 selections, respectively | 29.404 → 1.750 | 0.922 → 0.324 |
| Folding ranges | 46.105 → 1.458 | 0.633 → 0.128 |
| Document symbols | 0.449 → 0.113 | 0.648 → 0.125 |
| Full semantic tokens | 110.094 → 19.266 | 0.890 → 0.384 |
| Cached semantic token delta | 0.636 → 0.237 | 0.550 → 0.078 |

On the same desktop, both processes used logical CPU 18. The runner
alternated order over ten pairs per document. Other
builds ran concurrently. All 120 timed response pairs matched byte for
byte. The larger file produced a 384,145-byte full token reply. A separate
check covered 55 documents and 4,201 positions with 336 matching frames.
[Cancellation](EDITOR.md#cancelling-document-requests) also worked with
a full output queue and a file reopened at the same version.

### Format loading and Fast Math

- On an 81 MB stock snapshot, median `TexFormat::from_bytes` time fell
  from 259.7 to 172.6 ms over 15 alternating pairs. This isolates the
  [version 6 checksum](NATIVE-FORMAT.md#migrate-a-version-5-snapshot)
  using the same reader and identical payloads. Version 5 took 249–316 ms
  and version 6 took 161–214 ms. The result on a 61 kB snapshot was
  inconclusive. The reader rejected 416 truncated or damaged snapshots.
- Fast Math now pops matched delimiters from its macro stack. On Node
  24.19.0 the median warm `renderToString` time for 12 macro formulas in
  two modes fell from 6.716 to 6.212 µs per render. The change won 41 of
  45 pairs across three processes after five warmup pairs each. The 144
  ordinary formulas showed no clear improvement (2.424 to 2.486 µs).
  All 1,538 successful renders and 2,458 expected errors matched. These
  numbers exclude browser layout and measure only the TypeScript subset.

## Graphics builds across four engines

The [public gallery](showcase/README.md#build-times) measures the PGFPlots
paper and Beamer slides with Latech, pdfLaTeX, XeLaTeX and LuaLaTeX.
It includes clean-directory timings, the one-time Latech format cost,
all measured samples and full PDFs. These graphics workloads take a
different path through the engine from the smaller examples below.

## Native builds against pdfLaTeX

On 2026-12-12, Latech finished the five two-pass projects sooner than
pdfLaTeX on this Windows desktop. The three-pass bibliography job was
inconclusive. Its timing ranges overlapped. These results cover the two
command-line workflows on the six examples below. Cross-platform speed
and the rest of the corpus remain open.

| Example | Pages | Latech median ms (range) | pdfLaTeX median ms (range) |
| --- | ---: | ---: | ---: |
| [Article](../examples/source-latex/main.tex) | 1 | 825 (785–870) | 1816 (1699–1930) |
| [Footnotes](../examples/source-latex/footnotes.tex) | 1 | 845 (791–952) | 1773 (1722–1902) |
| [Alignments](../examples/source-latex/alignments.tex) | 2 | 906 (873–966) | 1840 (1756–1984) |
| [Book](../examples/source-latex/book.tex) | 13 | 1114 (1025–1321) | 1892 (1834–1953) |
| [Long table](../examples/source-latex/longtable.tex) | 4 | 956 (909–1004) | 1789 (1758–1956) |
| [Paper with BibTeX](../examples/research-paper/main.tex) | 2 | 5717 (4962–5904) | 5298 (4708–5679) |

### Reproduce the comparison

For a new local run, use an optimized CLI, an indexed TeX Live installation
and explicit paths to Poppler's `pdftoppm` and `pdftotext`. The Blood runner
uses the `pdf` package for structural inspection. The historical results
below used PyMuPDF. Keep measurements and raster hashes from each tool
chain separate. Choose a new output directory for each run.

```sh
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.compare.main -- --cli target/release/latech \
  --texlive-bin /usr/bin --renderer /usr/bin/pdftoppm \
  --pdftotext /usr/bin/pdftotext --output target/engine-comparison
```

On Windows use `target/release/latech.exe`. The [runner](../scripts/src/compare_runs.blood)
uses fresh project directories and warm formats. It alternates order for
six measured pairs after one warmup pair per project. It records process
startup, input, typesetting and output through exit. Latech runs the passes
in one process and keeps intermediates in memory. pdfLaTeX launches per pass
and writes sidecars. The paper runs BibTeX between each pair of successive
TeX passes on both sides. All other examples run two TeX passes.

For a split installation, point `TEXMFCNF` at the configuration for the
indexed TeX Live tree and pass `--texlive-bin /usr/bin` to select the
directory containing `kpsewhich`, `pdflatex` and `bibtex`. The runner checks
the recorded reference inputs against the tree and turns off
`LATECH_BUILD_CACHE`. To select projects, append `--projects` and their
names, for example `--projects rain-gauge charging-curve charging-slides`.
The `paired` entry in `results.json` counts Latech wins and ties and reports
the median of the per-pair pdfLaTeX time divided by the Latech time.

The runner stages only the pinned example sources. It asks the selected
`kpsewhich` for `TEXMFROOT`, runs `pdflatex -no-shell-escape` and uses
the selected `bibtex` for bibliography cases. Each build command runs
with a 300-second timeout by default. Override it with `--timeout` in
seconds from 1 through 300. The report records executable versions,
SHA-256 hashes and reference resources. Missing tools fail setup.
These external programs are only used by this opt-in local verifier.

To check the runner independently of the eleven historical projects,
append `--projects smoke --pairs 2` to the command above. This selects a
[single paragraph](../scripts/fixtures/compare/smoke/main.tex) without
mathematics. It requires two TeX passes, the same full PDF checks and a
warm format for every timed native run. It is never a default benchmark.
Use an unprivileged Linux account with a private cache directory. The
current CLI disables automatic format reuse when running as root.

On Linux with the release CLI at `963e797a`, the smoke case produced
six identical fingerprints across one warmup and two measured pairs.
The longer text “Hello from Latech.” matched layout and 72 dpi pixels
but differed at 144 dpi. The verifier withheld the summary. All six
standard projects produced reference PDFs, but their native warmups
stopped at math, box or control-space handling. The smoke case verifies
the comparison workflow. It does not establish a performance result for
the standard projects.

The [output check](../scripts/src/compare_oracle.blood) runs outside the timer.
Every measured PDF must match the initial reference on exact `pdftotext
-layout` output, page boxes, rotation, normalized font names and embedding
status, link rectangles and destinations, outlines and RGB pixels at 72
and 144 dpi. The runner omits a case's summary on a mismatch and exits
with an error. It retains the PDFs, logs and measurements for inspection.
The benchmark compares visible output and selected structure. PDF bytes,
font binaries and diagnostic wording can differ.

All 72 measured builds passed on a Ryzen 9 3900X running Windows with
24 logical processors, TeX Live 2026, pdfTeX 1.40.29, PyMuPDF 1.28.0 and
`pdftotext` 25.02.0. The release executable's SHA-256 was
`6d672d7628d1c6357c0339a6ed1d9aecec379776de24301f79353512691cb526`.
The initial recorder check found two locally generated font metrics.
The measured run excluded private TeX trees. Warmup records include hashes
of the reference resources and sources. The computer also ran unrelated
desktop processes. No other Latech build or benchmark ran concurrently.

A separate warm one-page profile at `3178055` found 69 of 801 main-thread
samples resolving parents during output validation. The host now reuses a
successful canonicalization and still resolves parents for missing files.
In eight alternating release pairs the one-page medians were 1013 and
923 ms, with overlapping ranges of 866–1062 and 802–976 ms. All output
bytes and messages matched. The elapsed-time result is inconclusive.

## Project builds and math rendering on 2026-12-12

These measurements isolated individual changes on a Windows desktop with
other work running. Process timings include startup where indicated.

| Workload | Observed change | Output check |
| --- | --- | --- |
| Load an 81 MB saved LaTeX format and run a 5,120-token job | Median paired CPU cycles fell 2.94% across 42 pairs, with 36 wins. Full-book elapsed time was inconclusive. | 26 valid and malformed snapshot replays matched status and diagnostics. The 13-page book retained its PDF, AUX and TOC bytes. |
| WASM `rasterizeMath` in Node at 48 pixels per em | Median time fell from 1.719 to 1.593 ms across 13 pairs. | All 1,298 RGBA images and six error results matched. |
| Fast Math `renderToString` in Node 24, 8,192 distinct formulas | Median time per call fell from 4.291 to 3.834 µs over 21 pairs. Reversing the run order gave 4.216 to 3.675 µs. | Both modes over 19,272 inputs matched all 24,330 outputs and 14,214 error results. |

The raw scanner now handles forbidden outer commands on a separate cold path.
On six paired fresh `pdflatex.ini` captures pinned to one logical CPU,
process CPU time fell in all six pairs with a median paired reduction of 5.26%.
Elapsed time improved in four of six pairs and depended on run order. All
captures consumed 510,755,723 tokens. Replaying a 13-page book from each
snapshot produced the same PDF, AUX and TOC bytes.

The native engine stores repeated call sites compactly after the first million
expansion records. The zinc equation from the `mhchem` manual expanded to
7,384,591 records and rendered successfully under the same 56 MB trace limit.
Its first 6,224,895 records matched the earlier run before that run exhausted
the budget. A longer alignment still reaches the limit. The index itself takes
space, so traces with few repeats or unusually wide spans can hit it sooner.

On a synthetic macro-heavy job, six paired runs gave median elapsed times of
2.059 and 1.739 seconds. Peak committed memory fell from 244.1 to 219.7 MB.
The 13-page book had nearly unchanged median times of 1.218 and 1.221 seconds.

The Fast Math timing includes string consumption. Browser layout, painting
and full-document compilation were outside that comparison.

## Local measurements on 2026-12-12

These paired comparisons isolate three changes on a Windows machine with
a Ryzen 9 3900X and concurrent workloads. They measure different interfaces.

| Workload | Median before | Median after | Comparison |
| --- | ---: | ---: | --- |
| Native CLI, saved format and TeX Live index, 13-page book through two passes | 1,914 ms | 1,724 ms | 28 of 32 pairs faster, median paired reduction 8.9% |
| Full WASM `renderMath`, 102 shared expressions | 1,529 µs | 1,179 µs | 11 of 11 pairs faster, 22.9% lower median |
| Fast Math `renderToString`, 24 formulas with text labels | 2.51 µs | 2.15 µs | 42 of 50 pairs faster, median paired reduction 16.8% |

The CLI restores the snapshot while a scoped worker reads the ordered file
indexes. Each comparison checked PDF, AUX and TOC bytes. Fresh initialization
remains sequential. The two renderer measurements used a single warm Node
24.19 caller. Neither includes browser layout or paint.

Formatting whole and half-unit SVG coordinates directly preserved 775
WASM responses byte for byte, including four expected errors. The broader
144-input run improved in 13 of 13 pairs, from 1,718 to 1,242 µs per call.
Fast Math copies runs of ASCII letters inside text and operator names.
Its separate 144-input workload showed no consistent change.

## Workloads

Measure these operations separately and retain their exact sources, resources,
build flags and output hashes:

| Operation | Included work | Separate costs to report |
| --- | --- | --- |
| Cold real LaTeX document | Unchanged kernel initialization, format capture/restore, class/package execution, layout, fonts, PDF and staged outputs | Process startup, initialization, restored execution, font setup and PDF |
| Restored-format document | Independent job state restored from the same immutable format, complete source execution and layout | First restore, repeated restores and retained-format memory |
| PDF serialization | Complete immutable positioned pages, all font programs/Unicode bindings, every paint operation and output bytes | Native paint, supplied tex.pro transport, allocation counts and cumulative allocation requests |
| Editor session | Real framed LSP requests and accepted edits through publication or response | Launch, raw analysis, project refresh, navigation, compiler debounce/execution and stale-result suppression |
| Math rendering | Full expression parsing, layout and SVG or RGBA/PNG generation | First bundled-font parse, repeated calls, supplied fonts and the actual WASM/TypeScript bridge |
| Invalid or bounded input | Named error, destination preservation and recovery in the same session | Work before rejection, memory use, cancellation and cleanup |

The raw scanner microbenchmark measures only scanning. Glyph paths, coverage and
serialization benchmarks identify local bottlenecks; their ratios do not measure
compiler speed. Initialization and the restored job must both remain visible:
an in-memory format benchmark cannot stand in for a cold CLI invocation.

## Fast Math macro expansion

Fast Math now expands an initial macro definition or `\begingroup` directly.
Previously it started parsing, threw an internal signal and restarted with
expansion. Groups now allocate a macro map only when they define a name.
The parser also checks the end of the input before reading past whitespace.
Separate Node CPU profiles covered 151,800 calls to `renderToString` per
build on inputs with macros. The tokenizer accounted for 258 of 1,196 samples
before and 102 of 882 after switching from `matchAll` to a local regular
expression loop.
Macro expansion remained the largest cost on those inputs.

On the [102 browser inputs](#fast-math-in-browsers), the median time per
warmed `renderToString` call fell from 2.471 to 2.205 µs. The following
measurements compare the TypeScript 5.1.6 builds against `ef563a0` on a
shared Windows x64 Ryzen 9 3900X. Both modules ran in one Node 24.19.0
process. Four warmup pairs preceded 15 measured pairs per workload. The
modules alternated first position. Each cell gives the median and range
of batch averages in microseconds per call.

| Workload | Previous | Revised | Pairs with lower revised time |
| --- | ---: | ---: | ---: |
| 102 browser inputs | 2.471 (2.283–2.929) | 2.205 (2.041–2.611) | 13/15 |
| Same inputs with a new numeric term per call | 4.013 (3.069–4.294) | 3.595 (2.892–3.872) | 14/15 |
| 30 local macro formulas in both modes | 11.630 (10.215–14.489) | 9.357 (7.957–12.457) | 13/15 |
| 144 [Node inputs](../packages/latech-fast-math/bench/corpus.mjs) without macros | 3.705 (3.213–4.567) | 3.719 (2.865–4.129) | 8/15 |

Each batch repeated the browser corpus 400 times, the macro cases 110 times
or the Node corpus 150 times. The timer included reading each result's length
and a rotating character. The varied run also appended `+` and the zero-based
call index to each source inside the timer. The output bytes matched for all
40,800 varied expressions. In a separate 13-pair repeat the revised build
took less time in 12 pairs for both browser workloads. The nonmacro run
showed no clear change.

In Chrome 158, warm string generation for the 102 inputs took 1.992 µs
(1.760–2.050) before and 1.783 µs (1.702–1.934) after, with a lower time
in 10 of 11 pairs. The corresponding `render` calls with forced layout took
374 µs (294–462) and 370 µs (323–453). The revised layout was faster in
five pairs. The string improvement did not establish a layout improvement.

## Fast Math macro tokenization

The macro scanner consumes control words, spaces and Unicode scalars directly.
On an AMD Ryzen 9 3900X with Node 24.19.0 and TypeScript 5.1.6, 30 alternating
pairs each rendered 15,000 distinct formulas built from five macro patterns.
The run used one logical CPU and timed warm `renderToString` calls plus reading
the result length and one character. Against `f3527a7` the median time per call
fell from 13.25 to 12.00 µs. The median reduction across paired batches was
14.7%, with 27 of 30 pairs faster. The two measurements use different medians.

The MathML hashes matched. A separate comparison agreed on 4,282 results and
19,004 errors, including offsets. The emitted module grew by 729 bytes.
The runs showed no clear change in startup time or formulas without macros.

## Fast Math in browsers

The [offline comparison](../packages/latech-fast-math/README.md#compare-mathml-in-local-browsers)
checks Fast Math against KaTeX 0.19.1 with `output: "mathml"` and
`throwOnError: true`. Both renderers produced the same normalized MathML
through `renderToString` and `render` on all 160 inputs in Chrome
158.0.8127.109, Firefox 146.0.1 and WebKit 26.0.
The [corpus](../packages/latech-fast-math/bench/browser.mjs) includes all
144 Node benchmark inputs and 16 additional cases, including macros,
matrices, an array and aligned equations. The run covered 92 inline and
68 display cases with no exclusions.

Fast Math emits the invisible function application character U+2061 after
named operators and selects side or stacked scripts from the math style.
KaTeX emits a thin space (U+2009) as a text node in the DOM and wraps it
in `mtext` in the string output. The comparison treats the two forms as
equal and checks the character's position. It compares MathML structure
and token text. Pixel differences fall outside this check.

All three reports had the same SHA-256 for the ordered input JSON,
`7cfa98e9932a633dc850debd524c459806eb42b1572a1e1312a4dcf492817b07`,
and for `JSON.stringify(normalizedMathML)`,
`a0dbd5530a616ae3e3f84f1b975da711254b45901239844183459b8a493ef406`.

### Earlier timings on 102 inputs

The warm layout ranges overlap in all three browsers. These measurements
leave the layout ranking unresolved.

The run used the Fast Math source at `b42e1a5`, TypeScript 5.1.6 and Node
24.19.0 on a shared Windows x64 Ryzen 9 3900X. Headless browsers ran one at
a time at 1280 × 940 and device scale 1. Firefox and WebKit were Playwright
builds. WebKit here does not qualify Safari. Each cell gives the median and
range in microseconds per call over ten pairs, alternating which renderer
ran first. Each warm sample contributes one batch average.

| Browser | Operation | Fast Math | KaTeX |
| --- | --- | ---: | ---: |
| Chrome 158.0.8127.109 | First string | 800 (700–1,100) | 3,150 (2,500–3,800) |
| | First layout | 1,450 (1,100–1,900) | 3,800 (3,100–4,500) |
| | Warm string | 2.43 (1.98–2.88) | 32.32 (27.27–39.64) |
| | Warm layout | 348 (316–485) | 400 (343–575) |
| Firefox 155.0 | First string | 0 (0–1,000) | 1,000 (0–2,000) |
| | First layout | 1,000 (0–2,000) | 2,500 (2,000–4,000) |
| | Warm string | 3.22 (2.60–4.90) | 49.02 (40.44–57.60) |
| | Warm layout | 789 (637–941) | 931 (794–1,098) |
| WebKit 26.0 | First string | 0 (0–1,000) | 2,000 (1,000–3,000) |
| | First layout | 2,000 (1,000–2,000) | 3,000 (2,000–5,000) |
| | Warm string | 4.67 (3.37–5.82) | 45.34 (33.09–60.05) |
| | Warm layout | 971 (784–1,275) | 1,162 (912–1,422) |

A zero means the call finished within one timer tick. Each first call uses
the display quadratic formula and a fresh module URL. The report records
import time separately. The page, fonts and browser caches are already warm.
This excludes browser startup, file loading and network time.

Warm string batches double the number of corpus passes per renderer during
calibration until one batch takes at least 35 ms. The timer includes
`renderToString` and a checksum over string lengths and middle characters.
After one warmup pass, each warm layout batch renders the corpus once.
Each timed call uses `render` in an empty, attached element and reads its
bounds to force layout. This includes parsing and DOM work. It excludes
clearing the elements, output checks and paint. A separate Chrome profile
recorded 2,730 layouts across the whole page run, including validation.
The string and layout timings measure different calls and cannot be added.

That run excluded 39 cases with named operators, one with a thin space
and 18 with inline movable limits. The renderers then encoded those
operations differently. The remaining 69 inline and 33 display cases
used the same source and mode on both sides.

Before timing, the page compares ordered MathML elements and token text for
both APIs. It checks display mode, nonempty geometry and fraction stacking.
It rechecks every timed layout after the batch. Normalization removes source
annotations, redundant rows and hidden zero-width array struts, and treats
style wrappers as rows. Other presentation attributes, spacing and pixel
equality fall outside the check. KaTeX still produces its wrappers and
annotations inside the timer. The results apply only to this shared subset.

The SHA-256 of the ordered input JSON was
`ea224cb712ceb2c7885886e65585962c600a5870e5821c618b8837d664bc33f4`.
All three reports had the same SHA-256 for `JSON.stringify(normalizedMathML)`,
`1dba6162d8df5b07e3a014d610258697d7452c4fcc0dd1ccca3f496dd3cf58b1`.

## Fast Math arrays

The array renderer now supports rules, spanning cells and matrix controls.
On a shared Windows x64 Ryzen 9 3900X running Node 24.19.0, an initial
implementation took 3.044 µs per render. Slicing environment names at
comment and group boundaries and starting each row with a fresh cell
array brought that median to 2.732 µs in the same run. The revised
implementation won 29 of 31 alternating pairs. Two noisier repeats had
smaller win counts of 9 of 13 and 19 of 31.

A separate comparison against `a42f25a` measured 2.445 µs on that release
and 2.547 µs with the added features and optimization. The newer renderer
won 11 of 31 pairs. Each warmed process rendered 35 existing table
expressions in inline and display modes, 500 times per sample, with a
checksum over the generated MathML. All 70 outputs matched. These results
cover string generation on the shared subset. Chrome layout samples
overlapped, so the browser speed difference remains unresolved.

## WASM source locations in package-heavy projects

On Windows with Node 24.19.0, five pairs of fresh processes compiled two
one-page TikZ articles in succession. Each pair used the same JavaScript,
an 80,887,466-byte stock format and identical virtual resources. Each
process created the WASM engine once and reused the loaded format. The
first article used a filled shape and the second used a pattern. Input files
were already in memory when timing began. This was a shared Ryzen 9 3900X
desktop with Rust builds active at the start.

| Median per process | `813439c` | Compact expansion traces and cached line indexes |
| --- | ---: | ---: |
| Load the saved format | 1.58 s | 1.51 s |
| Compile the first article | 4.63 s | 0.98 s |
| Compile the second article | 4.12 s | 1.08 s |
| Total including WASM initialization | 10.36 s | 3.55 s |
| Peak WASM linear memory | 159 MiB | 152.875 MiB |

Total times ranged from 9.39 to 11.12 seconds and from 3.46 to 4.17
seconds respectively. Both builds produced the same PDF bytes, generated
files, diagnostics and source positions. These timings describe the two
articles on one machine. They exclude browser startup and PDF display.
The WASM file grew by 19,880 bytes. Loading the stock format alone showed
no clear change.

Profiling showed that preparing source locations repeatedly scanned large
package files for line breaks. The bridge now reuses a file's UTF-16 line
index across warnings, log messages and notes within one response. It
retains at most 4 MiB of index arrays. A larger index can still be built
temporarily. Compact expansion storage also lets the full library compile
the [Beamer example](../examples/charging-slides/main.tex) within the
existing trace budget.

## Interrupting paragraph layout

A Windows release run compared the language server from `0f5e29a` with
the version that checks for cancellation during paragraph layout. The
stress case gives one paragraph 5,200 possible breakpoints. After a
warmup, eight pairs alternated which build ran first. The client
cancelled after 140.625 ms of server CPU time and immediately requested a
small PDF.

| Median on the stress case | `0f5e29a` | With layout cancellation |
| --- | ---: | ---: |
| Time to the next PDF after cancellation | 234.5 ms | 6.2 ms |
| Uninterrupted language server CPU time | 359.4 ms | 359.4 ms |
| Uninterrupted CLI elapsed time | 433.4 ms | 466.0 ms |

The CLI took 7.5% longer in this synthetic case. Neither 9,600-word prose
sample showed a clear change in eight pairs. One produced 26 pages from
48 paragraphs and the other 25 pages from eight paragraphs. Both builds
produced identical PDF bytes for each input. All 16 cancellation runs
preserved the previous file and returned the expected next PDF.

## Loading hyphenation patterns

The reader stores short digit sequences directly in the hyphenation trie.
Longer sequences still use a separate allocation. On a stock 81,274,688-byte
pdfLaTeX format, all 440,575 weighted patterns fit inline on x86-64.
The encoded file round-tripped byte for byte.

In 15 alternating pairs of fresh processes, median `TexFormat::from_bytes`
time fell from 312.8 to 286.8 ms. The candidate won 14 pairs and the median
paired reduction was 6.2%. Peak committed memory fell from 203.0 to 195.1 MB.
The timing excludes reading the file and running a document. The observed
ranges were 302.7–343.2 ms and 279.7–411.0 ms, including the slowest sample.

Both builds used Rust 1.92.0, optimization level 3, thin LTO and one codegen
unit on Windows x86-64. Each process ran on the same logical CPU at idle
priority after one warm-up pair. Other desktop work continued during the run.

## Cross-file label diagnostics

The server resolves labels for the connected documents once per diagnostic
update. A Windows release comparison against `bb17be3` replayed 12 edits in
a 119,254-byte document with 120 sections and 240 distinct labels in an
appendix. Each side ran five alternating framed sessions on one logical
CPU. The median of session medians fell from 82.9 ms (63.7–84.9) to
12.8 ms (11.4–13.6). Server CPU per session fell from 906 ms to 141 ms.
The diagnostic hashes matched, including a separate check of unsaved
dependencies, closing a document and a missing input. The older server
repeated path and component lookups for every unresolved reference.
These times measure editor diagnostics. They do not measure PDF compilation.

## Editor reports with many diagnostics

The language server reuses the line index for each source snapshot while
formatting a report. On Windows, seven alternating release pairs compared
this change against `3333ca1`. The 2 MiB input executed 64 long macro
definitions, issued 64 notices and shipped one page. Both versions returned
the same framed results, including UTF-16 locations.

| Operation | Baseline median and range | Reused indexes |
| --- | ---: | ---: |
| Open to final diagnostics, including debounce | 794 ms (726–896) | 533 ms (513–576) |
| Explicit PDF command | 355 ms (340–395) | 222 ms (210–237) |

With one notice the timing ranges overlapped on both 8 KiB and 2 MiB
documents. This comparison measures editor work, including report
formatting. It does not establish a general compiler speedup.

## TeX Live lookup in a fresh process

The native host builds one index while reading `ls-R`. For the TeX Live
2026 distribution tree this covered 151,936 distinct file names. Lookup
order and duplicate handling stay the same. Each new process rebuilds the
index.

On Windows, a fresh `source-pdf` process using `--texlive-root`, a saved
plain format and a clean output directory took a median **229 ms** with
the new index and **336 ms** at `13c3fe3`. This comparison isolated the
index change. It included PDF publication and used warm operating system
caches. After one warm-up per build, 11 alternating runs per build gave
ranges of 201–273 ms and 316–394 ms respectively. Reversing the order and
rebuilding the baseline gave medians of 212 ms and 325 ms.

The plain document, 13-page book and Natbib article all produced identical
file sets and hashes between the two index implementations. Book and article
timings overlapped. These measurements establish a saving on the small
plain document and leave larger workloads and comparisons with other
engines open.

## Starting jobs from a saved format

The native CLI reserves space for the checked snapshot length before its
bounded read. The reader still enforces the 256 MiB cap if the file grows.
On a Windows Ryzen 9 3900X, 30 alternating pairs of fresh release processes
read the same 80,870,846-byte pdfLaTeX snapshot and executed the same
5,111-token job. With one warmup per executable, median time from launch
through exit fell from 568 ms (463–636) on `7952aa2` to 530 ms (431–589)
with only this change. The new reader won 25 pairs. Median peak working
set fell from 245 to 194 MiB. Output and diagnostics matched.

A separate 18-pair repeat on a two-pass, 13-page book produced identical
PDF, AUX and TOC bytes. Medians were 1,262 ms (1,075–1,467) and 1,234 ms
(1,027–1,388). System load varied during the measurements. The effect on
longer documents remains uncertain.

A restored job shares the frozen hyphenation patterns with its format. A
change to those patterns copies the shared data first. Exceptions remain
local to the job. The snapshot decoder caches recent source indices when
validating expansion origins. It still checks every span and the checksum.

On Windows, release builds ran one warmup per variant and alternated order
within each set of measurements. The table gives elapsed medians. The
first and last rows use `7c96fcb` as the baseline. The middle row isolates
the decoder change with pattern sharing already enabled.

| Workload | Pairs | Before | After | Faster runs |
| --- | ---: | ---: | ---: | ---: |
| Start one job from a format already in memory | 7 | 103.7 ms | 14.4 ms | 7 |
| Decode and validate 81 MB of in-memory format bytes | 13 | 409.0 ms | 375.9 ms | 12 |
| Build the 13-page book in two passes | 7 | 1.576 s | 1.356 s | 7 |

The book measurement includes CLI startup, format and TeX Live index loading,
both passes and publication. Each run started with the same AUX and TOC.
The PDF, AUX and TOC matched byte for byte. Times ranged from 1.500 to
1.783 seconds before and 1.261 to 1.426 seconds after. The 14% drop applies
to this book and these two optimizations. Format creation and unrelated
documents need separate measurements.

## One-command bibliography build

The [one-citation article](../examples/source-bibliography) used a saved
TeX Live 2026 PDF format, the distribution and variable data trees, and
`plain.bst`. On Windows x64 with a Ryzen 9 3900X, the median time to a resolved
PDF was 2.896 s for the four-command workflow at `9843058` and 1.606 s for
[`source-pdf --bibtex`](SOURCE-PDF.md#resolve-references-and-bibliographies).
This measures a 44.5% reduction in elapsed time for this workflow. The new
command reuses the loaded format and skips painting intermediate PDFs.

Both release builds used three TeX passes per document. The earlier workflow
ran `source-pdf`, `bibtex`, then `source-pdf` twice. Timings include process startup
through final publication, with the OS file cache warm and a fresh output
directory for each build. After one warmup pair, seven pairs alternated order.
The four commands took 2.670–3.801 s and the combined command took 1.327–1.813 s.
PDF, AUX, BBL and BLG bytes matched in every pair. This comparison covers
one document. Single-pass execution and other compilers were outside its scope.

## Native CLI memory and allocation budgets

Run the [Blood budget checks](../scripts/src/conformance/budgets.blood) from
the repository root. Windows and Linux memory limits use measured Blood
releases. The allocation limits retain their historical calibration.
Each run keeps its report, projects, logs and outputs under `target/memory`
or `target/allocations`.

```sh
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.check_memory.main -- --runs 5
blood test scripts/src/conformance/budgets_tests.blood --engine native
```

The memory checker reads peak RSS from GNU time on Linux and BSD time on
macOS. macOS requires an explicit `--rss-mib`. On Windows, append `.exe` to
the build output path. The [Windows implementation](../scripts/src/conformance/windows_memory.blood)
opens a query handle while the launcher still owns the compiler process.
It reads [peak working set and private commit](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters)
after exit. Each sample measures the compiler process alone. Process cleanup
also covers its descendants.

The default profile runs seven bundled projects serially in fresh directories.
To measure format loading, [save a pdflatex format](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
first, then pass the same installation. The restored profile expects two passes
for a one-page article and a 13-page book.

```sh
blood run latech.scripts.check_memory.main -- --format stock.ltf --texlive-root "$texlive"
```

Both checkers validate page and pass counts, PDF headers and trailers, and
two generated streams. They compare repeated inputs and PDFs by SHA-256.
A failed job, missing counter, output mismatch or budget overrun fails the
run. A timeout or log overflow stops it and preserves the incomplete report.
Use `--binary` to select a frozen executable, `--timeout` to change the
30-second per-process limit and `--output` to change the report directory.

Set `--rss-mib` to override the resident limit and `--commit-mib` to override
the Windows private commit limit. Linux and macOS reject `--commit-mib`.
Defaults are fixed in the checker. Recalibrate them when the saved format
or measured corpus changes materially.

### Linux Blood memory budgets

On 2026-12-26 the release CLI at `e38c5e32` ran five serial rounds per
profile on Linux x86_64 (kernel 7.0.0-38-generic, glibc 2.43). The build
used Blood 0.0.23 and one compiler thread. GNU time measured peak RSS with
the checker and its children pinned to one logical CPU. Each default
allows 25% above the calibration maximum, rounded up to a whole MiB.

| Calibration profile | Median bytes | Range in bytes | Default |
| --- | ---: | ---: | ---: |
| 35 bundled compilations | 14,249,984 | 14,024,704 to 14,446,592 | 18 MiB |
| 10 restored builds | 114,497,536 | 113,737,728 to 115,159,040 | 138 MiB |

The CLI had SHA-256
`9cceadd698841268b955c648777414af964c23fdc1deff4a5fd717f92ce61a9f`.
It captured a fresh 27,423,940-byte format using `--input-mode classic-bytes`
and the same TeX Live 2025 indexes as the [December 17 run](#linux-measurements-on-2026-12-17).
The saved format had SHA-256
`0daf1b52860a7eb14101a97dc3b3504b1d033c458241b37e373e678934821371`.

A second five-round run passed all 45 samples at the new defaults.
Peak RSS reached 14,356,480 bytes for compilation and 115,200,000 bytes for
restored builds. Two more rounds with the earlier `--rss-mib 12` and
`--rss-mib 101` limits rejected all 14 compilation and four restored samples
respectively, returning status 1 solely for RSS. All 108 compiler processes
exited successfully, with one input and PDF hash set per project across
the three runs. Restored builds used `--timeout 120`. The release checker
for the repeat and controls had SHA-256
`ae0071dce2f587fa7d99b47031fc8ee37198ceed31f8f73f0ffc0e5e2b155d84`.

### Linux checker verification on 2026-12-26

At `94dfc438`, the Python and Blood checkers each ran the same release CLI
and allocation observer twice per bundled project. With explicit limits of
256 MiB RSS, 50 million requests and 2 billion requested bytes, both reported
the same job exits and matching input and successful PDF hashes. Only
`project` and `execution` compiled successfully. The kernel fixture failed at
`\latech@PassOptionsToClass`, boxes and splitting at `\newbox`, measurements at
`\newmuskip` and expansion while scanning a macro argument. Each checker
finished all 14 samples and returned failure.

Allocation totals varied across staging paths. The Python run also recorded
a 192-byte difference between repeats of `project`. The counters must agree
exactly within a run. With controlled, stable output both checkers accepted
all seven jobs. Both allocation runners rejected an explicit overrun and
accepted the two restored fixture jobs.

The native host check passed on Linux. It marked Windows and macOS
`BLOCKED`. Tests exercised macOS RSS parsing and Windows limit selection
with supplied values. Native macOS measurements remain open.

### Windows Blood memory budgets

On 2026-12-26, a Windows x64 release built with Blood 0.0.23 and the Windows
stock-format cache change integrated at `b131fa2d` ran five rounds with TeX
Live 2026. Each default limit allows 25% above its own measured peak, rounded
up to the next whole MiB. The two counters can peak at different times.

| Calibration profile | Counter | Median bytes | Range in bytes | Default |
| --- | --- | ---: | ---: | ---: |
| 35 bundled compilations | Working set | 10,584,064 | 10,375,168 to 10,862,592 | 13 MiB |
| 35 bundled compilations | Private commit | 8,855,552 | 8,830,976 to 9,453,568 | 12 MiB |
| 10 restored builds | Working set | 332,644,352 | 332,111,872 to 333,402,112 | 398 MiB |
| 10 restored builds | Private commit | 388,724,736 | 388,587,520 to 389,009,408 | 464 MiB |

A second five-round run passed all 45 samples at these defaults. For a
negative control, two rounds with the earlier Rust limits rejected all 14
bundled compilations (`--rss-mib 10 --commit-mib 3`) and all four restored
builds (`--rss-mib 264 --commit-mib 264`). Both checks returned status 1.
The compiler exited successfully in every case and repeated PDF hashes
matched. The restored runs used `--timeout 120` and an explicit saved format.

| Input or tool | SHA-256 |
| --- | --- |
| Release CLI | `5bdbd9b18b5b69eb958dc557640eb5f468859bfe007942aac0671418c301cc8b` |
| Saved format from `cd7905de` | `00115db098f8b65fd33cfe716d1f1d4b7fea49527d903875e12ac107a35136c3` |
| Release memory checker for the repeat and controls | `711f0da02f024f33f202a786c8b88e3771e547f54b8c06605631f94b83a8b2da` |

### Windows measurements on 2026-12-12

The historical Rust release at `8c52896` passed all 45 jobs on Windows x64 with TeX Live
2026. Windows reports peak working set and peak private commit separately.
The table gives medians and ranges in bytes. Windows defaults allowed 25% above
the measured maxima, rounded up to whole MiB. Both restored-build limits used
the larger peak.

| Profile | Counter | Median bytes | Range in bytes | Limit |
| --- | --- | ---: | ---: | ---: |
| 35 bundled compilations | Working set | 7,606,272 | 7,532,544 to 7,684,096 | 10 MiB |
| 35 bundled compilations | Private commit | 1,830,912 | 1,765,376 to 1,990,656 | 3 MiB |
| 10 restored builds | Working set | 220,733,440 | 220,618,752 to 220,790,784 | 264 MiB |
| 10 restored builds | Private commit | 219,758,592 | 219,529,216 to 219,824,128 | 264 MiB |

The release executable's SHA-256 was
`ee47c26788e918c1f7ce77d0a6081c616343cf000b0d12b206f69cbb70a3a9a2`.
The saved format's SHA-256 was
`7042c09a3f4c7a206af7250944f95886f34f9acdc390055044caa16e2890bd6b`.

### Linux measurements on 2026-12-17

The historical Rust executable with SHA-256
`069e9f2fa1ea538cda4204af76e056d05afdfdd836f826859eaae6b366088a82`
passed all 45 default-budget jobs on Linux x86_64 (kernel
7.0.0-38-generic, glibc 2.43). Linux reports peak resident memory through GNU
`/usr/bin/time`. The Linux defaults then allowed 25% above the measured maxima,
rounded up to whole MiB, matching the Windows rule.

| Profile | Counter | Median bytes | Range in bytes | Limit |
| --- | --- | ---: | ---: | ---: |
| 35 bundled compilations | Peak RSS | 9,502,720 | 9,162,752 to 9,728,000 | 12 MiB |
| 10 restored builds | Peak RSS | 84,226,048 | 84,025,344 to 84,418,560 | 101 MiB |

The restored builds used the profile 3 stock `pdflatex` format with SHA-256
`1ba0fd6e567cc69a49ac11a0fe7c7815ae9bd40ef10a90eb4b37cfff0fb5c9d6`
and a local TeX Live 2025 tree (`texmf-var` and `texmf-dist` `ls-R` SHA-256
`023bc9ef6d0d352523b3209ed5f4c099f198f4b9355066a1cd5efe887ff385b4`
and `7c152c12c769abd65bcbcc9c32ca0ef24acb233e8783c97f224c152a8bbf2acc`).
All 35 compilation repeats produced one PDF hash per example, and all 10
restored repeats produced one PDF hash per source, with matching inputs and
generated streams. Two-run checks with `--rss-mib 8` for compilation and
`--rss-mib 64` for restored builds failed every sample with an `outside 1..`
error and exit status 1. `scripts/test_check_memory.py` passed its eight
contract tests.

### Native CLI allocation budgets

The [allocation observer](../crates/latech-alloc-observer/src/lib.blood)
uses Blood's `std.perf.heap_allocs()` and `std.perf.heap_bytes()` around
the shared CLI entry point. They count cumulative allocation requests and
requested bytes on the calling thread. Worker-thread allocations, peak
resident memory and elapsed time fall outside these counters.

```sh
blood build --release latech.alloc_observer.main -o target/release/latech-alloc-observer
blood run latech.scripts.check_allocations.main -- --runs 5
blood run latech.scripts.check_allocations.main -- --format stock.ltf --texlive-root "$texlive"
```

On Windows append `.exe` to the build output path. Outside Linux supply
both `--requests` and `--bytes`. On Linux either option independently
overrides the corresponding limit. The checker disables the disk cache
with `LATECH_CACHE_DIR=""` and clears `LATECH_BUILD_CACHE`, `LATECH_TIMINGS`
and `LATECH_TEXLIVE_ROOT`. It sets `LATECH_ALLOCATION_REPORT` to a fresh path
per job and requires two newline-terminated fields, `allocation_requests`
and `requested_bytes`. The observer preserves the CLI exit status and
returns failure if writing the report fails. The checker fails if either
counter is missing, malformed, zero, over budget or changes across repeats.

### Historical Rust allocation calibration

Calibration on Linux x86_64 (kernel 7.0.0-38-generic, glibc 2.43, Rust 1.92.0)
used the release observer with SHA-256
`58500864e96448863d318272a73096e3eeca158f30fb3ca797c76d1f74cfe944`,
the profile 3 stock `pdflatex` format with SHA-256
`1ba0fd6e567cc69a49ac11a0fe7c7815ae9bd40ef10a90eb4b37cfff0fb5c9d6` and local
TeX Live 2025 trees (`texmf-var` ls-R SHA-256
`023bc9ef6d0d352523b3209ed5f4c099f198f4b9355066a1cd5efe887ff385b4` and
`texmf-dist` ls-R SHA-256
`e25742edcdf025ca6b5582bc5b15888e625d8a01f55caa113e3a2ea3b5f55951`). Five
checker repeats gave identical counts per job. Limits allow 5% above the
observed maxima, rounded up to 100 requests and 64 KiB. The compile-example
rows were recalibrated on main `46c20ae` and the `boxes` byte limit on
main `e5dd990`; restored article and book counts were
independently rechecked on `ca6ad4f` with a fresh format (`main`
317,668 requests / 150,040,610 bytes; `book` 508,803 requests / 224,235,242
bytes) and remain within the fixed limits below.

| Job | Requests | Request limit | Requested bytes | Byte limit |
| --- | ---: | ---: | ---: | ---: |
| Bundled `project` | 8,867 | 9,400 | 3,048,495 | 3,211,264 |
| Bundled `kernel` | 9,486 | 10,000 | 3,379,073 | 3,604,480 |
| Bundled `boxes` | 8,050 | 8,200 | 3,882,243 | 4,128,768 |
| Bundled `execution` | 8,196 | 8,700 | 2,940,590 | 3,145,728 |
| Bundled `expansion` | 8,121 | 8,600 | 2,896,668 | 3,080,192 |
| Bundled `splitting` | 7,332 | 7,700 | 3,103,115 | 3,276,800 |
| Bundled `measurements` | 6,737 | 7,100 | 2,192,201 | 2,359,296 |
| Restored article (`main`) | 317,683 | 333,600 | 150,008,528 | 157,548,544 |
| Restored book | 508,819 | 534,300 | 224,059,974 | 235,274,240 |

The stock `latech` binary and observer produced byte-identical PDFs, generated
streams and normalized diagnostics for all seven compile examples and both
restored jobs during verification. Limits: the observer counts Rust global
allocation requests, not OS peak memory, live memory or allocations outside
Rust. For peak memory use the [memory checker](#native-cli-memory-and-allocation-budgets). Reallocation
charges the full new size, failed requests still count, and longer absolute
workspace paths slightly increase path-string allocation bytes, so keep the
5% headroom when recalibrating. Linux defaults were calibrated with disk caches
disabled; other hosts need explicit budgets.

## Paragraph solver measurements

The line breaker now keeps a reference to a nonzero post-break width,
skips additions of zero widths and reuses the geometry after the final
special line. On the Windows x64 build an active candidate shrank from
120 to 80 bytes. A separate local comparison matched all 18,150 solver
results, errors, cancellation poll counts and trace sequences, including
arithmetic boundaries and 135 paragraph passes captured from real inputs.

The table gives median elapsed times over 13 alternating pairs on a busy
Windows desktop. The harness used Rust 1.92 with thin LTO and one codegen
unit. The prose runs replay the captured solver inputs 64 times per sample.

| Solver workload | Before | After |
| --- | ---: | ---: |
| 9,600 words in 48 paragraphs | 282.9 ms | 246.6 ms |
| 9,600 words in eight paragraphs | 392.9 ms | 312.4 ms |
| One synthetic paragraph with 5,200 breakpoints | 421.3 ms | 291.5 ms |

The prose timing ranges overlapped. Process cycle counts fell in every
pair. These figures isolate line selection and exclude input processing,
macro execution, font loading and PDF writing.

## Measurement and review

Use optimized frozen baseline and candidate artifacts on the same inputs.
Record artifact/source hashes, toolchain, CPU/OS, profile settings, worker counts,
resource identities, warmup policy, sample order and cache state. Preserve samples
and summaries, including failed setup attempts and interrupted runs. Keep
instrumented allocation/phase measurements separate from uninstrumented timings.
Cumulative allocation requests are not peak live memory; report resident/private
working set separately when measured.

Independent development work can run in parallel. Final timing windows run one
workload at a time with unrelated owned builds and benchmarks stopped. Prefer
alternating baseline/candidate batches; report order and unchanged control costs
when sequential runs are necessary. Include startup and IO for end-to-end
claims. Broadly overlapping samples remain inconclusive even when an isolated
stage improves. Cross-engine claims require the same successfully rendered
documents, output quality, resources, pass policy and cache conditions.

Review each optimization at its semantic boundary. Compare positioned glyphs,
rules, text/Unicode, staged files, origins, output bytes, framed responses,
budgets and error behavior as applicable. Manually inspect representative actual
PDFs and raster images. Preserve independently found failures and verify their
repairs against frozen artifacts. Run formatting, strict Clippy and relevant
native/WASM builds locally. Long GitHub Actions jobs are not part of this loop.

Caches must have an explicit lifetime and identity. Immutable bundled font data
can be shared; document execution state remains per job. Reusing project-derived
tables must retain fresh dependency resolution and exact source/graph identity.
Request-local path reuse must not conceal later disk, alias or overlay changes.
Storage reuse must preserve operation order, quota charges, validation and
cleanup on failure.

Concrete accepted measurements and their limitations belong in
[the verification record](VERIFICATION.md). Current compatibility gates remain
in [the implementation plan](PLAN.md) and [the conformance work list](CONFORMANCE.md).

## Persisted formats and native LSP, 2026-12-01

The same optimized CLI, installed kernel, article with amsmath, fonts and
PostScript resources were used for all six complete PDF jobs. Three alternating
pairs used fresh processes and a warm OS file cache. Each job started without a
job AUX file. The PDF and job AUX hashes matched in all six runs.

| Complete CLI operation | Wall samples | Median |
| --- | --- | ---: |
| Fresh kernel initialization with `--init` | 48.381, 43.825, 47.142 s | 47.142 s |
| Load the stored kernel with `--format` | 1.230, 1.226, 1.106 s | 1.226 s |

The one-time `make-format` process took 54.758 seconds and wrote a 37.3 MB
snapshot. The paired numbers include process startup, initialization or
snapshot loading, job execution, font painting and publication. Compiler
workers were paused for timing. Desktop applications remained active. These
are two workflows on the same CLI and workload.

The native LSP migration was measured separately on a 357,000-byte editor
fixture across three alternating release pairs. Diagnostics and all 1,201
reference locations matched. The medians include framed transport and server
work.

| Editor operation | Legacy | Native |
| --- | ---: | ---: |
| Initial raw diagnostics | 14.794 ms | 13.141 ms |
| Accepted edit to raw diagnostics | 14.276 ms | 13.630 ms |
| References response | 16.569 ms | 10.804 ms |

The raw-edit sample ranges overlap. References were faster in all three pairs
on this fixture.

## Measured changes, 2026-10-23

Independent workers measured frozen baseline/candidate builds in coordinated
local timing windows. These medians describe different named workloads and
must not be combined into one overall speed ratio:

| Complete measured operation | Before | After |
| --- | ---: | ---: |
| Fresh-format kernel/article/amsmath CLI PDF job | 48.120 s | 40.144 s |
| Accepted edit to raw diagnostics, 357 KB / 8,195-line editor fixture | 5,321 ms | 70.36 ms |
| References response on that editor fixture | 2,268 ms | 43.74 ms |
| Native complete math RGBA, 48 pixels/em | 3.665 ms | 1.628 ms |
| Public JS/WASM complete math RGBA | 3.825 ms | 2.075 ms |
| Complete native 20-page PDF serialization | 4.6345 ms | 3.1328 ms |
| Complete 20-page PDF serialization through tex.pro | 42.1652 ms | 37.1778 ms |

The compiler change replaces control-meaning hashing with indexed 32-slot pages;
active Unicode meanings retain their hash table. Three interleaved runs per
build recreate the unchanged installed kernel on every CLI invocation, then
execute the same article/amsmath input and publish PDF/AUX. Wall medians improve
16.6% and CPU medians change from 47.797 to 39.875 seconds. All six outputs match.
The OS/file cache is warm. Standalone alignment and launch controls do not show
a compiler improvement. Sparse definitions can cost extra page storage, and
directory capacity can retain its high-water allocation.

The editor changes index existing CST regions, reuse resolution within one
request, and reuse derived binding tables only after exact source/graph checks.
Raw edits still fully reparse. The 150 ms compiler debounce is separate from raw
diagnostic latency; the 40-file disk-loaded samples show no general IO gain.

[Rendering measurements](RENDER-PERFORMANCE.md) record complete-expression,
glyph, cold initialization and actual TypeScript/WASM results, exact output
controls and artifact bindings. [PDF measurements](PDF-PERFORMANCE.md) separate
serialization from stock CLI timing and cumulative allocation requests from
resident memory. Their small full-CLI differences have overlapping ranges.
These results do not establish a market ranking or complete-engine coverage.

## Native input-frame profiling, 2026-12-01

A Windows sampling profile of an installed LaTeX `article` with `amsmath`
attributed 1,140 of 3,997 sampled leaf frames to `TexEngine::next_raw`.
The job initialized the stock kernel and wrote its PDF and AUX files. Its CLI
output was redirected during profiling.

A separate release build consolidated token reads into one input-frame match.
Five alternating pairs per workload produced identical PDFs, staged outputs
and diagnostics. The cold workload recreated the installed format for each
run. The saved-format workload loaded a matching disk snapshot.

| Complete CLI job | Baseline wall median (range) | Candidate wall median (range) |
| --- | ---: | ---: |
| Initialize the kernel and compile | 48.884 s (43.238–52.432) | 48.415 s (43.131–50.088) |
| Load the saved format and compile | 0.691 s (0.646–0.714) | 0.738 s (0.687–0.746) |

Desktop activity varied throughout the runs. Cold timing ranges overlapped and
the saved-format median increased. The dispatch patch stays in its own worktree.

Within kernel capture, 355 of 3,862 sampled leaves were heap operations reached
from delimited or undelimited macro argument scanning. This points to argument
buffer allocation as the next measured candidate.

## Macro argument buffer reuse

Grouped and delimited argument scans reuse a transient token buffer. Completed
arguments get their own storage, so nested scans can acquire a separate buffer.
Each engine retains capacity for at most 256 temporary tokens between scans.

On 26,830,563 captures in unchanged installed LaTeX initialization, the
instrumented buffer recorded 41,394,653 growth requests with reuse disabled and
23,388 with reuse enabled. The installed-format payload and diagnostics matched.

In five alternating uninstrumented pairs, median wall time for a complete cold
LaTeX `article` with `amsmath` went from 42.380 to 39.049 seconds, a 7.9% decrease
on this machine. The baseline range was 38.495–47.135 seconds and the candidate
range was 35.120–40.147 seconds. Process CPU medians were 42.156 and 38.875
seconds. Four of five candidate runs were faster than their paired baselines.
Every PDF, AUX and diagnostic result matched across builds.

Saved-format runs had equal median process CPU time of 640.625 ms. Wall medians
were 665.509 and 693.015 ms, with overlapping ranges and higher desktop activity
in the candidate samples.

## Batched control-sequence names, 2026-12-27

A 23-byte ASCII accumulator batches decoded characters while scanning control
words and constructing names during expansion, including replay. Non-ASCII
scalars flush it before the existing Unicode path; bytes above 127 in classic
input retain that path. The tokenizer, categories, origins, token charging,
cancellation, saved format and public API are unchanged.

On the stock `pdflatex.ini` capture (`--pdftex-compat`, EeTeX code limits), the
27,419,112-byte format matched byte for byte with 456,383,525 tokens, 57
snapshots and one generated file (SHA-256
`981d6bf47d4ef76bb6096187be357c6b209765e2ae78fc270c414b0f59d1f0d2`). All 24
differential groups, 602 core tests, 80 warm builds and 496 short-document
PDF/AUX comparisons matched.

Alternating local release pairs on one CPU (warm OS cache) measured:

| Job | Pairs | Baseline ms | Candidate ms | Median paired change | 95% resampled interval | Faster |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Cold format | 4 | 20421.939 | 19687.099 | −3.902% | [−4.368,−3.328] | 4/4 |
| Research paper | 16 | 1257.159 | 1210.552 | −3.838% | [−4.563,+1.226] | 11/16 |
| ACM paper | 16 | 1961.684 | 1904.552 | −2.116% | [−4.536,−0.375] | 13/16 |
| Hello short build | 120 | 133.984 | 133.664 | −1.737% | [−2.672,+0.385] | 70/120 |
| Article short build | 120 | 155.440 | 154.266 | −0.417% | [−1.867,+0.688] | 64/120 |

Peak RSS increased modestly: +520 KiB median research, +422 KiB median ACM,
+626 KiB median cold (max +656 KiB), and +78/+132 KiB for hello/article. A
separate `/proc` sample showed +72 KiB anonymous peak for research and −336 KiB
for ACM. Cold allocation events fell 12.98% (requested bytes −1.11%); warm
allocation events fell 2.23% research and 1.28% ACM. Hardware counters improved
instructions on every pair (cold −3.82%, research −3.82%, ACM −2.82%); cycles
improved on 2/2 cold, 7/8 research and 6/8 ACM pairs. Sampling profiles attributed
reduced time to `csname_text` and `scan_file`.

The cold and ACM timing gains held under these local conditions; four cold pairs
limit precision, and research, hello and article wall intervals include zero. No
general warm-document speedup is claimed.

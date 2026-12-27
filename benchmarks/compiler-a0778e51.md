# Paper builds with Latech and pdfLaTeX

**pdfLaTeX finished sooner in all 24 scored pairs.** Its median complete
build time was 89 ms lower on the research paper and 732 ms lower on ACM.
Each program ran six complete builds and six settled single passes on
each paper. These results cover two projects on one Linux machine.

| Task | pdfLaTeX median (range), ms | Latech median (range), ms | pdfLaTeX median peak RSS (MiB) | Latech median peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Research paper, complete build | 1118.702 (1066.296–1147.943) | 1207.968 (1159.917–1246.261) | 30.99 | 182.55 |
| Research paper, settled single pass | 374.612 (343.259–382.491) | 771.596 (738.818–825.938) | 30.92 | 86.66 |
| ACM paper, complete build | 1134.185 (1075.699–1208.002) | 1866.538 (1835.783–1911.082) | 32.60 | 210.15 |
| ACM paper, settled single pass | 585.661 (565.450–622.711) | 1381.592 (1324.671–1450.170) | 32.56 | 100.77 |

A separate first use on the research paper took Latech 20.891 seconds,
reached 208.25 MiB peak RSS and wrote 26.35 MiB including the reusable
format. The distribution supplied a prebuilt format for pdfLaTeX.

All 48 scored builds, eight warmups and the first use matched the
reference in page sizes, text in layout order, links, outlines and RGB
pixels at 144 dpi. The two papers cover three pages, 14 links and nine
bookmarks. The research PDFs measured 126,396 bytes in Latech and 132,218
bytes in pdfLaTeX. The ACM PDFs measured 155,922 and 158,165 bytes,
respectively. Both projects reproduced the output observations from the
[previous run](compiler-098148b1.md). A second check compared the 92
command receipts with the 57 recorded builds. All 28 single passes
preserved the settled auxiliary and bibliography file digests.

See the [measured ranges and resource use](../docs/BENCHMARKS.md#paper-builds-and-resource-use)
and [raw paired samples](compiler-a0778e51.json).

## What the two programs built

The [research paper](../examples/research-paper/main.tex) splits the
methods and results into separate files and includes a figure, units,
references and a bibliography. The [ACM paper](../examples/lost-sample/main.tex)
sets aligned equations and a table in two columns. Both programs read
the same TeX Live tree. Both used Computer Modern for ACM because
Libertine, Inconsolata and newtxmath were missing.

| Task | Starting state | Work included |
| --- | --- | --- |
| Settled single pass | Identical copies of `main.aux`, `main.out` and, for the research paper, `main.bbl` from an untimed pdfLaTeX build | Load the prebuilt format and write one PDF. Neither program runs BibTeX. |
| Complete build | Project sources only, with a warm format | Two passes for ACM and three for the research paper. The reference runs BibTeX after each of the first two passes on the research paper. |
| First use | Research paper sources and an empty Latech format cache | Create and store the native format, then complete the build. The reference distribution already supplies a format. |

Latech runs the bibliography steps in memory and writes only the final
PDF to the project during a complete build. The reference also writes
intermediate PDFs, logs and auxiliary files. The operating system could
cache reads throughout. We disabled reuse of finished builds by clearing
`LATECH_BUILD_CACHE`.

The [Blood harness](../scripts/src/benchmarks_compiler.blood) launched
fresh processes in a new directory for each build. It ran one warmup
pair for each document and task, followed by six scored pairs. pdfLaTeX
started odd rounds and Latech started even rounds. The harness rejected
command failures, unsettled references, changes to sources or pass counts
and differences in the five output checks.

## Reading the counters

Blood measured wall time with a monotonic clock from launching the first
command through the final exit. This includes process startup, reading
formats, the GNU Time wrapper, PDF writes and redirected logs. Copying
inputs, reading counter files and inspecting PDFs took place outside the
interval.

The [process adapter](../scripts/src/benchmarks_process.blood) wrapped
each command on both sides with GNU Time 1.9-0.4. Its receipts give user
and system time to 0.01 seconds, peak resident memory in KiB, major and
minor faults, and file input and output in 512-byte blocks. The catalog
uses the finer Blood clock for wall time. It sums CPU time, faults and
storage across sequential commands and keeps the largest peak RSS.
CPU is the median of each run’s user plus system time. Medians of the two
components can add to a different number. A zero read count can mean
cached reads. Storage counters include redirected logs and can exceed
the final PDF size.

### CPU time and wall time

On complete builds, Latech used a median 1,190 ms of CPU in 1,208 ms
of wall time on the research paper and 1,845 ms in 1,867 ms on ACM.
The harness and its children shared one logical CPU. These process
counters do not separate TeX execution, preamble validation, bibliography
processing and rendering. See [timing definitions](../docs/SOURCE-PDF.md#preamble-reuse-and-timings)
for how to profile those stages separately.

### Why single passes wrote more data

During complete builds, Latech wrote a median of 132 KiB on the research
paper and 164 KiB on ACM. The reference wrote 532 and 420 KiB. During
single passes, Latech wrote 960 and 1,668 KiB against 168 and 208 KiB
for pdfLaTeX. Both programs wrote standard output and error to regular
files. The default `source-pdf` transcript includes warnings about TeX
input, writes and messages, with notes tracing macro expansion.

| Latech single pass | Standard error bytes | Lines | Write warnings | Input warnings | Message warnings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Research paper | 840,316 | 6,471 | 240 | 86 | 0 |
| ACM paper | 1,535,677 | 11,832 | 410 | 153 | 6 |

These counts held across all six scored rounds per paper. Path lengths
and the transcript destination can affect storage use.

## Measured software

The release CLI and the paper harness came from commit
[`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8),
tree `29db44a9d8ce3c4f38854570abce2d5c9e76b968`. Both used Blood
0.0.23 (build `304e45c1`, store `ce5d0f30`). The [gallery](../docs/BLOOD-SCRIPTS.md#gallery-reference-verification)
used the same CLI. The Debian packages for TeX Live 2025 supplied pdfTeX
3.141592653-2.6-1.40.28 and BibTeX 0.99d. Poppler 26.01.0 provided the
text and raster checks. The JSON records tool hashes, source and seed
digests, and output observations.

| File | SHA-256 |
| --- | --- |
| Latech release CLI | `b9a20c7b9fbd54087f1e375bc8550881a76a825e803ade951926b792974c3cba` |
| [Raw samples](compiler-a0778e51.json) | `a4b52f92318c91364f3a55faad1e4c84128023487932b277fa30dc2128ed42c2` |
| Paper harness | `8f16bbd2938787a7698e6c0ac40e6d87058ed248b2be1806b004c8e6900ec654` |
| Native format (27,421,568 bytes) | `dda44a965cecf6533e5efa3df710d8cff3f061e3fe3b22d3e93ed4f76c746e00` |
| pdfLaTeX format (2,265,591 bytes) | `83caa55ee34882509da8b59a784c0ba05412071b64a9a65c522f6520adb9abc0` |

The run started at 08:31:28.420472127 UTC on 2026-12-27 and ended at
08:33:16.07650368 UTC. The host ran Ubuntu 26.04.1 LTS and Linux
7.0.0-38-generic on an AMD EPYC-Rome KVM guest with eight logical CPUs
and 15.2 GiB of RAM. We pinned the harness and its children to CPU 5 at
nice level 19. Other jobs shared the host. One-minute load before each
scored pair ranged from 1.05 to 1.16.

## Reproduce on Linux

Use an unprivileged account and an indexed [TeX Live installation](../docs/BLOOD-SCRIPTS.md#local-reference-installation)
with its own `texmf.cnf`. Set `tree` to that absolute directory. Run from
a clean checkout of the measured revision with Blood, GNU Time, TeX Live
2025 and Poppler installed. Adjust the CPU number if necessary.

```bash
set -e
revision=a0778e51bbafc831c9961260b2d7d85052ba4df8
test "$(git rev-parse HEAD)" = "$revision"
git diff --quiet "$revision"
d=$(mktemp -d)
mkdir "$d"/{home,tmp,format}
export BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=1
nice -n 19 blood build --release latech.cli.main -o "$d/latech"
nice -n 19 blood build latech.scripts.benchmarks_compiler.main -o "$d/compiler-bench"
cp "$tree/texmf-dist/tex/latex/tex-ini-files/pdflatex.ini" "$d/format/"
run_latech_benchmark() {
  nice -n 19 env -i PATH=/usr/bin:/bin LC_ALL=C.UTF-8 TZ=UTC \
    HOME="$d/home" TMPDIR="$d/tmp" TEXMFCNF="$tree" \
    BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=1 taskset -c 5 "$@"
}
test "$(run_latech_benchmark kpsewhich -var-value=TEXMFROOT)" = "$tree"
(
  cd "$d/format"
  run_latech_benchmark "$d/latech" make-format pdflatex.ini --pdftex-compat \
    --max-tokens 512000000 --texlive-root "$tree" -o pdflatex.ltf
)
run_latech_benchmark "$d/compiler-bench" --cli "$d/latech" --revision "$revision" \
  --format "$d/format/pdflatex.ltf" --texlive-bin /usr/bin \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --output "$d/scored"
```

For an optional unscored run with one pair per task after warmups, add
`--pilot` and choose a new output directory. The harness checks the project
sources against pinned LF bytes, creates private caches and disables
automatic font and format generation by TeX Live. Each directory retains
command arguments, logs, receipts, totals and PDF observations. The
timed commands follow these patterns.

```bash
/usr/bin/time -q -f '%e %U %S %M %F %R %I %O' -o "$receipt" -- \
  "$d/latech" build main.tex --texlive-root "$tree"
/usr/bin/time -q -f '%e %U %S %M %F %R %I %O' -o "$receipt" -- \
  "$d/latech" source-pdf main.tex --format "$d/format/pdflatex.ltf" \
  --texlive-root "$tree" --max-tokens 512000000 -o main.pdf \
  --managed-output main.aux --managed-output main.out
/usr/bin/time -q -f '%e %U %S %M %F %R %I %O' -o "$receipt" -- \
  /usr/bin/pdflatex -no-shell-escape -interaction=nonstopmode -halt-on-error main.tex
/usr/bin/time -q -f '%e %U %S %M %F %R %I %O' -o "$receipt" -- /usr/bin/bibtex main
```

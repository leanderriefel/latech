# Paper builds with Latech and pdfLaTeX

**pdfLaTeX finished sooner in all 24 pairs.** Its complete builds took
1.10 seconds for the research paper and 1.12 seconds for ACM at the
median. Latech took 1.48 and 2.20 seconds. Median peak RSS for complete
builds was 31.13 and 32.77 MiB for pdfLaTeX and 181.46 and 211.48 MiB
for Latech. The separate first use took Latech 29.89 seconds, reached
206.18 MiB and wrote 26.35 MiB including the reusable format.

All 48 scored builds, eight warmups and the first use matched the
reference in page sizes, text in layout order, links, outlines and RGB
pixels at 144 dpi. The two papers cover three pages, 14 links and nine
bookmarks. PDF file sizes differed. A second check compared the 92
command receipts with the 57 recorded builds. All 28 single passes
preserved the settled auxiliary and bibliography file digests.

See the [measured ranges and resource use](../docs/BENCHMARKS.md#paper-builds-and-resource-use)
and [raw paired samples](compiler-2825ac8a.json).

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
| Complete build | Project sources only, with a warm format | Two passes for ACM and three for the research paper. The reference runs BibTeX after the first two passes on the research paper. |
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
and output differences. A separate pilot ran one unscored pair per task
after its own warmups.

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

### Where the time went

The complete builds kept one CPU busy. On the research paper Latech
used a median 1,460 ms of CPU in 1,475 ms of wall time. On ACM it used
2,180 ms in 2,201 ms. Separate warm runs with `LATECH_TIMINGS=1` showed
that TeX execution dominated both builds. Latech validated the preamble
before every later pass. Both PDFs reproduced the scored text and pixels.

| Unscored Latech run | Setup | TeX execution by pass | Render and publish | Build total | Share in TeX |
| --- | ---: | ---: | ---: | ---: | ---: |
| Research paper | 76.54 ms | 826.52 + 222.14 + 235.08 ms | 13.19 ms | 1,400.54 ms | 91.7% |
| ACM paper | 83.13 ms | 1,557.82 + 565.35 ms | 15.76 ms | 2,243.77 ms | 94.6% |

The CLI total includes work between passes, including preamble checks
and bibliography handling. See [timing definitions](../docs/SOURCE-PDF.md#preamble-reuse-and-timings).

### Why single passes wrote more data

During complete builds, Latech wrote a median of 132 KiB on the research
paper and 164 KiB on ACM. The reference wrote 532 and 420 KiB. During
single passes, Latech wrote 988 and 1,728 KiB against 168 and 208 KiB
for pdfLaTeX. Both programs wrote standard output and error to regular
files. The default `source-pdf` transcript includes warnings about TeX
input, writes and messages, with notes tracing macro expansion.

| Latech single pass | Standard error bytes | Lines | Write warnings | Input warnings | Message warnings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Research paper | 872,295 | 6,474 | 240 | 86 | 0 |
| ACM paper | 1,594,138 | 11,836 | 410 | 153 | 6 |

These counts held across all six rounds per paper. Path lengths and
the transcript destination can affect storage use.

## Measured software

The Linux release CLI and paper harness came from commit
[`2825ac8a`](https://github.com/leanderriefel/latech/commit/2825ac8ac01330d8aabeeb46bbe2be2be2f98ea4),
tree `33510922afe055d9d1436d0fda08a2076b3e3ea2`. Both used Blood
0.0.23 (build `304e45c1`, store `ce5d0f30`). The [gallery](../docs/BLOOD-SCRIPTS.md#gallery-reference-verification)
used the same CLI. The JSON records reference versions, tool hashes,
source and seed digests, and output observations.

| File | SHA-256 |
| --- | --- |
| Latech release CLI | `a767940513f41102fbccb0cb81fec6788e41a14b9a392b8a0b06144be73dc16f` |
| Paper harness | `8f16bbd2938787a7698e6c0ac40e6d87058ed248b2be1806b004c8e6900ec654` |
| Native format (27,422,256 bytes) | `37d31c631d6d10cc52fd8325b40cad7c606bd7d429b01a6692c971cb81418c5e` |
| pdfLaTeX format (2,265,591 bytes) | `83caa55ee34882509da8b59a784c0ba05412071b64a9a65c522f6520adb9abc0` |

The run lasted from 01:09:49 to 01:11:53 UTC on 2026-12-27. The host
ran Ubuntu 26.04.1 LTS and Linux 7.0.0-38-generic on an AMD EPYC-Rome
KVM guest with eight logical CPUs and 15.2 GiB of RAM. We pinned the
harness and its children to CPU 5 at nice level 19. Other jobs shared
the host. One-minute load before each scored pair ranged from 1.57 to 2.22.

## Reproduce on Linux

Use an unprivileged account and an indexed [TeX Live installation](../docs/BLOOD-SCRIPTS.md#local-reference-installation)
with its own `texmf.cnf`. Set `tree` to that absolute directory. Run from
a clean checkout of the measured revision with Blood, GNU Time, TeX Live
2025 and Poppler installed. Adjust the CPU number if necessary.

```bash
set -e
revision=2825ac8ac01330d8aabeeb46bbe2be2be2f98ea4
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

Add `--pilot` and choose a different, new output directory for an unscored
run. The harness checks the project sources against pinned LF bytes,
creates private caches and disables external file generation. Each
directory retains command arguments, logs, receipts, totals and PDF
observations. The timed commands follow these patterns.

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

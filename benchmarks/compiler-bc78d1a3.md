# Paper builds with Latech and pdfLaTeX

**pdfLaTeX finished sooner in all 24 pairs.** Its complete builds took
1.10 seconds for the research paper and 1.19 seconds for ACM at the
median. Latech took 4.48 and 5.59 seconds. Median peak memory for those
builds was 31.11 and 32.77 MiB for pdfLaTeX and 144.53 and 156.84 MiB
for Latech. Latech’s separate first use took 45.98 seconds, reached
178.24 MiB and wrote 26.35 MiB including the reusable format.

All 48 measured builds matched the reference in page size, layout text,
links, outlines and RGB pixels at 144 dpi. Across the two documents the
checks covered three pages, 14 links and nine bookmarks. The PDF files
differ in byte size. The output checks also passed for the eight warmups
and first use. A second check compared the 92 command receipts with the
57 recorded build totals. All 28 single passes preserved the settled
auxiliary and bibliography file digests.

See the [measured ranges and resource use](../docs/BENCHMARKS.md#paper-builds-and-resource-use)
and [raw paired samples](compiler-bc78d1a3.json).

## Workloads

The [research paper](../examples/research-paper/main.tex) has separate
method and results files, a figure, units, references and a bibliography.
The [ACM paper](../examples/lost-sample/main.tex) sets a two-column article
with aligned equations and a table. Both engines used the same local TeX
Live tree. The ACM build lacked Libertine, Inconsolata and newtxmath.
Both engines used Computer Modern.

- **Settled single pass.** An untimed reference build supplied `main.aux`
  and `main.out`, plus `main.bbl` for the research paper. Both programs
  started each round with byte-identical copies. Neither ran BibTeX.
  Both restored an existing format from disk and wrote a PDF.
- **Complete build.** Each new directory contained only the project sources.
  Latech ran `build` with its automatic format cache. The reference ran
  pdfLaTeX twice for ACM. The research paper required three passes with a
  BibTeX run after each of the first two. Latech runs BibTeX in memory.
  This compares the user-visible work of building the paper. Latech writes
  only the final PDF to the project during a complete build. The reference
  also writes intermediate PDFs, logs and auxiliary files.
- **First use.** A separate complete research-paper build started with an
  empty private Latech cache. It includes generating and storing the native
  format. The installed reference distribution already had its format.
  Operating system caches stayed warm. First use measures application
  setup on a host with TeX Live already installed.

Every run used a new process and project directory. A warmup pair preceded
each combination of document and task. Six measured pairs followed, starting
with pdfLaTeX on odd rounds and Latech on even rounds. The run kept every
pair. The [harness](../scripts/src/benchmarks_compiler.blood) rejected
failed commands, unsettled references, changed sources, unexpected pass
counts and output differences. A separate pilot exercised the full
protocol with one unscored pair per task.

## What the counters cover

Wall time uses Blood’s monotonic clock from immediately before launching
the first command to observing the final exit. This includes process
startup, reading formats, the GNU Time wrapper for each command, and
writing documents and redirected logs. Source staging, warmups, reading
the counter files and PDF inspection are outside the measured interval.

[GNU Time](../scripts/src/benchmarks_process.blood) 1.9-0.4 wrapped **each**
command for both programs. Each receipt records elapsed, user and system
seconds to 0.01 s, peak resident memory in KiB, major and minor faults,
and input and output blocks. The catalog uses the finer Blood wall clock.
For sequential commands, CPU, faults and storage counts add across passes.
Peak RSS is the largest individual maximum. CPU is the median of each
run’s user plus system time. Medians of the two components need not add
to the same number. The harness multiplies Linux block counts by 512 to
obtain storage bytes. A zero read count can mean cached reads. These
counters do not measure total logical traffic or final file sizes.

### Why storage use differs

A complete Latech build wrote a median of 132 KiB on the research paper
and 164 KiB on ACM. pdfLaTeX and BibTeX wrote 532 and 420 KiB respectively.
For single passes, Latech wrote 988 and 1,728 KiB against 168 and 208 KiB
for pdfLaTeX. The harness redirected both programs’ standard output
and error to regular files. This includes the default Latech
`source-pdf` transcript and its macro expansion notes.

| Single pass | stderr bytes per run | Lines | TeX write warnings | TeX input warnings | TeX message warnings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Research paper | 872,359 | 6,474 | 240 | 86 | 0 |
| ACM paper | 1,594,221 | 11,836 | 410 | 153 | 6 |

The byte counts were stable across all six pairs on each paper. Most
lines trace macro expansions for those 326 and 569 warnings. The amount
of output depends on the lengths of paths and the choice of transcript
destination. The storage figures include these writes. Nothing was
suppressed for the timed runs.

### Measured software

The release CLI came from commit
`bc78d1a3de0f58fd8dd46bcb0fb8e071e1d7647b`, tree
`a8aa1a0a5d34a9ecb760d2b3441501c0a5a2c046`. The CLI, native format,
reference programs, inspector versions, source digests, seed digests
and rendered output hashes are recorded in the JSON. The native format
was 27,422,237 bytes. The prebuilt pdfLaTeX format was 2,265,591 bytes,
SHA-256 `83caa55ee34882509da8b59a784c0ba05412071b64a9a65c522f6520adb9abc0`.

## Reproduce on Linux

Use the [gallery’s indexed TeX Live tree](../docs/BLOOD-SCRIPTS.md#gallery-reference-verification)
with its own `texmf.cnf`. Check that `kpsewhich -var-value=TEXMFROOT`
resolves to that same tree with `TEXMFCNF` set. The measured Linux runner
used Ubuntu 26.04.1, Linux 7.0.0-38-generic, AMD EPYC-Rome, eight logical
CPUs and 15.2 GiB of RAM. The harness and all children were pinned to
logical CPU 5 at nice level 19. Neither engine could use multiple CPUs.
The host was shared and other work continued on other CPUs. The measured
run lasted from 13:47:30 to 13:50:49 UTC on 2026-12-26. One-minute
load sampled before each scored pair ranged from 2.34 to 2.96.

Use a non-root account so Latech can enforce private format permissions.
Set `tree` to the absolute indexed tree path and `release` to a clean
checkout of the measured revision. Run from a checkout containing this
harness with Blood 0.0.23, GNU Time, TeX Live 2025 and Poppler installed.

```bash
set -e
d=$(mktemp -d)
mkdir "$d"/{home,tmp,format}
export BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3
(cd "$release" && nice -n 19 blood build --release latech.cli.main -o "$d/latech")
nice -n 19 blood build latech.scripts.benchmarks_compiler.main -o "$d/compiler-bench"
cp "$tree/texmf-dist/tex/latex/tex-ini-files/pdflatex.ini" "$d/format/"
run() {
  nice -n 19 env -i PATH=/usr/bin:/bin LC_ALL=C.UTF-8 TZ=UTC \
    HOME="$d/home" TMPDIR="$d/tmp" TEXMFCNF="$tree" \
    BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3 taskset -c 5 "$@"
}
(
  cd "$d/format"
  run "$d/latech" make-format pdflatex.ini --pdftex-compat \
    --max-tokens 512000000 --texlive-root "$tree" -o pdflatex.ltf
)
run "$d/compiler-bench" --cli "$d/latech" \
  --revision bc78d1a3de0f58fd8dd46bcb0fb8e071e1d7647b \
  --format "$d/format/pdflatex.ltf" --texlive-bin /usr/bin \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --output "$d/scored"
```

Add `--pilot` and a different output path to exercise the protocol
without producing a scored report. The output directory must be new.
The harness checks the project sources against pinned LF bytes. It
creates private TeX caches, disables external generation and unsets
`LATECH_BUILD_CACHE`. Each round keeps its exact argument vectors,
logs, GNU Time receipts, resource totals and PDF observations locally.

The command patterns inside each project directory are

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

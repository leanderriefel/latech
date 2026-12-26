# Blood CLI and pdfLaTeX on two one-page documents

On 2026-12-26, pdfLaTeX finished first in all 24 measured pairs. Each job
started a new process and wrote a PDF in one pass using a prebuilt format.
These runs measure small jobs with warm file caches. They tell us little about
format creation, multipass builds, larger projects or wider LaTeX compatibility.

| Input | pdfLaTeX median (range), ms | Latech median (range), ms | Median paired ratio |
| --- | ---: | ---: | ---: |
| [hello.tex](../examples/hello.tex) · two paragraphs | 70.10 (65.85–86.31) | 230.90 (222.32–254.13) | 0.297x |
| [article.tex](../conformance/fixtures/kernel/article.tex) · four packages and a rule | 87.69 (77.80–97.12) | 275.99 (265.71–285.05) | 0.322x |

The [raw samples](../benchmarks/blood-5279b3ac.tsv) include both warmups per
input. Each ratio divides pdfLaTeX wall time by Latech wall time within one
pair. The table takes the median of those 12 ratios for each input.

## What matched

All 56 processes exited successfully. Poppler 26.01.0 reported one 612 × 792 pt
page and an embedded CMR10 Type 1 subset in every PDF. Both engines produced
byte-identical AUX files and `pdftotext -layout` output for each input, including
the three lines of prose in `hello.tex` and the page number on both documents.
The PDF files differed in size, font encoding and metadata.

| Input | pdfLaTeX bytes | Latech bytes | Differing grayscale pixels at 144 dpi |
| --- | ---: | ---: | ---: |
| hello.tex | 16,907 | 16,527 | 223 of 1,938,816 (5,808 pixels with ink in either image) |
| article.tex | 9,043 | 8,223 | 0 of 1,938,816 |

I checked each PDF with `pdfinfo -box`, `pdffonts`, `pdftotext -layout`,
`pdftotext -bbox` and `pdftoppm -r 144 -gray -singlefile`. Rasters were stable
within each engine. Across engines the largest difference in extracted word
box edges was 0.56 pt for the prose document and 0.61 pt for the rule document.
I also inspected both sets of pages at 72 dpi. Both engines drew the rule
and reported `CONFORMANCE:WIDTH=23592960` in the untimed checks. Despite
`a4paper` in that fixture, both PDFs used a letter-size media box.

## Method

The result is the release CLI at `5279b3ac49073830f5140e41edfa94b65a94eb3f`,
built with Blood 0.0.23 (`304e45c1`). The reference is Debian's pdfTeX
3.141592653-2.6-1.40.28 (TeX Live 2025) with the installed `pdflatex.fmt`.
Latech captured its own format from the unmodified installed `pdflatex.ini`
using that release binary. Both reported LaTeX2e 2025-11-01 and L3 2026-01-19.
The copied class, packages, font files, map and kernel matched the installed
files byte for byte.

The host was an AMD EPYC-Rome KVM guest with eight x86-64 vCPUs and 15.2 GiB
RAM running Ubuntu 26.04.1 LTS, Linux 7.0.0-38-generic. One serial driver and
its children shared vCPU 5 (`taskset -c 5`) at nice 19. Other work continued
on the host. One-minute load rose from 2.84 to 2.94 over the timing window,
04:37:08–04:37:18 UTC. Separate `/usr/bin/time -v` checks showed 98–100% of
one CPU and zero major faults for both programs. Median process CPU times
were 69.84 and 227.92 ms for hello, 87.43 and 273.20 ms for article, in
reference and result order. CPU work accounted for most of the elapsed time.

For each input, a trial pair verified the output, then two warmup pairs
preceded 12 measured pairs. Odd pairs ran pdfLaTeX first (`PB`), even pairs
ran Blood first (`BP`). Each invocation started with only a fresh copy of the
same `.tex` file. Python 3.14.4 used `time.perf_counter_ns()` around
`subprocess.run` through process exit, with stdout and stderr sent to
`/dev/null`. This includes process startup, format and resource reads, TeX
execution and output writes. pdfLaTeX also writes a log. Input copies, format
creation and output checks were outside the timer. A pair would be repeated
if either wall time exceeded child CPU time by more than both 10 ms and 10%
of wall time. No pair crossed that limit.

## Commands

From the measured checkout, use an absolute scratch directory `$d`. The two
tree copies preserve the installed search indexes and materialize Debian's
configuration links inside the copy.

```bash
export d=$(mktemp -d)
mkdir -p "$d"/{tmp,cache,format,texlive}
export TMPDIR="$d/tmp" LATECH_CACHE_DIR="$d/cache" LC_ALL=C TZ=UTC
cp -a /var/lib/texmf "$d/texlive/texmf-var"
cp -a /usr/share/texlive/texmf-dist "$d/texlive/texmf-dist"
for f in ls-R tex/generic/config/language.{dat,dat.lua,def} web2c/{fmtutil.cnf,updmap.cfg}; do
  cp --remove-destination -L "/usr/share/texlive/texmf-dist/$f" "$d/texlive/texmf-dist/$f"
done
cp "$d/texlive/texmf-dist/tex/latex/tex-ini-files/pdflatex.ini" "$d/format/"
nice -n 19 env BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3 blood build --release latech.cli.main -o "$d/latech"
(
  cd "$d/format" || exit 1
  nice -n 19 env BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3 "$d/latech" make-format pdflatex.ini \
    --pdftex-compat --max-tokens 512000000 --texlive-root "$d/texlive" -o pdflatex.ltf
)
```

The driver inherited `nice -n 19 env BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3`
and set `LATECH_BUILD_CACHE=0`. It ran these commands in separate job
directories with `job=hello` or `job=article`.

```bash
/usr/bin/pdflatex -interaction=nonstopmode -halt-on-error -no-shell-escape "$job.tex"
"$d/latech" source-pdf "$job.tex" --format "$d/format/pdflatex.ltf" \
  --texlive-root "$d/texlive" -o "$job.pdf"
```

<details>
<summary>SHA-256 of the measured artifacts and inputs</summary>

```text
66e620849de29cac371189d60d7a74a00c4f294b4dc5a8ea6668afcf8d33e9cd  /usr/bin/pdflatex
4cc08694f58dd7376e7dbf84ec9ac53702c5dfcefd9ac841fa24d8cac135087a  latech
83caa55ee34882509da8b59a784c0ba05412071b64a9a65c522f6520adb9abc0  pdflatex.fmt
1aacd3b128f12d5ee9ef0b790af872e402fb05680e9091d9acc5b7c3eff6ff8c  pdflatex.ltf
fbdd461feb0f9579b7c0f9b300685c11fe4d5e963b3adfc25d756f35fbc13799  pdflatex.ini
eb2f6610a072115cd6c60b829f00238e3c502526b6d14d8c36ed8fa699581d56  examples/hello.tex
99e8b79ac916f838fca025759f23706aac0a2d1ede084b53ec1f91dc0eaddf50  conformance/fixtures/kernel/article.tex
```
</details>

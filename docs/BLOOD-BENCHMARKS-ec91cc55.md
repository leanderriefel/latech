# Blood CLI and pdfLaTeX on two one-page documents at `ec91cc55`

pdfLaTeX finished first in all 24 measured pairs on 2026-12-26. Each run
started a fresh process, loaded a prebuilt format and wrote a PDF in one pass.
Both inputs matched pixel for pixel in grayscale at 72 and 144 dpi.

| Input | pdfLaTeX median (range), ms | Latech median (range), ms | Median paired ratio | Latech wins |
| --- | ---: | ---: | ---: | ---: |
| [hello.tex](../examples/hello.tex) · two paragraphs | 69.57 (66.65–82.07) | 236.40 (229.55–261.79) | 0.297x | 0/12 |
| [article.tex](../conformance/fixtures/kernel/article.tex) · four packages and a rule | 79.12 (76.20–87.39) | 287.51 (283.85–300.71) | 0.275x | 0/12 |

The [raw samples](../benchmarks/blood-ec91cc55.tsv) include two warmup pairs
and 12 measured pairs per input. The table uses only rows marked `keep`.
For each pair, divide the pdfLaTeX wall time by the Latech wall time.
The table gives the median of those 12 ratios. These small jobs had warm file
caches. Format creation, multipass builds and edits are outside this comparison.
The [earlier run](BLOOD-BENCHMARKS-5279b3ac.md) used a different timer.

## Output checks

All 56 processes exited successfully. Poppler 26.01.0 reported one 612 × 792 pt
page and one embedded CMR10 Type 1 subset per PDF. The AUX files and
`pdftotext -layout` output matched byte for byte across engines for each input.
The PDF bytes differ. In particular, `pdffonts` reported Builtin encoding for
pdfLaTeX and Custom for Latech.

| Input | pdfLaTeX bytes | Latech bytes | Largest word box edge difference | Differing pixels at 72 / 144 dpi |
| --- | ---: | ---: | ---: | ---: |
| hello.tex | 16,907 | 16,042 | 0.56 pt | 0 / 0 |
| article.tex | 9,043 | 8,222 | 0.61 pt | 0 / 0 |

I checked every PDF with `pdfinfo -box`, `pdffonts`, `pdftotext -layout`,
`pdftotext -bbox` and `pdftoppm -gray -singlefile` at both resolutions.
At 144 dpi, 5,792 of 1,938,816 pixels carried ink in `hello.tex` and 291 in
`article.tex`. The latter requested A4 but both engines emitted a letter-size
page. Both reported `CONFORMANCE:WIDTH=23592960` in untimed trials.

## Timing and host load

The host was an AMD EPYC-Rome KVM guest with eight x86-64 vCPUs and 15.2 GiB
of RAM, running Ubuntu 26.04.1 LTS and Linux 7.0.0-38-generic. I waited for
the concurrent Blood build to finish and pinned the serial driver and its
children to vCPU 5 at nice 19. That CPU was 99.67% idle for the preceding
three seconds. From 12:21:13 to 12:21:23 UTC, one-minute load went from 0.96
to 1.12. The guest recorded no steal time on vCPU 5 and neither engine
incurred a major page fault.

| Input | Median CPU time, pdfLaTeX / Latech | Median CPU share of wall time, pdfLaTeX / Latech | Median ratio, pdfLaTeX first / Latech first |
| --- | ---: | ---: | ---: |
| hello.tex | 68.63 / 233.35 ms | 99.75% / 98.91% | 0.294x / 0.302x |
| article.tex | 78.85 / 284.86 ms | 99.77% / 99.10% | 0.273x / 0.278x |

Both programs spent most of the elapsed time on one CPU. Separate
`/usr/bin/time -v` trials showed 97–100% CPU use. In untimed `strace` runs,
Latech read the full 27,430,059-byte format and pdfLaTeX read a 2,265,591-byte
format. Latech's [format loader](../crates/latech-cli/src/native_format.blood)
reads and decodes the snapshot on each invocation. The traces do not isolate
the cost of decoding.

For each input, pairs −1 and 0 warmed the caches. Pairs 1–12 alternated
pdfLaTeX first (`PB`, odd) and Latech first (`BP`, even). If either process
spent more than both 10 ms and 10% of its wall time off CPU, the driver would
repeat that measured pair, retaining the attempt as `retry`. No pair required
a retry. The largest wall minus CPU gaps were 7.26 ms for pdfLaTeX and 5.21 ms
for Latech.

Linux `perf stat` 7.0.14 measured each invocation through exit, including
startup, format and resource reads, TeX execution and output writes.
pdfLaTeX also writes a log. The TSV records `duration_time` in nanoseconds,
the sum of user and system time in microseconds, major faults and one-minute
load. `start_utc` gives the pair start to whole seconds because the host's
`date` dropped leading fractional zeros with `%3N`. These clock labels do
not enter the durations or ratios.

## Reproduce the comparison

I built the release CLI with Blood 0.0.23 (`304e45c1`) from the exact tree
of commit `ec91cc55e87b52e7cb2df68d2d4501ef314aa6b5`. Its Git tree ID was
`ed7ece0550bcfba2084c0c80f4d039ea664d644d`.
The reference was Debian pdfTeX 3.141592653-2.6-1.40.28
(TeX Live 2025) with the installed `pdflatex.fmt`. Latech captured its own
format from the installed `pdflatex.ini`. Both engines reported LaTeX2e
2025-11-01 and L3 2026-01-19.

From that checkout, copy the installed trees and materialize the configuration
links. The kernel, article class and size files, four packages, CMR10 metrics
and outlines and `pdftex.map` matched the files selected by
`kpsewhich -progname=pdflatex` byte for byte.

```bash
set -e
export d=$(mktemp -d)
mkdir -p "$d"/{tmp,cache,format,texlive}
export TMPDIR="$d/tmp" LATECH_CACHE_DIR="$d/cache" LC_ALL=C TZ=UTC
export BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3
nice -n 19 blood build --release latech.cli.main -o "$d/latech"
export LATECH_BUILD_CACHE=0
nice -n 19 cp -a /var/lib/texmf "$d/texlive/texmf-var"
nice -n 19 cp -a /usr/share/texlive/texmf-dist "$d/texlive/texmf-dist"
for f in ls-R tex/generic/config/language.{dat,dat.lua,def} web2c/{fmtutil.cnf,updmap.cfg}
do
  cp --remove-destination -L "/usr/share/texlive/texmf-dist/$f" "$d/texlive/texmf-dist/$f"
done
cp "$d/texlive/texmf-dist/tex/latex/tex-ini-files/pdflatex.ini" "$d/format/"
(
  cd "$d/format"
  nice -n 19 "$d/latech" make-format pdflatex.ini --pdftex-compat \
    --max-tokens 512000000 --texlive-root "$d/texlive" -o pdflatex.ltf
)
```

In the same shell, use the commands below for one pair. Repeat with
`job=hello` or `job=article` and `order=PB` or `order=BP` as shown in the TSV.
The timing window excludes source copies, setup and PDF inspection.
Each child starts in a fresh directory with the source and no previous AUX.

```bash
job=hello
order=PB
src=examples/hello.tex
if [[ $job == article ]]
then
  src=conformance/fixtures/kernel/article.tex
fi
pair=$(mktemp -d "$d/pair.XXXXXXXX")
for side in "${order:0:1}" "${order:1:1}"
do
  mkdir "$pair/$side"
  cp "$src" "$pair/$side/$job.tex"
  if [[ $side == P ]]
  then
    cmd=(/usr/bin/pdflatex -interaction=nonstopmode -halt-on-error -no-shell-escape "$job.tex")
  else
    cmd=("$d/latech" source-pdf "$job.tex" --format "$d/format/pdflatex.ltf"
         --texlive-root "$d/texlive" -o "$job.pdf")
  fi
  (
    cd "$pair/$side"
    taskset -c 5 nice -n 19 /usr/bin/perf stat --no-big-num -x ';' \
      -e duration_time,user_time,system_time,major-faults -o perf.txt \
      -- "${cmd[@]}" >/dev/null 2>/dev/null
    test -s "$job.pdf" && test -s "$job.aux"
  )
done
```

<details>
<summary>SHA-256 of the measured artifacts and inputs</summary>

```text
66e620849de29cac371189d60d7a74a00c4f294b4dc5a8ea6668afcf8d33e9cd  /usr/bin/pdflatex
2ed21d0f2ebd98365abf3c7f3c526692d18b039e9592cdee9ffc3f37db9492ea  latech
83caa55ee34882509da8b59a784c0ba05412071b64a9a65c522f6520adb9abc0  pdflatex.fmt
4b13b49ab4d1a59ce1bc1ae703490a44a526b4274d951d377c0ca95536891cfc  pdflatex.ltf
fbdd461feb0f9579b7c0f9b300685c11fe4d5e963b3adfc25d756f35fbc13799  pdflatex.ini
eb2f6610a072115cd6c60b829f00238e3c502526b6d14d8c36ed8fa699581d56  examples/hello.tex
99e8b79ac916f838fca025759f23706aac0a2d1ede084b53ec1f91dc0eaddf50  conformance/fixtures/kernel/article.tex
```
</details>

# Latech render gallery

Built 2026-12-31 with [Latech `b9a9039`](https://github.com/leanderriefel/latech/commit/b9a9039c9f554db615e414b156194f51cbce1b8f) and three TeX Live engines. Open a preview to inspect its complete PDF. Each project uses identical source files across all four engines.

[Build times](#build-times) · [Method](#method) · [Raw measurements](results.json)

**9 of 9 pages** matched pdfLaTeX in size and RGB pixels at 144 dpi. See the individual comparisons for text, links and bookmarks.

## ACM · Two columns, aligned equations and a table

[Source](../../examples/lost-sample/main.tex) · [All inputs](../../examples/lost-sample) · Page 1 of 1 in Latech

| [Latech PDF](lost-sample/latech.pdf) | [pdfLaTeX PDF](lost-sample/pdflatex.pdf) |
| :---: | :---: |
| [![Latech page 1 of ACM · Two columns, aligned equations and a table](lost-sample/latech.png)](lost-sample/latech.pdf) | [![pdfLaTeX page 1 of ACM · Two columns, aligned equations and a table](lost-sample/pdflatex.png)](lost-sample/pdflatex.pdf) |

| [XeLaTeX PDF](lost-sample/xelatex.pdf) | [LuaLaTeX PDF](lost-sample/lualatex.pdf) |
| :---: | :---: |
| [![XeLaTeX page 1 of ACM · Two columns, aligned equations and a table](lost-sample/xelatex.png)](lost-sample/xelatex.pdf) | [![LuaLaTeX page 1 of ACM · Two columns, aligned equations and a table](lost-sample/lualatex.png)](lost-sample/lualatex.pdf) |

How each complete document compares with Latech

| Engine | Pages | Size | Pixels | Text | Links | Outline |
| --- | ---: | --- | --- | --- | --- | --- |
| pdfLaTeX | 1 | Same | Same | Same | Same | Same |
| XeLaTeX | 1 | Same | Different | Different | Different | Different |
| LuaLaTeX | 1 | Same | Different | Different | Different | Different |

## REVTeX · Equations, a diagram and BibTeX

[Source](../../examples/thermal-ring/main.tex) · [All inputs](../../examples/thermal-ring) · Page 1 of 2 in Latech

| [Latech PDF](thermal-ring/latech.pdf) | [pdfLaTeX PDF](thermal-ring/pdflatex.pdf) |
| :---: | :---: |
| [![Latech page 1 of REVTeX · Equations, a diagram and BibTeX](thermal-ring/latech.png)](thermal-ring/latech.pdf) | [![pdfLaTeX page 1 of REVTeX · Equations, a diagram and BibTeX](thermal-ring/pdflatex.png)](thermal-ring/pdflatex.pdf) |

| [XeLaTeX PDF](thermal-ring/xelatex.pdf) | [LuaLaTeX PDF](thermal-ring/lualatex.pdf) |
| :---: | :---: |
| [![XeLaTeX page 1 of REVTeX · Equations, a diagram and BibTeX](thermal-ring/xelatex.png)](thermal-ring/xelatex.pdf) | [![LuaLaTeX page 1 of REVTeX · Equations, a diagram and BibTeX](thermal-ring/lualatex.png)](thermal-ring/lualatex.pdf) |

How each complete document compares with Latech

| Engine | Pages | Size | Pixels | Text | Links | Outline |
| --- | ---: | --- | --- | --- | --- | --- |
| pdfLaTeX | 2 | Same | Same | Different | Same | Same |
| XeLaTeX | 2 | Same | Different | Different | Different | Different |
| LuaLaTeX | 2 | Same | Different | Different | Different | Different |

## Beamer · Overlays and a live TikZ plot

[Source](../../examples/charging-slides/main.tex) · [All inputs](../../examples/charging-slides) · Page 3 of 5 in Latech

| [Latech PDF](charging-slides/latech.pdf) | [pdfLaTeX PDF](charging-slides/pdflatex.pdf) |
| :---: | :---: |
| [![Latech page 3 of Beamer · Overlays and a live TikZ plot](charging-slides/latech.png)](charging-slides/latech.pdf) | [![pdfLaTeX page 3 of Beamer · Overlays and a live TikZ plot](charging-slides/pdflatex.png)](charging-slides/pdflatex.pdf) |

| [XeLaTeX PDF](charging-slides/xelatex.pdf) | [LuaLaTeX PDF](charging-slides/lualatex.pdf) |
| :---: | :---: |
| [![XeLaTeX page 3 of Beamer · Overlays and a live TikZ plot](charging-slides/xelatex.png)](charging-slides/xelatex.pdf) | [![LuaLaTeX page 3 of Beamer · Overlays and a live TikZ plot](charging-slides/lualatex.png)](charging-slides/lualatex.pdf) |

How each complete document compares with Latech

| Engine | Pages | Size | Pixels | Text | Links | Outline |
| --- | ---: | --- | --- | --- | --- | --- |
| pdfLaTeX | 5 | Same | Same | Same | Same | Same |
| XeLaTeX | 5 | Different | Different | Different | Different | Same |
| LuaLaTeX | 5 | Same | Different | Different | Different | Same |

## PGFPlots · Measurements from a CSV file

[Source](../../examples/charging-curve/main.tex) · [All inputs](../../examples/charging-curve) · Page 1 of 1 in Latech

| [Latech PDF](charging-curve/latech.pdf) | [pdfLaTeX PDF](charging-curve/pdflatex.pdf) |
| :---: | :---: |
| [![Latech page 1 of PGFPlots · Measurements from a CSV file](charging-curve/latech.png)](charging-curve/latech.pdf) | [![pdfLaTeX page 1 of PGFPlots · Measurements from a CSV file](charging-curve/pdflatex.png)](charging-curve/pdflatex.pdf) |

| [XeLaTeX PDF](charging-curve/xelatex.pdf) | [LuaLaTeX PDF](charging-curve/lualatex.pdf) |
| :---: | :---: |
| [![XeLaTeX page 1 of PGFPlots · Measurements from a CSV file](charging-curve/xelatex.png)](charging-curve/xelatex.pdf) | [![LuaLaTeX page 1 of PGFPlots · Measurements from a CSV file](charging-curve/lualatex.png)](charging-curve/lualatex.pdf) |

How each complete document compares with Latech

| Engine | Pages | Size | Pixels | Text | Links | Outline |
| --- | ---: | --- | --- | --- | --- | --- |
| pdfLaTeX | 1 | Same | Same | Same | Same | Same |
| XeLaTeX | 1 | Same | Different | Same | Different | Different |
| LuaLaTeX | 1 | Same | Different | Same | Different | Same |

## Build times

### Four ways to build the same papers

Median wall time in milliseconds across 5 rounds. Lower is faster. Each paper shows the reference with the lowest median. A bold name means that engine’s slowest run beat the other engine’s fastest run.

First use starts with empty user caches. Installed formats and system caches stay available. Clean builds start without project outputs. Edits keep the previous build’s files. The last comparison gives the references a head start.

#### First build with empty user caches

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 4361.63 | pdfLaTeX 1120.17 | **pdfLaTeX** |
| Beamer | 4567.44 | pdfLaTeX 1403.85 | **pdfLaTeX** |
| ACM | 4332.66 | pdfLaTeX 1137.74 | **pdfLaTeX** |
| REVTeX | 4226.37 | pdfLaTeX 795.79 | **pdfLaTeX** |

#### Clean build with warm tools

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 308.41 | pdfLaTeX 1128.04 | **Latech** |
| Beamer | 484.58 | pdfLaTeX 1438.53 | **Latech** |
| ACM | 336.36 | pdfLaTeX 1161.94 | **Latech** |
| REVTeX | 218.01 | pdfLaTeX 797.08 | **Latech** |

#### Rebuild after a source edit

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 64.24 | pdfLaTeX 582.66 | **Latech** |
| Beamer | 138.58 | pdfLaTeX 708.24 | **Latech** |
| ACM | 249.10 | pdfLaTeX 589.63 | **Latech** |
| REVTeX | 49.57 | pdfLaTeX 272.71 | **Latech** |

#### First use of Latech against warm references

This compares the first Latech build with each reference’s clean build in the same round. It reuses the samples above.

| Paper | Latech (ms) | Fastest reference (ms) | Finished first |
| --- | ---: | ---: | --- |
| PGFPlots | 4361.63 | pdfLaTeX 1128.04 | **pdfLaTeX** |
| Beamer | 4567.44 | pdfLaTeX 1438.53 | **pdfLaTeX** |
| ACM | 4332.66 | pdfLaTeX 1161.94 | **pdfLaTeX** |
| REVTeX | 4226.37 | pdfLaTeX 797.08 | **pdfLaTeX** |

[All engines, ranges and paired results](../BENCHMARKS.md#gallery-builds)

linux, AMD EPYC-Rome Processor, 8 logical CPUs. Results apply to this machine and these documents. Other fonts, line breaks and graphics backends can change the work each engine does.

## Method

- Each timed build starts a process and ends with a PDF. Wall time includes all passes and conversion. It excludes preparing inputs, installing packages, and checking outputs. The starting engine rotates each round.
- First use gives each engine a new home directory, XDG cache, user TeX tree, and Latech cache for each sample. Installed assets, system caches, and the operating system’s page cache remain available. XeLaTeX starts with a prebuilt private format.
- A clean build uses warm tools in a fresh project directory. The edit then changes the source in that directory and keeps the caches and generated files. We omit unchanged rebuilds because the reference commands have no equivalent check for an up-to-date PDF.
- PGFPlots and Beamer change `about 63 percent` to `about 63.2 percent`. ACM changes `A failed sensor` to `A faulty sensor`. REVTeX changes `identical metal blocks` to `identical steel blocks`.
- Latech runs `build` in every case. Clean builds take two native passes, or three with two native BibTeX runs for REVTeX. The [reference commands](results.json) run TeX twice, or three times for REVTeX with one BibTeX run after the first pass.
- After an edit, all four engines run one TeX pass without BibTeX, including on REVTeX. Latech keeps the format and auxiliary state from the clean build. It reuses the saved preamble only if it is still valid. Edit times include the cost of any new preamble capture.
- Intermediate pdfLaTeX and LuaLaTeX passes use draft mode to avoid writing disposable PDFs. XeLaTeX converts only the final XDV with `xdvipdfmx`. Every reference build produces a fully rendered PDF.
- Output checks compare each engine with its own untimed builds. The downloadable PDFs and previews show the documents before the edit. Cross-engine differences in text, fonts, or layout can affect timings.
- Blood inspected page boxes, fonts, links (including viewer commands) and outlines. Poppler extracted text in layout order and rendered each CropBox in RGB at 144 dpi. Portrait previews trim outer white space.
- Previews use pdftoppm version 26.01.0 (pdftoppm -png -singlefile). Full-page comparisons remain those of the measured run.
- Pixel differences can come from different default fonts or positioning. Visual agreement alone cannot establish accessibility, metadata or full TeX compatibility.

### Versions

- latech 0.1.0
- kpathsea version 6.4.1
- BibTeX 0.99d (TeX Live 2025/Debian)
- pdfTeX 3.141592653-2.6-1.40.28 (TeX Live 2025/Debian)
- pdftoppm version 26.01.0
- pdftotext version 26.01.0
- This is LuaHBTeX, Version 1.22.0 (TeX Live 2025/Debian)
- XeTeX 3.141592653-2.6-0.999997 (TeX Live 2025/Debian)
- This is xdvipdfmx Version 20250410 by the DVIPDFMx project team,
- XeTeX 3.141592653-2.6-0.999997 (TeX Live 2025/Debian) (private XeLaTeX format)

### Refresh locally

See the [Linux run notes](../BLOOD-SCRIPTS.md#gallery-reference-verification)
for the measured source tree, binary hashes, CPU affinity, TeX Live setup and
PDF differences. The [2026-12-29 Linux gallery](https://github.com/leanderriefel/latech/tree/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase)
keeps its warm timings and separate PGFPlots first use. The
[2026-12-12 Windows gallery](https://github.com/leanderriefel/latech/tree/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/docs/showcase)
preserves the historical TeX Live 2026 timings and PyMuPDF comparisons.

Verify the dated gallery with Blood. To inspect newly rendered previews in
a separate directory, select a local Poppler `pdftoppm` binary. The renderer
reads private copies of the fixture PDFs. The new gallery records its version,
keeps full slide frames and trims white space around portrait pages. This
leaves the measured revision, timing data and original PDF hashes intact.

```sh
blood run latech.scripts.showcase.main -- --artifacts-only
blood run latech.scripts.showcase.main -- --artifacts-only \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
blood run latech.scripts.showcase.main -- --artifacts-only \
  --preview-dir target/gallery-previews --renderer /usr/bin/pdftoppm
blood run latech.scripts.showcase.main -- --artifacts-only --directory target/gallery-previews
```

With both Poppler tools selected, Blood checks every page for blank output
and unresolved references. It reads page boxes, rotations, fonts, links and
outlines and captures `pdftotext -layout` output and full-page RGB at 144 dpi.
These observations use the same local tools for each warmup and its
repetitions. Historical PyMuPDF measurements stay unchanged.

#### Run the four engines

Start from a clean commit. Use an unprivileged Linux account, a new run
directory and enough disk for 80 separate user directories at five rounds.
Choose a TeX Live bin directory with `kpsewhich`, `bibtex`, `pdflatex`, `xelatex`,
`xdvipdfmx` and `lualatex`. The matching TeX Live root needs indexed
`texmf-var` and `texmf-dist` trees, the project packages, Lua font loader
and fonts. Keep installed formats and system caches intact. Use the same
CPU affinity and priority for the runner and all its children.

```sh
git status --short
git rev-parse HEAD
blood --version
blood build --release latech.cli.main -o target/gallery-latech
blood build --release latech.scripts.showcase.main -o target/gallery-runner
sha256sum target/gallery-latech target/gallery-runner
target/gallery-runner --cli target/gallery-latech \
  --output target/gallery-run --texlive-bin /usr/bin \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --rounds 5 --timeout 300
```

For split installations without an `xelatex` launcher, add
`--private-xelatex`. Blood prepares a private format with `xetex -ini`
from the reviewed [initialization file](../../scripts/src/conformance/gallery_tools.blood).
This gives XeLaTeX a ready format before timing. Both XeLaTeX modes
convert only the final XDV to PDF. pdfLaTeX and LuaLaTeX use draft mode
on intermediate passes. The runner requires evidence that a rerun was
needed and checks that final references and citations have settled.

For an installation check, replace `--rounds 5` with `--references-only`.
This runs the 12 clean reference warmups. For a private subset add
`--benchmark charging-curve` to the measured command. Both modes write
`partial.json`. Publication requires all four papers and at least five
complete rounds. Each input must match a reviewed hash after LF
normalization. A failed command, font loader fallback, timeout, unresolved
reference or unstable PDF stops publication. Keep the failed logs.

The runner rotates the starting engine each round and alternates whether
first use comes before or after the clean build and its edit. Each first
use starts with an empty private home, XDG user directories, TeX user tree
and Latech cache. Keep the OS page cache untouched. For the asymmetric
comparison, pair the same Latech first uses with the warmed reference
builds from the corresponding rounds.

The clean build uses a fresh project path and a warm toolchain. The runner
copies its files aside, changes one phrase in place and keeps all previous
output and engine state. PGFPlots and Beamer change “about 63 percent” to
“about 63.2 percent”. ACM changes “failed sensor” to “faulty sensor”.
REVTeX changes “metal blocks” to “steel blocks”. The edit must appear in
extracted text and change the rendered page. A separate untimed rerun of
each edited warmup checks convergence. We omit unchanged rebuild times
because an up-to-date driver can skip compilation entirely and these direct
commands provide no equivalent check across all four engines.

Keep the entire run directory. The private command records include timings,
cache paths and hashes of inherited files. `LATECH_BUILD_STATUS=1` identifies
the native format, cache creation or reuse and completed BibTeX runs.
`results.json` includes the order, portable commands, format hashes, PDF
observations and raw times. Under each engine `samples_ms` holds warm
clean builds. `first` and `edit` hold the other two sets of samples.
`passes` and `bibtex_runs` describe the native clean build. The reference
commands specify their own shorter schedules.

#### Verify and publish locally

Replay verifies the sources, retained files, command sequence, console
logs, native format files and every sample. Every distinct PDF must match
its engine and scenario in pages, dimensions, fonts, links, outlines, layout
text and rendered pixels. Review differences between engines for both the
original and edited PDFs before committing. If a valid output is unavailable,
document the failure and keep the last complete report dated.

```sh
target/gallery-runner --verify-run target/gallery-run \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
target/gallery-runner --from-run target/gallery-run \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
target/gallery-runner --check \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
blood run latech.scripts.benchmarks.main -- --update
blood run latech.scripts.benchmarks.main -- --check
git diff --stat
```

Publication updates local files only. Record the revision, build hashes,
machine, tool versions, cache conditions and observed differences in the
[run notes](../BLOOD-SCRIPTS.md#gallery-reference-verification). Check the
generated tables against the raw samples. Update the dated summary in the
root README and review the output notes in the benchmark guide.
After compiler changes use
`--artifacts-only` with both Poppler tools to check the dated gallery.
Historical reports remain verifiable. A new publication requires every
scenario.

For other native workloads see [performance notes](../PERFORMANCE.md).

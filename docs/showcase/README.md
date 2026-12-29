# Latech render gallery

Built 2026-12-29 with [Latech `b070e31`](https://github.com/leanderriefel/latech/commit/b070e31f67412f5afa19faa89f68573b4a10279d) and three TeX Live engines. Open a preview to inspect its complete PDF. Each project uses identical source files across all four engines.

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

Median seconds per complete build, with the full range in parentheses. Each cell covers 5 measured builds. Lower is faster.

| Document | Latech | pdfLaTeX | XeLaTeX | LuaLaTeX |
| --- | ---: | ---: | ---: | ---: |
| [PGFPlots](../../examples/charging-curve) | 0.31 (0.31–0.39) | 1.11 (1.07–1.17) | 1.30 (1.25–1.36) | 1.95 (1.88–1.96) |
| [Beamer](../../examples/charging-slides) | 0.48 (0.46–0.55) | 1.44 (1.37–1.50) | 1.56 (1.55–1.60) | 2.32 (2.26–2.35) |
| [ACM](../../examples/lost-sample) | 0.34 (0.33–0.35) | 1.17 (1.11–1.18) | 5.82 (5.63–6.05) | 7.10 (6.99–7.53) |
| [REVTeX](../../examples/thermal-ring) | 0.22 (0.21–0.27) | 0.87 (0.83–0.95) | 1.16 (1.15–1.26) | 2.42 (2.37–2.51) |

**Latech was fastest on every timed project.** Its slowest run on each project finished before any of the other engines on that project.

**First use.** Starting with an empty Latech format cache, the PGFPlots paper took 4.56 seconds in a separate run. This includes creating the reusable LaTeX format. The reference distribution ships prebuilt formats.

linux, AMD EPYC-Rome Processor, 8 logical CPUs. Results apply to this machine and these documents. Other fonts, line breaks and graphics backends can change the work each engine does.

## Method

- All engines read identical files with LF line endings. Each build started a new process in a fresh directory. TeX formats and font caches were warm. Each project had one untimed build per engine, then the starting engine rotated.
- Wall time includes process startup, all passes and writing the PDF. It excludes source copying, inspecting outputs, first-time format creation and package installation. The reference commands ran with shell escape disabled. REVTeX used three TeX passes and two BibTeX runs to mirror the native driver. The other jobs used two TeX passes. Only projects listed in the timing table ran measured rounds.
- Every timed build had to reproduce its engine’s untimed page sizes, text, links, outlines and RGB hashes. A failed command or unstable result stops publication. Downloads come from the untimed runs.
- Blood inspected page boxes, fonts, links (including viewer commands) and outlines. Poppler extracted text in layout order and rendered each CropBox in RGB at 144 dpi. Portrait previews trim outer white space.
- Each XeTeX pass includes a separate xdvipdfmx conversion. XeLaTeX used a private format built before timing.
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
PDF differences. The [2026-12-12 Windows gallery](https://github.com/leanderriefel/latech/tree/2b7a526f9bfb12d4ea802ffcea203a1fbaa6cf5a/docs/showcase)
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

Use an unprivileged Linux account for Latech's private format cache. Select a
TeX Live bin directory with `kpsewhich`, `bibtex`, `pdflatex`, `xelatex`,
`xdvipdfmx` and `lualatex`. The matching TeX Live root needs indexed
`texmf-var` and `texmf-dist` trees, the project packages, Lua font loader
and fonts. Run from a clean compiler revision and choose a new output directory.

```sh
blood build --release latech.cli.main -o target/gallery-latech
blood build --release latech.scripts.showcase.main -o target/gallery-runner
target/gallery-runner --cli target/gallery-latech \
  --output target/gallery-run --texlive-bin /usr/bin \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --rounds 5 --benchmark charging-curve charging-slides lost-sample thermal-ring \
  --timeout 300
```

For split installations without an `xelatex` launcher, add
`--private-xelatex`. Blood prepares a private format with `xetex -ini`
from the reviewed [initialization file](../../scripts/src/conformance/gallery_tools.blood).
Both XeLaTeX modes produce XDV and explicitly run `xdvipdfmx` after
each pass. The format is built outside the measured rounds.

To check the reference installation before a measured run, replace the
`--rounds` and `--benchmark` options and their arguments with
`--references-only`. This still records the selected compiler version and
hash. It runs only the twelve reference warmups, writes `partial.json` and
cannot publish measurements.

Only the four pinned example projects can run here. Blood normalizes sources
to LF, creates fresh directories, disables shell escape and bounds each
process's time and log size. The timeout defaults to 300 seconds. All engines
warm up once for each project. The selected benchmarks then rotate the
starting engine across at least five measured rounds. A separate first-use
build must create a reusable format from an empty cache. Missing programs,
Lua font-loader fallback, changed output or a failed build stop a refresh.
Inspect `partial.json` and the per-build logs for failed warmups. Only a
complete `results.json` can be published.

For new measurements the runner sets `LATECH_BUILD_STATUS=1` and uses the CLI's
default engine selection. It checks which engines created or reused their
formats, counts completed native BibTeX runs and records the format hashes
in `results.json`. Keep both `warm-cache` and `empty-cache` with the run.
Replay checks the cache files and requires the same engines, in order, as
the warmup for each document. The compiler revision check includes the
native accelerator.

#### Verify and publish locally

Every warmup must match its recorded SHA-256.
Private Blood runs require both Poppler tools during verification and publication.
The verifier rechecks the recorded measurements, pass schedules and sample
times. Different PDF bytes are accepted only when the fresh structure,
layout and pixels all match that engine's warmup. Historical runs can also
be verified without the tools when all repetitions reproduce the warmup
bytes. On Windows append `.exe` to the compiler path and supply local tool paths.

```sh
blood run latech.scripts.showcase.main -- --verify-run target/gallery-run \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
blood run latech.scripts.showcase.main -- --from-run target/gallery-run \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext
blood run latech.scripts.showcase.main -- --check
```

The publish command only updates local gallery files and requires matching
compiler inputs. Review the files before committing.

`--check` compares compiler inputs against the recorded revision. After
compiler changes, use `--artifacts-only` with both Poppler tools to check
the published gallery independently of the current compiler. For historical
runs, the verifier accepts a Blood format in
`empty-cache` or `empty-cache/formats`.

For other native workloads see [performance notes](../PERFORMANCE.md).

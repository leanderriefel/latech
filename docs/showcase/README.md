# Latech render gallery

Built 2026-12-12 with [Latech `e93ebab`](https://github.com/leanderriefel/latech/commit/e93ebaba0ea13e91736b583c506ae9f633da5a9c) and three TeX Live engines. Open a preview to inspect its complete PDF. Each project uses identical source files across all four engines.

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
| LuaLaTeX | 5 | Same | Different | Same | Different | Same |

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
| [PGFPlots](../../examples/charging-curve) | 6.34 (6.13–6.51) | 3.72 (3.60–3.91) | 5.98 (5.71–6.34) | 5.44 (5.35–6.01) |
| [Beamer](../../examples/charging-slides) | 9.17 (8.66–10.00) | 4.50 (4.38–4.81) | 6.39 (6.29–6.95) | 6.71 (5.30–6.91) |

**pdfLaTeX was fastest on every timed project.** Its slowest run on each project finished before any of the other engines on that project.

**First use.** Starting with an empty Latech format cache, the PGFPlots paper took 60.28 seconds in a separate run. This includes creating the reusable LaTeX format. The reference distribution ships prebuilt formats.

Windows-10-10.0.26300-SP0, AMD Ryzen 9 3900X 12-Core Processor, 24 logical CPUs. Results apply to this machine and these documents. Other fonts, line breaks and graphics backends can change the work each engine does.

## Method

- All engines read identical files with LF line endings. Each build started a new process in a fresh directory. TeX formats and font caches were warm. Each project had one untimed build per engine, then the starting engine rotated.
- Wall time includes process startup, all passes and writing the PDF. It excludes source copying, inspecting outputs, first-time format creation and package installation. The reference commands ran with shell escape disabled. REVTeX used three TeX passes and two BibTeX runs to mirror the native driver. The other jobs used two TeX passes. Only projects listed in the timing table ran measured rounds.
- Every timed build had to reproduce its engine’s untimed page sizes, text, links, outlines and RGB hashes. A failed command or unstable result stops publication. Downloads come from the untimed runs.
- PyMuPDF 1.28.0 compared each full page at 144 dpi. Portrait previews trim outer white space. Text comparison preserves extraction order. Links include positions and destinations returned by `get_links()`. Viewer commands outside that API are excluded. Object IDs and timestamps are ignored.
- Pixel differences can come from different default fonts or positioning. Visual agreement alone cannot establish accessibility, metadata or full TeX compatibility.

### Versions

- pdfTeX 3.141592653-2.6-1.40.29 (TeX Live 2026)
- XeTeX 3.141592653-2.6-0.999998 (TeX Live 2026)
- This is LuaHBTeX, Version 1.24.0 (TeX Live 2026)
- BibTeX 0.99e (TeX Live 2026)

### Refresh locally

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
blood run latech.scripts.showcase.main -- --cli target/gallery-latech \
  --output target/gallery-run --texlive-bin /usr/bin \
  --renderer /usr/bin/pdftoppm --pdftotext /usr/bin/pdftotext \
  --rounds 5 --benchmark charging-curve charging-slides --timeout 150
```

For split installations without an `xelatex` launcher, add
`--private-xelatex`. Blood prepares a private format with `xetex -ini`
from the reviewed [initialization file](../../scripts/src/conformance/gallery_tools.blood).
Both XeLaTeX modes produce XDV and explicitly run `xdvipdfmx` after
each pass. The format is built outside the measured rounds.

To check the reference installation while a native build is blocked, replace
`--rounds 5 --benchmark charging-curve charging-slides` with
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

The original four-engine timing runner requires Python 3.10+, PyMuPDF,
a complete TeX Live installation on PATH, a clean revision and a new run
directory. It looks for the first-use cache directly in `empty-cache`.
Blood stores formats in `empty-cache/formats`, so the original runner cannot
yet complete a fresh Blood measurement. The Blood verifier accepts either
layout. The historical command for a compatible compiler is

```sh
python scripts/showcase.py --cli target/release/latech --output target/gallery-run
```

For other native workloads see [performance notes](../PERFORMANCE.md).

# External benchmarks

pdfLaTeX finished fastest on all four gallery projects. Its slowest run
on each document finished before any of the other engines on that document.
The ACM ranges for XeLaTeX and Latech overlap. The timings describe these
documents, versions and fonts on this machine.

<!-- benchmarks-all:start -->
Median wall time (minimum–maximum) in milliseconds. **Ratio** divides the competitor’s median by Latech’s. Above 1× favors Latech. Wins count rounds in which Latech finished sooner.

### Complete gallery builds

Latech `e260d363` · 2026-12-26 · [Raw samples](../docs/showcase/results.json) · [PDFs and method](../docs/showcase/README.md#method)

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 1115.53 (1091.66–1167.08) | 7393.07 (7096.14–7526.85) | 0.151× | 0/5 |
| PGFPlots | XeLaTeX | 1304.99 (1258.80–1350.44) | 7393.07 (7096.14–7526.85) | 0.177× | 0/5 |
| PGFPlots | LuaLaTeX | 2003.27 (1967.14–2018.06) | 7393.07 (7096.14–7526.85) | 0.271× | 0/5 |
| Beamer | pdfLaTeX | 1472.12 (1382.29–1491.14) | 9430.69 (9344.01–9591.85) | 0.156× | 0/5 |
| Beamer | XeLaTeX | 1589.65 (1554.10–1882.76) | 9430.69 (9344.01–9591.85) | 0.169× | 0/5 |
| Beamer | LuaLaTeX | 2346.76 (2312.81–2452.25) | 9430.69 (9344.01–9591.85) | 0.249× | 0/5 |
| ACM | pdfLaTeX | 1161.07 (1134.78–1171.87) | 6198.74 (6095.13–6267.22) | 0.187× | 0/5 |
| ACM | XeLaTeX | 5967.00 (5786.21–6509.33) | 6198.74 (6095.13–6267.22) | 0.963× | 1/5 |
| ACM | LuaLaTeX | 7124.62 (7043.04–7236.83) | 6198.74 (6095.13–6267.22) | 1.149× | 5/5 |
| REVTeX | pdfLaTeX | 881.08 (823.66–890.63) | 3478.33 (3346.02–3561.01) | 0.253× | 0/5 |
| REVTeX | XeLaTeX | 1188.71 (1165.38–1265.41) | 3478.33 (3346.02–3561.01) | 0.342× | 0/5 |
| REVTeX | LuaLaTeX | 2481.10 (2446.08–2491.11) | 3478.33 (3346.02–3561.01) | 0.713× | 0/5 |

**First use.** With an empty Latech format cache, the PGFPlots paper took 54.39 seconds in a separate build. All timed rounds above used warm formats.
<!-- benchmarks-all:end -->

## Gallery method and output checks

The [gallery](showcase/README.md#method) used Linux x86-64 on an eight-vCPU
AMD EPYC-Rome VM, pinned to one logical CPU. Each engine built the same
sources in a fresh directory, once to warm up and then five times. The
first engine rotated each round. Each comparison uses the same five
Latech builds for a document. The measured interval includes startup, two
TeX passes and the PDF write. REVTeX used three passes with two BibTeX
runs. XeLaTeX includes conversion from XDV on every pass.

Every timed build reproduced that engine’s warmup page sizes, text, links,
outlines and RGB hashes. Latech and pdfLaTeX matched across nine pages
at 144 dpi, 124 links and 14 bookmarks.
[REVTeX text extraction](DOCUMENT-MATRIX.md#revtex-text-extraction) differed.
XeLaTeX and LuaLaTeX produced different pixels and links on every project.
All four ACM builds lacked Libertine, Inconsolata and newtxmath. Latech
and pdfLaTeX used Computer Modern while XeLaTeX and LuaLaTeX used Latin
Modern. The [PDFs](showcase/README.md) show how these choices affect layout.

The gallery run collected CPU and fault counters for the whole harness.
It cannot attribute peak memory, CPU or disk I/O to individual engines.
The [run instructions](BLOOD-SCRIPTS.md#gallery-reference-verification)
and [raw samples](showcase/results.json) record the inputs, tool versions,
binary digests and output checks.

## Reproduce the tables

Run these commands from the repository root after verifying new evidence.
The generator reads the recorded runs, validates the gallery inputs and
computes the [catalog](../benchmarks/verified.json) and both Markdown tables.

```sh
blood run latech.scripts.benchmarks.main -- --update
blood run latech.scripts.benchmarks.main -- --check
```

[Engineering history](PERFORMANCE.md#engineering-history) includes
earlier revision comparisons, component experiments and raw samples.

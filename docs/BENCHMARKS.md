# External benchmarks

pdfLaTeX finished first on all four gallery projects. Its slowest run
on each document finished before any of the other engines on that document.
Latech finished ahead of both XeLaTeX and LuaLaTeX in every ACM round
and ahead of LuaLaTeX in every REVTeX round. Those were its 15 wins in
60 paired comparisons. These results apply to the documents, fonts and
versions tested on this machine.

The gallery and paper runs used the same Linux release of Latech
[`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8).
Both started fresh processes with warm formats and measured first use
separately. Latech took 22.719 seconds for its first PGFPlots build
and 20.891 seconds for its first research paper build. We cleared
`LATECH_BUILD_CACHE` so every build executed TeX.
The editor rows retain the 2026-12-26 measurement at `6fb2159e` with
zero diagnostic delay. Compare programs within the same task and revision.
[Editor defaults](../benchmarks/lsp-texlab-6fb2159e-defaults.json) are a
separate control and contribute no scored rows.

<!-- benchmarks-all:start -->
Median wall time (minimum–maximum) in milliseconds. **Ratio** divides the competitor’s median by Latech’s. Above 1× favors Latech. Wins count rounds in which Latech finished sooner.

### Complete gallery builds

Latech `a0778e51` · 2026-12-27 · [Raw samples](../docs/showcase/results.json) · [PDFs and method](../docs/showcase/README.md#method)

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 1148.01 (1106.80–1163.83) | 2640.61 (2551.33–2642.01) | 0.435× | 0/5 |
| PGFPlots | XeLaTeX | 1302.56 (1256.18–1453.22) | 2640.61 (2551.33–2642.01) | 0.493× | 0/5 |
| PGFPlots | LuaLaTeX | 1991.64 (1935.77–2051.89) | 2640.61 (2551.33–2642.01) | 0.754× | 0/5 |
| Beamer | pdfLaTeX | 1427.24 (1401.77–1490.48) | 3394.96 (3373.49–3474.46) | 0.420× | 0/5 |
| Beamer | XeLaTeX | 1621.64 (1552.67–1660.88) | 3394.96 (3373.49–3474.46) | 0.478× | 0/5 |
| Beamer | LuaLaTeX | 2380.70 (2346.73–2407.45) | 3394.96 (3373.49–3474.46) | 0.701× | 0/5 |
| ACM | pdfLaTeX | 1159.73 (1090.85–1181.34) | 1866.68 (1832.30–1902.26) | 0.621× | 0/5 |
| ACM | XeLaTeX | 5887.42 (5829.84–6006.69) | 1866.68 (1832.30–1902.26) | 3.154× | 5/5 |
| ACM | LuaLaTeX | 7074.85 (6998.30–7268.62) | 1866.68 (1832.30–1902.26) | 3.790× | 5/5 |
| REVTeX | pdfLaTeX | 881.32 (844.82–902.49) | 1441.57 (1408.71–1480.85) | 0.611× | 0/5 |
| REVTeX | XeLaTeX | 1178.69 (1123.35–1197.18) | 1441.57 (1408.71–1480.85) | 0.818× | 0/5 |
| REVTeX | LuaLaTeX | 2475.08 (2400.51–2493.36) | 1441.57 (1408.71–1480.85) | 1.717× | 5/5 |

**First use.** With an empty Latech format cache, the PGFPlots paper took 22.72 seconds in a separate build. All timed rounds above used warm formats.

### Paper builds and resource use

Latech `a0778e51` and pdfLaTeX · 2026-12-27 · [Raw samples](../benchmarks/compiler-a0778e51.json) · [Commands and checks](../benchmarks/compiler-a0778e51.md)

Single passes read identical settled auxiliary files. Complete builds start without project outputs. Both use warm formats and run on one logical CPU.

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| research-paper · settled single pass | pdfLaTeX | 374.61 (343.26–382.49) | 771.60 (738.82–825.94) | 0.486× | 0/6 |
| research-paper · complete build | pdfLaTeX | 1118.70 (1066.30–1147.94) | 1207.97 (1159.92–1246.26) | 0.926× | 0/6 |
| lost-sample · settled single pass | pdfLaTeX | 585.66 (565.45–622.71) | 1381.59 (1324.67–1450.17) | 0.424× | 0/6 |
| lost-sample · complete build | pdfLaTeX | 1134.19 (1075.70–1208.00) | 1866.54 (1835.78–1911.08) | 0.608× | 0/6 |

**First use.** Starting with an empty format cache, the research paper took 20.89 seconds and 208.25 MiB peak RSS in Latech. The distribution supplied a prebuilt pdfLaTeX format.

| Task | Program | Wall ms | CPU ms (user / system) | Peak RSS MiB | Faults minor / major | Disk KiB read / write |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| research-paper · settled single pass | pdfLaTeX | 374.61 | 365.00 (350.00 / 15.00) | 30.92 | 6618.0 / 0.0 | 0.00 / 168.00 |
| research-paper · settled single pass | Latech | 771.60 | 750.00 (710.00 / 40.00) | 86.66 | 19966.5 / 0.0 | 0.00 / 960.00 |
| research-paper · complete build | pdfLaTeX | 1118.70 | 1065.00 (1030.00 / 40.00) | 30.99 | 22566.0 / 0.0 | 0.00 / 532.00 |
| research-paper · complete build | Latech | 1207.97 | 1190.00 (1090.00 / 100.00) | 182.55 | 44820.5 / 0.0 | 0.00 / 132.00 |
| lost-sample · settled single pass | pdfLaTeX | 585.66 | 575.00 (555.00 / 20.00) | 32.56 | 7030.5 / 0.0 | 0.00 / 208.00 |
| lost-sample · settled single pass | Latech | 1381.59 | 1355.00 (1295.00 / 60.00) | 100.77 | 23781.0 / 0.0 | 0.00 / 1668.00 |
| lost-sample · complete build | pdfLaTeX | 1134.19 | 1115.00 (1075.00 / 40.00) | 32.60 | 14039.5 / 0.0 | 0.00 / 420.00 |
| lost-sample · complete build | Latech | 1866.54 | 1845.00 (1730.00 / 125.00) | 210.15 | 52246.0 / 0.0 | 0.00 / 164.00 |
| research-paper · first use | Latech | 20891.02 | 20790.00 (20610.00 / 180.00) | 208.25 | 51471.0 / 0.0 | 0.00 / 26980.00 |

### Editor sessions

Latech `6fb2159e` and TexLab 5.25.1 · 2026-12-26 · [Raw samples](../benchmarks/lsp-texlab-6fb2159e.json) · [Scenarios and checks](../benchmarks/lsp-texlab-6fb2159e.md)

Each pair launches fresh servers on one CPU with warm filesystem caches, no external TeX tools and zero diagnostic delay. Latech finished sooner in 99 of 100 sessions and used 280–528 KiB more median peak memory. TexLab usually initialized and returned symbols sooner.

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| lost-sample · editor session | TexLab | 7.74 (5.93–307.82) | 5.36 (3.97–7.32) | 1.444× | 20/20 |
| thermal-ring · editor session | TexLab | 9.82 (7.53–13.36) | 6.11 (5.17–9.50) | 1.608× | 20/20 |
| charging-curve · editor session | TexLab | 6.70 (5.39–8.90) | 4.76 (4.05–7.39) | 1.408× | 19/20 |
| research-paper · editor session | TexLab | 11.71 (8.41–12.88) | 6.77 (5.95–7.98) | 1.729× | 20/20 |
| charging-slides · editor session | TexLab | 6.62 (4.87–8.38) | 4.84 (3.54–6.19) | 1.369× | 20/20 |

| Task | Program | Wall ms | CPU ms (user / system) | Peak RSS MiB | Faults minor / major | Disk KiB read / write |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| lost-sample · editor session | TexLab | 7.74 | 6.69 (2.86 / 3.71) | 7.83 | 357.5 / 0.0 | 0.00 / 0.00 |
| lost-sample · editor session | Latech | 5.36 | 4.31 (1.72 / 2.79) | 8.14 | 376.0 / 0.0 | 0.00 / 0.00 |
| thermal-ring · editor session | TexLab | 9.82 | 8.64 (4.46 / 4.40) | 7.99 | 393.5 / 0.0 | 0.00 / 0.00 |
| thermal-ring · editor session | Latech | 6.11 | 5.20 (2.30 / 2.85) | 8.50 | 442.5 / 0.0 | 0.00 / 0.00 |
| charging-curve · editor session | TexLab | 6.70 | 5.99 (2.26 / 3.42) | 7.75 | 339.5 / 0.0 | 0.00 / 0.00 |
| charging-curve · editor session | Latech | 4.76 | 3.96 (1.47 / 2.61) | 8.08 | 328.5 / 0.0 | 0.00 / 0.00 |
| research-paper · editor session | TexLab | 11.71 | 10.38 (5.15 / 4.79) | 7.86 | 368.0 / 0.0 | 0.00 / 0.00 |
| research-paper · editor session | Latech | 6.77 | 5.83 (2.12 / 3.65) | 8.21 | 382.5 / 0.0 | 0.00 / 0.00 |
| charging-slides · editor session | TexLab | 6.62 | 5.87 (2.08 / 3.72) | 7.50 | 330.0 / 0.0 | 0.00 / 0.00 |
| charging-slides · editor session | Latech | 4.84 | 3.72 (0.98 / 3.01) | 7.78 | 295.0 / 0.0 | 0.00 / 0.00 |

#### Individual requests

The Beamer slides have no shared section or reference target. Only launch, open and edit apply there. The CPU and storage counters above cover entire sessions.

| Task | Competitor | Competitor ms | Latech ms | Ratio | Latech wins |
| --- | --- | ---: | ---: | ---: | ---: |
| lost-sample · Launch and initialize | TexLab | 2.01 (1.53–3.03) | 2.33 (1.76–3.02) | 0.862× | 4/20 |
| lost-sample · Open diagnostics | TexLab | 2.34 (1.41–301.15) | 0.557 (0.398–1.255) | 4.202× | 20/20 |
| lost-sample · Incremental edit diagnostics | TexLab | 0.858 (0.754–1.451) | 0.314 (0.290–1.039) | 2.727× | 19/20 |
| lost-sample · textDocument/hover | TexLab | 0.103 (0.089–0.173) | 0.084 (0.071–0.125) | 1.228× | 17/20 |
| lost-sample · textDocument/definition | TexLab | 0.089 (0.075–0.148) | 0.060 (0.046–0.122) | 1.468× | 18/20 |
| lost-sample · textDocument/documentSymbol | TexLab | 0.167 (0.147–0.581) | 0.355 (0.304–0.488) | 0.470× | 1/20 |
| lost-sample · workspace/symbol | TexLab | 0.135 (0.097–0.262) | 0.191 (0.154–0.316) | 0.705× | 1/20 |
| lost-sample · textDocument/completion | TexLab | 0.162 (0.129–0.589) | 0.071 (0.061–0.140) | 2.264× | 19/20 |
| thermal-ring · Launch and initialize | TexLab | 2.12 (1.63–3.05) | 2.38 (1.85–3.95) | 0.891× | 7/20 |
| thermal-ring · Open diagnostics | TexLab | 3.41 (2.19–5.20) | 0.751 (0.594–1.345) | 4.541× | 20/20 |
| thermal-ring · Incremental edit diagnostics | TexLab | 1.18 (1.01–1.85) | 0.565 (0.484–1.056) | 2.082× | 20/20 |
| thermal-ring · textDocument/hover | TexLab | 0.158 (0.115–0.200) | 0.081 (0.072–0.150) | 1.957× | 19/20 |
| thermal-ring · textDocument/definition | TexLab | 0.087 (0.071–0.141) | 0.052 (0.045–0.113) | 1.668× | 19/20 |
| thermal-ring · textDocument/documentSymbol | TexLab | 0.243 (0.200–0.651) | 0.494 (0.445–1.228) | 0.492× | 1/20 |
| thermal-ring · workspace/symbol | TexLab | 0.169 (0.152–0.290) | 0.197 (0.170–0.298) | 0.856× | 3/20 |
| thermal-ring · textDocument/completion | TexLab | 0.184 (0.135–0.602) | 0.064 (0.058–0.106) | 2.878× | 20/20 |
| charging-curve · Launch and initialize | TexLab | 2.01 (1.56–3.26) | 2.26 (1.91–4.05) | 0.890× | 4/20 |
| charging-curve · Open diagnostics | TexLab | 2.11 (1.32–2.90) | 0.421 (0.295–0.809) | 5.004× | 20/20 |
| charging-curve · Incremental edit diagnostics | TexLab | 0.747 (0.639–1.412) | 0.277 (0.216–0.510) | 2.700× | 20/20 |
| charging-curve · textDocument/hover | TexLab | 0.097 (0.087–0.213) | 0.085 (0.061–0.127) | 1.134× | 18/20 |
| charging-curve · textDocument/definition | TexLab | 0.087 (0.070–0.150) | 0.059 (0.044–0.148) | 1.467× | 18/20 |
| charging-curve · textDocument/documentSymbol | TexLab | 0.118 (0.085–0.155) | 0.182 (0.151–0.753) | 0.649× | 1/20 |
| charging-curve · workspace/symbol | TexLab | 0.090 (0.075–0.130) | 0.184 (0.140–0.663) | 0.488× | 0/20 |
| charging-curve · textDocument/completion | TexLab | 0.137 (0.111–0.596) | 0.063 (0.054–0.103) | 2.186× | 20/20 |
| research-paper · Launch and initialize | TexLab | 2.04 (1.52–2.59) | 2.32 (1.95–2.97) | 0.878× | 5/20 |
| research-paper · Open diagnostics | TexLab | 5.11 (3.23–6.01) | 1.132 (0.740–1.927) | 4.514× | 20/20 |
| research-paper · Incremental edit diagnostics | TexLab | 1.214 (1.000–1.681) | 0.752 (0.644–1.471) | 1.613× | 18/20 |
| research-paper · textDocument/hover | TexLab | 0.166 (0.102–0.353) | 0.093 (0.073–0.139) | 1.781× | 20/20 |
| research-paper · textDocument/definition | TexLab | 0.098 (0.070–0.195) | 0.073 (0.048–0.131) | 1.341× | 16/20 |
| research-paper · textDocument/documentSymbol | TexLab | 0.121 (0.092–0.218) | 0.247 (0.187–0.321) | 0.491× | 0/20 |
| research-paper · workspace/symbol | TexLab | 0.143 (0.117–0.624) | 0.374 (0.316–0.502) | 0.381× | 1/20 |
| research-paper · textDocument/completion | TexLab | 0.160 (0.127–0.675) | 0.075 (0.060–0.127) | 2.114× | 20/20 |
| charging-slides · Launch and initialize | TexLab | 2.12 (1.64–3.03) | 2.40 (2.00–4.01) | 0.880× | 4/20 |
| charging-slides · Open diagnostics | TexLab | 2.18 (1.30–3.11) | 0.591 (0.313–0.817) | 3.691× | 20/20 |
| charging-slides · Incremental edit diagnostics | TexLab | 0.828 (0.644–1.318) | 0.288 (0.238–0.420) | 2.875× | 20/20 |
<!-- benchmarks-all:end -->

## Gallery method and output checks

The [gallery](showcase/README.md#method) used Linux x86-64 on an eight-vCPU
AMD EPYC-Rome VM, pinned to logical CPU 5 at nice level 19. Each engine
built the same sources in a fresh directory, once to warm up and then
five times. The starting engine rotated each round. Each comparison uses
the same five Latech builds for a document. Wall time includes startup,
all passes and writing the PDF. REVTeX needed three passes. The reference
commands ran BibTeX twice and Latech handled the bibliography in memory.
The other documents needed two passes. XeLaTeX includes conversion from
XDV on every pass.

The gallery runner issued 277 commands across 16 warmups, 80 measured
builds and one first use. Of 81 distinct PDFs, 65 differed in bytes from
their warmup. Each reproduced its engine’s page sizes, text, links,
outlines and RGB hashes. All 16 engine and project combinations matched
the [previous gallery observations](https://github.com/leanderriefel/latech/tree/5a3e97c863b051ce229d34c15bf224cac88c63a9/docs/showcase).

Latech and pdfLaTeX matched pixel for pixel on all nine pages at 144 dpi.
All 124 links and 14 bookmarks matched.
[REVTeX text extraction](DOCUMENT-MATRIX.md#revtex-text-extraction) differed.
XeLaTeX and LuaLaTeX produced different pixels and links on every project.
The Beamer PDFs used the same six font names. Latech embedded CMSS8 twice
and pdfLaTeX embedded it once. All four engines warned that Libertine,
Inconsolata and NewTX Math were unavailable for the ACM paper. Latech and
pdfLaTeX used Computer Modern while XeLaTeX and LuaLaTeX used Latin Modern
for text. The [PDFs](showcase/README.md) show how these choices affect layout.

Of the 20 timed Latech PDFs, 15 were byte-identical to their warmups.
All five ACM PDFs differed only in XMP timestamps and instance IDs.
The output checks used the original files. A separate byte comparison
isolated the metadata changes.

The gallery records wall time for each build. Its CPU, memory, fault and
storage counters cover the whole harness. Use the separate
[paper measurements](#paper-builds-and-resource-use) for per-program
resource comparisons. Both runs used tree
`29db44a9d8ce3c4f38854570abce2d5c9e76b968` and Blood 0.0.23
(build `304e45c1`, store `ce5d0f30`). The [gallery notes](BLOOD-SCRIPTS.md#gallery-reference-verification),
[raw samples](showcase/results.json) and [paper runbook](../benchmarks/compiler-a0778e51.md#measured-software)
record executable hashes, tool versions and input and output checks.

## Reading the resource columns

Each process ran on one logical CPU. Peak RSS is the largest resident set
during a build or editor session. CPU is the median of each run’s user
plus system time. Each column has its own median. For multi-pass builds,
CPU, faults and storage counts add across sequential commands and the
largest peak RSS represents the run. The separate first use is one
observation. Warm filesystem caches can result in zero storage reads
even when a compiler or language server opens many files.

The [paper tests](../benchmarks/compiler-a0778e51.md) time launches
through exit and use GNU Time on both programs. CPU precision is 10 ms
per command. Storage counters count 512-byte blocks. The
[editor tests](../benchmarks/lsp-texlab-6fb2159e.md) use Linux
`wait4` and per-process storage counters for both language servers.
All 200 scored server processes recorded zero storage I/O and zero
major faults. The editor client runs outside the server resource counts.

## Reproduce the tables

Run these commands from the repository root after verifying new evidence.
The generator reads the recorded runs, checks paired samples and inputs, and
computes the [catalog](../benchmarks/verified.json) and both Markdown tables.

```sh
blood run latech.scripts.benchmarks.main -- --update
blood run latech.scripts.benchmarks.main -- --check
```

[Engineering history](PERFORMANCE.md#engineering-history) includes
earlier revision comparisons, component experiments and raw samples.

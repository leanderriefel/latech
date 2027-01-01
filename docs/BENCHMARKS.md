# External benchmarks

The [gallery](showcase/README.md#method) compares builds of the same four
documents. Compare times within one scenario and paper. User caches,
previous outputs, and the number of passes all affect the result. Inspect
the [PDFs](showcase/README.md) separately for differences in rendering.

The separate paper tests measured
[`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8)
on 2026-12-27. pdfLaTeX finished sooner in all 24 pairs. The first
research paper build with an empty Latech format cache took 20.891 seconds.

The editor rows retain the 2026-12-26 measurement at `6fb2159e` with
zero diagnostic delay. Compare programs within the same task and revision.
[Editor defaults](../benchmarks/lsp-texlab-6fb2159e-defaults.json) are a
separate control and contribute no scored rows.

<!-- benchmarks-all:start -->
### Gallery builds

Latech `fc4d0256` · 2027-01-01 · [Raw samples](../docs/showcase/results.json) · [PDFs and method](../docs/showcase/README.md#method)

Median wall time in milliseconds across 5 rounds. Lower is faster. Parentheses show the minimum and maximum. The last three columns count paired rounds. Each paper uses the same Latech runs against all three engines.

First use starts with empty user caches. Installed formats and system caches stay available. Clean builds start without project outputs. Edits keep the previous build’s files. The last comparison gives the references a head start.

#### First build with empty user caches

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 2286.40 (2175.68–2759.38) | 868.14 (760.71–1044.99) | 0 | 5 | 0 |
| PGFPlots | XeLaTeX | 2286.40 (2175.68–2759.38) | 1069.16 (901.01–1180.29) | 0 | 5 | 0 |
| PGFPlots | LuaLaTeX | 2286.40 (2175.68–2759.38) | 1924.03 (1759.68–2238.52) | 0 | 5 | 0 |
| Beamer | pdfLaTeX | 2191.67 (2064.58–3183.51) | 999.45 (906.29–1120.69) | 0 | 5 | 0 |
| Beamer | XeLaTeX | 2191.67 (2064.58–3183.51) | 1269.52 (1081.18–1409.33) | 0 | 5 | 0 |
| Beamer | LuaLaTeX | 2191.67 (2064.58–3183.51) | 2235.88 (2030.67–2808.91) | 2 | 3 | 0 |
| ACM | pdfLaTeX | 2448.62 (1977.10–2642.05) | 900.55 (752.46–984.39) | 0 | 5 | 0 |
| ACM | XeLaTeX | 2448.62 (1977.10–2642.05) | 3881.54 (3757.86–4257.63) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 2448.62 (1977.10–2642.05) | 5500.03 (4563.64–5852.63) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 2528.00 (2253.93–2729.43) | 684.49 (585.02–736.47) | 0 | 5 | 0 |
| REVTeX | XeLaTeX | 2528.00 (2253.93–2729.43) | 1012.39 (961.58–1064.36) | 0 | 5 | 0 |
| REVTeX | LuaLaTeX | 2528.00 (2253.93–2729.43) | 2479.36 (2239.72–2626.79) | 2 | 3 | 0 |

#### Clean build with warm tools

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 253.08 (242.39–288.89) | 915.16 (762.22–971.54) | 5 | 0 | 0 |
| PGFPlots | XeLaTeX | 253.08 (242.39–288.89) | 923.09 (894.12–1035.31) | 5 | 0 | 0 |
| PGFPlots | LuaLaTeX | 253.08 (242.39–288.89) | 1456.96 (1261.14–1545.73) | 5 | 0 | 0 |
| Beamer | pdfLaTeX | 322.93 (290.59–434.24) | 1025.75 (933.14–1043.00) | 5 | 0 | 0 |
| Beamer | XeLaTeX | 322.93 (290.59–434.24) | 1163.87 (1080.70–1269.86) | 5 | 0 | 0 |
| Beamer | LuaLaTeX | 322.93 (290.59–434.24) | 1594.84 (1556.37–2030.77) | 5 | 0 | 0 |
| ACM | pdfLaTeX | 280.19 (236.66–304.94) | 763.16 (739.43–928.53) | 5 | 0 | 0 |
| ACM | XeLaTeX | 280.19 (236.66–304.94) | 4047.97 (3491.93–5341.86) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 280.19 (236.66–304.94) | 4665.25 (4045.08–4769.02) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 172.15 (155.63–241.61) | 696.75 (634.63–737.51) | 5 | 0 | 0 |
| REVTeX | XeLaTeX | 172.15 (155.63–241.61) | 956.37 (910.96–988.58) | 5 | 0 | 0 |
| REVTeX | LuaLaTeX | 172.15 (155.63–241.61) | 1844.03 (1620.61–1935.35) | 5 | 0 | 0 |

#### Rebuild after a source edit

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 60.67 (58.84–73.05) | 491.42 (397.35–531.92) | 5 | 0 | 0 |
| PGFPlots | XeLaTeX | 60.67 (58.84–73.05) | 489.74 (458.43–528.57) | 5 | 0 | 0 |
| PGFPlots | LuaLaTeX | 60.67 (58.84–73.05) | 741.36 (631.94–922.37) | 5 | 0 | 0 |
| Beamer | pdfLaTeX | 105.33 (79.03–137.50) | 496.05 (467.61–573.18) | 5 | 0 | 0 |
| Beamer | XeLaTeX | 105.33 (79.03–137.50) | 566.74 (534.69–688.79) | 5 | 0 | 0 |
| Beamer | LuaLaTeX | 105.33 (79.03–137.50) | 1046.62 (756.69–1110.08) | 5 | 0 | 0 |
| ACM | pdfLaTeX | 68.18 (60.43–202.35) | 415.88 (361.80–502.01) | 5 | 0 | 0 |
| ACM | XeLaTeX | 68.18 (60.43–202.35) | 1977.42 (1687.09–2356.31) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 68.18 (60.43–202.35) | 2253.19 (2074.66–2563.39) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 37.54 (35.66–120.82) | 233.31 (194.01–260.45) | 5 | 0 | 0 |
| REVTeX | XeLaTeX | 37.54 (35.66–120.82) | 318.87 (286.13–354.27) | 5 | 0 | 0 |
| REVTeX | LuaLaTeX | 37.54 (35.66–120.82) | 607.27 (533.22–690.97) | 5 | 0 | 0 |

#### First use of Latech against warm references

This compares the first Latech build with each reference’s clean build in the same round. It reuses the samples above.

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 2286.40 (2175.68–2759.38) | 915.16 (762.22–971.54) | 0 | 5 | 0 |
| PGFPlots | XeLaTeX | 2286.40 (2175.68–2759.38) | 923.09 (894.12–1035.31) | 0 | 5 | 0 |
| PGFPlots | LuaLaTeX | 2286.40 (2175.68–2759.38) | 1456.96 (1261.14–1545.73) | 0 | 5 | 0 |
| Beamer | pdfLaTeX | 2191.67 (2064.58–3183.51) | 1025.75 (933.14–1043.00) | 0 | 5 | 0 |
| Beamer | XeLaTeX | 2191.67 (2064.58–3183.51) | 1163.87 (1080.70–1269.86) | 0 | 5 | 0 |
| Beamer | LuaLaTeX | 2191.67 (2064.58–3183.51) | 1594.84 (1556.37–2030.77) | 0 | 5 | 0 |
| ACM | pdfLaTeX | 2448.62 (1977.10–2642.05) | 763.16 (739.43–928.53) | 0 | 5 | 0 |
| ACM | XeLaTeX | 2448.62 (1977.10–2642.05) | 4047.97 (3491.93–5341.86) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 2448.62 (1977.10–2642.05) | 4665.25 (4045.08–4769.02) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 2528.00 (2253.93–2729.43) | 696.75 (634.63–737.51) | 0 | 5 | 0 |
| REVTeX | XeLaTeX | 2528.00 (2253.93–2729.43) | 956.37 (910.96–988.58) | 0 | 5 | 0 |
| REVTeX | LuaLaTeX | 2528.00 (2253.93–2729.43) | 1844.03 (1620.61–1935.35) | 0 | 5 | 0 |

**Reading the earlier paper and editor tables.** Median wall time (minimum–maximum) in milliseconds. **Ratio** divides the competitor’s median by Latech’s. Above 1× favors Latech. Wins count rounds in which Latech finished sooner.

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

The [January 1 Boat run](BLOOD-SCRIPTS.md#gallery-scenarios-on-2027-01-01)
measured five rounds of each build. [Raw samples](showcase/results.json)
and the [method](showcase/README.md#method) show what each engine did.

- **First use.** Every engine started with empty user caches.
  pdfLaTeX finished before Latech in all 20 pairs. The references had
  ready formats. Latech built its own each time.
- **Clean project with warm tools.** Latech finished before every
  reference in all five rounds on each paper. Its medians ranged from
  172 ms on REVTeX to 323 ms on Beamer.
- **After an edit.** Latech again finished before every reference.
  Its medians ranged from 38 to 105 ms. The two slowest ACM edits
  included a new preamble capture.
- **First use against warm references.** We paired the first-use Latech
  samples with the clean reference builds in the same round. Latech
  lost to pdfLaTeX on every paper. It finished before XeLaTeX and
  LuaLaTeX only on ACM.

The first-use ranges for Latech and LuaLaTeX overlapped on three
papers. Latech finished sooner in two of five pairs on Beamer and
REVTeX and in none on PGFPlots. On Beamer, Latech had the lower median
despite losing three pairs. On ACM, Latech finished before XeLaTeX
and LuaLaTeX in every first-use pair. Its range stayed separate from both.

Latech and pdfLaTeX matched in pixels across all nine pages before and
after the edits. REVTeX layout text differed. XeLaTeX and LuaLaTeX
produced different pixels, and XeLaTeX omitted the seven REVTeX bookmarks.
See [what matched in the PDFs](BLOOD-SCRIPTS.md#what-matched-in-the-pdfs)
before using timings to compare output quality.

### Warm builds on 2026-12-29

The [archived gallery](https://github.com/leanderriefel/latech/tree/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase)
measured Latech `b070e31f` on an eight-vCPU AMD EPYC-Rome
Linux x86-64 VM. We pinned the runner and its children to logical CPU 5 at
nice level 19. Each engine built the same sources in a fresh directory,
once to warm up and then five times. The starting engine rotated each round.
Each comparison uses the same five Latech builds for a document. Wall time
includes startup, all passes and writing the PDF. XeLaTeX includes conversion
from XDV on every pass. Latech finished sooner in all 60 warm pairs.
A separate first PGFPlots build with an empty format cache took 4.565 seconds.

Latech used the default Linux [engine selection](SOURCE-PDF.md#choose-a-build-engine).
CVM completed PGFPlots, Beamer and ACM in two passes each. REVTeX took
three passes with two native BibTeX runs. The reference engines also ran
BibTeX twice on that project. Latech created the CVM format during the
PGFPlots warmup and reused it throughout the timed rounds.

The runner issued 277 commands across 16 warmups, 80 measured builds and
one separate first use. Of 81 distinct PDFs, 65 differed in bytes from
their warmup. Each reproduced its engine’s page sizes, text, links,
outlines and RGB hashes. Of the 20 timed Latech PDFs, 15 were identical to
their warmups. Only XMP timestamps and instance IDs changed in the five
ACM PDFs. We checked the original files before isolating those differences.

Compared with the [earlier gallery](https://github.com/leanderriefel/latech/tree/b070e31f67412f5afa19faa89f68573b4a10279d/docs/showcase)
measured at `3263a869`, the Latech PDFs changed as follows.

| Document | Previous bytes | Current bytes |
| --- | ---: | ---: |
| PGFPlots | 90,646 | 78,853 |
| Beamer | 102,191 | 92,279 |
| ACM | 202,274 | 179,336 |
| REVTeX | 165,909 | 190,161 |

The REVTeX file grew when the build moved from Blood to CVM.
The [native encoder](PERFORMANCE.md#native-pdf-streams-on-2026-12-29)
and [Type 1 font encoding](SOURCE-PDF.md#type-1-fonts-in-cvm) reduced
file sizes in separate comparisons on CVM.

Latech and pdfLaTeX matched pixel for pixel on all nine pages at 144 dpi.
All 124 links and 14 bookmarks matched.
[REVTeX text extraction](DOCUMENT-MATRIX.md#revtex-text-extraction) differed.
The Beamer PDFs embedded the same six fonts. Latech listed all six on
every page. pdfLaTeX listed two on the title page and five on each
remaining page. In REVTeX, both PDFs embedded 15 fonts. Latech listed
all 15 on both pages. pdfLaTeX listed 15 on the first page and 10 on the
second. These resource lists affect the structure digest.

After this run, CVM at `4019e0f6` began [listing fonts separately for each page and
form](SOURCE-PDF.md#font-lists-for-pages-and-forms). Rebuilding the same
four sources matched pdfLaTeX's font lists and rendered pixels at 144 dpi
on all nine pages. The new dictionaries added 186 bytes to Beamer and
162 bytes to REVTeX. The two single-page PDFs were byte-identical to
the previous Latech output. The archived PDFs, sizes, and times in this section
describe `b070e31f`.

XeLaTeX and LuaLaTeX produced different pixels and links from Latech on
every project. The ACM installation lacked Libertine, Inconsolata and
NewTX Math. Latech and pdfLaTeX used Computer Modern while XeLaTeX and
LuaLaTeX used Latin Modern for text. The [archived PDFs](https://github.com/leanderriefel/latech/tree/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase) show
how those choices affect layout.

The gallery records wall time for each build. Use the separate
[paper measurements](#paper-builds-and-resource-use) for per-program
resource comparisons. The [gallery notes](BLOOD-SCRIPTS.md#four-engine-run-on-2026-12-29),
[archived samples](https://github.com/leanderriefel/latech/blob/319fb204b24defc07705b2292a1cf34058496ca6/docs/showcase/results.json) and [paper runbook](../benchmarks/compiler-a0778e51.md#measured-software)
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

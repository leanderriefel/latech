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

Latech `b9a9039c` · 2026-12-31 · [Raw samples](../docs/showcase/results.json) · [PDFs and method](../docs/showcase/README.md#method)

Median wall time in milliseconds across 5 rounds. Lower is faster. Parentheses show the minimum and maximum. The last three columns count paired rounds. Each paper uses the same Latech runs against all three engines.

First use starts with empty user caches. Installed formats and system caches stay available. Clean builds start without project outputs. Edits keep the previous build’s files. The last comparison gives the references a head start.

#### First build with empty user caches

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 4361.63 (4238.21–4530.36) | 1120.17 (1110.33–1138.50) | 0 | 5 | 0 |
| PGFPlots | XeLaTeX | 4361.63 (4238.21–4530.36) | 1324.62 (1243.19–1361.27) | 0 | 5 | 0 |
| PGFPlots | LuaLaTeX | 4361.63 (4238.21–4530.36) | 3428.62 (3393.11–3436.12) | 0 | 5 | 0 |
| Beamer | pdfLaTeX | 4567.44 (4446.94–4929.13) | 1403.85 (1390.43–1449.88) | 0 | 5 | 0 |
| Beamer | XeLaTeX | 4567.44 (4446.94–4929.13) | 1552.06 (1525.22–1667.62) | 0 | 5 | 0 |
| Beamer | LuaLaTeX | 4567.44 (4446.94–4929.13) | 3955.95 (3910.82–4003.85) | 0 | 5 | 0 |
| ACM | pdfLaTeX | 4332.66 (4223.09–4457.99) | 1137.74 (1121.30–1164.65) | 0 | 5 | 0 |
| ACM | XeLaTeX | 4332.66 (4223.09–4457.99) | 5960.16 (5692.85–6021.57) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 4332.66 (4223.09–4457.99) | 9003.15 (8920.15–9047.67) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 4226.37 (4188.14–4258.06) | 795.79 (769.48–853.56) | 0 | 5 | 0 |
| REVTeX | XeLaTeX | 4226.37 (4188.14–4258.06) | 1037.93 (1031.60–1071.42) | 0 | 5 | 0 |
| REVTeX | LuaLaTeX | 4226.37 (4188.14–4258.06) | 3888.96 (3755.31–3929.91) | 0 | 5 | 0 |

#### Clean build with warm tools

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 308.41 (295.62–340.85) | 1128.04 (1104.46–1429.19) | 5 | 0 | 0 |
| PGFPlots | XeLaTeX | 308.41 (295.62–340.85) | 1302.13 (1266.52–1374.61) | 5 | 0 | 0 |
| PGFPlots | LuaLaTeX | 308.41 (295.62–340.85) | 1900.76 (1852.85–1943.79) | 5 | 0 | 0 |
| Beamer | pdfLaTeX | 484.58 (455.19–516.86) | 1438.53 (1419.08–1487.49) | 5 | 0 | 0 |
| Beamer | XeLaTeX | 484.58 (455.19–516.86) | 1564.84 (1540.85–1581.03) | 5 | 0 | 0 |
| Beamer | LuaLaTeX | 484.58 (455.19–516.86) | 2345.48 (2260.29–2394.97) | 5 | 0 | 0 |
| ACM | pdfLaTeX | 336.36 (320.50–352.76) | 1161.94 (1103.10–1182.22) | 5 | 0 | 0 |
| ACM | XeLaTeX | 336.36 (320.50–352.76) | 5929.11 (5739.92–6251.69) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 336.36 (320.50–352.76) | 7142.80 (6846.29–7199.03) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 218.01 (210.54–229.21) | 797.08 (747.68–813.77) | 5 | 0 | 0 |
| REVTeX | XeLaTeX | 218.01 (210.54–229.21) | 1061.87 (1058.67–1077.83) | 5 | 0 | 0 |
| REVTeX | LuaLaTeX | 218.01 (210.54–229.21) | 2152.01 (2083.94–2226.36) | 5 | 0 | 0 |

#### Rebuild after a source edit

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 64.24 (62.51–72.76) | 582.66 (530.18–646.79) | 5 | 0 | 0 |
| PGFPlots | XeLaTeX | 64.24 (62.51–72.76) | 660.17 (629.86–677.74) | 5 | 0 | 0 |
| PGFPlots | LuaLaTeX | 64.24 (62.51–72.76) | 977.59 (941.39–995.76) | 5 | 0 | 0 |
| Beamer | pdfLaTeX | 138.58 (134.55–169.35) | 708.24 (694.99–732.50) | 5 | 0 | 0 |
| Beamer | XeLaTeX | 138.58 (134.55–169.35) | 790.14 (786.70–841.89) | 5 | 0 | 0 |
| Beamer | LuaLaTeX | 138.58 (134.55–169.35) | 1188.94 (1149.63–1217.99) | 5 | 0 | 0 |
| ACM | pdfLaTeX | 249.10 (86.98–258.75) | 589.63 (549.83–646.38) | 5 | 0 | 0 |
| ACM | XeLaTeX | 249.10 (86.98–258.75) | 2959.72 (2855.56–2993.37) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 249.10 (86.98–258.75) | 3567.08 (3529.76–3727.44) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 49.57 (46.17–136.41) | 272.71 (262.67–302.55) | 5 | 0 | 0 |
| REVTeX | XeLaTeX | 49.57 (46.17–136.41) | 383.93 (353.50–430.35) | 5 | 0 | 0 |
| REVTeX | LuaLaTeX | 49.57 (46.17–136.41) | 785.63 (753.70–830.88) | 5 | 0 | 0 |

#### First use of Latech against warm references

This compares the first Latech build with each reference’s clean build in the same round. It reuses the samples above.

| Paper | Reference | Latech (ms) | Reference (ms) | Latech first | Reference first | Ties |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| PGFPlots | pdfLaTeX | 4361.63 (4238.21–4530.36) | 1128.04 (1104.46–1429.19) | 0 | 5 | 0 |
| PGFPlots | XeLaTeX | 4361.63 (4238.21–4530.36) | 1302.13 (1266.52–1374.61) | 0 | 5 | 0 |
| PGFPlots | LuaLaTeX | 4361.63 (4238.21–4530.36) | 1900.76 (1852.85–1943.79) | 0 | 5 | 0 |
| Beamer | pdfLaTeX | 4567.44 (4446.94–4929.13) | 1438.53 (1419.08–1487.49) | 0 | 5 | 0 |
| Beamer | XeLaTeX | 4567.44 (4446.94–4929.13) | 1564.84 (1540.85–1581.03) | 0 | 5 | 0 |
| Beamer | LuaLaTeX | 4567.44 (4446.94–4929.13) | 2345.48 (2260.29–2394.97) | 0 | 5 | 0 |
| ACM | pdfLaTeX | 4332.66 (4223.09–4457.99) | 1161.94 (1103.10–1182.22) | 0 | 5 | 0 |
| ACM | XeLaTeX | 4332.66 (4223.09–4457.99) | 5929.11 (5739.92–6251.69) | 5 | 0 | 0 |
| ACM | LuaLaTeX | 4332.66 (4223.09–4457.99) | 7142.80 (6846.29–7199.03) | 5 | 0 | 0 |
| REVTeX | pdfLaTeX | 4226.37 (4188.14–4258.06) | 797.08 (747.68–813.77) | 0 | 5 | 0 |
| REVTeX | XeLaTeX | 4226.37 (4188.14–4258.06) | 1061.87 (1058.67–1077.83) | 0 | 5 | 0 |
| REVTeX | LuaLaTeX | 4226.37 (4188.14–4258.06) | 2152.01 (2083.94–2226.36) | 0 | 5 | 0 |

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

The [current method](showcase/README.md#method) and [raw samples](showcase/results.json)
describe the gallery tables above. The [December 31 run notes](BLOOD-SCRIPTS.md#gallery-scenarios-on-2026-12-31)
cover the machine, build hashes, cache checks and output differences.
Latech and pdfLaTeX matched in pixels across all nine pages before and
after the edit. REVTeX text extraction differed. XeLaTeX and LuaLaTeX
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

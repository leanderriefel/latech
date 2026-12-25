# Verified benchmark catalog

This catalog is generated from [benchmarks/verified.json](../benchmarks/verified.json)
by `python3 scripts/benchmark_table.py --update`. It records real measurements
from alternating paired runs on the host named in each linked report. A ratio
above `1.00x` means the result column is faster than the baseline column; ratios
below `1.00x` are kept so slower results remain visible. Wins count paired runs
won by the result, not raw samples, and an em dash means the linked report did
not state a win count.

The README shows the featured subset near the top. The full catalog below keeps
all curated records, including regressions and neutral results. Raw parser
measurements are in [parser-877f57ea.tsv](../benchmarks/parser-877f57ea.tsv);
full reports and methodology for the other families are in
[PERFORMANCE.md](PERFORMANCE.md). Update the JSON and regenerate both tables
after a verified benchmark batch; `--check` fails when either page is stale.

<!-- benchmarks-all:start -->
**Updated 2026-12-25** at revision `c9b7e65`. All **182** verified records.

Ratios above 1.00x mean the result is faster than the baseline; values below 1.00x are kept to record slower results. Records: [benchmarks/verified.json](../benchmarks/verified.json).

| Area | Benchmark | Baseline → result | Ratio | Wins | Evidence |
| --- | --- | ---: | ---: | ---: | --- |
| Native build vs pdfLaTeX | main | pdfLaTeX 152.9 ms → Latech 156.8 ms | 0.99x | 3/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | footnotes | pdfLaTeX 156.9 ms → Latech 156.8 ms | 0.99x | 2/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | alignments | pdfLaTeX 176.0 ms → Latech 173.8 ms | 1.05x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | book | pdfLaTeX 222.1 ms → Latech 203.4 ms | 1.04x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | longtable | pdfLaTeX 161.8 ms → Latech 175.3 ms | 0.92x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | research-paper | pdfLaTeX 1120.6 ms → Latech 1059.4 ms | 1.06x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | rain-gauge | pdfLaTeX 514.4 ms → Latech 569.1 ms | 0.90x | 1/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | charging-curve | pdfLaTeX 1155.4 ms → Latech 1372.0 ms | 0.84x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | charging-slides | pdfLaTeX 1489.5 ms → Latech 2112.9 ms | 0.70x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | lost-sample | pdfLaTeX 1196.0 ms → Latech 1770.7 ms | 0.67x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | thermal-ring | pdfLaTeX 907.0 ms → Latech 1132.9 ms | 0.81x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | 196-page book | pdfLaTeX 3039.6 ms → Latech 2681.0 ms | 1.13x | 6/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| PGO build | research-paper | 1142.5 ms → 975.7 ms | 1.13x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | book | 272.5 ms → 230.2 ms | 1.13x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | charging-curve | 1750.3 ms → 1484.6 ms | 1.19x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | charging-slides | 2458.1 ms → 2086.7 ms | 1.17x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | rain-gauge | 619.9 ms → 534.6 ms | 1.15x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | thermal-ring | 1230.4 ms → 1094.6 ms | 1.15x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| Opt-in build cache | charging-slides unchanged | 1089.4 ms → 6.3 ms | 173.5x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-curve unchanged | 910.2 ms → 6.7 ms | 137.4x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | thermal-ring unchanged | 634.6 ms → 7.3 ms | 87.6x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper unchanged | 507.6 ms → 6.7 ms | 77.2x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | rain-gauge unchanged | 388.1 ms → 5.4 ms | 71.7x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | book unchanged | 291.1 ms → 5.5 ms | 51.2x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | thermal-ring edited | 1292.4 ms → 662.0 ms | 1.96x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-slides edited | 1868.2 ms → 1173.2 ms | 1.64x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper edited | 807.6 ms → 528.2 ms | 1.54x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-curve edited | 1347.1 ms → 912.4 ms | 1.48x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | lost-sample edited | 1823.2 ms → 1386.2 ms | 1.31x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | rain-gauge edited | 436.9 ms → 387.1 ms | 1.14x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Parser / CLI / LSP | Syntax probe: computed1800 full reparse | 67.43 ms → 0.382 ms | 176.61x | 5/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: defs1800 full reparse | 113.95 ms → 0.349 ms | 326.68x | 5/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 full reparse | 19.68 ms → 4.913 ms | 4.01x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 single character | 20.22 ms → 4.232 ms | 4.78x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 insert words | 19.83 ms → 4.057 ms | 4.89x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: provided full reparse | 4.548 ms → 0.739 ms | 6.16x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: unicode insert words | 1.271 ms → 0.886 ms | 1.44x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: mixed-scopes full reparse | 2.987 ms → 3.045 ms | 0.98x | 1/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: deep full reparse | 0.238 ms → 0.268 ms | 0.89x | 5/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: scopes36000 | 773.77 ms → 54.31 ms | 14.25x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: scopes12000 | 96.94 ms → 17.49 ms | 5.54x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: defs1800 | 117.49 ms → 3.917 ms | 29.99x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: computed1800 | 73.62 ms → 3.545 ms | 20.77x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI syntax: large paper | 183.74 ms → 56.30 ms | 3.26x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI tokens: large paper | 67.93 ms → 19.40 ms | 3.50x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI expand: expand.tex | 88.28 ms → 34.64 ms | 2.55x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI bench-lex: large | 111.65 ms → 62.80 ms | 1.78x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI bench-lex: unicode | 65.88 ms → 58.07 ms | 1.13x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: bibliography edit | 5.044 ms → 0.231 ms | 21.86x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: bibliography hover | 0.951 ms → 0.100 ms | 9.53x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: cross-file label edit | 1.459 ms → 0.268 ms | 5.45x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: labels fresh analysis | 3.202 ms → 2.622 ms | 1.22x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: dense project open | 9.597 ms → 10.302 ms | 0.93x | 2/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Fast Math (Node) | compact | 1.778 µs → 0.335 µs | 5.31x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | mixed | 9.601 µs → 1.401 µs | 6.85x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | dense | 51.39 µs → 4.926 µs | 10.43x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | distinct | 23.83 µs → 3.054 µs | 7.80x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | tables | 8.427 µs → 2.298 µs | 3.67x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | list | 1322.9 µs → 102.8 µs | 12.87x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | preamble | 125.9 µs → 8.466 µs | 14.87x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | errors | 10.74 µs → 11.48 µs | 0.94x | 1/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| WASM analysis and source jobs | Chromium analysis: short paper | 0.106 ms → 0.027 ms | 3.79x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: usrguide | 6.54 ms → 0.91 ms | 7.37x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc | 10.89 ms → 1.20 ms | 9.16x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc with tokens | 12.24 ms → 2.03 ms | 6.44x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc nodes unread | 10.68 ms → 0.74 ms | 14.64x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: typing in large project | 9.53 ms → 2.76 ms | 3.55x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: short document | 123.7 ms → 15.2 ms | 8.27x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: long document end reruns | 661.9 ms → 36.6 ms | 18.09x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: long document middle | 349.9 ms → 138.1 ms | 2.53x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| PDF, fonts and native PGF | 24-bit PNG photographs | 446 ms → 272 ms | 1.64x | — | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | Two photographs | 436 ms → 309 ms | 1.41x | — | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | 196-page book | 5807.9 ms → 2608.7 ms | 2.23x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | TikZ pictures | 904.4 ms → 718.0 ms | 1.26x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | charging-curve | 1720.8 ms → 1402.4 ms | 1.23x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | charging-slides | 2417.5 ms → 2126.0 ms | 1.14x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | thermal-ring | 1243.5 ms → 1146.0 ms | 1.09x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | research-paper | 1106.4 ms → 1114.0 ms | 0.99x | 8/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | lost-sample | 1720.8 ms → 1741.4 ms | 0.99x | 4/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | rain-gauge | 578.9 ms → 594.3 ms | 0.97x | 5/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| Layout and shaping | alignments | 161.01 ms → 160.96 ms | 1.000x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | bigpar | 705.13 ms → 535.17 ms | 1.318x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | book | 202.21 ms → 194.11 ms | 1.042x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | charging-slides | 2051.74 ms → 2121.52 ms | 0.967x | 1/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | footnotes | 155.75 ms → 156.69 ms | 0.994x | 1/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | lists | 1267.17 ms → 1213.17 ms | 1.045x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | long | 2549.03 ms → 2258.79 ms | 1.128x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | longtab | 2040.21 ms → 1907.11 ms | 1.070x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | longtable | 174.00 ms → 178.24 ms | 0.976x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | main | 154.82 ms → 151.24 ms | 1.024x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | notes | 1905.34 ms → 1790.45 ms | 1.064x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | prose | 1991.95 ms → 1634.89 ms | 1.218x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | research-paper | 1040.75 ms → 1044.93 ms | 0.996x | 0/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-book | 14.53 ms → 11.96 ms | 1.214x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-cells | 77.17 ms → 60.19 ms | 1.282x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-hyph | 572.64 ms → 165.73 ms | 3.455x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern10000 | 335.89 ms → 21.68 ms | 15.489x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern2000 | 19.57 ms → 7.18 ms | 2.724x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern5000 | 90.62 ms → 12.74 ms | 7.115x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig10000 | 330.76 ms → 15.82 ms | 20.909x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig2000 | 17.34 ms → 6.19 ms | 2.803x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig5000 | 89.89 ms → 10.49 ms | 8.565x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-ordered | 203.53 ms → 146.38 ms | 1.390x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-pages | 189.36 ms → 147.88 ms | 1.280x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-para | 405.94 ms → 185.88 ms | 2.184x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-prose | 1060.00 ms → 270.16 ms | 3.924x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-quiet | 286.06 ms → 228.18 ms | 1.254x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-unique | 236.21 ms → 206.90 ms | 1.142x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | tables | 1168.75 ms → 1126.53 ms | 1.037x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | thermal-ring | 1151.75 ms → 1109.81 ms | 1.038x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | twocol | 1508.61 ms → 1290.52 ms | 1.169x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Math rendering — native library | 154 expressions, SVG and MathML | 7094.0 µs → 1470.6 µs | 4.82x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions preceded by 12 macro definitions | 15401.9 µs → 3114.0 µs | 4.95x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Nested fractions and radicals, depth five | 630.8 µs → 161.0 µs | 3.92x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 12×12 matrix | 1230.0 µs → 269.3 µs | 4.57x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 24 aligned rows | 1233.3 µs → 310.9 µs | 3.97x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Labeled arrows and accents | 580.1 µs → 142.0 µs | 4.08x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | CJK, already parsed font | 580.6 µs → 15.7 µs | 36.94x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | CJK, retained uploaded bytes | 1684.4 µs → 16.2 µs | 104.14x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions, repeated 48 px/em raster | 71877.0 µs → 8018.1 µs | 8.96x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions, changing raster sizes near 48 px/em | 70156.3 µs → 34356.6 µs | 2.04x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Five complex formulas, changing sizes near 32 px/em | 11147.5 µs → 7632.1 µs | 1.46x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Five complex formulas at 200 px/em | 70446.9 µs → 26911.1 µs | 2.62x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Script boxes, PDF | 35.356 ms → 34.163 ms | 1.03x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fractions, PDF | 44.592 ms → 42.404 ms | 1.05x | 15/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fences, PDF | 46.552 ms → 43.441 ms | 1.07x | 19/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Plain math, PDF | 21.248 ms → 20.807 ms | 1.02x | 14/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Script boxes, DVI | 26.673 ms → 23.510 ms | 1.13x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fractions, DVI | 29.310 ms → 27.222 ms | 1.08x | 19/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fences, DVI | 29.632 ms → 26.179 ms | 1.13x | 20/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Plain math, DVI | 15.166 ms → 14.622 ms | 1.04x | 16/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Small example, SVG | 3.719 ms → 3.745 ms | 0.99x | 8/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Small example, MathML | 4.132 ms → 4.269 ms | 0.97x | 16/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, SVG | 6.774 ms → 4.536 ms | 1.49x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, MathML | 5.056 ms → 3.185 ms | 1.59x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, PNG | 23.044 ms → 18.188 ms | 1.27x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Aligned rows, SVG | 4.859 ms → 3.270 ms | 1.49x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | 64-paragraph article, PDF | 10.543 ms → 8.530 ms | 1.24x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — WASM | WASM changing strings | 152.765 µs → 34.786 µs | 4.39x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM changing matrix | 2370.135 µs → 502.910 µs | 4.71x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM changing strings with 12 macros | 313.874 µs → 52.172 µs | 6.02x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM exact string repeats | 127.714 µs → 0.548 µs | 233.06x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM SVG, MathML and source maps | 148.128 µs → 50.928 µs | 2.91x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM RGBA and source maps at 16 px/em | 520.148 µs → 125.570 µs | 4.14x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM supplied CJK font and source map | 1836.523 µs → 57.698 µs | 31.83x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Frontends — native startup | Native preamble restore with changing clock | 67.00 ms → 33.78 ms | 1.97x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, fixed clock | 16.75 ms → 16.23 ms | 0.98x | 3/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, new second | 116.82 ms → 22.60 ms | 4.94x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, new minute | 102.47 ms → 26.31 ms | 3.84x | 8/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, reruns | 147.94 ms → 39.93 ms | 3.71x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, DVI | 99.06 ms → 17.04 ms | 5.92x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, near start, new second | 343.25 ms → 244.98 ms | 1.41x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, middle, new second | 345.24 ms → 143.36 ms | 2.41x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end, new second | 362.42 ms → 34.80 ms | 10.20x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end edit with reruns | 641.93 ms → 46.19 ms | 13.90x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, clock read | 108.47 ms → 64.01 ms | 1.71x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | Preamble edit, new second | 105.34 ms → 107.59 ms | 0.96x | 3/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, fixed clock | 19.30 ms → 16.90 ms | 1.04x | 5/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, new second | 107.80 ms → 23.40 ms | 4.57x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, new minute | 106.10 ms → 27.80 ms | 4.47x | 6/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium 34 pages, end, new second | 375.90 ms → 35.70 ms | 10.37x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | paper (1.37 kB) | 0.0904 ms → 0.0794 ms | 1.13x | 9/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | amsldoc (107 kB) | 0.4348 ms → 0.2502 ms | 1.74x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | usrguide (69 kB) | 0.4207 ms → 0.3191 ms | 1.35x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | thermal (5.95 kB) | 0.0355 ms → 0.0166 ms | 2.20x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | prose (455 kB) | 1.2834 ms → 0.9623 ms | 1.36x | 11/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | labels (316 kB) | 1.9448 ms → 0.6926 ms | 2.83x | 12/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh import + first analysis, small | 55.25 ms → 54.91 ms | 1.03x | 6/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh import + first analysis, full | 78.92 ms → 86.04 ms | 0.90x | 1/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium loopback small | 39.20 ms → 35.00 ms | 1.23x | 7/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium loopback full | 71.10 ms → 68.60 ms | 1.02x | 5/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh full, 25-pair repeat | 77.40 ms → 78.21 ms | 1.02x | 15/25 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium paced 20 Mbit/s small | 151.80 ms → 148.30 ms | 1.01x | 5/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium paced 20 Mbit/s full | 1281.90 ms → 1277.60 ms | 1.00x | 6/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench 400 includes, reference scan | 195.20 ms → 71.80 ms | 2.64x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench references, 400 files | 586.10 ms → 185.40 ms | 3.09x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench keystroke to paint, 94 KiB | 20.20 ms → 4.10 ms | 5.02x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench diagnostics during PDF build | 284.90 ms → 20.20 ms | 14.10x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench open 434 KiB | 109.30 ms → 103.70 ms | 1.04x | 3/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench folder reads | 313.50 ms → 105.80 ms | 2.96x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench 1,025-file tab switch | 27.40 ms → 5.80 ms | 4.83x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench full-page build state | 285.00 ms → 235.20 ms | 1.20x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |

Refresh with `python3 scripts/benchmark_table.py --update`; verify with `python3 scripts/benchmark_table.py --check`.
<!-- benchmarks-all:end -->

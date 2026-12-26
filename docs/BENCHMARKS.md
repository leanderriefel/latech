# Verified benchmark catalog

This catalog is generated from [benchmarks/verified.json](../benchmarks/verified.json)
by `blood run latech.scripts.benchmarks.main -- --update`. It records real measurements
from alternating paired runs on the host named in each linked report. A ratio
above `1.00x` means the result column is faster than the baseline column; ratios
below `1.00x` are kept so slower results remain visible. Wins count paired runs
won by the result, not raw samples, and an em dash means the linked report did
not state a win count.

The README shows the featured subset near the top. The full catalog below keeps
all curated records, including regressions and neutral results. The
[Blood CLI report](BLOOD-BENCHMARKS-ec91cc55.md) links the paired timings and
documents the PDF comparisons. Earlier results include the [previous Blood
CLI run](BLOOD-BENCHMARKS-5279b3ac.md), the [raw parser
measurements](../benchmarks/parser-877f57ea.tsv) and the reports in
[PERFORMANCE.md](PERFORMANCE.md). Update the JSON and regenerate both tables
after a verified benchmark batch. `--check` fails when either page is stale.

<!-- benchmarks-all:start -->
**Updated 2026-12-26** at revision `ec91cc5`. All **186** verified records.

The Baseline (reference) and Result (measured) columns name the programs and revisions compared. Speedup is baseline time divided by result time: above 1.00x means the result is faster; values below 1.00x are kept to record slower results. Records: [benchmarks/verified.json](../benchmarks/verified.json).

| Area | Benchmark | Baseline (reference) | Result (measured) | Speedup (result vs baseline) | Wins | Evidence |
| --- | --- | --- | ---: | ---: | ---: | --- |
| Blood CLI vs pdfLaTeX | `examples/hello.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 69.57 ms | Latech (Blood) @ec91cc55 — 236.40 ms | 0.297x | 0/12 | [Paired runs](BLOOD-BENCHMARKS-ec91cc55.md) |
| Blood CLI vs pdfLaTeX | `conformance/fixtures/kernel/article.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 79.12 ms | Latech (Blood) @ec91cc55 — 287.51 ms | 0.275x | 0/12 | [Paired runs](BLOOD-BENCHMARKS-ec91cc55.md) |
| Blood CLI vs pdfLaTeX (5279b3ac) | `examples/hello.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 70.10 ms | Latech (Blood) @5279b3ac — 230.90 ms | 0.297x | 0/12 | [Paired runs](BLOOD-BENCHMARKS-5279b3ac.md) |
| Blood CLI vs pdfLaTeX (5279b3ac) | `conformance/fixtures/kernel/article.tex` · one pass, warm formats | pdfLaTeX 1.40.28 (TeX Live 2025) — 87.69 ms | Latech (Blood) @5279b3ac — 275.99 ms | 0.322x | 0/12 | [Paired runs](BLOOD-BENCHMARKS-5279b3ac.md) |
| Native build vs pdfLaTeX | main | pdfLaTeX 1.40.28 (TeX Live 2025) — 152.9 ms | Latech @2d59d6ae — 156.8 ms | 0.99x | 3/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | footnotes | pdfLaTeX 1.40.28 (TeX Live 2025) — 156.9 ms | Latech @2d59d6ae — 156.8 ms | 0.99x | 2/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | alignments | pdfLaTeX 1.40.28 (TeX Live 2025) — 176.0 ms | Latech @2d59d6ae — 173.8 ms | 1.05x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | book | pdfLaTeX 1.40.28 (TeX Live 2025) — 222.1 ms | Latech @2d59d6ae — 203.4 ms | 1.04x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | longtable | pdfLaTeX 1.40.28 (TeX Live 2025) — 161.8 ms | Latech @2d59d6ae — 175.3 ms | 0.92x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | research-paper | pdfLaTeX 1.40.28 (TeX Live 2025) — 1120.6 ms | Latech @2d59d6ae — 1059.4 ms | 1.06x | 5/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | rain-gauge | pdfLaTeX 1.40.28 (TeX Live 2025) — 514.4 ms | Latech @2d59d6ae — 569.1 ms | 0.90x | 1/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | charging-curve | pdfLaTeX 1.40.28 (TeX Live 2025) — 1155.4 ms | Latech @2d59d6ae — 1372.0 ms | 0.84x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | charging-slides | pdfLaTeX 1.40.28 (TeX Live 2025) — 1489.5 ms | Latech @2d59d6ae — 2112.9 ms | 0.70x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | lost-sample | pdfLaTeX 1.40.28 (TeX Live 2025) — 1196.0 ms | Latech @2d59d6ae — 1770.7 ms | 0.67x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | thermal-ring | pdfLaTeX 1.40.28 (TeX Live 2025) — 907.0 ms | Latech @2d59d6ae — 1132.9 ms | 0.81x | 0/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| Native build vs pdfLaTeX | 196-page book | pdfLaTeX 1.40.28 (TeX Live 2025) — 3039.6 ms | Latech @2d59d6ae — 2681.0 ms | 1.13x | 6/6 | [Linux build report](PERFORMANCE.md#linux-benchmarks-for-2d59d6a-on-2026-12-25) |
| PGO build | research-paper | Rust ordinary build @33dfcfb — 1142.5 ms | Rust PGO build @33dfcfb — 975.7 ms | 1.13x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | book | Rust ordinary build @33dfcfb — 272.5 ms | Rust PGO build @33dfcfb — 230.2 ms | 1.13x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | charging-curve | Rust ordinary build @33dfcfb — 1750.3 ms | Rust PGO build @33dfcfb — 1484.6 ms | 1.19x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | charging-slides | Rust ordinary build @33dfcfb — 2458.1 ms | Rust PGO build @33dfcfb — 2086.7 ms | 1.17x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | rain-gauge | Rust ordinary build @33dfcfb — 619.9 ms | Rust PGO build @33dfcfb — 534.6 ms | 1.15x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| PGO build | thermal-ring | Rust ordinary build @33dfcfb — 1230.4 ms | Rust PGO build @33dfcfb — 1094.6 ms | 1.15x | 8/8 | [PGO report](PERFORMANCE.md#profile-guided-cli-builds-on-2026-12-24) |
| Opt-in build cache | charging-slides unchanged | Rust cache baseline @03a0325 — 1089.4 ms | Rust cache candidate @33dfcfb — 6.3 ms | 173.5x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-curve unchanged | Rust cache baseline @03a0325 — 910.2 ms | Rust cache candidate @33dfcfb — 6.7 ms | 137.4x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | thermal-ring unchanged | Rust cache baseline @03a0325 — 634.6 ms | Rust cache candidate @33dfcfb — 7.3 ms | 87.6x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper unchanged | Rust cache baseline @03a0325 — 507.6 ms | Rust cache candidate @33dfcfb — 6.7 ms | 77.2x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | rain-gauge unchanged | Rust cache baseline @03a0325 — 388.1 ms | Rust cache candidate @33dfcfb — 5.4 ms | 71.7x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | book unchanged | Rust cache baseline @03a0325 — 291.1 ms | Rust cache candidate @33dfcfb — 5.5 ms | 51.2x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | thermal-ring edited | Rust cache baseline @03a0325 — 1292.4 ms | Rust cache candidate @33dfcfb — 662.0 ms | 1.96x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-slides edited | Rust cache baseline @03a0325 — 1868.2 ms | Rust cache candidate @33dfcfb — 1173.2 ms | 1.64x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | research-paper edited | Rust cache baseline @03a0325 — 807.6 ms | Rust cache candidate @33dfcfb — 528.2 ms | 1.54x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | charging-curve edited | Rust cache baseline @03a0325 — 1347.1 ms | Rust cache candidate @33dfcfb — 912.4 ms | 1.48x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | lost-sample edited | Rust cache baseline @03a0325 — 1823.2 ms | Rust cache candidate @33dfcfb — 1386.2 ms | 1.31x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Opt-in build cache | rain-gauge edited | Rust cache baseline @03a0325 — 436.9 ms | Rust cache candidate @33dfcfb — 387.1 ms | 1.14x | 8/8 | [Cache report](PERFORMANCE.md#opt-in-build-cache-results-side-by-side-passes-and-pgf-clocks-on-2026-12-23) |
| Parser / CLI / LSP | Syntax probe: computed1800 full reparse | Rust base @2d59d6ae — 67.43 ms | Rust parser @877f57ea — 0.382 ms | 176.61x | 5/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: defs1800 full reparse | Rust base @2d59d6ae — 113.95 ms | Rust parser @877f57ea — 0.349 ms | 326.68x | 5/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 full reparse | Rust base @2d59d6ae — 19.68 ms | Rust parser @877f57ea — 4.913 ms | 4.01x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 single character | Rust base @2d59d6ae — 20.22 ms | Rust parser @877f57ea — 4.232 ms | 4.78x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: scopes6000 insert words | Rust base @2d59d6ae — 19.83 ms | Rust parser @877f57ea — 4.057 ms | 4.89x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: provided full reparse | Rust base @2d59d6ae — 4.548 ms | Rust parser @877f57ea — 0.739 ms | 6.16x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: unicode insert words | Rust base @2d59d6ae — 1.271 ms | Rust parser @877f57ea — 0.886 ms | 1.44x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: mixed-scopes full reparse | Rust base @2d59d6ae — 2.987 ms | Rust parser @877f57ea — 3.045 ms | 0.98x | 1/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Syntax probe: deep full reparse | Rust base @2d59d6ae — 0.238 ms | Rust parser @877f57ea — 0.268 ms | 0.89x | 5/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: scopes36000 | Rust base @2d59d6ae — 773.77 ms | Rust parser @877f57ea — 54.31 ms | 14.25x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: scopes12000 | Rust base @2d59d6ae — 96.94 ms | Rust parser @877f57ea — 17.49 ms | 5.54x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: defs1800 | Rust base @2d59d6ae — 117.49 ms | Rust parser @877f57ea — 3.917 ms | 29.99x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI check: computed1800 | Rust base @2d59d6ae — 73.62 ms | Rust parser @877f57ea — 3.545 ms | 20.77x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI syntax: large paper | Rust base @2d59d6ae — 183.74 ms | Rust parser @877f57ea — 56.30 ms | 3.26x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI tokens: large paper | Rust base @2d59d6ae — 67.93 ms | Rust parser @877f57ea — 19.40 ms | 3.50x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI expand: expand.tex | Rust base @2d59d6ae — 88.28 ms | Rust parser @877f57ea — 34.64 ms | 2.55x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI bench-lex: large | Rust base @2d59d6ae — 111.65 ms | Rust parser @877f57ea — 62.80 ms | 1.78x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | CLI bench-lex: unicode | Rust base @2d59d6ae — 65.88 ms | Rust parser @877f57ea — 58.07 ms | 1.13x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: bibliography edit | Rust base @2d59d6ae — 5.044 ms | Rust parser @877f57ea — 0.231 ms | 21.86x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: bibliography hover | Rust base @2d59d6ae — 0.951 ms | Rust parser @877f57ea — 0.100 ms | 9.53x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: cross-file label edit | Rust base @2d59d6ae — 1.459 ms | Rust parser @877f57ea — 0.268 ms | 5.45x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: labels fresh analysis | Rust base @2d59d6ae — 3.202 ms | Rust parser @877f57ea — 2.622 ms | 1.22x | 7/7 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Parser / CLI / LSP | Framed LSP: dense project open | Rust base @2d59d6ae — 9.597 ms | Rust parser @877f57ea — 10.302 ms | 0.93x | 2/5 | [Raw measurements](../benchmarks/parser-877f57ea.tsv) |
| Fast Math (Node) | compact | Fast Math @03a0325 — 1.778 µs | Fast Math @e40dc1d — 0.335 µs | 5.31x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | mixed | Fast Math @03a0325 — 9.601 µs | Fast Math @e40dc1d — 1.401 µs | 6.85x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | dense | Fast Math @03a0325 — 51.39 µs | Fast Math @e40dc1d — 4.926 µs | 10.43x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | distinct | Fast Math @03a0325 — 23.83 µs | Fast Math @e40dc1d — 3.054 µs | 7.80x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | tables | Fast Math @03a0325 — 8.427 µs | Fast Math @e40dc1d — 2.298 µs | 3.67x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | list | Fast Math @03a0325 — 1322.9 µs | Fast Math @e40dc1d — 102.8 µs | 12.87x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | preamble | Fast Math @03a0325 — 125.9 µs | Fast Math @e40dc1d — 8.466 µs | 14.87x | 7/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| Fast Math (Node) | errors | Fast Math @03a0325 — 10.74 µs | Fast Math @e40dc1d — 11.48 µs | 0.94x | 1/7 | [Fast Math report](PERFORMANCE.md#fast-math-direct-rendering-of-plain-runs-and-macros-on-2026-12-23) |
| WASM analysis and source jobs | Chromium analysis: short paper | WASM @03a0325 — 0.106 ms | WASM @cc40f7a — 0.027 ms | 3.79x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: usrguide | WASM @03a0325 — 6.54 ms | WASM @cc40f7a — 0.91 ms | 7.37x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc | WASM @03a0325 — 10.89 ms | WASM @cc40f7a — 1.20 ms | 9.16x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc with tokens | WASM @03a0325 — 12.24 ms | WASM @cc40f7a — 2.03 ms | 6.44x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: amsldoc nodes unread | WASM @03a0325 — 10.68 ms | WASM @cc40f7a — 0.74 ms | 14.64x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Chromium analysis: typing in large project | WASM @03a0325 — 9.53 ms | WASM @cc40f7a — 2.76 ms | 3.55x | 9/9 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: short document | WASM @03a0325 — 123.7 ms | WASM @cc40f7a — 15.2 ms | 8.27x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: long document end reruns | WASM @03a0325 — 661.9 ms | WASM @cc40f7a — 36.6 ms | 18.09x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| WASM analysis and source jobs | Node source job: long document middle | WASM @03a0325 — 349.9 ms | WASM @cc40f7a — 138.1 ms | 2.53x | 15/15 | [WASM report](PERFORMANCE.md#wasm-analysis-incremental-source-jobs-and-an-analysis-only-module-on-2026-12-24) |
| PDF, fonts and native PGF | 24-bit PNG photographs | Rust PDF @03a0325 — 446 ms | Rust PDF change @4187a7fe — 272 ms | 1.64x | — | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | Two photographs | Rust PDF @03a0325 — 436 ms | Rust PDF change @4187a7fe — 309 ms | 1.41x | — | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | 196-page book | Rust PDF change @4187a7fe — 5807.9 ms | Rust native PGF @4dda32d — 2608.7 ms | 2.23x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | TikZ pictures | Rust PDF change @4187a7fe — 904.4 ms | Rust native PGF @4dda32d — 718.0 ms | 1.26x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | charging-curve | Rust PDF change @4187a7fe — 1720.8 ms | Rust native PGF @4dda32d — 1402.4 ms | 1.23x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | charging-slides | Rust PDF change @4187a7fe — 2417.5 ms | Rust native PGF @4dda32d — 2126.0 ms | 1.14x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | thermal-ring | Rust PDF change @4187a7fe — 1243.5 ms | Rust native PGF @4dda32d — 1146.0 ms | 1.09x | 9/9 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | research-paper | Rust PDF change @4187a7fe — 1106.4 ms | Rust native PGF @4dda32d — 1114.0 ms | 0.99x | 8/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | lost-sample | Rust PDF change @4187a7fe — 1720.8 ms | Rust native PGF @4dda32d — 1741.4 ms | 0.99x | 4/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| PDF, fonts and native PGF | rain-gauge | Rust PDF change @4187a7fe — 578.9 ms | Rust native PGF @4dda32d — 594.3 ms | 0.97x | 5/15 | [PDF/font/PGF report](PERFORMANCE.md#pdf-output-fonts-and-native-pgf-macros-on-2026-12-24) |
| Layout and shaping | alignments | Rust base @2d59d6ae — 161.01 ms | Rust layout @4f873bc2 — 160.96 ms | 1.000x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | bigpar | Rust base @2d59d6ae — 705.13 ms | Rust layout @4f873bc2 — 535.17 ms | 1.318x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | book | Rust base @2d59d6ae — 202.21 ms | Rust layout @4f873bc2 — 194.11 ms | 1.042x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | charging-slides | Rust base @2d59d6ae — 2051.74 ms | Rust layout @4f873bc2 — 2121.52 ms | 0.967x | 1/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | footnotes | Rust base @2d59d6ae — 155.75 ms | Rust layout @4f873bc2 — 156.69 ms | 0.994x | 1/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | lists | Rust base @2d59d6ae — 1267.17 ms | Rust layout @4f873bc2 — 1213.17 ms | 1.045x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | long | Rust base @2d59d6ae — 2549.03 ms | Rust layout @4f873bc2 — 2258.79 ms | 1.128x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | longtab | Rust base @2d59d6ae — 2040.21 ms | Rust layout @4f873bc2 — 1907.11 ms | 1.070x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | longtable | Rust base @2d59d6ae — 174.00 ms | Rust layout @4f873bc2 — 178.24 ms | 0.976x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | main | Rust base @2d59d6ae — 154.82 ms | Rust layout @4f873bc2 — 151.24 ms | 1.024x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | notes | Rust base @2d59d6ae — 1905.34 ms | Rust layout @4f873bc2 — 1790.45 ms | 1.064x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | prose | Rust base @2d59d6ae — 1991.95 ms | Rust layout @4f873bc2 — 1634.89 ms | 1.218x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | research-paper | Rust base @2d59d6ae — 1040.75 ms | Rust layout @4f873bc2 — 1044.93 ms | 0.996x | 0/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-book | Rust base @2d59d6ae — 14.53 ms | Rust layout @4f873bc2 — 11.96 ms | 1.214x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-cells | Rust base @2d59d6ae — 77.17 ms | Rust layout @4f873bc2 — 60.19 ms | 1.282x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-hyph | Rust base @2d59d6ae — 572.64 ms | Rust layout @4f873bc2 — 165.73 ms | 3.455x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern10000 | Rust base @2d59d6ae — 335.89 ms | Rust layout @4f873bc2 — 21.68 ms | 15.489x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern2000 | Rust base @2d59d6ae — 19.57 ms | Rust layout @4f873bc2 — 7.18 ms | 2.724x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-kern5000 | Rust base @2d59d6ae — 90.62 ms | Rust layout @4f873bc2 — 12.74 ms | 7.115x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig10000 | Rust base @2d59d6ae — 330.76 ms | Rust layout @4f873bc2 — 15.82 ms | 20.909x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig2000 | Rust base @2d59d6ae — 17.34 ms | Rust layout @4f873bc2 — 6.19 ms | 2.803x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-lig5000 | Rust base @2d59d6ae — 89.89 ms | Rust layout @4f873bc2 — 10.49 ms | 8.565x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-ordered | Rust base @2d59d6ae — 203.53 ms | Rust layout @4f873bc2 — 146.38 ms | 1.390x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-pages | Rust base @2d59d6ae — 189.36 ms | Rust layout @4f873bc2 — 147.88 ms | 1.280x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-para | Rust base @2d59d6ae — 405.94 ms | Rust layout @4f873bc2 — 185.88 ms | 2.184x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-prose | Rust base @2d59d6ae — 1060.00 ms | Rust layout @4f873bc2 — 270.16 ms | 3.924x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-quiet | Rust base @2d59d6ae — 286.06 ms | Rust layout @4f873bc2 — 228.18 ms | 1.254x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | src-unique | Rust base @2d59d6ae — 236.21 ms | Rust layout @4f873bc2 — 206.90 ms | 1.142x | 7/7 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | tables | Rust base @2d59d6ae — 1168.75 ms | Rust layout @4f873bc2 — 1126.53 ms | 1.037x | 4/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | thermal-ring | Rust base @2d59d6ae — 1151.75 ms | Rust layout @4f873bc2 — 1109.81 ms | 1.038x | 3/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Layout and shaping | twocol | Rust base @2d59d6ae — 1508.61 ms | Rust layout @4f873bc2 — 1290.52 ms | 1.169x | 5/5 | [Layout measurements](../benchmarks/layout-4f873bc2.tsv) |
| Math rendering — native library | 154 expressions, SVG and MathML | Rust base @2d59d6ae — 7094.0 µs | Rust math @e329e2b8 — 1470.6 µs | 4.82x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions preceded by 12 macro definitions | Rust base @2d59d6ae — 15401.9 µs | Rust math @e329e2b8 — 3114.0 µs | 4.95x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Nested fractions and radicals, depth five | Rust base @2d59d6ae — 630.8 µs | Rust math @e329e2b8 — 161.0 µs | 3.92x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 12×12 matrix | Rust base @2d59d6ae — 1230.0 µs | Rust math @e329e2b8 — 269.3 µs | 4.57x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 24 aligned rows | Rust base @2d59d6ae — 1233.3 µs | Rust math @e329e2b8 — 310.9 µs | 3.97x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Labeled arrows and accents | Rust base @2d59d6ae — 580.1 µs | Rust math @e329e2b8 — 142.0 µs | 4.08x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | CJK, already parsed font | Rust base @2d59d6ae — 580.6 µs | Rust math @e329e2b8 — 15.7 µs | 36.94x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | CJK, retained uploaded bytes | Rust base @2d59d6ae — 1684.4 µs | Rust math @e329e2b8 — 16.2 µs | 104.14x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions, repeated 48 px/em raster | Rust base @2d59d6ae — 71877.0 µs | Rust math @e329e2b8 — 8018.1 µs | 8.96x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | 154 expressions, changing raster sizes near 48 px/em | Rust base @2d59d6ae — 70156.3 µs | Rust math @e329e2b8 — 34356.6 µs | 2.04x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Five complex formulas, changing sizes near 32 px/em | Rust base @2d59d6ae — 11147.5 µs | Rust math @e329e2b8 — 7632.1 µs | 1.46x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — native library | Five complex formulas at 200 px/em | Rust base @2d59d6ae — 70446.9 µs | Rust math @e329e2b8 — 26911.1 µs | 2.62x | 7/7 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Script boxes, PDF | Rust base @2d59d6ae — 35.356 ms | Rust math @e329e2b8 — 34.163 ms | 1.03x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fractions, PDF | Rust base @2d59d6ae — 44.592 ms | Rust math @e329e2b8 — 42.404 ms | 1.05x | 15/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fences, PDF | Rust base @2d59d6ae — 46.552 ms | Rust math @e329e2b8 — 43.441 ms | 1.07x | 19/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Plain math, PDF | Rust base @2d59d6ae — 21.248 ms | Rust math @e329e2b8 — 20.807 ms | 1.02x | 14/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Script boxes, DVI | Rust base @2d59d6ae — 26.673 ms | Rust math @e329e2b8 — 23.510 ms | 1.13x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fractions, DVI | Rust base @2d59d6ae — 29.310 ms | Rust math @e329e2b8 — 27.222 ms | 1.08x | 19/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Fences, DVI | Rust base @2d59d6ae — 29.632 ms | Rust math @e329e2b8 — 26.179 ms | 1.13x | 20/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Plain math, DVI | Rust base @2d59d6ae — 15.166 ms | Rust math @e329e2b8 — 14.622 ms | 1.04x | 16/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Small example, SVG | Rust base @2d59d6ae — 3.719 ms | Rust math @e329e2b8 — 3.745 ms | 0.99x | 8/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Small example, MathML | Rust base @2d59d6ae — 4.132 ms | Rust math @e329e2b8 — 4.269 ms | 0.97x | 16/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, SVG | Rust base @2d59d6ae — 6.774 ms | Rust math @e329e2b8 — 4.536 ms | 1.49x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, MathML | Rust base @2d59d6ae — 5.056 ms | Rust math @e329e2b8 — 3.185 ms | 1.59x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Matrix, PNG | Rust base @2d59d6ae — 23.044 ms | Rust math @e329e2b8 — 18.188 ms | 1.27x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | Aligned rows, SVG | Rust base @2d59d6ae — 4.859 ms | Rust math @e329e2b8 — 3.270 ms | 1.49x | 21/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — CLI | 64-paragraph article, PDF | Rust base @2d59d6ae — 10.543 ms | Rust math @e329e2b8 — 8.530 ms | 1.24x | 18/21 | [Math report](PERFORMANCE.md#native-math-rendering-and-source-tex-math-lists-on-2026-12-25) |
| Math rendering — WASM | WASM changing strings | Rust base @2d59d6ae — 152.765 µs | Rust math @e329e2b8 — 34.786 µs | 4.39x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM changing matrix | Rust base @2d59d6ae — 2370.135 µs | Rust math @e329e2b8 — 502.910 µs | 4.71x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM changing strings with 12 macros | Rust base @2d59d6ae — 313.874 µs | Rust math @e329e2b8 — 52.172 µs | 6.02x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM exact string repeats | Rust base @2d59d6ae — 127.714 µs | Rust math @e329e2b8 — 0.548 µs | 233.06x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM SVG, MathML and source maps | Rust base @2d59d6ae — 148.128 µs | Rust math @e329e2b8 — 50.928 µs | 2.91x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM RGBA and source maps at 16 px/em | Rust base @2d59d6ae — 520.148 µs | Rust math @e329e2b8 — 125.570 µs | 4.14x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Math rendering — WASM | WASM supplied CJK font and source map | Rust base @2d59d6ae — 1836.523 µs | Rust math @e329e2b8 — 57.698 µs | 31.83x | 9/9 | [WASM math report](PERFORMANCE.md#webassembly-rendering) |
| Frontends — native startup | Native preamble restore with changing clock | Rust base @2d59d6ae — 67.00 ms | Rust frontends @6dba534d — 33.78 ms | 1.97x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, fixed clock | Rust base @2d59d6ae — 16.75 ms | Rust frontends @6dba534d — 16.23 ms | 0.98x | 3/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, new second | Rust base @2d59d6ae — 116.82 ms | Rust frontends @6dba534d — 22.60 ms | 4.94x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, new minute | Rust base @2d59d6ae — 102.47 ms | Rust frontends @6dba534d — 26.31 ms | 3.84x | 8/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, reruns | Rust base @2d59d6ae — 147.94 ms | Rust frontends @6dba534d — 39.93 ms | 3.71x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, DVI | Rust base @2d59d6ae — 99.06 ms | Rust frontends @6dba534d — 17.04 ms | 5.92x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, near start, new second | Rust base @2d59d6ae — 343.25 ms | Rust frontends @6dba534d — 244.98 ms | 1.41x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, middle, new second | Rust base @2d59d6ae — 345.24 ms | Rust frontends @6dba534d — 143.36 ms | 2.41x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end, new second | Rust base @2d59d6ae — 362.42 ms | Rust frontends @6dba534d — 34.80 ms | 10.20x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | 34 pages, end edit with reruns | Rust base @2d59d6ae — 641.93 ms | Rust frontends @6dba534d — 46.19 ms | 13.90x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | One page, clock read | Rust base @2d59d6ae — 108.47 ms | Rust frontends @6dba534d — 64.01 ms | 1.71x | 9/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Node retained jobs | Preamble edit, new second | Rust base @2d59d6ae — 105.34 ms | Rust frontends @6dba534d — 107.59 ms | 0.96x | 3/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, fixed clock | Rust base @2d59d6ae — 19.30 ms | Rust frontends @6dba534d — 16.90 ms | 1.04x | 5/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, new second | Rust base @2d59d6ae — 107.80 ms | Rust frontends @6dba534d — 23.40 ms | 4.57x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium one page, new minute | Rust base @2d59d6ae — 106.10 ms | Rust frontends @6dba534d — 27.80 ms | 4.47x | 6/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Chromium retained jobs | Chromium 34 pages, end, new second | Rust base @2d59d6ae — 375.90 ms | Rust frontends @6dba534d — 35.70 ms | 10.37x | 7/7 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | paper (1.37 kB) | Rust base @2d59d6ae — 0.0904 ms | Rust frontends @6dba534d — 0.0794 ms | 1.13x | 9/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | amsldoc (107 kB) | Rust base @2d59d6ae — 0.4348 ms | Rust frontends @6dba534d — 0.2502 ms | 1.74x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | usrguide (69 kB) | Rust base @2d59d6ae — 0.4207 ms | Rust frontends @6dba534d — 0.3191 ms | 1.35x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | thermal (5.95 kB) | Rust base @2d59d6ae — 0.0355 ms | Rust frontends @6dba534d — 0.0166 ms | 2.20x | 13/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | prose (455 kB) | Rust base @2d59d6ae — 1.2834 ms | Rust frontends @6dba534d — 0.9623 ms | 1.36x | 11/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — diagnostics only | labels (316 kB) | Rust base @2d59d6ae — 1.9448 ms | Rust frontends @6dba534d — 0.6926 ms | 2.83x | 12/13 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh import + first analysis, small | Rust base @2d59d6ae — 55.25 ms | Rust frontends @6dba534d — 54.91 ms | 1.03x | 6/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh import + first analysis, full | Rust base @2d59d6ae — 78.92 ms | Rust frontends @6dba534d — 86.04 ms | 0.90x | 1/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium loopback small | Rust base @2d59d6ae — 39.20 ms | Rust frontends @6dba534d — 35.00 ms | 1.23x | 7/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium loopback full | Rust base @2d59d6ae — 71.10 ms | Rust frontends @6dba534d — 68.60 ms | 1.02x | 5/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Node fresh full, 25-pair repeat | Rust base @2d59d6ae — 77.40 ms | Rust frontends @6dba534d — 78.21 ms | 1.02x | 15/25 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium paced 20 Mbit/s small | Rust base @2d59d6ae — 151.80 ms | Rust frontends @6dba534d — 148.30 ms | 1.01x | 5/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — cold startup | Chromium paced 20 Mbit/s full | Rust base @2d59d6ae — 1281.90 ms | Rust frontends @6dba534d — 1277.60 ms | 1.00x | 6/9 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench 400 includes, reference scan | Original Workbench @2d59d6ae — 195.20 ms | Workbench @bb87f6b3 — 71.80 ms | 2.64x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench references, 400 files | Original Workbench @2d59d6ae — 586.10 ms | Workbench @bb87f6b3 — 185.40 ms | 3.09x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench keystroke to paint, 94 KiB | Original Workbench @2d59d6ae — 20.20 ms | Workbench @bb87f6b3 — 4.10 ms | 5.02x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench diagnostics during PDF build | Original Workbench @2d59d6ae — 284.90 ms | Workbench @bb87f6b3 — 20.20 ms | 14.10x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench open 434 KiB | Original Workbench @2d59d6ae — 109.30 ms | Workbench @bb87f6b3 — 103.70 ms | 1.04x | 3/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench folder reads | Original Workbench @2d59d6ae — 313.50 ms | Workbench @bb87f6b3 — 105.80 ms | 2.96x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench 1,025-file tab switch | Original Workbench @2d59d6ae — 27.40 ms | Workbench @bb87f6b3 — 5.80 ms | 4.83x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |
| Frontends — Workbench | Workbench full-page build state | Original Workbench @2d59d6ae — 285.00 ms | Workbench @bb87f6b3 — 235.20 ms | 1.20x | 5/5 | [Frontend report](PERFORMANCE.md#retained-source-jobs-with-a-changing-clock-on-2026-12-25) |

Refresh with `blood run latech.scripts.benchmarks.main -- --update`. Verify with `blood run latech.scripts.benchmarks.main -- --check`.
<!-- benchmarks-all:end -->

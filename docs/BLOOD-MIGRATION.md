# Blood migration

The compiler, renderer, language server, browser modules and verification
tools run in Blood. The [project tracker](../README.md#project-progress)
lists the verified milestones and current totals. The last Rust revision
(`3f0caf69`) remains in Git history as a behavioral reference.

## Current verified progress

The [port milestones](#port-milestones) cover representative inputs.
Broader compatibility and performance remain open, including differences
in TeX execution, layout, fonts, PDF rendering and Fast Math. Linux and
Windows have [native release evidence](RELEASES.md#platform-verification-status).
Native macOS verification remains open.

- **Linux [conformance](CONFORMANCE.md#fetch-the-upstream-corpus).** With
  fresh formats, the strict run at `4f0faa3f` passed all 140 pinned l3kernel
  cases, including 92 expected diagnostic exits. Normalized transcripts
  matched live pdfTeX byte for byte in all 140 cases, both plain TeX cases
  (`351150fe`) and all three passes of [seven LaTeX2e tools cases](CONFORMANCE.md#running-the-format-suites-in-blood)
  (`e6eb217b`).
- **PDF output.** Latech captured the full stock `pdflatex.ini` format as
  `glyph.ltf`. Replaying it on [hello.tex](../examples/hello.tex) produced a
  one-page, 16,527-byte PDF with embedded CMR10.
  The [saved-format matrix](DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes)
  with the `bb2646ee` release CLI and `cc88bb9d` verifier exited 0 in strict
  mode. All 135 valid cases passed (193 pages), both expected rejections
  held and none were skipped. Of 131 reference checks, 127 matched every
  comparison, three matched with existing exceptions and one confirmed a
  rejection. At 72 dpi, 181 of 186 pages matched in RGB. All nine gallery
  pages matched at both 72 and 144 dpi.
- **[Blood CLI benchmarks](../README.md#verified-benchmarks).** pdfLaTeX
  finished first in all 24 one-pass pairs at `ec91cc55`. The median paired
  ratios of pdfLaTeX time to Blood time were 0.297x for `hello.tex` and
  0.275x for `article.tex`. Both inputs matched in grayscale at 72 and 144 dpi.

## Toolchain and skill

- Compiler: Blood `v0.0.23` installed at `/root/.blood/bin/blood`, linked as
  `/usr/local/bin/blood`; Clang/LLD 21.1.8 installed for native and WASM links.
- Skill: [.agents/skills/blood/SKILL.md](../.agents/skills/blood/SKILL.md), with
  references and standard signatures beside it. Also read
  `/root/blood/docs/guide/*.md` and package READMEs under `/root/blood/pkg/`
  before writing a new subsystem.
- Commands: `blood check`, `blood test`, `blood lint`, `blood build`.
- Resolve packages and standard library APIs with `blood map` and
  `blood show`; do not copy inventories into documentation.

## Root layout

The root `workspace.blood` lists the in-place packages. Rust file paths are
mirrored with `.blood` extensions under each package's `src/` directory (for
example `crates/latech-core/src/tex/boxes.rs` becomes
`crates/latech-core/src/tex/boxes.blood`), using namespaces rooted at
`latech.*`. Shared package manifests live at `crates/<package>/package.blood`.

| Blood package | Replaces | Notes |
| --- | --- | --- |
| `crates/latech-json` | Rust `latech-json` | Bounded JSON codec; prefer `std.json` where semantics match |
| `crates/latech-lsp-wire` | Rust `latech-lsp-wire` | Framing, lifecycle and transport |
| `crates/latech-core` | Rust `latech-core` | Source model, parser/linter, TeX execution, fonts, layout, math, PDF input, BibTeX/BibLaTeX |
| `crates/latech-pdf` | Rust `latech-pdf` | Native PDF serialization, graphics and dvips/pdfmark transport |
| `crates/latech-host` | Rust `latech-host` | Filesystem/provider, TeX Live discovery and publication |
| `crates/latech-cli` | Rust `latech-cli` | Native CLI |
| `crates/latech-lsp` | Rust `latech-lsp` | Framed language server |
| `crates/latech-wasm` | Rust `latech-wasm` | WebAssembly bridge and browser engine |
| `crates/latech-alloc-observer` | Rust `latech-alloc-observer` | Allocation diagnostics or Blood equivalent |
| `packages/latech-fast-math` | TypeScript Fast Math | Blood parser and renderer with an npm/WASM adapter |
| `packages/latech-fast-math/bench` | Benchmark and differential controls | Separate Blood module for corpus generation, trial order, calibration and statistics. Excluded from npm packages. |
| `packages/latech-math` | Browser document library | Blood request handling, analysis, rendering and WASM exports with an npm adapter |
| `packages/latech-workbench` | Workbench TS/JS/CSS/HTML | Blood handles project transitions, request scheduling, bundle assembly, editor data and worker results. Browser UI and storage remain in JavaScript. |
| `scripts` | Python/PowerShell verification and benchmark tools | [Blood commands and remaining checks](BLOOD-SCRIPTS.md) |

### Browser code still in the tree

The 2026-12-27 audit at `faae5452` counted 29 tracked browser and
conformance files outside `.agents/`. The inventory includes 14 `.js`,
seven `.mjs`, three `.d.ts`, three HTML and two CSS files. All TypeScript
files are declarations. No product Rust, Python or PowerShell sources
or Cargo manifests remain.

| Paths under `packages/` unless marked otherwise | Count | Responsibility |
| --- | ---: | --- |
| `latech-fast-math/src/{index.js,index.d.ts}`, `latech-math/src/{index.js,index.d.ts,wasm.js}` | 5 | npm exports, types, module loading and buffer lifetimes |
| `latech-fast-math/demo/{index.html,playground.css,playground.js}`, `latech-math/demo/index.html` | 4 | Examples, styles and controls |
| `latech-workbench/{app.js,index.html,styles.css}`, `latech-workbench/ui/{editor,icons,panels,project,source-bundle}.js` | 8 | DOM, editor events, file access and IndexedDB |
| `latech-workbench/engine/{client.d.ts,client.js,source-request.js,worker.js}` | 4 | Workers, promises, structured cloning and transfers |
| `latech-fast-math/bench/{benchmark,browser,controller,differential,features}.mjs`, `latech-fast-math/bench/measure.js` | 6 | npm calls, browser layout, timings and differential checks |
| `latech-math/test/parity.mjs`, repository root `conformance/check-wasm.mjs` | 2 | Public API and native/WASM comparisons |

Some JavaScript runs from other file types or generated pages. The math demo
includes an inline module. Fast Math's `benchmark.mjs` passes a startup script to
`node --eval` and `browser.mjs` embeds scripts in an offline HTML page.
`features.mjs` and `measure.js` normalize MathML for comparison. The Blood
[package checker](../scripts/src/package_probe.blood) writes two embedded
npm consumer probes to temporary `check.mjs` files. Generated files are
excluded from the count.

The npm bindings pass requests into Blood's WASM modules and handle
JavaScript callbacks, retained buffers and worker transfers. There is no
second TeX, PDF or Fast Math engine in these files. One C shim,
[`storage.c`](../crates/latech-wasm/src/storage.c), stores a WASM instance
handle and exposes a byte address for the v1 ABI. That ABI supplies no
context parameter. Calls such as `latech_input_begin`, `latech_input_ptr`
and `latech_execute` must reach the same Blood-owned buffers. Blood 0.0.23
provides `std.hot` boxes but no user-defined mutable global or thread-local
slot for the handle. A Blood slice can cross an FFI boundary as `@ptr`,
but the language cannot return a slice from an export or expose its raw
address directly. The shim uses a per-instance static on single-threaded
WASM, a C11 thread-local slot on native targets, and `uintptr_t` for the
pointer width. Seven `latech_*_ptr` exports cover the request, JSON response,
binary output, font and source uploads, and packed analysis words and nodes.
All allocations and request handling stay in Blood. Replacing the shim would
require a way to retain the handle and return byte addresses, or a new ABI
with explicit handles and caller-owned buffers.

[Workbench](../packages/latech-workbench/BLOOD.md#browser-and-verification-hosts)
plans file and tab edits, request cancellation, saved bundle contents and
compilation inputs in Blood. At `faae5452`, `engine/worker.js` and `app.js`
still checked `L0011` themselves. Blood now decides when to check labels in
included files and which warnings to show. Chromium and Firefox verified the
browser bindings with real WASM modules, including format capture and reuse. The
[Fast Math benchmark](../packages/latech-fast-math/bench/src/lib.blood)
uses a separate Blood module for corpus generation, calibration, trial
order and statistics. The Node and browser adapters time actual npm calls
and browser layout. The controller runs outside the timed interval.

Both npm package consumers and the 23 default
[Node checks](BLOOD-SCRIPTS.md#web-build-and-package-checks) passed, including
PDF and DVI output from retained formats. The three bridge checks are a
subset of those 23. Three standalone renderer checks and one optional
large-format upload bring the total to 27 distinct checks.

The npm adapter uses JSON dispatch. The five WASM checks in
[check-wasm.mjs](../conformance/check-wasm.mjs) also require two direct
exports from the full engine. The editor check reads
`latech_execute_analysis_v3` rows and compares the syntax tree, tokens,
diagnostics and symbols with JSON after Unicode edits, including name
reuse and a stale name cache. The PDF check calls
`latech_execute_source_job_v1` with a captured format and compares PDF
bytes and expanded message tables with the bridge, including macro notes
and UTF-16 ranges. These checks run independently of the optional legacy
exports. Failed articles retain their staged journal in the error source
map. Failed source jobs withhold generated files.

On Linux, all five WASM checks and seven LSP checks passed with the rebuilt
engine and the native release binaries from `2825ac8a`. The article PDFs
matched byte for byte. Removing either packed export from a local copy or
redirecting it to a legacy entry point failed the corresponding check in
all four trials. These checks cover the fixtures. Milestone 7 remains open.

The [web commands](WEB.md) and their
[cross-platform checks](CONFORMANCE.md#cross-platform-regression-checks)
now run directly in Blood.

## Reuse before porting

Blood ships engines that overlap Latech code. Evaluate and use them when output
and limits match, with parity tests; keep the original algorithm only where
compatibility requires it:

- `std.json`, `std.compress.deflate`/`gzip`, `std.crypto.md5` (compatibility
  only), `std.bytes`, `std.sys`, `std.test`, `pkg/verify`
- `pkg/pdf` for PDF inspection/splitting/merging and `pkg/image` for PNG/JPEG
- `pkg/math.tex`, `pkg/math`, `pkg/color` for math/font metrics where equivalent
- `pkg/ui` / `pkg/ui.web` for Workbench and browser rendering
- `pkg/regex`, `pkg/syntax`, `pkg/binfmt`, `pkg/zip`, `pkg/tar` for tooling

## Verification and parity

The Rust archive `/root/latech-rust-reference` remains a reference, not a
runtime dependency. Blood packages must not shell out to Rust, TeX engines or
other external engines to compile documents. Use the archived fixtures,
conformance JSON and expected outputs for parity tests. Every ported unit
reports its `blood check`, focused tests, `blood lint` and build evidence.

## Port milestones

1. **Verified** — Root Blood workspace and complete Rust removal.
2. **Verified** — JSON, LSP wire and protocol packages.
   `latech-json` and `latech-lsp-wire` pass 46 native tests and the framed
   LSP protocol/transport slices pass framed initialize/shutdown/exit sessions
   with cancellation, backpressure and UTF-16 ranges.
3. **Verified** — Core source model, parser, linter and editor analysis.
   The core native suite covers source maps, lexer/syntax recovery, packages,
   symbols, citations, lints, incremental snapshots, stream memoization and
   direct executed-content decoding, and browser analysis matches the v1
   analyzer on all 400 comparisons across 200 tracked `.tex` files (132,825
   bytes) with matching diagnostics, tokens, nodes and symbols.
4. **Verified** — TeX execution, layout, fonts, PDF and math. The
   [document matrix](DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes)
   covers 135 successful cases and two expected rejections. The
   [gallery checks](BLOOD-SCRIPTS.md#gallery-reference-verification)
   compare full documents against their references.
5. **Verified** — CLI, host, LSP, WASM and browser APIs. The
   [native release checks](RELEASES.md#platform-verification-status)
   include real CLI and framed editor sessions. The
   [package checks](BLOOD-SCRIPTS.md#web-build-and-package-checks) cover
   virtual projects, retained formats and PDF and DVI output in browsers.
6. **Verified** — [Blood verification and benchmark commands](BLOOD-SCRIPTS.md)
   and the documented [cross-platform checks](CONFORMANCE.md#cross-platform-regression-checks)
   replace the Python, PowerShell and Node launchers. Browser bindings and
   JavaScript assertions still exercise the public npm APIs.
7. **Open** — Match the full compatibility and performance baseline. Track
   remaining [Fast Math differences](BLOOD-SCRIPTS.md#fast-math-comparison)
   separately from the port. Continue reviewing the
   [browser bindings and ABI storage shim](#browser-code-still-in-the-tree)
   for code that can move to Blood as its WebAssembly support develops.

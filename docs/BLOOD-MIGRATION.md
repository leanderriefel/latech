# Blood migration

> Status: **in progress, 2026-12-26.** Blood is the implementation language.
> The Rust sources were removed from `main` in place; only Blood packages live
> under the root workspace. The last Rust revision is preserved in Git history
> (`3f0caf69`) and in the machine-local archive `/root/latech-rust-reference`
> solely as a behavioral reference for porting and parity tests.

## Current verified progress

**Milestone 4 remains open.** The [project tracker](../README.md#project-progress)
counts 3 of 7 migration milestones and 71 of 101 overall. The saved-format
[document matrix](DOCUMENT-MATRIX.md#full-replay-after-scaled-font-fixes) and
[gallery](BLOOD-SCRIPTS.md#gallery-reference-verification) pass on the
documented inputs, but full LaTeX and PDF compatibility still requires
remaining TeX, math/layout, font and PDF features beyond that bounded matrix.
The port also needs verification on Windows and macOS and replacements for
the [remaining Python tools](BLOOD-SCRIPTS.md#checks-still-in-transition).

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
| `packages/latech-fast-math` | TypeScript Fast Math | Blood package; keep only the thin unavoidable npm/WASM bootstrap in JS |
| `packages/latech-workbench` | Workbench TS/JS/CSS/HTML | Evaluate `pkg/ui.web` and Blood browser packages |
| `scripts` | Python/PowerShell verification and benchmark tools | [Blood commands and remaining checks](BLOOD-SCRIPTS.md) |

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

1. Root Blood workspace and complete Rust removal — verified.
2. JSON, LSP wire and protocol packages ported with parity tests — verified:
   `latech-json` and `latech-lsp-wire` pass 46 native tests and the framed
   LSP protocol/transport slices pass framed initialize/shutdown/exit sessions
   with cancellation, backpressure and UTF-16 ranges.
3. Core source model, parser, linter and editor analysis in Blood — verified:
   the core native suite covers source maps, lexer/syntax recovery, packages,
   symbols, citations, lints, incremental snapshots, stream memoization and
   direct executed-content decoding, and browser analysis matches the v1
   analyzer on all 400 comparisons across 200 tracked `.tex` files (132,825
   bytes) with matching diagnostics, tokens, nodes and symbols.
4. TeX execution, layout, fonts, PDF and math in Blood.
5. CLI, host, LSP, WASM and browser APIs in Blood.
6. Verification, conformance, benchmark tooling and docs in Blood.
7. Blood builds match the verified Rust compatibility/performance baseline and
   all legacy Rust/JS/Python implementation code is removed.

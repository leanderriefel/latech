# Latech working notes

## Resuming work

Start with the [standing instructions](../AGENTS.md#standing-project-preferences)
and the [public tracker](../README.md#project-progress). Compare the published
revision with the active checkout and any pending integration work. Assign
parallel owners for independent compiler, editor, web, verification and
performance tasks. Keep the end-to-end result and blockers visible as the
work progresses.

Keep the local handoff under `target/source-integration-ledger/` in the
integration checkout when available. Its `active-frontier.json` points to
release evidence. Each verified batch records its public revision, binary
and output hashes, manual comparisons and remaining work. Recheck evidence
before relying on it, especially after changing a format or a driver.

## Local workflow

Start from the current `main` revision and the root [Blood workspace](../workspace.blood).
Use Blood 0.0.23 for `blood check`, `blood lint`, `blood test` and
`blood build`. Give parallel workers disjoint paths. Verify each batch
against its actual source revision before integrating it. The
[release record](RELEASES.md#platform-verification-status) identifies
the revisions and hashes of the verified native artifacts.

Keep large conformance, rendering and benchmark jobs local. Use installed
TeX files as explicit inputs and external engines only for comparison.
Record the compiler, inputs, output hashes and compatibility class.
Distinguish format capture, ordinary execution, edits and
[finished PDF reuse](SOURCE-PDF.md#reuse-finished-builds) in timing reports.
Preserve user inputs under `output/`. Store temporary fixtures, rendered
comparisons and process ownership logs under `target/`.

## Historical Rust verification

| Ref | Evidence |
| --- | --- |
| `codex/native-font-tree-verified` | Native CFF PDF embedding, browser font handles, and explicit TeX Live tree lookup |
| `codex/native-workspace-verified` | Eight local Rust packages, classic byte tokenization, e-TeX font queries, and native framed LSP |
| `codex/native-formats-verified` | Native format save and restore, explicit space and display-mode fixes, and a two-page German source PDF |
| `codex/source-resources-verified` | Explicit dvips font maps, two pinned upstream LaTeX2e passes, and shared native and WASM math dimensions |

Use the installed-kernel article with amsmath and exact PDF/AUX comparisons for
saved-format performance. Its saved-format and raw editor measurements are in
[performance](PERFORMANCE.md). The full German exercise renders with explicit
font and Unicode bindings. With the installed German patterns and physical
byte inputs enabled, its two pages match the reference's 3,107 ordered glyphs
and exact AUX bytes.

## Browser tracks

- [Workbench](WEB.md) uses the shared Blood engine compiled to WebAssembly.
  Separate workers handle source checks and compilation. Include dependencies
  and font data in the virtual project and use formats from the same revision.
- The standalone [Fast Math package](../packages/latech-fast-math/README.md)
  renders a documented TeX subset as MathML.
  Measure cold startup and equivalent warm rendering against a pinned KaTeX
  reference. Keep output and workload scope in every reported ratio.
- The local launcher serves both apps on loopback. Track owned preview PIDs and
  stop the process trees after manual browser verification.

## Publication

The public repository is [leanderriefel/latech](https://github.com/leanderriefel/latech).
Publish verified batches directly to `main`. Keep the local evidence and
internal checkpoint history outside the public tree. The pstack import and
its pinned provenance are documented in [pstack](pstack.md).

The standard `report` class now passes a real two-pass table-of-contents
workload with native leader glue. A standard two-sided `book` also matches
its two-pass DVI geometry, AUX, TOC, and raw text extraction. Kernel-backed
editor diagnostics and explicit PDF compilation share one configured source
profile. Keep replaying real documents in the native CLI, LSP, and browser
before publication.

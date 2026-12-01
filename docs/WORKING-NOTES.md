# Latech working notes

## Local workflow

Use the pinned Rust toolchain and local workspace crates. Keep large
conformance, PDF rendering, and benchmark jobs local. Use the user's installed
TeX distribution as a reference and an explicit source-data provider. Record
the exact compiler, inputs, and outputs for each comparison. Keep the
compatibility class of each result in the report.

The main checkout has an unborn HEAD. Verified snapshots live on local
`codex/*-verified` refs. Use isolated managed worktrees for implementation and
leave the main index alone. Preserve the user inputs under `output/`. Store
temporary fixtures, rendered comparisons, and process ownership logs under
`target/`.

## Verified anchors

| Ref | Evidence |
| --- | --- |
| `codex/native-font-tree-verified` | Native CFF PDF embedding, browser font handles, and explicit TeX Live tree lookup |
| `codex/native-workspace-verified` | Eight local Rust packages, classic byte tokenization, e-TeX font queries, and native framed LSP |
| `codex/native-formats-verified` | Native format save and restore, explicit space and display-mode fixes, and a two-page German source PDF |

Use the installed-kernel article with amsmath and exact PDF/AUX comparisons for
saved-format performance. Its saved-format and raw editor measurements are in
[performance](PERFORMANCE.md). The full German exercise renders with explicit
font and Unicode bindings. German-pattern initialization reaches a legacy
8-bit input file that still requires physical byte support at the host boundary.

## Browser tracks

- The document workbench uses the Rust-backed browser package for analysis and
  compilation. Its worker owns interpreter state and passes results to the UI.
  The source-format browser path takes explicit virtual files and font data.
- The standalone fast math package renders a documented TeX subset as MathML.
  Measure cold startup and equivalent warm rendering against a pinned KaTeX
  reference. Keep output and workload scope in every reported ratio.
- The local launcher serves both apps on loopback. Track owned preview PIDs and
  stop the process trees after manual browser verification.

## Publication

The public repository is [leanderriefel/latech](https://github.com/leanderriefel/latech).
Publish verified batches directly to `main`. Keep the local evidence and
internal checkpoint history outside the public tree. The pstack import and
its pinned provenance are documented in [pstack](pstack.md).

The next compiler and editor checks are real legacy-encoded inputs and saved
format replay, standard-class dotted leaders on a second table-of-contents
pass, and opt-in kernel-backed editor diagnostics. Continue using independent
worktrees for these paths and replay the integrated artifacts before moving
the verified refs.

# Project instructions

## Active language migration: Blood

- The implementation language is **Blood** (`https://github.com/anomalyco/blood`).
  The project is being ported in place: root `workspace.blood` is the workspace
  and Blood packages live under `crates/*` where Rust lived. Rust sources were
  removed from `main` and are preserved in Git history (`3f0caf69`) and
  `/root/latech-rust-reference` only as a porting reference. Do not add Rust.
- Read and follow [.agents/skills/blood/SKILL.md](.agents/skills/blood/SKILL.md),
  its references, and `/root/blood/docs` plus relevant `/root/blood/pkg/`
  READMEs. Prefer Blood standard-library and package engines over reimplementing
  them; verify behavior against the archived Rust baseline.
- Use `blood check`, `blood test`, `blood lint` and `blood build` for
  verification. Toolchain: `/root/.blood/bin/blood` (v0.0.23, also linked at
  `/usr/local/bin/blood`), Clang/LLD 21.
- For this migration use **GPT-6.3 Astra (xhigh)** workers for coding,
  verification and review until the owner changes the instruction. Keep
  disjoint file ownership between workers and integrate only verified results.
- See [docs/BLOOD-MIGRATION.md](docs/BLOOD-MIGRATION.md) for layout, package map,
  reuse candidates and port milestones.

## Required pstack workflow

- Always use pstack for every task in this repository, including questions,
  read-only investigations, reviews, verification, and small edits. Before
  starting, read the [client adapter](.agents/pstack/harnesses.md) and the
  relevant project-local skill. Use [`$poteto-mode`](.agents/skills/poteto-mode/SKILL.md)
  to coordinate multi-step work.
- Require each subagent to follow pstack. Include the client adapter and the
  relevant skill paths in each assignment, including follow-up assignments.
- Verify the actual result using
  [`$principle-prove-it-works`](.agents/skills/principle-prove-it-works/SKILL.md)
  before reporting completion. See the [pstack guide](docs/pstack.md).

## Standing project preferences

Read this section on every start or resume, along with the
[working notes](docs/WORKING-NOTES.md) and the [tracker](README.md#project-progress).
Keep these instructions current when the owner changes a preference. Preserve
decisions across sessions in the repository. Keep machine-specific evidence,
private inputs, credentials and transient process details out of Git.

- Always swarm. Start independent workers early, assign disjoint areas and
  keep useful work moving in parallel through investigation, implementation,
  profiling, verification and review. Reassign available workers as new
  blockers appear. Increase parallelism while it improves throughput and
  quality. There is no fixed worker count. Coordinate shared files, builds
  and benchmarks so measurements stay meaningful and the desktop stays usable.
- Use GPT-6.3 Astra (xhigh) workers for all coding, verification, and review
  work for now; do not route work to other model providers. If availability
  blocks work, stop and report rather than substituting another provider. Use
  isolated worktrees or scratch patches as needed and retire only clean
  worktrees we own.
- Build the compiler, fonts, PDF renderer and analysis stack from scratch in
  Blood. Keep runtime dependencies within this workspace and Blood's packages.
  Document any genuinely necessary standard external exception. External TeX
  engines are local references. Never shell out to one to compile a user's
  document.
- Give compiler and editor features equal priority. Maintain the full Blood/
  WASM and browser document library and the separate low-latency Fast Math
  renderer. Aim for full compatibility, stable results, helpful diagnostics
  and minimal setup on ordinary research projects.
- Finish and manually verify user-visible milestones. Commit and push
  reviewed, coherent batches directly to public `main` regularly. Report
  the revision, checks, remaining blockers and any changed scope.
- Maintain a public gallery of complex documents with source, PDFs,
  reference comparisons and measured build times. Refresh it occasionally
  after meaningful engine or corpus changes, locally and without a timer.
  Label the measured revision, engines, machine, method and differences.
  Use the [local refresh instructions](docs/showcase/README.md#refresh-locally).
  Keep previous measurements dated until an actual refresh completes.

## Engineering

- Build a native Blood LaTeX-to-PDF engine with shared compiler/LSP source analysis.
- Keep the [project progress tracker](README.md#project-progress) current in
  every change that affects a listed milestone. Move a milestone to Verified
  after checking the actual result. Recalculate the project and overall
  percentages when the verified count or scope changes.
- Aim for full compatibility. Keep each missing feature open until it works on
  real inputs. Exercise ordinary research projects from opening the source to
  the final PDF, including bibliography, figures, references and editor feedback.
- During active development, keep multiple agents on independent profiling and
  optimization work alongside compatibility and UX. Do not schedule background
  runs. Scale parallel work to available CPU, memory and disk headroom. Avoid
  competing heavy jobs, preserve foreground responsiveness and keep portable
  fallbacks. Compare release builds with identical outputs and record limits.
  Never infer engine speedups from scanner timing or a smaller feature set.
- Target millisecond response times and 10–100× lower latency than competing
  engines on equivalent work. Measure cold setup, warm builds and edits
  separately. Profile the largest costs first. Keep hardware-specific code
  only when measurements justify it and portable output remains identical.
- Do not silently ignore unsupported compiler features. Clearly distinguish raw
  editor scanning from TeX's category-aware execution tokenizer.
- Maintain the local conformance suite requested by the user. Add meaningful
  regression tests and upstream compatibility cases; preserve upstream licenses
  and pinned revisions. Scanner success and expected rejections are not compiler
  compatibility passes. Manually verify real CLI inputs, framed LSP sessions,
  PDF extraction/rendering, and representative performance runs as well.
- Run substantial conformance, rendering and performance jobs locally. Do not
  add automatic long GitHub Actions jobs or schedules. Use GitHub Actions only
  for occasional explicitly selected checks when needed; preserve the user's
  limited free allowance.
- Keep the basic experience runnable locally. Run Blood check, lint, tests and
  relevant builds before reporting completion.
- Record PIDs for preview/development servers and stop owned process trees after
  verification. Preserve processes belonging to other active chats.
- Keep local AWS billing/proxy MCP servers disabled unless explicitly needed in
  this project's configuration; disable them again when done.

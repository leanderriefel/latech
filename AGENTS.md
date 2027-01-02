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

- Keep three Neon worker slots in addition to the Astra coordinator.
  Use Neon exclusively for every worker assignment, including
  implementation, verification, review and retries. If Neon is
  unavailable, report the blocked assignment and leave the slot open
  without falling back to another model or provider.
  Follow the [worker settings](.agents/pstack/preferences.md#worker-settings).
- The coordinator's duties are limited to filling the three Neon worker
  slots, managing project disk space, merging verified changes into `main`
  and summarizing results for the user.
  Workers implement, review, test, measure performance and document their
  changes. Each worker delivers merge-ready work with verification evidence.
- The coordinator checks free space before assigning disk-heavy jobs. When
  work finishes or before space runs low, the coordinator removes only
  confirmed disposable caches and scratch files from inactive project work.
  Preserve sources, evidence, active work and unrelated files.
- Refill each free slot immediately with independent work. Give workers
  disjoint files and isolated worktrees or scratch patches. Coordinate builds
  and benchmarks to keep comparisons reliable and the desktop responsive.
  Integrate only verified results. Retire only clean worktrees we own.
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
  after meaningful engine or corpus changes, on Boat and without a timer.
  Label the measured revision, engines, machine, method and differences.
  Use the [gallery refresh instructions](docs/showcase/README.md#refresh-locally).
  Compare first use, clean builds with warm tools, and rebuilds after a real
  edit. Also show first-use Latech against warmed references. Report losses
  and overlapping ranges as clearly as wins. Keep previous measurements
  dated until an actual refresh completes.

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
- Run all benchmarks on Boat. Share one sandbox across active benchmark
  workers. Use separate working directories and hold an exclusive
  `flock /tmp/latech-bench.lock` for each complete timed series. Keep every
  engine, control and round in a comparison on the same host. Record the
  setup and retrieve the evidence before the last worker releases the sandbox.
  If Boat is unavailable, report the blocker and keep the last dated results.
- Run substantial conformance and rendering checks locally when they are
  independent of a benchmark. Do not add automatic long GitHub Actions jobs
  or schedules. Use GitHub Actions only for occasional explicitly selected
  checks to preserve the user's limited free allowance.
- Keep the basic experience runnable locally. Run Blood check, lint, tests and
  relevant builds before reporting completion.
- Record PIDs for preview/development servers and stop owned process trees after
  verification. Preserve processes belonging to other active chats.
- Keep local AWS billing/proxy MCP servers disabled unless explicitly needed in
  this project's configuration; disable them again when done.

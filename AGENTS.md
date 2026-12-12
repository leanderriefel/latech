# Project instructions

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

## Engineering

- Build a native Rust LaTeX-to-PDF engine with shared compiler/LSP source analysis.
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
- Keep the basic experience runnable locally. Run formatting, Clippy, and relevant
  builds before reporting completion.
- For hard work, subagents may handle bounded research/exploration. Use Luna for
  exploration, not coding decisions; use more capable models for hard implementation.
- Record PIDs for preview/development servers and stop owned process trees after
  verification. Preserve processes belonging to other active chats.
- Keep local AWS billing/proxy MCP servers disabled unless explicitly needed in
  this project's configuration; disable them again when done.

# Project instructions

- Build a native Rust LaTeX-to-PDF engine with shared compiler/LSP source analysis.
- Treat maximum performance as a measured objective. Never claim an engine speedup
  from scanner benchmarks or from a reduced compatibility subset alone.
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

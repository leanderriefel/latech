# Native source bootstrap

`latech-kernel.ltx` and `article.cls` are independently authored for Latech.
They contain executable TeX definitions rather than a Rust parser's list of
discarded LaTeX declarations. They are not copies of upstream `latex.ltx` or
the standard `article.cls`, and do not promise their complete behavior.

The immutable bootstrap is embedded with `include_str!`. A host-supplied
`article.cls` takes precedence over the embedded fallback. Other `.cls` and `.sty`
resources require explicit host/virtual-project sources. Bootstrap and fallback
source maps use `latech:` paths; their imports resolve from the project root.

Rust supplies low-level resource/option services and the native article renderer.
The source defines public wrappers and ordinary helpers such as `\@ifundefined`
and space-skipping `\@ifnextchar`. See [coverage](../../docs/KERNEL.md).

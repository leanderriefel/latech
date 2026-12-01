% Example custom class; works with Latech and with upstream LaTeX.
\NeedsTeXFormat{LaTeX2e}
\ProvidesClass{research}[2026/10/12 v0.1 Research article]
\newif\ifresearchcompact
\DeclareOption{compact}{\researchcompacttrue}
\DeclareOption*{\PassOptionsToClass{\CurrentOption}{article}}
\ProcessOptions\relax
\LoadClass{article}
\AtEndOfClass{\newcommand{\classstatus}{Research class loaded}}
\AtBeginDocument{\ifresearchcompact\small\fi}
\endinput

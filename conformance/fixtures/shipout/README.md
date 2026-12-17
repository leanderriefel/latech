# Independent source-page positions

`layout.tex` is native project test input. The expected coordinates were captured
from reference pdfTeX 1.40.29 in extended TeX DVI mode on 15 October 2026, then
checked by `crates/latech-core/tests/shipout.rs` against the native engine.

```powershell
pdftex -ini -etex -no-shell-escape -interaction=nonstopmode -halt-on-error -output-directory=target/reference-layout conformance/fixtures/shipout/layout.tex
dvitype -output-level=4 target/reference-layout/layout.dvi
```

Positions in the expected JSON/TSV are integral scaled points, relative to the
first `origin` special. DVI rules use their top-left positions, rather than their
bottom reference position. This removes only the driver page origin; shifts,
kerns, running dimensions and cumulative glue settings remain observable.
The input exercises raised/lowered nested boxes, horizontal/vertical stretch,
rules, specials, dimensions and traversal order without requiring external fonts.

## Reference FitR destinations

`fitr.tex` exercises named `/FitR` destinations with explicit, partially
specified and running rule dimensions in horizontal and vertical lists.
`fitr.expected.tsv` records the four rectangle coordinates for each destination
in default user space, captured from pdfTeX 1.40.28 (TeX Live 2025/Debian):

```powershell
pdftex -interaction=nonstopmode -halt-on-error fitr.tex
```

The values are sorted by destination name and rounded to three decimal places.
`crates/latech-pdf/tests/tex_graphics.rs` renders the same source with Latech
and checks destination-page ownership and these PDF coordinates.

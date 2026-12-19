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

## Reference numeric destinations

`numeric.tex` exercises `\pdfdest num` in a namespace separate from named
destinations (including names `1` and `num1`), XYZ and FitR numeric views,
numeric and named link actions, numeric bookmarks and a numeric catalog opening
action. `numeric.expected.tsv` records the destination records, link, bookmark
and open-action targets captured from pdfTeX 1.40.28 (TeX Live 2025/Debian):

```powershell
pdftex -interaction=nonstopmode -halt-on-error numeric.tex
```

The fixture sets `\pdfcompresslevel=0` and `\pdfobjcompresslevel=0` so the
numeric destination arrays, `/Names` tree, link actions, outline actions and
catalog `/OpenAction` are directly inspectable. `crates/latech-pdf/tests/pdf_numeric_destinations.rs`
renders the same source with Latech and checks those references and destination
coordinates against the reference values.

## Reference duplicate-destination suppression

`suppress_dup_dest.tex` defines duplicate named and numeric destinations with
default warnings, `\pdfsuppresswarningdupdest=1` suppression, and restored
warnings after resetting it to 0. Its final page links to the surviving named
and numeric destinations. `suppress_dup_dest.expected.tsv` records the
destination records and link targets captured from pdfTeX 1.40.28 (TeX Live
2025/Debian):

```powershell
pdftex -interaction=nonstopmode -halt-on-error suppress_dup_dest.tex
```

`crates/latech-pdf/tests/pdf_numeric_destinations.rs` renders the same source
with Latech and checks the two expected warnings, the destination records and
the link targets against the reference values.

## Reference transformed link rectangles

`transformed_links.tex` exercises `\pdfsetmatrix` link rectangles under
translation, uniform scaling, rotation, reflection, shear, composition and
`\pdflinkmargin`. It also checks that `\pdfliteral` matrix and `q`/`Q`
operators do not change PDF annotation rectangles, matching pdfTeX.
`transformed_links.expected.tsv` records each link page and `/Rect` values
captured from pdfTeX 1.40.28 (TeX Live 2025/Debian):

```powershell
pdftex -interaction=nonstopmode -halt-on-error transformed_links.tex
```

`crates/latech-pdf/tests/pdf_transformed_links.rs` renders the same source
with Latech and checks the link annotations against these reference rectangles.

## Reference transformed destinations

`transformed_destinations.tex` exercises `\pdfdest` inside `\pdfsetmatrix`
for XYZ, Fit, FitB, FitH, FitV, FitBH, FitBV and FitR views, including explicit
and running FitR dimensions, nested saves, translations, rotations, reflections,
shears, and raw `\pdfliteral` matrix or `q`/`Q` operators that must not affect
destinations.
`transformed_destinations.expected.tsv` records the destination page, view and
coordinates captured from pdfTeX 1.40.28 (TeX Live 2025/Debian):

```powershell
pdftex -interaction=nonstopmode -halt-on-error transformed_destinations.tex
```

`transformed_destination_margins.tex` compares positive `\pdfdestmargin`
behavior for untransformed point views and transformed point and FitR views.
`transformed_destination_margins.expected.tsv` records the corresponding PDF
coordinates from the same reference:

```powershell
pdftex -interaction=nonstopmode -halt-on-error transformed_destination_margins.tex
```

Both fixtures use a single page so reference pdfTeX 1.40.28 allocates fresh
destination nodes; this agrees with the upstream 1.40.29 node-initialization
fix. `crates/latech-pdf/tests/pdf_transformed_destinations.rs` renders both
fixtures with Latech and checks every destination against these reference
records.

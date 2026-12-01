# Class and package execution example

From the repository root:

```powershell
cargo run -p latech-cli --release -- compile examples/kernel/main.tex -o target/kernel.pdf
cargo run -p latech-cli -- trace examples/kernel/main.tex
```

`research.cls` processes `compact` and forwards article options, then inherits the
article class. `presentation.sty` consumes a passed option and requires
`notation.sty`; both packages define commands in their end hooks. Document hooks
change body styling, select an audience, and append the final acknowledgement.
The included chapter uses the package's counter and mathematical notation.

The same sources compile with pdfLaTeX from this directory. Latech and pdfLaTeX
currently use different fonts, typography, and article layout; the reference
comparison verifies executed content rather than pixel equality.

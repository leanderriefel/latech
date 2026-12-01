# `@latech/fast-math`

Render a supported TeX math expression to native browser MathML. The synchronous
ES module has no runtime dependencies, web fonts, CSS bundle, or initialization
step. The browser handles layout and drawing using its available math fonts.

```sh
cd packages/latech-fast-math
npm install
npm run build
```

Use `dist/index.js` as a browser module, or import `@latech/fast-math` from an
application linked to this package.

```ts
import { ParseError, render, renderToString } from "@latech/fast-math";

const tex = String.raw`\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}`;
const mathml = renderToString(tex, { displayMode: true });

try {
  render(tex, document.querySelector<HTMLElement>("#result")!);
} catch (error) {
  if (!(error instanceof ParseError)) throw error;
  console.error(error.message, error.position);
}
```

`renderToString` returns a complete `<math>` element as a string and works in
Node.js. `render` replaces the contents of an HTML element after a successful
parse. Inline rendering is the default. Set `displayMode: true` for block
rendering and display-style operator limits.

## Supported input

Pass the math expression itself, such as `x^2 + 1`. Use braces to group
multiple tokens in an argument or script. Ordinary math whitespace and `%` line
comments are ignored. A decimal literal in a math list is grouped into one
number. An unbraced number or symbol argument consumes one token, as in `\frac12` or `x^2`.

| Feature | Examples |
| --- | --- |
| Variables, numbers, arithmetic and comparisons | `x`, `3.14`, `+`, `-`, `\times`, `\cdot`, `\pm`, `\leq`, `\neq`, `\approx` |
| Groups, scripts and primes | `{x+y}^2`, `x_i^2`, `f''(x)` |
| Fractions and roots | `\frac{a}{b}`, `\dfrac{a}{b}`, `\tfrac{a}{b}`, `\sqrt{x}`, `\sqrt[3]{x}` |
| Large operators and limits | `\sum_{k=1}^n`, `\int_0^1`, `\prod`, `\lim_{x\to 0}`, `\limits`, `\nolimits`, `\displaylimits` |
| Greek, constants and relations | `\alpha`, `\Gamma`, `\infty`, `\partial`, `\subseteq`, `\in`, `\to` |
| Fixed and stretchy delimiters | `(x)`, `[x]`, `\langle x \rangle`, `\left\{x\right\}`, `\left. x \right\rvert` |
| Named operators and plain text | `\sin x`, `\log x`, `\operatorname{rank} A`, `\mathrm{d}x`, `\text{for all }` |
| Accents and spacing | `\hat{x}`, `\vec{v}`, `\overline{AB}`, `\underline{x}`, `\,`, `\!`, `\quad` |

`\mathrm` sets Latin letters upright. `\text` and `\operatorname` accept
plain text groups with escaped TeX punctuation, such as `\text{A \& B}`.
Several common symbols also work directly as Unicode, such as `π`, `∞` and `≤`.

Unknown commands, malformed arguments and expressions beyond 32,768 UTF-16 code
units or 64 nested parse levels raise a `ParseError`. Its `position` is a
zero-based UTF-16 offset suitable for a browser text field, including the end of
input when a closing token or operand is missing.

The subset excludes document syntax, math wrappers such as `$...$`, macro
expansion, environments, matrices and alignment. Use the separate LaTech
compiler for documents and broader TeX execution. Native MathML spacing and
glyph metrics can vary by browser and installed math fonts.

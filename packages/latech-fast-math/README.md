# `@latech/fast-math`

Render a TeX math expression to native browser MathML. The Blood engine runs
natively and in WebAssembly. The ES module loads its sibling WASM file once
during import. Both render functions are synchronous after import. The browser
handles layout and drawing using its available math fonts.

The 88 native Blood tests compare exact MathML for 144 benchmark expressions
and cover errors, macro expansion, text, tables and trust decisions. After
building, run `npm test` in this package to run the Blood tests and 2,228
WebAssembly feature assertions. The rebuilt module matched the frozen build
at `9becb5e5` on all 38,972 inline and display cases, including 12,468 exact
MathML strings and 26,504 errors with matching messages and positions.

## Installation and packaging

`@latech/fast-math` is not yet published to npm; use a local build or packed
tarball until the [package release guide](https://github.com/leanderriefel/latech/blob/main/docs/PACKAGES.md#release-blockers-and-operator-steps)
is complete. A packed package contains `dist/index.js`, `dist/index.d.ts`,
`dist/fast-math.wasm`, `README.md` and `package.json`.

Build with Blood 0.0.23 from the repository root.

```sh
blood run latech.scripts.web.main -- build fast
blood test latech.fast_math --engine native
```

Running `npm run build` in this package also generates the three files in
`dist/`. Serve the WASM file alongside the module. The JS bridge loads the
module, transfers UTF-8 bytes, forwards trust callbacks and updates the DOM.
It passes malformed UTF-16 strings as code units so Blood can report the
original offsets without replacing lone surrogates.
All parsing and rendering run in Blood.

Blood callers use `latech.fast_math.render_to_string(source, options)?`.
The optional `Options` value accepts `display_mode` and `trust` booleans.
Failures carry a `ParseError` with a message and UTF-16 position.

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
rendering and display-style operator limits. Set `trust: true` or pass a
predicate function to enable links, HTML attributes, and images as described
under [trusted commands](#trusted-urls-html-attributes-and-images).

## Supported input

Pass the math expression itself, such as `x^2 + 1`. Use braces to group
multiple tokens in an argument or script. Ordinary math whitespace and `%` line
comments are ignored. A `%` comment runs through the next line feed (LF) or the
end of the input, so a lone carriage return does not end it, matching KaTeX's
tokenizer. A decimal literal in a math list is grouped into one
number. Adjacent digit runs also merge across groups, whitespace, comments,
`\relax`, and macro-expanded argument boundaries, so `1{2}3`, `1 2`, and
`\TextOrMath\frac12{3}` each produce one number. A single script applies to
the merged number, as in `1{2}^3`. With both scripts, `12_3^4` and `1{2}_3^4`
attach them to `2`, while `1{23}_4^5` attaches them to `23`. Direct decimal
literals such as `1.25_3^4` keep the entire number as the base for frozen
compatibility.

Direct trailing-dot groups
such as `1.{2}3`, `1.{.}2`, `1.{\operatorname{.}}2`, and `1.2.{3}4` attach
the trailing dot to the preceding number and merge following numbers,
punctuation, scripts, fonts, comments, whitespace, and `\relax` like KaTeX.
In expressions that require macro expansion, decimal dots, standalone dots,
and braced comma punctuation
follow KaTeX's number grouping across groups, whitespace, comments, `\relax`,
characters, fonts, math classes, scripts, tables, and trusted command bodies,
so `\def\a{}\a 1.2.3`, `\def\a{1}\a{.}2`, `\def\a{}\a 1{,}2`,
`\def\a{}\a 1\mathopen{,}2`, and `\def\a{}\a 1\not{2}3` match KaTeX, while
other direct-only grouping such as `1.2.3`, `1{.}2`, and `1{,}2` keeps its
frozen markup. In expressions that require macro expansion, raw `\ `, `|`,
`\|`, `\%`, and `\_` follow KaTeX's markup as a no-break space or upright `mi`
atom (`∣`, `∥`, `%`, `_`) across groups, arguments, scripts, fonts, operator
labels, tables, and trusted command bodies, while their direct forms keep the
frozen legacy markup for differential compatibility. Empty groups, explicit
spacing, and nonnumeric atoms stop the run. An
unbraced number or symbol argument consumes one token, as in `\frac12` or
`x^2`. Unbraced declaration
arguments such as `\frac\displaystyle{b}`, `\hat\tiny`, `\text\rm`, and
`\boxed\tiny` produce KaTeX's empty style, size, or row wrapper, while
primitive-argument forms such as `\sqrt\displaystyle`,
`\mathop\displaystyle`, `\mathchoice\displaystyle{a}{b}{c}{d}`, and unbraced
script bodies such as `x^\displaystyle` reject as in KaTeX. Unbraced
argument positions follow KaTeX for spacing commands, internal helpers, and
trusted commands: unusable command tokens reject directly after `\sqrt`, math
class commands, scripts, accents, `\textcolor`, and `\boxed`, including
`\sqrt\enskip`, `\mathord\enskip`, `x^\enskip`, `\hat\@binrel{x}{y}`, and
`\boxed\@char{65}`. Primitive argument positions accept supported dot macros,
so `x^\dots`, `\sqrt\dots`, and `\mathord\dots` bind like KaTeX, while a
direct literal `.` keeps its existing frozen markup. Macro-expanded standalone
dots use KaTeX's ordinary upright `mi` markup in lists, groups, arguments,
scripts, accents, fractions, roots, fonts, operators, boxes, delimiters, and
trusted image or URL paths, including `\def\i{\includegraphics}\i a.png`.
Commands such as `\sout` scan one token when the argument has no braces.
In `\sout\enskip x`, the strike covers a half-em space and leaves `x` outside.
Use braces around a command that needs its own arguments, as in
`\sout{\frac{a}{b}}`. In an unbraced scanned argument, infix fractions
(`\over`, `\atop`, `\choose`, `\brace`, `\brack`) produce an empty fraction,
`\not` produces a standalone combining slash and `\bmod` adds style-aware
`mod` spacing. Primitive positions such as `\sqrt\over` and `x^\bmod` reject.
`\@char` accepts either a braced decimal
code point or one unbraced token, so `\@char65` renders code point 6 followed
by `5`.

| Feature | Examples |
| --- | --- |
| Variables, numbers, arithmetic and comparisons | `x`, `3.14`, `+`, `-`, `\times`, `\cdot`, `\pm`, `\leq`, `\neq`, `\approx` |
| Groups, scripts and primes | `{x+y}^2`, `x_i^2`, `f''(x)` |
| Unicode super/subscripts | `x²`, `x₁₂`, `x⁺⁻`, `x₂^3`, `x^2₃`, `\mathbf{x²}` |
| Local and global macros | `\def\sq#1{(#1)^2}\sq{x+y}`, `\newcommand{\norm}[1]{\left\lVert #1\right\rVert}\norm x`, `\def1{a}1`, `\newcommand\x y\x`, `\gdef\a{x}\a`, `\edef\b{\a}\b`, `\let\c=\frac\c12`, `\futurelet\a\b xy`, `\noexpand\a`, `\def\a{x}\def\b{y}\expandafter\a\b`, `\def\frac{x}\frac`, `\def\a#1#{#1}\a 1{x}` |
| Macro tools and package logos | `\TeX`, `\LaTeX`, `\KaTeX`, `\char65`, `\@char65`, `\char"1F600`, `\@ifstar{a}{b}*`, `\@ifnextchar x{a}{b}y`, `\@firstoftwo{a}{b}`, `\@secondoftwo{a}{b}`, `\TextOrMath{text}{math}`, `\message{...}`, `\errmessage{...}`, `\show\alpha` |
| Quotes, spacing, and color shortcuts | `~`, `\lq`, `\rq`, `\aa`, `\AA`, `\angln`, `\enskip`, `\negmedspace`, `\negthickspace`, `\blue{x}`, `\red{x}`, `\kaGreen{x}` |
| Unicode macro aliases | `ℬ`, `≘`, `‼`, `⟂`, `∷`, `⟦`, `↤`, `⦵`, `⋮`, `©`, `®` |
| Bra-ket notation | `\bra{x}`, `\ket{x}`, `\braket{x|y}`, `\Bra{x}`, `\Ket{x}`, `\Braket{x|y}`, `\Set{a|b}`, `\set{a}` |
| Trusted URLs, HTML attributes, and images | `\href{https://example.com}{x}`, `\url{https://example.com}`, `\htmlClass{c}{x}`, `\htmlId{id}{x}`, `\htmlStyle{color:red}{x}`, `\htmlData{a=b}{x}`, `\includegraphics[width=2em]{img.png}` with `trust: true` |
| Math style choices | `\mathchoice{D}{T}{S}{SS}` |
| Font selection | `\mathbf{x}`, `\mathit{x}`, `\mathsf{x}`, `\mathtt{x}`, `\mathcal{F}`, `\mathbb{R}`, `\mathfrak{g}`, `\mathscr{L}`, `\mathsfit{x}`, `\mathnormal{x}`, `\boldsymbol{\alpha}`, `\bm{x+y}` |
| Style and font declarations | `\displaystyle\frac12`, `{\scriptstyle x}`, `\rm x+\bf y`, `\sf x`, `\tt x`, `\it x`, `\cal A` |
| Fractions and roots | `\frac{a}{b}`, `\dfrac{a}{b}`, `\tfrac{a}{b}`, `\sqrt{x}`, `\sqrt[3]{x}` |
| Generalized and continued fractions | `\genfrac{[}{]}{1pt}{0}{a}{b}`, `\genfrac{x}{y}{}{}{a}{b}`, `\genfrac{(}{)}{}{2}{a}{b}`, `\genfrac{(}{)}{1ptx}{0}{a}{b}`, `\cfrac{1}{2+\cfrac{1}{x}}` |
| Infix fractions | `{a+b\over c}`, `{n\choose k}`, `{a\atop b}`, `{n\brace k}`, `{n\brack k}`, `{a\above1pt b}` |
| Binomial coefficients | `\binom{n}{k}`, `\dbinom{n}{k}`, `\tbinom{n}{k}` |
| Large operators and limits | `\sum_{k=1}^n`, `\int_0^1`, `\prod`, `\lim_{x\to 0}`, `\limits`, `\nolimits`, `\displaylimits` |
| Stacked limits | `\sum_{\substack{i=1\\i\neq 3}} x_i` |
| Greek, constants and relations | `\alpha`, `\Gamma`, `\infty`, `\partial`, `\subseteq`, `\in`, `\to` |
| Arrows and relations | `\longrightarrow`, `\hookrightarrow`, `\rightleftharpoons`, `\ll`, `\models` |
| Labeled arrows | `A\xrightarrow[g]{f}B`, `\xleftarrow{n+1}`, `\xRightarrow{\text{by induction}}`, `\xmapsto{f}` |
| Fixed and stretchy delimiters | `(x)`, `[x]`, `\langle x \rangle`, `\left\{x\right\}`, `\left. x \right\rvert` |
| Named operators and plain text | `\sin x`, `\log x`, `\operatorname{rank} A`, `\operatorname{\text{rank}} A`, `\operatorname x`, `\operatorname*{argmax}_{x} f(x)`, `\mathrm{d}x`, `\text{for all }` |
| Line breaks | `\text{a\\b}`, `\text{a\\[1em]b}`, `\\[1em]` |
| Internal KaTeX commands | `\html@mathml{html}{mathml}`, `\@binrel{=}{y}`, `\operatorname@{x}`, `\tag@literal{x}`, `\tag@paren{x}`, `\@hspace{1em}`, `\@hspacer{1em}`, `\@nleqq`, `\@imath`, `\@ulcorner` |
| Math classes and operator bodies | `\mathord{x}`, `\mathbin{+}`, `\mathrel{=}`, `\mathopen{(}`, `\mathclose{)}`, `\mathpunct{,}`, `\mathinner{x+y}`, `\mathop{x}_0^1`, `\mathop{x}\limits_0^1` |
| Middle delimiters | `\left(x\middle|y\right)`, `\left(\middle\Vert\right)` |
| Text fonts and nested text | `\textbf{text}`, `\textit{text}`, `\texttt{text}`, `\textsf{text}`, `\textrm{text}`, `\textnormal{text}`, `\textmd{text}`, `\textup{text}`, `\emph{text}`, `\hbox{text}`, `\text{a \textbf{b} \textcolor{red}{c}}`, `\text{a $b+c$ d}`, `\text{a}\text{b}` |
| Colors and boxes | `\textcolor{red}{x+y}`, `\color{blue}x`, `\colorbox{yellow}{a b}`, `\fcolorbox{red}{blue}{x}`, `\boxed{x+y}`, `\fbox{a b}`, `\angl{x}` |
| Enclosures | `\cancel{x+y}`, `\bcancel{x}`, `\xcancel{x}`, `\sout{x}`, `\phase{x}` |
| Stacked labels | `\overset{a}{b}`, `\underset{x}{\max}`, `\stackrel{a}{=}` |
| Explicit spacing and rules | `\kern1em`, `\mkern-3mu`, `\hskip1pt`, `\mskip9mu`, `\hspace{1em}`, `\hspace*{1em}`, `\@hspace{1em}`, `\@hspacer{1em}`, `\rule{1em}{2pt}`, `\rule[1pt]{1em}{2pt}` |
| Overlapping boxes | `\mathllap{x}`, `\mathrlap{xy}`, `\mathclap{x+y}`, `\llap{ab}`, `\rlap{xy}`, `\clap{ab}` |
| Boxes and shifting | `\pmb{x+y}`, `\vcenter{\frac12}`, `\raisebox{2pt}{text}`, `\reflectbox{text}`, `\mathreflectbox{\frac12}` |
| Size declarations | `\tiny`, `\sixptsize`, `\scriptsize`, `\footnotesize`, `\small`, `\normalsize`, `\large`, `\Large`, `\LARGE`, `\huge`, `\Huge` |
| Text ligatures | `\text{--}`, `\text{---}`, `\text{----}`, `\text{a--b}`, `\texttt{--}` |
| Verbatim text | `\verb!a+b!`, `\verb*!a b!`, `\text{a\verb!b c!d}`, `\text{a\verb a b}` |
| Built-in aliases | `\varGamma`, `\Bbbk`, `\N`, `\Alpha`, `\empty`, `\darr`, `\lang`, `\rang`, `\clubs`, `\plusmn` |
| Extended relations and operators | `\dblcolon`, `\coloneqq`, `\Coloneqq`, `\vcentcolon`, `\simcolon`, `\simcoloncolon`, `\approxcolon`, `\approxcoloncolon`, `\iff`, `\implies`, `\impliedby`, `\vdots`, `\llbracket`, `\lBrace`, `\minuso`, `\mapsfrom`, `\ulcorner`, `\argmax`, `\argmin`, `\injlim`, `\projlim`, `\plim`, `\varlimsup`, `\varliminf`, `\varinjlim`, `\varprojlim`, `\arcctg`, `\tg` |
| Sized delimiters | `\bigl\langle x\bigr\rangle`, `\Big.`, `\bigm|`, `\Bigg(` |
| Modular arithmetic | `a\bmod b`, `a\pmod{n^2}`, `a\mod b`, `a\pod x`, `\pod\frac12` |
| Negation | `\not\in`, `\not=`, `\not b` |
| Extended symbols and spacing | `\square`, `\blacksquare`, `\measuredangle`, `\therefore`, `\owns`, `\eqsim`, `\bigsqcup`, `\oiint`, `\space`, `\nobreakspace`, `\allowbreak`, `\tmspace+{3mu}{.1667em}`, `\colon`, `\dots`, `\dotso`, `\dotsc`, `\dotsb`, `\dotsm`, `\dotsi`, `\dotsx`, `\DOTSI`, `\DOTSB`, `\DOTSX`, `x^\dots` |
| Local operator declarations | `\DeclareMathOperator{\rank}{rank}\rank A`, `\DeclareMathOperator*{\bestfit}{arg\,max}\bestfit_x f(x)` |
| Accents and spacing | `\hat{x}`, `\vec{v}`, `\overline{AB}`, `\underline{x}`, `\'{e}`, `\~x`, `\textcircled{x}`, `\,`, `\!`, `\quad` |
| Unicode tokens and operator labels | `😀`, `中`, `·`, `Α`, `ℂ`, `ℎ`, `𝒜`, `é`, `x` + U+0301, `😀` + U+0301, `\text{é}`, `\text{·}`, `\text{…}`, `\mathbf{é}`, `\operatorname{é}`, `\operatorname{😀}`, `\operatorname{x😀y}`, `\operatorname x` + U+0301 |
| Fixed accents | `\acute{x}`, `\grave{x}`, `\breve{x}`, `\check{x}`, `\mathring{x}`, `\dddot{x}`, `\ddddot{x}` |
| Stretchy accents | `\widecheck{ABC}`, `\utilde{abc}`, `\overgroup{a+b}`, `\undergroup{a+b}` |
| Arrow accents | `\overrightarrow{AB}`, `\overleftarrow{AB}`, `\overleftrightarrow{AB}`, `\Overrightarrow{AB}`, `\overleftharpoon{AB}`, `\overrightharpoon{AB}`, `\underrightarrow{AB}`, `\underleftarrow{AB}`, `\underleftrightarrow{AB}` |
| Line-segment accents | `\overlinesegment{AB}`, `\underlinesegment{AB}` |
| Horizontal braces and brackets | `\overbrace{a+b}^{n}`, `\underbrace{a+b}_{n}`, `\overbracket{x+y}^{s}`, `\underbracket{x+y}_{s}` |
| Phantom spacing and smash | `\phantom{xy}`, `\hphantom{x}`, `\vphantom{x}`, `\smash[t]{x}` |
| Matrices | `matrix`, `pmatrix`, `bmatrix`, `Bmatrix`, `vmatrix`, `Vmatrix`, `smallmatrix`, `pmatrix*` |
| Arrays and spanning cells | `array`, `darray`, `\multicolumn{2}{c}{x+y}` |
| Horizontal rules | `\hline`, `\hdashline`, `\cline{2-3}` |
| Piecewise functions and aligned equations | `cases`, `dcases`, `rcases`, `drcases`, `subarray`, `aligned`, `alignedat`, `gathered` |
| Display equations and tags | `align`, `align*`, `alignat`, `alignat*`, `split`, `gather`, `gather*`, `equation`, `equation*`, `\tag`, `\tag*`, `\notag`, `\nonumber` |
| Commutative diagrams | `CD`, `A @>{f}>> B`, `@VVV`, `@=`, `@.` |

An infix fraction splits the current math list at the command. For example,
`1+{a\over b}` adds a fraction to 1, while `1+a\over b` puts `1+a` in the
numerator. A group, a `\left` and `\right` pair, or a table cell starts a
new list. Use braces to nest fractions, as in `{a\over b}\over c`.
A second infix command in the same list raises a `ParseError`.

`\atop` omits the fraction bar. The barless forms `\choose`, `\brace`, and
`\brack` add parentheses, braces, and square brackets, respectively. As an
unbraced scanned argument, `\over`, `\atop`, `\choose`, `\brace`, and `\brack`
produce an empty fraction with their delimiters and bar style as in KaTeX, so
`\frac\over2` and `\hat\choose` match, while primitive positions such as
`\sqrt\over` reject. Named operators and `\operatorname` fragments in either
operand keep KaTeX's unwrapped MathML grouping, and spacing commands inside
operand lists and fraction, script, root, stack, or arrow arguments use the
surrounding style, so `\atop{\operatorname{x}}`, `\sin\over x`,
`\mod{a\over b}`, `\set{a\over b}`, `\frac{\kern.1667em}{2}`, and
`x^{\kern.1667em}` match KaTeX. `\above` takes a signed decimal length, optionally in braces. It accepts
`pt`, `bp`, `pc`, `mm`, `cm`, `in`, `em`, `ex`, `mu`, `px`, `sp`, `dd`, `cc`, `nd`,
and `nc`. A zero or negative length omits the bar. The size parser follows
KaTeX: a braced value may contain spaces, comments, nested braces, or other
tokens around the matched number and unit, while an empty braced value is
treated as zero.

`\genfrac{left}{right}{thickness}{style}{numerator}{denominator}` sets the
delimiters, bar, and style for one fraction. Fast Math skips comments,
whitespace and `\relax` inside grouped delimiter arguments. The left side
accepts one opening atom and the right side accepts one closing atom.
Examples include `(` and `)`, `\langle` and `\rangle`, or `\lvert` and `\rvert`. Other
valid math arguments are ignored as in KaTeX, so `\genfrac{x}{y}{}{}{a}{b}`
omits both delimiters. Use `{}` or `.` on either side to omit that delimiter.
Command delimiters use KaTeX's MathML spelling, for example `\langle` becomes
the fence text `langle`. The internal corner commands in
`\genfrac{\@ulcorner}{\@urcorner}{}{}{a}{b}` produce the fence text
`@ulcorner` and `@urcorner`. These commands remain invalid after
`\left` and `\right`.

The thickness uses KaTeX's size parser. An empty braced thickness keeps the
default bar. Use `{0pt}` to remove it. Braced values follow KaTeX's looser size
matching, so `\genfrac{(}{)}{1ptx}{0}{a}{b}` renders a 0.1em bar, and unbraced
forms such as `\genfrac{(}{)}1ptx{2}{a}{b}` follow KaTeX's token lookahead
behavior.

The style argument is parsed as text. Its first text character selects display,
text, script, or scriptscript style for `0`, `1`, `2`, or `3`, respectively.
Leave the style empty or use any other first text character to inherit the
surrounding style. A leading space, group, accent, text-font command, or other
non-text node raises a `ParseError`. For example,
`\genfrac{(}{)}{0pt}{}{n}{k}` gives `\binom{n}{k}`, and
`\genfrac{(}{)}{}{2}{a}{b}` renders in script style.

Use `\cfrac` for display-style continued fractions. It takes two ordinary
arguments like KaTeX, so a leading `[` is an unbraced argument token rather
than an alignment option; `\cfrac[a]{x}` sets `[` over `a` and leaves `]x`
after the fraction.

`\mathchoice` selects its display, text, script, or scriptscript branch from the
surrounding math style. Each branch is a braced group or one primitive math
argument, so forms such as `\mathchoice[a]{x}`, `\mathchoice\frac12{x}{y}{z}`,
and `\mathchoice\mathrm x{y}{z}{w}` work. Spaces between branches raise a
`ParseError`, while comments between branches are skipped and trailing spaces
after control-word arguments are consumed like KaTeX. All four branches must be
valid. Scripts after the choice attach to the selected branch, as in
`\mathchoice{a}{b}{c}{d}^2`; group the choice itself as in
`{\mathchoice{D}{T}{S}{SS}}^2` to attach a script to the list. An unbraced
selected `\relax` branch raises KaTeX's internal-node `ParseError`.

In `\xrightarrow[g]{f}`, the upper label is `f` and the optional lower label
is `g`. Both use script style. Write `\xrightarrow[g]{}` for a lower label
alone. Scripts after the upper label attach to the side of the arrow.
The browser stretches the arrow to fit the wider label when the math font
provides a stretchy glyph. Some fonts keep harpoons, two-headed arrows, and
`\xlongequal` at their original width.

Accent widths depend on the browser and math font. Checks, tildes, harpoons,
and group marks can remain shorter than the expression.
`\overlinesegment` and `\underlinesegment` emit KaTeX's stretchy accent
markup. KaTeX 0.19.1's MathML builder has no glyph mapping for those two
SVG-only accents and writes the literal text `undefined` inside the accent
`mo`, which the renderer preserves for normalized parity.
`\dddot` and `\ddddot` expand as KaTeX's `\overset`/`\raisebox` macros, placing
three or four raised dots above the argument as an upright `mi` operator
instead of a combining accent mark. Their normalized MathML matches KaTeX for
single tokens, groups, fractions, empty arguments, and scripts.

Horizontal braces and brackets render their bodies in display style. For a
brace, annotations stack by default. Use `\nolimits` for side placement or
`\displaylimits` to stack annotations only in display style.

An overbracket stacks a lone superscript above the mark. An underbracket
stacks a lone subscript below it. An opposite script or a pair of scripts
sits to the right. Brackets reject limit controls. A leading `[` token is an
ordinary argument rather than a dimension option, so `\overbracket[a]{x}`
brackets `[` and leaves `a]x` after it.

`\substack` centers one column of script-style rows. Separate the rows with
`\\` or `\cr`. A `*` immediately after `\\` is ordinary content, so
`\substack{a\\*b}` starts its second row with `∗`; `\crcr` raises a
`ParseError` like KaTeX. Add space after a row with an option such as
`\\[2pt]`. The length must be a whole number from `0pt` to `16383pt`.

`\phantom` reserves all dimensions of its hidden body. `\hphantom` keeps
only the width, and `\vphantom` keeps the height and depth. `\smash` and
`\smash[tb]` display the body with zero height and depth. Use `\smash[t]`
to clear only the height or `\smash[b]` to clear only the depth. KaTeX's
optional bracket parsing is followed for other bracket contents as well:
repeated `t` or `b` letters set the corresponding flag, while empty brackets
or any other content produce a plain `<mpadded>` with neither flag. Group a
box command and its argument to attach a script to the box itself, as in
`{\phantom{x}}^2`. A multi-token phantom body emits its hidden children
directly under `mphantom`, matching KaTeX for `\phantom{a b}` and related
forms, while single and nested groups keep the inline-flex wrapper. Phantoms
and `\smash` are also accepted inside text groups, where their bodies stay in
text mode. Both `\text{\phantom\relax}` and `\text{\phantom{}}` produce an
empty `mphantom`. An explicit inner group in `\text{\phantom{{}}}` keeps its
empty `mrow`.

`\mathrm` sets Latin letters upright. `\text` accepts plain text groups
with escaped TeX punctuation, such as `\text{A \& B}`, and spacing controls
such as `\,`, `\:`, `\;`, `\!`, `\>`, `\quad`, `\qquad`, `\enspace`,
`\thinspace`, `\medspace`, `\thickspace`, `\negthinspace`, `\kern`, `\mkern`,
`\hskip`, `\mskip`, and `\hspace`. Unbraced `\kern` and similar lengths consume
following spaces, and braced lengths retain them. Text groups also accept
`\ldots`.
An unbraced single-token text argument also accepts the spacing controls,
declarations, and dots commands KaTeX allows, such as `\text\,`,
`\text\enskip`, `\text\enspace`, `\text\negmedspace`,
`\text\negthickspace`, `\text\quad`, `\text\qquad`, `\text\displaystyle`,
`\text\scriptstyle`, `\text\rm`, `\text\bf`, `\text\tiny`, `\text\Huge`,
and `\text\vdots`, including inside text-font and box commands such as
`\textbf\,` and `\fbox\tiny`. `\boxed` and `\verb` work inside braced text
groups. `\boxed` also accepts one unbraced math token inside text, so
`\text{\boxed x}`, `\text{a\boxed\alpha b}`, and `\textbf{\boxed x}` match
KaTeX. A control word consumes the spaces that follow it.

Put braces around a box that serves as a text argument. In
`\text{\text\boxed x b}`, the inner `\text` receives only `\boxed`.
Fast Math reports the incomplete box at UTF-16 offset 11. Write
`\text{\text{\boxed x} b}` to include the box content. The
[argument check](../../docs/BLOOD-SCRIPTS.md#boxed-math-in-text-arguments)
covers literal text commands. Macro replacements and some nested choices
can still hide an incomplete box.

In `\text{\boxed{q} post}`, the space before `post` survives. This also
works after a single character or control symbol, as in `\text{\boxed\# b}`.
For `\def\a#1{\boxed{#1}}`, `\text{\a\alpha b}` has no space before `b`,
while `\text{\a{\alpha} b}` keeps one. The correction covers a run that
starts with an ordinary space and leads directly to an ASCII letter or
digit in the same source. Spaces before commands or at the end of a
group can still disappear.

Inside text groups, `\\` (and `\\\relax` from `\newline`) starts a new line
and emits `<mspace linebreak="newline"></mspace>`. An immediately following
bracket size adds a `height` attribute, as in `\text{a\\[1em]b}`; it accepts
the same signed decimal lengths and units as `\kern`, including negative
values such as `\\[-1pt]`. A space before the bracket remains text. The same
line break and optional size work at top level in math mode, for example
`\\[1.5pt]`. Invalid or unterminated sizes raise a `ParseError`. In math
tables and substacks, `\\` continues to end the current row.
Several common symbols also work directly as Unicode, such as `π`, `∞` and `≤`.
Adjacent text commands with the same math variant merge into one `mtext` node
like KaTeX, including across groups and comments, so `\text{a}\text{b}` renders
`<mtext>ab</mtext>` and `\braket{\text{a|b}\text{c|d}}` merges its text run.
Spacing nodes, boxes, different math variants, and empty groups break the run.
An empty text group that is the only top-level expression (`\text{}`,
`\text{{}}`, `\text{\relax}`) keeps the legacy flattened `<mtext></mtext>`
output for frozen compatibility. Adjacent empty top-level text groups and empty
groups inside math arguments or nested lists emit an empty `mrow` instead, so
`\text{a}\text{}`, `\sqrt{\text{}}`, `\frac{\text{}}{2}`, `\boxed{\text{}}`,
`\left(\text{}\right)`, and `\overset{\text{}}{x}` match KaTeX. Multiple
adjacent empty groups inside one text group, such as `\text{{}{}}`,
`\text{{}{}}x`, `\textbf{{}{}}`, and `\text{{\relax}{}}`, emit separate
empty `mrow` nodes, and macro expansions that reach an empty text argument
through a boundary control render an empty `mrow` rather than the legacy
`mtext` form. A text group or final argument that contains only an assignment
or definition emits the same empty `mrow`. Examples include `\text{\let x}`,
`\text{\futurelet x}`, `\text{\def\x{a}}`, `\textbf{\let x}`, `\fbox{\let x}`,
`\raisebox{2pt}{\let x}`, `\operatorname{\let x}`, `\frac{2}{\let x}` and
`\genfrac{[}{]}{1pt}{0}{1}{\let x}`.
In `\text{a\let x}`, the `a` stays visible.

When `\let` has no right-hand token at the end of a scanned argument, it
binds the target to the end of that argument. The argument continues into
the following input, as in `\text{\let x}2`, `a\text{\let x}b`,
`\text{a\textbf{b\let x}c}` and `\frac{2}{\let x}3`. In
`\raisebox{2pt}{a\let x}b`, both letters appear in the raised box.
Using the alias ends the argument, so `\text{\let x}ax2` renders `a` as
text and `2` as a number. In `\frac{\let x}ax2`, the `x` ends the numerator
after `a` and leaves `2` for the denominator. An indexed root scans the
radicand, so `\sqrt[3]{\let x}` renders an empty radicand. Without an index,
`\sqrt` reads a primitive math field. Fast Math and KaTeX reject
`\sqrt{\let x}`, `\mathord{\let x}`, `\boxed{\let x}` and `\frac{\let x}{2}`.

Accepted raw math symbols follow KaTeX's Unicode symbol table. For example,
`·` renders `⋅`, uppercase Greek input `Α` maps to `A`, blackboard letters
`ℂ`–`ℤ` map to `C`–`Z`, `ℎ` maps to `h`, mathematical alphanumeric symbols
such as `𝒜` and `𝟎` render as `mi`, and raw large operators such as `∑`, `∏`,
and `∫` render as large operators. Raw characters outside that table, including
bare emoji, CJK text, and symbols such as `√` and `′`, become `mtext` tokens as
in KaTeX. DEL, private-use characters, U+2028, U+2029, controls, and unpaired
surrogates are rejected. A combining mark on a raw large-operator character
uses KaTeX's text fallback, as in `∑` plus U+0301.

Math mode recognizes KaTeX's Unicode super/subscript characters after a base:
`x²` is `x^2`, `x₁₂` groups consecutive subscript digits as `12`, and `x⁺⁻`
builds a superscript `+−`. Unicode and ASCII scripts combine as in `x²_1` and
`x^2₃`; a sequence of same-kind Unicode characters forms one script body, and
a later same-kind Unicode script replaces an earlier one (`x^3 ²` gives `x^2`),
while `^`, `_`, or a prime after an existing superscript or subscript raises a
double-script `ParseError`. A leading script character is an ordinary token, so
`²²` is a superscript 2 on `²`.

Unicode script digits can span a line comment. With `x²%c` or `x²%c\` on one
line and `³` at the start of the next, the exponent is `23`. A backslash
inside a comment cannot escape the line feed. A space before `³` starts a
new script and leaves the exponent `3`.

Precomposed Unicode letters with supported combining accents, such as `é`,
`Ü`, `ά`, `ő`, and `ǘ`, decompose into their base symbol and accent marks in
both math and text mode. The marks use the same accents as `\'`, `\~`, `\^`,
`\u`, `\v`, `\.`, `\"`, `\r`, `\H`, `\c`, and `\=`, including multiple marks
stacked in source order (`x` plus U+0301 plus U+0308). Supported combining
marks attach to any single-symbol base, as in `x` plus U+0301, `1` plus
U+0301, `∞` plus U+0301, `😀` plus U+0301, or `𝒜` plus U+0301. In a number
such as `1.2́34`, only the `2` carries the accent. A raw Unicode
macro alias followed by a combining mark does not expand, matching KaTeX:
`ℬ` plus U+0301 accents `mtext` `ℬ`. As in KaTeX, accented `i` and `j` use
dotless bases. In math mode, the double-acute and cedilla marks fall back to
the literal labels `\H` and `\c` inside `mo` because KaTeX's MathML builder has
no math accent glyph entry for those two marks; text groups use the usual `˝`
and `¸` glyphs. Unknown combining marks and a combining mark without a base
raise a `ParseError`.

Text groups accept arbitrary Unicode tokens as `mtext` and apply KaTeX's raw
text-symbol replacements: `·` becomes `⋅`, `…` renders as `mo`, `ℂ`–`ℤ`
become `C`–`Z`, and `ℎ` becomes an `mi` `h`. Combining marks attach to raw text
tokens and to raw aliases followed by a mark. Raw large-operator function tokens
such as `∫` and `∑` are rejected in text mode unless a combining mark follows
them. Text groups reject DEL, private-use characters, U+2028, U+2029, controls,
unpaired surrogates, and lone combining marks; U+FFFE and U+FFFF remain text
tokens as in KaTeX.

## Trusted URLs, HTML attributes, and images

Trust-gated KaTeX commands parse and validate their arguments in every mode,
but only emit their active MathML when the `trust` option is `true` or a
predicate returns true for the command context. Untrusted commands render
KaTeX's red unsupported-command marker
`<mstyle mathcolor="#cc0000"><mtext>\href</mtext></mstyle>` with the command
name. The predicate receives `{ command, ... }`; URL commands include `url`
and a derived `protocol` (`_relative` for relative URLs), HTML commands include
`class`, `id`, `style`, or `attributes`, and a URL with a malformed protocol is
rejected before the predicate runs.

- `\href{url}{body}` adds `href="url"` to the root MathML element of the math
  body, wrapping multi-token bodies in `mrow`. `\url{url}` emits a monospace
  `mtext` with the URL, turning spaces into no-break spaces, and `\url{}` emits
  an empty `mrow` carrying `href=""`. Adjacent `\url` commands merge into one
  monospace `mtext` with the first link's `href` attribute, including
  macro-expanded aliases, repeated expansions, and text groups such as
  `\text{\url{ab}\url{cd}}`. Adjacent same-variant text or `\verb` runs also
  merge into that URL node, while a leading plain monospace run keeps its
  attributes.
- URLs accept escaped TeX punctuation `\#`, `\$`, `\%`, `\&`, `\~`, `\_`,
  `\^`, `\{`, and `\}`; other backslashes stay literal. Braced URL groups may
  contain nested braces, while `\href` and `\url` also accept one unbraced
  token.
- URL arguments follow KaTeX's token stream. Built-in and local macros expand
  inside the URL, control words consume their trailing whitespace, token-split
  text keeps separate space tokens, and literal braces remain URL text. Direct
  forms match KaTeX, including `\url{a\show}`, `\url{a\show} y` (which
  absorbs `y`), `\url{a\expandafter} y`, `\url{a\noexpand} y`,
  `\url{a\nonumber} y` (which keeps `\gdef\@eqnsw{0}` in the URL),
  `\url{a\dots b}`, `\url{a\TeX b}`, `\href{a\dots b}{x}`, and
  `\text{\url{a\show}} y`. Spacing macros also expand before the URL text is
  assembled: `\,`, `\thinspace`, `\enspace`, `\enskip`, `\negmedspace`,
  `\negthickspace`, `\:`, `\;`, `\!`, and `\>` contribute their KaTeX macro
  token text, including math-mode `\mskip`, text-mode `\kern`, and the
  trailing `\enspace` space as a no-break space. For example, `\url{a\,b}`
  renders `a\mskip+3mu\relaxb`, `\text{\url{a\,b}}` renders
  `a\kern+.1667em\relaxb`, `\url{a\enspace b}` renders `a\kern.5em` followed
  by a no-break space and `b`, and local macros that expand to those spacing
  controls follow the same rules in `\url`, `\href`, and `\includegraphics`
  arguments. Unbraced URL arguments follow the same expansion rules: a
  spacing macro used as the whole unbraced argument expands in the current
  mode, so `\url\,x` and `\text{\url\,x}` render `\mskip+3mu\relax` and
  `\kern+.1667em\relax`, `\url\enspace x` keeps its trailing space as a
  no-break space, and `\url\enskip x`, `\url\negmedspace x`, and
  `\url\negthickspace x` match KaTeX's `\hskip`/`\kern` token text; local
  macro aliases follow the same rules. A control-word unbraced argument
  consumes following whitespace as in TeX, so `\text{\url\alpha a}`,
  `\text{\url\alpha  b}`, newline and tab forms, and
  `\text{\url\alpha%c` + newline + `a}` render the following text without a
  no-break space. Whitespace preserved after a comment newline stays visible,
  as in `\text{\url\alpha%c` + newline + ` a}`, and comments interrupt
  control-word whitespace skipping across line endings, as in
  `\text{\url\alpha%c` + CRLF + newline + `a}`. A boundary control inside a
  nested URL can reject or absorb its surrounding argument just as in KaTeX. `%` is literal in a
  top-level braced URL argument, a plain brace group, a script, or an
  unindexed radical. Inside an argument KaTeX scans as raw tokens, such as a
  text group, fraction numerator, indexed radical, font, operator, or
  boxed-body argument, a nested URL's `%` starts a comment through the
  following line feed and is removed before URL text is assembled. A comment
  with no line feed, including one followed only by carriage returns, runs to
  the end of the input. This also applies after outer macro expansion, so
  `\def\a{\,}\text{\url{\a %c` + newline + `x}}` renders
  `\kern+.1667em\relaxx`. A percent comment without a terminating line feed in
  such a scanned position rejects like KaTeX. Comments inside a macro
  parameter argument are removed while the argument is scanned, and whitespace
  after the comment newline becomes one space token in the argument, collapsing
  with adjacent whitespace. For example,
  `\def\u#1{\url{#1}}\u{a%c` + newline + ` b}` renders URL `a b`; CRLF,
  repeated spaces and tabs, trailing spaces, text arguments, `\href` targets,
  and `\includegraphics` sources preserve the same space token. Leading
  whitespace after a comment newline at the very start of a macro parameter
  remains dropped for frozen compatibility. A macro that expands directly to
  `\url`, `\href`, or `\includegraphics` scans its braced URL argument with
  `%` active just as the literal command does. For example,
  `\def\u{\url}\u{a%c` + newline + `b}` renders the URL `a%c b`, including
  multiple newlines, no trailing newline, nested braces, `\let` aliases, and
  nested macro aliases; `\href` first arguments and `\includegraphics` sources
  follow the same rule. Unbraced arguments after a macro alias also keep the
  control-word boundary, including `\def\i{\includegraphics}\i x`,
  `\let\i=\includegraphics\i a`, `\edef\i{\includegraphics}\i b`,
  parameterized bodies such as `\def\i#1{\includegraphics#1}\i x`, optional
  bracket forms such as `\def\i{\includegraphics}\i[width=2em]x`, and
  comment- or newline-separated forms. When the alias appears inside an
  argument KaTeX scans as raw tokens, the enclosing scan still removes comments
  before the alias expands, matching KaTeX. Comments are also removed before a
  following control word in pre-scanned command arguments, so
  `\frac{\url%c` + newline + `\alpha}{2}`, `\text{\url%c` + newline + `\alpha}`,
  and `\boxed{\url%c` + newline + `\alpha}` render the URL `\alpha` across
  fractions, indexed radicals, fonts, operators, colors, stacks, and styled
  text. An unbraced URL argument can start with `%` after
  optional whitespace; that single `%` token becomes the URL and the rest of
  the line continues normally. For example, `\url%c` + newline + `a` emits a
  `%` URL followed by `c` and `a`, `\href%c` + newline + `a{b}` keeps `c` as
  the link body, `\url%` emits a `%` URL, and macro aliases such as
  `\def\u{\url}\u%c` + newline + `a` follow the same rule. In an argument
  KaTeX scans as raw tokens, comments are still removed before the URL
  argument is read, so `\text{\url%c` + newline + `a}` renders the URL `a`;
  primitive unscanned groups such as `\sqrt{\url%c` + newline + `\alpha}` keep
  the literal `%` URL and the following tokens as in KaTeX.
- Literal `\url`, `\href`, and `\includegraphics` commands written inside a
  macro definition body are lexed with normal category codes while the
  definition is read. A `%` inside the stored body starts a comment even when
  it appears inside the URL argument, and whitespace after the comment newline
  becomes one space token. For example, `\def\u{\url{a%c` + newline + `b}}\u`
  renders the URL `ab`, while adding a space after the newline renders `a b`;
  `\href` and `\includegraphics` bodies follow the same definition-time
  tokenization.
- `\htmlClass`, `\htmlId`, `\htmlStyle`, and `\htmlData` parse their raw
  attribute group and body. `\htmlData` splits comma-separated `key=value`
  items, trims keys, and uses `{,}` to escape a literal comma. A missing equals
  sign raises a `ParseError` even when untrusted. KaTeX's MathML output drops
  these HTML attributes and returns the body; the attributes remain available
  to the trust predicate.
- Raw HTML attributes and `\includegraphics` options follow KaTeX's raw token
  stream. Whitespace runs collapse to one space, control words consume
  following whitespace, `%` is a literal character inside the raw group, and
  comments before the opening brace are skipped. Built-in and local macros
  expand inside the value (including an unbraced raw argument's complete
  replacement), while primitive definitions and assignments remain literal
  text instead of running. Definitions inside a raw value therefore stay in
  the attribute rather than changing later expansion state.
- Boundary controls around trusted commands follow KaTeX's lazy argument
  scanning. A `\show`, `\expandafter`, or `\noexpand` emitted before or inside
  the raw attribute group of `\htmlClass`/`\htmlId`/`\htmlStyle`/`\htmlData`,
  the optional raw bracket or source URL of `\includegraphics`, or the URL and
  body arguments of `\href`/`\url` widens through the enclosing scope, consumes
  the remaining input, or rejects exactly as in KaTeX across direct,
  parameterized macro, nested macro, and text-wrapper forms. Trusted `\href`
  and `\html*` bodies preserve KaTeX's inner `mrow` grouping in styled text,
  and empty trusted bodies in text groups emit an empty `mrow`.
- `\includegraphics[options]{src}` accepts optional `alt`, `width`, `height`,
  and `totalheight` entries. Widths and heights default to no width and
  `0.9em` height; bare numbers default to `bp`. Length units `pt`, `bp`, `pc`,
  `mm`, `cm`, `in`, `dd`, `cc`, `nd`, `nc`, `sp`, `px`, `em`, `ex`, and `mu`
  are supported and converted to `em` in the rendered `<mglyph>`. The `alt`
  default strips the path and extension, and `totalheight` adds `valign` and
  adjusts `height`. Invalid keys, sizes, or units raise a `ParseError` before
  the trust check.
- `\href`, `\url`, and the `\html*` commands also work inside text groups.
  Trusted `\href` and `\html*` keep their parsed body text, and trusted `\url`
  keeps its monospace link. `\includegraphics` is available only in math mode,
  as in KaTeX.

## Fonts, styles, colors, and symbols

Font commands apply to one math argument. Alias spellings such as `\bold`,
`\Bbb`, and `\frak` match their standard forms. `\boldsymbol` and `\bm` select
bold math, using bold-italic letters and bold numbers. The declarations
`\rm`, `\it`, `\bf`, `\sf`, `\tt`, and `\cal` apply to the rest of the current
math list or group, and `\displaystyle`, `\textstyle`, `\scriptstyle`, and
`\scriptscriptstyle` set the style of the rest of the list or group. Group a
declaration to scope it, as in `{\bf x}y`.

Use `\mathnormal` to return to the default math font for one argument.
In `\mathbf{\mathnormal{x}y}`, only the `y` is bold. An unbraced control
sequence supplies the entire argument, even when it expands to nothing.
For example, in `\mathnormal\expandafter x`, the `x` stays outside the reset.

When a command scans a single token as an argument, a font declaration
can fill that argument by itself. In `\frac\rm{b}`, the numerator is
empty and the denominator keeps its original style. Use `\frac{\rm a}{b}`
to apply the declaration to the numerator text.

Text commands inherit the enclosing family, weight and shape. For example,
`\textsf{\textbf{\textit{x}}}` produces a sans-serif bold italic run.
In `\textit{a \text{b} c}`, only the outer letters are italic. A declaration
such as `\rm` applies to the rest of its group. An empty declaration
`\text{\rm}` produces an empty `mrow`. Bare `\text{}` keeps its empty `mtext`.

Text font commands and `\hbox{...}` accept the same plain text groups as
`\text`. Spaces in bold, italic, monospace and sans-serif text become
separate text runs so the browser applies the variant to each part.

Text groups accept common text
symbols including `\textcopyright`, `\textregistered`, `\textdegree`,
`\textsterling`, `\textdollar`, `\textendash`, `\textemdash`, the curly quote
commands, `\textless`, `\textgreater`, `\textbar`, `\textbardbl`, `\copyright`,
`\textdagger`, `\textdaggerdbl`, `\textunderscore`, `\textbraceleft`,
`\textbraceright`, `\S`, `\P`, `\dag`, `\ddag`, `\pounds`, `\checkmark`,
`\degree`, `\circledR`, `\yen`, `\maltese`, `\i`, `\j`, `\ss`, `\ae`, `\oe`,
`\o`, `\AE`, `\OE`, `\O`, and `\textellipsis`. As in KaTeX,
`\textellipsis` emits a math `mo` ellipsis, while the other text symbols stay
inside `mtext`. `\ordinarycolon` expands to `:` in math and text, including
operator labels. `\nonumber` and `\notag` render nothing inside text groups and
still clear an automatic equation mark in a tagged row. In a macro such as
`\def\a#1{\nonumber #1}`, the space after the control word separates tokens.
In `\text{\a x y}` the space after `x` comes from the caller and stays visible.

Inside text groups, `~` inserts a no-break space, `'` and `` ` `` render as
right and left curly quotes, and `\lq`, `\rq`, `\space`, and `\nobreakspace`
are available. In math mode, `~` inserts a no-break space and `` ` `` inserts a
left quote; primes still use `'`.

Text mode forms KaTeX's dash and quote ligatures from adjacent characters.
`--` becomes an en dash, `---` an em dash, two backticks a left double quote,
and two apostrophes a right double quote. Runs combine from left to right, so
`----` gives `—-`. Characters from `\char` and `\@char` participate in the
same run, so `\text{\@char{39}'}` gives `”`. Groups and math switches break a
run. Monospace `\texttt` and `\tt` keep ASCII dashes and doubled-quote pairs.
Single backticks and apostrophes become `‘` and `’` in both fonts. Text groups
also accept KaTeX's inline `\verb` command, so `\text{a\verb|b c|d}` emits a
monospace text run whose spaces are no-break spaces, and `\verb*` replaces
spaces with `␣`. Both forms accept a space as the delimiter in math and text.
In `\text{a\verb a b}`, only the middle `a` is monospace. Two adjacent spaces
delimit an empty literal, so `\texttt{x\verb  y}` renders one monospace `xy` run.
Inside a monospace text font such as `\texttt`, inline
`\verb` output merges with adjacent text runs into one `mtext` node like
KaTeX, so `\texttt{a\verb|b c|d}` renders one `ab cd` monospace run,
`\texttt{a\verb|<>&|b}` keeps escaped punctuation, and `\texttt{\verb||}`
emits an empty monospace `mtext`; non-monospace text variants keep the
separate monospace run. Text-mode comments remove the comment through the
next line feed but keep spaces that follow on the next line; a lone carriage
return does not end the comment. Percent comments throughout math, text, macro
definitions and arguments, sizes, colors, tables, and URL scans follow the same
LF-only rule; CRLF line endings keep the existing comment whitespace behavior.

Text-mode commands nest inside any text group. Nested font commands combine
family, weight, and shape, so `\text{a \textbf{b} c}`, `\textbf{a \textit{b} c}`,
and `\emph{a \emph{b} c}` preserve each part's variant; `\emph` toggles italic
inside italic text, and `\text` clears italic shape while keeping the current
bold weight and font family. Text groups also accept `\textcolor` and `\color`,
`\colorbox`, `\fcolorbox`, `\fbox`, `\raisebox`, `\reflectbox`, `\sout`,
`\textcircled`, `\underline`, and `\hbox`, with the same MathML wrappers as
their math-mode forms. Text groups also accept KaTeX's `\rule` with its
optional shift, `\phantom`, `\vphantom`, `\hphantom`, `\smash` with its
optional bracket, `\mathllap`, `\mathrlap`, `\mathclap`, `\pmb`, the sizing
declarations `\tiny` through `\Huge`, and the style declarations
`\displaystyle`, `\textstyle`, `\scriptstyle`, and
`\scriptscriptstyle`. Empty braced groups inside nonempty text emit an
empty `mrow` and break ligature runs, as in `\text{-{}-}`, `\text{{}x}`, and
`\text{x{}y}`; top-level empty text groups keep the legacy flattened
`mtext` form described under errors and limits. As in KaTeX, most text
arguments can be a single token without braces, including top-level calls
such as `\text x`, `\textbf x`, and `\hbox x`, nested calls such as
`\text{a \textbf b}` or `\text{a \fbox b}`, and unbraced text-font
arguments to text accents such as `\text{\'\textbf{x}}`. Inside text
groups, `$...$` and `\(...\)` switch back to text-style math, and LaTeX text
accents `\'`, `` \` ``, `\^`, `\~`, `\=`, `\u`, `\.`, `\"`, `\c`, `\r`, `\H`,
and `\v` accent the next token or group, as in `\text{\'{e}}`. The same
accent commands also work directly in math mode, as in `\'{e}`, `\~x`,
`\u g`, `\c c`, and `\H o`. They accept a braced group or one primitive
token such as a symbol, fraction, font command, or text group; structural
commands such as `\sqrt` or `\left` are rejected. Scripts attach to the
accented base (`\'x^2`). In text groups, control-symbol accents such as `\'`
treat a run of spaces, tabs or line breaks as one space. In `\text{\'  x}`,
the accent sits over that space and the unaccented `x` follows immediately.
Control-word accents skip whitespace after the command name, so
`\text{\u  x}` accents the `x`. A comment ends the run. An empty braced
base such as `\text{\'{}}` produces an empty `mrow` under the accent.
The declarations `\rm`, `\sf`, `\tt`, `\bf`, `\it`, and `\cal` apply a math-font
variant to the rest of the current text group. Text family, weight, and shape
take precedence when both are active.

Bold math commands follow KaTeX's character-box grouping for nested groups.
`\boldsymbol{{2}}`, `\boldsymbol{\mathbf{2}}`, and `\boldsymbol{{x}}`
collapse single-character groups to one character atom, `\boldsymbol{23}` and
`\boldsymbol{2{3}}` wrap the merged number, and `\boldsymbol{\operatorname{x}}`
keeps the operator fragment inside its outer identifier. `\boldsymbol{\sum}`
wraps the leading operator, while `\boldsymbol{x+y}` keeps its inner row.

`\textcolor{red}{x+y}` colors one argument and `\color{blue}x+y` colors the rest
of the current list or group. `\colorbox{yellow}{a b}` sets a background, and
`\fcolorbox{red}{blue}{x}` sets a border and background, while `\fbox` and
`\boxed` draw a box around text or math. `\angl` adds an actuarial angle.
Color arguments accept CSS color names or 3, 4, 6, or 8 digit hexadecimal
values, with an optional leading `#`; a six digit value without `#` gains one.
An unbraced color argument consumes one token, as in KaTeX, so
`\textcolor r{x}`, `\color r x`, `\colorbox r{x}`, and `\fcolorbox r b{x}`
work; multi-letter unbraced names consume only their first token. Inside a
braced color argument, TeX comments are ignored through the end of the line, so
`\textcolor{re%c` followed by a newline and `d}{x}` selects `red` like KaTeX in
math and text groups. Other forms raise a `ParseError`.

`\cancel`, `\bcancel`, `\xcancel`, `\sout`, and `\phase` enclose math with the
corresponding strike or phasor notation. `\overset` and `\stackrel` stack one
argument above another, and `\underset` stacks below. The `l`, `r`, and `m`
variants of `\big`, `\Big`, `\bigg`, and `\Bigg` size one delimiter at
1.2em, 1.8em, 2.4em, or 3em; `.` denotes an empty delimiter.

Space widths depend on the declared size and the active math style.
For example, `\tiny\quad` produces an `mspace` of width `1.472em` in
the smaller font. At normal size `\scriptstyle\quad` uses `1.4286em`.
Braces limit the scope of both declarations.

`\bmod`, `\mod`, `\pmod`, and `\pod` use style-dependent modular spacing, with
`\pmod` and `\pod` adding parentheses. `\bmod` also accepts unbraced scanned
arguments and keeps the enclosing text or display spacing inside fractions,
matching `\frac\bmod2`, `\hat\bmod`, and `\frac{a\bmod b}{2}`. An explicit
`\scriptstyle` or `\scriptscriptstyle` selects wider gaps around `mod`.
For example, `\substack\bmod` and `\substack{\bmod}` both use two
`0.3253em` gaps at normal size. Braced
multi-token arguments keep their outer group flattened inside the parentheses
or trailing argument, so `\pmod{a b}`, `\pod{a b}`, and `\mod{a b}` match
KaTeX; empty and `\relax` arguments omit the empty row. `\mod`, `\pmod`, and
`\pod` expand like their KaTeX macros and consume one token or a brace group,
so unbraced primitive arguments and script-only forms such as `\pod\frac12`,
`\pmod\text{ab}`, and `\mod^2` follow KaTeX's expansion and spacing behavior.
`\not` overlays a slash on the next symbol where possible, including a single
grouped atom such as `\not{x}`, `\not{=}`, or `\not{\mathbf{x}}`, and otherwise
places a combining slash before it; repeated `\not` commands accumulate
slashes, and bare scripts attach to the slash as in `\not^2`. As an unbraced
scanned argument `\not` produces the standalone combining slash, and font
arguments such as `\mathrm\not=` or `\boldsymbol\not` match KaTeX's slash
overlay and wrapper behavior. A following named or `\operatorname` operator
keeps the combining slash separate before the operator, as in `\not\sin` and
`\not{\operatorname{x}}`.

The symbol tables include the common AMS relations, negated relations, arrows,
harpoons, geometric and set symbols, and large operators such as `\bigsqcup`
and `\oiint`. The extra negated relations include `\notni`, `\gvertneqq`,
`\lvertneqq`, `\ngeqq`, `\ngeqslant`, `\nleqq`, `\nleqslant`, `\nshortmid`,
`\nshortparallel`, `\nsubseteqq`, `\nsupseteqq`, `\varsubsetneq`,
`\varsubsetneqq`, `\varsupsetneq`, and `\varsupsetneqq`. `\space` and
`\nobreakspace` insert a no-break space, while `\nobreak` and `\allowbreak`
insert an empty math space. A top-level `\\` emits a newline `mspace` and
`\vdots` emits an upright ellipsis with a 15 pt vertical rule. The colon
relations include `\dblcolon`, `\coloneqq`, `\Coloneqq`, `\eqqcolon`,
`\Eqqcolon`, `\coloneq`, `\Coloneq`, `\eqcolon`, `\Eqcolon`, `\colonapprox`,
`\Colonapprox`, `\colonsim`, `\Colonsim`, `\vcentcolon`, and their aliases.
`\ulcorner`, `\urcorner`, `\llcorner`, `\lrcorner`, `\llbracket`,
`\rrbracket`, `\lBrace`, `\rBrace`, `\minuso`, and `\mapsfrom` cover the
remaining bracket, corner, and map symbols. `\iff`, `\implies`, and
`\impliedby` add medium relation spacing around `⟺`, `⟹`, and `⟸`, and expand
with trailing spacing so scripts such as `\iff^2` attach to an empty base like
KaTeX. `\oiint`, `\oiiint`, and the raw characters `∫`, `∯`, and `∰` use side
scripts in display style. Math escaped control symbols `\#`, `\$`, `\&`,
`\Vert`, `\vert`, and `\backslash` emit KaTeX's upright `mi` atoms; direct
`\_`, `\%`, `\|`, and raw `|` keep their frozen legacy markup, while
macro-expanded forms emit KaTeX's upright `mi` markup.

## Named operators

Named operators such as `\sin` render as an upright identifier followed by
the invisible function application character U+2061. Scripts apply to the
pair. Operators with movable limits, such as `\lim` and `\sum`, use side
scripts inline and stacked limits in display style.

`\operatorname{rank}` puts scripts beside the name. As in AMS, it ignores
an immediately following literal `\limits`. A macro that expands to `\limits`
still stacks the scripts. The starred form `\operatorname*{arg\,max}`
and its alias `\operatornamewithlimits{arg\,max}` stack scripts in display
style. Use `\limits` after the starred form to stack scripts even inline,
or `\nolimits` to keep them beside the name.

Operator labels accept braced math-mode content or one unbraced math token.
Braced labels accept symbols such as `\alpha`, fractions and scripts, nested
text commands and text accents such as `\operatorname{\text{\'{e}}}`,
math-mode text accents such as `\operatorname{\'{e}}`, colors, and grouping.
Labels also accept supported Unicode accented letters and arbitrary Unicode tokens
such as emoji: `\operatorname{é}`, `\operatorname{😀}`, `\operatorname{x😀y}`,
and `\operatorname*{😀}` flatten or preserve their nested math MathML in the
same way as KaTeX. Unicode tokens are flattened into the identifier text and
may appear inside fractions or radicals in a label.
Unbraced arguments consume one token including trailing combining marks, so
`\operatorname x`, `\operatorname x` plus U+0301, `\operatorname\alpha`,
`\operatorname1`, `\operatorname😀`, and `\operatorname x^2` work, while
commands that need their own arguments, such as `\operatorname\sqrt2` or
`\operatorname\frac12`, are rejected as in KaTeX.
All-text labels flatten into one normal identifier as in KaTeX; empty text
groups inside a label keep an empty `mrow` wrapper (`\operatorname{\text{}}`),
and complex labels keep their nested MathML inside the identifier. Ordinary
spaces inside a label disappear. Use `\,` for a thin space, `\;` or `\:` for
larger spaces, or `\ ` for a word space. The browser draws explicit spaces
with Unicode spacing characters. Text-only control sequences such as
`\textdegree` are rejected directly in math-mode labels; wrap them in a text
command as in `\operatorname{\text{\textdegree}}` to match KaTeX.
Operator fragments inside braced math arguments unwrap like KaTeX's
single-child groups: `\sqrt{\operatorname@{x}}`,
`\frac{\operatorname{x}}{y}`, `\overline{\sin}`,
`\hat{\operatorname@ x}`, `\overbrace{\operatorname@{x}}`, and
`{\operatorname@ x}^2` place the identifier and function-application `mo`
directly in the enclosing node without an extra `mrow`.

The internal KaTeX commands behind these macros are also available directly.
`\html@mathml{html}{mathml}` emits only the MathML branch and accepts
unbraced single-token arguments. In math mode it parses both arguments.
In text mode it skips the HTML argument without validating its commands,
so `\text{\html@mathml{\unknown}{a}}` still renders `a`. An empty MathML
branch keeps its `mrow` even as the sole content of `\text`, as in
`\text{\html@mathml{x}{}}` and `\text{\html@mathml{x}{\relax}}`. When the
visible MathML branch contains multiple top-level atoms it is emitted as one
`mrow` node, so scripts, fences, and enclosing arguments group it as in KaTeX:
`\html@mathml{a}{x+y}^2` and `\left(\html@mathml{a}{x+y}\right)` attach to the
whole branch. An operator fragment in the visible branch stays unwrapped like
KaTeX's fragment nodes, so its identifier and function-application `mo` splice
into enclosing lists and arguments:
`\html@mathml{a}{\operatorname{.}}`,
`\hat{\html@mathml{x}{\operatorname{.}}}`,
`\sqrt{\html@mathml{x}{\operatorname{.}}}`,
`\frac{\html@mathml{x}{\operatorname{.}}}{2}`, and
`\let\z=\relax 1\html@mathml{x}{\operatorname{.}}2` avoid an extra `mrow`.
Macro-expanded number merging also treats braced or `\html@mathml` operator
fragments as boundaries, so `\let\z=\relax 1{\operatorname{.}}2` and
`\let\z=\relax 1{\html@mathml{x}{\operatorname{.}}}2` keep the fragment dot
separate from the preceding number. An empty visible MathML branch stays as an
empty `mrow` node when followed by content, so `\html@mathml{}{}x`,
`\html@mathml{}{\relax}x`, and `\html@mathml{a}{\relax}x` render
`<mrow></mrow><mi>x</mi>`.
`\@binrel{style}{body}` renders `body` as `\mathord`, `\mathbin`, or
`\mathrel` according to whether the first atom of `style` is a binary operator
or relation; a nested group or function such as `{=}` or `\mathrel{x}` gives
`\mathord`, while scripts on the first atom also give `\mathord`.
`\operatorname@` is the unstarred operator-name function behind
`\operatorname`. Only `\operatorname` treats a following star as a
modifier. Both `\operatorname@*` and `\operatornamewithlimits*` use
`*` as the label. An unbraced control must supply the entire label
on its own. For example, `\operatorname\relax x` leaves `x` outside
the empty label. The internal
symbol commands `\@gvertneqq`, `\@lvertneqq`, `\@ngeqq`, `\@ngeqslant`,
`\@nleqq`, `\@nleqslant`, `\@not`, `\@nshortmid`, `\@nshortparallel`,
`\@nsubseteqq`, `\@nsupseteqq`, `\@varsubsetneq`, `\@varsubsetneqq`,
`\@varsupsetneq`, `\@varsupsetneqq`, `\@imath`, `\@jmath`, `\@ulcorner`,
`\@urcorner`, `\@llcorner`, and `\@lrcorner` emit KaTeX's private-use or
corner glyphs, accept scripts and fonts, and reject in text groups.

To reuse a name, put the declaration before its first use in the expression.
The control word must be new. The declaration follows the same scope rules
as [local macros](#local-macros). A star selects the starred operator form.

```tex
\DeclareMathOperator*{\bestfit}{arg\,max}
\bestfit_{x} f(x) + \bestfit_{y} g(y)
```

The operator names include `\arcctg`, `\arctg`, `\ch`, `\cosec`, `\cotg`,
`\ctg`, `\cth`, `\sh`, `\th`, and `\tg`. `\plim` is a `\mathop` with
explicit limits.

The built-in AMS names `\argmax`, `\argmin`, `\injlim`, `\projlim`,
`\varlimsup`, `\varliminf`, `\varinjlim` and `\varprojlim` put scripts
beside the operator inline and stack them in display style. For these
names, `\limits` forces stacking and `\nolimits` restores the default
for the current style. For example, `\varlimsup\nolimits_i` still puts
`i` underneath in display math, while `\lim\nolimits_i` puts it beside
the name.

In a group such as `\sqrt{\varlimsup}`, the letters inside `lim` belong
to one operator label. Fast Math keeps that operator and its application
marker together without adding an outer `mrow`. A group with two operators,
such as `\sqrt{\sin\cos}`, keeps the row.

`\mathop{x}` treats its argument as an operator. It puts scripts beside the
base by default; `\limits` stacks a single script in any style and both scripts
in display style, while inline two-script limits stay beside the base, matching
KaTeX. `\nolimits` keeps scripts beside the base. `\mathop{\sin}` wraps an
existing operator or expression in `mo`.

## Math classes, spacing, and boxes

`\mathord`, `\mathbin`, `\mathrel`, `\mathopen`, `\mathclose`, `\mathpunct`,
and `\mathinner` wrap one math argument with the corresponding class. A single
character atom becomes `<mi>` for `\mathord` or `<mo>` for the other classes;
`bin`, `open`, `close`, and `punct` set the corresponding KaTeX-compatible
`lspace` and `rspace` attributes. Multi-token arguments are wrapped in `<mi>`
or `<mo>`, and `\mathinner` uses `<mpadded>`.

`\left` and `\right` pairs may contain one or more `\middle` delimiters, as in
`\left(x\middle|y\right)`. A `\middle` outside a `\left...\right` pair raises
a `ParseError`. Use `\limits` or `\nolimits` with `\mathop`, large operators,
and limit operators to control script placement.

`\kern`, `\mkern`, `\hskip`, and `\mskip` insert an explicit horizontal space.
They take a signed decimal length, optionally in braces, and accept the length
units `pt`, `bp`, `pc`, `mm`, `cm`, `in`, `em`, `ex`, `mu`, `px`, `sp`, `dd`,
`cc`, `nd`, and `nc`. Empty braces as a mandatory size argument are a zero
length, as in `\kern{}`, `\mkern{}`, `\hskip{}`, `\mskip{}`, `\rule{}{}`,
and `\raisebox{}{x}`; whitespace-only braces are invalid. For `\kern`,
`\mkern`, `\hskip`, `\mskip`, `\rule` (including its optional shift and braced
width or height), and `\raisebox`, braced size arguments follow KaTeX's loose
matching: comments are ignored, nested braces and other tokens may surround
the first signed number with a two-letter unit, and trailing tokens do not
change the matched size, so `\kern{1em x}x`, `\kern{1ptx}x`,
`\rule{1%c` + newline + `em}{2pt}`, and `\rule[1ptx]{1em}{2pt}` match KaTeX.
Braced sizes also expand spacing macros like KaTeX before matching: `\,`,
`\thinspace`, `\quad`, `\qquad`, `\enspace`, `\enskip`, `\medspace`,
`\thickspace`, `\negthinspace`, `\negmedspace`, `\negthickspace`, `\:`,
`\;`, `\!`, and `\>` contribute their token text, so `\kern{\,}x`,
`\kern{1\,em}x`, `\kern{\thinspace}x`, `\kern{\enspace}x`,
`\raisebox{\,}{x}`, and `\genfrac{(}{)}{1\,em}{}{a}{b}` match KaTeX.
Since the first signed number with a two-letter unit is taken from the
expanded token text, `\kern{\,1em}x` matches the thin-space expansion while
`\kern{1em\,}x` keeps `1em`. `\char` expands to its `\@char` token form, so
`\kern{\char49 2pt}x` matches `2pt` while `\kern{\char49em}x` rejects,
and `\relax` remains token text, so `\kern{\relax1em}x` and
`\kern{1em\relax}x` match while `\kern{1\relax em}x` rejects. Text groups
use the text-mode spacing expansion, as in
`\text{a\raisebox{\thinspace}{b}c}`. `\hspace{...}` and `\hspace*{...}`
expand through KaTeX's `\@ifstar`, `\@hspacer`, and `\@hspace` macros and
therefore require a braced size in practice; empty or malformed arguments
reject like KaTeX, and the starred form first emits a zero-size rule. Trailing
tokens after a matched braced size follow KaTeX's macro tokenization and can
appear after the space, so `\hspace{1em x}x` emits the 1em space followed by
both `x` tokens, `\hspace*{1em x}x` emits the zero-size rule first,
`\hspace{{1em}{2em}}x` takes the first braced group as the space and renders
`{2em}` after it, and comments or `\relax` after the size stay hidden, as in
`\hspace{1em%c` + newline + `x}x` and `\hspace{1em\relax}x`. In contrast,
`\hspace{\relax1em}`, `\hspace{1.2.3em}x`, and `\hspace{1\,em}x` reject
like KaTeX. A literal braced size argument still accepts a macro whose
expansion begins with a braced group, as in
`\def\a{{1em}}\kern{\a}x`, `\def\a{{{1em}}}\rule{\a}{1pt}x`, and
`\def\a{{1em}}\hspace{{\a}}x`. When a macro token itself stands at an unbraced
size argument and its expansion begins with a braced group (optionally after
spaces or comments), KaTeX rejects that size, and Latech now shares the
rejection with `Invalid size: '{'` at the expanding brace across `\kern`,
`\mkern`, `\hskip`, `\mskip`, `\rule` width and height, `\raisebox`,
`\genfrac` thickness, `\above`, and the `\hspace`, `\hspace*`, `\@hspace`, and
`\@hspacer` forms, including parameterized, nested, `\edef`, `\let`, text-mode,
fraction, script, operator-label, and table-cell expansions. For example,
`\def\a{{1em}}\kern\a x`, `\def\a{{1em}}\hspace{\a}x`, and
`\def\a{{1pt}}\raisebox\a{x}` reject like KaTeX. Unbraced size macros that
expand to plain number tokens follow KaTeX's lookahead token cache for
`\raisebox`, `\rule`, and `\genfrac`. The first size parser expands the macro
and leaves the first following token as lookahead, so
`\def\a{1pt}\raisebox\a{x}`, `\def\a{1pt}\rule\a{1pt}x`, and
`\def\a{1pt}\genfrac{(}{)}\a{a}{b}{c}` reject like KaTeX, as do their
literal forms `\raisebox1pt{x}`, `\rule1pt{1pt}x`, and
`\genfrac{(}{)}1pt{a}{b}{c}`. When the following token is not a braced group,
the lookahead token is shared with the next argument, so examples such as
`\raisebox1pt[2pt]{x}`, `\raisebox1pt 2pt{x}`,
`\def\a{1pt}\raisebox\a[2pt]{x}`, `\def\a{1pt}\rule\a1pt x`,
`\def\a{1ptx}\raisebox\a{x}`, and
`\def\a{1pt\relax}\genfrac{(}{)}\a{0}{a}{b}` match KaTeX's normalized
output, including token-split text and remainder nodes. Unbraced size
scanners also expand spacing macros before matching tokens, as in KaTeX. `\,`,
`\:`, `\;`, `\!`, `\thinspace`, `\medspace`, `\thickspace`, `\negthinspace`,
`\negmedspace`, `\negthickspace`, `\enspace`, `\enskip`, `\quad`, `\qquad`,
and `\>` expand with their math-mode or text-mode tokens before `\raisebox`
and `\rule` consume an unbraced size or following argument. The spacing
macro's leftover tokens share KaTeX's lookahead behavior:
`\raisebox1pt\,{x}`, `\def\a{1pt\,}\raisebox\a{x}`, and
`\def\a{1pt\enspace}\raisebox\a\a{x}` reject like KaTeX, while
`\raisebox1pt\>{x}` keeps the following `x` outside the raised box and
`\rule1pt\>1pt x` parses a `4mu` height and leaves `1pt x` in the list.
`\kern`, `\mkern`, `\hskip`, `\mskip`, `\hspace`, `\rule`, and `\above` keep
spacing macro content after an unbraced size, so `\def\a{1pt\,}\kern\a x`,
`\def\a{1pt\ }\rule{1pt}\a x`, and `\def\a{1pt\,}\above\a x` match KaTeX
across direct, macro, nested alias, `\let`, `\edef`, text, fraction, script,
and wrapper forms. A `\ ` token produced by macro expansion in math mode, or
immediately after a size argument, renders as a no-break space `<mtext>` like
KaTeX, including `\def\a{1pt\ }\kern\a x`, `\kern1pt\ x`, and
`\kern{1pt}\ x`. `mu` widths scale with
script and scriptscript style, and the other units follow the current math
style multiplier. Widths that match TeX space multiples render as the
corresponding Unicode space in `<mtext>`, matching KaTeX. The spacing commands
`\!`, `\:`, `\;`, `\>`, `\thinspace`, `\medspace`, `\thickspace`,
`\negthinspace`, `\quad`, and `\qquad` follow KaTeX's macro expansion behavior,
including scaled script-style widths and scripts attached to an empty base
where KaTeX attaches them there. Expanded text spaces stay distinct through
macro substitution while still acting as whitespace to command argument
scanners, so lengths, color or box arguments, and unbraced spacing commands
consume their boundary spaces like KaTeX, as in
`\def\a{x}\text{a \a \kern1em b}`. `\tiny`, `\sixptsize`, `\scriptsize`, and
`\footnotesize` select the matching tighter `mu` spacing metric, while spacing
inside fractions, scripts, accent labels, stacked labels, and arrows keeps the
enclosing style as in KaTeX: `\tiny\:`, `\scriptsize\:`, `x^{\:}`,
`\frac{\:}{b}`, `\overset{\negmedspace}{a}`, and `\substack\,` match KaTeX's
normalized output. `\,` keeps its legacy raw markup, and bare direct `\ `
keeps its legacy markup outside macro expansion and size lookahead for frozen
differential compatibility; in expressions that require macro expansion, raw
`\ ` renders KaTeX's no-break space `<mtext>`. The internal commands
`\@hspace{...}` and `\@hspacer{...}` are the internal size macros behind
`\hspace` and `\hspace*`, remain callable directly, and reject malformed
sizes like KaTeX.

`\rule[shift]{width}{height}` draws a black rule with
`mathbackground="black"`. A positive shift raises the rule. A negative shift
also sets its `depth`. Rules and explicit spaces accept scripts and scale with
script and scriptscript styles, and work inside text groups as well as math
mode. The optional `[shift]` bracket follows KaTeX's loose size matching for
comments, nested groups, surrounding tokens, and `\relax`, so `\rule[1ptx]`,
`\rule[1em x]`, `\rule[{{1pt}}]`, and `\rule[1%c`+newline+`pt]` match
KaTeX. For zero shift, omit the brackets or use `[0pt]`. Fast Math rejects
`\rule[]{1em}{2pt}` and `\rule[ ]{1em}{2pt}`. An empty width or height
still means zero, as in `\rule{}{2pt}` and `\rule{1em}{}`.

An expression inside the brackets can disappear during macro expansion.
For example, Fast Math still treats the shift in `\def\a{}\rule[\a]{1em}{2pt}`
as zero. KaTeX rejects it.

`\mathllap`, `\mathrlap`, and `\mathclap` overlap their math argument at zero
width using `<mpadded>` and `lspace` offsets, and also work inside text groups.
`\llap`, `\rlap`, and `\clap` apply the same overlap to a text argument.
`\pmb` simulates bold with the KaTeX `text-shadow` style and is also available
in text groups. `\vcenter` wraps its argument in
`<mpadded class="vcenter">`; vertical centering needs a renderer that
interprets that class. `\raisebox{length}{text}` shifts a text group with
`voffset`; its text argument can be a single token without braces. KaTeX
0.19.1 does not parse optional LaTeX height and depth arguments, so a following
bracket is read as that single-token text body and the remaining source stays
in math.
`\reflectbox{text}` and `\mathreflectbox{...}` preserve their content in the
corresponding text or math style. MathML has no horizontal reflection
transform, so the reflected glyphs are not mirrored visually.

## Sizing, verbatim text, and built-in aliases

`\tiny`, `\sixptsize`, `\scriptsize`, `\footnotesize`, `\small`, `\normalsize`,
`\large`, `\Large`, `\LARGE`, `\huge`, and `\Huge` are declarations that wrap
the rest of the current list, group, table cell, or text group in
`<mstyle mathsize="...">`. The size multipliers range from 0.5em to 2.488em.

`\verb|text|` reads verbatim text until a matching delimiter and emits a
monospace `mtext`. Spaces become no-break spaces; the starred form `\verb*|...|`
replaces spaces with the open-box character `␣` (U+2423). TeX commands inside
the body are not interpreted. Unbraced `\verb` works as a single-token math
argument such as `\frac\verb|a|{b}`, `\phantom\verb|a|`, or
`\operatorname\verb|a|`, matching KaTeX. An unterminated `\verb` or a line
break before the closing delimiter raises a `ParseError`.

The built-in macro aliases cover common LaTeX packages: italic capital Greek
(`\varGamma` through `\varOmega`), blackboard letters (`\Bbbk`, `\N`, `\R`,
`\Z`, `\cnums`, `\Complex`, `\natnums`, `\reals`, `\Reals`), roman capital Greek
aliases (`\Alpha`, `\Beta`, `\Chi`, `\Epsilon`, `\Eta`, `\Iota`, `\Kappa`,
`\Mu`, `\Nu`, `\Omicron`, `\Rho`, `\Tau`, `\Zeta`), arrows (`\darr`, `\uarr`,
`\larr`, `\rarr`, `\harr`, and their case variants), `\lang`, `\rang`,
`\alef`, `\alefsym`, `\bull`, `\clubs`, `\diamonds`, `\hearts`, `\spades`,
`\empty`, `\exist`, `\infin`, `\isin`, `\image`, `\real`, `\plusmn`, `\sdot`,
`\sect`, `\sub`, `\sube`, `\supe`, `\thetasym`, `\weierp`, `\copyright`,
`\newline`, `\mathstrut`, `\underbar`, `\bgroup`, `\egroup`, and `\relax`.
These names are part of the initial definition set; `\newcommand` rejects them
as already defined, while `\renewcommand` and `\def` can replace them.
`\textcircled{x}` adds the KaTeX circle accent.

## Matrices and arrays

Use `&` between columns and `\\` between rows. Tables accept empty cells,
ragged rows, and nested tables. Row breaks also accept `\cr`. A `*`
immediately after `\\` is ordinary content, so `a\\*b` starts the next row
with `∗`; `\crcr` raises a `ParseError` like KaTeX.

Matrix cells are centered. Use a starred matrix with `[l]`, `[c]`, or `[r]` to
set the alignment of all columns. For example, `\begin{pmatrix*}[r]1&2\\123&456\end{pmatrix*}`
right-aligns both columns. The unstarred forms treat brackets as cell content.
For script-style cells, replace `matrix` with `smallmatrix` in any of the six
matrix names. The compact forms also accept a star and alignment option.

`array` uses text style and `darray` uses display style. The preamble follows
KaTeX's argument parsing: it may be a braced group or one unbraced `l`, `c`,
`r`, `|`, or `:` token, while an empty, whitespace-only, or comment-only
braced group leaves column alignment unstyled. Inside the preamble, spaces and
comments are ignored, `\relax` is skipped, and macros, `\char`, and `\@char`
expand before column parsing, so `\begin{array}{\relax c}a\end{array}`,
`\begin{array}c a\end{array}`, and `\begin{array}{\@char{99}}a\end{array}`
match KaTeX. A single `|` draws a vertical rule, `||` draws a double rule,
and `:` draws a dashed rule; a preamble containing only rule separators wraps
the table in KaTeX's edge-rule `menclose`. Use `*{3}{c|}` to repeat a column
pattern three times. An empty `@{}` removes the default padding at a column
boundary. Other preamble modifiers raise a `ParseError`.

```tex
\begin{array}{|l|r|r|}
  \hline
  \multicolumn{2}{|c|}{x+y} & z \\
  \cline{2-3}
  1 & 2 & 3 \\
  \hline
\end{array}
```

In arrays, matrices, `cases`, `aligned`, and `gathered` tables, put `\hline`
or `\hdashline` before the first row or after a row break. Full-row rules and
outer column separators use KaTeX's MathML table representation: rule rows
are omitted from the table, interior rules set `rowlines`, and top, bottom, or
outer-edge rules wrap the table in `menclose` instead of drawing empty rule
rows. In arrays and full-size matrices, `\cline{2-3}` is also available as a
partial-rule extension, and `\multicolumn{count}{format}{body}` spans columns
as a whole cell. When an aligned-family environment body contains only rules
and no content row, the table still emits one empty row like KaTeX, covering
`aligned`, `alignedat`, `gathered`, `split`, `align*`, `gather*`, `equation*`,
and `alignat*` with `\hline`/`\hdashline` sequences and comments. Consecutive `\cline` commands draw on the same line. Column
numbers start at one and include both endpoints. `\multicolumn` replaces the
spanned columns with one alignment and optional rules for that row; tables
using `\multicolumn` or `\cline` keep the cell-border rule styling for those
extensions. Extra cells beyond the declared array columns render as additional
columns like KaTeX's non-strict array behavior, including when rules are
present; oversized spans and invalid rule ranges raise a `ParseError`.

Write `\\[2pt]` to add space after a row. The length must be
nonnegative and use `pt`, `bp`, `pc`, `mm`, `cm`, `in`, `em`, or `ex`.
In all tables, a space before the bracket makes it part of the next cell;
comments immediately after `\\` are skipped before the optional bracket.
Use a local definition such as `\renewcommand{\arraystretch}{1.5}` to scale
the minimum row height of arrays and full-size matrices. The factor must be
a positive decimal literal at most 1,000.

## Aligned equations

`cases` allows left-aligned columns in text style with a left brace. `dcases`
uses display style, while `rcases` and `drcases` put the brace on the
right. `gathered` centers one or more columns in display style, and empty
`gathered` and `alignedat` environments emit one empty row like KaTeX.
`aligned`, `alignedat`, `alignat`, and `alignat*` use right-left column pairs
in display style.

`subarray` takes a single-column preamble, either braced or one unbraced token:
`c` centers the column, `l` left-aligns it, and an empty braced preamble keeps
the default alignment. Its cells use script style, and more than one column
raises a `ParseError`.

`alignedat`, `alignat`, and `alignat*` take a positive digit pair count and
add no space between pairs. The count follows KaTeX's single argument: it may
be braced or one unbraced digit token, spaces, comments, and `\relax` inside
braces are ignored, leading zeroes are allowed, and zero or a sign is rejected.
An unbraced count consumes only its first digit token, so
`\begin{alignedat}12a\end{alignedat}` uses count `1` and leaves `2a` in the
cell. For example,
`\begin{alignedat}{2}a&=b &u&=v\\c&=d &x&=y\end{alignedat}` allows up to four
cells per row.

`align`, `align*`, `alignat`, `alignat*`, `split`, `gather`, `gather*`,
`equation`, and `equation*` require display mode and raise a `ParseError`
inline. `align` and `align*` use right-left column pairs, `split` allows at
most one pair, `gather` and `gather*` center cells in display style, and
`equation` and `equation*` keep one display-style row where a top-level `\\`
inserts a newline.

Unstarred `align`, `alignat`, `gather`, and `equation` mark every row with an
equation-number cell by default. Use `\notag` or `\nonumber` to clear that
row's automatic mark, or `\tag{...}` and `\tag*{...}` to mark a specific row.
Starred forms have no automatic marks but accept `\tag`. Tag labels are
text-mode groups and accept the same nested text commands. A top-level `\tag` or one inside an environment without
per-row tag cells, such as `aligned`, `gathered`, or `split`, wraps the whole
expression in a tag table; `\tag` adds parentheses around the label and `\tag*`
does not. Tags require display mode. More than one `\tag` in a tagged row or
top-level expression raises a `ParseError`, and `\notag` or `\nonumber` outside
a tagged row has no effect. The internal commands `\tag@literal{...}` and
`\tag@paren{...}` are accepted directly and produce literal and parenthesized
labels like `\tag*` and `\tag`. Empty labels produce an empty node, or an empty
group between parentheses, and missing arguments or malformed labels reject as
in KaTeX. Scripts after `\notag`, `\nonumber`, or an empty `\html@mathml`
branch attach to an empty row (`\notag^2`, `\html@mathml{a}{}^2`).

`aligned`, `alignedat`, `gathered`, `array`, and `darray` accept their default
centered position and the explicit `[c]` option. The `[t]` and `[b]` positions
and unsupported environment names raise a `ParseError`.

## Commutative diagrams

`CD` requires display mode and raises a `ParseError` inline. Cells and arrows
are implicit: `@>{label}>{label}>` and `@<{label}<{label}<` draw horizontal
right and left arrows, `@=` draws a long equal sign, `@|` draws a double
vertical bar, and `@.` leaves a blank cell. Vertical arrows use `@AAA` and
`@VVV`, with two labels between the repeated letters, as in
`\begin{CD}A @A{top}A{bottom}A B\end{CD}`. A missing arrow label terminator or
an unknown character after `@` raises a `ParseError`.

```tex
\begin{CD}
A @>{f}>> B \\
@VVV @VVV \\
C @>>> D
\end{CD}
```

Even rows hold cells and horizontal arrows; odd rows hold vertical arrows and
empty cells. Rows end with `\\` or `\cr`, and a final row break is
accepted before `\end{CD}`. `\crcr` raises a `ParseError` like KaTeX.
The closing environment name must match `CD`.

## Bra-ket notation

The braket macros expand like their KaTeX definitions. `\bra{x}` and
`\ket{x}` wrap the body in math inner padding with an angle bracket and a
single bar; `\braket{x}` adds both angle brackets. `\Bra`, `\Ket`, `\Braket`,
and `\Set` use stretchy fences and middle bars, while `\set` uses compact
braces and thin spacing.

In `\bra`, `\ket` and `\braket`, a single named operator and its application
symbol sit directly between the fences. A body with multiple atoms, such
as `\braket{\sin\cos}`, keeps its `mrow`. In `\operatorname{a|b}`, an ordinary
bar becomes `∣`. A middle fence supplied by `\Braket` or `\Set` stays `|`.

Bars and double bars inside the body are handled as
in KaTeX: `\braket{a|b}`, `\Braket{x|y}`, `\Set{a||b}`, and `\set{a|b}` all
preserve the expected inner bar or double-bar symbols, with `\Braket` and
`\Set` replacing `|` or `||` by their middle-bar forms. Inside text arguments
to `\bra`, `\ket`, `\braket`, `\Bra`, and `\Ket`, bars stay literal text while
bars inside `$...$` or `\(...\)` math switches keep their math rendering, so
`\braket{\text{a|b}|c}`, `\braket{a|\text{b|c}}`, and
`\braket{\text{a|${b|c}$d}}` match KaTeX. The one-shot `\Set` and `\set`
replacements leave later text bars literal (`\Set{a|\text{b|c}}`), while
`\Braket` and `\Set` still expand their active bar into `\middle` inside a
plain text group and reject there as in KaTeX. Each macro accepts a braced
group or one unbraced token; a missing argument raises a `ParseError`. Scripts
attach to the whole padded bra-ket expression. Braced script bodies such as
`\Set{^2}` and `\set{^2}` attach to an empty script base as in KaTeX, while
script-only or unbraced argument-consuming bodies such as `\Set^2`, `\set^2`,
`\Set\sqrt{x}`, `\set\frac12`, and `\Set\mathop x` raise a `ParseError` as in
KaTeX. The set helpers use style- and size-aware spacing, so `\Set\substack`,
`\Set\substack{x}`, `\Set\tiny`, `\Set\tiny x`, `\set\substack{x}`, and
`\set\tiny x` match KaTeX's normalized MathML, and direct internal
`\bra@set`/`\bra@ket` helper bodies accept their single-command bodies in the
same way. The internal helper control names such as `\@braketbar` and
`\@braketmed` are not exposed as standalone user commands, while `\bra@ket`
and `\bra@set` keep their documented internal helper behavior.

In `\Set{\bf x+y\over z}`, the bold declaration applies to the numerator.
The denominator and the text after the set keep the surrounding font.
This scope also applies inside `\set`, `\Bra`, `\Ket` and `\Braket`.

## Macro tools, aliases, and color shortcuts

`\TextOrMath{text}{math}` selects its first argument inside a text group and
its second argument in math mode, including inside `$...$` or `\(...\)`
within a text group. The selected math tokens join the surrounding expression.
In `\TextOrMath{T}{a+b}^2`, the exponent applies to `b`. Use
`\TextOrMath{T}{{a+b}}^2` to square the sum. A missing or unclosed argument
raises a `ParseError`. The renderer tracks text and math scopes while expanding
macros, including text arguments of `\text`, `\fbox`, `\colorbox`,
`\fcolorbox`, `\raisebox`, `\reflectbox`, and `\tag`.

`\message{...}` and `\errmessage{...}` consume one argument and `\show`
consumes the next token, all producing no MathML and no console output. A
missing `\message` or `\errmessage` argument raises a `ParseError`; `\show`
at the end of input is accepted.

The quote and letter shortcuts `\lq`, `\rq`, `\aa`, and `\AA` expand to
backtick, apostrophe, and ring-accented letters like their KaTeX definitions.
`\angln` adds the actuarial angle around `n`. `\enskip`,
`\negmedspace`, and `\negthickspace` emit the KaTeX spacing values and do not
accept scripts as their base; their text-mode widths match KaTeX as well.
`\simcolon`, `\simcoloncolon`, `\approxcolon`, and `\approxcoloncolon`
join a relation to one or two centered colons.

The 56 KaTeX color shortcuts (`\blue`, `\red`, `\orange`, `\gray`, the
`\blueA`–`\blueE` through `\grayA`–`\grayI` series, `\mintA`–`\mintC`,
`\kaBlue`, and `\kaGreen`) expand to `\textcolor` with their KaTeX palette
colors. They work in math and text groups and can be replaced with local
definitions.

KaTeX's predefined Unicode macro characters are also supported in math mode:
script and fraktur letters such as `ℬ`, `ℰ`, and `ℭ`; the stacked relations
`≘`, `≙`, `≚`, `≛`, `≝`, `≞`, and `≟`; `⟂`, `‼`, `∌`, the corner glyphs
`⌜`, `⌝`, `⌞`, and `⌟`; `©`, `®`, and `⋮`; the colon relations `∷`, `∹`, `≔`,
`≕`, and `⩴`; brackets `⟦`, `⟧`, `⦃`, and `⦄`; `↤`, and `⦵`. They accept
scripts and fonts like their command spellings. In text groups KaTeX rejects
these macro characters except `©`, `®`, and `⋮`; the renderer matches that
rejection and renders `\text{⋮}` and `\text{\vdots}` with the vertical rule.

An optional argument's closing bracket ends the argument. For example,
`\sqrt[\dots]{x}` has no trailing thin space in its index. An explicit
`\,` in `\sqrt[\dots\,]{x}` still adds one, and `\dots]` keeps the
space before the visible bracket.

The AMS dot commands select their glyph from the following token. `\dots`
chooses `\dotsb` before binary or relation symbols, `\dotsi` before integrals,
and `\dotso` otherwise; `\dotsb`, `\dotsm`, `\dotsi`, and `\dotsx` expand to
their KaTeX forms, and `\DOTSB`, `\DOTSI`, and `\DOTSX` produce no output.
`\dotso`, `\dotsc`, and `\cdots` add a thin space before closing delimiters,
punctuation, or `$` where KaTeX does, but not before a comma for `\dotsc`.
In text groups `\dots`, `\dotso`, `\dotsc`, `\dotsx`, and `\ldots` render the
ellipsis; `\dotsb`, `\dotsm`, `\dotsi`, and `\cdots` reject as in KaTeX.
Dot macros also work unbraced as primitive arguments and script bodies, so
`x^\dots`, `x_\dots`, `x^\cdots`, `\sqrt\dots`, `\mathord\dots`,
`\frac\dots2`, `\hat\dots`, `\textcolor{red}\dots`, and `\boxed\dots` match
KaTeX. `\dotsi` expands to its thin-space ellipsis in lists and nonprimitive
arguments, but rejects directly in primitive argument positions such as
`x^\dotsi` and `\sqrt\dotsi` like KaTeX. The internal helpers `\@dotsord` and
`\@dotsispacing` are hidden and reject as user commands; they only appear
during internal dot expansion.

`\tmspace` takes a sign and two braced arguments, as in
`\tmspace+{3mu}{.1667em}` or `\tmspace-{3mu}{.1667em}`. Math mode uses the
scaled `mu` glue and text mode uses the width in `em`, matching KaTeX's
`\mskip` and `\kern` behavior. `\colon` expands to KaTeX's punctuation relation
with its style-dependent kerning. `\relax` is accepted by the math parser and
can receive scripts on an empty base, matching KaTeX's internal-node handling.
Fractions, fonts, math accents, enclosures, text boxes and phantoms accept
an unbraced `\relax`. Enclosures and math accents consume it as one empty
group, so `\cancel\relax x` leaves `x` outside the strike and `\hat\relax^2`
attaches the exponent to the accent over an empty row. Direct arguments
such as `\sqrt\relax`, `\mathop\relax`, `\mathord\relax` and `x^\relax`
still raise a `ParseError`. Empty text boxes (`\fbox{}`), phantoms
(`\phantom{}`) and bold math arguments produce KaTeX's empty nodes.

## Local macros

Define a macro name before its first use in the same expression. Control-word
names use ASCII letters and `@`, matching KaTeX, and ordinary token names are
also accepted as described below. Each render starts with the built-in
commands. Braces, `\begingroup` and `\endgroup`, and table cells limit the
lifetime of a definition. Definitions inside a `\left...\right` pair remain
visible after `\right`, matching KaTeX.

```tex
\newcommand{\coef}[2][n]{\binom{#1}{#2}}
\coef{k} + \coef[m]{k+1}
```

Here `[2]` declares two parameters. The first call uses the default `n` for
`#1`. The second supplies `m`. The value of `#2` is `k` in the first call and
`k+1` in the second. Use `\newcommand` for a fresh name, `\renewcommand` to
replace an existing command, or `\providecommand` to supply a missing one.

`\def` can create or replace a macro. Number its parameters consecutively
from `#1` through at most `#9`. Each undelimited argument consumes one token
or a balanced group. Delimiters match outside nested braces. For example,
`\def\ratio#1,#2;{\frac{#1}{#2}}\ratio {a,b},c;` gives `\frac{a,b}{c}`.
Arguments expand when the replacement uses them. Write `##` for a parameter
marker in a nested definition. Group multi-token macro calls inside arguments
to built-in commands. For example, with `\def\term{xy}`, `\sqrt\term` gives
`\sqrt{x}y`. Write `\sqrt{\term}` to place both letters under the radical.
An indexed root such as `\sqrt[3]\term` already takes the whole expansion.

`\def` is local to the current group. `\gdef` defines globally. `\edef` and
`\xdef` also expand macros while reading the replacement. An undefined control
sequence during that expansion raises a `ParseError`. The commands `\def`,
`\gdef`, `\edef`, `\xdef`, `\let` and `\futurelet` accept repeated `\global`
and `\long` prefixes in either order. For example, `\long\global\def\a{x}`
defines `\a` globally. Braces, groups, and `\begingroup...\endgroup` restore
local definitions when they close, while definitions inside `\left...\right`
remain visible after the closing delimiter like KaTeX.

Macro names are token texts, not only control words, matching KaTeX. `\def[a]{x}`,
`\def1{a}1`, `\def a{x}a`, `\let[a]{x}`, `\futurelet[a]{x}`,
`\newcommand\x y`, `\renewcommand{a}{x}a`, and `\providecommand{a}{x}a`
define and expand ordinary token names, and multi-character control symbols such
as `\{` are accepted by `\def` and `\let`. Prohibited targets (`\`, `{`, `}`,
`$`, `&`, `#`, `^`, `_`, and missing tokens) raise a `ParseError`.
`\newcommand`, `\renewcommand`, and `\providecommand` accept an unbraced
single-token target or body such as `\newcommand\x y`, while `\def` requires a
braced body. A non-control macro expands wherever its token appears, including
inside text groups.

`\let\alias=\target` copies an existing macro definition, including its
parameters, or binds `\alias` to one token. `\let` skips spaces after the
target and accepts an optional `=` followed by an optional space.
Both `\text{\let x y}2` and `\text{\let x = y}2` leave the text group empty.
A bound token keeps its current meaning even if that command is redefined
later. `\futurelet\alias\middle\token` binds `\alias` to
`\token` and leaves `\middle` followed by `\token` in the input, matching TeX
lookahead. A missing right-hand or lookahead token in `\let` or `\futurelet`
is accepted as empty input like KaTeX. Targets may be control words or ordinary
tokens other than the prohibited syntax characters.

Built-in commands can be shadowed by local definitions, including structural
commands such as `\frac`, `\left`, `\begin`, `\color`, and `\text`. `\def`,
`\renewcommand`, `\let`, `\futurelet`, `\edef`, and `\xdef` accept those
targets. `\newcommand` still rejects an existing built-in name, while
`\providecommand` leaves it unchanged, matching KaTeX's defined-name check.
For example, `\renewcommand{\colorbox}{z}\colorbox` renders the letter `z`.
Using `\newcommand` with the same name raises `Already defined \colorbox`.
Definitions inside braces, `\begingroup...\endgroup`, and table cells remain
scoped, and exiting the scope restores the original built-in behavior.
Definitions written inside `\left...\right` are not isolated from the
surrounding scope and remain visible after `\right`, matching KaTeX.

In a primitive definition, a trailing `#` immediately before the replacement
group inserts `{` into the final parameter delimiter and appends the group's
opening token to the replacement. For example,
`\def\a#1#{#1}\a 1{x}` renders `1` followed by the grouped `x`, matching
KaTeX's trailing-token behavior for `\def`, `\edef`, `\gdef`, and `\xdef`.
Zero-parameter bodies retain `#` markers literally rather than rejecting them
at definition time; parsing the expanded body applies the usual character
rules.

`\noexpand` protects the next token during `\edef` and `\xdef`. During
ordinary parsing an expandable command acts like `\relax`. For example,
`a\noexpand\, b` renders the two letters without the thin space that
`a\, b` inserts. A symbol such as `\alpha` still renders, even through
a `\let` alias. A space token that reaches `\noexpand` in expanded text
stays visible.

`\expandafter` reads the next token without expanding it, expands the token
after it once, and puts the first token back in front of that expansion. User
macros and built-in aliases can be expanded this way, including inside
`\edef` and `\xdef`. For example,
`\def\a#1{[#1]}\def\b{y}\expandafter\a\b` gives `[y]`, and
`\expandafter\relax\def\a{x}\a` gives `x`. An undefined control sequence
exposed to that expansion raises a `ParseError`. `\noexpand\expandafter`
behaves like `\relax`.

These expansion controls also follow KaTeX at unbraced argument boundaries.
An unbraced scanned argument consisting of `\expandafter` is empty and expands
the following main-stream token once, while one consisting of `\noexpand` is
empty and leaves following tokens untouched. An unbraced `\show` argument
consumes the argument boundary and expands to the remaining tokens, as in
`\hat\show x y`; `\frac\show x2` and similar missing-argument forms reject.
Unbraced `\nonumber` and `\notag` scanned arguments produce an empty argument
and still clear the current row's automatic tag, while primitive argument
positions such as `\sqrt\nonumber` and `x^\notag` reject like KaTeX. A space
left after a token consumed by `\show` rejects in a primitive argument
position, matching `\sqrt\show x y`, while `\sqrt\show x+y` and `x^\show x y`
render. `\hphantom\show` follows KaTeX's macro expansion with an empty phantom
followed by the remaining visible tokens. Parameterized macros follow the same
boundary behavior, including nested parameterized definitions and argument-
consuming forms such as `\def\a#1{#1\show}\hphantom{\a x} y`,
`\def\a#1{\show}\hphantom{\a x} y`, and
`\def\a#1{\show #1}\text{a \a x b} y`. The last example keeps two
nonbreaking spaces between `a` and `b`. So does
`\def\a#1{\show #1}\text{a \relax \a x b} y`. The space after `\relax`
belongs to the control word. The space after `x` belongs to the text.
This also works with a braced argument such as `\a{x}`.

The `\relax` correction requires a single `\show` in braced text and ASCII
letters or digits for the shown character and both neighbors. Those
conditions alone do not guarantee a space. For example, Fast Math still
joins `a` and `b` in `\text{a\relax\show x b\def\y{y}}` and
`\text{\color{red}a\relax\show x b}`.
Escaped spaces, comments and repeated expansion controls can still
produce different spacing from KaTeX.

When a macro expansion ends in `\show`, `\expandafter`,
or `\noexpand` after `\rule` and its arguments follow, the parser interleaves
the boundary control with rule size parsing like KaTeX:
`\def\a#1{#1\show}\text{a \a \rule{0pt}{0pt} b} y` renders the rule, while
`\def\a#1{#1\expandafter}` and `\def\a#1{#1\noexpand}` before
`\rule{0pt}{0pt}` reject like KaTeX. Braced and unbraced rule sizes, shifted
rules such as `\rule[1pt]{1em}{2pt}`, direct `\rule\show...` forms, nested
definitions, and two-parameter calls follow KaTeX in both modes.

Boundary controls before other argument-consuming commands follow KaTeX too.
When a macro expansion ends in `\show` before a group-taking command, the
argument widens through the rest of the enclosing text or math group:
`\def\a#1{#1\show}\text{a \a \fbox{q} b} y` boxes `q b` and continues the
wider text group with ` y`, while nested groups such as
`\def\a#1{#1\show}\text{a \textbf{\a \fbox{q} b}} y` keep the inner
`\textbf` styling and leave ` y` outside it. This covers `\text`, the text
font commands, `\hbox`, `\reflectbox`, `\phantom`, `\vphantom`,
`\hphantom`, `\smash`, `\underline`, `\sout`, `\fbox`, `\url`, and
`\href`, including parameterized, two-parameter, and nested macro forms.
`\expandafter` and `\noexpand` before `\textcircled` leave its braced
argument intact, while `\hspace`, `\hspace*`, and `\raisebox` reject when a
boundary control reaches a size argument, matching KaTeX's shared rejection
behavior. Missing-argument and enclosing-delimiter forms keep their existing
rejection parity.

The built-in macros include the package logos `\TeX`, `\LaTeX`, and `\KaTeX`,
which render upright text in math and text groups. The macro argument tools
`\@firstoftwo{a}{b}` and `\@secondoftwo{a}{b}` select one argument;
`\@ifnextchar x{a}{b}` looks ahead past spaces without consuming the token;
and `\@ifstar{a}{b}` checks for a trailing star. `\char` creates one character
from a decimal number, `'` octal number, `"` hexadecimal number, or backtick
literal, for example `\char65`, `\char'101`, `\char"41`, and `` \char`x ``. An
out-of-range code point or malformed digit raises a `ParseError`. The internal
`\@char{code}` command accepts a braced decimal code point or one unbraced
token and works in math and text groups; `\@char{65}` renders `A`, while
`\@char65` consumes `6` as code point 6 and leaves `5` in the list. In math
mode, code points `42` (`*`), `45` (`-`), `96` (`` ` ``), and `124` (`|`)
render as `∗`, `−`, `‘`, and `∣` like KaTeX across decimal, octal,
hexadecimal, backtick, and `\@char{...}` forms. In text groups, code point
`32` inserts a no-break space. The characters `*` and `|` stay literal, and
dashes and quotes follow the text ligature rules. Raw Unicode text tokens
also work inside operator labels.

The renderer starts with built-in commands available but allows local
definitions to shadow them, including `\frac`, `\left`, and `\begin`. It does
not support category code changes, `\csname`, or general TeX execution. KaTeX
0.19.1 also rejects `\csname` as an undefined control sequence. Each render
allows up to 4,096 macro calls. A separate work limit bounds intermediate
substitutions and delimiter searches. Both the source and the expanded
expression must fit the input length limit.

## Errors and limits

Unknown commands, malformed arguments and expressions beyond 32,768 UTF-16 code
units or 64 nested parse levels raise a `ParseError`. Its `position` is a
zero-based UTF-16 offset suitable for a browser text field, including the end of
input when a closing token or operand is missing. Errors in substituted tokens
point to the original argument or definition.

Arrays and matrices support up to 1,000 columns. Tables share a limit of
262,144 grid positions per expression. Each table counts its width times
its row count, including horizontal rules. Row spacing is limited to
16,383 TeX points. The limit assumes 10 points per `em` and 4.3 points per
`ex`. The browser uses its actual font metrics to draw relative lengths.

Use the separate LaTech compiler for documents and broader TeX execution.
Unsupported commands and unlisted environments raise a `ParseError`. Full
KaTeX coverage is not implemented: `\csname` and general TeX execution,
lone top-level empty text groups that keep the legacy flattened `mtext` form
(for example `\text{}`, `\text{{}}`, and `\text{\relax}`), unknown combining
marks or combining marks without a base, and other unlisted package-specific,
SVG-only, or enclosing commands remain outside this subset. Raw Unicode
combining-mark handling and precomposed characters outside KaTeX's symbol table
keep their documented fallback behavior. Raw large-operator characters such as
`∑` keep their existing large-operator attributes for frozen differential
outputs. Core built-in command overrides, trailing-token primitive definitions,
raw HTML and `\includegraphics` raw arguments, declaration, spacing, verb, and
braket single-token arguments, empty braced groups inside nonempty text,
text-mode `\rule`, phantom, smash, lap, `\pmb`, sizing, and style declarations,
and unbraced color arguments now follow KaTeX. Unbraced declaration arguments
match across parser commands, while primitive argument positions and unbraced
script bodies reject as in KaTeX. `\text{\textslash}` rejects as an
unsupported text command like KaTeX instead of acting as a legacy extension.
Unbraced text arguments accept spacing controls, declarations, `\vdots`,
`\boxed` with either a braced body or one unbraced math token, and
`\verb` in braced text and unbraced math argument positions. Unbraced scanned
arguments for infix fractions (`\over`, `\atop`, `\choose`, `\brace`, `\brack`),
`\not`, and `\bmod` now follow KaTeX, producing empty fractions, standalone
combining slashes with font and class overlays, and style-aware modular
spacing in fractions such as `\frac\bmod2`, `\frac{a\bmod b}{2}`, and
`\mod{a\over b}`; `\@char`
also accepts one unbraced token so `\@char65` matches KaTeX.
Bracket-like unbraced arguments for `\cfrac`, `\overbracket`, and
`\underbracket` follow the same single-token rule, infix operands keep
operator fragments and surrounding-style spacing, `\not` keeps a separate
slash before named operators, and table row breaks treat `\\*` as a normal
row break with `*` content, honor comments before optional spacing, and
reject `\crcr` like KaTeX. `\Set`, `\set`,
and internal `\bra@set`/`\bra@ket` bodies now use style- and size-aware spacing,
including `\Set\substack`, `\Set\tiny x`, and `\set\tiny x`; their internal
helper names are not exposed directly, and math-class bodies such as
`\Set\mathop x` reject like KaTeX. `\substack\relax` emits an empty table as in
KaTeX. `\DeclareMathOperator` and optional default arguments for
`\newcommand` remain package extensions that KaTeX 0.19.1 rejects. Macro expansions that produce boundary controls now match KaTeX across scanned
and primitive argument positions, text groups, operators, tagged rows,
`\hphantom`, and `\href`/`\url` arguments, including parameterized and nested
macro definitions, widening, direct literal raw `\url{a\show}` forms, and
shared rejection forms. Boundary controls around trusted commands also match
KaTeX across the raw groups of `\htmlClass`/`\htmlId`/`\htmlStyle`/`\htmlData`,
the optional bracket and source of `\includegraphics`, and the parsed body
arguments, including text styling and empty-body `mrow` grouping. General TeX
execution, `\csname`, category code
changes, and arbitrary expansion quirks beyond the documented `\noexpand`,
`\expandafter`, trailing-token definitions, and boundary controls remain
unsupported. Adjacent text commands merge into one `mtext` node where KaTeX
does. Adjacent URL `mtext` nodes also merge with each other and with adjacent
same-variant monospace text or `\verb` runs, even when a macro expansion
duplicates the URL command, so `\def\u{\url{ab}}\u\u`,
`\def\u{\url{a%c` + newline + `b}}\u\u`, and
`\text{\url{ab}\url{cd}}` render one `mtext` node with the first URL's
attributes. Other adjacent text groups duplicated by a macro expansion keep
separate `mtext` nodes for frozen differential compatibility. Generalized
fraction math delimiters, style arguments, and size
parsing now follow KaTeX, including looser braced sizes and unbraced thickness
lookahead behavior. Internal `\tag@literal`/`\tag@paren` commands, empty tag
labels, and missing tag arguments now follow KaTeX; `cases` environments accept
more than two columns and `subarray` accepts an unbraced single-column
preamble. Array and `darray` preambles accept KaTeX's empty and unbraced
single-token forms with macro/character expansion and ignored `\relax`, extra
array cells render beyond the declared columns, and `alignedat`/`alignat`
accept one unbraced count digit while rejecting signs, zero, and empty or
non-digit counts. Definitions inside `\left...\right` now remain visible after the
closing delimiter like KaTeX. `\dddot`/`\ddddot`, grouped `\not`, multi-token
phantom bodies, braced multi-token modular arguments, relation and integral
script placement, empty-row scripts after `\notag`/`\nonumber`/`\html@mathml`,
escaped control-symbol classes, text `\ordinarycolon` and ignored tag controls,
multi-column `gathered` rows, and empty `gathered`/`alignedat` rows now follow
KaTeX. `\mod`, `\pmod`, and `\pod` now expand as KaTeX macros, including
unbraced primitive arguments such as `\pod\frac12` and `\pod\text{ab}` and
script-only forms such as `\mod^2`, `\pod^2`, and `\pmod^2`; `\Set` and `\set`
reject script-only and unbraced argument-consuming bodies as in KaTeX, and
text-only control sequences inside `\operatorname` labels reject unless wrapped
in `\text`. Unbraced argument positions now match KaTeX for post-baseline
spacing commands, internal `\@char`/`\@binrel` helpers, trusted commands, and
dot macros across primitive and scanned argument positions, including
`\sqrt\enskip`, `\mathord\enskip`, `x^\enskip`, `\hat\@binrel{x}{y}`,
`\boxed\@char{65}`, and `x^\dots`. Unbraced argument positions now also match
KaTeX for `\expandafter`, `\noexpand`, `\show`, `\nonumber`, and `\notag`
across scanned commands, primitive positions, text arguments, operator labels,
`\mathchoice`, `\genfrac`, `\hphantom`, and tagged rows, including
`\frac\expandafter x2`, `\def\a{y}\frac\expandafter\a2`, `\hat\show x`,
`\frac2\show x`, `\text\show`, `\text{\show x}`, `\overset{a}\nonumber`, and
`\begin{align}\text{a\nonumber b}\end{align}`. Macro expansions that produce
boundary controls now follow KaTeX across scanned and primitive arguments,
text groups, operator labels, tagged rows, `\hphantom`, and the body
arguments of `\href` and `\url`: `\def\a{\show}\hat\a x` and
`\def\a{\show}\hat\a x y` widen to the remaining stream,
`\def\a{\show}\frac2\a` and `\def\a{\show}\text\a x` match their
direct forms, `\def\a{\show}\hphantom\a x` keeps the empty phantom beside
the widened tail, `\def\a{\nonumber}\text\a` and
`\def\a{\notag}\text\a` render an empty row, and `\text{\expandafter}`
renders an empty row as well. Parameterized macros extend this parity to
`\def\a#1{#1\show}\hphantom{\a x} y`,
`\def\a#1{\show}\hphantom{\a x} y`, nested definitions,
`\def\a#1{\show #1}\text{a \a x b} y`, `\textbf` and other text
arguments, and direct literal URL forms such as `\url{a\show}`,
`\url{a\expandafter} y`, `\url{a\noexpand} y`, `\url{a\nonumber} y`,
`\url{a\dots b}`, and `\text{\url{a\show}} y`. Missing-argument and
enclosing-delimiter forms
reject like KaTeX, including `\def\a{\show}\frac\a2` and
`\def\a{\show}{\hat\a x}`. `\def\a{\noexpand}\substack\a` and
`\substack{\noexpand}` reject, while `\substack{\nonumber}` and
`\substack{\relax}` emit an empty table. `\noexpand` also makes `\\`,
`\,`, `\begin`, `\end`, and `\hline` behave like `\relax`, so
`\def\a{\noexpand}\begin{matrix}a&b\a\\c&d\end{matrix}` keeps its
columns in one row. Older unbraced argument combinations that
previously rendered in the frozen baseline keep that output for differential
compatibility, such as `\hat\frac12`, `\sqrt\mathord{x}`, and `x^\sum`.
`\arraystretch`
remains a documented extension for table row stretching rather than a
standalone KaTeX command. The optional centered `[c]` position
on `aligned` and `gathered` remains a Latech extension. Frozen script grouping
for horizontal braces and box commands can also differ for unbraced `\relax`,
as in `\underbrace\relax^2` and `\phantom\relax^2`, and for nonempty frozen
arguments. Frozen fraction style placement for movable large operators in
infix fractions keeps the existing differential output. Raw `|`, `\|`, `\%`,
and `\_` keep their legacy frozen markup in direct expressions instead of
KaTeX's upright bar or ord classification, while expressions that require
macro expansion now render them as KaTeX's upright `mi` atoms across groups,
arguments, scripts, fonts, operator labels, tables, and trusted command bodies.
Unbraced `,` keeps its legacy `<mo>` markup without KaTeX's separator
attribute, and direct raw `\,` and `\ ` spacing markup remains for differential
compatibility; macro-expanded `\ ` matches KaTeX's no-break space. Math-mode
`\char` and `\@char` outputs map `*`, `-`, `` ` ``, and `|` to `∗`, `−`, `‘`,
and `∣` like KaTeX. Text groups apply the same ligatures to literal and
encoded characters. Raw `/`,
`"`, and `@` now render as upright `mi` tokens like KaTeX. Direct standalone
literal `.` tokens outside dot-command expressions keep the exploratory frozen
`<mo>` markup for differential compatibility, while macro-expanded standalone
dots render as KaTeX's `<mi mathvariant="normal">.</mi>` across ordinary
lists, groups, arguments, scripts, accents, fractions, roots, fonts, operators,
boxes, delimiters, and trusted image or URL paths. Direct trailing-dot groups now merge the trailing
dot and following numbers or punctuation with KaTeX across groups, whitespace,
comments, `\relax`, scripts, fonts, and containers, as in `1.{2}3`, `1.{.}2`,
`1.{,}2`, `1.{2}.3`, `1.{2.3}4`, `1.2.{3}4`, `1. {2}3`, `1.%c` + newline +
`{2}3`, `\mathbf{1.{2}3}`, and `\frac{1.{2}3}{4}`, and operator fragments
after a trailing dot keep KaTeX's separate number and fragment nodes, as in
`1.{\operatorname{.}}2` and `1.{\sin}2`. Direct decimal or comma punctuation
grouping across groups such as `1.2.3`, `1{.}2`, and `1{,}2` remains an
exploratory frozen parity difference, while macro-expanded expressions merge
those numbers and punctuation with KaTeX across groups, comments, `\relax`,
`\char`, math-class and font wrappers, braced commas, scripts, `\not`
overlays, tables, and trusted command bodies. Operator fragments returned by
`\html@mathml` and operator fragments inside braced groups now splice into
enclosing lists, scripts, and arguments without an extra `mrow`, matching
KaTeX across lists, wrappers, tables, and macro-expanded contexts, and those
fragment boundaries stop number-punctuation merging in macro-expanded
expressions. Unlisted internal-command boundary
interactions remain outside the documented subset. Macro-expanded braced
groups in unbraced size
arguments now reject like KaTeX across the documented spacing, rule, raisebox,
genfrac, above, and hspace macros, while literal braced size arguments keep
accepting nested macro braces. Built-in spacing macros and local spacing
expansions now expand inside URL arguments, including `\url{a\,b}` and
`\text{\url{a\,b}}`. Unbraced size arguments and nested URL `%` comments
now follow KaTeX's lookahead and token-scanning behavior, including
plain-number macros, literal unbraced forms, optional and spaced following
arguments, scanned text and math contexts, and unterminated-comment
rejections. Two-macro expansion stacks with trailing tokens now also follow
KaTeX for unbraced `\raisebox` sizes and `\genfrac` thicknesses, including
nested and trailing-token definitions such as
`\def\a{1ptx}\raisebox\a\a{x}`, `\def\b{2em}\def\a{1ptx}\raisebox\a\b{x}`,
`\def\a{1ptx}\genfrac{(}{)}\a\a{0}{a}{b}`, and
`\def\a{1pt\relax}\raisebox\a\a{x}`. Percent comments inside macro parameter
arguments preserve the whitespace after the comment newline, so
`\def\u#1{\url{#1}}\u{a%c` + newline + ` b}` renders `a b`, and comments before
a control word in pre-scanned command arguments are removed, so
`\frac{\url%c` + newline + `\alpha}{2}` renders URL `\alpha`. Comments end only
at a line feed, so carriage returns inside comments follow KaTeX across math,
text, definitions, arguments, sizes, tables, colors, and URL scans. Adjacent
URL `mtext` nodes now merge across math, text, and macro-expanded forms.
Unbraced size arguments now follow spacing-macro expansion and shared
lookahead in `\raisebox`, `\rule`, `\kern`, `\hspace`, and `\above`, including
macro bodies such as `\def\a{1pt\,}\raisebox\a\a{x}`. Leading comment
whitespace at the start of macro parameters, the frozen direct standalone
literal `.` markup, frozen direct decimal or comma grouping such as `1.2.3`,
`1{.}2`, and `1{,}2`, raw unbraced comma and direct frozen raw
spacing/control-symbol markup, and other arbitrary expansion interactions
beyond the documented controls remain outside the documented subset. Native
MathML spacing and glyph metrics can vary by browser and installed math fonts.

## Feature checks

Build the package first. From `packages/latech-fast-math`, run both the Blood
and original Node feature suites.

```sh
npm test
```

The individual commands are `npm run test:blood` and `npm run test:features`.
The latter checks normalized MathML, parse errors, limits, and expanded symbol
coverage. It stops at the first remaining discrepancy. To compare parity inputs
against a local KaTeX 0.19.1 `dist/katex.mjs`, pass its path.

```sh
node bench/features.mjs /path/to/katex/dist/katex.mjs
```

The comparison normalizes wrappers the two renderers express differently,
checks display-only environments and tags in display mode, verifies shared
rejection cases, and reports mismatches with both normalized trees.
`\def\a#1{\show}\text{a \a x} y` now renders two nonbreaking spaces
between `a` and `y`, matching KaTeX. The first mismatch occurs at index
21066 (zero-based). In `\def\a#1#2{#1#2\show}\text{q \a x \rule[ 1pt ]{1em}{2pt} r} y`,
Fast Math omits the text `2pt` after the rule. A separate
[diagnostic run](https://github.com/leanderriefel/latech/blob/main/docs/BLOOD-SCRIPTS.md#fast-math-comparison)
continued through the full list. Normalized MathML matched for 55,377 of
56,662 expression and mode pairs. This comparison checks tree structure
and text. Font attributes can still differ.

Fast Math rejected 5,809 of the 6,367 expression and mode pairs that KaTeX
rejected. The remaining 558 still render.

## Build the local benchmark controller

From the repository root, build the npm distribution and the separate
Blood module that supplies inputs, trial order, calibration and statistics.

```sh
blood run latech.scripts.web.main -- build fast
blood build latech-fast-bench --target wasm32 --emit cdylib -o target/latech-fast-math-benchmark/bench.wasm
blood test packages/latech-fast-math/bench/src --engine native
cd packages/latech-fast-math
node bench/benchmark.mjs /path/to/katex/dist/katex.mjs
```

The benchmark module stays outside the npm distribution. The Node host
runs fresh processes for cold imports and alternates the two renderers
over 21 pairs for each warm workload. It times only npm calls and output
consumption within a batch. Blood computes each batch size and the median
and nearest-rank p95 from the raw times. Run the same build before the
differential and browser checks below.

## Compare two Fast Math builds

Before editing the renderer, build the package and save `dist/index.js` as
`baseline.mjs` in a separate directory. Copy `dist/fast-math.wasm` alongside
it. Rebuild after the change. From the package directory, run the comparison
with the saved module.

```sh
node bench/differential.mjs /path/to/baseline.mjs
```

The script requires every input that rendered with the baseline to keep
byte-identical MathML in both display modes and hashes those outputs into the
frozen `mathml` digest. Baseline-rejected inputs that now render are reported
separately through `newlyRendered` and `newMathml`; remaining parse errors are
hashed in `errors`. It covers the benchmark corpus, resource limits, and
deterministic combinations of macros, tables, scripts, and malformed input.

## Compare MathML in local browsers

Build the package as above. Supply a trusted local KaTeX 0.19.1 package
directory containing `package.json` and `dist/katex.mjs`. From
`packages/latech-fast-math`, choose a new HTML filename in an existing
directory outside the package.

```sh
node bench/browser.mjs /path/to/node_modules/katex /tmp/fast-math.html
```

Open the file directly in each browser on the same machine. The file embeds
both modules and runs offline. Keep the tab in front, use the same zoom and
window size, and run one browser at a time. Select **Save measurements and
sources** after each run. Keep each JSON file with its browser version.

The page checks both public rendering methods on all 160 inputs.
KaTeX emits a thin space (U+2009) as a text node in the DOM and wraps it
in `mtext` in the string output. The comparison counts both forms as the
same character in the same position.
It reports first calls on fresh module imports separately from warm calls.
The JSON includes the exact inputs, exclusions, module hashes, normalized
MathML, sample order and raw times. A mismatch stops the comparison and
leaves the error available for download.

See the [browser measurements](https://github.com/leanderriefel/latech/blob/main/docs/PERFORMANCE.md#fast-math-in-browsers)
for the scope and timing method.

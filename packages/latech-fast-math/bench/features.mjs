import { deepStrictEqual, ok } from "node:assert/strict";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { ParseError, render, renderToString } from "../dist/index.js";

const INLINE = '<math xmlns="http://www.w3.org/1998/Math/MathML">';
const DISPLAY = '<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">';
let checks = 0;

function expectMath(source, body, options) {
  const actual = renderToString(source, options);
  const expected = (options?.displayMode ? DISPLAY : INLINE) + body + "</math>";
  checks++;
  deepStrictEqual(actual, expected, source);
}

function expectError(source, message, position, options) {
  let caught;
  try {
    renderToString(source, options);
  } catch (error) {
    caught = error;
  }
  checks++;
  ok(caught instanceof ParseError, "Expected ParseError for " + JSON.stringify(source));
  deepStrictEqual(
    { name: caught.name, message: caught.message, position: caught.position },
    { name: "ParseError", message, position },
    source,
  );
}

const validSources = [
  String.raw`\mathbf{x}^2+\boldsymbol{\alpha}`,
  String.raw`\mathbb{R}\mathcal{F}\mathfrak{g}`,
  String.raw`\mathbf{2x\alpha}`,
  String.raw`\mathbf{\sin x}+\mathbb{\frac{a}{b}}`,
  String.raw`\rm x+\bf y`,
  String.raw`\mathbf{\text{hi}}`,
  String.raw`\boldsymbol{x+y}`,
  String.raw`\boldsymbol{2}`,
  String.raw`\boldsymbol{\hat x}`,
  String.raw`\mathsfit{x}`,
  String.raw`\mathnormal{x}`,
  String.raw`\bold{x}+\Bbb{R}+\frak{g}`,
];

expectMath(String.raw`\mathbf{x}^2+\boldsymbol{\alpha}`,
  '<msup><mrow><mi mathvariant="bold">x</mi></mrow><mn>2</mn></msup>' +
  '<mo>+</mo><mi mathvariant="bold-italic">α</mi>');
expectMath(String.raw`\mathbb{R}\mathcal{F}\mathfrak{g}`,
  '<mrow><mi mathvariant="double-struck">R</mi></mrow>' +
  '<mrow><mi mathvariant="script">F</mi></mrow>' +
  '<mrow><mi mathvariant="fraktur">g</mi></mrow>');
expectMath(String.raw`\mathbf{2x\alpha}`,
  '<mrow><mn mathvariant="bold">2</mn><mi mathvariant="bold">x</mi>' +
  '<mi mathvariant="bold">α</mi></mrow>');
expectMath(String.raw`\mathbf{\sin x}+\mathbb{\frac{a}{b}}`,
  '<mrow><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mi mathvariant="bold">x</mi></mrow>' +
  '<mo>+</mo><mrow><mfrac><mrow><mi mathvariant="double-struck">a</mi></mrow>' +
  '<mrow><mi mathvariant="double-struck">b</mi></mrow></mfrac></mrow>');
expectMath(String.raw`\rm x+\bf y`,
  '<mi mathvariant="normal">x</mi><mo>+</mo><mi mathvariant="bold">y</mi>');
expectMath(String.raw`\mathbf{\text{hi}}`, "<mrow><mtext>hi</mtext></mrow>");
expectMath(String.raw`\boldsymbol{x+y}`,
  '<mi><mrow><mi mathvariant="bold-italic">x</mi><mo>+</mo>' +
  '<mi mathvariant="bold-italic">y</mi></mrow></mi>');
expectMath(String.raw`\boldsymbol{2}`, '<mi mathvariant="bold">2</mi>');
expectMath(String.raw`\boldsymbol{\hat x}`,
  '<mi><mover accent="true"><mi mathvariant="bold-italic">x</mi>' +
  '<mo stretchy="false">^</mo></mover></mi>');
checks += 3;
deepStrictEqual(renderToString(String.raw`\bold{x}`), renderToString(String.raw`\mathbf{x}`));
deepStrictEqual(renderToString(String.raw`\Bbb{R}`), renderToString(String.raw`\mathbb{R}`));
deepStrictEqual(renderToString(String.raw`\frak{g}`), renderToString(String.raw`\mathfrak{g}`));
checks += 3;
deepStrictEqual(renderToString(String.raw`\bm{x+y}`), renderToString(String.raw`\boldsymbol{x+y}`));
deepStrictEqual(renderToString(String.raw`\mathscr{L}`), renderToString(String.raw`\mathcal{L}`));
deepStrictEqual(renderToString(String.raw`\mathsfit{x}`),
  INLINE + '<mrow><mi mathvariant="sans-serif-italic">x</mi></mrow></math>');
checks += 1;

expectMath(String.raw`a+\displaystyle\frac12`,
  '<mi>a</mi><mo>+</mo><mstyle scriptlevel="0" displaystyle="true">' +
  "<mfrac><mn>1</mn><mn>2</mn></mfrac></mstyle>");
expectMath(String.raw`{\scriptstyle x}^2`,
  '<msup><mrow><mstyle scriptlevel="1" displaystyle="false"><mi>x</mi></mstyle></mrow><mn>2</mn></msup>');
expectMath(String.raw`\displaystyle\sum_{i=1}^n i`,
  '<mstyle scriptlevel="0" displaystyle="true"><munderover>' +
  '<mo form="prefix" largeop="true" movablelimits="false">∑</mo>' +
  '<mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover><mi>i</mi></mstyle>');
expectMath(String.raw`\displaystyle\sum_{i=1}^n x_i`,
  '<mstyle scriptlevel="0" displaystyle="true"><munderover>' +
  '<mo form="prefix" largeop="true" movablelimits="false">∑</mo>' +
  '<mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>' +
  "<msub><mi>x</mi><mi>i</mi></msub></mstyle>", { displayMode: true });
expectMath(String.raw`\mathchoice{\displaystyle a}{b}{c}{d}`, "<mi>b</mi>");

expectMath(String.raw`\textbf{a b}`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">b</mtext></mrow>');
expectMath(String.raw`\texttt{a b}^2`,
  '<msup><mrow><mtext mathvariant="monospace">a</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="monospace">b</mtext></mrow><mn>2</mn></msup>');
expectMath(String.raw`\textbf{ a }`,
  '<mrow><mtext>\u00a0</mtext><mtext mathvariant="bold">a</mtext>' +
  "<mtext>\u00a0</mtext></mrow>");
expectMath(String.raw`\textrm{a b}`, "<mtext>a&#160;b</mtext>");
expectMath(String.raw`\text{A \& B}`, "<mtext>A&#160;&amp;&#160;B</mtext>");
expectMath(String.raw`\emph{hi}`, '<mtext mathvariant="italic">hi</mtext>');
expectMath(String.raw`\textbf{}`, "<mrow></mrow>");

expectMath(String.raw`\text{a \textbf{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mtext mathvariant="bold">b</mtext>' +
  "<mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\textbf{a \textit{b} c}`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold-italic">b</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">c</mtext></mrow>');
expectMath(String.raw`\text{a \textnormal{b} c}`, "<mtext>a&#160;b&#160;c</mtext>");
expectMath(String.raw`\emph{a \emph{b} c}`,
  '<mrow><mtext mathvariant="italic">a</mtext><mtext>&#160;b&#160;</mtext>' +
  '<mtext mathvariant="italic">c</mtext></mrow>');
expectMath(String.raw`\text{a \textcolor{red}{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mstyle mathcolor="red"><mtext>b</mtext></mstyle>' +
  "<mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \color{red}b c}`,
  '<mrow><mtext>a&#160;</mtext><mstyle mathcolor="red">' +
  "<mtext>b&#160;c</mtext></mstyle></mrow>");
expectMath(String.raw`\text{a \color{red}b \color{blue}c}`,
  '<mrow><mtext>a&#160;</mtext><mstyle mathcolor="red"><mtext>b&#160;</mtext>' +
  '<mstyle mathcolor="blue"><mtext>c</mtext></mstyle></mstyle></mrow>');
expectMath(String.raw`\text{a \colorbox{yellow}{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mpadded width="+6pt" height="+6pt" lspace="3pt" ' +
  'voffset="3pt" mathbackground="yellow"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>b</mtext></mstyle></mpadded><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \fbox{b} c}`,
  '<mrow><mtext>a&#160;</mtext><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>b</mtext></mstyle>' +
  "</menclose><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \raisebox{2pt}{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mpadded voffset="2pt">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>b</mtext></mstyle>' +
  "</mpadded><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \reflectbox{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>b</mtext></mstyle><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \sout{b} c}`,
  '<mrow><mtext>a&#160;</mtext><menclose notation="horizontalstrike">' +
  "<mtext>b</mtext></menclose><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \textcircled{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mover accent="true"><mtext>b</mtext><mo>◯</mo>' +
  "</mover><mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a \underline{b} c}`,
  '<mrow><mtext>a&#160;</mtext><munder accentunder="true"><mtext>b</mtext>' +
  '<mo stretchy="true">‾</mo></munder><mtext>&#160;c</mtext></mrow>');
expectMath(String.raw`\text{a \hbox{b} c}`,
  '<mrow><mtext>a&#160;</mtext><mrow><mtext>b</mtext></mrow>' +
  "<mtext>&#160;c</mtext></mrow>");
expectMath(String.raw`\text{a $b+c$ d}`,
  '<mrow><mtext>a&#160;</mtext><mstyle scriptlevel="0" displaystyle="false">' +
  "<mi>b</mi><mo>+</mo><mi>c</mi></mstyle><mtext>&#160;d</mtext></mrow>");
expectMath(String.raw`\text{a \(b+c\) d}`,
  '<mrow><mtext>a&#160;</mtext><mstyle scriptlevel="0" displaystyle="false">' +
  "<mi>b</mi><mo>+</mo><mi>c</mi></mstyle><mtext>&#160;d</mtext></mrow>");
expectMath(String.raw`\text{a \textbf{b c} d}`,
  '<mrow><mtext>a&#160;</mtext><mrow><mtext mathvariant="bold">b</mtext>' +
  '<mtext>\u00a0</mtext><mtext mathvariant="bold">c</mtext></mrow>' +
  "<mtext>&#160;d</mtext></mrow>");
expectMath(String.raw`\textbf{a \fbox{b c} d}`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0</mtext>' +
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false"><mrow>' +
  '<mtext mathvariant="bold">b</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">c</mtext></mrow></mstyle></menclose>' +
  '<mtext>\u00a0</mtext><mtext mathvariant="bold">d</mtext></mrow>');
expectMath(String.raw`\text{a \'{e} b}`,
  '<mrow><mtext>a&#160;</mtext><mover accent="true"><mtext>e</mtext><mo>ˊ</mo>' +
  "</mover><mtext>&#160;b</mtext></mrow>");
expectMath(String.raw`\text{a \i\j\ss}`, "<mtext>a&#160;ıȷß</mtext>");
expectMath(String.raw`\text{a \textbf b}`,
  '<mrow><mtext>a&#160;</mtext><mtext mathvariant="bold">b</mtext></mrow>');
expectMath(String.raw`\text{\bf c}`, '<mtext mathvariant="bold">c</mtext>');
expectMath(String.raw`\text{\sf c}`, '<mtext mathvariant="sans-serif">c</mtext>');
expectMath(String.raw`\text{a \bf c \it d}`,
  '<mrow><mtext>a&#160;</mtext><mrow><mtext mathvariant="bold">c</mtext>' +
  '<mtext>\u00a0</mtext><mtext mathvariant="italic">d</mtext></mrow></mrow>');
expectMath(String.raw`\textbf{a {b c} d}`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0</mtext><mrow>' +
  '<mtext mathvariant="bold">b</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">c</mtext></mrow><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">d</mtext></mrow>');

expectMath(String.raw`\textcolor{red}{x+y}`,
  '<mstyle mathcolor="red"><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mstyle>');
expectMath(String.raw`\color{blue}x+y`,
  '<mstyle mathcolor="blue"><mi>x</mi><mo>+</mo><mi>y</mi></mstyle>');
expectMath(String.raw`{\color{red}x}+y`,
  '<mrow><mstyle mathcolor="red"><mi>x</mi></mstyle></mrow><mo>+</mo><mi>y</mi>');
expectMath(String.raw`\textcolor{aabbcc}{x}`,
  '<mstyle mathcolor="#aabbcc"><mrow><mi>x</mi></mrow></mstyle>');
expectMath(String.raw`\colorbox{yellow}{a b}`,
  '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" mathbackground="yellow">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>a&#160;b</mtext></mstyle></mpadded>');
expectMath(String.raw`\fcolorbox{red}{blue}{x}`,
  '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" ' +
  'style="border: 0.04em solid red" mathbackground="blue">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>x</mtext></mstyle></mpadded>');
expectMath(String.raw`\boxed{x+y}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true">' +
  "<mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mstyle></menclose>");
expectMath(String.raw`\cancel{x+y}`,
  '<menclose notation="updiagonalstrike"><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></menclose>');
expectMath(String.raw`\xcancel{\frac12}^2`,
  '<msup><menclose notation="updiagonalstrike downdiagonalstrike">' +
  "<mrow><mfrac><mn>1</mn><mn>2</mn></mfrac></mrow></menclose><mn>2</mn></msup>");
expectMath(String.raw`\fbox{a b}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>a&#160;b</mtext></mstyle></menclose>");
expectMath(String.raw`\phase{x}`,
  '<menclose notation="phasorangle"><mrow><mi>x</mi></mrow></menclose>');

expectMath(String.raw`\overset{a}{b}`,
  "<mi><mover><mo><mi>b</mi></mo><mrow><mi>a</mi></mrow></mover></mi>");
expectMath(String.raw`\overset{a}{\le}`,
  '<mo><mover><mo><mo stretchy="false">≤</mo></mo><mrow><mi>a</mi></mrow></mover></mo>');
expectMath(String.raw`\underset{x}{\max}`,
  '<mi><munder><mo><mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  'max</mi><mo lspace="0" rspace="0.166667em">\u2061</mo></mo>' +
  "<mrow><mi>x</mi></mrow></munder></mi>");
expectMath(String.raw`\stackrel{a}{=}`,
  "<mo><mover><mo><mo>=</mo></mo><mrow><mi>a</mi></mrow></mover></mo>");

expectMath(String.raw`\bigl\langle x\bigr\rangle`,
  '<mo fence="true" stretchy="true" minsize="1.2em" maxsize="1.2em">⟨</mo>' +
  '<mi>x</mi><mo fence="true" stretchy="true" minsize="1.2em" maxsize="1.2em">⟩</mo>');
expectMath(String.raw`\Big.`,
  '<mo fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em"></mo>');
expectMath(String.raw`\bigm|`,
  '<mo fence="false" stretchy="true" minsize="1.2em" maxsize="1.2em">∣</mo>');

expectMath(String.raw`a\pmod{n^2}`,
  '<mi>a</mi><mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow>' +
  '<mspace width="0.3333em"></mspace><msup><mi>n</mi><mn>2</mn></msup>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo>');
expectMath(String.raw`a\bmod b`,
  '<mi>a</mi><mtext>\u200a</mtext><mo lspace="0.22em" rspace="0.22em">' +
  '<mrow><mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow></mo><mtext>\u200a</mtext><mi>b</mi>');
expectMath(String.raw`\scriptstyle a\mod b`,
  '<mstyle scriptlevel="1" displaystyle="false"><mi>a</mi><mspace></mspace>' +
  '<mspace width="0.7807em"></mspace><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow>' +
  '<mspace width="0.1952em"></mspace><mspace width="0.1952em"></mspace><mi>b</mi></mstyle>');
expectMath(String.raw`a\pod x`,
  '<mi>a</mi><mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo><mi>x</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo>');
expectMath(String.raw`a\pmod b^2`,
  '<mi>a</mi><mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow>' +
  '<mspace width="0.3333em"></mspace><mi>b</mi>' +
  '<msup><mo stretchy="false" lspace="0" rspace="0">)</mo><mn>2</mn></msup>');
expectMath(String.raw`\bmod^2`,
  '<mtext>\u200a</mtext><mo lspace="0.22em" rspace="0.22em">' +
  '<mrow><mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow></mo><msup><mtext>\u200a</mtext><mn>2</mn></msup>');

expectMath(String.raw`\not\le`, '<mo stretchy="false">≰</mo>');
expectMath(String.raw`\not x^2`,
  '<mi mathvariant="normal"≯</mi><msup><mi>x</mi><mn>2</mn></msup>');
expectMath(String.raw`\not\not=`, '<mi mathvariant="normal"≯̸</mi><mo>=</mo>');
expectMath(String.raw`\not{}`, '<mi mathvariant="normal"≯</mi><mrow></mrow>');

expectMath(String.raw`\square+\blacksquare+\measuredangle+\therefore`,
  '<mi>□</mi><mo>+</mo><mi>■</mi><mo>+</mo><mi>∡</mi><mo>+</mo>' +
  '<mo stretchy="false">∴</mo>');
expectMath(String.raw`\nsubseteq+\nleq+\owns+\eqsim`,
  '<mo stretchy="false">⊈</mo><mo>+</mo><mo stretchy="false">≰</mo><mo>+</mo>' +
  '<mo stretchy="false">∋</mo><mo>+</mo><mo stretchy="false">≂</mo>');
expectMath(String.raw`\bigsqcup_{k=1}^n k+\oiint`,
  '<msubsup><mo form="prefix" largeop="true" movablelimits="false">⨆</mo>' +
  '<mrow><mi>k</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></msubsup><mi>k</mi>' +
  '<mo>+</mo><mo form="prefix" largeop="true" movablelimits="false">∯</mo>');
expectMath(String.raw`a\space b\nobreak c`,
  '<mi>a</mi><mtext>\u00a0</mtext><mi>b</mi><mspace></mspace><mi>c</mi>');

expectMath(String.raw`\def\red{red}\textcolor\red{x}`,
  '<mstyle mathcolor="red"><mrow><mi>x</mi></mrow></mstyle>');
expectMath(String.raw`\def\t{x+y}\boxed\t`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true">' +
  "<mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mstyle></menclose>");
expectMath(String.raw`\def\ds{\displaystyle}\ds\frac12`,
  '<mstyle scriptlevel="0" displaystyle="true"><mfrac><mn>1</mn><mn>2</mn>' +
  "</mfrac></mstyle>");
expectMath(String.raw`\def\d{\}}\big\d`,
  '<mo fence="false" stretchy="true" minsize="1.2em" maxsize="1.2em">}</mo>');
expectMath(String.raw`\def\b{x}\textbf\b`, '<mtext mathvariant="bold">x</mtext>');
expectMath(String.raw`\def\a{a}\def\b{b}\overset\a\b`,
  "<mi><mover><mo><mi>b</mi></mo><mrow><mi>a</mi></mrow></mover></mi>");

expectMath(String.raw`\mathord{+}`, "<mi>+</mi>");
expectMath(String.raw`\mathbin{+}`, '<mo lspace="0.22em" rspace="0.22em">+</mo>');
expectMath(String.raw`\mathrel{=}`, "<mo>=</mo>");
expectMath(String.raw`\mathopen{(}`, '<mo stretchy="false" lspace="0em" rspace="0em">(</mo>');
expectMath(String.raw`\mathclose{)}`, '<mo stretchy="false" lspace="0em" rspace="0em">)</mo>');
expectMath(String.raw`\mathpunct{,}`, '<mo lspace="0em" rspace="0.17em">,</mo>');
expectMath(String.raw`\mathinner{x+y}`, "<mpadded><mi>x</mi><mo>+</mo><mi>y</mi></mpadded>");
expectMath(String.raw`\mathbin{xy}`,
  '<mo lspace="0.22em" rspace="0.22em"><mi>x</mi><mi>y</mi></mo>');
expectMath(String.raw`\mathbin{\mathrm{x}}`,
  '<mo mathvariant="normal" lspace="0.22em" rspace="0.22em">x</mo>');
expectMath(String.raw`\mathord{ab}`, "<mi><mi>a</mi><mi>b</mi></mi>");
expectMath(String.raw`\mathbin{+}_i`,
  '<msub><mo lspace="0.22em" rspace="0.22em">+</mo><mi>i</mi></msub>');

expectMath(String.raw`\mathop{x}`, "<mo><mi>x</mi></mo>");
expectMath(String.raw`\mathop{x}_0`, "<msub><mo><mi>x</mi></mo><mn>0</mn></msub>");
expectMath(String.raw`\mathop{x}_0^1`, "<msubsup><mo><mi>x</mi></mo><mn>0</mn><mn>1</mn></msubsup>");
expectMath(String.raw`\mathop{x}\limits_0`, "<munder><mo><mi>x</mi></mo><mn>0</mn></munder>");
expectMath(String.raw`\mathop{x}\limits_0^1`, "<msubsup><mo><mi>x</mi></mo><mn>0</mn><mn>1</mn></msubsup>");
expectMath(String.raw`\mathop{x}\limits_0^1`,
  "<munderover><mo><mi>x</mi></mo><mn>0</mn><mn>1</mn></munderover>", { displayMode: true });
expectMath(String.raw`\mathop{x}\nolimits_0^1`,
  "<msubsup><mo><mi>x</mi></mo><mn>0</mn><mn>1</mn></msubsup>");
expectMath(String.raw`\mathop{\sin}`,
  '<mo><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mo>');
expectMath(String.raw`\plim_{x}`,
  '<munder><mo><mi mathvariant="normal">plim</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mo><mrow><mi>x</mi></mrow></munder>');
expectMath(String.raw`\plim_{x}^{y}`,
  '<msubsup><mo><mi mathvariant="normal">plim</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mo>' +
  '<mrow><mi>x</mi></mrow><mrow><mi>y</mi></mrow></msubsup>');
expectMath(String.raw`\left(x\middle|y\right)`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mi>x</mi><mo fence="true" lspace="0.05em" rspace="0.05em">|</mo><mi>y</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>');
expectMath(String.raw`\left(\middle\Vert\right)`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">∥</mo>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>');

expectMath(String.raw`\kern1em`, '<mspace width="1em"></mspace>');
expectMath(String.raw`\kern-0.5em`, '<mspace width="-0.5em"></mspace>');
expectMath(String.raw`\mkern18mu`, '<mspace width="1em"></mspace>');
expectMath(String.raw`\mkern3mu`, "<mtext>\u2009</mtext>");
expectMath(String.raw`\mkern-3mu`, "<mtext>\u2009\u2063</mtext>");
expectMath(String.raw`\hskip1pt`, '<mspace width="0.1em"></mspace>');
expectMath(String.raw`\mskip9mu`, '<mspace width="0.5em"></mspace>');
expectMath(String.raw`\hspace{1em}`, '<mspace width="1em"></mspace>');
expectMath(String.raw`\hspace*{1em}`,
  '<mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="0em"></mspace></mpadded>' +
  '<mspace width="1em"></mspace>');
expectMath(String.raw`\rule{1em}{2pt}`,
  '<mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\rule[1pt]{1em}{2pt}`,
  '<mpadded height="0.1em" voffset="0.1em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\rule[-1pt]{1em}{2pt}`,
  '<mpadded height="-0.1em" depth="0.1em" voffset="-0.1em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\rule{1em}{2pt}^2`,
  '<msup><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded><mn>2</mn></msup>');
expectMath(String.raw`\scriptstyle\kern1em`,
  '<mstyle scriptlevel="1" displaystyle="false"><mspace width="1.4286em"></mspace></mstyle>');
expectMath(String.raw`\scriptstyle\mkern18mu`,
  '<mstyle scriptlevel="1" displaystyle="false"><mspace width="1.171em"></mspace></mstyle>');

expectMath(String.raw`\mathllap{x}`, '<mpadded lspace="-1width" width="0px"><mi>x</mi></mpadded>');
expectMath(String.raw`\mathrlap{xy}`,
  '<mpadded width="0px"><mrow><mi>x</mi><mi>y</mi></mrow></mpadded>');
expectMath(String.raw`\mathclap{x+y}`,
  '<mpadded lspace="-0.5width" width="0px"><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mpadded>');
expectMath(String.raw`\llap{ab}`, '<mpadded lspace="-1width" width="0px"><mtext>ab</mtext></mpadded>');
expectMath(String.raw`\rlap{ab}`, '<mpadded width="0px"><mtext>ab</mtext></mpadded>');
expectMath(String.raw`\clap{ab}`, '<mpadded lspace="-0.5width" width="0px"><mtext>ab</mtext></mpadded>');
expectMath(String.raw`\llap{x}^2`,
  '<msup><mpadded lspace="-1width" width="0px"><mtext>x</mtext></mpadded><mn>2</mn></msup>');
expectMath(String.raw`\pmb{x}`, '<mstyle style="text-shadow: 0.02em 0.01em 0.04px"><mi>x</mi></mstyle>');
expectMath(String.raw`\pmb{x+y}`,
  '<mstyle style="text-shadow: 0.02em 0.01em 0.04px"><mi>x</mi><mo>+</mo><mi>y</mi></mstyle>');
expectMath(String.raw`\vcenter{\frac12}`,
  '<mrow><mpadded class="vcenter"><mfrac><mn>1</mn><mn>2</mn></mfrac></mpadded></mrow>');
expectMath(String.raw`\vcenter{x}^2`,
  '<msup><mrow><mpadded class="vcenter"><mi>x</mi></mpadded></mrow><mn>2</mn></msup>');
expectMath(String.raw`\raisebox{2pt}{x}`,
  '<mpadded voffset="2pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectMath(String.raw`\raisebox{-0.5em}{x}`,
  '<mpadded voffset="-0.5em"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectMath(String.raw`\raisebox{2pt}{x}^2`,
  '<msup><mpadded voffset="2pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded><mn>2</mn></msup>");
expectMath(String.raw`\reflectbox{x}`,
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>x</mtext></mstyle>');
expectMath(String.raw`\mathreflectbox{x}`, "<mi>x</mi>");
expectMath(String.raw`\mathreflectbox{\frac12}`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`\raisebox{2pt}x`,
  '<mpadded voffset="2pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectMath(String.raw`\raisebox{2pt}[3pt]{x}`,
  '<mpadded voffset="2pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>[</mtext></mstyle></mpadded><mn>3</mn><mi>p</mi><mi>t</mi>" +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow>');

expectMath(String.raw`\tiny x`, '<mstyle mathsize="0.5em"><mi>x</mi></mstyle>');
expectMath(String.raw`{\small x}+y`,
  '<mrow><mstyle mathsize="0.9em"><mi>x</mi></mstyle></mrow><mo>+</mo><mi>y</mi>');
expectMath(String.raw`\large\frac12`, '<mstyle mathsize="1.2em"><mfrac><mn>1</mn><mn>2</mn></mfrac></mstyle>');
expectMath(String.raw`\Huge x`, '<mstyle mathsize="2.488em"><mi>x</mi></mstyle>');
expectMath(String.raw`a\sixptsize b`, '<mi>a</mi><mstyle mathsize="0.6em"><mi>b</mi></mstyle>');

expectMath(String.raw`\verb|a+b|`, '<mtext mathvariant="monospace">a+b</mtext>');
expectMath(String.raw`\verb*|a b|`, '<mtext mathvariant="monospace">a\u2423b</mtext>');
expectMath(String.raw`\verb|a b|`, '<mtext mathvariant="monospace">a\u00a0b</mtext>');
expectMath(String.raw`\verb|x|^2`, '<msup><mtext mathvariant="monospace">x</mtext><mn>2</mn></msup>');
expectMath(String.raw`\verb|<>&|`, '<mtext mathvariant="monospace">&lt;&gt;&amp;</mtext>');

expectMath(String.raw`\varGamma`, '<mrow><mi mathvariant="italic">Γ</mi></mrow>');
expectMath(String.raw`\Bbbk`, '<mrow><mi mathvariant="double-struck">k</mi></mrow>');
expectMath(String.raw`\mathstrut x`,
  '<mpadded width="0"><mphantom aria-hidden="true">' +
  '<mrow style="display:inline-flex;math-shift:normal"><mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo></mrow></mrow></mphantom></mpadded><mi>x</mi>');
expectMath(String.raw`\underbar{x}`,
  '<munder accentunder="true"><mrow><mtext>x</mtext></mrow><mo stretchy="true">‾</mo></munder>');
expectMath(String.raw`\newline x`, '<mspace linebreak="newline"></mspace><mi>x</mi>');
expectMath(String.raw`\copyright`, "<mtext>©</mtext>");
expectMath(String.raw`\darr`, '<mo stretchy="false">↓</mo>');
expectMath(String.raw`\lang x \rang`,
  '<mo stretchy="false" lspace="0" rspace="0">⟨</mo><mi>x</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo>');
expectMath(String.raw`\bull\clubs`, '<mo stretchy="false">∙</mo><mi>♣</mi>');
expectMath(String.raw`\N`, '<mrow><mi mathvariant="double-struck">N</mi></mrow>');
expectMath(String.raw`\Alpha`, '<mrow><mi mathvariant="normal">A</mi></mrow>');
expectMath(String.raw`\empty`, "<mi>∅</mi>");
expectMath(String.raw`\exist`, '<mi mathvariant="normal">∃</mi>');
expectMath(String.raw`\plusmn`, '<mo stretchy="false">±</mo>');
expectMath(String.raw`\sdot`, '<mo stretchy="false">⋅</mo>');
expectMath(String.raw`\sub`, '<mo stretchy="false">⊂</mo>');
expectMath(String.raw`\supe`, '<mo stretchy="false">⊇</mo>');
expectMath(String.raw`\thetasym`, "<mi>ϑ</mi>");
expectMath(String.raw`\weierp`, "<mi>℘</mi>");

expectMath(String.raw`\notni`, '<mo stretchy="false">∌</mo>');
expectMath(String.raw`\gvertneqq`, '<mo stretchy="false">≩</mo>');
expectMath(String.raw`\varsupsetneqq`, '<mo stretchy="false">⫌</mo>');
expectMath(String.raw`\vdots`,
  '<mrow><mi mathvariant="normal">⋮</mi><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>');
expectMath(String.raw`\textcopyright`, '<mi mathvariant="normal">©</mi>');
expectMath(String.raw`\textregistered`, '<mi mathvariant="normal">®</mi>');
expectMath(String.raw`\ordinarycolon`, "<mo>:</mo>");
expectMath(String.raw`\dblcolon`, '<mo><mi mathvariant="normal">∷</mi></mo>');
expectMath(String.raw`\Coloneqq`,
  '<mo><mi mathvariant="normal">∷</mi><mi mathvariant="normal">=</mi></mo>');
expectMath(String.raw`\coloneq`,
  '<mo><mi mathvariant="normal">:</mi><mi mathvariant="normal">−</mi></mo>');
expectMath(String.raw`\vcentcolon`, "<mo><mo><mo>:</mo></mo></mo>");
expectMath(String.raw`\ulcorner`, '<mo><mi mathvariant="normal">⌜</mi></mo>');
expectMath(String.raw`\llbracket`, '<mo lspace="0em" rspace="0em">⟦</mo>');
expectMath(String.raw`\minuso`,
  '<mo lspace="0.22em" rspace="0.22em"><mi mathvariant="normal">⦵</mi></mo>');
expectMath(String.raw`\mapsfrom`, '<mo mathvariant="normal">↤</mo>');
expectMath(String.raw`\iff`, "<mtext>\u2005\u200a</mtext><mo>⟺</mo><mtext>\u2005\u200a</mtext>");
expectMath(String.raw`\implies`, "<mtext>\u2005\u200a</mtext><mo>⟹</mo><mtext>\u2005\u200a</mtext>");
expectMath(String.raw`\impliedby`, "<mtext>\u2005\u200a</mtext><mo>⟸</mo><mtext>\u2005\u200a</mtext>");
expectMath(String.raw`\arcctg`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">arcctg</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\argmax_x`,
  '<msub style="margin-inline:0.166667em"><mrow><mi mathvariant="normal">arg\u2009max</mi>' +
  '<mo lspace="0" rspace="0">\u2061</mo></mrow><mi>x</mi></msub>');
expectMath(String.raw`\varlimsup`,
  '<mi mathvariant="normal"><mover accent="true"><mrow><mi mathvariant="normal">l</mi>' +
  '<mi mathvariant="normal">i</mi><mi mathvariant="normal">m</mi></mrow>' +
  '<mo stretchy="true">‾</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\textcircled{x}`,
  '<mover accent="true"><mrow><mi>x</mi></mrow><mo>◯</mo></mover>');
expectMath(String.raw`\text{\textellipsis}`, "<mo>…</mo>");
expectMath(String.raw`\text{a\textellipsis b}`, "<mtext>a</mtext><mo>…</mo><mtext>b</mtext>");
expectMath(String.raw`\text{\textcopyright}`, "<mtext>©</mtext>");
expectMath(String.raw`\text{\textbardbl}`, "<mtext>∥</mtext>");
expectMath(String.raw`\hbox{a b}`, "<mtext>a&#160;b</mtext>");

expectError(String.raw`\textcolor{rgb(1,2,3)}{x}`, 'Invalid color "rgb(1,2,3)"', 11);
expectError(String.raw`\textcolor{}{x}`, 'Invalid color ""', 11);
expectError(String.raw`\textcolor{red}`, "Expected a math argument", 15);
expectError(String.raw`\textcolor`, "Expected a braced color", 10);
expectError(String.raw`\color`, "Expected a braced color", 6);
expectError(String.raw`\colorbox{red}`, "Expected a text group", 14);
expectError(String.raw`\fcolorbox{red}`, "Expected a braced color", 15);
expectError(String.raw`\fcolorbox{red}{blue}`, "Expected a text group", 21);
expectError(String.raw`\fbox`, "Expected a text group", 5);
expectError(String.raw`\boxed`, "Expected a math argument", 6);
expectError(String.raw`\cancel`, "Expected a math argument", 7);
expectError(String.raw`\overset{a}`, "Expected a math argument", 11);
expectError(String.raw`\big`, "Expected a delimiter", 4);
expectError(String.raw`\big x`, "Invalid delimiter x", 5);
expectError(String.raw`\pmod`, "Incomplete macro or argument", 5);
expectMath(String.raw`\mod^2`,
  '<mspace></mspace><mspace width="0.6667em"></mspace><mrow>' +
  '<mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow><mtext>\u2009</mtext><mtext>\u2009</mtext>' +
  "<msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\pod^2`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<msup><mo stretchy="false" lspace="0" rspace="0">(</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo></msup><mn>2</mn>');
expectError(String.raw`\text`, "Expected a text group", 5);
expectMath(String.raw`\textbf x`, '<mtext mathvariant="bold">x</mtext>');
expectError(String.raw`\text{a \dfrac12 b}`, "Unsupported text command \\dfrac", 8);
expectError(String.raw`\text{a \unknown b}`, "Unsupported text command \\unknown", 8);
expectError(String.raw`\text{a \textbf{b}`, "Expected }", 18);
expectError(String.raw`\text{a \textcolor{red}{b}`, "Expected }", 26);
expectError(String.raw`\text{a \textcolor{bad!}{b}}`, 'Invalid color "bad!"', 19);
expectError(String.raw`\text{a \color{bad!}b}`, 'Invalid color "bad!"', 15);
expectError(String.raw`\text{a $b}`, "Expected $", 11);
expectError(String.raw`\text{a \(b}`, "Expected \\)", 12);
expectError(String.raw`\text{a \) }`, "Unexpected \\)", 8);
expectMath(String.raw`\frac\not=x`,
  '<mfrac><mi mathvariant="normal">\u0338</mi><mo>=</mo></mfrac><mi>x</mi>');
expectMath(String.raw`\mathrm\not=`, "<mo>=\u0338</mo>");
expectError(String.raw`\newcommand{\mathbf}{x}`, "Already defined \\mathbf", 12);
expectMath(String.raw`\renewcommand{\color}{x}\color`, "<mi>x</mi>");
expectMath(String.raw`\def\color{x}\color`, "<mi>x</mi>");
expectError(String.raw`\textcolor{red}{\unknown}`, "Unsupported command \\unknown", 16);
expectError(String.raw`\def\c{rgb(1,2,3)}\textcolor{\c}{x}`, 'Invalid color "rgb(1,2,3)"', 7);
expectError(String.raw`\def\t{x+y}\boxed\unknown`, "Unsupported command \\unknown", 17);
expectError("\\displaystyle ".repeat(65) + "x", "Expression nesting exceeds 64", 909);
expectError("\\mathbf{".repeat(65) + "x" + "}".repeat(65), "Expression nesting exceeds 64", 263);
expectError("\\color{red} ".repeat(65) + "x", "Expression nesting exceeds 64", 779);
// Built-in macros charge exactly their own work, so only the last \R of the longer source is over the limit.
const nearWorkLimit = (filler) => String.raw`\def\drop#1{}\def\copied#1{\drop{#1}}` +
  String.raw`\def\unit{\copied{` + "x".repeat(1000) + "}}" + "\\unit".repeat(64) +
  "\\copied{" + "x".repeat(filler) + "}" + "\\R ".repeat(100);
expectMath(nearWorkLimit(1233), '<mrow><mi mathvariant="double-struck">R</mi></mrow>'.repeat(100));
expectError(nearWorkLimit(1234), "Macro work limit exceeded", 2917);
expectError(String.raw`\kern1`, "Expected a length with a unit", 5);
expectError(String.raw`\kern1zz`, 'Invalid length unit "zz"', 5);
expectError(String.raw`\hspace1em`, "Expected a length with a unit", 7);
expectError(String.raw`\hspace{1em`, "Incomplete macro or argument", 11);
expectError(String.raw`\rule{1em}`, "Expected a length with a unit", 10);
expectError(String.raw`\rule{1em}{2pt`, "Expected } after a length", 14);
expectError(String.raw`\middle|`, "\\middle without preceding \\left", 0);
expectError(String.raw`x\middle|y`, "\\middle without preceding \\left", 1);
expectError(String.raw`\left(\middle x\right)`, "Invalid delimiter x", 14);
expectError(String.raw`\raisebox{2pt}`, "Expected a text group", 14);
expectError(String.raw`\raisebox{ }{x}`, "Expected a length with a unit", 9);

expectMath(String.raw`\text x`, "<mtext>x</mtext>");
expectMath(String.raw`\text --`, "<mtext>-</mtext><mo>−</mo>");
expectMath(String.raw`\text\lq`, "<mtext>‘</mtext>");
expectMath(String.raw`\text\textbackslash`, "<mtext>\\</mtext>");
expectMath(String.raw`\text{-{}-}`,
  "<mrow><mtext>-</mtext><mrow></mrow><mtext>-</mtext></mrow>");
expectMath(String.raw`\text{{}x}`, "<mrow><mrow></mrow><mtext>x</mtext></mrow>");
expectMath(String.raw`\text{x{}}`, "<mrow><mtext>x</mtext><mrow></mrow></mrow>");
expectMath(String.raw`\textbf{x{}}`,
  '<mrow><mtext mathvariant="bold">x</mtext><mrow></mrow></mrow>');
expectMath(String.raw`\fbox{x{}}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mrow><mtext>x</mtext><mrow></mrow></mrow></mstyle></menclose>");
expectMath(String.raw`\colorbox{yellow}{x{}}`,
  '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" mathbackground="yellow">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mrow><mtext>x</mtext><mrow></mrow></mrow>' +
  "</mstyle></mpadded>");
expectMath(String.raw`\operatorname{\text{x{}}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mrow><mtext>x</mtext><mrow></mrow></mrow></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\text{\rule{1pt}{2pt}}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\text{\rule[1pt]{1pt}{2pt}}`,
  '<mpadded height="0.1em" voffset="0.1em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\text{\rule 1pt 2pt}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\text{\phantom{x}}`, "<mphantom><mtext>x</mtext></mphantom>");
expectMath(String.raw`\text{\vphantom{x}}`,
  '<mpadded width="0px"><mphantom><mtext>x</mtext></mphantom></mpadded>');
expectMath(String.raw`\text{\hphantom{x}}`,
  '<mpadded height="0px" depth="0px"><mphantom><mtext>x</mtext></mphantom></mpadded>');
expectMath(String.raw`\text{\phantom{}}`, "<mphantom></mphantom>");
expectMath(String.raw`\text{\smash{x}}`,
  '<mpadded height="0" depth="0"><mtext>x</mtext></mpadded>');
expectMath(String.raw`\text{\smash[t]{x}}`, '<mpadded height="0"><mtext>x</mtext></mpadded>');
expectMath(String.raw`\text{\smash[x]{x}}`, "<mpadded><mtext>x</mtext></mpadded>");
expectMath(String.raw`\text{\mathllap{x}}`,
  '<mpadded lspace="-1width" width="0px"><mtext>x</mtext></mpadded>');
expectMath(String.raw`\text{\mathclap{}}`,
  '<mpadded lspace="-0.5width" width="0px"><mrow></mrow></mpadded>');
expectMath(String.raw`\text{\pmb{a b}}`,
  '<mstyle style="text-shadow: 0.02em 0.01em 0.04px"><mtext>a&#160;b</mtext></mstyle>');
expectMath(String.raw`\text{\pmb{\textbf x y}}`,
  '<mstyle style="text-shadow: 0.02em 0.01em 0.04px"><mtext mathvariant="bold">x</mtext>' +
  "<mtext>&#160;y</mtext></mstyle>");
expectMath(String.raw`\text{\tiny x}`,
  '<mstyle mathsize="0.5em"><mtext>x</mtext></mstyle>');
expectMath(String.raw`\text{\tiny x\normalsize y}`,
  '<mstyle mathsize="0.5em"><mtext>x</mtext><mstyle mathsize="1em">' +
  "<mtext>y</mtext></mstyle></mstyle>");
expectMath(String.raw`\text{\displaystyle x y}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mtext>x&#160;y</mtext></mstyle>');
expectMath(String.raw`\text{{a\displaystyle b}c}`,
  '<mrow><mrow><mtext>a</mtext><mstyle scriptlevel="0" displaystyle="true">' +
  "<mtext>b</mtext></mstyle></mrow><mtext>c</mtext></mrow>");
expectMath(String.raw`\text{\' x}`,
  '<mrow><mover accent="true"><mtext>&#160;</mtext><mo>ˊ</mo></mover><mtext>x</mtext></mrow>');
expectMath(String.raw`\text{\'\textbf{x}}`,
  '<mover accent="true"><mtext mathvariant="bold">x</mtext><mo>ˊ</mo></mover>');
expectMath(String.raw`\textcolor r{x}`,
  '<mstyle mathcolor="r"><mrow><mi>x</mi></mrow></mstyle>');
expectMath(String.raw`\text{\textcolor r{x} y}`,
  '<mrow><mstyle mathcolor="r"><mtext>x</mtext></mstyle><mtext>&#160;y</mtext></mrow>');
expectMath(String.raw`\color r x`, '<mstyle mathcolor="r"><mi>x</mi></mstyle>');
expectMath(String.raw`\kern{}`, '<mspace width="0em"></mspace>');
expectMath(String.raw`\rule{}{}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" ' +
  'height="0em"></mspace></mpadded>');
expectMath(String.raw`\raisebox{}{x}`,
  '<mpadded voffset="0pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectMath(String.raw`\text{\raisebox{}{x}}`,
  '<mpadded voffset="0pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectError(String.raw`\text\rule{1pt}{2pt}`, "Unsupported text command \\rule", 5);
expectError(String.raw`\text{\'}`, "Expected a text argument", 8);
expectError(String.raw`\hspace{}`, "Expected a length with a unit", 0);
expectError(String.raw`\kern{ }`, "Expected a length with a unit", 5);
expectError(String.raw`\textcolor!x`, 'Invalid color "!"', 10);
expectError(String.raw`\text{\pmb}`, "Expected a text group", 10);
expectError(String.raw`\smash[t`, "Expected ] after \\smash option", 8);
expectError(String.raw`\verb`, "\\verb ended by end of line instead of matching delimiter", 0);
expectError(String.raw`\verb|abc`, "\\verb ended by end of line instead of matching delimiter", 0);
expectError(String.raw`\mathbin`, "Expected a math argument", 8);
expectError(String.raw`\mathord`, "Expected a math argument", 8);
expectError(String.raw`\mathinner`, "Expected a math argument", 10);
expectError(String.raw`\mathop`, "Expected a math argument", 7);
expectError(String.raw`\newcommand{\N}{x}`, "Already defined \\N", 12);
expectMath(String.raw`\renewcommand{\N}{x}\N`, "<mi>x</mi>");

expectMath(String.raw`\text{\let x}`, "<mrow></mrow>");
expectMath(String.raw`\text{a\let x}`, "<mtext>a</mtext>");
expectMath(String.raw`\text{\let\foo}`, "<mrow></mrow>");
expectMath(String.raw`\text{\let\foo=}`, "<mrow></mrow>");
expectMath(String.raw`\text{\let\foo y}`, "<mrow></mrow>");
expectMath(String.raw`\text{\futurelet x}`, "<mrow></mrow>");
expectMath(String.raw`\text{\def\x{a}}`, "<mrow></mrow>");
expectMath(String.raw`\text{ \let x}`, "<mtext>&#160;</mtext>");
expectMath(String.raw`\textbf{\let x}`, "<mrow></mrow>");
expectMath(String.raw`\fbox{\let x}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mrow></mrow></mstyle></menclose>");
expectMath(String.raw`\operatorname{\let x}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em"></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\frac{2}{\let x}`, "<mfrac><mrow><mn>2</mn></mrow><mrow></mrow></mfrac>");
expectMath(String.raw`\hat{\let x}`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\phantom{\let x}`, '<mphantom aria-hidden="true"></mphantom>');
expectMath(String.raw`\cancel{\let x}`,
  '<menclose notation="updiagonalstrike"><mrow></mrow></menclose>');
expectMath(String.raw`\textcolor{red}{\let x}`,
  '<mstyle mathcolor="red"><mrow></mrow></mstyle>');

expectMath(String.raw`\text{a}\text{b}`, "<mtext>ab</mtext>");
expectMath(String.raw`\text{a}\text{b}\text{c}`, "<mtext>abc</mtext>");
expectMath(String.raw`\textbf{a}\textbf{b}`, '<mtext mathvariant="bold">ab</mtext>');
expectMath(String.raw`\text{a}\textbf{b}`,
  '<mtext>a</mtext><mtext mathvariant="bold">b</mtext>');
expectMath(String.raw`x\text{a}\text{b}y`, "<mi>x</mi><mtext>ab</mtext><mi>y</mi>");
expectMath(String.raw`\text{a}{\text{b}}`, "<mtext>ab</mtext>");
expectMath(String.raw`{\text{a}}\text{b}`, "<mtext>ab</mtext>");
expectMath(String.raw`\text{a}\text{}`, "<mtext>a</mtext><mrow></mrow>");
expectMath(String.raw`\text{a}\text{}\text{b}`, "<mtext>a</mtext><mrow></mrow><mtext>b</mtext>");
expectMath(String.raw`\text{a}\textbf{b}\textbf{c}`,
  '<mtext>a</mtext><mtext mathvariant="bold">bc</mtext>');
expectMath(String.raw`\text{a}\hbox{b}`, "<mtext>a</mtext><mtext>b</mtext>");
expectMath(String.raw`\text{a}\,\text{b}`,
  '<mtext>a</mtext><mtext style="width:0.166667em">\u2009</mtext><mtext>b</mtext>');
expectMath(String.raw`\text{a}\mskip3mu\text{b}`,
  "<mtext>a</mtext><mtext>\u2009</mtext><mtext>b</mtext>");
expectMath(String.raw`\braket{\text{a|b}\text{c|d}}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo>' +
  "<mrow><mtext>a|bc|d</mtext></mrow>" +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');

expectMath(String.raw`\text{\let x}2`, "<mtext>2</mtext>");
expectMath(String.raw`a\text{\let x}b`, "<mi>a</mi><mtext>b</mtext>");
expectMath(String.raw`\text{a\textbf{b\let x}c}`,
  '<mrow><mtext>a</mtext><mtext mathvariant="bold">bc</mtext></mrow>');
expectMath(String.raw`\text{\let x}\text{b}`, "<mtext>b</mtext>");
expectMath(String.raw`\text{a\let x}b\text{c}`, "<mtext>abc</mtext>");
expectMath(String.raw`\text{a\let x}b`, "<mtext>ab</mtext>");
expectMath(String.raw`\text{\let x}{a}b`, "<mtext>ab</mtext>");
expectMath(String.raw`\operatorname{a\let x}b`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">ab</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\frac{2}{\let x}3`,
  "<mfrac><mrow><mn>2</mn></mrow><mrow><mn>3</mn></mrow></mfrac>");
expectMath(String.raw`\frac{2}{\text{\let x}}3`,
  "<mfrac><mrow><mn>2</mn></mrow><mrow><mrow></mrow><mn>3</mn></mrow></mfrac>");
expectMath(String.raw`\frac{2}{\text{a\let x}b}3`,
  "<mfrac><mrow><mn>2</mn></mrow><mrow><mtext>ab</mtext><mn>3</mn></mrow></mfrac>");
expectError(String.raw`\sqrt{\text{\let x}}2`, "Expected }", 19);
expectError(String.raw`\frac{\text{\let x}}{2}`, "Expected }", 19);
expectError(String.raw`\text{\let x}^2`, 'Unexpected character "^"', 13);

expectMath(String.raw`\braket{\text{a|b}|c}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo>' +
  '<mrow><mtext>a|b</mtext><mi mathvariant="normal">∣</mi><mi>c</mi></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');
expectMath(String.raw`\braket{a|\text{b|c}}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo>' +
  '<mrow><mi>a</mi><mi mathvariant="normal">∣</mi><mtext>b|c</mtext></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');
expectMath(String.raw`\bra{\text{a|b}}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo>' +
  '<mrow><mtext>a|b</mtext></mrow><mi mathvariant="normal">∣</mi></mpadded>');
expectMath(String.raw`\braket{\text{a\textbf{b|c}}}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mrow>' +
  '<mtext>a</mtext><mtext mathvariant="bold">b|c</mtext></mrow></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');
expectMath(String.raw`\html@mathml{a}{x+y}^2`,
  "<msup><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow><mn>2</mn></msup>");
expectMath(String.raw`\left(\html@mathml{a}{x+y}\right)`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">' +
  '(</mo><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">' +
  ")</mo></mrow>");

expectMath(String.raw`\TextOrMath\frac12{3}`, "<mn>123</mn>");
expectMath(String.raw`1 2`, "<mn>12</mn>");
expectMath(String.raw`1{2}3`, "<mn>123</mn>");
expectMath(String.raw`{1}{2}`, "<mn>12</mn>");
expectMath(String.raw`1{{2}}3`, "<mn>123</mn>");
expectMath(String.raw`1{2}^3`, "<msup><mn>12</mn><mn>3</mn></msup>");
expectMath(String.raw`1{2}_3`, "<msub><mn>12</mn><mn>3</mn></msub>");
expectMath(String.raw`1\relax2`, "<mn>12</mn>");
expectMath(String.raw`\mathbf{1}2`, '<mn mathvariant="bold">12</mn>');
expectMath(String.raw`1\mathbf{2}3`, "<mn>123</mn>");
expectMath(String.raw`\mathbf{1{2}}3`, '<mn mathvariant="bold">123</mn>');
expectMath(String.raw`\frac{1{2}}{3}`,
  "<mfrac><mrow><mn>12</mn></mrow><mrow><mn>3</mn></mrow></mfrac>");
expectMath(String.raw`\sqrt{1{2}}`, "<msqrt><mrow><mn>12</mn></mrow></msqrt>");
expectMath(String.raw`\arraystretch1`, "<mn>1</mn><mn>1</mn>");
// Direct decimal, comma, and braced punctuation grouping stays frozen; direct trailing-dot groups and macro-expanded expressions match KaTeX.
expectMath(String.raw`1.2.3`, "<mn>1.2</mn><mn>.3</mn>");
expectMath(String.raw`1{.}2`,
  '<mn>1</mn><mrow><mo lspace="0" rspace="0">.</mo></mrow><mn>2</mn>');
expectMath(String.raw`1{,}2`, "<mn>1</mn><mrow><mo>,</mo></mrow><mn>2</mn>");
expectMath(String.raw`1,2`, "<mn>1</mn><mo>,</mo><mn>2</mn>");
expectMath(String.raw`1.{2}3`, "<mn>1.23</mn>");
expectMath(String.raw`12.{2}3`, "<mn>12.23</mn>");
expectMath(String.raw`1.{x}2`, "<mn>1.</mn><mrow><mi>x</mi></mrow><mn>2</mn>");
expectMath(String.raw`1.{.}2`, "<mn>1..2</mn>");
expectMath(String.raw`1.{,}2`, "<mn>1.,2</mn>");
expectMath(String.raw`1.{\operatorname{.}}2`,
  '<mn>1.</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`1.{\sin}2`,
  '<mn>1.</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`1.{\sum}2`,
  '<mn>1.</mn><mrow><mo form="prefix" largeop="true" movablelimits="false">∑</mo></mrow><mn>2</mn>');
expectMath(String.raw`1.{2}^2`, "<msup><mn>1.2</mn><mn>2</mn></msup>");
expectMath(String.raw`1.{2}_2`, "<msub><mn>1.2</mn><mn>2</mn></msub>");
expectMath(String.raw`1.{2}.3`, "<mn>1.2.3</mn>");
expectMath(String.raw`1.{2.3}4`, "<mn>1.2.34</mn>");
expectMath(String.raw`1.{.2}3`, "<mn>1..23</mn>");
expectMath(String.raw`1.{2}{,}3`, "<mn>1.2,3</mn>");
expectMath(String.raw`1.{2}{.}3`, "<mn>1.2.3</mn>");
expectMath(String.raw`1.2.{3}4`, "<mn>1.2.34</mn>");
expectMath(String.raw`1. {2}3`, "<mn>1.23</mn>");
expectMath("1.%c\n{2}3", "<mn>1.23</mn>");
expectMath("1.%c\r\n{2}3", "<mn>1.23</mn>");
expectMath(String.raw`1.\relax{2}3`, "<mn>1.23</mn>");
expectMath(String.raw`1.\relax\relax{2}3`, "<mn>1.23</mn>");
expectMath(String.raw`\mathbf{1.{2}3}`, '<mrow><mn mathvariant="bold">1.23</mn></mrow>');
expectMath(String.raw`\frac{1.{2}3}{4}`,
  "<mfrac><mrow><mn>1.23</mn></mrow><mrow><mn>4</mn></mrow></mfrac>");
expectMath(String.raw`1.{}2`, "<mn>1.</mn><mrow></mrow><mn>2</mn>");
expectMath(String.raw`1.{ }2`, "<mn>1.</mn><mrow></mrow><mn>2</mn>");
expectMath(String.raw`\def\a{}\a 1.2.3`, "<mn>1.2.3</mn>");
expectMath(String.raw`\def\a{1.2.3}\a`, "<mn>1.2.3</mn>");
expectMath(String.raw`\def\a{1}\a{.}2`, "<mn>1.2</mn>");
expectMath(String.raw`\def\a{.}\a 2`, "<mn>.2</mn>");
expectMath(String.raw`\def\a{1}\a.`, "<mn>1.</mn>");
expectMath(String.raw`\def\a{}\a 1.2{3}4`, "<mn>1.234</mn>");
expectMath(String.raw`\def\a{}\a \mathbf{1.2}3`, '<mn mathvariant="bold">1.23</mn>');
expectMath(String.raw`\def\a{}\a 1.2.3^2`, "<msup><mn>1.2.3</mn><mn>2</mn></msup>");
expectMath(String.raw`\def\a{}\a ..2`, '<mi mathvariant="normal">.</mi><mn>.2</mn>');
expectMath(String.raw`\def\a{}\a 1..2`, "<mn>1..2</mn>");
expectMath(String.raw`\def\a{}\a .{.2}`, "<mn>..2</mn>");
expectMath(String.raw`\def\a{}\a ..2^3`,
  '<mi mathvariant="normal">.</mi><msup><mn>.2</mn><mn>3</mn></msup>');
expectMath(String.raw`\def\a{}\a ..{.2}^2`,
  '<mi mathvariant="normal">.</mi><msup><mn>..2</mn><mn>2</mn></msup>');
expectMath(String.raw`\def\a{}\a 1{,}2`, "<mn>1,2</mn>");
expectMath(String.raw`\def\a{1}\a{,}2`, "<mn>1,2</mn>");
expectMath(String.raw`\def\a{}\a 1{,}2{,}3`, "<mn>1,2,3</mn>");
expectMath(String.raw`\def\a{}\a 1\mathopen{,}2`, "<mn>1,2</mn>");
expectMath(String.raw`\def\a{}\a 1\mathclose{,}2`, "<mn>1,2</mn>");
expectMath(String.raw`\def\a{}\a 1\mathrel{,}2`,
  '<mn>1</mn><mo separator="true">,</mo><mn>2</mn>');
expectMath(String.raw`\def\a{}\a 1\mathrm{,}2`,
  "<mn>1</mn><mrow><mo>,</mo></mrow><mn>2</mn>");
expectMath(String.raw`\def\a{}\a \mathpunct{,}`,
  '<mo separator="true" lspace="0em" rspace="0.17em">,</mo>');
expectMath(String.raw`\def\a{}\a 1\mathord{.}2`, "<mn>1.2</mn>");
expectMath(String.raw`\def\a{}\a 1\mathrel{.}2`,
  '<mn>1</mn><mo mathvariant="normal">.</mo><mn>2</mn>');
expectMath(String.raw`\def\a{}\a 1\operatorname{.}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\def\a{}\a 1\not{2}3`, "<mn>1</mn><mn>2\u03383</mn>");
expectMath(String.raw`\def\a{}\a .{2}^2`, "<msup><mn>.2</mn><mn>2</mn></msup>");
expectMath(String.raw`\def\a{}\a 1.{2}^2`, "<msup><mn>1.2</mn><mn>2</mn></msup>");
expectMath("\\def\\a{}\\a 1%c\n.2", "<mn>1.2</mn>");
expectMath("\\def\\a{}\\a 1.%c\r\n2", "<mn>1.2</mn>");
expectMath(String.raw`\def\a{}\a \href{x}{.}2`, "<mn>.2</mn>", { trust: true });
expectMath(String.raw`\def\a{}\a .\href{x}{.2}`, '<mn href="x">..2</mn>', { trust: true });
expectError(String.raw`\frac{\let x}{2}`, "Expected }", 16);
expectError(String.raw`\sqrt{\let x}`, "Expected }", 13);
expectError(String.raw`\boxed{\let x}`, "Expected }", 14);
expectError(String.raw`\mathord{\let x}`, "Expected }", 16);

expectMath(String.raw`\genfrac{}{}{}{0}{a}{b}`,
  '<mfrac scriptlevel="0" displaystyle="true"><mrow><mi>a</mi></mrow>' +
  "<mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{}{}{}{1}{a}{b}`,
  '<mfrac scriptlevel="0" displaystyle="false"><mrow><mi>a</mi></mrow>' +
  "<mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{}{}{}{2}{a}{b}`,
  '<mfrac scriptlevel="1" displaystyle="false"><mrow><mi>a</mi></mrow>' +
  "<mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{}{}{}{3}{a}{b}`,
  '<mfrac scriptlevel="2" displaystyle="false"><mrow><mi>a</mi></mrow>' +
  "<mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{}{}{}{x}{a}{b}`,
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>");
const GFENCE_OPEN = '<mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">';
const GFENCE_CLOSE = '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">';
expectMath(String.raw`\genfrac{(}{)}{}{0}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{[}{]}{1pt}{0}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "[</mo>" +
  '<mfrac linethickness="0.1em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + "]</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{\langle}{\rangle}{}{}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "langle</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + "rangle</mo></mrow>");
expectMath(String.raw`\genfrac{\lbrace}{\rbrace}{}{}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "lbrace</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + "rbrace</mo></mrow>");
expectMath(String.raw`\genfrac{|}{|}{}{}{a}{b}`,
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{<}{>}{}{}{a}{b}`,
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{\sqrt{2}}{)}{}{}{a}{b}`,
  "<mrow><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{\alpha}{(}{}{}{a}{b}`,
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\genfrac{\relax(}{\relax)}{}{}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "(</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{(}{)}{}{2}{a}{b}^3`,
  '<msup><mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle><mn>3</mn></msup>");
expectMath(String.raw`\genfrac(){}{}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "(</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{\langle}{\rangle}{}{2}{a}{b}`,
  '<mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "langle</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + "rangle</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}{}{\textdegree}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "(</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{(}{)}{}{\&}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "(</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{(}{)}{}{0a}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}{}{10}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}{}{\relax 2}{a}{b}`,
  '<mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\def\d{\langle}\def\r{\rangle}\genfrac{\d}{\r}{}{}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "langle</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + "rangle</mo></mrow>");
expectMath(String.raw`\def\s{2}\genfrac{(}{)}{}{\s}{a}{b}`,
  '<mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}{}2{a}{b}`,
  '<mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  "<mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>" +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectError(String.raw`\genfrac{(}{)}{}{ 2}{a}{b}`,
  "Expected a textord in \\genfrac style", 16);
expectError(String.raw`\genfrac{(}{)}{}{{2}}{a}{b}`,
  "Expected a textord in \\genfrac style", 16);
expectError(String.raw`\genfrac{(}{)}{}{\text{x}}{a}{b}`,
  "Expected a textord in \\genfrac style", 16);
expectError(String.raw`\genfrac{(}{)}{}{\alpha}{a}{b}`,
  "Unsupported text command \\alpha", 17);
expectError(String.raw`\genfrac{(}{)}{}{^}{a}{b}`,
  'Unexpected character "^"', 17);
expectError(String.raw`\genfrac{(}{)}{}{~}{a}{b}`,
  "Expected a textord in \\genfrac style", 16);
expectError(String.raw`\genfrac{\sqrt}{}{}{}{a}{b}`, "Expected a math argument", 14);
expectError(String.raw`\genfrac`, "Expected a math argument", 8);
expectMath(String.raw`\genfrac{(}{)}{1ptx}{0}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "(</mo>" +
  '<mfrac linethickness="0.1em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}{xx1.5ptxx}{0}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "(</mo>" +
  '<mfrac linethickness="0.15em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{}{}{16384pt}{0}{a}{b}`,
  '<mfrac scriptlevel="0" displaystyle="true" linethickness="1638.4em">' +
  "<mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`a\above{1ptx} b`,
  '<mfrac linethickness="0.1em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>');
expectMath(String.raw`\genfrac{(}{)}1ptx{2}{a}{b}`,
  "<mrow>" + GFENCE_OPEN + "(</mo>" +
  '<mfrac linethickness="0.1em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + ")</mo></mrow>");
expectMath(String.raw`\genfrac{(}{)}1pt2{0}{a}{b}`,
  '<mstyle scriptlevel="1" displaystyle="false"><mrow>' + GFENCE_OPEN + "(</mo>" +
  '<mfrac linethickness="0.1429em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectMath(String.raw`\genfrac{(}{)}1pt\relax{0}{a}{b}`,
  '<mstyle scriptlevel="0" displaystyle="true"><mrow>' + GFENCE_OPEN + "(</mo>" +
  '<mfrac linethickness="0.1em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  GFENCE_CLOSE + ")</mo></mrow></mstyle>");
expectError(String.raw`\genfrac{(}{)}{  }{0}{a}{b}`, "Invalid size: ' '", 18);
expectError(String.raw`\genfrac{(}{)}{1zz}{0}{a}{b}`, "Invalid unit: 'zz'", 19);
expectError(String.raw`\genfrac{(}{)}{1ptx`, "Expected } after a size", 19);
expectError(String.raw`\genfrac{(}{)}1pt{0}{a}{b}`, "Expected }", 20);
expectError(String.raw`a\above{ } b`, "Invalid size: ' '", 10);

const target = { innerHTML: "previous" };
checks++;
try {
  render(String.raw`\textcolor{bad!}{x}`, target);
  ok(false, "Expected invalid color to throw through render");
} catch (error) {
  ok(error instanceof ParseError);
  ok(error.position === 11);
  deepStrictEqual(target.innerHTML, "previous");
}
expectMath(String.raw`\begin{matrix}\boxed{a}&b\end{matrix}`,
  '<mtable scriptlevel="0" displaystyle="false"><mtr><mtd><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="true"><mrow><mi>a</mi></mrow></mstyle></menclose></mtd>' +
  "<mtd><mi>b</mi></mtd></mtr></mtable>");

expectMath(String.raw`\begin{dcases}a&b\\c&d\end{dcases}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd><mtd style="text-align:left"><mi>b</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:left"><mi>c</mi></mtd><mtd style="text-align:left"><mi>d</mi></mtd></mtr>' +
  "</mtable></mrow>", { displayMode: true });
expectMath(String.raw`\begin{rcases}a&b\end{rcases}`,
  '<mrow><mtable scriptlevel="0" displaystyle="false">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd><mtd style="text-align:left"><mi>b</mi></mtd></mtr>' +
  '</mtable><mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\begin{drcases}a&b\end{drcases}`,
  '<mrow><mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd><mtd style="text-align:left"><mi>b</mi></mtd></mtr>' +
  '</mtable><mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>',
  { displayMode: true });
expectMath(String.raw`\begin{subarray}{c}a\\b\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center"><mi>a</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center"><mi>b</mi></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{subarray}{l}a\\b\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:left"><mi>b</mi></mtd></mtr></mtable>');
expectMath(String.raw`\begin{subarray}{}a\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">' +
  "<mtr><mtd><mi>a</mi></mtd></mtr></mtable>");
expectMath(String.raw`\begin{split}a&=b\\c&=d\end{split}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>d</mi></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{align*}a&=b\\c&=d\end{align*}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>d</mi></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{align}a&=b\\c&=d\end{align}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr>' +
  '<mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>d</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{align}a&=b\notag\\c&=d\tag{2}\end{align}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd></mtr>' +
  '<mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>d</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{gather*}a\\b\end{gather*}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  "<mtr><mtd><mi>a</mi></mtd></mtr><mtr><mtd><mi>b</mi></mtd></mtr></mtable>",
  { displayMode: true });
expectMath(String.raw`\begin{gather}a\\b\end{gather}`,
  '<mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd class="mtr-glue"></mtd><mtd><mi>a</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr>' +
  '<mtr><mtd class="mtr-glue"></mtd><mtd><mi>b</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{alignat*}{2}a&=b&c&=d\end{alignat*}`,
  '<mtable scriptlevel="0" displaystyle="true" style="border-collapse:collapse">' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding:0">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd>' +
  '<mtd style="text-align:left;padding:0"><mrow></mrow><mo>=</mo><mi>b</mi></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding:0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding:0"><mrow></mrow><mo>=</mo><mi>d</mi></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{alignat}{2}a&=b&c&=d\end{alignat}`,
  '<mtable scriptlevel="0" displaystyle="true" style="border-collapse:collapse">' +
  '<mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding:0">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd>' +
  '<mtd style="text-align:left;padding:0"><mrow></mrow><mo>=</mo><mi>b</mi></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding:0"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left;padding:0"><mrow></mrow><mo>=</mo><mi>d</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{equation*}x=y\end{equation*}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd><mi>x</mi><mo>=</mo><mi>y</mi></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{equation}x=y\end{equation}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd><mi>x</mi><mo>=</mo><mi>y</mi></mtd><mtd class="mtr-glue"></mtd>' +
  '<mtd class="mml-eqn-num"></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`\begin{equation*}a\\b\end{equation*}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd><mi>a</mi>' +
  '<mspace linebreak="newline"></mspace><mi>b</mi></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag{1}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mtext>(1)</mtext></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag*{foo}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mtext>foo</mtext></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag{\textbf{1}}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mrow><mtext>(</mtext><mtext mathvariant="bold">1</mtext>' +
  '<mtext>)</mtext></mrow></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`\begin{align*}a&=b\tag*{a b}\end{align*}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\begin{aligned}a&=b\tag{x}\end{aligned}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd>' +
  '<mtable scriptlevel="0" displaystyle="true"><mtr>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi></mtd>' +
  '</mtr></mtable></mtd><mtd width="50%"></mtd><mtd><mtext>(x)</mtext></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`a\notag b`, "<mi>a</mi><mi>b</mi>");

const cdTable = '<mtable scriptlevel="0" displaystyle="true" rowspacing="0.25em" columnspacing="0.5em">';
expectMath(String.raw`\begin{CD}A\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\begin{CD}A @>{f}>> B\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd><mtd><munderover>" +
  '<mo stretchy="true" minsize="3.0em">→</mo>' +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow></mrow></mpadded>" +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow><mrow><mi>f</mi></mrow></mrow></mpadded></munderover></mtd>" +
  "<mtd><mi>B</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\begin{CD}A @AAA B\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd><mtd>" +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" lspace="-1width" ' +
  'voffset="0.7em"><mrow></mrow></mpadded></mstyle>' +
  '<mo fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em">↑</mo>' +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" voffset="0.7em">' +
  "<mrow></mrow></mpadded></mstyle></mtd><mtd><mi>B</mi></mtd></mtr><mtr></mtr></mtable>",
  { displayMode: true });
expectMath(String.raw`\begin{CD}A @= B\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd><mtd>" +
  '<mover><mo stretchy="true" minsize="3.0em">=</mo>' +
  '<mpadded width="+0.6em" lspace="0.3em"></mpadded></mover></mtd>' +
  "<mtd><mi>B</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\begin{CD}A @| B\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd><mtd>" +
  '<mo fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em">∥</mo></mtd>' +
  "<mtd><mi>B</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\begin{CD}A @. B\end{CD}`,
  cdTable + '<mtr><mtd><mi>A</mi></mtd><mtd><mi mathvariant="normal"> </mi></mtd>' +
  "<mtd><mi>B</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\begin{CD}A @>{f}>> B\\@VVV @VVV\\C @>>> D\end{CD}`,
  cdTable + "<mtr><mtd><mi>A</mi></mtd><mtd><munderover>" +
  '<mo stretchy="true" minsize="3.0em">→</mo>' +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow></mrow></mpadded>" +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow><mrow><mi>f</mi></mrow></mrow></mpadded></munderover></mtd>" +
  "<mtd><mi>B</mi></mtd></mtr><mtr><mtd>" +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" lspace="-1width" ' +
  'voffset="0.7em"><mrow></mrow></mpadded></mstyle>' +
  '<mo fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em">↓</mo>' +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" voffset="0.7em">' +
  "<mrow></mrow></mpadded></mstyle></mtd><mtd></mtd><mtd>" +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" lspace="-1width" ' +
  'voffset="0.7em"><mrow></mrow></mpadded></mstyle>' +
  '<mo fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em">↓</mo>' +
  '<mstyle scriptlevel="1" displaystyle="false"><mpadded width="0" voffset="0.7em">' +
  "<mrow></mrow></mpadded></mstyle></mtd></mtr><mtr><mtd><mi>C</mi></mtd><mtd>" +
  "<munderover>" +
  '<mo stretchy="true" minsize="3.0em">→</mo>' +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow></mrow></mpadded>" +
  '<mpadded style="display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em">' +
  "<mrow></mrow></mpadded></munderover></mtd>" +
  "<mtd><mi>D</mi></mtd></mtr><mtr></mtr></mtable>", { displayMode: true });

expectError(String.raw`\begin{align}a&=b\end{align}`,
  "{align} can be used only in display mode.", 0);
expectError(String.raw`\begin{align*}a&=b\end{align*}`,
  "{align*} can be used only in display mode.", 0);
expectError(String.raw`\begin{alignat}{2}a&=b\end{alignat}`,
  "{alignat} can be used only in display mode.", 0);
expectError(String.raw`\begin{alignat*}{2}a&=b\end{alignat*}`,
  "{alignat*} can be used only in display mode.", 0);
expectError(String.raw`\begin{split}a&=b\end{split}`,
  "{split} can be used only in display mode.", 0);
expectError(String.raw`\begin{gather}a\end{gather}`,
  "{gather} can be used only in display mode.", 0);
expectError(String.raw`\begin{gather*}a\end{gather*}`,
  "{gather*} can be used only in display mode.", 0);
expectError(String.raw`\begin{equation}a\end{equation}`,
  "{equation} can be used only in display mode.", 0);
expectError(String.raw`\begin{equation*}a\end{equation*}`,
  "{equation*} can be used only in display mode.", 0);
expectError(String.raw`x\tag{1}`, "\\tag works only in display equations", 1);
expectError(String.raw`x\tag*{1}`, "\\tag works only in display equations", 1);
expectError(String.raw`x\tag{1}\tag{2}`, "Multiple \\tag", 8, { displayMode: true });
expectError(String.raw`\begin{align}a&=b\tag{1}\tag{2}\end{align}`,
  "Multiple \\tag", 24, { displayMode: true });
expectError(String.raw`\begin{subarray}{r}a\end{subarray}`,
  "Unknown column alignment: r", 17);
expectError(String.raw`\begin{subarray}{ll}a\end{subarray}`,
  "{subarray} can contain only one column", 16);
expectError(String.raw`\begin{subarray}{c}a&b\end{subarray}`,
  "A subarray row can have only one column", 20);
expectError(String.raw`\begin{alignat}{2}a&=b&c&=d&e&=f\end{alignat}`,
  "Too many columns in alignat row", 27, { displayMode: true });
expectError(String.raw`\begin{split}a&=b&c&=d\end{split}`,
  "Too many columns in split row", 17, { displayMode: true });
expectError(String.raw`\begin{equation}a&b\end{equation}`,
  "Too many columns in equation row", 17, { displayMode: true });
expectError(String.raw`\begin{CD}A\end{CD}`,
  "{CD} can be used only in display mode.", 0);
expectError(String.raw`\begin{CD}A @>{f}> B\end{CD}`,
  "Missing a > character to complete a CD arrow.", 20, { displayMode: true });
expectError(String.raw`\begin{CD}A @X B\end{CD}`,
  'Expected one of "<>AV=|." after @', 13, { displayMode: true });
expectError(String.raw`\begin{CD}A @>{f}@ B\end{CD}`,
  "Missing a > character to complete a CD arrow.", 17, { displayMode: true });
expectError(String.raw`\begin{CD}A\end{matrix}`,
  "Expected \\end{CD}, got \\end{matrix}", 11, { displayMode: true });
expectError(String.raw`\begin{CD}A`,
  "Expected \\\\ or \\cr or \\end", 11, { displayMode: true });
expectError(String.raw`\newcommand{\tag}{x}`, "Already defined \\tag", 12);
expectError(String.raw`\newcommand{\notag}{x}`, "Already defined \\notag", 12);

expectMath(String.raw`\gdef\a{x}\a`, "<mi>x</mi>");
expectMath(String.raw`{\gdef\a{x}}\a`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\def\a{x}{\gdef\a{y}}\a`, "<mrow></mrow><mi>y</mi>");
expectMath(String.raw`{\def\a{x}\gdef\a{y}\a}\a`, "<mrow><mi>y</mi></mrow><mi>y</mi>");
expectMath(String.raw`\edef\a{\frac12}\a`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`\def\a{x}\edef\b{\a\a}\b`, "<mi>x</mi><mi>x</mi>");
expectMath(String.raw`\def\a#1{#1}\edef\a{\a x}\a`, "<mi>x</mi>");
expectMath(String.raw`\def\b{x}\edef\a{\noexpand\b}\def\b{y}\a`, "<mi>y</mi>");
expectMath(String.raw`\xdef\a{\frac12}\a`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`{\def\b{x}\xdef\a{\b}}\a`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\let\a=\frac\a12`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`\let\a\alpha\a`, "<mi>α</mi>");
expectMath(String.raw`\let\a=x\a`, "<mi>x</mi>");
expectMath(String.raw`\def\a#1{#1}\let\b\a\b{x}`, "<mi>x</mi>");
expectMath(String.raw`\let\a=\alpha\def\alpha{x}\a`, "<mi>α</mi>");
expectMath(String.raw`\let\a=1\a\a`, "<mn>11</mn>");
expectMath(String.raw`\def\b{z}\futurelet\a\b xy`, "<mi>z</mi><mi>x</mi><mi>y</mi>");
expectMath(String.raw`\futurelet\a{x}{y}\a`, "<mrow><mi>x</mi></mrow><mrow><mi>y</mi></mrow><mi>x</mi>");
expectMath(String.raw`\global\def\a{x}\a`, "<mi>x</mi>");
expectMath(String.raw`\global\let\a=\frac\a12`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`\long\def\a{x}\a`, "<mi>x</mi>");
expectMath(String.raw`\def\b{x}\noexpand\b`, "");
expectMath(String.raw`\def\b{x}\noexpand\b y`, "<mi>y</mi>");
expectMath(String.raw`\noexpand\frac12`, "<mn>12</mn>");
expectMath(String.raw`\def\b{x}\noexpand\b^2`, "<msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\edef\a{\sqrt{x}}\a`, "<msqrt><mrow><mi>x</mi></mrow></msqrt>");
expectMath(String.raw`\edef\a{\text{x}}\a`, "<mtext>x</mtext>");

expectError(String.raw`\global x`, "Invalid token after macro prefix", 8);
expectError(String.raw`\global\newcommand{\a}{x}`, "Invalid token after macro prefix", 7);
expectError(String.raw`\let{a}=x`, "Expected a control word for \\let", 4);
expectMath(String.raw`\let\color=x\color`, "<mi>x</mi>");
expectError(String.raw`\edef\a{\unknown}\a`, "Undefined control sequence: \\unknown", 8);
expectError(String.raw`\edef\a{\def\b{x}}\a`, "Undefined control sequence: \\b", 12);
expectError(String.raw`\xdef\a{\unknown}`, "Undefined control sequence: \\unknown", 8);
expectError(String.raw`\edef\a{\noexpand\b}\def\b{x}\a`, "Undefined control sequence: \\b", 17);
expectError(String.raw`\gdef\a{x`, "Incomplete macro or argument", 9);

expectMath(String.raw`\expandafter`, "");
expectMath(String.raw`\expandafter x y`, "<mi>x</mi><mi>y</mi>");
expectMath(String.raw`\def\a{x}\def\b{y}\expandafter\a\b`, "<mi>x</mi><mi>y</mi>");
expectMath(String.raw`\def\a#1{[#1]}\def\b{y}\expandafter\a\b`,
  '<mo stretchy="false" lspace="0" rspace="0">[</mo><mi>y</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo>');
expectMath(String.raw`\def\a#1#2{#1+#2}\expandafter\a12`,
  "<mn>1</mn><mo>+</mo><mn>2</mn>");
expectMath(String.raw`\def\a#1{[#1]}\expandafter\a\relax`,
  '<mo stretchy="false" lspace="0" rspace="0">[</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo>');
expectMath(String.raw`\def\a#1{[#1]}\expandafter\a\relax\a y`,
  '<mo stretchy="false" lspace="0" rspace="0">[</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">[</mo><mi>y</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo>');
expectMath(String.raw`\expandafter\relax\def\a{x}\a`, "<mi>x</mi>");
expectMath(String.raw`\def\a{x}\noexpand\expandafter\a`, "<mi>x</mi>");
expectMath(String.raw`\def\a{x}\def\b{y}\expandafter\expandafter\a\b`, "<mi>x</mi><mi>y</mi>");
expectMath(String.raw`\def\a{x}\edef\b{\expandafter\a c}\b`, "<mi>x</mi><mi>c</mi>");
expectError(String.raw`\expandafter\unknown x`, "Unsupported command \\unknown", 12);
expectError(String.raw`\expandafter\def\a{x}\a`, "Undefined control sequence: \\a", 16);
expectError(String.raw`\def\a{x}\expandafter\a\unknown`, "Undefined control sequence: \\unknown", 23);
expectError(String.raw`\expandafter\expandafter\a\b`, "Undefined control sequence: \\a", 24);
expectError(String.raw`\csname foo\endcsname`, "Unsupported command \\csname", 0);
expectError(String.raw`\edef\a{\csname x\endcsname}\a`, "Undefined control sequence: \\csname", 8);

expectMath(String.raw`\def\frac{x}\frac`, "<mi>x</mi>");
expectMath(String.raw`\def\frac#1#2{#2+#1}\frac12`, "<mn>2</mn><mo>+</mo><mn>1</mn>");
expectMath(String.raw`\renewcommand{\sqrt}[1]{#1+1}\sqrt2`, "<mn>2</mn><mo>+</mo><mn>1</mn>");
expectMath(String.raw`\def\sqrt#1{#1!}\sqrt2`, "<mn>2</mn><mo>!</mo>");
expectMath(String.raw`\def\text#1{#1}\text{x}`, "<mi>x</mi>");
expectMath(String.raw`\def\color{red}\color`, "<mi>r</mi><mi>e</mi><mi>d</mi>");
expectMath(String.raw`\let\frac=\relax\frac12`, "<mn>12</mn>");
expectMath(String.raw`\renewcommand{\@char}{x}\@char`, "<mi>x</mi>");
expectMath(String.raw`{\def\rm{x}\rm}\rm`,
  "<mrow><mi>x</mi></mrow><mrow></mrow>");
expectMath(String.raw`\def\a#1#{#1}\a 1{x}`,
  "<mn>1</mn><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\a#1#{#1}\a 1{y}z`,
  "<mn>1</mn><mrow><mi>y</mi></mrow><mi>z</mi>");
expectMath(String.raw`\edef\a#{}`, "");
expectMath(String.raw`\def\a#1#{A#1B}\a 1{x}`,
  "<mi>A</mi><mn>1</mn><mi>B</mi><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\c{alt=a  b}\includegraphics[\c]{x.png}`,
  '<mglyph alt="a b" height="0.9em" src="x.png"></mglyph>', { trust: true });

expectMath(String.raw`\'{e}`, '<mover accent="true"><mrow><mi>e</mi></mrow><mo>ˊ</mo></mover>');
expectMath(String.raw`\'e`, '<mover accent="true"><mi>e</mi><mo>ˊ</mo></mover>');
expectMath(String.raw`\~x`, '<mover accent="true"><mi>x</mi><mo>˜</mo></mover>');
expectMath(String.raw`\u x`, '<mover accent="true"><mi>x</mi><mo>˘</mo></mover>');
expectMath(String.raw`\'{\text{e}}`,
  '<mover accent="true"><mrow><mtext>e</mtext></mrow><mo>ˊ</mo></mover>');
expectMath(String.raw`\'\alpha`, '<mover accent="true"><mi>α</mi><mo>ˊ</mo></mover>');
expectMath(String.raw`\'\frac12`,
  '<mover accent="true"><mfrac><mn>1</mn><mn>2</mn></mfrac><mo>ˊ</mo></mover>');
expectMath(String.raw`\'x^2`,
  '<msup><mover accent="true"><mi>x</mi><mo>ˊ</mo></mover><mn>2</mn></msup>');
expectMath(String.raw`\'\text{}`,
  '<mover accent="true"><mrow></mrow><mo>ˊ</mo></mover>');
expectMath(String.raw`\'\mathbf{x}`,
  '<mover accent="true"><mrow><mi mathvariant="bold">x</mi></mrow><mo>ˊ</mo></mover>');
expectMath(String.raw`\'\not=`,
  '<mover accent="true"><mi mathvariant="normal"≯</mi><mo>ˊ</mo></mover><mo>=</mo>');
expectMath(String.raw`\textcircled x`,
  '<mover accent="true"><mi>x</mi><mo>◯</mo></mover>');
expectError(String.raw`\'`, "Expected a math argument", 2);
expectError(String.raw`\' x`, "Expected a math argument", 2);
expectError(String.raw`\'\sqrt2`, "Expected a math argument", 2);
expectError(String.raw`x^\'y`, "Expected a grouped argument for \\'", 2);

const OPERATOR_MI = '<mi mathvariant="normal" style="margin-inline-start:0.166667em">';
const OPERATOR_CALL = '<mo lspace="0" rspace="0.166667em">\u2061</mo>';
expectMath(String.raw`\operatorname{\text{rank}}`,
  OPERATOR_MI + "rank</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\alpha}`,
  OPERATOR_MI + "α</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{x_1}`,
  OPERATOR_MI + '<msub><mi mathvariant="normal">x</mi><mn>1</mn></msub></mi>' + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\frac12}`,
  OPERATOR_MI + "<mfrac><mn>1</mn><mn>2</mn></mfrac></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\textcolor{red}{x}}`,
  OPERATOR_MI + '<mstyle mathcolor="red"><mrow><mi mathvariant="normal">x</mi></mrow>' +
  "</mstyle></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{{a+b}}`,
  OPERATOR_MI + '<mrow><mi mathvariant="normal">a</mi><mo>+</mo>' +
  '<mi mathvariant="normal">b</mi></mrow></mi>' + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{a b}}`,
  OPERATOR_MI + "a&#160;b</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname*{\text{argmax}}_x`,
  '<msub style="margin-inline:0.166667em"><mrow><mi mathvariant="normal">argmax</mi>' +
  '<mo lspace="0" rspace="0">\u2061</mo></mrow><mi>x</mi></msub>');
expectMath(String.raw`\operatorname{a\;b}`,
  OPERATOR_MI + "a\u2005\u200ab</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{a\quad b}`,
  OPERATOR_MI + "a b</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{\'{e}}}`,
  OPERATOR_MI + '<mover accent="true"><mtext>e</mtext><mo>ˊ</mo></mover></mi>' + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\color{red}x}`,
  OPERATOR_MI + '<mstyle mathcolor="red"><mi mathvariant="normal">x</mi></mstyle></mi>' +
  OPERATOR_CALL);
expectMath(String.raw`\operatorname{\left(x\right)}`,
  OPERATOR_MI + '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" ' +
  'lspace="0" rspace="0">(</mo><mi mathvariant="normal">x</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)' +
  "</mo></mrow></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\sin x}`,
  OPERATOR_MI + OPERATOR_MI + 'sin</mi><mo lspace="0" rspace="0.166667em">\u2061</mo>' +
  '<mi mathvariant="normal">x</mi></mi>' + OPERATOR_CALL);
expectError(String.raw`\operatorname{\textdegree}`, "Unsupported command \\textdegree", 14);
expectMath(String.raw`\operatorname x`, OPERATOR_MI + "x</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname\alpha`, OPERATOR_MI + "α</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname1`, OPERATOR_MI + "1</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname x^2`,
  '<msup style="margin-inline:0.166667em"><mrow><mi mathvariant="normal">x</mi>' +
  '<mo lspace="0" rspace="0">⁡</mo></mrow><mn>2</mn></msup>');
expectMath(String.raw`\operatorname\sin`,
  OPERATOR_MI + OPERATOR_MI + "sin</mi>" + OPERATOR_CALL + "</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname|`, OPERATOR_MI + "∣</mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{}}`,
  OPERATOR_MI + "<mrow></mrow></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{}x}`,
  OPERATOR_MI + '<mrow></mrow><mi mathvariant="normal">x</mi></mi>' + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{a}\text{}}`,
  OPERATOR_MI + "<mtext>a</mtext><mrow></mrow></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\text{}{}}`,
  OPERATOR_MI + "<mrow></mrow><mrow></mrow></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\'{e}}`,
  OPERATOR_MI + '<mover accent="true"><mrow><mi mathvariant="normal">e</mi></mrow>' +
  "<mo>ˊ</mo></mover></mi>" + OPERATOR_CALL);
expectMath(String.raw`\operatorname{\'e}`,
  OPERATOR_MI + '<mover accent="true"><mi mathvariant="normal">e</mi><mo>ˊ</mo></mover></mi>' +
  OPERATOR_CALL);
expectError(String.raw`\operatorname\sqrt2`, "Expected a text group", 13);
expectError(String.raw`\operatorname\mathrm x`, "Expected a text group", 13);
expectError(String.raw`\operatorname\frac12`, "Expected a text group", 13);
expectError(String.raw`\operatorname`, "Expected a text group", 13);
expectError(String.raw`\operatorname{\unknown}`, "Unsupported command \\unknown", 14);
expectError(String.raw`\operatorname{\text{a}`, "Expected }", 22);
expectError(String.raw`\operatorname{\frac12`, "Expected }", 21);
expectError(String.raw`\operatorname{\textcolor{bad!}{x}}`, 'Invalid color "bad!"', 25);
expectError(String.raw`\operatorname{x_1`, "Expected }", 17);

expectMath(String.raw`\def\a{x}\text{a \a \kern1em b}`,
  '<mrow><mtext>a&#160;x</mtext><mspace width="1em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\def\a#1{#1\show}\a\rule{0pt}{0pt}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" ' +
  'width="0em" height="0em"></mspace></mpadded>');
expectMath(String.raw`\begin{matrix}\hline a\end{matrix}`,
  '<menclose notation="left"><mtable scriptlevel="0" displaystyle="false">' +
  '<mtr><mtd><mi>a</mi></mtd></mtr></mtable></menclose>');
expectMath(String.raw`\begin{array}{cc}a&b\\\hline c&d\end{array}`,
  '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0" rowlines="solid">' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd>' +
  '<mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em"><mi>b</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>c</mi></mrow></mtd>' +
  '<mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em"><mi>d</mi></mtd></mtr></mtable>');
expectMath(String.raw`\begin{array}{}a\end{array}`,
  '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0">' +
  '<mtr><mtd><mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd></mtr></mtable>');
expectMath(String.raw`\begin{array}c a\end{array}`,
  '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0">' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd></mtr></mtable>');
expectMath(String.raw`\begin{array}{c}a&b\end{array}`,
  '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0"><mtr>' +
  '<mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd><mtd><mi>b</mi></mtd></mtr></mtable>');
expectMath(String.raw`\begin{array}{|}a\end{array}`,
  '<menclose notation="top bottom"><mtable scriptlevel="0" displaystyle="false" style="border-spacing:0">' +
  '<mtr><mtd><mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd></mtr></mtable></menclose>');
expectMath(String.raw`\begin{array}{\relax c}a\end{array}`,
  '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0">' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd></mtr></mtable>');
expectMath(String.raw`\begin{alignedat}1a\end{alignedat}`,
  '<mtable scriptlevel="0" displaystyle="true" style="border-collapse:collapse"><mtr>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding:0">' +
  '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>' +
  '<mrow><mi>a</mi></mrow></mtd></mtr></mtable>', { displayMode: true });
expectError(String.raw`\begin{alignedat}{+2}a\end{alignedat}`,
  "Expected a positive column number", 18, { displayMode: true });
expectError(String.raw`\begin{array}{x}a\end{array}`,
  'Unsupported array column "x"', 14);
expectError(String.raw`\def\a#1{#1\expandafter}\a\rule{0pt}{0pt}`, 'Invalid size: "{"', 31);
expectError(String.raw`\def\a#1{#1\noexpand}\text{a \a \rule{0pt}{0pt} b} y`,
  'Invalid size: "{"', 37);
expectMath(String.raw`\def\a#1{#1\show}\text{a \a \fbox{q} b} y`,
  '<mrow><mtext>a&#160;</mtext><menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  '<mtext>q&#160;b</mtext></mstyle></menclose><mtext>&#160;y</mtext></mrow>');
expectMath(String.raw`\def\a#1{#1\show}\text{a \textbf{\a \fbox{q} b}} y`,
  '<mrow><mtext>a&#160;</mtext><menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  '<mrow><mtext mathvariant="bold">q</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">b</mtext></mrow></mstyle></menclose><mtext>&#160;y</mtext></mrow>');
expectMath(String.raw`\def\a#1{#1\show}\text{a \a \phantom{q} b} y`,
  '<mrow><mtext>a&#160;</mtext><mphantom><mtext>q&#160;b</mtext></mphantom>' +
  '<mtext>&#160;y</mtext></mrow>');
expectMath(String.raw`\def\a#1{#1\show}\text{a \a \underline{q} b} y`,
  '<mrow><mtext>a&#160;</mtext><munder accentunder="true"><mtext>q&#160;b</mtext>' +
  '<mo stretchy="true">‾</mo></munder><mtext>&#160;y</mtext></mrow>');
expectMath(String.raw`\def\a#1{#1\expandafter}\text{a \a \textcircled{q} b} y`,
  '<mrow><mtext>a&#160;</mtext><mover accent="true"><mtext>q</mtext><mo>◯</mo></mover>' +
  '<mtext>&#160;b</mtext></mrow><mi>y</mi>');
expectMath(String.raw`\def\a#1{#1\show}\text{a \a \url{http://x} b} y`,
  '<mrow><mtext>a&#160;</mtext><mstyle mathcolor="#cc0000"><mtext>\\url</mtext></mstyle>' +
  '<mtext>&#160;y</mtext></mrow>');
expectError(String.raw`\def\a#1{#1\show}\text{a \a \hspace*{1em} b} y`,
  "Invalid size: '\\relax'", 28);
expectError(String.raw`\def\a#1{#1\expandafter}\text{a \a \raisebox{1pt}{q} b} y`,
  "Invalid size: '\\expandafter'", 11);
expectError(String.raw`\def\a#1{#1\show}\text{a \a \textcircled{q} b} y`,
  "Unexpected }", 45);

const addedSymbols = "And Box Bumpeq Cap Cup Diamond Doteq Finv Game Join Lleftarrow Lsh P Rrightarrow Rsh S Subset Supset Vdash Vvdash allowbreak amalg angle approxeq backepsilon backprime backsim backsimeq barwedge because beth between bigcirc bigsqcup bigstar bigtriangledown bigtriangleup biguplus blacklozenge blacksquare blacktriangle blacktriangledown blacktriangleleft blacktriangleright bowtie boxdot boxminus boxplus boxtimes bumpeq cdotp centerdot checkmark circeq circlearrowleft circlearrowright circledR circledS circledcirc circleddash clubsuit complement curlyeqprec curlyeqsucc curlyvee curlywedge curvearrowleft curvearrowright dag dagger daleth dashleftarrow dashrightarrow ddag ddagger degree diagdown diagup diamondsuit digamma divideontimes doteqdot dotplus doublebarwedge doublecap doublecup downdownarrows downharpoonleft downharpoonright eqcirc eqsim eqslantgtr eqslantless eth fallingdotseq flat frown geqq geqslant ggg gggtr gimel gnapprox gneq gneqq gnsim gt gtrapprox gtrdot gtreqless gtreqqless gtrless gtrsim heartsuit hslash imageof intercal intop ldotp leadsto leftarrowtail leftharpoondown leftharpoonup leftleftarrows leftrightarrows leftrightsquigarrow leftthreetimes leqq leqslant lessapprox lessdot lesseqgtr lesseqqgtr lessgtr lesssim lhd lll llless lnapprox lneq lneqq lnsim looparrowleft looparrowright lozenge lt ltimes maltese mathellipsis mathsterling measuredangle mho multimap nLeftarrow nLeftrightarrow nRightarrow nVDash nVdash natural ncong nearrow ngeq ngtr nleftarrow nleftrightarrow nleq nless nmid nobreak nobreakspace nparallel nprec npreceq nrightarrow nsim nsubseteq nsucc nsucceq nsupseteq ntriangleleft ntrianglelefteq ntriangleright ntrianglerighteq nvDash nvdash nwarrow oiiint oiint origof owns pitchfork pounds precapprox preccurlyeq precnapprox precneqq precnsim precsim prime restriction rhd rightarrowtail rightharpoondown rightharpoonup rightleftarrows rightrightarrows rightsquigarrow rightthreetimes risingdotseq rtimes searrow sharp shortmid shortparallel smallfrown smallint smallsetminus smallsmile smile space spadesuit sphericalangle sqsubset sqsubseteq sqsupset sqsupseteq square subseteqq subsetneq subsetneqq succapprox succcurlyeq succnapprox succneqq succnsim succsim supseteqq supsetneq supsetneqq surd swarrow therefore thickapprox thicksim triangle triangledown triangleleft trianglelefteq triangleq triangleright trianglerighteq twoheadleftarrow twoheadrightarrow unlhd unrhd upharpoonleft upharpoonright upuparrows vDash varpropto vartriangle vartriangleleft vartriangleright varvdots veebar wp wr yen".split(" ");
for (const name of addedSymbols) {
  checks++;
  const markup = renderToString("\\" + name);
  ok(markup.startsWith(INLINE) && markup.endsWith("</math>"), name);
}
ok(addedSymbols.length >= 250, "Expected the expanded symbol set");

const addedCommands = "notni gvertneqq lvertneqq ngeqq ngeqslant nleqq nleqslant nshortmid nshortparallel nsubseteqq nsupseteqq varsubsetneq varsubsetneqq varsupsetneq varsupsetneqq vdots textcopyright textregistered ordinarycolon dblcolon coloncolon coloneqq colonequals Coloneqq coloncolonequals eqqcolon equalscolon Eqqcolon equalscoloncolon coloneq colonminus Coloneq coloncolonminus eqcolon minuscolon Eqcolon minuscoloncolon colonapprox Colonapprox coloncolonapprox colonsim Colonsim coloncolonsim vcentcolon ratio ulcorner urcorner llcorner lrcorner llbracket rrbracket lBrace rBrace minuso mapsfrom iff implies impliedby arcctg arctg ch cosec cotg ctg cth sh th tg argmax argmin injlim projlim varlimsup varliminf varinjlim varprojlim plim varGamma varDelta varTheta varLambda varXi varPi varSigma varUpsilon varPhi varPsi varOmega Bbbk mathstrut copyright darr dArr Darr lang rang uarr uArr Uarr N R Z alef alefsym Alpha Beta Chi Epsilon Eta Iota Kappa Mu Nu Omicron Rho Tau Zeta bull clubs diamonds hearts spades cnums Complex Dagger empty exist harr hArr Harr larr lArr Larr rarr rArr Rarr lrarr lrArr Lrarr image infin isin natnums plusmn real reals Reals sdot sect sub sube supe thetasym weierp relax colon dots dotso dotsc dotsb dotsm dotsi dotsx DOTSI DOTSB DOTSX".split(" ");
for (const name of addedCommands) {
  checks++;
  const markup = renderToString("\\" + name);
  ok(markup.startsWith(INLINE) && markup.endsWith("</math>"), name);
}
ok(addedCommands.length >= 140, "Expected the expanded command set");

const addedFeatureCases = [
  ...addedCommands.map((name) => "\\" + name),
  String.raw`\mathord{x}`,
  String.raw`\mathbin{+}`,
  String.raw`\mathrel{=}`,
  String.raw`\mathopen{(}`,
  String.raw`\mathclose{)}`,
  String.raw`\mathpunct{,}`,
  String.raw`\mathinner{x+y}`,
  String.raw`\mathord{+}`,
  String.raw`\mathord{ab}`,
  String.raw`\mathord{2}`,
  String.raw`\mathbin{x}`,
  String.raw`\mathbin{2}`,
  String.raw`\mathbin{xy}`,
  String.raw`\mathbin{\alpha}`,
  String.raw`\mathbin{\frac12}`,
  String.raw`\mathbin{\sin}`,
  String.raw`\mathbin{\text{x}}`,
  String.raw`\mathbin{\mathrm{x}}`,
  String.raw`\mathbin{\mathbf{x}}`,
  String.raw`\mathbin{\boldsymbol{x}}`,
  String.raw`\mathbin{\mathit{x}}`,
  String.raw`\mathopen{x}`,
  String.raw`\mathclose{x}`,
  String.raw`\mathpunct{x}`,
  String.raw`\mathinner{}`,
  String.raw`\mathbin{}`,
  String.raw`\mathord{}`,
  String.raw`\mathbin{+}_i`,
  String.raw`\mathopen{2}`,
  String.raw`\mathop{x}`,
  String.raw`\mathop{x}_0`,
  String.raw`\mathop{x}^1`,
  String.raw`\mathop{x}_0^1`,
  String.raw`\mathop{x}\limits_0`,
  String.raw`\mathop{x}\limits^1`,
  String.raw`\mathop{x}\limits_0^1`,
  String.raw`\mathop{x}\nolimits_0^1`,
  String.raw`\mathop{ab}`,
  String.raw`\mathop{\sin}`,
  String.raw`\mathop\frac12`,
  String.raw`\mathop{}`,
  String.raw`\mathop{+}`,
  String.raw`\mathop{x}\limits`,
  String.raw`\left(x\middle|y\right)`,
  String.raw`\left(\middle|\right)`,
  String.raw`\left(\middle/\right)`,
  String.raw`\left(\middle\|\right)`,
  String.raw`\left(\middle\vert\right)`,
  String.raw`\left(\middle.\right)`,
  String.raw`\left(\middle\langle\right)`,
  String.raw`\left(\middle\uparrow\right)`,
  String.raw`\left(\left(\middle|\right)\middle|\right)`,
  String.raw`{\left(\middle|\right)}`,
  String.raw`\left( x+{\middle|} \right)`,
  String.raw`a\kern 1em b`,
  String.raw`a\kern1.5em b`,
  String.raw`a\kern-0.5em b`,
  String.raw`a\mkern18mu b`,
  String.raw`a\mkern-9mu b`,
  String.raw`a\hskip 1pt b`,
  String.raw`a\mskip 9mu b`,
  String.raw`a\hspace{1em}b`,
  String.raw`a\hspace*{1em}b`,
  String.raw`a\rule{1em}{2pt}b`,
  String.raw`a\rule[1pt]{1em}{2pt}b`,
  String.raw`\rule{0pt}{1em}`,
  String.raw`\kern1em`,
  String.raw`\kern1mm`,
  String.raw`\kern1cm`,
  String.raw`\kern1in`,
  String.raw`\kern1ex`,
  String.raw`\kern1pt`,
  String.raw`\kern1bp`,
  String.raw`\kern1pc`,
  String.raw`\kern1px`,
  String.raw`\kern1sp`,
  String.raw`\kern1dd`,
  String.raw`\kern1cc`,
  String.raw`\kern1nd`,
  String.raw`\kern1nc`,
  String.raw`\kern+1em`,
  String.raw`\kern.5em`,
  String.raw`\kern1 mu`,
  String.raw`\mkern1mu`,
  String.raw`\mkern3mu`,
  String.raw`\mkern4mu`,
  String.raw`\mkern5mu`,
  String.raw`\mkern6mu`,
  String.raw`\mkern-3mu`,
  String.raw`\mkern-1mu`,
  String.raw`\kern-5mu`,
  String.raw`\rule[-1pt]{1em}{2pt}`,
  String.raw`\rule[2pt]{1em}{2pt}`,
  String.raw`\rule{1em}{0pt}`,
  String.raw`\rule{1pt}{2pt}`,
  String.raw`\rule[0pt]{1em}{2pt}`,
  String.raw`\rule{1em}{2pt}_2^3`,
  String.raw`\kern1em^2`,
  String.raw`\hspace{1em}^2`,
  String.raw`\hspace*{0pt}`,
  String.raw`\hspace{-1em}`,
  String.raw`\rule{1em}{2pt}^2`,
  String.raw`{\scriptstyle\kern1em}`,
  String.raw`{\scriptstyle\mkern18mu}`,
  String.raw`{\scriptstyle\hspace{1em}}`,
  String.raw`{\scriptstyle\rule{1em}{2pt}}`,
  String.raw`\scriptstyle\kern1em`,
  String.raw`\scriptstyle\mkern18mu`,
  String.raw`\scriptstyle\kern1ex`,
  String.raw`\scriptscriptstyle\kern1ex`,
  String.raw`\scriptscriptstyle\kern1pt`,
  String.raw`\displaystyle\kern1em`,
  String.raw`\textstyle\kern1em`,
  String.raw`\scriptstyle\rule{1em}{1ex}`,
  String.raw`\scriptstyle\rule[1ex]{1em}{1ex}`,
  String.raw`\mathllap{x}`,
  String.raw`\mathrlap{xy}`,
  String.raw`\mathclap{x}`,
  String.raw`\llap{x}`,
  String.raw`\rlap{xy}`,
  String.raw`\clap{x}`,
  String.raw`\mathllap{xy}`,
  String.raw`\mathclap{x+y}`,
  String.raw`\llap x`,
  String.raw`\llap{x}^2`,
  String.raw`\pmb{x}`,
  String.raw`\pmb{x+y}`,
  String.raw`\pmb{}`,
  String.raw`\pmb\alpha`,
  String.raw`\pmb{x}^2`,
  String.raw`\pmb{\alpha}`,
  String.raw`\vcenter{\frac12}`,
  String.raw`\vcenter{x}`,
  String.raw`\vcenter x^2`,
  String.raw`\vcenter{x}^2`,
  String.raw`\vcenter{}`,
  String.raw`\vcenter{ab}`,
  String.raw`\raisebox{2pt}{x}`,
  String.raw`\raisebox{-2pt}{x}`,
  String.raw`\raisebox{0.5em}{x}`,
  String.raw`\raisebox{2pt}{a b}`,
  String.raw`\raisebox{+2pt}{x}`,
  String.raw`\raisebox{-0.50em}{x}`,
  String.raw`\raisebox{2pt}{x}^2`,
  String.raw`\reflectbox{x}`,
  String.raw`\mathreflectbox{x}`,
  String.raw`\reflectbox{abc}`,
  String.raw`\mathreflectbox{ab}`,
  String.raw`\mathreflectbox{\frac12}`,
  String.raw`\mathreflectbox{x}^2`,
  String.raw`\reflectbox{x}^2`,
  String.raw`\tiny x`,
  String.raw`{\small x}+y`,
  String.raw`\large\frac12`,
  String.raw`\Huge x`,
  String.raw`a\sixptsize b`,
  String.raw`\scriptsize x`,
  String.raw`\footnotesize x`,
  String.raw`\normalsize x`,
  String.raw`\Large x`,
  String.raw`\LARGE x`,
  String.raw`\huge x`,
  String.raw`\Huge a \small b`,
  String.raw`\verb|a+b|`,
  String.raw`\verb*|a b|`,
  String.raw`\verb!x^2!`,
  String.raw`\verb|a b|`,
  String.raw`\verb+x+`,
  String.raw`\verb~x~`,
  String.raw`\verb|x|^2`,
  String.raw`\verb||`,
  String.raw`\verb|\alpha|`,
  String.raw`\verb|<>&|`,
  String.raw`\verb|a  b|`,
  String.raw`\verb*|a  b|`,
  String.raw`\varGamma+\Alpha`,
  String.raw`\Bbbk+\N+\R+\Z+\cnums+\Complex+\natnums+\reals+\Reals`,
  String.raw`\mathstrut x`,
  String.raw`\underbar{x}`,
  String.raw`\newline x`,
  String.raw`\copyright`,
  String.raw`\darr \uarr \larr \rarr \harr \lArr \lrArr`,
  String.raw`\lang x \rang`,
  String.raw`\bull \clubs \diamonds \hearts \spades`,
  String.raw`\empty \exist \infin \isin \plusmn \sdot \sub \sube \supe`,
  String.raw`\sect \thetasym \weierp \image \real`,
  String.raw`\alef \alefsym \sect`,
  String.raw`\empty`,
  String.raw`\notni`,
  String.raw`\gvertneqq`,
  String.raw`\lvertneqq`,
  String.raw`\ngeqq`,
  String.raw`\ngeqslant`,
  String.raw`\nleqq`,
  String.raw`\nleqslant`,
  String.raw`\nshortmid`,
  String.raw`\nshortparallel`,
  String.raw`\nsubseteqq`,
  String.raw`\nsupseteqq`,
  String.raw`\varsubsetneq`,
  String.raw`\varsubsetneqq`,
  String.raw`\varsupsetneq`,
  String.raw`\varsupsetneqq`,
  String.raw`\vdots`,
  String.raw`\textcopyright`,
  String.raw`\textregistered`,
  String.raw`\ordinarycolon`,
  String.raw`\dblcolon`,
  String.raw`\coloncolon`,
  String.raw`\coloneqq`,
  String.raw`\colonequals`,
  String.raw`\Coloneqq`,
  String.raw`\coloncolonequals`,
  String.raw`\eqqcolon`,
  String.raw`\equalscolon`,
  String.raw`\Eqqcolon`,
  String.raw`\equalscoloncolon`,
  String.raw`\coloneq`,
  String.raw`\colonminus`,
  String.raw`\Coloneq`,
  String.raw`\coloncolonminus`,
  String.raw`\eqcolon`,
  String.raw`\minuscolon`,
  String.raw`\Eqcolon`,
  String.raw`\minuscoloncolon`,
  String.raw`\colonapprox`,
  String.raw`\Colonapprox`,
  String.raw`\coloncolonapprox`,
  String.raw`\colonsim`,
  String.raw`\Colonsim`,
  String.raw`\coloncolonsim`,
  String.raw`\vcentcolon`,
  String.raw`\ratio`,
  String.raw`\ulcorner`,
  String.raw`\urcorner`,
  String.raw`\llcorner`,
  String.raw`\lrcorner`,
  String.raw`\llbracket`,
  String.raw`\rrbracket`,
  String.raw`\lBrace`,
  String.raw`\rBrace`,
  String.raw`\minuso`,
  String.raw`\mapsfrom`,
  String.raw`\iff`,
  String.raw`\implies`,
  String.raw`\impliedby`,
  String.raw`\arcctg+\arctg+\ch+\cosec+\cotg+\ctg+\cth+\sh+\th+\tg`,
  String.raw`\argmax_x+\argmin_x+\injlim_i+\projlim_i`,
  String.raw`\varlimsup_{x\to0}`,
  String.raw`\varliminf_{x\to0}`,
  String.raw`\varinjlim_{i}`,
  String.raw`\varprojlim_{i}`,
  String.raw`\plim_{x}`,
  String.raw`\plim_{x}^{y}`,
  String.raw`\plim\nolimits_{x}`,
  String.raw`\varlimsup\limits_{x}`,
  String.raw`\varlimsup\nolimits_{x}`,
  String.raw`\textcircled{x}`,
  String.raw`\textcircled{1}`,
  String.raw`\textcircled{ab}`,
  String.raw`\textcircled{x}^2`,
  String.raw`\textcircled{\frac12}`,
  String.raw`\text{\textcopyright}`,
  String.raw`\text{\textregistered}`,
  String.raw`\text{\textdegree}`,
  String.raw`\text{\textsterling}`,
  String.raw`\text{\textdollar}`,
  String.raw`\text{\textendash}`,
  String.raw`\text{\textemdash}`,
  String.raw`\text{\textquoteleft}`,
  String.raw`\text{\textquoteright}`,
  String.raw`\text{\textquotedblleft}`,
  String.raw`\text{\textquotedblright}`,
  String.raw`\text{\textless}`,
  String.raw`\text{\textgreater}`,
  String.raw`\text{\textbar}`,
  String.raw`\text{\textbardbl}`,
  String.raw`\text{\textellipsis}`,
  String.raw`\text{a\textellipsis b}`,
  String.raw`\text{\textdagger}`,
  String.raw`\text{\textdaggerdbl}`,
  String.raw`\text{\copyright}`,
  String.raw`\hbox{x}`,
  String.raw`\hbox{a b}`,
  String.raw`\\`,
  String.raw`a\\b`,
  String.raw`a\textcircled{2}`,
  String.raw`\mathbin{\mathsf{x}}`,
  String.raw`\mathbin{\mathbb{R}}`,
  String.raw`\mathbin{\text{ab}}`,
  String.raw`\mathbin{\operatorname{foo}}`,
  String.raw`\mathbin{\sum}`,
  String.raw`\mathbin{{x}}`,
  String.raw`\mathbin{{xy}}`,
  String.raw`\mathrel{\sum}`,
  String.raw`\mathrel{\le}`,
  String.raw`\mathord{\text{x}}`,
  String.raw`\mathopen{\langle}`,
  String.raw`\mathclose{\rangle}`,
  String.raw`\mathinner{+}`,
  String.raw`\exists`,
  String.raw`\forall`,
  String.raw`\nexists`,
  String.raw`\neg`,
  String.raw`\lnot`,
  String.raw`\top`,
  String.raw`\bot`,
  String.raw`\hspace*{1em}^2`,
  String.raw`\hspace*{1em}_2`,
  String.raw`\hspace{1em}_2`,
  String.raw`\argmax\nolimits_x`,
  String.raw`\argmax\limits_x`,
  String.raw`\injlim\limits_i`,
  String.raw`\injlim\nolimits_i`,
];

const environmentParityCases = [
  String.raw`\begin{cases}a&b\\c&d\end{cases}`,
  String.raw`\begin{aligned}a&=b\\c&=d\end{aligned}`,
  String.raw`\begin{alignedat}{2}a&=b&c&=d\end{alignedat}`,
  String.raw`\begin{gathered}a\\b\end{gathered}`,
  String.raw`\begin{pmatrix}a&b\\c&d\end{pmatrix}`,
  String.raw`\begin{smallmatrix}a&b\\c&d\end{smallmatrix}`,
  String.raw`\begin{array}{cc}a&b\\c&d\end{array}`,
  String.raw`\begin{dcases}a&b\\c&d\end{dcases}`,
  String.raw`\begin{dcases}a&b\\c&d\end{dcases}^2`,
  String.raw`\begin{rcases}a&b\\c&d\end{rcases}`,
  String.raw`\begin{drcases}a&b\\c&d\end{drcases}`,
  String.raw`\begin{rcases}x\end{rcases}^2`,
  String.raw`\begin{subarray}{c}a\\b\end{subarray}`,
  String.raw`\begin{subarray}{l}a\\b\end{subarray}`,
  String.raw`\begin{subarray}{}a\end{subarray}`,
  String.raw`\begin{subarray}{c}\frac12\end{subarray}`,
  String.raw`\begin{subarray}{c}\begin{subarray}{c}a\end{subarray}\end{subarray}`,
  String.raw`\begin{dcases}a\begin{pmatrix}1&2\end{pmatrix}&b\end{dcases}`,
];

const displayParityCases = [
  String.raw`\begin{split}a&=b\\c&=d\end{split}`,
  String.raw`\begin{split}a&=b\end{split}^2`,
  String.raw`\begin{align*}a&=b\\c&=d\end{align*}`,
  String.raw`\begin{align*}a&=b\end{align*}^2`,
  String.raw`\begin{align*}[c]a&=b\end{align*}`,
  String.raw`\begin{align}a&=b\\c&=d\end{align}`,
  String.raw`\begin{align}a&=b&c&=d\\e&=f&g&=h\end{align}`,
  String.raw`\begin{align}a&=b\notag\\c&=d\end{align}`,
  String.raw`\begin{align}a&=b\nonumber\\c&=d\tag{x}\end{align}`,
  String.raw`\begin{align*}a&=b\tag{1}\\c&=d\tag*{2}\end{align*}`,
  String.raw`\begin{align*}a&=b\tag*{a b}\end{align*}`,
  String.raw`\begin{align}a&=b\\\end{align}`,
  String.raw`\begin{align*}a&=b\\\end{align*}`,
  String.raw`\begin{align}\end{align}`,
  String.raw`\begin{align*}\end{align*}`,
  String.raw`\begin{gather*}a\\b\\c\end{gather*}`,
  String.raw`\begin{gather*}[c]a\end{gather*}`,
  String.raw`\begin{gather}a\\b\end{gather}`,
  String.raw`\begin{gather}a\notag\\b\tag{x}\end{gather}`,
  String.raw`\begin{gather}a&b\end{gather}`,
  String.raw`\begin{gather}a\\\end{gather}`,
  String.raw`\begin{gather*}\end{gather*}`,
  String.raw`\begin{alignat*}{2}a&=b&c&=d\\e&=f\end{alignat*}`,
  String.raw`\begin{alignat}{2}a&=b&c&=d\notag\\e&=f\tag{1}\end{alignat}`,
  String.raw`\begin{alignat*}{1}a&=b\\c&=d\end{alignat*}`,
  String.raw`\begin{equation*}x=y\end{equation*}`,
  String.raw`\begin{equation}x=y\end{equation}`,
  String.raw`\begin{equation*}a\\b\end{equation*}`,
  String.raw`\begin{equation*}a\notag\end{equation*}`,
  String.raw`\begin{equation*}a\tag{x}\end{equation*}`,
  String.raw`\begin{equation}\end{equation}`,
  String.raw`\begin{equation*}\end{equation*}`,
  String.raw`x\tag{1}`,
  String.raw`x+y\tag{1}`,
  String.raw`x\tag*{foo}`,
  String.raw`x\tag{a+b}`,
  String.raw`x\tag{1 2}`,
  String.raw`x\tag1`,
  String.raw`x\tag{\textemdash}`,
  String.raw`x\tag{\textbf{1}}`,
  String.raw`x\tag*{\textcolor{red}{1}}`,
  String.raw`x\tag{\'{e}}`,
  String.raw`x\tag{\textbf{a b}}`,
  String.raw`\tag{\TextOrMath{T}{M}}x`,
  String.raw`x\tag{a'b}`,
  String.raw`x\tag{\lq a \rq}`,
  String.raw`\frac12\tag{1}`,
  String.raw`{a+b}\tag{1}`,
  String.raw`\begin{aligned}a&=b\tag{x}\end{aligned}`,
  String.raw`\begin{aligned}a&=b\tag*{x}\end{aligned}`,
  String.raw`\begin{gathered}a\tag{x}\end{gathered}`,
  String.raw`\begin{split}a&=b\tag{x}\end{split}`,
  String.raw`\begin{pmatrix}a&b\end{pmatrix}\tag{1}`,
  String.raw`\begin{align}a&=b\begin{aligned}x&=y\tag{z}\end{aligned}\end{align}`,
  String.raw`\begin{align}a&=b\begin{align}c&=d\tag{z}\end{align}\end{align}`,
  String.raw`\begin{equation*}\begin{split}a&=b\end{split}\end{equation*}`,
  String.raw`\begin{CD}A\end{CD}`,
  String.raw`\begin{CD}A @>{f}>> B\end{CD}`,
  String.raw`\begin{CD}A @<<< B\end{CD}`,
  String.raw`\begin{CD}A @>{f}>{g}> B\end{CD}`,
  String.raw`\begin{CD}A @= B\end{CD}`,
  String.raw`\begin{CD}A @| B\end{CD}`,
  String.raw`\begin{CD}A @. B\end{CD}`,
  String.raw`\begin{CD}A @AAA B\end{CD}`,
  String.raw`\begin{CD}A @VVV B\end{CD}`,
  String.raw`\begin{CD}A @A{top}A{bottom}A B\end{CD}`,
  String.raw`\begin{CD}A @V{top}V{bottom}V B\end{CD}`,
  String.raw`\begin{CD}A @>{f}>> B\\@VVV @VVV\\C @>>> D\end{CD}`,
  String.raw`\begin{CD}A @>{f}>> B\\C @>{g}>> D\end{CD}`,
  String.raw`\begin{CD}A @>{f>g}>> B\end{CD}`,
  String.raw`\begin{CD}A @>>{f}> B\end{CD}`,
  String.raw`\begin{CD}A @>\text{hi}>> B\end{CD}`,
  String.raw`\begin{CD}\frac12 @>>> B\end{CD}`,
  String.raw`\begin{CD}@VVV\end{CD}`,
  String.raw`\begin{CD}A & B\end{CD}`,
  String.raw`\begin{CD}A\\B\end{CD}`,
  String.raw`\begin{CD}A\cr B\end{CD}`,
  String.raw`\begin{CD}\end{CD}`,
];

const macroParityCases = [
  String.raw`\gdef\a{x}\a`,
  String.raw`{\gdef\a{x}}\a`,
  String.raw`\def\a{x}{\gdef\a{y}}\a`,
  String.raw`{\def\a{x}\gdef\a{y}\a}\a`,
  String.raw`{\gdef\a{x}\def\a{y}}\a`,
  String.raw`\edef\a{\frac12}\a`,
  String.raw`\def\a{x}\edef\b{\a\a}\b`,
  String.raw`\def\a#1{#1}\edef\a{\a x}\a`,
  String.raw`\def\b{x}\edef\a{\noexpand\b}\def\b{y}\a`,
  String.raw`\xdef\a{\frac12}\a`,
  String.raw`{\def\b{x}\xdef\a{\b}}\a`,
  String.raw`\xdef\a{x}\a`,
  String.raw`\let\a=\frac\a12`,
  String.raw`\let\a\frac\a12`,
  String.raw`\let\a\alpha\a`,
  String.raw`\let\a=x\a`,
  String.raw`\let\a= x\a`,
  String.raw`\let\a =\alpha\a`,
  String.raw`\def\a#1{#1}\let\b\a\b{x}`,
  String.raw`\let\a=\alpha\def\alpha{x}\a`,
  String.raw`\let\a=1\a\a`,
  String.raw`\let\a=1\def\a{x}\a`,
  String.raw`\def\a{x}\let\b=\a\def\a{y}\b`,
  String.raw`\def\b{z}\futurelet\a\b xy`,
  String.raw`\futurelet\a x y z \a`,
  String.raw`\futurelet\a{x}{y}\a`,
  String.raw`\global\def\a{x}\a`,
  String.raw`\global\let\a=\frac\a12`,
  String.raw`\global\xdef\a{\frac12}\a`,
  String.raw`\long\def\a{x}\a`,
  String.raw`\long\gdef\a{x}\a`,
  String.raw`\global\long\def\a{x}\a`,
  String.raw`\long\global\def\a{x}\a`,
  String.raw`\long\long\def\a{x}\a`,
  String.raw`\global\global\let\a=\frac\a12`,
  String.raw`\def\b{x}\noexpand\b`,
  String.raw`\def\b{x}\noexpand\b y`,
  String.raw`\noexpand\alpha`,
  String.raw`\noexpand\frac12`,
  String.raw`\def\b{x}\noexpand\b^2`,
  String.raw`\def\b{x}\edef\a{\noexpand\b}\a`,
  String.raw`\edef\a{\sqrt{x}}\a`,
  String.raw`\edef\a{\text{x}}\a`,
  String.raw`\edef\a{\mathbf{x}}\a`,
  String.raw`\edef\a{\left(x\right)}\a`,
  String.raw`\def\a{\frac}\edef\b{\a12}\b`,
  String.raw`\expandafter`,
  String.raw`\expandafter x y`,
  String.raw`\def\a{x}\expandafter\a`,
  String.raw`\def\a{x}\expandafter\a y`,
  String.raw`\def\a{x}\def\b{y}\expandafter\a\b`,
  String.raw`\def\a#1{[#1]}\def\b{y}\expandafter\a\b`,
  String.raw`\def\a#1{[#1]}\def\b{y}\expandafter\a\b\b`,
  String.raw`\def\a#1#2{#1+#2}\def\b{y}\expandafter\a\b\b`,
  String.raw`\def\a#1#2{#1+#2}\expandafter\a12`,
  String.raw`\def\a#1{[#1]}\def\b{y}\expandafter\a{\b}`,
  String.raw`\def\a#1{[#1]}\expandafter\a\relax`,
  String.raw`\def\a#1{[#1]}\expandafter\a\relax y`,
  String.raw`\def\a#1{[#1]}\expandafter\a\relax\a y`,
  String.raw`\expandafter\relax\def\a{x}\a`,
  String.raw`\def\a{x}\noexpand\expandafter\a`,
  String.raw`\def\a{x}\def\b{y}\expandafter\expandafter\a\b`,
  String.raw`\def\a{x}\edef\b{\expandafter\a c}\b`,
];

const operatorParityCases = [
  String.raw`\operatorname{\text{rank}}`,
  String.raw`\operatorname{\text{rank} A}`,
  String.raw`\operatorname{\mathbf{x}}`,
  String.raw`\operatorname{a b}`,
  String.raw`\operatorname{a+b}`,
  String.raw`\operatorname{f(x)}`,
  String.raw`\operatorname{a-b}`,
  String.raw`\operatorname{a\,b}`,
  String.raw`\operatorname{a\ b}`,
  String.raw`\operatorname{a\;b}`,
  String.raw`\operatorname{a\:b}`,
  String.raw`\operatorname{a\!b}`,
  String.raw`\operatorname{a\quad b}`,
  String.raw`\operatorname{a\enspace b}`,
  String.raw`\operatorname{a\qquad b}`,
  String.raw`\operatorname{\alpha}`,
  String.raw`\operatorname{\alpha-1}`,
  String.raw`\operatorname{\alpha*1}`,
  String.raw`\operatorname{x_1}`,
  String.raw`\operatorname{x^2}`,
  String.raw`\operatorname{\frac12}`,
  String.raw`\operatorname{\frac{a}{b}}`,
  String.raw`\operatorname{\sqrt{x}}`,
  String.raw`\operatorname{\left(x\right)}`,
  String.raw`\operatorname{\textcolor{red}{x}}`,
  String.raw`\operatorname{\color{red}x}`,
  String.raw`\operatorname{{a}b}`,
  String.raw`\operatorname{{a+b}}`,
  String.raw`\operatorname{{a}{b+c}}`,
  String.raw`\operatorname{a{b}c}`,
  String.raw`\operatorname{\text{a}\text{b}}`,
  String.raw`\operatorname{\text{a b}}`,
  String.raw`\operatorname{\text{\'{e}}}`,
  String.raw`\operatorname{\text{rank}_1}`,
  String.raw`\operatorname{\operatorname{x}}`,
  String.raw`\operatorname{\sin x}`,
  String.raw`\operatorname{\sum}`,
  String.raw`\operatorname{\mathbin{+}}`,
  String.raw`\operatorname{\mathbb{R}}`,
  String.raw`\operatorname{\mathrm{x}}`,
  String.raw`\operatorname{\color{red}{x}}`,
  String.raw`\operatorname{\mathbf{a}b}`,
  String.raw`\operatorname{\frac{\mathbf{x}}{2}}`,
  String.raw`\operatorname{}`,
  String.raw`\operatorname*{\text{argmax}}_x`,
  String.raw`\operatornamewithlimits{\text{lim}}_x`,
  String.raw`\operatorname{\text{rank}}_x`,
  String.raw`\operatorname{a\,b}_i^2`,
  String.raw`\operatorname x`,
  String.raw`\operatorname\alpha`,
  String.raw`\operatorname1`,
  String.raw`\operatorname123`,
  String.raw`\operatorname+`,
  String.raw`\operatorname=`,
  String.raw`\operatorname\cdot`,
  String.raw`\operatorname\sin`,
  String.raw`\operatorname\sin x`,
  String.raw`\operatorname\int`,
  String.raw`\operatorname.`,
  String.raw`\operatorname|`,
  String.raw`\operatorname{a|b}`,
  String.raw`\operatorname x^2`,
  String.raw`\operatorname x_1^2`,
  String.raw`\operatorname x\limits_1`,
  String.raw`\operatorname* x`,
  String.raw`\operatorname* x^2`,
  String.raw`\operatorname* x\limits_1`,
  String.raw`\operatornamewithlimits x`,
  String.raw`\operatornamewithlimits* x`,
  String.raw`\operatorname{}x`,
  String.raw`\operatorname[3]{x}`,
  String.raw`\operatorname(x)`,
  String.raw`\operatorname\relax`,
  String.raw`\def\f{ab}\operatorname\f`,
  String.raw`\def\f{ab}\operatorname\f x`,
  String.raw`\def\f{x}\operatorname\f^2`,
  String.raw`\def\f#1{#1}\operatorname{\f{x}}`,
  String.raw`\operatorname{\text{}}`,
  String.raw`\operatorname{\text{}x}`,
  String.raw`\operatorname{\text{a}\text{}}`,
  String.raw`\operatorname{\text{}{}}`,
  String.raw`\operatorname{\text{{}}}`,
  String.raw`\operatorname{\text{a \text{}} b}`,
  String.raw`\operatorname{\text{}}_1`,
  String.raw`\operatorname{\'{e}}`,
  String.raw`\operatorname{\'e}`,
  String.raw`\operatorname{\'{}}`,
  String.raw`\operatorname{\text{\'{e}}}`,
];

const textAccentParityCases = [
  String.raw`\'{e}`,
  String.raw`\'e`,
  String.raw`\'{ab}`,
  String.raw`\'{}`,
  String.raw`\'\alpha`,
  String.raw`\'\frac12`,
  String.raw`\'\text{x}`,
  String.raw`\'\mathbf{x}`,
  String.raw`\'\mathrm{x}`,
  String.raw`\'\genfrac{}{}{}{}{a}{b}`,
  String.raw`\'\int`,
  String.raw`\'x^2`,
  String.raw`{\'x}_i^2`,
  String.raw`\'\text{}`,
  String.raw`\'\text{{}}`,
  String.raw`\'\not=`,
  String.raw`\'1`,
  String.raw`\'+`,
  String.raw`\'\beta`,
  String.raw`\'\text{\'{e}}`,
  String.raw`\textcircled x`,
  String.raw`\textcircled{\frac12}`,
  "\\`x",
  String.raw`\^x`,
  String.raw`\~x`,
  String.raw`\=x`,
  String.raw`\u x`,
  String.raw`\.x`,
  String.raw`\"x`,
  String.raw`\c c`,
  String.raw`\r a`,
  String.raw`\H o`,
  String.raw`\v s`,
  String.raw`\tilde{\'x}`,
  String.raw`\frac{\'x}{2}`,
  String.raw`\sqrt{\'x}`,
  String.raw`\'x\'y`,
];

const TRUST_OPTIONS = { trust: true };
expectMath(String.raw`\href{https://example.com}{x+y}`,
  '<mrow href="https://example.com"><mi>x</mi><mo>+</mo><mi>y</mi></mrow>', TRUST_OPTIONS);
expectMath(String.raw`\href{https://example.com}{x}^2`,
  '<msup><mi href="https://example.com">x</mi><mn>2</mn></msup>', TRUST_OPTIONS);
expectMath(String.raw`\href{}{}`, '<mrow href=""></mrow>', TRUST_OPTIONS);
expectMath(String.raw`\href{a"b<c>d&e}{x}`,
  '<mi href="a&quot;b&lt;c&gt;d&amp;e">x</mi>', TRUST_OPTIONS);
expectMath(String.raw`\url{https://example.com/a b}`,
  '<mtext mathvariant="monospace" href="https://example.com/a b">https://example.com/a\u00a0b</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\url{a'b}`,
  '<mtext mathvariant="monospace" href="a&#x27;b">a’b</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\url{}`, '<mrow href=""></mrow>', TRUST_OPTIONS);
expectMath(String.raw`\htmlClass{foo bar}{x+y}`,
  "<mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\htmlId{myid}{x}`, "<mi>x</mi>", TRUST_OPTIONS);
expectMath(String.raw`\htmlStyle{color:red}{x}`, "<mi>x</mi>", TRUST_OPTIONS);
expectMath(String.raw`\htmlData{foo=bar,baz=qux}{x}`, "<mi>x</mi>", TRUST_OPTIONS);
expectMath(String.raw`\includegraphics{image.png}`,
  '<mglyph alt="image" height="0.9em" src="image.png"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\includegraphics[width=2em]{dir/image.png}`,
  '<mglyph alt="image" height="0.9em" width="2em" src="dir/image.png"></mglyph>',
  TRUST_OPTIONS);
expectMath(String.raw`\includegraphics[alt=hi,height=2em,totalheight=3em,width=4pt]{img.png}`,
  '<mglyph alt="hi" valign="-1em" height="3em" width="0.4em" src="img.png"></mglyph>',
  TRUST_OPTIONS);
expectMath(String.raw`\includegraphics[width=3mu]{x.png}`,
  '<mglyph alt="x" height="0.9em" width="0.1667em" src="x.png"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\href{https://example.com}{x}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\href</mtext></mstyle>');
expectMath(String.raw`\url{https://example.com}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\url</mtext></mstyle>');
expectMath(String.raw`\htmlClass{c}{x}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\htmlClass</mtext></mstyle>');
expectMath(String.raw`\includegraphics{x.png}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\includegraphics</mtext></mstyle>');
expectMath(String.raw`\href{javascript&colon;x}{y}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\href</mtext></mstyle>', TRUST_OPTIONS);
expectMath(String.raw`\htmlClass{foo bar}{x}`,
  '<mstyle mathcolor="#cc0000"><mtext>\\htmlClass</mtext></mstyle>');
expectMath(String.raw`/`, '<mi mathvariant="normal">/</mi>');
expectMath(String.raw`a"b`,
  '<mi>a</mi><mi mathvariant="normal">&quot;</mi><mi>b</mi>');
expectMath(String.raw`a@b`,
  '<mi>a</mi><mi mathvariant="normal">@</mi><mi>b</mi>');
expectMath(String.raw`\htmlClass{c}\expandafter{q} y`,
  "<mrow></mrow><mrow><mi>q</mi></mrow><mi>y</mi>", TRUST_OPTIONS);
expectMath(String.raw`\text{a \htmlClass{c}{} d} y`,
  "<mrow><mtext>a&#160;</mtext><mrow></mrow><mtext>&#160;d</mtext></mrow><mi>y</mi>",
  TRUST_OPTIONS);
expectMath(String.raw`\textbf{a \htmlClass{c}{q b} d} y`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0</mtext><mrow>' +
  '<mtext mathvariant="bold">q</mtext><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">b</mtext></mrow><mtext>\u00a0</mtext>' +
  '<mtext mathvariant="bold">d</mtext></mrow><mi>y</mi>', TRUST_OPTIONS);
expectMath(String.raw`\text{a \href{http://x}{} d} y`,
  "<mrow><mtext>a&#160;</mtext><mrow></mrow><mtext>&#160;d</mtext></mrow><mi>y</mi>",
  TRUST_OPTIONS);
expectMath(String.raw`\text{a \htmlClass{c}\show{q} b} y`,
  "<mtext>a&#160;q&#160;b&#160;y</mtext>", TRUST_OPTIONS);
expectMath(String.raw`\includegraphics\expandafter{http://x/y} y`,
  '<mglyph alt="" height="0.9em" src=""></mglyph><mrow><mi>h</mi><mi>t</mi>' +
  '<mi>t</mi><mi>p</mi><mo>:</mo><mi mathvariant="normal">/</mi>' +
  '<mi mathvariant="normal">/</mi><mi>x</mi><mi mathvariant="normal">/</mi><mi>y</mi></mrow><mi>y</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\includegraphics\show{http://x/y} y`,
  '<mstyle mathcolor="#cc0000"><mtext>\\includegraphics</mtext></mstyle>', TRUST_OPTIONS);

const trustEvents = [];
const trustOutput = renderToString(
  String.raw`\href{https://example.com}{x}\url{/rel}\htmlClass{a b}{y}\htmlData{k=v}{z}\includegraphics{w.png}`,
  {
    trust: (context) => {
      trustEvents.push(context);
      return context.command !== "\\htmlData";
    },
  },
);
checks++;
deepStrictEqual(trustEvents, [
  { command: "\\href", url: "https://example.com", protocol: "https" },
  { command: "\\url", url: "/rel", protocol: "_relative" },
  { command: "\\htmlClass", class: "a b" },
  { command: "\\htmlData", attributes: { "data-k": "v" } },
  { command: "\\includegraphics", url: "w.png", protocol: "_relative" },
]);
checks += 4;
ok(trustOutput.includes('href="https://example.com"'));
ok(trustOutput.includes('href="/rel"'));
ok(trustOutput.includes('<mstyle mathcolor="#cc0000"><mtext>\\htmlData</mtext></mstyle>'));
ok(trustOutput.includes('src="w.png"'));

const rawTrustCases = [
  [String.raw`\htmlClass{a  b}{x}`, [{ command: "\\htmlClass", class: "a b" }]],
  [String.raw`\htmlClass{  a  b  }{x}`, [{ command: "\\htmlClass", class: " a b " }]],
  [String.raw`\htmlClass{\c b}{x}`, [{ command: "\\htmlClass", class: "\\cb" }]],
  [String.raw`\htmlClass{a\c b}{x}`, [{ command: "\\htmlClass", class: "a\\cb" }]],
  [String.raw`\htmlClass{\alpha beta}{x}`, [{ command: "\\htmlClass", class: "\\alphabeta" }]],
  [String.raw`\htmlClass{\rarr}{x}`, [{ command: "\\htmlClass", class: "\\rightarrow" }]],
  ["\\def\\b{z}\\htmlClass{a%c\nb}{x}", [{ command: "\\htmlClass", class: "a%c b" }]],
  ["\\def\\b{z}\\htmlClass{a%c\n  \n b}{x}", [{ command: "\\htmlClass", class: "a%c b" }]],
  [String.raw`\def\c{foo}\htmlClass\c{x}`, [{ command: "\\htmlClass", class: "foo" }]],
  [String.raw`\def\c{a b}\htmlClass\c{x}`, [{ command: "\\htmlClass", class: "a b" }]],
  [String.raw`\def\c{a#1}\htmlClass{\c}{x}`, [{ command: "\\htmlClass", class: "a#1" }]],
  [String.raw`\def\a{x}\htmlClass{\def\b{y}\a}{z}`,
    [{ command: "\\htmlClass", class: "\\def\\b{y}x" }]],
  [String.raw`\def\a{x}\htmlClass{\unknown\a}{z}`,
    [{ command: "\\htmlClass", class: "\\unknownx" }]],
  [String.raw`\def\a{x}\htmlClass{\noexpand\a}{z}`,
    [{ command: "\\htmlClass", class: "\\relax" }]],
  [String.raw`\htmlId{a  b}{x}`, [{ command: "\\htmlId", id: "a b" }]],
  [String.raw`\htmlStyle{a:  b}{x}`, [{ command: "\\htmlStyle", style: "a: b" }]],
  [String.raw`\htmlData{a  b=c  d}{x}`,
    [{ command: "\\htmlData", attributes: { "data-a b": "c d" } }]],
  [String.raw`\def\a{x}\htmlData{k=\a}{x}`,
    [{ command: "\\htmlData", attributes: { "data-k": "x" } }]],
  [String.raw`\htmlData{ =x}{y}`, [{ command: "\\htmlData", attributes: { "data-": "x" } }]],
  [String.raw`\def\a{x}\text{a \htmlClass{x  y}{b} c}`,
    [{ command: "\\htmlClass", class: "x y" }]],
];
for (const [source, expected] of rawTrustCases) {
  const events = [];
  renderToString(source, { trust: (context) => { events.push(context); return true; } });
  checks++;
  deepStrictEqual(events, expected, source);
}

expectError(String.raw`\htmlData{foo}{x}`,
  "\\htmlData key/value 'foo' missing equals sign", 0);
expectError(String.raw`\htmlData{a=b,,c=d}{x}`,
  "\\htmlData key/value '' missing equals sign", 0);
expectError(String.raw`\includegraphics[bad=1]{x.png}`,
  "Invalid key: 'bad' in \\includegraphics.", 0);
expectError(String.raw`\includegraphics[width=bad]{x.png}`,
  "Invalid size: 'bad' in \\includegraphics", 34);
expectError(String.raw`\includegraphics[width=2zz]{x.png}`,
  "Invalid unit: 'zz' in \\includegraphics.", 34);
expectError(String.raw`\text{\textslash}`, "Unsupported text command \\textslash", 6);
expectError(String.raw`\text{a\textslash b}`, "Unsupported text command \\textslash", 7);
expectError(String.raw`\operatorname{\textslash}`, "Unsupported command \\textslash", 14);
expectError(String.raw`\href{a}`, "Expected a math argument", 8);
expectError(String.raw`\url`, "Expected a URL", 4);
expectError(String.raw`\includegraphics`, "Expected a URL", 16);

expectMath(String.raw`\TeX`, "<mtext>TeX</mtext>");
expectMath(String.raw`\LaTeX`, "<mtext>LaTeX</mtext>");
expectMath(String.raw`\KaTeX`, "<mtext>KaTeX</mtext>");
expectMath(String.raw`\text{\TeX}`, "<mtext>TeX</mtext>");
expectMath(String.raw`\char65`, '<mi mathvariant="normal">A</mi>');
expectMath(String.raw`\char"41`, '<mi mathvariant="normal">A</mi>');
expectMath(String.raw`\char'101`, '<mi mathvariant="normal">A</mi>');
expectMath("\\char`x", '<mi mathvariant="normal">x</mi>');
expectMath(String.raw`\char48`, "<mn>0</mn>");
expectMath(String.raw`\char"1F600`, '<mi mathvariant="normal">😀</mi>');
expectMath(String.raw`\text{\char65}`, "<mtext>A</mtext>");
expectMath(String.raw`\char42`, '<mi mathvariant="normal">∗</mi>');
expectMath(String.raw`\char45`, '<mi mathvariant="normal">−</mi>');
expectMath(String.raw`\char96`, '<mi mathvariant="normal">‘</mi>');
expectMath(String.raw`\char124`, '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\char"7C`, '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\char'174`, '<mi mathvariant="normal">∣</mi>');
expectMath("\\char`|", '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\@char{124}`, '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\def\a{\char124}\a`, '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\text{\char124}`, "<mtext>|</mtext>");
expectMath(String.raw`\ `, '<mspace width="0.333333em"></mspace>');
expectMath(String.raw`|`, '<mo stretchy="false" lspace="0" rspace="0">|</mo>');
expectMath(String.raw`\|`, '<mo stretchy="false" lspace="0" rspace="0">∥</mo>');
expectMath(String.raw`\%`, '<mo stretchy="false">%</mo>');
expectMath(String.raw`\_`, '<mo stretchy="false">_</mo>');
expectMath(String.raw`\def\a{x}\a \ `, "<mi>x</mi><mtext>\u00a0</mtext>");
expectMath(String.raw`\def\a{x}\a |`, '<mi>x</mi><mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\def\a{x}\a \|`, '<mi>x</mi><mi mathvariant="normal">∥</mi>');
expectMath(String.raw`\def\a{x}\a \%`, '<mi>x</mi><mi mathvariant="normal">%</mi>');
expectMath(String.raw`\def\a{x}\a \_`, '<mi>x</mi><mi mathvariant="normal">_</mi>');
expectMath(String.raw`\def\a{x}\a {|}`, '<mi>x</mi><mrow><mi mathvariant="normal">∣</mi></mrow>');
expectMath(String.raw`\def\a{x}\a \frac{|}{\ }`,
  '<mi>x</mi><mfrac><mrow><mi mathvariant="normal">∣</mi></mrow>' +
  "<mrow><mtext>\u00a0</mtext></mrow></mfrac>");
expectMath(String.raw`\def\a{x}\a \operatorname{a\%b}`,
  '<mi>x</mi><mi mathvariant="normal" style="margin-inline-start:0.166667em">a%b</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\def\a{x}\a \mathbf{\%}`,
  '<mi>x</mi><mrow><mi mathvariant="bold">%</mi></mrow>');
expectMath(String.raw`\def\a{x}\a \begin{matrix}|&\ \end{matrix}`,
  '<mi>x</mi><mtable scriptlevel="0" displaystyle="false"><mtr><mtd>' +
  '<mi mathvariant="normal">∣</mi></mtd><mtd><mtext>\u00a0</mtext></mtd></mtr></mtable>');
expectMath(String.raw`\@ifstar{a}{b}*`, "<mi>a</mi>");
expectMath(String.raw`\@ifstar{a}{b}x`, "<mi>b</mi><mi>x</mi>");
expectMath(String.raw`\@ifnextchar x{a}{b}x`, "<mi>a</mi><mi>x</mi>");
expectMath(String.raw`\@ifnextchar x{a}{b}y`, "<mi>b</mi><mi>y</mi>");
expectMath(String.raw`\@firstoftwo{a}{b}`, "<mi>a</mi>");
expectMath(String.raw`\@secondoftwo{a}{b}`, "<mi>b</mi>");
expectMath(String.raw`\def\f#1{\@ifstar{#1}{no}}\f{a}*`, "<mi>a</mi>");
expectMath(String.raw`\text{\@ifstar{a}{b}*}`, "<mtext>a</mtext>");
expectMath(String.raw`\@char{65}`, '<mi mathvariant="normal">A</mi>');
expectMath(String.raw`\bra{x}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>x</mi></mrow>' +
  '<mi mathvariant="normal">∣</mi></mpadded>');
expectMath(String.raw`\bra{x+y}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>x</mi><mo>+</mo>' +
  '<mi>y</mi></mrow><mi mathvariant="normal">∣</mi></mpadded>');
expectMath(String.raw`\bra{a|b}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>a</mi>' +
  '<mi mathvariant="normal">∣</mi><mi>b</mi></mrow><mi mathvariant="normal">∣</mi></mpadded>');
expectMath(String.raw`\ket{x}`,
  '<mpadded><mi mathvariant="normal">∣</mi><mrow><mi>x</mi></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');
expectMath(String.raw`\braket{x|y}`,
  '<mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>x</mi>' +
  '<mi mathvariant="normal">∣</mi><mi>y</mi></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded>');
expectMath(String.raw`\Bra{x}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">⟨</mo>' +
  '<mi>x</mi><mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">∣</mo></mrow>');
expectMath(String.raw`\Ket{x}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">∣</mo>' +
  '<mi>x</mi><mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">⟩</mo></mrow>');
expectMath(String.raw`\Bra{a|b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">⟨</mo>' +
  '<mi>a</mi><mi mathvariant="normal">∣</mi><mi>b</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">∣</mo></mrow>');
expectMath(String.raw`\Ket{a\|b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">∣</mo>' +
  '<mi>a</mi><mi mathvariant="normal">∥</mi><mi>b</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">⟩</mo></mrow>');
expectMath(String.raw`\Braket{x|y}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">⟨</mo>' +
  '<mi>x</mi><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">|</mo>' +
  '<mtext style="width:0.166667em">\u2009</mtext><mi>y</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">⟩</mo></mrow>');
expectMath(String.raw`\Braket{x||y}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">⟨</mo>' +
  '<mi>x</mi><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">|</mo>' +
  '<mtext style="width:0.166667em">\u2009</mtext><mi>y</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">⟩</mo></mrow>');
expectMath(String.raw`\Set{a}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtext>\u2005</mtext><mi>a</mi><mtext>\u2005</mtext>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\Set{a|b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtext>\u2005</mtext><mi>a</mi><mtext>\u2005\u200a</mtext>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">|</mo>' +
  '<mtext>\u2005\u200a</mtext><mi>b</mi><mtext>\u2005</mtext>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\Set{a||b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtext>\u2005</mtext><mi>a</mi><mtext>\u2005\u200a</mtext>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">∥</mo>' +
  '<mtext>\u2005\u200a</mtext><mi>b</mi><mtext>\u2005</mtext>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\Set{a|b||c}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtext>\u2005</mtext><mi>a</mi><mtext>\u2005\u200a</mtext>' +
  '<mo fence="true" lspace="0.05em" rspace="0.05em">|</mo>' +
  '<mtext>\u2005\u200a</mtext><mi>b</mi><mi mathvariant="normal">∣</mi>' +
  '<mi mathvariant="normal">∣</mi><mi>c</mi><mtext>\u2005</mtext>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\set{a}`,
  '<mo stretchy="false" lspace="0" rspace="0">{</mo><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mi>a</mi><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo>');
expectMath(String.raw`\set{a|b}`,
  '<mo stretchy="false" lspace="0" rspace="0">{</mo><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mi>a</mi><mo stretchy="false">∣</mo><mi>b</mi>' +
  '<mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo>');
expectMath(String.raw`\set{a||b}`,
  '<mo stretchy="false" lspace="0" rspace="0">{</mo><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mi>a</mi><mo stretchy="false">∣</mo><mi mathvariant="normal">∣</mi><mi>b</mi>' +
  '<mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo>');
expectMath(String.raw`\bra{x}^2`,
  '<msup><mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>x</mi></mrow>' +
  '<mi mathvariant="normal">∣</mi></mpadded><mn>2</mn></msup>');
expectMath(String.raw`\braket{x}_1^2`,
  '<msubsup><mpadded><mo stretchy="false" lspace="0" rspace="0">⟨</mo><mrow><mi>x</mi></mrow>' +
  '<mo stretchy="false" lspace="0" rspace="0">⟩</mo></mpadded><mn>1</mn><mn>2</mn></msubsup>');
expectError(String.raw`\char`, "Invalid base-10 digit EOF", 5);
expectError(String.raw`\char-1`, "Invalid base-10 digit -", 5);
expectError(String.raw`\char1114112`, "\\@char with invalid code point 1114112", 12);
expectError(String.raw`\@char{abc}`, "\\@char has non-numeric argument", 7);
expectError(String.raw`\@char{}`, "\\@char has non-numeric argument", 8);
expectError(String.raw`\bra`, "Incomplete macro or argument", 4);
expectError(String.raw`\@firstoftwo`, "Incomplete macro or argument", 12);
expectError(String.raw`\@ifstar`, "Incomplete macro or argument", 8);
expectError(String.raw`\@ifnextchar x`, "Incomplete macro or argument", 14);

expectMath("é", '<mover accent="true"><mi>e</mi><mo>ˊ</mo></mover>');
expectMath("x\u0301", '<mover accent="true"><mi>x</mi><mo>ˊ</mo></mover>');
expectMath("i\u0301",
  '<mover accent="true"><mi mathvariant="normal">ı</mi><mo>ˊ</mo></mover>');
expectMath("e\u0301\u0308",
  '<mover accent="true"><mover accent="true"><mi>e</mi><mo>ˊ</mo></mover><mo>¨</mo></mover>');
expectMath("é^2",
  '<msup><mover accent="true"><mi>e</mi><mo>ˊ</mo></mover><mn>2</mn></msup>');
expectMath(String.raw`\mathbf{é}`,
  '<mrow><mover accent="true"><mi mathvariant="bold">e</mi><mo>ˊ</mo></mover></mrow>');
expectMath(String.raw`\mathrm{é}`,
  '<mrow><mover accent="true"><mi mathvariant="normal">e</mi><mo>ˊ</mo></mover></mrow>');
expectMath(String.raw`\text{é}`,
  '<mover accent="true"><mtext>e</mtext><mo>ˊ</mo></mover>');
expectMath(String.raw`\textbf{é}`,
  '<mover accent="true"><mtext mathvariant="bold">e</mtext><mo>ˊ</mo></mover>');
expectMath(String.raw`\text{aé}`,
  '<mrow><mtext>a</mtext><mover accent="true"><mtext>e</mtext><mo>ˊ</mo></mover></mrow>');
expectMath(String.raw`\operatorname{é}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em"><mover accent="true">' +
  '<mi mathvariant="normal">e</mi><mo>ˊ</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname{😀}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">😀</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname{x😀y}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">x😀y</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname{\text{😀}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">😀</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname{\frac{😀}{2}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mfrac><mrow><mtext>😀</mtext></mrow><mrow><mn>2</mn></mrow></mfrac></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectError("x\u0323", "Unknown accent '̣'", 1);
expectError("\u0301", 'Unexpected character "́"', 0);
expectError("\\text{é", "Expected }", 7);

expectMath("😀", "<mtext>😀</mtext>");
expectMath("a中b", "<mi>a</mi><mtext>中</mtext><mi>b</mi>");
expectMath("😀\u0301",
  '<mover accent="true"><mtext>😀</mtext><mo>ˊ</mo></mover>');
expectMath("中\u0301\u0308",
  '<mover accent="true"><mover accent="true"><mtext>中</mtext><mo>ˊ</mo></mover><mo>¨</mo></mover>');
expectMath("ℬ\u0301",
  '<mover accent="true"><mtext>ℬ</mtext><mo>ˊ</mo></mover>');
expectMath("∑\u0301",
  '<mover accent="true"><mtext>∑</mtext><mo>ˊ</mo></mover>');
expectMath(String.raw`\mathbf{😀}`, '<mrow><mtext mathvariant="bold">😀</mtext></mrow>');
expectMath(String.raw`\mathrm{中}`, "<mrow><mtext>中</mtext></mrow>");
expectMath(String.raw`\boldsymbol{😀}`, '<mi mathvariant="bold">😀</mi>');
expectMath("\\boldsymbol{😀\u0301}",
  '<mi><mover accent="true"><mtext mathvariant="bold">😀</mtext><mo>ˊ</mo></mover></mi>');
expectMath("\\operatorname{😀\u0301}",
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mover accent="true"><mtext>😀</mtext><mo>ˊ</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath("\\operatorname x\u0301",
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mover accent="true"><mi mathvariant="normal">x</mi><mo>ˊ</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath("\\operatorname 😀\u0301",
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mover accent="true"><mtext>😀</mtext><mo>ˊ</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath("\\operatorname ℬ",
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">B</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath("\\operatorname ℬ\u0301",
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mover accent="true"><mtext>ℬ</mtext><mo>ˊ</mo></mover></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath("·", "<mo>⋅</mo>");
expectMath("Α", '<mi mathvariant="normal">A</mi>');
expectMath("ℂ", '<mi mathvariant="normal">C</mi>');
expectMath("ℎ", "<mi>h</mi>");
expectMath("┌", "<mo>┌</mo>");
expectMath("Ð", "<mi>Ð</mi>");
expectMath("𝒜", "<mi>𝒜</mi>");
expectMath("𝐀", "<mi>𝐀</mi>");
expectMath("𝟎", "<mi>𝟎</mi>");
expectMath(String.raw`\mathbf{𝒜}`, '<mrow><mi mathvariant="bold">𝒜</mi></mrow>');
expectMath("𝓐", "<mtext>𝓐</mtext>");
expectMath("√", "<mtext>√</mtext>");
expectMath("′", "<mtext>′</mtext>");
expectMath("∑", '<mo form="prefix" largeop="true" movablelimits="false">∑</mo>');
expectMath("∫", '<mo form="prefix" largeop="true" movablelimits="false">∫</mo>');
expectMath(String.raw`\boldsymbol{·}`, "<mi>⋅</mi>");
expectMath("\\text{·}", "<mtext>⋅</mtext>");
expectMath("\\textbf{·}", '<mtext mathvariant="bold">⋅</mtext>');
expectMath("\\text{…}", "<mo>…</mo>");
expectMath("\\text{a…b}", '<mrow><mtext>a</mtext><mo>…</mo><mtext>b</mtext></mrow>');
expectMath("\\text{ℂ}", "<mtext>C</mtext>");
expectMath("\\text{ℎ}", "<mi>h</mi>");
expectMath("\\text{ℎ}^2", "<msup><mi>h</mi><mn>2</mn></msup>");
expectMath("\\text{ℬ\u0301}",
  '<mover accent="true"><mtext>ℬ</mtext><mo>ˊ</mo></mover>');
expectMath("\\text{😀\u0301}",
  '<mover accent="true"><mtext>😀</mtext><mo>ˊ</mo></mover>');
expectMath("\\text{∫\u0301}",
  '<mover accent="true"><mtext>∫</mtext><mo>ˊ</mo></mover>');
expectMath("\\text{\uFFFE}", "<mtext>\uFFFE</mtext>");
expectError("\ue000", 'Unexpected character "\ue000"', 0);
expectError("\u2028", 'Unexpected character "\u2028"', 0);
expectError("\u007f", 'Unexpected character "\u007f"', 0);
expectError("\\text{\ue000}", 'Unexpected character "\ue000"', 6);
expectError("\\text{\u2028}", 'Unexpected character "\u2028"', 6);
expectError("\\text{\u007f}", 'Unexpected character "\u007f"', 6);
expectError("\\text{\u0301}", 'Unexpected character "́"', 6);
expectError("\\text{ \u0301}", 'Unexpected character "́"', 7);
expectError("\\text{∫}", "Can't use function '∫' in text mode", 6);
expectError("\\operatorname{\ue000}", 'Unexpected character "\ue000"', 14);
expectMath(String.raw`\TextOrMath{T}{M}`, "<mi>M</mi>");
expectMath(String.raw`\TextOrMath{T}{\frac12}`, "<mfrac><mn>1</mn><mn>2</mn></mfrac>");
expectMath(String.raw`\TextOrMath{T}{a+b}`, "<mi>a</mi><mo>+</mo><mi>b</mi>");
expectMath(String.raw`\TextOrMath{T}{M}^2`, "<msup><mi>M</mi><mn>2</mn></msup>");
expectMath(String.raw`\TextOrMath{\unknown}{M}`, "<mi>M</mi>");
expectMath(String.raw`\TextOrMath{T}{}`, "");
expectMath(String.raw`\text{a\TextOrMath{T}{M}b}`, "<mtext>aTb</mtext>");
expectMath(String.raw`\text{\TextOrMath{\textbf{b}}{M}}`,
  '<mtext mathvariant="bold">b</mtext>');
expectMath(String.raw`\text{a$\TextOrMath{T}{M}$b}`,
  '<mrow><mtext>a</mtext><mstyle scriptlevel="0" displaystyle="false"><mi>M</mi></mstyle>' +
  "<mtext>b</mtext></mrow>");
expectMath(String.raw`\text{a\(\TextOrMath{T}{M}\)b}`,
  '<mrow><mtext>a</mtext><mstyle scriptlevel="0" displaystyle="false"><mi>M</mi></mstyle>' +
  "<mtext>b</mtext></mrow>");
expectMath(String.raw`\def\f{\TextOrMath{T}{M}}\f`, "<mi>M</mi>");
expectMath(String.raw`\def\f{\TextOrMath{T}{M}}\text{a\f b}`, "<mtext>aTb</mtext>");
expectMath(String.raw`\edef\f{\TextOrMath{T}{M}}\f`, "<mi>M</mi>");
expectMath(String.raw`\def\f{\TextOrMath{T}{\frac12}}\text{a\f b}`, "<mtext>aTb</mtext>");
expectMath(String.raw`\text{a\TextOrMath T Mb}`, "<mtext>aTb</mtext>");

expectMath(String.raw`\message{hi}x`, "<mi>x</mi>");
expectMath(String.raw`\errmessage{oops}x`, "<mi>x</mi>");
expectMath(String.raw`\show\alpha x`, "<mi>x</mi>");
expectMath(String.raw`\show x`, "");
expectMath(String.raw`\show`, "");
expectMath(String.raw`\show\show x`, "<mi>x</mi>");
expectMath(String.raw`\message{a}{b}`, "<mrow><mi>b</mi></mrow>");
expectMath(String.raw`\text{a\message{hi}b}`, "<mtext>ab</mtext>");
expectMath(String.raw`\text{a\show xb}`, "<mtext>ab</mtext>");

expectMath("~", "<mtext>\u00a0</mtext>");
expectMath("x~y", '<mi>x</mi><mtext>\u00a0</mtext><mi>y</mi>');
expectMath("~^2", '<msup><mtext>\u00a0</mtext><mn>2</mn></msup>');
expectMath(String.raw`\text{a~ b}`, "<mtext>a&#160;&#160;b</mtext>");
expectMath(String.raw`\text{a\nobreakspace b}`, "<mtext>a&#160;b</mtext>");
expectMath(String.raw`\lq`, '<mi mathvariant="normal">‘</mi>');
expectMath("`", '<mi mathvariant="normal">‘</mi>');
expectMath(String.raw`\rq`, '<msup><mrow></mrow><mo lspace="0" rspace="0">′</mo></msup>');
expectMath(String.raw`x\rq`, '<msup><mi>x</mi><mo lspace="0" rspace="0">′</mo></msup>');
expectMath(String.raw`\lq\rq`,
  '<msup><mi mathvariant="normal">‘</mi><mo lspace="0" rspace="0">′</mo></msup>');
expectMath(String.raw`\text{a \lq b \rq c}`, "<mtext>a&#160;‘b&#160;’c</mtext>");
expectMath("\\text{a'b}", "<mtext>a’b</mtext>");
expectMath("\\text{a`b}", "<mtext>a‘b</mtext>");
expectMath(String.raw`\aa`, '<mover accent="true"><mi>a</mi><mo>˚</mo></mover>');
expectMath(String.raw`\AA`, '<mover accent="true"><mi>A</mi><mo>˚</mo></mover>');
expectMath(String.raw`\aa^2`,
  '<msup><mover accent="true"><mi>a</mi><mo>˚</mo></mover><mn>2</mn></msup>');
expectMath(String.raw`\text{a \aa b}`,
  '<mrow><mtext>a&#160;</mtext><mover accent="true"><mtext>a</mtext><mo>˚</mo></mover>' +
  "<mtext>b</mtext></mrow>");
expectMath(String.raw`\angln`,
  '<mrow><menclose notation="actuarial"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>n</mtext></mstyle></menclose></mrow>");
expectMath(String.raw`\angln^2`,
  '<msup><mrow><menclose notation="actuarial"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>n</mtext></mstyle></menclose></mrow><mn>2</mn></msup>");

expectMath(String.raw`\enskip`, '<mspace width="0.5em"></mspace>');
expectMath(String.raw`\enskip^2`,
  '<mspace width="0.5em"></mspace><msup><mrow></mrow><mn>2</mn></msup>');
expectMath(String.raw`\negmedspace`, "<mtext>\u205f\u2063</mtext>");
expectMath(String.raw`\negmedspace^2`,
  "<mtext>\u205f\u2063</mtext><msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\negthickspace`, "<mtext>\u2005\u2063</mtext>");
expectMath(String.raw`\negthickspace^2`,
  "<mtext>\u2005\u2063</mtext><msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\text{a\enskip b}`,
  '<mrow><mtext>a</mtext><mspace width="0.5em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\negmedspace b}`,
  "<mrow><mtext>a</mtext><mtext>\u205f\u2063</mtext><mtext>b</mtext></mrow>");
expectMath(String.raw`\text{a\negthickspace b}`,
  '<mrow><mtext>a</mtext><mspace width="-0.277em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\simcolon`,
  '<mo><mo stretchy="false">∼</mo><mo><mspace width="-0.0667em"></mspace></mo>' +
  "<mo><mo><mo>:</mo></mo></mo></mo>");
expectMath(String.raw`\simcoloncolon`,
  '<mo><mo stretchy="false">∼</mo><mo><mspace width="-0.0667em"></mspace></mo>' +
  '<mo><mi mathvariant="normal">∷</mi></mo></mo>');
expectMath(String.raw`\approxcolon`,
  '<mo><mo stretchy="false">≈</mo><mo><mspace width="-0.0667em"></mspace></mo>' +
  "<mo><mo><mo>:</mo></mo></mo></mo>");
expectMath(String.raw`\approxcoloncolon`,
  '<mo><mo stretchy="false">≈</mo><mo><mspace width="-0.0667em"></mspace></mo>' +
  '<mo><mi mathvariant="normal">∷</mi></mo></mo>');

const colorShortcuts = [
  ["blue", "#6495ed"], ["orange", "#ffa500"], ["pink", "#ff00af"], ["red", "#df0030"],
  ["green", "#28ae7b"], ["gray", "gray"], ["purple", "#9d38bd"],
  ["blueA", "#ccfaff"], ["blueB", "#80f6ff"], ["blueC", "#63d9ea"],
  ["blueD", "#11accd"], ["blueE", "#0c7f99"],
  ["tealA", "#94fff5"], ["tealB", "#26edd5"], ["tealC", "#01d1c1"],
  ["tealD", "#01a995"], ["tealE", "#208170"],
  ["greenA", "#b6ffb0"], ["greenB", "#8af281"], ["greenC", "#74cf70"],
  ["greenD", "#1fab54"], ["greenE", "#0d923f"],
  ["goldA", "#ffd0a9"], ["goldB", "#ffbb71"], ["goldC", "#ff9c39"],
  ["goldD", "#e07d10"], ["goldE", "#a75a05"],
  ["redA", "#fca9a9"], ["redB", "#ff8482"], ["redC", "#f9685d"],
  ["redD", "#e84d39"], ["redE", "#bc2612"],
  ["maroonA", "#ffbde0"], ["maroonB", "#ff92c6"], ["maroonC", "#ed5fa6"],
  ["maroonD", "#ca337c"], ["maroonE", "#9e034e"],
  ["purpleA", "#ddd7ff"], ["purpleB", "#c6b9fc"], ["purpleC", "#aa87ff"],
  ["purpleD", "#7854ab"], ["purpleE", "#543b78"],
  ["mintA", "#f5f9e8"], ["mintB", "#edf2df"], ["mintC", "#e0e5cc"],
  ["grayA", "#f6f7f7"], ["grayB", "#f0f1f2"], ["grayC", "#e3e5e6"],
  ["grayD", "#d6d8da"], ["grayE", "#babec2"], ["grayF", "#888d93"],
  ["grayG", "#626569"], ["grayH", "#3b3e40"], ["grayI", "#21242c"],
  ["kaBlue", "#314453"], ["kaGreen", "#71B307"],
];
for (const [name, color] of colorShortcuts) {
  expectMath("\\" + name + "{x}",
    '<mstyle mathcolor="' + color + '"><mrow><mi>x</mi></mrow></mstyle>');
}
checks += 2;
deepStrictEqual(renderToString(String.raw`\blue{x}^2`),
  INLINE + '<msup><mstyle mathcolor="#6495ed"><mrow><mi>x</mi></mrow></mstyle><mn>2</mn></msup></math>');
deepStrictEqual(renderToString(String.raw`\text{a \blue{b} c}`),
  INLINE + '<mrow><mtext>a&#160;</mtext><mstyle mathcolor="#6495ed"><mtext>b</mtext>' +
  "</mstyle><mtext>&#160;c</mtext></mrow></math>");
expectMath(String.raw`\edef\c{\blue{x}}\c`,
  '<mstyle mathcolor="#6495ed"><mrow><mi>x</mi></mrow></mstyle>');

expectMath("ℬ", '<mi mathvariant="script">B</mi>');
expectMath("ℬ^2", '<msup><mi mathvariant="script">B</mi><mn>2</mn></msup>');
expectMath(String.raw`\operatorname{ℬ}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">B</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\mathbf{ℬ}`, '<mrow><mi mathvariant="script">B</mi></mrow>');
expectMath("ℭ", '<mi mathvariant="fraktur">C</mi>');
expectMath("≘", '<mo mathvariant="normal">≘</mo>');
expectMath("≙", '<mo mathvariant="normal">≘</mo>');
expectMath("‼",
  '<mo lspace="0em" rspace="0em"><mo stretchy="false">!</mo>' +
  '<mspace width="-0.0444em"></mspace><mo stretchy="false">!</mo></mo>');
expectMath("∷", '<mo><mi mathvariant="normal">∷</mi></mo>');
expectMath("∹", '<mo><mi mathvariant="normal">∹</mi></mo>');
expectMath("≔", '<mo><mi mathvariant="normal">≔</mi></mo>');
expectMath("≕", '<mo><mi mathvariant="normal">≕</mi></mo>');
expectMath("⩴", '<mo><mi mathvariant="normal">∷</mi><mi mathvariant="normal">=</mi></mo>');
expectMath("⌜", '<mo><mi mathvariant="normal">⌜</mi></mo>');
expectMath("⟦", '<mo lspace="0em" rspace="0em">⟦</mo>');
expectMath("⦃", '<mo lspace="0em" rspace="0em">⦃</mo>');
expectMath("↤", '<mo mathvariant="normal">↤</mo>');
expectMath("⦵", '<mo lspace="0.22em" rspace="0.22em"><mi mathvariant="normal">⦵</mi></mo>');
expectMath("⟂", '<mo stretchy="false">⊥</mo>');
expectMath("≠", '<mo stretchy="false">≠</mo>');
expectMath("∉", '<mo stretchy="false">∉</mo>');
expectMath("∌", '<mo stretchy="false">∌</mo>');
expectMath("©", "<mtext>©</mtext>");
expectMath("®", '<mi mathvariant="normal">®</mi>');
expectMath("⋮",
  '<mrow><mi mathvariant="normal">⋮</mi><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>');
expectMath("\\text{⋮}",
  '<mrow><mtext>⋮</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>');
expectMath("\\text{a⋮b}",
  '<mrow><mtext>a</mtext><mrow><mtext>⋮</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>' +
  "<mtext>b</mtext></mrow>");
expectMath(String.raw`\text{\vdots}`,
  '<mrow><mtext>⋮</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>');
expectMath(String.raw`\text{©}`, "<mtext>©</mtext>");
expectMath(String.raw`\text{®}`, "<mtext>®</mtext>");
expectMath(String.raw`\char"212C`, '<mi mathvariant="normal">ℬ</mi>');

expectMath(String.raw`\dots`, '<mo stretchy="false">…</mo>');
expectMath(String.raw`a\dots b`,
  '<mi>a</mi><mo stretchy="false">…</mo><mi>b</mi>');
expectMath(String.raw`\dots+`,
  '<mo stretchy="false">⋯</mo><mo>+</mo>');
expectMath(String.raw`\dots,`,
  '<mo stretchy="false">…</mo><mo>,</mo>');
expectMath(String.raw`\dots.`,
  '<mo stretchy="false">…</mo><mtext>\u2009</mtext><mi mathvariant="normal">.</mi>');
expectMath(String.raw`\dotso`, '<mo stretchy="false">…</mo>');
expectMath(String.raw`\dotsc`, '<mo stretchy="false">…</mo>');
expectMath(String.raw`\cdots`, '<mo stretchy="false">⋯</mo>');
expectMath(String.raw`\dotsi`,
  '<mtext>\u2009\u2063</mtext><mo stretchy="false">⋯</mo>');
expectMath(String.raw`\dotsx`,
  '<mo stretchy="false">…</mo><mtext>\u2009</mtext>');
expectMath(String.raw`\DOTSI`, "");
expectMath(String.raw`\text{\dots}`, "<mo>…</mo>");
expectMath(String.raw`\text{a\dots b}`,
  '<mrow><mtext>a</mtext><mo>…</mo><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\dots, b}`,
  '<mrow><mtext>a</mtext><mo>…</mo><mtext>,&#160;b</mtext></mrow>');

expectMath(String.raw`\colon`,
  '<mspace></mspace><mspace width="0.1111em"></mspace>' +
  '<mo lspace="0em" rspace="0.17em"></mo><mtext>\u2009\u2063</mtext>' +
  '<mrow><mo>:</mo></mrow><mspace width="0.3333em"></mspace>');
expectMath(String.raw`\scriptstyle\colon`,
  '<mstyle scriptlevel="1" displaystyle="false">' +
  '<mspace></mspace><mspace width="0.1301em"></mspace>' +
  '<mo lspace="0em" rspace="0.17em"></mo><mrow></mrow>' +
  '<mrow><mo>:</mo></mrow><mspace width="0.3903em"></mspace></mstyle>');
expectMath(String.raw`\tmspace+{3mu}{.1667em}`, "<mtext>\u2009</mtext>");
expectMath(String.raw`a\tmspace+{3mu}{.1667em}b`,
  '<mi>a</mi><mtext>\u2009</mtext><mi>b</mi>');
expectMath(String.raw`\text{a\tmspace+{3mu}{.1667em}b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\tmspace-{3mu}{.1667em}b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009\u2063</mtext><mtext>b</mtext></mrow>');

expectMath(String.raw`\overlinesegment{AB}`,
  '<mover accent="true"><mrow><mi>A</mi><mi>B</mi></mrow>' +
  '<mo stretchy="true">undefined</mo></mover>');
expectMath(String.raw`\underlinesegment{AB}`,
  '<munder accentunder="true"><mrow><mi>A</mi><mi>B</mi></mrow>' +
  '<mo stretchy="true">undefined</mo></munder>');
expectMath(String.raw`\overlinesegment{a}^2`,
  '<msup><mover accent="true"><mrow><mi>a</mi></mrow>' +
  '<mo stretchy="true">undefined</mo></mover><mn>2</mn></msup>');

expectMath(String.raw`\text{a\,b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\quad b}`,
  '<mrow><mtext>a</mtext><mspace width="1em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\kern+.1667em b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\hspace{.1667em} b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>&#160;b</mtext></mrow>');

expectError(String.raw`\TextOrMath`, "Incomplete macro or argument", 11);
expectError(String.raw`\TextOrMath{T}`, "Incomplete macro or argument", 14);
expectError(String.raw`\TextOrMath{T}{\unknown}`, "Unsupported command \\unknown", 15);
expectError(String.raw`\message`, "Incomplete macro or argument", 8);
expectError(String.raw`\errmessage`, "Incomplete macro or argument", 11);
expectError(String.raw`\message}`, "Expected a macro argument", 8);
expectError(String.raw`\show{a}x`, "Unexpected }", 7);
expectError(String.raw`\blue`, "Incomplete macro or argument", 5);
expectError("\\text{ℬ}", 'Unsupported text character "ℬ"', 6);
expectError("\\text{≠}", 'Unsupported text character "≠"', 6);
expectError("\\text{≘}", 'Unsupported text character "≘"', 6);
expectError("\\text{∷}", 'Unsupported text character "∷"', 6);
expectError(String.raw`\tmspace`, "Incomplete macro or argument", 8);
expectError(String.raw`\tmspace+`, "Incomplete macro or argument", 9);
expectError(String.raw`\tmspace+{3mu}`, "Incomplete macro or argument", 14);
expectError(String.raw`\tmspace+{3mu}{.1667em`, "Incomplete macro or argument", 22);
expectError(String.raw`\overlinesegment`, "Expected a math argument", 16);
expectError(String.raw`\overlinesegment^2`, "Expected a math argument", 16);
expectError(String.raw`\text{\overlinesegment{A}}`,
  "Unsupported text command \\overlinesegment", 6);
expectError(String.raw`\text{\dotsb}`, "Unsupported text command \\@cdots", 6);
expectError(String.raw`\dots\unknown`, "Unsupported command \\unknown", 5);

const errorParityCases = [
  [String.raw`\begin{align}a&=b\end{align}`, false],
  [String.raw`\begin{align*}a&=b\end{align*}`, false],
  [String.raw`\begin{alignat}{2}a&=b\end{alignat}`, false],
  [String.raw`\begin{alignat*}{2}a&=b\end{alignat*}`, false],
  [String.raw`\begin{split}a&=b\end{split}`, false],
  [String.raw`\begin{gather}a\end{gather}`, false],
  [String.raw`\begin{gather*}a\end{gather*}`, false],
  [String.raw`\begin{equation}a\end{equation}`, false],
  [String.raw`\begin{equation*}a\end{equation*}`, false],
  [String.raw`x\tag{1}`, false],
  [String.raw`x\tag*{1}`, false],
  [String.raw`x\tag{1}\tag{2}`, true],
  [String.raw`\begin{align}a&=b\tag{1}\tag{2}\end{align}`, true],
  [String.raw`\begin{subarray}{r}a\end{subarray}`, false],
  [String.raw`\begin{subarray}{ll}a\end{subarray}`, false],
  [String.raw`\begin{subarray}{c}a&b\end{subarray}`, false],
  [String.raw`\begin{alignat}{2}a&=b&c&=d&e&=f\end{alignat}`, true],
  [String.raw`\begin{alignat*}{2}a&=b&c&=d&e&=f\end{alignat*}`, true],
  [String.raw`\begin{split}a&=b&c&=d\end{split}`, true],
  [String.raw`\begin{equation}a&b\end{equation}`, true],
  [String.raw`\tag{\alpha}`, true],
  [String.raw`\begin{CD}A\end{CD}`, false],
  [String.raw`\begin{CD}A @>{f}> B\end{CD}`, true],
  [String.raw`\begin{CD}A @X B\end{CD}`, true],
  [String.raw`\begin{CD}A @>{f}@ B\end{CD}`, true],
  [String.raw`\begin{CD}A @\end{CD}`, true],
  [String.raw`\begin{CD}A @Afoo\end{CD}`, true],
  [String.raw`\begin{CD}A\end{matrix}`, true],
  [String.raw`\begin{CD}A`, true],
  [String.raw`\text{a \textbf{b}`, false],
  [String.raw`\text{a \textcolor{red}{b}`, false],
  [String.raw`\text{a \textcolor{bad!}{b}}`, false],
  [String.raw`\text{a \color{bad!}b}`, false],
  [String.raw`\text{a \dfrac12 b}`, false],
  [String.raw`\text{a \unknown b}`, false],
  [String.raw`\text{a \textbf}`, false],
  [String.raw`\text{a $b}`, false],
  [String.raw`\text{a \(b}`, false],
  [String.raw`\text{a \) }`, false],
  [String.raw`\global x`, false],
  [String.raw`\global\newcommand{\a}{x}`, false],
  [String.raw`\let{a}=x`, false],
  [String.raw`\edef\a{\unknown}\a`, false],
  [String.raw`\edef\a{\def\b{x}}\a`, false],
  [String.raw`\xdef\a{\unknown}`, false],
  [String.raw`\edef\a{\noexpand\b}\def\b{x}\a`, false],
  [String.raw`\gdef\a{x`, false],
  [String.raw`\operatorname`, false],
  [String.raw`\operatorname{\unknown}`, false],
  [String.raw`\operatorname{\text{a}`, false],
  [String.raw`\operatorname{\frac12`, false],
  [String.raw`\operatorname{\textcolor{bad!}{x}}`, false],
  [String.raw`\operatorname{x_1`, false],
  [String.raw`\'`, false],
  [String.raw`\' x`, false],
  [String.raw`\'\sqrt2`, false],
  [String.raw`\'\left(x\right)`, false],
  [String.raw`\'\overset{a}{b}`, false],
  [String.raw`x^\'y`, false],
  [String.raw`\'\,`, false],
  [String.raw`\'\!`, false],
  [String.raw`\'\quad`, false],
  [String.raw`\operatorname\sqrt2`, false],
  [String.raw`\operatorname\left(x\right)`, false],
  [String.raw`\operatorname\mathrm x`, false],
  [String.raw`\operatorname\frac12`, false],
  [String.raw`\operatorname*`, false],
  [String.raw`\expandafter\unknown x`, false],
  [String.raw`\expandafter\def\a{x}\a`, false],
  [String.raw`\def\a{x}\expandafter\a\unknown`, false],
  [String.raw`\expandafter\expandafter\a\b`, false],
  [String.raw`\csname foo\endcsname`, false],
  [String.raw`\edef\a{\csname x\endcsname}\a`, false],
  [String.raw`\htmlData{foo}{x}`, false],
  [String.raw`\htmlData{a=b,,c=d}{x}`, false],
  [String.raw`\includegraphics[bad=1]{x.png}`, false],
  [String.raw`\includegraphics[width=bad]{x.png}`, false],
  [String.raw`\includegraphics[width=2zz]{x.png}`, false],
  [String.raw`\href{a}`, false],
  [String.raw`\href{a}{x`, false],
  [String.raw`\htmlClass{a}`, false],
  [String.raw`\url`, false],
  [String.raw`\url{a`, false],
  [String.raw`\includegraphics`, false],
  [String.raw`\char`, false],
  [String.raw`\char-1`, false],
  [String.raw`\char1114112`, false],
  [String.raw`\@char{abc}`, false],
  [String.raw`\@char{}`, false],
  [String.raw`\@char{9999999}`, false],
  [String.raw`\bra`, false],
  [String.raw`\ket`, false],
  [String.raw`\braket`, false],
  [String.raw`\Bra`, false],
  [String.raw`\Ket`, false],
  [String.raw`\Braket`, false],
  [String.raw`\Set`, false],
  [String.raw`\set`, false],
  [String.raw`\@firstoftwo`, false],
  [String.raw`\@secondoftwo{a}`, false],
  [String.raw`\@ifstar`, false],
  [String.raw`\@ifstar{a}`, false],
  [String.raw`\@ifnextchar x`, false],
  [String.raw`\@ifnextchar`, false],
  ["x\u0323", false],
  ["\u0301", false],
  ["é\u0323", false],
  ["\\text{é", false],
  [String.raw`\text{a \includegraphics{x.png} c}`, false],
  [String.raw`\TextOrMath`, false],
  [String.raw`\TextOrMath{T}`, false],
  [String.raw`\TextOrMath{T}{\unknown}`, false],
  [String.raw`\text{a\TextOrMath{\unknown}{M}b}`, false],
  [String.raw`\text{\angln}`, false],
  [String.raw`\text{a \blue\alpha c}`, false],
  [String.raw`\message`, false],
  [String.raw`\errmessage`, false],
  [String.raw`\message}`, false],
  [String.raw`\show{a}x`, false],
  [String.raw`\blue`, false],
  [String.raw`\red`, false],
  [String.raw`\TextOrMath{\def\a{x}}{M}\a`, false],
  [String.raw`\text{ℬ}`, false],
  [String.raw`\text{ℰ}`, false],
  [String.raw`\text{ℱ}`, false],
  [String.raw`\text{ℋ}`, false],
  [String.raw`\text{ℐ}`, false],
  [String.raw`\text{ℒ}`, false],
  [String.raw`\text{ℳ}`, false],
  [String.raw`\text{ℛ}`, false],
  [String.raw`\text{ℭ}`, false],
  [String.raw`\text{ℌ}`, false],
  [String.raw`\text{ℨ}`, false],
  [String.raw`\text{≠}`, false],
  [String.raw`\text{∉}`, false],
  [String.raw`\text{≘}`, false],
  [String.raw`\text{≙}`, false],
  [String.raw`\text{≚}`, false],
  [String.raw`\text{≛}`, false],
  [String.raw`\text{≝}`, false],
  [String.raw`\text{≞}`, false],
  [String.raw`\text{≟}`, false],
  [String.raw`\text{⟂}`, false],
  [String.raw`\text{‼}`, false],
  [String.raw`\text{∌}`, false],
  [String.raw`\text{⌜}`, false],
  [String.raw`\text{⌝}`, false],
  [String.raw`\text{⌞}`, false],
  [String.raw`\text{⌟}`, false],
  [String.raw`\text{∷}`, false],
  [String.raw`\text{∹}`, false],
  [String.raw`\text{≔}`, false],
  [String.raw`\text{≕}`, false],
  [String.raw`\text{⩴}`, false],
  [String.raw`\text{⟦}`, false],
  [String.raw`\text{⟧}`, false],
  [String.raw`\text{⦃}`, false],
  [String.raw`\text{⦄}`, false],
  [String.raw`\text{↤}`, false],
  [String.raw`\text{⦵}`, false],
  [String.raw`\tmspace`, false],
  [String.raw`\tmspace+`, false],
  [String.raw`\tmspace+{3mu}`, false],
  [String.raw`\tmspace+{3mu}{.1667em`, false],
  [String.raw`\tmspace+3mu{.1667em}x`, false],
  [String.raw`\overlinesegment`, false],
  [String.raw`\overlinesegment^2`, false],
  [String.raw`\text{\overlinesegment{A}}`, false],
  [String.raw`\dots\unknown`, false],
  [String.raw`\dots\relbar`, false],
  [String.raw`\text{\dotsb}`, false],
  [String.raw`\text{\cdots}`, false],
  [String.raw`\text{\colon}`, false],
  ["\ue000", false],
  ["x\uf8ff", false],
  ["\u2028", false],
  ["\u2029", false],
  ["\u007f", false],
  ["\ud800", false],
  ["\udc00", false],
  ["😀\u0323", false],
  ["😀\u0345", false],
  ["\\text{\ue000}", false],
  ["\\text{\u2028}", false],
  ["\\text{\u2029}", false],
  ["\\text{\u007f}", false],
  ["\\text{\u0301}", false],
  ["\\text{ \u0301}", false],
  ["\\text{\u0301\u0308}", false],
  ["\\text{\ud800}", false],
  ["\\text{\udc00}", false],
  ["\\text{∫}", false],
  ["\\text{∏}", false],
  ["\\text{∑}", false],
  ["\\operatorname{\ue000}", false],
  ["\\operatorname{\u0301}", false],
  [String.raw`\html@mathml`, false],
  [String.raw`\html@mathml{x}`, false],
  [String.raw`\html@mathml{\unknown}{b}`, false],
  [String.raw`\html@mathml{a}{\unknown}`, false],
  [String.raw`\@binrel`, false],
  [String.raw`\@binrel{x}`, false],
  [String.raw`\@binrel{\unknown}{y}`, false],
  [String.raw`\@binrel{x}{\unknown}`, false],
  [String.raw`\text{\@not}`, false],
  [String.raw`\text{\@imath}`, false],
  [String.raw`\text{\@ulcorner}`, false],
  [String.raw`\text{\html@mathml{\unknown}{b}}`, false],
  [String.raw`\operatorname@`, false],
  [String.raw`\operatorname@\frac12`, false],
  [String.raw`\operatorname@\limits_1`, false],
  [String.raw`\text{\operatorname@{x}}`, false],
  [String.raw`\sqrt\relax`, false],
  [String.raw`\sqrt\relax x`, false],
  [String.raw`\sqrt\relax^2`, false],
  [String.raw`\mathop\relax`, false],
  [String.raw`\mathord\relax`, false],
  [String.raw`\mathbin\relax`, false],
  [String.raw`\mathrel\relax`, false],
  [String.raw`\mathopen\relax`, false],
  [String.raw`\mathclose\relax`, false],
  [String.raw`\mathpunct\relax`, false],
  [String.raw`\mathinner\relax`, false],
  [String.raw`x^\relax`, false],
  [String.raw`x_\relax`, false],
  [String.raw`x'^\relax`, false],
  [String.raw`\text{a\\[]b}`, false],
  [String.raw`\text{a\\[1]b}`, false],
  [String.raw`\text{a\\[x]b}`, false],
  [String.raw`\text{a\\[1zz]b}`, false],
  [String.raw`\text{a\\[1em]b`, false],
  [String.raw`\text{a\\[1em}`, false],
  [String.raw`\\[1em`, false],
  [String.raw`\\[]`, false],
  [String.raw`\\[1zz]`, false],
  [String.raw`\text{a\cr b}`, false],
  [String.raw`\text{a\crcr b}`, false],
  [String.raw`\mathchoice`, false],
  [String.raw`\mathchoice{a}`, false],
  [String.raw`\mathchoice{a}{b}{c}`, false],
  [String.raw`\mathchoice{a} {b}{c}{d}`, false],
  [String.raw`\mathchoice{a}{b} {c}{d}`, false],
  [String.raw`\mathchoice{a}{b}{c} {d}`, false],
  [String.raw`\mathchoice {a} {b} {c} {d}`, false],
  [String.raw`\mathchoice\sqrt2{x}{y}{z}`, false],
  [String.raw`\mathchoice\mathchoice{a}{b}{c}{d}x{y}{z}`, false],
  [String.raw`\mathchoice\left(x\right){y}{z}{w}`, false],
  [String.raw`\mathchoice\operatorname{x}{y}{z}{w}`, false],
  [String.raw`\mathchoice\hat{x}{y}{z}{w}`, false],
  [String.raw`\mathchoice\!{b}{c}{d}`, false],
  [String.raw`\mathchoice\,{b}{c}{d}`, false],
  [String.raw`\mathchoice\quad{b}{c}{d}`, false],
  [String.raw`\mathchoice\relax x y z`, false],
  [String.raw`\mathchoice x y z w`, false],
  [String.raw`\mathchoice\relax{a}{b}{c}`, true],
  [String.raw`\mathchoice\relax {a}{b}{c}`, true],
  [String.raw`\mathchoice\relax{a}{b}{c}{d}`, true],
  [String.raw`\mathchoice\relax {a}{b}{c}{d}`, true],
  [String.raw`\mathchoice \relax {a}{b}{c}{d}`, true],
  [String.raw`\mathchoice{a}\relax{b}{c}`, false],
  ["\\def${x}", false],
  [String.raw`\def&{x}`, false],
  [String.raw`\def#{x}`, false],
  [String.raw`\def^{x}`, false],
  [String.raw`\def_{x}`, false],
  [String.raw`\def{a}{x}`, false],
  [String.raw`\def`, false],
  [String.raw`\renewcommand\x{y}`, false],
  [String.raw`\newcommand{a}{x}`, false],
  [String.raw`\newcommand1{x}`, false],
  [String.raw`\newcommand{a y}{x}`, false],
  [String.raw`\renewcommand`, false],
  [String.raw`\newcommand`, false],
  [String.raw`\futurelet\x\y`, false],
  [String.raw`\futurelet\x y{z}\x`, false],
];

const trustParityCases = [
  String.raw`\href{https://example.com}{x}`,
  String.raw`\href{https://example.com}{x+y}^2`,
  String.raw`\href{a"b<c>d&e}{x}`,
  String.raw`\href{javascript&colon;x}{y}`,
  String.raw`\url{https://example.com/a~b}`,
  String.raw`\url{a b}`,
  String.raw`\url{a'b}`,
  String.raw`\url{}`,
  String.raw`\url a`,
  String.raw`\url\alpha`,
  String.raw`\htmlClass{foo bar}{x+y}`,
  String.raw`\htmlId{myid}{x}`,
  String.raw`\htmlStyle{color:red}{x}`,
  String.raw`\htmlData{foo=bar,baz=qux}{x}`,
  String.raw`\includegraphics{x.png}`,
  String.raw`\includegraphics[width=2em]{a/b/image.png}`,
  String.raw`\text{a \href{https://example.com}{b} c}`,
  String.raw`\text{a \url{https://example.com} c}`,
  String.raw`\text{a \htmlClass{c}{b} d}`,
  String.raw`\text{a \htmlData{k=v}{b} d}`,
];

const trustedParityCases = [
  String.raw`\href{https://example.com}{x}`,
  String.raw`\href{https://example.com}{x+y}^2`,
  String.raw`\href{}{}`,
  String.raw`\href{a"b<c>d&e}{x}`,
  String.raw`\href{a\#b\%c\~d}{x+y}`,
  String.raw`\href{a{b}c}{x}`,
  String.raw`\href{/relative}{y}`,
  String.raw`\href{mailto:a@b}{y}`,
  String.raw`\href{https://x}{x}_1^2`,
  String.raw`\url{https://example.com/a~b}`,
  String.raw`\url{a b}`,
  String.raw`\url{a&b}`,
  String.raw`\url{a'b}`,
  String.raw`\url{a"b}`,
  String.raw`\url{}`,
  String.raw`\url a`,
  String.raw`\url\alpha`,
  String.raw`\htmlClass{foo bar}{x+y}`,
  String.raw`\htmlId{myid}{x}`,
  String.raw`\htmlStyle{color:red}{x+y}`,
  String.raw`\htmlData{foo=bar,baz=qux}{x}`,
  String.raw`\htmlData{{,}=x}{y}`,
  String.raw`\includegraphics{image.png}`,
  String.raw`\includegraphics[width=2em]{dir/image.png}`,
  String.raw`\includegraphics[alt=hi,height=2em,totalheight=3em,width=4pt]{img.png}`,
  String.raw`\includegraphics[width=10pt,height=20bp,totalheight=30mm]{a\b/c.png}`,
  String.raw`\includegraphics[width=2ex]{x.png}`,
  String.raw`\includegraphics[width=3mu]{x.png}`,
  String.raw`\includegraphics[width=1px]{x.png}`,
  String.raw`\includegraphics[width=-2em]{x.png}`,
  String.raw`\includegraphics[width=0.5in]{x.png}`,
  String.raw`\includegraphics[]{x}`,
  String.raw`\includegraphics{x.png}^2`,
  String.raw`\text{a \href{https://example.com}{b} c}`,
  String.raw`\text{a \url{https://example.com} c}`,
  String.raw`\text{a \htmlClass{c}{b} d}`,
  String.raw`\text{a \htmlId{c}{b} d}`,
  String.raw`\text{a \htmlStyle{color:red}{b} d}`,
  String.raw`\text{a \htmlData{k=v}{b} d}`,
  String.raw`\text{a \href{https://example.com}{b+c} d}`,
];

const macroToolParityCases = [
  String.raw`\TeX`, String.raw`\LaTeX`, String.raw`\KaTeX`,
  String.raw`\text{\TeX}`, String.raw`\text{\LaTeX}`, String.raw`\text{\KaTeX}`,
  String.raw`\char65`, String.raw`\char"41`, String.raw`\char'101`,
  "\\char`x", "\\char`\\@", String.raw`\char 65`, String.raw`\char"4G`,
  String.raw`\char48`, String.raw`\char43`, String.raw`\char32`, String.raw`\char0`,
  String.raw`\char"1F600`, String.raw`\char"2212`,
  String.raw`\text{\char65}`, String.raw`\text{\char"20}`, String.raw`\text{\char"27}`,
  String.raw`\@ifstar{a}{b}*`, String.raw`\@ifstar{a}{b}x`, String.raw`\@ifstar{a}{b} *`,
  String.raw`\@ifnextchar x{a}{b}x`, String.raw`\@ifnextchar x{a}{b}y`,
  String.raw`\@ifnextchar x{a}{b}`, String.raw`\@ifnextchar{xy}{a}{b}xy`,
  String.raw`\def\s{*}\@ifnextchar *{a}{b}\s`,
  String.raw`\@firstoftwo{a}{b}`, String.raw`\@firstoftwo{a}{b}{c}`,
  String.raw`\@secondoftwo{a}{b}`,
  String.raw`\text{\@ifstar{a}{b}*}`, String.raw`\text{\@ifnextchar x{a}{b}x}`,
  String.raw`\def\f#1{\@ifstar{#1}{no}}\f{a}*`,
  String.raw`\def\f#1{\@ifstar{#1}{no}}\f{a}x`,
  String.raw`\def\f#1{\@ifnextchar x{#1}{no}}\f{a}x`,
  String.raw`\def\f#1{\@ifnextchar x{#1}{no}}\f{a}y`,
  String.raw`\@char{65}`, String.raw`\@char{0}`, String.raw`\@char{ 65 }`,
  String.raw`\bra{x}`, String.raw`\bra{x+y}`, String.raw`\bra{a|b}`, String.raw`\bra x`,
  String.raw`\ket{x}`, String.raw`\ket{a\|b}`, String.raw`\ket x`,
  String.raw`\braket{x}`, String.raw`\braket{x+y}`, String.raw`\braket{a|b}`,
  String.raw`\braket{a||b}`, String.raw`\braket{a\|b}`,
  String.raw`\Bra{x}`, String.raw`\Bra{a|b}`, String.raw`\Bra{a\|b}`, String.raw`\Bra x`,
  String.raw`\Ket{x}`, String.raw`\Ket{a|b}`, String.raw`\Ket{a\|b}`, String.raw`\Ket x`,
  String.raw`\Bra{x}^2`, String.raw`\braket{x}_1^2`,
  String.raw`\Braket{x}`, String.raw`\Braket{x|y}`, String.raw`\Braket{x||y}`,
  String.raw`\Braket{x|y|z}`, String.raw`\Braket{x\|y}`, String.raw`\Braket{x y}`,
  String.raw`\Braket x`,
  String.raw`\Set{a}`, String.raw`\Set{a|b}`, String.raw`\Set{a||b}`,
  String.raw`\Set{a|b|c}`, String.raw`\Set{a|b||c}`, String.raw`\Set x`,
  String.raw`\set{a}`, String.raw`\set{a|b}`, String.raw`\set{a||b}`,
  String.raw`\set{a|b|c}`, String.raw`\set{a\|b}`, String.raw`\set x`,
];

const unicodeParityCases = [
  "é", "ñ", "ä", "ö", "ü", "Á", "Ω", "α", "ά", "ΐ", "č", "ř", "ž", "ő", "ű",
  "ç", "ā", "ē", "ī", "ō", "ū", "ǖ", "ǘ", "ǚ", "ǜ", "ḉ", "ǡ", "ṍ",
  "x\u0301", "α\u0301", "i\u0301", "j\u0302", "e\u0301\u0308", "q\u0301",
  "x\u0301\u0308", "x\u0301\u0308\u0304", "1\u0301", "12\u0301",
  "∞\u0301", "+\u0301",
  "x^y\u0301", "x^{y\u0301}", "x_y\u0301", "x^1\u0301", "\\frac x\u0301 2",
  "\\sqrt x\u0301", "\\mathbf x\u0301", "x^é",
  "é^2", "é_1^2", String.raw`\sqrt{é}`, String.raw`\mathbf{é}`,
  String.raw`\mathrm{é}`, String.raw`\frac{é}{2}`,
  String.raw`\text{é}`, String.raw`\textbf{é}`, String.raw`\textit{é}`,
  String.raw`\text{aé}`, String.raw`\text{é}^2`, String.raw`\textbf{a é b}`,
  String.raw`\text{a é \textbf{b} c}`,
  String.raw`\operatorname{é}`, String.raw`\operatorname{\text{é}}`,
  String.raw`\operatorname{😀}`, String.raw`\operatorname{😀}^2`,
  String.raw`\operatorname*{😀}`, String.raw`\operatorname{x😀y}`,
  String.raw`\operatorname{x😀y}^2`, String.raw`\operatorname{\text{😀}}`,
  String.raw`\operatorname{\frac{😀}{2}}`, String.raw`\operatorname{\sqrt{é}}`,
  String.raw`\operatorname é`, String.raw`\operatorname 😀`,
  String.raw`\operatorname{😀}_1^2`,
  "😀", "a😀b", "中", "あ", "한", "Ж", "א", "ع", "अ", "€", "™", "‰", "🚀",
  "\u{1FFFE}", "\u{10FFFF}", "\u009f", "\u00a0", "\uFFFE", "\uFFFF",
  "😀^2", "x中_y", "\\frac{😀}{中}", "\\sqrt{😀}", "\\hat{😀}", "\\hat😀",
  "\\mathrm{中}", "\\mathbf{中}", "\\mathit{😀}", "\\boldsymbol{😀}", "\\bm{中}",
  "\\mathbb{😀}", "\\mathsf{😀}", "\\mathtt{😀}", "\\mathcal{😀}", "\\mathfrak{😀}",
  "\\mathsfit{😀}", "\\mathbf{😀}^2", "\\mathbf{😀\u0301}", "\\mathrm{😀\u0301}",
  "\\boldsymbol{😀\u0301}", "\\operatorname{😀\u0301}", "\\operatorname x\u0301",
  "\\operatorname 😀\u0301", "\\operatorname ℬ", "\\operatorname ℬ\u0301",
  "\\operatorname ∫\u0301",
  "·", "Ð", "Þ", "þ", "Α", "Β", "Ρ", "Χ", "ℂ", "ℍ", "ℎ", "ℕ", "ℝ",
  "┌", "┐", "└", "┘", "·^2", "Α^2", "ℎ^2", "Ⓢ", "╱", "╲", "□", "∅", "†",
  "∥", "−", "∗", "√", "′", "∏", "∑", "∫", "∬", "⋂", "⨆", "⨿",
  "𝒜", "𝐀", "𝔸", "𝓐", "𝔄", "𝕬", "𝗔", "𝘈", "𝘼", "𝙰", "𝟎", "𝒶",
  "\\mathbf{𝒜}", "\\mathbb{𝒜}", "\\operatorname{𝒜}", "\\operatorname{·}",
  "\\operatorname{∫}", "\\operatorname{Α}", "\\operatorname{ℂ}",
  "\\operatorname{ℎ}", "\\boldsymbol{·}", "\\boldsymbol{·\\alpha}",
  "😀\u0301", "😀\u0301\u0308", "中\u0301", "中\u030b", "😀\u0327",
  "𝒜\u0301", "𝒜\u0301\u0302\u0303", "ℬ\u0301", "≠\u0301", "∑\u0301",
  "∏\u0301", "∫\u0301", "·\u0301", "Α\u0301", "ℂ\u0301", "ℎ\u0301",
  "😀\u0301^2", "\\sqrt{😀\u0301}", "\\frac{😀\u0301}{2}",
  "é\u0301", "ǟ\u0301", "ά\u0308", "ΐ\u0301", "á\u0327",
  "\\text{😀\u0301}", "\\text{ℬ\u0301}", "\\text{·\u0301}",
  "\\text{…\u0301}", "\\text{ℎ\u0301}", "\\text{∫\u0301}", "\\text{∑\u0301}",
  "\\text{·}", "\\text{…}", "\\text{a…b}", "\\text{ℂ}", "\\text{ℍ}",
  "\\text{ℕ}", "\\text{ℙ}", "\\text{ℚ}", "\\text{ℝ}", "\\text{ℤ}",
  "\\text{ℎ}", "\\text{ℎ}^2", "\\textbf{·}", "\\textbf{…}", "\\textbf{ℎ}",
  "\\text{a·b}", "\\text{a\\textbf 😀 b}", "\\text{a\\textbf · b}",
  "\\text{a\\textbf … b}", "\\text{a\\textbf ℎ b}",
  "\\text{a\\textbf ℬ\u0301 b}", "\\text{\uFFFE}", "\\text{\uFFFF}",
];

const macroFeatureParityCases = [
  String.raw`\TextOrMath{T}{M}`,
  String.raw`\TextOrMath{T}{\frac12}`,
  String.raw`\TextOrMath{T}{a+b}`,
  String.raw`\TextOrMath{T}{{a+b}}`,
  String.raw`\TextOrMath{T}{}`,
  String.raw`\TextOrMath{}{M}`,
  String.raw`\TextOrMath{T}M`,
  String.raw`\TextOrMath T M`,
  String.raw`\TextOrMath{T}{M}^2`,
  String.raw`\TextOrMath{\unknown}{M}`,
  String.raw`\TextOrMath{T}{a+b}^2`,
  String.raw`x+\TextOrMath{T}{a+b}`,
  String.raw`x+\TextOrMath{T}{ab}`,
  String.raw`\text{a\TextOrMath{T}{M}b}`,
  String.raw`\text{\TextOrMath{T}{M}}`,
  String.raw`\text{\TextOrMath{T}{\frac12}}`,
  String.raw`\text{\TextOrMath{\textbf{b}}{M}}`,
  String.raw`\text{a\TextOrMath T Mb}`,
  String.raw`\text{a$\TextOrMath{T}{M}$b}`,
  String.raw`\text{a\(\TextOrMath{T}{M}\)b}`,
  String.raw`\text{a$\TextOrMath{T}{M}^2$b}`,
  String.raw`\text{a\TextOrMath{T}{\unknown}b}`,
  String.raw`\def\f{\TextOrMath{T}{M}}\f`,
  String.raw`\def\f{\TextOrMath{T}{M}}\text{a\f b}`,
  String.raw`\edef\f{\TextOrMath{T}{M}}\f`,
  String.raw`\text{\edef\f{\TextOrMath{T}{M}}\f}`,
  String.raw`\text{\def\f{\TextOrMath{T}{M}}\f}`,
  String.raw`\text{\let\f\TextOrMath\f{T}{M}}`,
  String.raw`\def\f#1{#1}\f{\TextOrMath{T}{M}}`,
  String.raw`\text{\def\f#1{#1}\f{\TextOrMath{T}{M}}}`,
  String.raw`\mathchoice{\TextOrMath{T}{M}}{\TextOrMath{T2}{M2}}{S}{SS}`,
  String.raw`\sqrt{\TextOrMath{T}{M}}`,
  String.raw`\frac{\TextOrMath{T}{M}}{2}`,
  String.raw`\mathbf{\TextOrMath{T}{M}}`,
  String.raw`\blue{\TextOrMath{T}{M}}`,
  String.raw`\textcolor{red}{\TextOrMath{T}{M}}`,
  String.raw`\def\t{\text}\t{a\TextOrMath{T}{M}b}`,
  String.raw`\def\m#1{\text{#1}}\m{a\TextOrMath{T}{M}b}`,
  String.raw`\operatorname{\TextOrMath{T}{M}}`,
  String.raw`\text{\blue{\TextOrMath{T}{M}}}`,
  String.raw`\fbox{\TextOrMath{T}{M}}`,
  String.raw`\colorbox{yellow}{\TextOrMath{T}{M}}`,
  String.raw`\raisebox{2pt}{\TextOrMath{T}{M}}`,
  String.raw`\begin{matrix}\TextOrMath{T}{M}&a\end{matrix}`,
  String.raw`\message{hi}`,
  String.raw`\message{hi}x`,
  String.raw`\message hi`,
  String.raw`\message{a}{b}`,
  String.raw`\message{\unknown}x`,
  String.raw`\errmessage{oops}x`,
  String.raw`\show\alpha x`,
  String.raw`\show x`,
  String.raw`\show`,
  String.raw`\show\show x`,
  String.raw`\text{a\message{hi}b}`,
  "~",
  "x~y",
  "~^2",
  "x^~",
  String.raw`\sqrt{~}`,
  String.raw`\operatorname{~}`,
  String.raw`\text{a~b}`,
  String.raw`\text{a~ b}`,
  String.raw`\text{a~\textbf{b}}`,
  String.raw`\text{a\nobreakspace b}`,
  String.raw`\text{a\space b}`,
  "`",
  "'",
  "``",
  "''",
  "`x`",
  "x'",
  String.raw`\lq`,
  String.raw`\rq`,
  String.raw`x\rq`,
  String.raw`x\lq`,
  String.raw`\lq\rq`,
  "\\text{a'b}",
  "\\text{a`b}",
  String.raw`\text{a \lq b \rq c}`,
  String.raw`\text{\lq}`,
  String.raw`\text{\rq}`,
  String.raw`\text{a\lq b}`,
  String.raw`\text{a\rq b}`,
  String.raw`\text{\textbf{a'b}}`,
  String.raw`\aa`,
  String.raw`\AA`,
  String.raw`\aa x`,
  String.raw`\aa^2`,
  String.raw`\text{a \aa b}`,
  String.raw`\text{\aa}`,
  String.raw`\angln`,
  String.raw`\angln^2`,
  String.raw`\enskip`,
  String.raw`a\enskip b`,
  String.raw`\enskip^2`,
  String.raw`\text{a\enskip b}`,
  String.raw`\negmedspace`,
  String.raw`a\negmedspace b`,
  String.raw`\negmedspace^2`,
  String.raw`\text{a\negmedspace b}`,
  String.raw`\negthickspace`,
  String.raw`a\negthickspace b`,
  String.raw`\negthickspace^2`,
  String.raw`\text{a\negthickspace b}`,
  String.raw`\simcolon`,
  String.raw`a\simcolon b`,
  String.raw`\simcolon^2`,
  String.raw`\simcoloncolon`,
  String.raw`\approxcolon`,
  String.raw`\approxcoloncolon`,
  String.raw`\operatorname{a'b}`,
  "\\operatorname{a`b}",
  String.raw`\def\c{\blue{x}}\c`,
  String.raw`\edef\c{\blue{x}}\c`,
  String.raw`\text{a \blue b c}`,
];

const rawUnicodeAliasParityCases = [
  "ℬ", "ℰ", "ℱ", "ℋ", "ℐ", "ℒ", "ℳ", "ℛ", "ℭ", "ℌ", "ℨ",
  "≠", "∉", "≘", "≙", "≚", "≛", "≝", "≞", "≟", "⟂", "‼", "∌",
  "⌜", "⌝", "⌞", "⌟", "©", "®", "⋮", "∷", "∹", "≔", "≕", "⩴",
  "⟦", "⟧", "⦃", "⦄", "↤", "⦵",
  "ℬ^2", "≘^2", "‼^2",
  String.raw`\operatorname{ℬ}`,
  String.raw`\operatorname{ℬ}_1^2`,
  String.raw`\operatorname{≘}`,
  String.raw`\operatorname{∷}`,
  String.raw`\mathbf{ℬ}`,
  String.raw`\mathcal{ℬ}`,
  String.raw`\text{©}`,
  String.raw`\text{®}`,
  String.raw`\text{⋮}`,
  String.raw`\text{a⋮b}`,
  String.raw`\text{\vdots}`,
  String.raw`\text{a\vdots b}`,
  String.raw`\text{a\copyright b}`,
  String.raw`\text{\textregistered}`,
  "ℬ\u0301", "≠\u0301", "‼\u0301", "⋮\u0301",
  "\\text{ℬ\u0301}", "\\text{⋮\u0301}", "\\operatorname ℬ\u0301",
];

const colorShortcutParityCases = [
  ...colorShortcuts.map(([name]) => "\\" + name + "{x}"),
  ...colorShortcuts.map(([name]) => "\\" + name + " a"),
  ...colorShortcuts.map(([name]) => "\\text{a \\" + name + "{b} c}"),
  String.raw`\blue{x}^2`,
  String.raw`\blue\alpha`,
  String.raw`\def\red{red}\textcolor\red{x}`,
];

const macroCompletionParityCases = [
  String.raw`\colon`, String.raw`a\colon b`, String.raw`\displaystyle a\colon b`,
  String.raw`\scriptstyle a\colon b`, String.raw`\scriptscriptstyle a\colon b`,
  String.raw`\colon^2`, String.raw`\colon^2_3`, String.raw`\operatorname{a\colon b}`,
  String.raw`\operatorname{a\,b}`, String.raw`\operatorname{a~b}`, String.raw`\operatorname{a\;b}`,
  String.raw`\mathbf{a\colon b}`, String.raw`\colon x`,
  String.raw`\tmspace+{3mu}{.1667em}x`, String.raw`\tmspace-{3mu}{.1667em}x`,
  String.raw`a\tmspace+{3mu}{.1667em}b`, String.raw`\tmspace+{4mu}{.2222em}x`,
  String.raw`\tmspace-{4mu}{.2222em}x`, String.raw`\tmspace+{2mu}{.123em}x`,
  String.raw`\tmspace+{5mu}{.2777em}x`, String.raw`\tmspace-{5mu}{.277em}x`,
  String.raw`\scriptstyle\tmspace+{3mu}{.1667em}x`,
  String.raw`\textstyle\tmspace+{3mu}{.1667em}x`,
  String.raw`\scriptscriptstyle\tmspace+{3mu}{.1667em}x`,
  String.raw`\text{a\tmspace+{3mu}{.1667em}b}`,
  String.raw`\text{a\tmspace-{3mu}{.1667em}b}`,
  String.raw`\text{a\tmspace+{2mu}{.123em}b}`,
  String.raw`\text{a\tmspace-{4mu}{.2222em}b}`,
  String.raw`\tmspace+{3mu}{.1667em}^2`,
  String.raw`\text{\tmspace+{3mu}{.1667em}}`,
  String.raw`\def\t{\tmspace}\t+{3mu}{.1667em}x`,
  String.raw`\edef\t{\tmspace+{3mu}{.1667em}}\t x`,
  String.raw`\text{\def\t{\tmspace}\t+{3mu}{.1667em}x}`,
  String.raw`\overlinesegment{AB}`, String.raw`\underlinesegment{AB}`,
  String.raw`\overlinesegment AB`, String.raw`\overlinesegment A`,
  String.raw`\overlinesegment{a}^2`, String.raw`\overlinesegment{a}_1`,
  String.raw`\overlinesegment{\frac12}`, String.raw`\underlinesegment{a}^2`,
  String.raw`\underlinesegment{a}_1^2`, String.raw`\underlinesegment A`,
  String.raw`\operatorname{\overlinesegment{A}}`,
  String.raw`\mathbf{\overlinesegment{A}}`, String.raw`\underlinesegment{b}^2`,
  String.raw`\dots`, String.raw`\dotso`, String.raw`\dotsc`, String.raw`\cdots`,
  String.raw`\dotsb`, String.raw`\dotsm`, String.raw`\dotsi`, String.raw`\dotsx`,
  String.raw`\DOTSB`, String.raw`\DOTSI`, String.raw`\DOTSX`,
  String.raw`a\dots b`, String.raw`\dots,`, String.raw`\dots;`, String.raw`\dots)`,
  String.raw`\dots]`, String.raw`\dots.`, String.raw`\dots.5`, String.raw`\dots..`,
  String.raw`\dots. x`, String.raw`\dots.,`, String.raw`\dots+`, String.raw`\dots=`,
  String.raw`\dots-`, String.raw`\dots*`, String.raw`\dots:`, String.raw`\dots<`,
  String.raw`\dots>`, String.raw`\dots\sum`, String.raw`\dots\prod`,
  String.raw`\dots\coprod`, String.raw`\dots\bigcup`, String.raw`\dots\bigvee`,
  String.raw`\dots\bigwedge`, String.raw`\dots\bigsqcup`, String.raw`\dots\And`,
  String.raw`\dots\longrightarrow`, String.raw`\dots\Longrightarrow`,
  String.raw`\dots\longleftarrow`, String.raw`\dots\Longleftarrow`,
  String.raw`\dots\longleftrightarrow`, String.raw`\dots\Longleftrightarrow`,
  String.raw`\dots\mapsto`, String.raw`\dots\longmapsto`, String.raw`\dots\hookrightarrow`,
  String.raw`\dots\doteq`, String.raw`\dots\int`, String.raw`\dots\oint`,
  String.raw`\dots\iint`, String.raw`\dots\iiint`,
  String.raw`\dots\oiint`, String.raw`\dots\smallint`,
  String.raw`\dots\mathbin x`, String.raw`\dots\mathrel=`,
  String.raw`\dots\neq`, String.raw`\dots\ne`, String.raw`\dots\not=`,
  String.raw`\dots\notin`, String.raw`\dots\notni`, String.raw`\dots\not`,
  String.raw`\dots\notag`, String.raw`\dots\minuso`,
  String.raw`\dots\iff`, String.raw`\dots\implies`, String.raw`\dots\impliedby`,
  String.raw`\dots\limsup`, String.raw`\dots\liminf`, String.raw`\dots\argmax`,
  String.raw`\dots\argmin`, String.raw`\dots\injlim`, String.raw`\dots\projlim`,
  String.raw`\dots\varlimsup`, String.raw`\dots\varliminf`,
  String.raw`\dots\varinjlim`, String.raw`\dots\varprojlim`, String.raw`\dots\plim`,
  String.raw`\dots\vcentcolon`, String.raw`\dots\ordinarycolon`, String.raw`\dots\colon`,
  String.raw`\dots\dblcolon`, String.raw`\dots\coloneqq`, String.raw`\dots\ratio`,
  String.raw`\dots\mapsfrom`, String.raw`\dots\ulcorner`, String.raw`\dots\pi`,
  String.raw`\dots\alpha`, String.raw`\dots\cdots`, String.raw`\dots\ldots`,
  String.raw`\dots\dots`, String.raw`\dots\dotso`, String.raw`\dots\dotsc`,
  String.raw`\dots\dotsb`, String.raw`\dots\dotsx`, String.raw`\dots\DOTSB`,
  String.raw`\dots\DOTSI`, String.raw`\dots\DOTSX`, String.raw`\dots\message{x}+`,
  String.raw`\dots\show+`, String.raw`\dots\noexpand+`,
  String.raw`\dots\noexpand\not=`, String.raw`\dots\noexpand`,
  String.raw`\def\empty{}\dots\empty+`, String.raw`\dots\mathord+`,
  String.raw`\dots\mathpunct,`, String.raw`\dots\operatorname{sin}`,
  String.raw`\dots\times`, String.raw`\dots\div`, String.raw`\dots\pm`,
  String.raw`\dots\cdot`, String.raw`\dots\ast`, String.raw`\dots\star`,
  String.raw`\dots\bullet`, String.raw`\dots\times ×`, String.raw`\dots×`,
  String.raw`\dots−`, String.raw`\dots→`, String.raw`\dots≤`,
  String.raw`\cdots,`, String.raw`\cdots;`, String.raw`\cdots)`, String.raw`\cdots]`,
  String.raw`\cdots.`, String.raw`\cdots.5`, String.raw`\cdots..`, String.raw`\cdots. x`,
  String.raw`\cdots\}`, String.raw`\cdots\rbrack`, String.raw`\cdots\rangle`,
  String.raw`\cdots\rceil`, String.raw`\cdots\rfloor`, String.raw`\cdots\rgroup`,
  String.raw`\cdots\rmoustache`, String.raw`\cdots\rbrace`,
  String.raw`\cdots\bigr)`, String.raw`\cdots\biggr\rangle`, String.raw`\cdots\Bigr]`,
  String.raw`\cdots\Biggr\rangle`, String.raw`\left(\cdots\right)`,
  String.raw`\scriptstyle\cdots,`, String.raw`\scriptstyle\cdots.`,
  String.raw`\scriptscriptstyle\dots.`,
  String.raw`\text{\dots}`, String.raw`\text{a\dots b}`, String.raw`\text{a\dots, b}`,
  String.raw`\text{a\dots. b}`, String.raw`\text{a\dots; b}`,
  String.raw`\text{\dotso}`, String.raw`\text{\dotsc}`,
  String.raw`\text{\dotsx}`, String.raw`\text{\ldots}`,
  String.raw`\text{a\ldots b}`,
  String.raw`\dots\leftarrow`, String.raw`\dots\cong`, String.raw`\dots\text{...}`,
  String.raw`\relax`, String.raw`x\relax y`, String.raw`x\relax^2`, String.raw`\relax^2`,
  String.raw`x\relax_1^2`, String.raw`\relax\relax^2`, String.raw`\frac\relax12`,
  String.raw`\frac{\relax}12`, String.raw`\text{a\relax b}`, String.raw`\mathbf\relax`,
  String.raw`\color{red}\relax x`,
  String.raw`\text{a\,b}`, String.raw`\text{a\:b}`, String.raw`\text{a\;b}`,
  String.raw`\text{a\!b}`, String.raw`\text{a\>b}`, String.raw`\text{a\quad b}`,
  String.raw`\text{a\qquad b}`, String.raw`\text{a\enspace b}`,
  String.raw`\text{a\thinspace b}`, String.raw`\text{a\medspace b}`,
  String.raw`\text{a\thickspace b}`, String.raw`\text{a\negthinspace b}`,
  String.raw`\text{a\kern+.1667em b}`, String.raw`\text{a\kern{.1667em} b}`,
  String.raw`\text{a\kern+3mu b}`, String.raw`\text{a\mkern+3mu b}`,
  String.raw`\text{a\hskip+.1667em b}`, String.raw`\text{a\mskip+3mu b}`,
  String.raw`\text{a\hspace{.1667em} b}`, String.raw`\text{a\hspace*{.1667em} b}`,
  String.raw`\text{a\, b}`, String.raw`\text{a\! b}`, String.raw`\text{a\; b}`,
  String.raw`\text{a\kern+.1667em{} b}`, String.raw`\text{a\kern-.1667em b}`,
  String.raw`\text{a\kern+ .1667em b}`, String.raw`\text{a\kern+3mub}`,
];

const internalSymbolExpectations = [
  ["\\@gvertneqq", '<mo stretchy="false">\ue00d</mo>'],
  ["\\@lvertneqq", '<mo stretchy="false">\ue00c</mo>'],
  ["\\@ngeqq", '<mo stretchy="false">\ue00e</mo>'],
  ["\\@ngeqslant", '<mo stretchy="false">\ue00f</mo>'],
  ["\\@nleqq", '<mo stretchy="false">\ue011</mo>'],
  ["\\@nleqslant", '<mo stretchy="false">\ue010</mo>'],
  ["\\@not", '<mo stretchy="false">\ue020</mo>'],
  ["\\@nshortmid", '<mo stretchy="false">\ue006</mo>'],
  ["\\@nshortparallel", '<mo stretchy="false">\ue007</mo>'],
  ["\\@nsubseteqq", '<mo stretchy="false">\ue016</mo>'],
  ["\\@nsupseteqq", '<mo stretchy="false">\ue018</mo>'],
  ["\\@varsubsetneq", '<mo stretchy="false">\ue01a</mo>'],
  ["\\@varsubsetneqq", '<mo stretchy="false">\ue017</mo>'],
  ["\\@varsupsetneq", '<mo stretchy="false">\ue01b</mo>'],
  ["\\@varsupsetneqq", '<mo stretchy="false">\ue019</mo>'],
  ["\\@imath", '<mi>\ue131</mi>'],
  ["\\@jmath", '<mi>\ue237</mi>'],
  ["\\@ulcorner", '<mo stretchy="false">┌</mo>'],
  ["\\@urcorner", '<mo stretchy="false">┐</mo>'],
  ["\\@llcorner", '<mo stretchy="false">└</mo>'],
  ["\\@lrcorner", '<mo stretchy="false">┘</mo>'],
];
for (const [source, body] of internalSymbolExpectations) expectMath(source, body);
expectMath(String.raw`\@nleqq^2`,
  '<msup><mo stretchy="false">\ue011</mo><mn>2</mn></msup>');
expectMath(String.raw`\mathbf{\@imath}`, '<mrow><mi mathvariant="bold">\ue131</mi></mrow>');
expectMath(String.raw`\boldsymbol{\@ulcorner}`, '<mi stretchy="false">┌</mi>');

expectMath(String.raw`\html@mathml{a}{b}`, "<mi>b</mi>");
expectMath(String.raw`\html@mathml{\frac12}{\sqrt2}`, "<msqrt><mn>2</mn></msqrt>");
expectMath(String.raw`\html@mathml{a}{b}^2`, "<msup><mi>b</mi><mn>2</mn></msup>");
expectMath(String.raw`\html@mathml{x}{\text{}}`, "<mrow></mrow>");
expectMath(String.raw`\text{\html@mathml{a}{b}}`, "<mtext>b</mtext>");
expectMath(String.raw`\text{a \html@mathml{x}{\textbf{b} c} d}`,
  '<mrow><mtext>a&#160;</mtext><mrow><mtext mathvariant="bold">b</mtext>' +
  '<mtext>&#160;c</mtext></mrow><mtext>&#160;d</mtext></mrow>');
expectMath(String.raw`\html@mathml{x}{\text{a\\b}}`,
  '<mrow><mtext>a</mtext><mspace linebreak="newline"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\html@mathml{a}{\operatorname{.}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\html@mathml{a}{\operatorname@{x}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\html@mathml{a}{\sin}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\html@mathml{a}{\operatorname{.}2}`,
  '<mrow><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn></mrow>');
expectMath(String.raw`\html@mathml{a}{a+b}`,
  "<mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow>");
expectMath(String.raw`\let\z=\relax 1\html@mathml{x}{\operatorname{.}}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\let\z=\relax 1\html@mathml{x}{\sin}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\let\z=\relax 1\html@mathml{x}{a+b}2`,
  '<mn>1</mn><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mn>2</mn>');
expectMath(String.raw`\let\z=\relax 1{\operatorname{.}}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\let\z=\relax 1{\sin}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\let\z=\relax 1{\html@mathml{x}{\operatorname{.}}}2`,
  '<mn>1</mn><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn>');
expectMath(String.raw`\hat{\html@mathml{x}{\operatorname{.}}}`,
  '<mover accent="true"><mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '.</mi><mo lspace="0" rspace="0.166667em">\u2061</mo>' +
  '<mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\sqrt{\html@mathml{x}{\operatorname{.}}}`,
  '<msqrt><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></msqrt>');
expectMath(String.raw`\frac{\html@mathml{x}{\operatorname{.}}}{2}`,
  '<mfrac><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mrow><mn>2</mn></mrow></mfrac>');
expectMath(String.raw`\operatorname{\html@mathml{x}{\operatorname{.}}}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\html@mathml{x}{\operatorname{.}}^2`,
  '<msup><mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn></msup>');
expectMath(String.raw`\let\z=\relax 1\html@mathml{x}{\operatorname{.}^2}2`,
  '<mn>1</mn><msup style="margin-inline:0.166667em"><mrow>' +
  '<mi mathvariant="normal">.</mi><mo lspace="0" rspace="0">\u2061</mo></mrow>' +
  '<mn>2</mn></msup><mn>2</mn>');
expectMath(String.raw`\text{a $\html@mathml{x}{\operatorname{.}}$ b}`,
  '<mrow><mtext>a&#160;</mtext><mstyle scriptlevel="0" displaystyle="false">' +
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mstyle>' +
  '<mtext>&#160;b</mtext></mrow>');

expectMath(String.raw`\@binrel{x}{y}`, "<mi>y</mi>");
expectMath(String.raw`\@binrel{=}{y}`, "<mo>y</mo>");
expectMath(String.raw`\@binrel{+}{y}`, '<mo lspace="0.22em" rspace="0.22em">y</mo>');
expectMath(String.raw`\@binrel{\le^2}{y}`, "<mi>y</mi>");
expectMath(String.raw`\@binrel{={}}{y}`, "<mo>y</mo>");
expectMath(String.raw`\@binrel{=}{\relax}`, "<mo></mo>");
expectMath(String.raw`\@binrel{=}{\text{}}`, "<mo><mrow></mrow></mo>");
expectMath(String.raw`\@binrel{\@nleqq}{y}`, "<mo>y</mo>");

expectMath(String.raw`\operatorname@{x}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname@ x^2`,
  '<msup style="margin-inline:0.166667em"><mrow><mi mathvariant="normal">x</mi>' +
  '<mo lspace="0" rspace="0">\u2061</mo></mrow><mn>2</mn></msup>');
expectMath(String.raw`\operatorname@\alpha`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">α</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\operatorname@{x}\limits_1^2`,
  '<msubsup style="margin-inline:0.166667em"><mrow><mi mathvariant="normal">x</mi>' +
  '<mo lspace="0" rspace="0">\u2061</mo></mrow><mn>1</mn><mn>2</mn></msubsup>');

expectMath(String.raw`\text{a\\b}`,
  '<mrow><mtext>a</mtext><mspace linebreak="newline"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\\[1em]b}`,
  '<mrow><mtext>a</mtext><mspace linebreak="newline" height="1em"></mspace>' +
  "<mtext>b</mtext></mrow>");
expectMath(String.raw`\text{a\newline b}`,
  '<mrow><mtext>a</mtext><mspace linebreak="newline"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\\[1em]`, '<mspace linebreak="newline" height="1em"></mspace>');
expectMath(String.raw`a\\[1.5pt]b`,
  '<mi>a</mi><mspace linebreak="newline" height="0.15em"></mspace><mi>b</mi>');

expectMath(String.raw`\fbox{}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mrow></mrow></mstyle></menclose>");
expectMath(String.raw`\fbox\relax`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mrow></mrow></mstyle></menclose>");
expectMath(String.raw`\phantom{}`, '<mphantom aria-hidden="true"></mphantom>');
expectMath(String.raw`\phantom\relax`, '<mphantom aria-hidden="true"></mphantom>');
expectMath(String.raw`\boldsymbol{}`, "<mi><mrow></mrow></mi>");
expectMath(String.raw`\text\relax`, "<mrow></mrow>");
expectError(String.raw`\sqrt\relax`, "Got group of unknown type: 'internal'", 5);
expectError(String.raw`\mathord\relax`, "Got group of unknown type: 'internal'", 8);
expectError(String.raw`\mathop\relax`, "Got group of unknown type: 'internal'", 7);
expectError(String.raw`x^\relax`, "Expected group after '^'", 2);
expectError(String.raw`x_\relax`, "Expected group after '_'", 2);
expectError(String.raw`\text{a\\[]b}`, "Invalid size: ''", 10);
expectError(String.raw`\text{a\\[1em}`, "Expected ] after a line break size", 14);
expectError(String.raw`\\[1zz]`, "Invalid unit: 'zz'", 3);

expectMath(String.raw`\text{}`, "<mtext></mtext>");
expectMath(String.raw`\text{{}}`, "<mtext></mtext>");
expectMath(String.raw`\text{\relax}`, "<mtext></mtext>");
expectMath(String.raw`\sqrt{\text{}}`, "<msqrt><mrow><mrow></mrow></mrow></msqrt>");
expectMath(String.raw`\frac{\text{}}{2}`,
  "<mfrac><mrow><mrow></mrow></mrow><mrow><mn>2</mn></mrow></mfrac>");
expectMath(String.raw`\boxed{\text{}}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true">' +
  "<mrow><mrow></mrow></mrow></mstyle></menclose>");
expectMath(String.raw`\textcolor{red}{\text{{}}}`,
  '<mstyle mathcolor="red"><mrow><mrow></mrow></mrow></mstyle>');
expectMath(String.raw`\mathbin{\text{}}`,
  '<mo lspace="0.22em" rspace="0.22em"><mrow></mrow></mo>');
expectMath(String.raw`\widehat{\text{}}`,
  '<mover accent="true"><mrow><mrow></mrow></mrow>' +
  '<mo stretchy="true">^</mo></mover>');
expectMath(String.raw`\overset{\text{}}{x}`,
  "<mi><mover><mo><mi>x</mi></mo><mrow><mrow></mrow></mrow></mover></mi>");
expectMath(String.raw`\left(\text{}\right)`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" ' +
  'lspace="0" rspace="0">(</mo><mrow></mrow>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" ' +
  'lspace="0" rspace="0">)</mo></mrow>');

expectMath(String.raw`\sqrt{\operatorname@{x}}`,
  '<msqrt><mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></msqrt>');
expectMath(String.raw`\frac{\operatorname{x}}{y}`,
  '<mfrac><mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mrow><mi>y</mi></mrow></mfrac>');
expectMath(String.raw`\overline{\sin}`,
  '<mover accent="true"><mi mathvariant="normal" ' +
  'style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>' +
  '<mo stretchy="true">‾</mo></mover>');
expectMath(String.raw`\hat{\operatorname@ x}`,
  '<mover accent="true"><mi mathvariant="normal" ' +
  'style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>' +
  '<mo stretchy="false">^</mo></mover>');
expectMath(String.raw`{\operatorname@ x}^2`,
  '<msup><mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mn>2</mn></msup>');
expectMath(String.raw`\overbrace{\operatorname@{x}}`,
  '<mover accent="true"><mi mathvariant="normal" ' +
  'style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>' +
  '<mo stretchy="true">⏞</mo></mover>');

expectMath(String.raw`\def[a]{x}`, "");
expectMath(String.raw`\def1{a}1`, "<mi>a</mi>");
expectMath(String.raw`\def a{x}a`, "<mi>x</mi>");
expectMath(String.raw`\def1{a}12`, "<mi>a</mi><mn>2</mn>");
expectMath(String.raw`\def a{b}\text{a}`, "<mtext>b</mtext>");
expectMath(String.raw`\let[a]{x}`,
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow>');
expectMath(String.raw`\let[a]{x}[`,
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow><mi>a</mi>');
expectMath(String.raw`\let1=a1`, "<mi>a</mi>");
expectMath(String.raw`\let\x`, "");
expectMath(String.raw`\futurelet\x`, "");
expectMath(String.raw`\futurelet\x y`, "<mi>y</mi>");
expectMath(String.raw`\futurelet[a]{x}`,
  '<mi>a</mi><mo stretchy="false" lspace="0" rspace="0">]</mo>' +
  "<mrow><mi>x</mi></mrow>");
expectMath(String.raw`\newcommand\x y\x`, "<mi>y</mi>");
expectMath(String.raw`\newcommand{\x}y\x`, "<mi>y</mi>");
expectMath(String.raw`\newcommand\x1`, "");
expectMath(String.raw`\renewcommand{a}{x}a`, "<mi>x</mi>");
expectMath(String.raw`\renewcommand1{x}1`, "<mi>x</mi>");
expectMath(String.raw`\providecommand{a}{x}a`, "<mi>a</mi>");
expectMath(String.raw`\renewcommand*{x}*`, "<mi>x</mi>");
expectMath(String.raw`\providecommand*{x}*`, "<mo>∗</mo>");

expectMath(String.raw`\mathchoice[a]{x}`, "<mi>a</mi>");
expectMath(String.raw`\mathchoice{a}{b}{c}{d}^2`,
  "<msup><mi>b</mi><mn>2</mn></msup>");
expectMath(String.raw`\mathchoice{ab}{cd}{ef}{gh}^2`,
  "<msup><mrow><mi>c</mi><mi>d</mi></mrow><mn>2</mn></msup>");
expectMath(String.raw`\mathchoice\frac12{x}{y}{z}`, "<mi>x</mi>");
expectMath(String.raw`\mathchoice\relax {a}{b}{c}{d}`,
  "<mi>a</mi><mrow><mi>d</mi></mrow>");
expectMath(String.raw`\mathchoice{a}{b}{c}{d}`, "<mi>a</mi>", { displayMode: true });
expectMath("\\mathchoice%c\n{a}{b}{c}{d}", "<mi>b</mi>");
expectMath("\\mathchoice{a}%c\n{b}{c}{d}", "<mi>b</mi>");
expectError(String.raw`\mathchoice{a} {b}{c}{d}`,
  "Expected a group for \\mathchoice", 14);
expectError(String.raw`\mathchoice {a} {b} {c} {d}`,
  "Expected a group for \\mathchoice", 15);
expectError(String.raw`\mathchoice\sqrt2{x}{y}{z}`,
  "Expected a group for \\mathchoice", 11);
expectError(String.raw`\mathchoice{a}{b}{c}`,
  "Expected a group for \\mathchoice", 20);
expectError(String.raw`\mathchoice\relax{a}{b}{c}`,
  "Got group of unknown type: 'internal'", 11, { displayMode: true });
expectError(String.raw`\mathchoice{a}\relax{b}{c}`,
  "Got group of unknown type: 'internal'", 14);
expectError("\\def${x}", "Expected a control word for \\def", 4);
expectError(String.raw`\def&{x}`, "Expected a control word for \\def", 4);
expectError(String.raw`\newcommand{a}{x}`, "Already defined a", 12);
expectError(String.raw`\newcommand{a y}{x}`, "Expected one macro name", 13);
expectError(String.raw`\renewcommand\x{y}`, "Undefined \\x", 13);

expectMath("x²", "<msup><mi>x</mi><mn>2</mn></msup>");
expectMath("x₁₂", "<msub><mi>x</mi><mn>12</mn></msub>");
expectMath("x²_1", "<msubsup><mi>x</mi><mn>1</mn><mn>2</mn></msubsup>");
expectMath("x^2₃", "<msubsup><mi>x</mi><mn>3</mn><mn>2</mn></msubsup>");
expectMath("x⁺⁻", '<msup><mi>x</mi><mrow><mo>+</mo><mo>−</mo></mrow></msup>');
expectMath("xᵦᵧ", "<msub><mi>x</mi><mrow><mi>β</mi><mi>γ</mi></mrow></msub>");
expectMath("x⁽⁾",
  '<msup><mi>x</mi><mrow><mo stretchy="false" lspace="0" rspace="0">(</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo></mrow></msup>');
expectMath(String.raw`\mathbf{x²}`,
  '<mrow><msup><mi mathvariant="bold">x</mi>' +
  '<mn mathvariant="bold">2</mn></msup></mrow>');
expectMath("x^3 ²", "<msup><mi>x</mi><mn>2</mn></msup>");
expectMath("²²", "<msup><mtext>²</mtext><mn>2</mn></msup>");
expectMath(String.raw`\operatorname{x²}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">' +
  '<msup><mi mathvariant="normal">x</mi><mn>2</mn></msup></mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');

expectMath(String.raw`\text{--}`, "<mtext>–</mtext>");
expectMath(String.raw`\text{---}`, "<mtext>—</mtext>");
expectMath(String.raw`\text{----}`, "<mtext>—-</mtext>");
expectMath("\\text{``}", "<mtext>“</mtext>");
expectMath(String.raw`\text{''}`, "<mtext>”</mtext>");
expectMath("\\text{``a''}", "<mtext>“a”</mtext>");
expectMath(String.raw`\textbf{--}`, '<mtext mathvariant="bold">–</mtext>');
expectMath(String.raw`\texttt{--}`, '<mtext mathvariant="monospace">--</mtext>');
expectMath("\\texttt{``}", '<mtext mathvariant="monospace">``</mtext>');
expectMath(String.raw`\texttt{''}`, "<mtext mathvariant=\"monospace\">''</mtext>");
expectMath(String.raw`\texttt{---}`, '<mtext mathvariant="monospace">---</mtext>');
expectMath(String.raw`\text{a-{--}b}`, "<mtext>a-–b</mtext>");
expectMath(String.raw`\text{a{-}{-}b}`, "<mtext>a--b</mtext>");
expectMath(String.raw`\def\d{-}\text{a\d\d b}`, "<mtext>a–b</mtext>");
expectMath(String.raw`\text{\@char{45}\@char{45}}`, "<mtext>–</mtext>");
expectMath("\\text{a-%c\n-b}", "<mtext>a–b</mtext>");
expectMath("\\text{a-%c\n  -b}", "<mtext>a-&#160;-b</mtext>");

expectMath(String.raw`\text{a\verb|b c|d}`,
  '<mrow><mtext>a</mtext><mtext mathvariant="monospace">b\u00a0c</mtext>' +
  "<mtext>d</mtext></mrow>");
expectMath(String.raw`\text{\verb+x+y+}`,
  '<mrow><mtext mathvariant="monospace">x</mtext><mtext>y+</mtext></mrow>');
expectMath(String.raw`\text{a\verb*|b c|d}`,
  '<mrow><mtext>a</mtext><mtext mathvariant="monospace">b\u2423c</mtext>' +
  "<mtext>d</mtext></mrow>");
expectMath(String.raw`\text{\verb||d}`,
  '<mrow><mtext mathvariant="monospace"></mtext><mtext>d</mtext></mrow>');
expectMath(String.raw`\text{\verb|a|}`, '<mtext mathvariant="monospace">a</mtext>');
expectMath(String.raw`\textbf{a\verb|b c|d}`,
  '<mrow><mtext mathvariant="bold">a</mtext>' +
  '<mtext mathvariant="monospace">b\u00a0c</mtext>' +
  '<mtext mathvariant="bold">d</mtext></mrow>');
expectMath(String.raw`\text{a{b\verb|c|d}e}`,
  '<mrow><mtext>a</mtext><mrow><mtext>b</mtext>' +
  '<mtext mathvariant="monospace">c</mtext><mtext>d</mtext></mrow>' +
  "<mtext>e</mtext></mrow>");
expectMath(String.raw`\def\a{x}\text{\a\verb|b c|d}`,
  '<mrow><mtext>x</mtext><mtext mathvariant="monospace">b\u00a0c</mtext>' +
  "<mtext>d</mtext></mrow>");
expectError("x²^2", "Double superscript", 2);
expectError("x₂_2", "Double subscript", 2);
expectError(String.raw`\text{\verb}`,
  "\\verb ended by end of line instead of matching delimiter", 6);
expectError(String.raw`\text{a\verb|b`,
  "\\verb ended by end of line instead of matching delimiter", 7);

expectMath(String.raw`\!`, "<mtext>\u2009\u2063</mtext>");
expectMath(String.raw`\:`, "<mtext>\u2005</mtext>");
expectMath(String.raw`\;`, "<mtext>\u2005\u200a</mtext>");
expectMath(String.raw`\>`, "<mtext>\u2005</mtext>");
expectMath(String.raw`\thinspace`, "<mtext>\u2009</mtext>");
expectMath(String.raw`\medspace`, "<mtext>\u2005</mtext>");
expectMath(String.raw`\thickspace`, "<mtext>\u2005\u200a</mtext>");
expectMath(String.raw`\negthinspace`, "<mtext>\u2009\u2063</mtext>");
expectMath(String.raw`\quad`, '<mspace width="1em"></mspace>');
expectMath(String.raw`\qquad`, '<mspace width="2em"></mspace>');
expectMath(String.raw`\!^2`,
  "<mtext>\u2009\u2063</mtext><msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\>^2`, "<msup><mtext>\u2005</mtext><mn>2</mn></msup>");
expectMath(String.raw`x\quad^2`,
  '<mi>x</mi><mspace width="1em"></mspace><msup><mrow></mrow><mn>2</mn></msup>');
expectMath(String.raw`\scriptstyle \thinspace`,
  '<mstyle scriptlevel="1" displaystyle="false"><mspace width="0.1952em"></mspace></mstyle>');
expectMath(String.raw`\scriptstyle \negmedspace`,
  '<mstyle scriptlevel="1" displaystyle="false"><mspace width="-0.2602em"></mspace></mstyle>');
expectMath(String.raw`\scriptstyle \negthickspace`,
  '<mstyle scriptlevel="1" displaystyle="false"><mspace width="-0.3253em"></mspace></mstyle>');
expectMath(String.raw`\@hspace{1pt}`, '<mspace width="0.1em"></mspace>');
expectMath(String.raw`\@hspacer{1pt}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" ' +
  'height="0em"></mspace></mpadded><mspace width="0.1em"></mspace>');
expectMath(String.raw`\@hspace{1pt}^2`,
  '<mspace width="0.1em"></mspace><msup><mrow></mrow><mn>2</mn></msup>');
expectMath(String.raw`\@hspacer{1mu}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" ' +
  'height="0em"></mspace></mpadded><mtext>\u200a</mtext>');
expectMath(String.raw`\@hspace{1 em}`, '<mspace width="1em"></mspace>');
expectMath(String.raw`\@hspacer{-1pt}`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" ' +
  'height="0em"></mspace></mpadded><mspace width="-0.1em"></mspace>');
expectMath(String.raw`\text{a\@hspace{1pt}b}`,
  '<mrow><mtext>a</mtext><mspace width="0.1em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\@hspacer{1pt}b}`,
  '<mrow><mtext>a</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="0em"></mspace></mpadded>' +
  '<mspace width="0.1em"></mspace><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\!b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009\u2063</mtext><mtext>b</mtext></mrow>');
expectMath(String.raw`\operatorname{a\!b}`,
  OPERATOR_MI + "a\u2009\u2063b</mi>" + OPERATOR_CALL);
expectError(String.raw`\@hspace`, "Incomplete macro or argument", 8);
expectError(String.raw`\@hspace{1zz}`, 'Invalid length unit "zz"', 9);
expectError(String.raw`\@hspace*{1em}`, "Expected a length with a unit", 8);
expectError(String.raw`\@hspacer`, "Incomplete macro or argument", 9);
expectError(String.raw`\@hspacer{1zz}`, 'Invalid length unit "zz"', 10);

expectMath(String.raw`\tag@literal{1}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mtext>1</mtext></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\tag@paren{1}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mtext>(1)</mtext></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\tag@literal{}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mrow></mrow></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\tag@paren{}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mrow><mtext>(</mtext><mrow></mrow><mtext>)</mtext></mrow></mtd></mtr></mtable>",
  { displayMode: true });
expectMath(String.raw`\tag@literal{a b}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mtext>a&#160;b</mtext></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\tag@literal{\textbf{x}}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  '<mtd><mtext mathvariant="bold">x</mtext></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`\tag@paren{\textbf{a}\text{b}}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  '<mtd><mrow><mtext>(</mtext><mrow><mtext mathvariant="bold">a</mtext>' +
  "<mtext>b</mtext></mrow><mtext>)</mtext></mrow></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`\tag@literal{1}^2`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><msup><mrow></mrow>' +
  '<mn>2</mn></msup></mtd><mtd width="50%"></mtd><mtd><mtext>1</mtext></mtd></mtr></mtable>',
  { displayMode: true });
expectMath(String.raw`\tag@literal{a\text{b}c}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd></mtd><mtd width="50%"></mtd>' +
  "<mtd><mtext>abc</mtext></mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`x\tag{}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mrow><mtext>(</mtext><mrow></mrow><mtext>)</mtext></mrow>' +
  "</mtd></mtr></mtable>", { displayMode: true });
expectMath(String.raw`x\tag*{}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mrow></mrow></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag{\text{a}}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mtext>(a)</mtext></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag*{\relax}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mrow></mrow></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`x\tag{\textbf{a}\text{b}}`,
  '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd><mi>x</mi></mtd>' +
  '<mtd width="50%"></mtd><mtd><mrow><mtext>(</mtext><mrow><mtext mathvariant="bold">a</mtext>' +
  "<mtext>b</mtext></mrow><mtext>)</mtext></mrow></mtd></mtr></mtable>", { displayMode: true });
expectError(String.raw`\tag@literal{1}`, "\\tag works only in display equations", 0);
expectError(String.raw`\tag@paren{1}`, "\\tag works only in display equations", 0);
expectError(String.raw`\tag@literal`, "Expected a text group", 12, { displayMode: true });
expectError(String.raw`\tag@literal{x}\tag@literal{y}`, "Multiple \\tag", 15, { displayMode: true });

expectMath(String.raw`\def\a{x}\left(\def\a{y}\a\right)\a`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">(</mo><mi>y</mi><mo fence="true" stretchy="true" symmetric="true" ' +
  'form="postfix" lspace="0" rspace="0">)</mo></mrow><mi>y</mi>');
expectMath(String.raw`\left(\def\a{x}\a\right)\a`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">(</mo><mi>x</mi><mo fence="true" stretchy="true" symmetric="true" ' +
  'form="postfix" lspace="0" rspace="0">)</mo></mrow><mi>x</mi>');
expectMath(String.raw`\def\a{x}\left({\def\a{y}\a}\right)\a`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">(</mo><mrow><mi>y</mi></mrow><mo fence="true" stretchy="true" ' +
  'symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow><mi>x</mi>');
expectMath(String.raw`\def\a{x}\left(\def\a{y}\right)\a`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">(</mo><mo fence="true" stretchy="true" symmetric="true" form="postfix" ' +
  'lspace="0" rspace="0">)</mo></mrow><mi>y</mi>');

expectMath(String.raw`\begin{cases}a&b&c\end{cases}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">{</mo><mtable scriptlevel="0" displaystyle="false">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left"><mi>b</mi></mtd>' +
  '<mtd style="text-align:left"><mi>c</mi></mtd></mtr></mtable></mrow>');
expectMath(String.raw`\begin{dcases}a&b&c&d\end{dcases}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">{</mo><mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left"><mi>b</mi></mtd>' +
  '<mtd style="text-align:left"><mi>c</mi></mtd>' +
  '<mtd style="text-align:left"><mi>d</mi></mtd></mtr></mtable></mrow>');
expectMath(String.raw`\begin{subarray}c a\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">' +
  '<mtr><mtd style="text-align:center;text-align:-webkit-center"><mi>a</mi></mtd></mtr></mtable>');
expectMath(String.raw`\begin{subarray}l a\\b\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">' +
  '<mtr><mtd style="text-align:left"><mi>a</mi></mtd></mtr>' +
  '<mtr><mtd style="text-align:left"><mi>b</mi></mtd></mtr></mtable>');
expectMath(String.raw`\begin{subarray}c\end{subarray}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em"></mtable>');
expectError(String.raw`\begin{subarray} x\end{subarray}`,
  "Unknown column alignment: x", 17);

expectMath(String.raw`\dddot{x}`,
  '<mrow><mi><mover><mo><mi>x</mi></mo><mrow><mpadded voffset="-0.1ex">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle mathsize="1em">' +
  "<mtext>...</mtext></mstyle></mstyle></mpadded></mrow></mover></mi></mrow>");
expectMath(String.raw`\ddddot{x}`,
  '<mrow><mi><mover><mo><mi>x</mi></mo><mrow><mpadded voffset="-0.1ex">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle mathsize="1em">' +
  "<mtext>....</mtext></mstyle></mstyle></mpadded></mrow></mover></mi></mrow>");
expectMath(String.raw`\not{x}`, "<mi>x\u0338</mi>");
expectMath(String.raw`\not{=}`, "<mo>=\u0338</mo>");
expectMath(String.raw`\not{12}`, "<mn>1\u03382</mn>");
expectMath(String.raw`\not^2`,
  '<msup><mi mathvariant="normal">\u0338</mi><mn>2</mn></msup>');
expectMath(String.raw`\not\not^2`,
  '<mi mathvariant="normal">\u0338</mi><msup><mi mathvariant="normal">\u0338</mi>' +
  "<mn>2</mn></msup>");
expectMath(String.raw`\not{\mathbf{x}}`, '<mi mathvariant="bold">x\u0338</mi>');
expectMath(String.raw`\phantom{a b}`,
  '<mphantom aria-hidden="true"><mi>a</mi><mi>b</mi></mphantom>');
expectMath(String.raw`\vphantom{a b}`,
  '<mpadded width="0"><mphantom aria-hidden="true"><mi>a</mi><mi>b</mi></mphantom></mpadded>');
expectMath(String.raw`\hphantom{ab}`,
  '<mpadded height="0" depth="0"><mphantom aria-hidden="true"><mi>a</mi>' +
  "<mi>b</mi></mphantom></mpadded>");
expectMath(String.raw`\pmod{a b}`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo>' +
  '<mrow><mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow><mspace width="0.3333em"></mspace>' +
  '<mi>a</mi><mi>b</mi><mo stretchy="false" lspace="0" rspace="0">)</mo>');
expectMath(String.raw`\pod{a b}`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo>' +
  '<mi>a</mi><mi>b</mi><mo stretchy="false" lspace="0" rspace="0">)</mo>');
expectMath(String.raw`\pod{}`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo>');
expectMath(String.raw`\mod{a b}`,
  '<mspace></mspace><mspace width="0.6667em"></mspace><mrow>' +
  '<mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow><mtext>\u2009</mtext><mtext>\u2009</mtext>' +
  '<mi>a</mi><mi>b</mi>');
expectMath(String.raw`\iff^2`,
  '<mtext>\u2005\u200a</mtext><mo>⟺</mo><mtext>\u2005\u200a</mtext>' +
  "<msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\implies_1^2`,
  '<mtext>\u2005\u200a</mtext><mo>⟹</mo><mtext>\u2005\u200a</mtext>' +
  "<msubsup><mrow></mrow><mn>1</mn><mn>2</mn></msubsup>");
expectMath(String.raw`\oiint^2`,
  '<msup><mo form="prefix" largeop="true" movablelimits="false">∯</mo>' +
  "<mn>2</mn></msup>", { displayMode: true });
expectMath("∫^2",
  '<msup><mo form="prefix" largeop="true" movablelimits="false">∫</mo>' +
  "<mn>2</mn></msup>", { displayMode: true });
expectMath(String.raw`\notag^2`, "<msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\html@mathml{a}{}^2`, "<msup><mrow></mrow><mn>2</mn></msup>");
expectMath(String.raw`\#`, '<mi mathvariant="normal">#</mi>');
expectMath(String.raw`\Vert^2`,
  '<msup><mi mathvariant="normal">∥</mi><mn>2</mn></msup>');
expectMath(String.raw`\vert`, '<mi mathvariant="normal">∣</mi>');
expectMath(String.raw`\backslash`, '<mi mathvariant="normal">\\</mi>');
expectMath(String.raw`\text{\ordinarycolon}`, "<mtext>:</mtext>");
expectMath(String.raw`\text{a\nonumber b}`, "<mtext>ab</mtext>");
expectMath(String.raw`\begin{gathered}a&b\\c&d\end{gathered}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd><mi>a</mi></mtd>' +
  "<mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd>" +
  "</mtr></mtable>");
expectMath(String.raw`\begin{gathered}\end{gathered}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd></mtd></mtr></mtable>');

expectMath(String.raw`\pod\frac12`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo><mfrac>' +
  '<mo stretchy="false" lspace="0" rspace="0">)</mo><mn>1</mn></mfrac><mn>2</mn>');
expectMath(String.raw`\pmod\text{ab}`,
  '<mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false" lspace="0" rspace="0">(</mo><mrow>' +
  '<mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow><mspace width="0.3333em"></mspace>' +
  '<mtext>)</mtext><mrow><mi>a</mi><mi>b</mi></mrow>');
expectMath(String.raw`\Set{^2}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">{</mo>' +
  '<mtext>\u2005</mtext><msup><mrow></mrow><mn>2</mn></msup><mtext>\u2005</mtext>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\set{^2}`,
  '<mo stretchy="false" lspace="0" rspace="0">{</mo>' +
  '<mtext style="width:0.166667em">\u2009</mtext><msup><mrow></mrow><mn>2</mn></msup>' +
  '<mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo>');
expectError(String.raw`\Set^2`, "Expected a math argument", 4);
expectError(String.raw`\set^2`, "Expected a math argument", 4);
expectError(String.raw`\Set\sqrt{x}`, "Expected a math argument", 4);

expectMath(String.raw`\frac\displaystyle{b}`,
  '<mfrac><mstyle scriptlevel="0" displaystyle="true"></mstyle>' +
  "<mrow><mi>b</mi></mrow></mfrac>");
expectMath(String.raw`\frac\tiny{b}`,
  '<mfrac><mstyle mathsize="0.5em"></mstyle><mrow><mi>b</mi></mrow></mfrac>');
expectMath(String.raw`\hat\tiny`,
  '<mover accent="true"><mstyle mathsize="0.5em"></mstyle>' +
  '<mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\mathbf\displaystyle`,
  '<mstyle scriptlevel="0" displaystyle="true"></mstyle>');
expectMath(String.raw`\text\displaystyle`,
  '<mstyle scriptlevel="0" displaystyle="true"></mstyle>');
expectMath(String.raw`\text\rm`, "<mrow></mrow>");
expectMath(String.raw`\text\tiny`, '<mstyle mathsize="0.5em"></mstyle>');
expectMath(String.raw`\text\Huge`, '<mstyle mathsize="2.488em"></mstyle>');
expectMath(String.raw`\text\enskip`, '<mspace width="0.5em"></mspace>');
expectMath(String.raw`\text\negmedspace`, "<mtext>\u205f\u2063</mtext>");
expectMath(String.raw`\text\negthickspace`, '<mspace width="-0.277em"></mspace>');
expectMath(String.raw`\text\,`, "<mtext>\u2009</mtext>");
expectMath(String.raw`\text\vdots`,
  '<mrow><mtext>⋮</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>');
expectMath(String.raw`\textbf\tiny`, '<mstyle mathsize="0.5em"></mstyle>');
expectMath(String.raw`\fbox\tiny`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="false">' +
  '<mstyle mathsize="0.5em"></mstyle></mstyle></menclose>');
expectMath(String.raw`\text{a\boxed{x}b}`,
  '<mrow><mtext>a</mtext><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle scriptlevel="0" ' +
  'displaystyle="true"><mi>x</mi></mstyle></mstyle></menclose><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\textbf\,b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>b</mtext></mrow>');
expectMath(String.raw`\tiny\:`,
  '<mstyle mathsize="0.5em"><mspace width="0.3271em"></mspace></mstyle>');
expectMath(String.raw`x^{\:}`,
  '<msup><mi>x</mi><mrow><mtext>\u2005</mtext></mrow></msup>');
expectMath(String.raw`\Set\substack`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" ' +
  'lspace="0" rspace="0">{</mo><mtext>\u2005</mtext><mtable scriptlevel="1" ' +
  'displaystyle="false" style="border-spacing:0 0.1em"><mtr><mtd style="padding:0;' +
  'height:0.7em"><mspace width="0.2602em"></mspace></mtd></mtr></mtable>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" ' +
  'rspace="0">}</mo></mrow>');
expectMath(String.raw`\Set\tiny x`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" ' +
  'lspace="0" rspace="0">{</mo><mtext>\u2005</mtext><mstyle mathsize="0.5em">' +
  '<mspace width="0.3271em"></mspace></mstyle><mo fence="true" stretchy="true" ' +
  'symmetric="true" form="postfix" lspace="0" rspace="0">}</mo></mrow><mi>x</mi>');
expectMath(String.raw`\bra@set{\{}{\mid}{}{\}}\frac12`,
  '<mo stretchy="false" lspace="0" rspace="0">{</mo><mfrac>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo><mn>1</mn></mfrac><mn>2</mn>');
expectMath(String.raw`\substack\relax`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em"></mtable>');
expectMath(String.raw`\frac\verb|a|{b}`,
  '<mfrac><mtext mathvariant="monospace">a</mtext><mrow><mi>b</mi></mrow></mfrac>');
expectMath(String.raw`\operatorname\verb|a|`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">a</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectError(String.raw`\@braketbar`, "Unsupported command \\@braketbar", 0);
expectError(String.raw`\@braketmed`, "Unsupported command \\@braketmed", 0);
expectError(String.raw`\Set\mathop x`, "Expected a math argument", 4);
expectError(String.raw`\sqrt\displaystyle`,
  "Expected a grouped argument for a declaration", 5);
expectError(String.raw`x^\displaystyle`,
  "Expected a grouped argument for a declaration", 2);
expectError(String.raw`\text{\r\Huge}`, "Expected a text argument", 8);
expectError(String.raw`\text\kern1pt`, "Unsupported text command \\kern", 5);

expectMath(String.raw`x^\dots`,
  '<msup><mi>x</mi><mo stretchy="false">…</mo></msup>');
expectMath(String.raw`x_\dots`,
  '<msub><mi>x</mi><mo stretchy="false">…</mo></msub>');
expectMath(String.raw`x^\cdots`,
  '<msup><mi>x</mi><mo stretchy="false">⋯</mo></msup>');
expectMath(String.raw`\sqrt\dots`, '<msqrt><mo stretchy="false">…</mo></msqrt>');
expectMath(String.raw`\mathord\dots`, '<mi stretchy="false">…</mi>');
expectMath(String.raw`\mathbin\dots`,
  '<mo stretchy="false" lspace="0.22em" rspace="0.22em">…</mo>');
expectMath(String.raw`\mathop\dots`, '<mo><mo stretchy="false">…</mo></mo>');
expectMath(String.raw`\frac\dots2`,
  '<mfrac><mrow><mo stretchy="false">…</mo></mrow><mn>2</mn></mfrac>');
expectMath(String.raw`\frac2\cdots`,
  '<mfrac><mn>2</mn><mrow><mo stretchy="false">⋯</mo></mrow></mfrac>');
expectMath(String.raw`\hat\dots`,
  '<mover accent="true"><mrow><mo stretchy="false">…</mo></mrow>' +
  '<mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\textcolor{red}\dots`,
  '<mstyle mathcolor="red"><mrow><mo stretchy="false">…</mo></mrow></mstyle>');
expectMath(String.raw`\boxed\dots`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mrow><mo stretchy="false">…</mo></mrow></mstyle></menclose>');

expectMath(String.raw`\@char65`,
  '<mi mathvariant="normal">\u0006</mi><mn>5</mn>');
expectMath(String.raw`\@char{65}`, '<mi mathvariant="normal">A</mi>');
expectMath(String.raw`\text{\@char65}`, "<mtext>\u00065</mtext>");
expectMath(String.raw`\@char31x`,
  '<mi mathvariant="normal">\u0003</mi><mn>1</mn><mi>x</mi>');
expectMath(String.raw`\frac\not2`,
  '<mfrac><mi mathvariant="normal">\u0338</mi><mn>2</mn></mfrac>');
expectMath(String.raw`\hat\not`,
  '<mover accent="true"><mi mathvariant="normal">\u0338</mi>' +
  '<mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\mathord\not`,
  '<mi><mi mathvariant="normal">\u0338</mi></mi>');
expectMath(String.raw`\frac\over2`,
  '<mfrac><mrow><mfrac><mrow></mrow><mrow></mrow></mfrac></mrow><mn>2</mn></mfrac>');
expectMath(String.raw`\frac2\over`,
  '<mfrac><mn>2</mn><mrow><mfrac><mrow></mrow><mrow></mrow></mfrac></mrow></mfrac>');
expectMath(String.raw`\frac\choose2`,
  '<mfrac><mrow><mrow><mo fence="true" stretchy="true" symmetric="true" ' +
  'form="prefix" lspace="0" rspace="0">(</mo><mfrac linethickness="0">' +
  '<mrow></mrow><mrow></mrow></mfrac><mo fence="true" stretchy="true" ' +
  'symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow></mrow>' +
  "<mn>2</mn></mfrac>");
expectMath(String.raw`\frac\bmod2`,
  '<mfrac><mrow><mtext>\u200a</mtext><mo lspace="0.22em" rspace="0.22em">' +
  '<mrow><mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow></mo><mtext>\u200a</mtext></mrow>' +
  "<mn>2</mn></mfrac>");
expectMath(String.raw`\hat\bmod`,
  '<mover accent="true"><mrow><mtext>\u200a</mtext>' +
  '<mo lspace="0.22em" rspace="0.22em"><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow></mo>' +
  '<mtext>\u200a</mtext></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\frac{a\bmod b}{2}`,
  '<mfrac><mrow><mi>a</mi><mtext>\u200a</mtext>' +
  '<mo lspace="0.22em" rspace="0.22em"><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow></mo>' +
  '<mtext>\u200a</mtext><mi>b</mi></mrow><mrow><mn>2</mn></mrow></mfrac>');
expectMath(String.raw`\overset\bmod{a}`,
  '<mi><mover><mo><mi>a</mi></mo><mrow><mtext>\u200a</mtext>' +
  '<mo lspace="0.22em" rspace="0.22em"><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow></mo>' +
  "<mtext>\u200a</mtext></mrow></mover></mi>");
expectError(String.raw`\sqrt\enskip`,
  "Got function '\\enskip' with no arguments as argument", 5);
expectError(String.raw`\mathord\negmedspace`,
  "Got function '\\negmedspace' with no arguments as argument", 8);
expectError(String.raw`x^\@char{65}`,
  "Got function '\\@char' with no arguments as argument", 2);
expectError(String.raw`\hat\@binrel{x}{y}`,
  "Expected a grouped argument for \\@binrel", 4);
expectError(String.raw`\boxed\@char{65}`,
  "Expected a grouped argument for \\@char", 6);
expectError(String.raw`\sqrt[3]\@char{65}`,
  "Expected a grouped argument for \\@char", 8);
expectError(String.raw`\sqrt\dotsi`,
  "Got function '\\@dotsispacing' with no arguments as argument", 5);
expectError(String.raw`\@dotsord`, "Unsupported command \\@dotsord", 0);
expectError(String.raw`\@dotsispacing`, "Unsupported command \\@dotsispacing", 0);

expectMath(String.raw`\hat\noexpand x`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover><mi>x</mi>');
expectMath(String.raw`\frac\expandafter x2`,
  '<mfrac><mrow></mrow><mi>x</mi></mfrac><mn>2</mn>');
expectMath(String.raw`\def\a{y}\frac\expandafter\a2`,
  '<mfrac><mrow></mrow><mi>y</mi></mfrac><mn>2</mn>');
expectMath(String.raw`\hat\show x`,
  '<mover accent="true"><mrow><mi>x</mi></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\hat\show`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\frac2\show x`,
  '<mfrac><mn>2</mn><mrow><mi>x</mi></mrow></mfrac>');
expectMath(String.raw`\hat\expandafter`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\hat\nonumber`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\frac\nonumber2`,
  '<mfrac><mrow></mrow><mn>2</mn></mfrac>');
expectMath(String.raw`\frac\notag2`,
  '<mfrac><mrow></mrow><mn>2</mn></mfrac>');
expectMath(String.raw`\sqrt[3]\nonumber`,
  '<mroot><mrow></mrow><mrow><mn>3</mn></mrow></mroot>');
expectMath(String.raw`\overset{a}\nonumber`,
  "<mi><mover><mo></mo><mrow><mi>a</mi></mrow></mover></mi>");
expectMath(String.raw`\text\show x`, "<mtext>x</mtext>");
expectMath(String.raw`\text\expandafter x`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\text\show`, "<mrow></mrow>");
expectMath(String.raw`\text\expandafter`, "<mrow></mrow>");
expectMath(String.raw`\text\nonumber`, "<mrow></mrow>");
expectMath(String.raw`\def\a{x}\text{\noexpand\a}`, "<mrow></mrow>");
expectMath(String.raw`\text{\show x}`, "<mrow></mrow>");
expectError(String.raw`\sqrt\nonumber`,
  "Got function '\\nonumber' with no arguments as argument", 5);
expectError(String.raw`\sqrt\notag`,
  "Got function '\\notag' with no arguments as argument", 5);
expectError(String.raw`x^\nonumber`,
  "Got function '\\nonumber' with no arguments as argument", 2);
expectError(String.raw`x_\notag`,
  "Got function '\\notag' with no arguments as argument", 2);
expectError(String.raw`\mathord\nonumber`,
  "Got function '\\nonumber' with no arguments as argument", 8);
expectError(String.raw`\boxed\show x`,
  "Unexpected argument boundary control after \\boxed", 6);
expectError(String.raw`\substack\show x`,
  "Unexpected argument boundary control after \\substack", 9);
expectError(String.raw`\substack\noexpand x`,
  "Unexpected argument boundary control after \\substack", 9);
expectError(String.raw`\hat\show x}`, "Expected 'EOF', got '}'", 11);
expectError(String.raw`\frac\show x2`, "Incomplete macro or argument", 13);
expectError(String.raw`\sqrt\show x`, "Expected a math argument", 12);
expectError(String.raw`\mathchoice\show x{a}{b}{c}`, "Expected a group for \\mathchoice", 27);

expectMath(String.raw`\def\a{\show}\hat\a x`,
  '<mover accent="true"><mrow><mi>x</mi></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\def\a{\show}\hat\a x y`,
  '<mover accent="true"><mrow><mi>x</mi><mi>y</mi></mrow><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\def\a{\show}\widehat\a x`,
  '<mover accent="true"><mrow><mi>x</mi></mrow><mo stretchy="true">^</mo></mover>');
expectMath(String.raw`\def\a{\show}\frac2\a`,
  "<mfrac><mn>2</mn><mrow></mrow></mfrac>");
expectMath(String.raw`\def\a{\show}\frac2\a x`,
  "<mfrac><mn>2</mn><mrow><mi>x</mi></mrow></mfrac>");
expectMath(String.raw`\def\a{\show}\text\a`, "<mrow></mrow>");
expectMath(String.raw`\def\a{\show}\text\a x`, "<mtext>x</mtext>");
expectMath(String.raw`\def\a{\show}\text{a\a} b`, "<mtext>a&#160;b</mtext>");
expectMath(String.raw`\def\a{\show}\textbf\a x`, '<mtext mathvariant="bold">x</mtext>');
expectMath(String.raw`\def\a{\show}\hphantom\a x`,
  '<mpadded height="0" depth="0"><mrow style="display:inline-flex;math-shift:normal">' +
  "<mrow><mphantom aria-hidden=\"true\"></mphantom><mi>x</mi></mrow></mrow></mpadded>");
expectMath(String.raw`\def\a{\show}\hphantom{\a} x`,
  '<mpadded height="0" depth="0"><mrow style="display:inline-flex;math-shift:normal">' +
  "<mrow><mphantom aria-hidden=\"true\"></mphantom><mi>x</mi></mrow></mrow></mpadded>");
expectMath(String.raw`\def\a{\show}\boldsymbol{\a} x`,
  '<mi mathvariant="bold-italic">x</mi>');
expectMath(String.raw`\def\a{\show}\href{x}{\a} y`,
  '<mstyle mathcolor="#cc0000"><mtext>\\href</mtext></mstyle>');
expectMath(String.raw`\def\a{\nonumber}\text\a`, "<mrow></mrow>");
expectMath(String.raw`\def\a{\nonumber}\text\a x`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\def\a{\notag}\text\a`, "<mrow></mrow>");
expectMath(String.raw`\def\a{\expandafter}\text\a`, "<mrow></mrow>");
expectMath(String.raw`\def\a{\expandafter}\hat\a x`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover><mi>x</mi>');
expectMath(String.raw`\def\a{\noexpand}\hat\a x`,
  '<mover accent="true"><mrow></mrow><mo stretchy="false">^</mo></mover><mi>x</mi>');
expectMath(String.raw`\def\a{\noexpand}\begin{matrix}a&b\a\\c&d\end{matrix}`,
  '<mtable scriptlevel="0" displaystyle="false"><mtr><mtd><mi>a</mi></mtd>' +
  "<mtd><mi>b</mi><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>");
expectMath(String.raw`\begin{align}a&=b\noexpand\\c&=d\end{align}`,
  '<mtable scriptlevel="0" displaystyle="true"><mtr><mtd class="mtr-glue"></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mi>a</mi></mtd>' +
  '<mtd style="text-align:left;padding-inline:0 0.5em"><mrow></mrow><mo>=</mo><mi>b</mi><mi>c</mi></mtd>' +
  '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0"><mo>=</mo><mi>d</mi></mtd>' +
  '<mtd class="mtr-glue"></mtd><mtd class="mml-eqn-num"></mtd></mtr></mtable>', { displayMode: true });
expectMath(String.raw`\substack{\nonumber}`,
  '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em"></mtable>');
expectMath(String.raw`\boldsymbol{{2}}`, '<mi mathvariant="bold">2</mi>');
expectMath(String.raw`\boldsymbol{\mathbf{2}}`, '<mi mathvariant="bold">2</mi>');
expectMath(String.raw`\boldsymbol{23}`, '<mi><mn mathvariant="bold">23</mn></mi>');
expectMath(String.raw`\html@mathml{}{}x`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\html@mathml{a}{\relax}x`, "<mrow></mrow><mi>x</mi>");
expectMath(String.raw`\text{{}{}}`, "<mrow><mrow></mrow><mrow></mrow></mrow>");
expectMath(String.raw`\text{{}{}}x`, "<mrow><mrow></mrow><mrow></mrow></mrow><mi>x</mi>");
expectMath(String.raw`\textbf{{}{}}`, "<mrow><mrow></mrow><mrow></mrow></mrow>");
expectMath(String.raw`\text{{\relax}{}}`, "<mrow><mrow></mrow><mrow></mrow></mrow>");
expectMath(String.raw`\text{\expandafter}`, "<mrow></mrow>");
expectMath(String.raw`\def\a#1{#1\show}\hphantom{\a x} y`,
  '<mpadded height="0" depth="0"><mrow style="display:inline-flex;math-shift:normal">' +
  '<mrow><mphantom aria-hidden="true"><mrow style="display:inline-flex;math-shift:normal">' +
  "<mrow><mi>x</mi></mrow></mrow></mphantom><mi>y</mi></mrow></mrow></mpadded>");
expectMath(String.raw`\def\a#1{\show}\hphantom{\a x} y`,
  '<mpadded height="0" depth="0"><mrow style="display:inline-flex;math-shift:normal">' +
  '<mrow><mphantom aria-hidden="true"></mphantom><mi>y</mi></mrow></mrow></mpadded>');
expectMath(String.raw`\def\a#1{\show #1}\text{a \a x b} y`,
  "<mtext>a&#160;&#160;b</mtext><mi>y</mi>");
expectMath(String.raw`\def\a#1{#1\nonumber}\text{a \a x b} y`,
  "<mtext>a&#160;x&#160;b</mtext><mi>y</mi>");
expectMath(String.raw`\def\a#1{#1\noexpand}\text{a \a x b} y`,
  "<mtext>a&#160;x&#160;b</mtext><mi>y</mi>");
expectMath(String.raw`\def\a#1{\show #1}\textbf{a \a x b} y`,
  '<mrow><mtext mathvariant="bold">a</mtext><mtext>\u00a0\u00a0</mtext>' +
  '<mtext mathvariant="bold">b</mtext></mrow><mi>y</mi>');
expectMath(String.raw`\href{a\dots b}{x}`, '<mi href="a\\ldotsb">x</mi>', TRUST_OPTIONS);
expectMath(String.raw`\url{a\show}`, '<mtext mathvariant="monospace" href="a">a</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\url{a\show} y`, '<mtext mathvariant="monospace" href="a y">a\u00a0y</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\url{a\nonumber} y`,
  '<mtext mathvariant="monospace" href="a\\gdef\\@eqnsw{0}">a\\gdef\\@eqnsw{0}</mtext>' +
  "<mi>y</mi>", TRUST_OPTIONS);
expectMath(String.raw`\url{a\dots b}`,
  '<mtext mathvariant="monospace" href="a\\ldotsb">a\\ldotsb</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\url{\show x} y`, '<mrow href=""></mrow><mi>y</mi>', TRUST_OPTIONS);
expectError(String.raw`\def\a#1{\show #1}\hphantom{\a} y`, "Expected a macro argument", 18);

expectMath(String.raw`\cfrac[l]{a}{b}`,
  '<mfrac scriptlevel="0" displaystyle="true">' +
  '<mo stretchy="false" lspace="0" rspace="0">[</mo><mi>l</mi></mfrac>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo>' +
  '<mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow>');
expectMath(String.raw`\overbracket[a]{x}`,
  '<mover accent="true"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mo stretchy="false" lspace="0" rspace="0">[</mo></mstyle>' +
  '<mo stretchy="true">⎴</mo></mover><mi>a</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow>');
expectMath(String.raw`\underbracket[a]{x}`,
  '<munder accentunder="true"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mo stretchy="false" lspace="0" rspace="0">[</mo></mstyle>' +
  '<mo stretchy="true">⎵</mo></munder><mi>a</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow>');
expectMath(String.raw`\text{a\boxed xb}`,
  '<mrow><mtext>a</mtext><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mi>x</mi></mstyle></mstyle></menclose><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\boxed\alpha b}`,
  '<mrow><mtext>a</mtext><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mi>α</mi></mstyle></mstyle></menclose><mtext>b</mtext></mrow>');
expectMath(String.raw`\text{a\boxed x}^2`,
  '<msup><mrow><mtext>a</mtext><menclose notation="box">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mi>x</mi></mstyle></mstyle></menclose></mrow><mn>2</mn></msup>');
expectMath(String.raw`\atop{\operatorname{x}}`,
  '<mfrac linethickness="0"><mrow></mrow>' +
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">x</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo></mfrac>');
expectMath(String.raw`\sin\over x`,
  '<mfrac><mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo><mrow><mi>x</mi></mrow></mfrac>');
expectMath(String.raw`\mod{a\over b}`,
  '<mfrac><mrow><mspace></mspace><mspace width="0.6667em"></mspace>' +
  '<mrow><mi mathvariant="normal">m</mi><mi mathvariant="normal">o</mi>' +
  '<mi mathvariant="normal">d</mi></mrow><mtext>\u2009</mtext>' +
  '<mtext>\u2009</mtext><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>');
expectMath(String.raw`\set{a\over b}`,
  '<mfrac><mrow><mo stretchy="false" lspace="0" rspace="0">{</mo>' +
  '<mtext style="width:0.166667em">\u2009</mtext><mi>a</mi></mrow>' +
  '<mrow><mi>b</mi><mtext style="width:0.166667em">\u2009</mtext>' +
  '<mo stretchy="false" lspace="0" rspace="0">}</mo></mrow></mfrac>');
expectMath(String.raw`\Set{a\over b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" ' +
  'lspace="0" rspace="0">{</mo><mfrac><mrow><mtext>\u2005</mtext><mi>a</mi></mrow>' +
  '<mrow><mi>b</mi><mtext>\u2005</mtext></mrow></mfrac>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" ' +
  'lspace="0" rspace="0">}</mo></mrow>');
expectMath(String.raw`\not\sin`,
  '<mi mathvariant="normal">\u0338</mi>' +
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">sin</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\frac{\kern.1667em}{2}`,
  '<mfrac><mrow><mtext>\u2009</mtext></mrow><mrow><mn>2</mn></mrow></mfrac>');
expectMath(String.raw`x^{\kern.1667em}`,
  '<msup><mi>x</mi><mrow><mtext>\u2009</mtext></mrow></msup>');
expectMath(String.raw`\begin{matrix}a\\*b\end{matrix}`,
  '<mtable scriptlevel="0" displaystyle="false"><mtr><mtd><mi>a</mi></mtd></mtr>' +
  '<mtr><mtd><mo>∗</mo><mi>b</mi></mtd></mtr></mtable>');
expectMath(String.raw`\def\crcr{x}\crcr`, "<mi>x</mi>");
expectError(String.raw`\cfrac`, "Expected a math argument", 6);
expectError(String.raw`\overbracket`, "Expected a math argument", 12);
expectError(String.raw`\text{a\boxed}`, "Expected a math argument", 13);
expectError(String.raw`\text{a\boxed\show x b}`,
  "Unexpected argument boundary control after \\boxed", 13);
expectError(String.raw`\Set\frac12`, "Expected a math argument", 4);
expectError(String.raw`\begin{array}{c}a\crcr b\end{array}`,
  "Unsupported command \\crcr", 17);
expectError(String.raw`\substack{a\crcr b}`,
  "Unsupported command \\crcr", 11);
expectError(String.raw`\begin{CD}A\crcr B\end{CD}`,
  "Unsupported command \\crcr", 11, { displayMode: true });

expectMath("\\textcolor{re%c\nd}{x}",
  '<mstyle mathcolor="red"><mrow><mi>x</mi></mrow></mstyle>');
expectMath("\\textcolor{%c\n#abc}{x+y}",
  '<mstyle mathcolor="#abc"><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mstyle>');
expectMath("\\text{a\\textcolor{re%c\nd}{b}c}",
  '<mrow><mtext>a</mtext><mstyle mathcolor="red"><mtext>b</mtext></mstyle><mtext>c</mtext></mrow>');
expectMath("\\kern{1%c\nem}x", '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\kern{1em x}x`, '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\rule{1em x}{2pt}`,
  '<mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded>');
expectMath(String.raw`\rule[1ptx]{1em}{2pt}`,
  '<mpadded height="0.1em" voffset="0.1em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded>');
expectMath("\\text{a\\rule{1%c\nem}{2pt%c\n}b}",
  '<mrow><mtext>a</mtext><mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="1em" height="0.2em"></mspace></mpadded><mtext>b</mtext></mrow>');
expectMath("\\raisebox{1%c\nem x}{q}",
  '<mpadded voffset="1em"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>q</mtext></mstyle></mpadded>");
expectMath(String.raw`\texttt{a\verb|b c|d}`,
  '<mtext mathvariant="monospace">ab\u00a0cd</mtext>');
expectMath(String.raw`\texttt{a\verb*|b c|d}`,
  '<mtext mathvariant="monospace">ab\u2423cd</mtext>');
expectMath(String.raw`\texttt{a\verb|<>&|b}`,
  '<mtext mathvariant="monospace">a&lt;&gt;&amp;b</mtext>');
expectMath(String.raw`\texttt{\verb||}`,
  '<mtext mathvariant="monospace"></mtext>');
expectMath(String.raw`\begin{aligned}\hline\end{aligned}`,
  '<menclose notation="left"><mtable scriptlevel="0" displaystyle="true">' +
  '<mtr><mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0">' +
  "</mtd></mtr></mtable></menclose>");
expectMath(String.raw`\begin{gathered}\hline%c` + "\n" + String.raw`\end{gathered}`,
  '<menclose notation="left"><mtable scriptlevel="0" displaystyle="true">' +
  "<mtr><mtd></mtd></mtr></mtable></menclose>", { displayMode: true });
expectError("\\textcolor{%c\n}{x}", 'Invalid color ""', 11);
expectError(String.raw`\kern{\char49em}`, "Expected a length with a unit", 5);
expectError(String.raw`\rule[1zz]{1em}{2pt}`, 'Invalid length unit "zz"', 6);
expectError(String.raw`\texttt{\verb|b`,
  "\\verb ended by end of line instead of matching delimiter", 8);

expectMath(String.raw`\kern{\,}x`, "<mtext>\u2009</mtext><mi>x</mi>");
expectMath(String.raw`\kern{1\,em}x`, "<mtext>\u2009</mtext><mi>x</mi>");
expectMath(String.raw`\kern{\thinspace}x`, "<mtext>\u2009</mtext><mi>x</mi>");
expectMath(String.raw`\kern{\enspace}x`, '<mspace width="0.5em"></mspace><mi>x</mi>');
expectMath(String.raw`\kern{\enskip}x`, '<mspace width="0.5em"></mspace><mi>x</mi>');
expectMath(String.raw`\kern{\negmedspace}x`, "<mtext>\u205f\u2063</mtext><mi>x</mi>");
expectMath(String.raw`\kern{\negthickspace}x`, "<mtext>\u2005\u2063</mtext><mi>x</mi>");
expectMath(String.raw`\kern{\char49 2pt}x`, '<mspace width="0.2em"></mspace><mi>x</mi>');
expectMath(String.raw`\kern{\relax1em}x`, '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\rule{\,}{1pt}x`,
  '<mpadded height="0em" voffset="0em">' +
  '<mspace mathbackground="black" width="0.1667em" height="0.1em"></mspace></mpadded><mi>x</mi>');
expectMath(String.raw`\rule[\,]{1pt}{1pt}x`,
  '<mpadded height="0.1667em" voffset="0.1667em">' +
  '<mspace mathbackground="black" width="0.1em" height="0.1em"></mspace></mpadded><mi>x</mi>');
expectMath(String.raw`\raisebox{\,}{x}`,
  '<mpadded voffset="3mu"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectMath(String.raw`\text{a\raisebox{\thinspace}{b}c}`,
  '<mrow><mtext>a</mtext><mpadded voffset="0.1667em">' +
  '<mstyle scriptlevel="0" displaystyle="false"><mtext>b</mtext></mstyle></mpadded>' +
  "<mtext>c</mtext></mrow>");
expectMath(String.raw`\genfrac{(}{)}{1\,em}{}{a}{b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mfrac linethickness="0.1667em"><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>');
expectMath(String.raw`\hspace{1em x}x`,
  '<mspace width="1em"></mspace><mi>x</mi><mi>x</mi>');
expectMath(String.raw`\hspace*{1em x}x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" ' +
  'height="0em"></mspace></mpadded><mspace width="1em"></mspace><mi>x</mi><mi>x</mi>');
expectMath(String.raw`\hspace{{1em}{2em}}x`,
  '<mspace width="1em"></mspace><mrow><mn>2</mn><mi>e</mi><mi>m</mi></mrow><mi>x</mi>');
expectMath("\\hspace{1em%c\nx}x", '<mspace width="1em"></mspace><mi>x</mi><mi>x</mi>');
expectMath(String.raw`\hspace{1em\relax}x`, '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\hspace{1em\show x}x`, '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\text{a\hspace{.1667em} b}`,
  '<mrow><mtext>a</mtext><mtext>\u2009</mtext><mtext>&#160;b</mtext></mrow>');
expectMath(String.raw`\textbf{a\hspace{1em} b}`,
  '<mrow><mtext mathvariant="bold">a</mtext><mspace width="1em"></mspace>' +
  '<mtext>\u00a0</mtext><mtext mathvariant="bold">b</mtext></mrow>');
expectMath(String.raw`\def\a{\,}\kern{\a}x`, "<mtext>\u2009</mtext><mi>x</mi>");
expectMath(String.raw`\def\a{1em x}\hspace{\a}y`,
  '<mspace width="1em"></mspace><mi>x</mi><mi>y</mi>');
expectMath(String.raw`\def\a{\enspace}\raisebox{\a}{x}`,
  '<mpadded voffset="0.5em"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x</mtext></mstyle></mpadded>");
expectError(String.raw`\kern{1\relax em}x`, "Expected a length with a unit", 5);
expectError(String.raw`\genfrac{(}{)}{\char49em}{}{a}{b}`,
  "Invalid size: '\\@char{49}em'", 25);
expectError(String.raw`\hspace{1.2.3em}x`, "Expected a length with a unit", 8);
expectError(String.raw`\hspace{\relax1em}x`, "Expected a length with a unit", 8);
expectError(String.raw`\hspace{1\,em}x`, "Expected a length with a unit", 8);
expectError(String.raw`\def\a{{1em}}\kern\a x`, "Invalid size: '{'", 7);
expectError(String.raw`\def\a{{1em}}\hspace{\a}x`, "Invalid size: '{'", 7);
expectError(String.raw`\def\a{{1em}}\hspace*{\a}x`, "Invalid size: '{'", 7);
expectError(String.raw`\def\a{{1em}}\rule\a{1pt}x`, "Invalid size: '{'", 7);
expectError(String.raw`\def\a{{1pt}}\raisebox\a{x}`, "Invalid size: '{'", 7);
expectError(String.raw`\def\a{{1pt}}\genfrac{(}{)}\a{a}{b}{c}`, "Invalid size: '{'", 7);
expectError(String.raw`\def\g#1{\kern#1}\def\a{{1em}}\g{\a}x`, "Invalid size: '{'", 24);
expectError(String.raw`\def\a{{1em}}\above\a x`, "Invalid size: '{'", 7);
expectMath(String.raw`\def\a{{1em}}\kern{\a}x`,
  '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\def\a{{{1em}}}\rule{\a}{1pt}x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="1em" ' +
  'height="0.1em"></mspace></mpadded><mi>x</mi>');
expectMath(String.raw`\def\a{{1em}}\hspace{{\a}}x`,
  '<mspace width="1em"></mspace><mi>x</mi>');
expectMath(String.raw`\url{a\,b}`,
  '<mtext mathvariant="monospace" href="a\\mskip+3mu\\relaxb">a\\mskip+3mu\\relaxb</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url{a\,b}}`,
  '<mtext mathvariant="monospace" href="a\\kern+.1667em\\relaxb">a\\kern+.1667em\\relaxb</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\url{a\enspace b}`,
  '<mtext mathvariant="monospace" href="a\\kern.5em b">a\\kern.5em\u00a0b</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url{a\enskip b}}`,
  '<mtext mathvariant="monospace" href="a\\hskip.5em\\relaxb">a\\hskip.5em\\relaxb</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\def\a{\,}\url{a\a b}`,
  '<mtext mathvariant="monospace" href="a\\mskip+3mu\\relaxb">a\\mskip+3mu\\relaxb</mtext>',
  TRUST_OPTIONS);
expectMath(String.raw`\href{a\,b}{x}`, '<mi href="a\\mskip+3mu\\relaxb">x</mi>', TRUST_OPTIONS);
expectMath(String.raw`\url\,x`,
  '<mtext mathvariant="monospace" href="\\mskip+3mu\\relax">\\mskip+3mu\\relax</mtext><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url\,x}`,
  '<mrow><mtext mathvariant="monospace" href="\\kern+.1667em\\relax">' +
  "\\kern+.1667em\\relax</mtext><mtext>x</mtext></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\url\enspace x`,
  '<mtext mathvariant="monospace" href="\\kern.5em ">\\kern.5em\u00a0</mtext><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url\enskip x}`,
  '<mrow><mtext mathvariant="monospace" href="\\hskip.5em\\relax">' +
  "\\hskip.5em\\relax</mtext><mtext>x</mtext></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\url\negmedspace x`,
  '<mtext mathvariant="monospace" href="\\mskip-4mu\\relax">\\mskip-4mu\\relax</mtext><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url\negthickspace x}`,
  '<mrow><mtext mathvariant="monospace" href="\\kern-.277em\\relax">' +
  "\\kern-.277em\\relax</mtext><mtext>x</mtext></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\href\,x{y}`,
  '<mi href="\\mskip+3mu\\relax">x</mi><mrow><mi>y</mi></mrow>', TRUST_OPTIONS);
expectMath(String.raw`\includegraphics\,x`,
  '<mglyph alt="" height="0.9em" src="\\mskip+3mu\\relax"></mglyph><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\includegraphics\enspace x`,
  '<mglyph alt="kern" height="0.9em" src="\\kern.5em "></mglyph><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{\url\alpha a}`,
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext><mtext>a</mtext></mrow>',
  TRUST_OPTIONS);
expectMath(String.raw`\text{a\url\alpha  b}`,
  '<mrow><mtext>a</mtext><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>' +
  "<mtext>b</mtext></mrow>", TRUST_OPTIONS);
expectMath("\\text{\\url\\alpha%c\n a}",
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>' +
  "<mtext>&#160;a</mtext></mrow>", TRUST_OPTIONS);
expectMath("\\text{\\url\\alpha%c\na}",
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext><mtext>a</mtext></mrow>',
  TRUST_OPTIONS);
expectMath("\\text{\\url\\alpha\n a}",
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext><mtext>a</mtext></mrow>',
  TRUST_OPTIONS);
expectMath(String.raw`\def\a{\,}\url\a x`,
  '<mtext mathvariant="monospace" href="\\mskip+3mu\\relax">\\mskip+3mu\\relax</mtext><mi>x</mi>',
  TRUST_OPTIONS);
expectMath(String.raw`\def\a{\enspace}\text{\url\a x}`,
  '<mrow><mtext mathvariant="monospace" href="\\kern.5em ">\\kern.5em\u00a0</mtext>' +
  "<mtext>x</mtext></mrow>", TRUST_OPTIONS);
expectMath("\\text{\\url\\alpha%c\r\n\na}",
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>' +
  "<mtext>&#160;a</mtext></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\def\a{1ptx}\raisebox\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>xx</mtext></mstyle></mpadded>");
expectMath(String.raw`\raisebox1pt[2pt]{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  '<mtext>[2</mtext></mstyle></mpadded><mi>p</mi><mi>t</mi>' +
  '<mo stretchy="false" lspace="0" rspace="0">]</mo><mrow><mi>x</mi></mrow>');
expectError(String.raw`\def\a{1pt}\raisebox\a{x}`, "Expected }", 23);
expectError(String.raw`\def\a{1pt}\rule\a{1pt}x`, "Invalid size: '{'", 18);
expectError(String.raw`\def\a{1pt}\genfrac{(}{)}\a{a}{b}{c}`, "Expected }", 30);
expectError(String.raw`\raisebox1pt{x}`, "Expected }", 13);
expectError(String.raw`\rule1pt{1pt}x`, "Invalid size: '{'", 8);
expectMath("\\def\\a{\\,}\\text{\\url{\\a %c\nx}}",
  '<mtext mathvariant="monospace" href="\\kern+.1667em\\relaxx">' +
  "\\kern+.1667em\\relaxx</mtext>", TRUST_OPTIONS);
expectMath("\\def\\a{\\,}\\frac{\\url{a%c\nb}}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="ab">ab</mtext></mrow>' +
  "<mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);
expectError("\\def\\a{\\,}\\text{\\url{a%c}}",
  "Expected } after a URL", 26, TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u{a%c\nb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u{a%c\n\nb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u{a%c b}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u{a%c\n b}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\let\\u=\\url\\u{a%c\nb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\v{\\url}\\def\\u{\\v}\\u{a%c\nb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u{a{b%c\nc}d}",
  '<mtext mathvariant="monospace" href="a{b%c c}d">a{b%c\u00a0c}d</mtext>', TRUST_OPTIONS);
expectMath("\\def\\h{\\href}\\h{a%c\nb}{x}",
  '<mi href="a%c b">x</mi>', TRUST_OPTIONS);
expectMath("\\def\\i{\\includegraphics}\\i{a%c\nb.png}",
  '<mglyph alt="a%c b" height="0.9em" src="a%c b.png"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x y`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph><mi>y</mi>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\let\i=\includegraphics\i a`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\edef\i{\includegraphics}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\gdef\i{\includegraphics}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\xdef\i{\includegraphics}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\renewcommand{\i}{\includegraphics}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\a{x}\includegraphics y`,
  '<mglyph alt="" height="0.9em" src="y"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\newcommand{\a}{x}\includegraphics b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\v{\includegraphics}\def\i{\v}\i x`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics }\i a`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{ \includegraphics}\i a`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\v{\includegraphics}\def\i{ \v }\i a`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i#1{\includegraphics#1}\i x`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i#1{\includegraphics #1}\i b`,
  '<mglyph alt="" height="0.9em" src="b"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i#1{\includegraphics#1}\i{x}`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i#1{\includegraphics{#1}}\i a`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i#1[#2]{\includegraphics[width=#2]#1}\i x[2em]`,
  '<mglyph alt="" height="0.9em" width="2em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i[width=2em]x`,
  '<mglyph alt="" height="0.9em" width="2em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i[width=2em] x`,
  '<mglyph alt="" height="0.9em" width="2em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\i{\\includegraphics}\\i%c\nx",
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\i{\\includegraphics}\\i%c\n x",
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\i{\\includegraphics}\\i%c\r\nx",
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\i{\\includegraphics}\\i\nx",
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i  x`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i{x}\i y`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>' +
  '<mglyph alt="" height="0.9em" src="y"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x\i y`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>' +
  '<mglyph alt="" height="0.9em" src="y"></mglyph>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x^2`,
  '<msup><mglyph alt="" height="0.9em" src="x"></mglyph><mn>2</mn></msup>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x + y`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph><mo>+</mo><mi>y</mi>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i x`,
  '<mstyle mathcolor="#cc0000"><mtext>\\includegraphics</mtext></mstyle>');
// Direct literal dots keep the frozen <mo> markup; macro-expanded expressions use KaTeX's ordinary <mi>.
expectMath(String.raw`.`, '<mo lspace="0" rspace="0">.</mo>');
expectMath(String.raw`\frac .12`,
  '<mfrac><mo lspace="0" rspace="0">.</mo><mn>1</mn></mfrac><mn>2</mn>');
expectMath(String.raw`\def\a{}\a .`, '<mi mathvariant="normal">.</mi>');
expectMath(String.raw`\def\a{}\a {.}`,
  '<mrow><mi mathvariant="normal">.</mi></mrow>');
expectMath(String.raw`\def\a{}\a \frac{.}{2}`,
  '<mfrac><mrow><mi mathvariant="normal">.</mi></mrow><mrow><mn>2</mn></mrow></mfrac>');
expectMath(String.raw`\def\a{}\a \frac{1}{.}`,
  '<mfrac><mrow><mn>1</mn></mrow><mrow><mi mathvariant="normal">.</mi></mrow></mfrac>');
expectMath(String.raw`\def\a{}\a \sqrt.`,
  '<msqrt><mi mathvariant="normal">.</mi></msqrt>');
expectMath(String.raw`\def\a{}\a \sqrt[.]{x}`,
  '<mroot><mrow><mi>x</mi></mrow><mrow><mi mathvariant="normal">.</mi></mrow></mroot>');
expectMath(String.raw`\def\a{}\a \hat .`,
  '<mover accent="true"><mi mathvariant="normal">.</mi><mo stretchy="false">^</mo></mover>');
expectMath(String.raw`\def\a{}\a x^{.}`,
  '<msup><mi>x</mi><mrow><mi mathvariant="normal">.</mi></mrow></msup>');
expectMath(String.raw`\def\a{}\a x_.`, '<msub><mi>x</mi><mi mathvariant="normal">.</mi></msub>');
expectMath(String.raw`\def\a{}\a x_{.}^{.}`,
  '<msubsup><mi>x</mi><mrow><mi mathvariant="normal">.</mi></mrow>' +
  '<mrow><mi mathvariant="normal">.</mi></mrow></msubsup>');
expectMath(String.raw`\def\a{}\a \mathrm{.}`,
  '<mrow><mi mathvariant="normal">.</mi></mrow>');
expectMath(String.raw`\def\a{}\a \mathbf{.}`, '<mrow><mi mathvariant="bold">.</mi></mrow>');
expectMath(String.raw`\def\a{}\a \textcolor{red}{.}`,
  '<mstyle mathcolor="red"><mrow><mi mathvariant="normal">.</mi></mrow></mstyle>');
expectMath(String.raw`\def\a{}\a \operatorname{.}`,
  '<mi mathvariant="normal" style="margin-inline-start:0.166667em">.</mi>' +
  '<mo lspace="0" rspace="0.166667em">\u2061</mo>');
expectMath(String.raw`\def\a{}\a \boxed{.}`,
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true">' +
  '<mrow><mi mathvariant="normal">.</mi></mrow></mstyle></menclose>');
expectMath(String.raw`\def\a{}\a \left(.\right)`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" ' +
  'rspace="0">(</mo><mi mathvariant="normal">.</mi>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" ' +
  'rspace="0">)</mo></mrow>');
expectMath(String.raw`\def\i{\includegraphics}\i a.png`,
  '<mglyph alt="" height="0.9em" src="a"></mglyph>' +
  '<mi mathvariant="normal">.</mi><mi>p</mi><mi>n</mi><mi>g</mi>', TRUST_OPTIONS);
expectMath(String.raw`\def\i{\includegraphics}\i{x}.png`,
  '<mglyph alt="" height="0.9em" src="x"></mglyph>' +
  '<mi mathvariant="normal">.</mi><mi>p</mi><mi>n</mi><mi>g</mi>', TRUST_OPTIONS);
expectError(String.raw`\def\i{\includegraphics}\i`,
  "Incomplete macro or argument", 26, TRUST_OPTIONS);
expectError(String.raw`\text{\def\i{\includegraphics}\i x}`,
  "Unsupported text command \\includegraphics", 13, TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\nb}}\\u",
  '<mtext mathvariant="monospace" href="ab">ab</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\n b}}\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\gdef\\u{\\url{a%c\n b}}\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\edef\\u{\\url{a%c\nb}}\\u",
  '<mtext mathvariant="monospace" href="ab">ab</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{x}\\renewcommand{\\u}{\\url{a%c\n b}}\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\href{a%c\n b}{x}}\\u",
  '<mi href="a b">x</mi>', TRUST_OPTIONS);
expectMath("\\def\\u{\\includegraphics{a%c\n b.png}}\\u",
  '<mglyph alt="a b" height="0.9em" src="a b.png"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\n %d\n b}}\\u",
  '<mtext mathvariant="monospace" href="a  b">a\u00a0\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\url%c\na",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi>', TRUST_OPTIONS);
expectMath("\\url %c\na",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi>', TRUST_OPTIONS);
expectMath("\\url%", '<mtext mathvariant="monospace" href="%">%</mtext>', TRUST_OPTIONS);
expectMath("\\url%c",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi>', TRUST_OPTIONS);
expectMath("{\\url%c\na}",
  '<mrow><mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi></mrow>',
  TRUST_OPTIONS);
expectMath("\\sqrt{\\url%c\na}",
  '<msqrt><mrow><mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi>' +
  "</mrow></msqrt>", TRUST_OPTIONS);
expectMath("\\frac{\\url%c\na}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="a">a</mtext></mrow>' +
  "<mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);
expectMath("\\text{\\url%c\na}",
  '<mtext mathvariant="monospace" href="a">a</mtext>', TRUST_OPTIONS);
expectMath("\\href%c\na{b}",
  '<mi href="%">c</mi><mi>a</mi><mrow><mi>b</mi></mrow>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u%c\na",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url}\\u %c\n{a%c\nb}",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi>' +
  "<mrow><mi>a</mi><mi>b</mi></mrow>", TRUST_OPTIONS);
expectMath("\\let\\u=\\url\\u%c\na",
  '<mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>a</mi>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\n b}",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\n  b}",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\r\n b}",
  '<mtext mathvariant="monospace" href="a b">a\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\n b c}",
  '<mtext mathvariant="monospace" href="a b c">a\u00a0b\u00a0c</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\n }",
  '<mtext mathvariant="monospace" href="a ">a\u00a0</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\url{#1}}\\u{a%c\n {b}}",
  '<mtext mathvariant="monospace" href="a {b}">a\u00a0{b}</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\href{#1}{x}}\\u{a%c\n b}", '<mi href="a b">x</mi>', TRUST_OPTIONS);
expectMath("\\def\\u#1{\\includegraphics{#1}}\\u{a%c\n b.png}",
  '<mglyph alt="a b" height="0.9em" src="a b.png"></mglyph>', TRUST_OPTIONS);
expectMath("\\def\\f#1{\\text{#1}}\\f{a%c\n b}", "<mtext>a&#160;b</mtext>");
expectMath("\\frac{\\url%c\n\\alpha}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext></mrow>' +
  "<mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);
expectMath("\\frac{\\url%c\n \\alpha}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext></mrow>' +
  "<mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);
expectMath("\\text{\\url%c\n\\alpha}",
  '<mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>', TRUST_OPTIONS);
expectMath("\\boxed{\\url%c\n\\alpha}",
  '<menclose notation="box"><mstyle scriptlevel="0" displaystyle="true"><mrow>' +
  '<mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext></mrow></mstyle></menclose>',
  TRUST_OPTIONS);
expectMath("\\sqrt[3]{\\url%c\n\\alpha}",
  '<mroot><mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext></mrow>' +
  "<mrow><mn>3</mn></mrow></mroot>", TRUST_OPTIONS);
expectMath("\\mathrm{\\url%c\n\\alpha}",
  '<mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext></mrow>', TRUST_OPTIONS);
expectMath("\\textcolor{red}{\\url%c\n\\alpha}",
  '<mstyle mathcolor="red"><mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>' +
  "</mrow></mstyle>", TRUST_OPTIONS);
expectMath("\\overset{\\url%c\n\\alpha}{x}",
  '<mi><mover><mo><mi>x</mi></mo><mrow><mtext mathvariant="monospace" href="\\alpha">' +
  "\\alpha</mtext></mrow></mover></mi>", TRUST_OPTIONS);
expectMath("\\frac{\\href%c\n\\alpha{x}}{2}",
  '<mfrac><mrow><mi href="\\alpha">x</mi></mrow><mrow><mn>2</mn></mrow></mfrac>', TRUST_OPTIONS);
expectMath("\\frac{\\url%c\n\\alpha a}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="\\alpha">\\alpha</mtext>' +
  "<mi>a</mi></mrow><mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);
expectMath("\\sqrt{\\url%c\n\\alpha}",
  '<msqrt><mrow><mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>α</mi>' +
  "</mrow></msqrt>", TRUST_OPTIONS);
expectMath("{\\url%c\n\\alpha}",
  '<mrow><mtext mathvariant="monospace" href="%">%</mtext><mi>c</mi><mi>α</mi></mrow>',
  TRUST_OPTIONS);
expectMath(String.raw`\def\a{1ptx}\raisebox\a\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x1ptx</mtext></mstyle></mpadded><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\b{2em}\def\a{1ptx}\raisebox\a\b{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x2em</mtext></mstyle></mpadded><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\a{1ptx}\raisebox\a\a{2em}{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  '<mtext>x1ptx</mtext></mstyle></mpadded><mrow><mn>2</mn><mi>e</mi><mi>m</mi></mrow>' +
  "<mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\b{1ptx}\def\a{\b}\raisebox\a\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>x1ptx</mtext></mstyle></mpadded><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\a{1pt\relax}\raisebox\a\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>1pt</mtext></mstyle></mpadded><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\a{1pt+2pt}\raisebox\a\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>+2</mtext></mstyle></mpadded><mi>p</mi><mi>t</mi><mn>1</mn><mi>p</mi><mi>t</mi>" +
  "<mo>+</mo><mn>2</mn><mi>p</mi><mi>t</mi><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\def\a{1ptx}\genfrac{(}{)}\a\a{0}{a}{b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mfrac linethickness="0.1em"><mrow><mn>0</mn></mrow><mrow><mi>a</mi></mrow></mfrac>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>' +
  "<mrow><mi>b</mi></mrow>");
expectMath(String.raw`\def\a{1ptpt}\genfrac{(}{)}\a\a{0}{a}{b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mfrac linethickness="0.1em"><mrow><mn>1</mn><mi>p</mi><mi>t</mi><mi>p</mi><mi>t</mi></mrow>' +
  '<mrow><mn>0</mn></mrow></mfrac>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>' +
  "<mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow>");
expectMath(String.raw`\def\b{2em}\def\a{1ptx}\genfrac{(}{)}\a\b{0}{a}{b}`,
  '<mrow><mo fence="true" stretchy="true" symmetric="true" form="prefix" lspace="0" rspace="0">(</mo>' +
  '<mfrac linethickness="0.1em"><mrow><mn>0</mn></mrow><mrow><mi>a</mi></mrow></mfrac>' +
  '<mo fence="true" stretchy="true" symmetric="true" form="postfix" lspace="0" rspace="0">)</mo></mrow>' +
  "<mrow><mi>b</mi></mrow>");
expectError(String.raw`\def\a{1ptx}\raisebox\a\b{x}`, "Unsupported text command \\b", 23);
expectError(String.raw`\def\a{1ptx}\genfrac{(}{)}\a\b{0}{a}{b}`,
  "Unsupported text command \\b", 28);
expectMath(String.raw`\raisebox1pt\>{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>\u2005</mtext></mstyle></mpadded><mrow><mi>x</mi></mrow>");
expectMath(String.raw`\text{\raisebox1pt\>{x}}`,
  '<mrow><mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>\u2005</mtext></mstyle></mpadded><mtext>x</mtext></mrow>");
expectMath(String.raw`\rule1pt\>1pt x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2222em"></mspace></mpadded><mn>1</mn><mi>p</mi><mi>t</mi><mi>x</mi>');
expectMath(String.raw`\rule1pt\>{1pt}x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2222em"></mspace></mpadded><mrow><mn>1</mn><mi>p</mi><mi>t</mi></mrow><mi>x</mi>');
expectMath(String.raw`\def\a{1pt\>}\rule\a{1pt}x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.2222em"></mspace></mpadded><mrow><mn>1</mn><mi>p</mi><mi>t</mi></mrow><mi>x</mi>');
expectMath(String.raw`\def\a{1pt\ }\kern\a x`,
  '<mspace width="0.1em"></mspace><mtext>\u00a0</mtext><mi>x</mi>');
expectMath(String.raw`\kern1pt\ x`,
  '<mspace width="0.1em"></mspace><mtext>\u00a0</mtext><mi>x</mi>');
expectMath(String.raw`\kern{1pt}\ x`,
  '<mspace width="0.1em"></mspace><mtext>\u00a0</mtext><mi>x</mi>');
expectMath(String.raw`\def\a{1pt\ }\above\a x`,
  '<mfrac linethickness="0.1em"><mrow></mrow><mrow><mtext>\u00a0</mtext><mi>x</mi></mrow></mfrac>');
expectMath(String.raw`\def\a{1pt\ }\rule{1pt}\a x`,
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0.1em" ' +
  'height="0.1em"></mspace></mpadded><mtext>\u00a0</mtext><mi>x</mi>');
expectMath(String.raw`\def\a{1pt\ 2pt}\raisebox\a\a{x}`,
  '<mpadded voffset="1pt"><mstyle scriptlevel="0" displaystyle="false">' +
  "<mtext>&#160;2</mtext></mstyle></mpadded><mi>p</mi><mi>t</mi><mn>1</mn><mi>p</mi><mi>t</mi>" +
  '<mtext>\u00a0</mtext><mn>2</mn><mi>p</mi><mi>t</mi><mrow><mi>x</mi></mrow>');
expectError(String.raw`\def\a{1pt\,}\raisebox\a\a{x}`, "Expected a length with a unit", 10);
expectError(String.raw`\def\a{1pt\enspace}\raisebox\a\a{x}`,
  "Expected a length with a unit", 10);
expectError(String.raw`\raisebox1pt\,{x}`, "Expected a length with a unit", 12);
expectError(String.raw`\rule1pt\,1pt x`, "Invalid size: '\\mskip'", 8);
expectError(String.raw`\def\a{1pt\,}\rule\a{1pt}x`, "Invalid size: '\\mskip'", 10);
expectError(String.raw`\def\a{1pt\enspace}\rule\a{1pt}x`, "Invalid size: '\\kern'", 10);
expectMath("x%c\ry", "<mi>x</mi>");
expectMath("x%c\r\ry", "<mi>x</mi>");
expectMath("x%c\ry\nz", "<mi>x</mi><mi>z</mi>");
expectMath("x%c\r\ny", "<mi>x</mi><mi>y</mi>");
expectMath("%c\ry", "");
expectMath("x%c\r", "<mi>x</mi>");
expectError("\\frac{x%c\ry}{2}", "Expected }", 15);
expectMath("\\frac{x%c\r\ny}{2}",
  "<mfrac><mrow><mi>x</mi><mi>y</mi></mrow><mrow><mn>2</mn></mrow></mfrac>");
expectError("\\text{a%c\rb}", "Expected }", 12);
expectMath("\\text{a%c\r\nb}", "<mtext>ab</mtext>");
expectError("\\def\\a{1%c\ry}\\a", "Incomplete macro or argument", 15);
expectMath("\\def\\a{1%c\r\ny}\\a", "<mn>1</mn><mi>y</mi>");
expectError("\\def\\u#1{#1}\\u{a%c\rb}", "Incomplete macro or argument", 21);
expectMath("\\def\\u#1{#1}\\u{a%c\r\nb}", "<mi>a</mi><mi>b</mi>");
expectError("\\textcolor{re%c\rd}{x}", "Expected } after a color", 21);
expectMath("\\textcolor{re%c\r\nd}{x}",
  '<mstyle mathcolor="red"><mrow><mi>x</mi></mrow></mstyle>');
expectError("\\kern{1%c\rem}x", "Expected } after a length", 14);
expectMath("\\kern{1%c\r\nem}x", '<mspace width="1em"></mspace><mi>x</mi>');
expectError("\\begin{matrix}x\\\\%c\r[2pt]y\\end{matrix}", "Expected \\end{matrix}", 38);
expectMath("\\url{a%c\rb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\url{a%c\r\nb}",
  '<mtext mathvariant="monospace" href="a%c b">a%c\u00a0b</mtext>', TRUST_OPTIONS);
expectError("\\frac{\\url{a%c\rb}}{2}", "Expected } after a URL", 21, TRUST_OPTIONS);
expectMath("\\frac{\\url{a%c\r\nb}}{2}",
  '<mfrac><mrow><mtext mathvariant="monospace" href="ab">ab</mtext></mrow>' +
  "<mrow><mn>2</mn></mrow></mfrac>", TRUST_OPTIONS);

expectMath(String.raw`\def\u{\url{ab}}\u\u`,
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\nb}}\\u\\u",
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\n b}}\\u\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0ba\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\gdef\\u{\\url{a%c\n b}}\\u\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0ba\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\edef\\u{\\url{a%c\nb}}\\u\\u",
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{x}\\renewcommand{\\u}{\\url{a%c\n b}}\\u\\u",
  '<mtext mathvariant="monospace" href="a b">a\u00a0ba\u00a0b</mtext>', TRUST_OPTIONS);
expectMath("\\def\\u{\\url{a%c\nb}}\\u\\u\\u",
  '<mtext mathvariant="monospace" href="ab">ababab</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\def\v{\u}\def\u{\url{ab}}\v\v`,
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\def\u{\url{ab}}\text{\u\u}`,
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\def\u{\url{ab}}\textbf{\u\u}`,
  '<mtext mathvariant="monospace" href="ab">abab</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\text{\url{ab}\url{cd}}`,
  '<mtext mathvariant="monospace" href="ab">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\text{\url{ab}\texttt{cd}}`,
  '<mtext mathvariant="monospace" href="ab">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\texttt{\url{ab}cd}`,
  '<mtext mathvariant="monospace" href="ab">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\text{\texttt{ab}\url{cd}}`,
  '<mtext mathvariant="monospace">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\text{\url{ab}\verb|cd|}`,
  '<mtext mathvariant="monospace" href="ab">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\text{a\url{ab}\url{cd}b}`,
  '<mrow><mtext>a</mtext><mtext mathvariant="monospace" href="ab">abcd</mtext>' +
  "<mtext>b</mtext></mrow>", TRUST_OPTIONS);
expectMath(String.raw`\url{ab}\url{cd}`,
  '<mtext mathvariant="monospace" href="ab">abcd</mtext>', TRUST_OPTIONS);
expectMath(String.raw`\def\u{\text{ab}}\u\u`, "<mtext>ab</mtext><mtext>ab</mtext>");
expectMath(String.raw`\def\f#1{#1#1}\def\g#1#2{\f{#1}+#2}\g{\text{β😀}}{\f x}`,
  "<mtext>β😀</mtext><mtext>β😀</mtext><mo>+</mo><mi>x</mi><mi>x</mi>");
expectMath("\\def\\u{\\url{a%c\n %d\n b}}\\u\\u",
  '<mtext mathvariant="monospace" href="a  b">a\u00a0\u00a0ba\u00a0\u00a0b</mtext>',
  TRUST_OPTIONS);

const internalSymbolNames = [
  "@gvertneqq", "@lvertneqq", "@ngeqq", "@ngeqslant", "@nleqq", "@nleqslant",
  "@not", "@nshortmid", "@nshortparallel", "@nsubseteqq", "@nsupseteqq",
  "@varsubsetneq", "@varsubsetneqq", "@varsupsetneq", "@varsupsetneqq",
  "@imath", "@jmath", "@ulcorner", "@urcorner", "@llcorner", "@lrcorner",
];
const internalCommandParityCases = [
  ...internalSymbolNames.map((name) => "\\" + name),
  ...internalSymbolNames.map((name) => "\\" + name + "^2"),
  ...internalSymbolNames.map((name) => "\\" + name + "_1^2"),
  ...internalSymbolNames.map((name) => "\\mathbf{\\" + name + "}"),
  ...internalSymbolNames.map((name) => "\\boldsymbol{\\" + name + "}"),
  ...internalSymbolNames.map((name) => "\\operatorname{\\" + name + "}"),
  ...internalSymbolNames.map((name) => "\\@binrel{\\" + name + "}{y}"),
  ...internalSymbolNames.map((name) => "\\@binrel{x}{\\" + name + "}"),
  String.raw`\html@mathml{a}{b}`,
  String.raw`\html@mathml{\frac12}{\sqrt2}`,
  String.raw`\html@mathml{a}{b}^2`,
  String.raw`\html@mathml{}{}`,
  String.raw`\html@mathml x y`,
  String.raw`\html@mathml a b`,
  String.raw`\html@mathml a {b}`,
  String.raw`\html@mathml {a} b`,
  String.raw`\html@mathml{a}{b}_1^2`,
  String.raw`\html@mathml{x}{\text{}}`,
  String.raw`\html@mathml{x}{\relax}`,
  String.raw`\html@mathml{x}{{}}`,
  String.raw`\html@mathml{x}{a+b}`,
  String.raw`\html@mathml{x}{\text{a} b}`,
  String.raw`\html@mathml{x}{\mathbf{a}}`,
  String.raw`\html@mathml{x}{\html@mathml{a}{b}}`,
  String.raw`\html@mathml{\html@mathml{a}{b}}{c}`,
  String.raw`\html@mathml{\def\a{x}}{y}`,
  String.raw`\html@mathml{\text{a\'{e}}}{b}`,
  String.raw`\text{\html@mathml{a}{b}}`,
  String.raw`\text{\html@mathml{x}{\textbf{b}}}`,
  String.raw`\text{\html@mathml{x}{b c}}`,
  String.raw`\text{\html@mathml{x}{{b}}}`,
  String.raw`\text{\html@mathml{x}{$b$}}`,
  String.raw`\text{\html@mathml{x}{b\&c}}`,
  String.raw`\text{a \html@mathml{x}{\textbf{b} c} d}`,
  String.raw`\text{a\html@mathml{x}{b}c}`,
  String.raw`\text{\html@mathml{x}{}}`,
  String.raw`\text{\html@mathml{x}{\relax}}`,
  String.raw`\text{\html@mathml{x}{\$}}`,
  String.raw`\def\a{x}\html@mathml{\a}{b}`,
  String.raw`\def\a{x}\html@mathml{a}{\a}`,
  String.raw`\def\a#1{\html@mathml{#1}{#1}}\a{x}`,
  String.raw`\operatorname{\html@mathml{a}{b}}`,
  String.raw`\mathbf{\html@mathml{a}{b}}`,
  String.raw`\sqrt{\html@mathml{a}{b}}`,
  String.raw`\@binrel{x}{y}`,
  String.raw`\@binrel{=}{y}`,
  String.raw`\@binrel{+}{y}`,
  String.raw`\@binrel{*}{y}`,
  String.raw`\@binrel{-}{y}`,
  String.raw`\@binrel{<}{y}`,
  String.raw`\@binrel{>}{y}`,
  String.raw`\@binrel{,}{y}`,
  String.raw`\@binrel{;}{y}`,
  String.raw`\@binrel{:}{y}`,
  String.raw`\@binrel{\mathbin{x}}{y}`,
  String.raw`\@binrel{\mathrel{x}}{y}`,
  String.raw`\@binrel{\mathord{x}}{y}`,
  String.raw`\@binrel{\alpha}{y}`,
  String.raw`\@binrel{a=}{y}`,
  String.raw`\@binrel{{=}}{y}`,
  String.raw`\@binrel{={}}{y}`,
  String.raw`\@binrel{}{y}`,
  String.raw`\@binrel{\frac12}{y}`,
  String.raw`\@binrel x y`,
  String.raw`\@binrel{x}{y}^2`,
  String.raw`\@binrel{=}{{y}}`,
  String.raw`\@binrel{+}{{y}}`,
  String.raw`\mathrel{\@binrel{x}{y}}`,
  String.raw`\@binrel{=}{\relax}`,
  String.raw`\@binrel{=}\relax`,
  String.raw`\@binrel{=}{{\relax}}`,
  String.raw`\@binrel{=}{\text{}}`,
  String.raw`\@binrel{=}{\text{foo}}`,
  String.raw`\@binrel{=}{\operatorname{foo}}`,
  String.raw`\@binrel{=}{\mathbf{y}}`,
  String.raw`\@binrel{\le}{y}`,
  String.raw`\@binrel{\times}{y}`,
  String.raw`\@binrel{\neq}{y}`,
  String.raw`\@binrel{\not}{y}`,
  String.raw`\@binrel{\iff}{y}`,
  String.raw`\@binrel{\cdotp}{y}`,
  String.raw`\@binrel{\ordinarycolon}{y}`,
  String.raw`\@binrel{\le^2}{y}`,
  String.raw`\@binrel{\le_1}{y}`,
  String.raw`\@binrel{\le'}{y}`,
  String.raw`\@binrel{\le{} }{y}`,
  String.raw`\@binrel{=}{\html@mathml{a}{y}}`,
  String.raw`\operatorname@ x`,
  String.raw`\operatorname@{x}`,
  String.raw`\operatorname@ x^2`,
  String.raw`\operatorname@ foo_1^2`,
  String.raw`\operatorname@{}`,
  String.raw`\operatorname@\alpha`,
  String.raw`\operatorname@\relax`,
  String.raw`\mathbf{\operatorname@{x}}`,
  String.raw`\operatorname@{\text{foo}}`,
  String.raw`\operatorname@\sin`,
  String.raw`\operatorname@ x\limits_1^2`,
  String.raw`\operatorname@ x\nolimits_1^2`,
  String.raw`\operatorname@{x}\limits_1`,
  String.raw`\operatorname@{x}\nolimits_1`,
  String.raw`\operatorname@*`,
  String.raw`\operatorname@{*}`,
  String.raw`\operatorname@**`,
  String.raw`\displaystyle\operatorname@{x}^2`,
  String.raw`\displaystyle\operatorname@{x}\limits_1^2`,
];

const lineBreakParityCases = [
  String.raw`\text{a\\b}`,
  String.raw`\text{a\\}`,
  String.raw`\text{\\}`,
  String.raw`\text{a\\\\b}`,
  String.raw`\text{a\\[1em]b}`,
  String.raw`\text{a\\*b}`,
  String.raw`\text{a\\*[2pt]b}`,
  String.raw`\text{a\\[0pt]b}`,
  String.raw`\text{a\\[-1pt]b}`,
  String.raw`\text{a\\ [1em]b}`,
  String.raw`\text{a \\ b}`,
  String.raw`\text{a\\[1em] b}`,
  String.raw`\text{a\\[ 1em ]b}`,
  String.raw`\text{a\\[1.5pt]b}`,
  String.raw`\text{a\\[1mu]b}`,
  String.raw`\text{a\\[1ex]b}`,
  String.raw`\text{a\\[2bp]b}`,
  String.raw`\text{a\\[1pc]b}`,
  String.raw`\text{a\\[1mm]b}`,
  String.raw`\text{a\\[1cm]b}`,
  String.raw`\text{a\\[1in]b}`,
  String.raw`\text{a\\[1px]b}`,
  String.raw`\text{a\\[1dd]b}`,
  String.raw`\text{a\\[1cc]b}`,
  String.raw`\text{a\\[1nd]b}`,
  String.raw`\text{a\\[1nc]b}`,
  String.raw`\text{a\\[1sp]b}`,
  String.raw`\textbf{a\\b}`,
  String.raw`\textit{a\\b}`,
  String.raw`\textsf{a\\b}`,
  String.raw`\texttt{a\\b}`,
  String.raw`\textrm{a\\b}`,
  String.raw`\fbox{a\\b}`,
  String.raw`\colorbox{yellow}{a\\b}`,
  String.raw`\fcolorbox{red}{blue}{a\\b}`,
  String.raw`\raisebox{2pt}{a\\b}`,
  String.raw`\reflectbox{a\\b}`,
  String.raw`\angl{a\\b}`,
  String.raw`\text{a\newline b}`,
  String.raw`\newline x`,
  String.raw`\text{a\textbf{b\\c}d}`,
  String.raw`\text{{{a\\b}}}`,
  "\\text{a%x\n\\\\b}",
  String.raw`\text{\href{https://x}{a\\b}}`,
  String.raw`\operatorname{\text{a\\b}}`,
  String.raw`\mathsf{\text{a\\b}}`,
  String.raw`\text{\textcolor{red}{a\\b}}`,
  String.raw`\text{a\\[1em]\textbf{b}}`,
  String.raw`\\`,
  String.raw`a\\b`,
  String.raw`\\[1em]`,
  String.raw`a\\[1em]b`,
  String.raw`\\[0pt]`,
  String.raw`\\[-1pt]`,
  String.raw`\\[ 1em ]`,
  String.raw`\\ [1em]`,
  String.raw`\\*`,
  String.raw`\\[1mu]`,
  String.raw`\\[1ex]`,
  String.raw`\\[1.5pt]`,
  String.raw`\text{a \\ b}`,
  "\\text{a\\\\\nb}",
  String.raw`\text{$a\\b$}`,
  String.raw`\text{a\html@mathml{x}{\\}b}`,
];

const relaxEdgeParityCases = [
  String.raw`\sqrt{\relax}`,
  String.raw`\sqrt[\relax]{x}`,
  String.raw`\sqrt[3]\relax`,
  String.raw`\frac\relax12`,
  String.raw`\frac\relax\relax`,
  String.raw`\frac{\relax}12`,
  String.raw`\mathbf\relax`,
  String.raw`\mathrm\relax`,
  String.raw`\boldsymbol\relax`,
  String.raw`\boldsymbol{\relax}`,
  String.raw`\bm\relax`,
  String.raw`\phantom\relax`,
  String.raw`\phantom{\relax}`,
  String.raw`\phantom{\relax x}`,
  String.raw`\hphantom\relax`,
  String.raw`\hphantom{\relax x}`,
  String.raw`\vphantom\relax`,
  String.raw`\smash\relax`,
  String.raw`\fbox\relax`,
  String.raw`\fbox{\relax}`,
  String.raw`\angl\relax`,
  String.raw`\angl{\relax}`,
  String.raw`\colorbox{yellow}{\relax}`,
  String.raw`\fcolorbox{red}{blue}{\relax}`,
  String.raw`\raisebox{2pt}{\relax}`,
  String.raw`\reflectbox{\relax}`,
  String.raw`\reflectbox\relax`,
  String.raw`\text\relax`,
  String.raw`\text{a\relax b}`,
  String.raw`\textbf\relax`,
  String.raw`\textrm\relax`,
  String.raw`\textit\relax`,
  String.raw`\operatorname\relax`,
  String.raw`\operatorname@\relax`,
  String.raw`\mathop{\relax}`,
  String.raw`\mathord{\relax}`,
  String.raw`\mathbin{\relax}`,
  String.raw`\mathrel{\relax}`,
  String.raw`\mathinner{\relax}`,
  String.raw`\boxed\relax`,
  String.raw`\cancel\relax`,
  String.raw`\textcolor{red}\relax`,
  String.raw`\color{red}\relax`,
  String.raw`\overbrace\relax`,
  String.raw`\underbrace\relax`,
  String.raw`\hat\relax`,
  String.raw`\overline\relax`,
  String.raw`\underline\relax`,
  String.raw`\@binrel{=}\relax`,
  String.raw`\@binrel{x}\relax`,
  String.raw`\html@mathml{x}{\relax}`,
  String.raw`\html@mathml{\relax}{y}`,
  String.raw`x\relax^2`,
  String.raw`\relax^2`,
  String.raw`\frac\relax12`,
];

const nestedEmptyTextParityCases = [];
for (const wrapper of [
  String.raw`\sqrt{%}`, String.raw`\frac{%}{2}`, String.raw`\frac{2}{%}`,
  String.raw`\mathbf{%}`, String.raw`\hat{%}`, String.raw`\boxed{%}`,
  String.raw`\cancel{%}`, String.raw`\textcolor{red}{%}`, String.raw`\overline{%}`,
  String.raw`\underline{%}`, String.raw`\overset{%}{x}`, String.raw`\underset{%}{x}`,
  String.raw`\stackrel{%}{=}`, String.raw`\left(%\right)`, String.raw`\mathord{%}`,
  String.raw`\mathbin{%}`, String.raw`\mathrel{%}`, String.raw`\mathinner{%}`,
  String.raw`\html@mathml{x}{%}`, String.raw`\html@mathml{%}{x}`,
  String.raw`\@binrel{=}{%}`, String.raw`\@binrel{%}{y}`,
  String.raw`\operatorname@{%}`, String.raw`\operatorname@{%}x`,
  String.raw`\sqrt{\html@mathml{x}{%}}`, String.raw`\frac{\html@mathml{x}{%}}{2}`,
  String.raw`\operatorname{%}`, String.raw`\operatorname{x%}`, String.raw`\text{a % b}`,
  String.raw`\textbf{%}`, String.raw`\fbox{%}`, String.raw`\angl{%}`,
  String.raw`\colorbox{yellow}{%}`, String.raw`\fcolorbox{red}{blue}{%}`,
  String.raw`\raisebox{2pt}{%}`, String.raw`\reflectbox{%}`, String.raw`\sout{%}`,
  String.raw`\textcircled{%}`,
]) {
  for (const inner of [
    String.raw`\text{}`, String.raw`\text{{}}`, String.raw`\text{\relax}`, String.raw`\text{ }`,
  ]) nestedEmptyTextParityCases.push(wrapper.replace("%", inner));
}

const operatorFragmentParityCases = [];
for (const fragment of [
  String.raw`\operatorname@{x}`, String.raw`\operatorname{x}`,
  String.raw`\operatornamewithlimits{x}`, String.raw`\sin`, String.raw`\lim`,
  String.raw`\argmax`, String.raw`\varlimsup`, String.raw`\operatorname@{x}^2`,
]) {
  for (const wrapper of [
    String.raw`\sqrt{%}`, String.raw`\sqrt[3]{%}`, String.raw`\frac{%}{y}`,
    String.raw`\frac{y}{%}`, String.raw`\dfrac{%}{y}`, String.raw`\tfrac{%}{y}`,
    String.raw`\binom{%}{y}`, String.raw`\overline{%}`, String.raw`\underline{%}`,
    String.raw`\hat{%}`, String.raw`\vec{%}`, String.raw`\overbrace{%}`,
    String.raw`\underbrace{%}`, String.raw`\boxed{%}`, String.raw`\cancel{%}`,
    String.raw`\textcolor{red}{%}`, String.raw`\mathbf{%}`, String.raw`\mathrm{%}`,
    String.raw`\overset{%}{y}`, String.raw`\underset{%}{y}`, String.raw`\stackrel{%}{=}`,
    String.raw`\left({%}\right)`, String.raw`\mathord{%}`, String.raw`\mathbin{%}`,
    String.raw`\mathinner{%}`, String.raw`\@binrel{=}{%}`,
    String.raw`\html@mathml{x}{%}`,
  ]) operatorFragmentParityCases.push(wrapper.replace("%", fragment));
}
operatorFragmentParityCases.push(
  String.raw`{\operatorname@{x}}`, String.raw`{\operatorname@{x}}^2`,
  String.raw`a{\operatorname@{x}}b`, String.raw`\operatorname{\operatorname@{x}}`,
  String.raw`\sqrt{{\operatorname@{x}}}`, String.raw`{a{\operatorname@{x}}b}`,
);

const htmlMathmlOperatorFragmentRenderParityCases = [];
{
  const fragments = [
    "\\operatorname{.}", "\\operatorname@.2", "\\operatorname@{x}",
    "\\operatornamewithlimits{argmax}", "\\operatorname*{arg\\,max}",
    "\\sin", "\\lim", "\\sum", "\\argmax", "\\operatorname{1}2",
    "\\operatorname{.}^2", "\\operatorname{\\text{rank}}",
    "\\operatorname@{\\frac12}", "\\operatorname{😀}",
  ];
  const prefixes = [
    "", "\\let\\z=\\relax ", "\\def\\op{\\operatorname}\\def\\a{}\\a ",
  ];
  const wrappers = [
    "%", "\\hat{%}", "\\sqrt{%}", "\\sqrt[3]{%}", "\\frac{%}{2}", "\\frac{2}{%}",
    "\\overline{%}", "\\underline{%}", "\\mathbf{%}", "\\mathrm{%}",
    "\\operatorname{%}", "\\boxed{%}", "\\overset{%}{y}", "\\underset{y}{%}",
    "\\stackrel{%}{=}", "\\textcolor{red}{%}", "\\left({%}\\right)", "\\mathord{%}",
    "\\mathbin{%}", "\\mathrel{%}", "\\mathinner{%}", "{%}^2", "{%}_1", "\\not{%}",
    "{%}2", "1{%}2", "\\text{a $%$ b}", "\\html@mathml{x}{%}", "\\@binrel{=}{%}",
    "\\cancel{%}", "\\begin{matrix}%&x\\\\y&z\\end{matrix}",
  ];
  for (const prefix of prefixes) {
    for (const fragment of fragments) {
      const branch = "\\html@mathml{a}{" + fragment + "}";
      for (const wrapper of wrappers) {
        htmlMathmlOperatorFragmentRenderParityCases.push(prefix + wrapper.replace("%", branch));
      }
      for (const suffix of [
        "1" + branch + "2", branch + "^2", branch + "_1^2",
        "\\html@mathml{x}{" + branch + "}",
        "\\def\\h{\\html@mathml{a}{" + fragment + "}}\\h+\\h",
        "\\begin{matrix}" + branch + "&1\\\\2&3\\end{matrix}",
      ]) htmlMathmlOperatorFragmentRenderParityCases.push(prefix + suffix);
    }
    for (const fragment of [
      "\\operatorname{.}", "\\sin", "\\sum", "\\operatorname{1}2", "\\operatorname{.}^2",
    ]) {
      htmlMathmlOperatorFragmentRenderParityCases.push(
        prefix + "1{" + fragment + "}2",
        prefix + "\\hat{" + fragment + "}",
        prefix + "1{\\html@mathml{a}{" + fragment + "}}2",
      );
    }
  }
}

const directTrailingDotRenderParityCases = [];
{
  const fragments = [
    "\\operatorname{.}", "\\operatorname@.2", "\\operatorname@{x}",
    "\\operatornamewithlimits{argmax}", "\\operatorname*{arg\\,max}",
    "\\sin", "\\lim", "\\sum", "\\int", "\\argmax", "\\varlimsup",
    "\\operatorname{1}", "\\operatorname{1}2", "\\operatorname{.}2",
    "\\operatorname{.}^2", "\\operatorname{\\text{rank}}",
    "\\operatorname@{\\frac12}", "\\operatorname{😀}",
    "\\operatorname{\\mathbf{x}}", "\\operatorname{\\alpha}",
    "\\operatorname{a\\,b}",
  ];
  for (const fragment of fragments) {
    const base = "1.{" + fragment + "}2";
    directTrailingDotRenderParityCases.push(
      base,
      "\\hat{" + base + "}",
      "\\sqrt{" + base + "}",
      "\\frac{" + base + "}{3}",
      base + "^2",
    );
  }
  for (const source of [
    "1.{2}3", "12.{2}3", "1.{12}3", "1.{x}2", "1.{.}2", "1.{,}2",
    "1.{{2}}3", "1.{.2}3", "1.{2.3}4", "1.{2}^2", "1.{2}_2",
    "1.{2}.3", "1.{2}{,}3", "1.{2}{.}3", "1.2.{3}", "1.2.{3}4",
    "1.2.{.5}3", "1. {2}3", "1.%c\n{2}3", "1.%c\r\n{2}3",
    "1.\\relax{2}3", "1.\\relax\\relax{2}3", "1.\\relax%c\n{2}3",
    "\\mathbf{1.{2}3}", "\\mathbf{1.2.{3}4}", "\\frac{1.{2}3}{4}",
    "\\sqrt{1.{2}3}", "\\hat{1.{2}3}", "\\boxed{1.{2}3}",
    "\\left(1.{2}3\\right)", "\\text{a $1.{2}3$ b}",
    "\\begin{matrix}1.{2}3&x\\end{matrix}", "\\mathrm{1.{2}3}",
    "1.{\\html@mathml{a}{\\operatorname{.}}}2",
    "\\sqrt{1.{\\operatorname{.}}2}", "\\frac{1.{\\operatorname{.}}2}{3}",
    "12.{.5}3", "1.{2}3 4", "\\operatorname{1.{2}3}", "\\text{$1.{2}3$}",
    "1.{}2", "1.{ }2", "1. {x}2", "1.{2}%c\n3",
  ]) directTrailingDotRenderParityCases.push(source);
}

const macroDefinitionEdgeParityCases = [
  String.raw`\def[a]{x}`, String.raw`\def1{a}1`, String.raw`\def a{x}a`,
  String.raw`\def!{x}!`, String.raw`\def={x}=`, String.raw`\def*{x}*`,
  String.raw`\def;{x};`, String.raw`\def\\{x}`, String.raw`\def\{{x}`,
  String.raw`\def\}{x}`, String.raw`\def1{a}12`, String.raw`\def a{b}\text{a}`,
  String.raw`\def a{b}a^2`, String.raw`\def a{b}a_i`, String.raw`\def a{b}\frac a2`,
  String.raw`{\def a{b}a}a`, String.raw`{\def a{b}a}{a}`,
  String.raw`\def a{b}{\def a{c}a}a`, String.raw`\def a{b}\edef\y{a}\y`,
  String.raw`\def a{b}\xdef\y{a}\y`, String.raw`\def a{b}\edef a{c}a`,
  String.raw`\def a{b}\noexpand a`, String.raw`\def a{b}\noexpand a c`,
  String.raw`\def a{b}\expandafter a c`, String.raw`\def a{b}\expandafter a c d`,
  String.raw`\def a#1{[#1]}\expandafter a b c`, String.raw`\def1{x}12`,
  String.raw`\def1{x}21`, String.raw`\let[a]{x}`, String.raw`\let[a]{x}a`,
  String.raw`\let[a]{x}[`, String.raw`\let[a]{b}[`, String.raw`\let1=a`,
  String.raw`\let1a`, String.raw`\let1=a1`, String.raw`\let!=a!`,
  String.raw`\let\x`, String.raw`\let\x\x`, String.raw`\let\x x y`,
  String.raw`\futurelet\x`, String.raw`\futurelet\x y`, String.raw`\futurelet\x y z`,
  String.raw`\futurelet[a]{x}`, String.raw`\futurelet1 a b`,
  String.raw`\futurelet\x {y} z`, String.raw`\futurelet\x y{z}`,
  String.raw`\newcommand\x y`, String.raw`\newcommand\x{y}\x`,
  String.raw`\newcommand\x y\x`, String.raw`\newcommand{\x}{y}\x`,
  String.raw`\newcommand{\x}y\x`, String.raw`\newcommand\x1`,
  String.raw`\newcommand\x y z`, String.raw`\renewcommand{a}{x}a`,
  String.raw`\renewcommand1{x}1`, String.raw`\providecommand{a}{x}a`,
  String.raw`\providecommand1{x}1`, String.raw`\renewcommand*{x}*`,
  String.raw`\providecommand*{x}*`, String.raw`\renewcommand[{x}[`,
  String.raw`\renewcommand]{x}]`, String.raw`\providecommand[{x}[`,
  String.raw`\providecommand]{x}]`, String.raw`\renewcommand({x}(`,
  String.raw`\renewcommand!{x}!`, String.raw`\renewcommand={x}=`,
  String.raw`\renewcommand-{x}-`,
];

const mathChoiceEdgeParityCases = [
  String.raw`\mathchoice{a}{b}{c}{d}`, String.raw`\mathchoice {a}{b}{c}{d}`,
  String.raw`\mathchoice{a}{b}{c}{d}^2`, String.raw`\mathchoice{a}{b}{c}{d}_1`,
  String.raw`\mathchoice{a}{b}{c}{d}_1^2`, String.raw`\mathchoice{ab}{cd}{ef}{gh}^2`,
  String.raw`\mathchoice{}{a}{b}{c}`, String.raw`\mathchoice{a}{}{b}{c}`,
  String.raw`\mathchoice[a]{x}`, String.raw`\mathchoice [a]{x}`,
  String.raw`\mathchoice{x}{y}{z}{w}`,
  String.raw`\mathchoice\frac12{x}{y}{z}`, String.raw`\mathchoice\frac12{x}{y}{z}^2`,
  String.raw`\mathchoice\dfrac12{x}{y}{z}`, String.raw`\mathchoice\binom12{x}{y}{z}`,
  String.raw`\mathchoice\genfrac{}{}{}{}{1}{2}{x}{y}{z}`,
  String.raw`\mathchoice\mathrm x{y}{z}{w}`, String.raw`\mathchoice\mathbf{x}{y}{z}{w}`,
  String.raw`\mathchoice\text{hi}{y}{z}{w}`,
  String.raw`\mathchoice\html@mathml a b{x}{y}{z}`,
  String.raw`\mathchoice\int{x}{y}{z}`,
  "\\mathchoice%c\n{a}{b}{c}{d}", "\\mathchoice{a}%c\n{b}{c}{d}",
  String.raw`\mathchoice{\frac12}{x}{y}{z}`, String.raw`\mathchoice{\alpha}x{y}{z}`,
  String.raw`\mathchoice{\text{a}}x{y}{z}`, String.raw`\mathchoice{\relax}{a}{b}{c}`,
  String.raw`\mathchoice{a}{\relax}{b}{c}`,
  String.raw`\mathchoice{\operatorname@{x}}{y}{z}{w}`,
];

const builtinOverrideCommands = [
  "frac", "dfrac", "tfrac", "cfrac", "binom", "genfrac", "sqrt", "left", "right",
  "begin", "end", "text", "textrm", "textbf", "textit", "texttt", "operatorname",
  "operatorname@", "operatornamewithlimits", "mathchoice", "mathbf", "mathit",
  "mathrm", "mathsf", "mathtt", "mathbb", "mathfrak", "mathcal", "color", "textcolor",
  "colorbox", "fcolorbox", "boxed", "fbox", "angl", "overset", "underset", "stackrel",
  "cancel", "phase", "sum", "int", "alpha", "sin", "lim", "hat", "vec", "overline",
  "underline", "overbrace", "underbrace", "mathbin", "mathrel", "mathord", "mathinner",
  "mathop", "bigl", "Bigr", "middle", "phantom", "hphantom", "vphantom", "smash",
  "substack", "displaystyle", "textstyle", "scriptstyle", "scriptscriptstyle", "rm",
  "bf", "it", "sf", "tt", "cal", "rule", "kern", "hspace", "not", "pmod", "pod", "mod",
  "bmod", "href", "url", "htmlClass", "htmlId", "htmlStyle", "htmlData",
  "includegraphics", "tag", "notag", "nonumber", "relax", "hbox", "acute",
];
const builtinOverrideParityCases = [];
for (const name of builtinOverrideCommands) {
  const command = "\\" + name;
  builtinOverrideParityCases.push(
    "\\def" + command + "{x}" + command,
    "\\def" + command + "#1{#1+#1}" + command + " y",
    "\\renewcommand{" + command + "}{z}" + command,
    "\\providecommand{" + command + "}{q}\\def" + command + "{w}" + command,
    "\\let" + command + "=\\relax" + command,
    "{\\def" + command + "{x}" + command + "}",
    "\\gdef" + command + "{x}" + command,
  );
}
const builtinOverrideEdgeParityCases = [
  String.raw`\def\frac#1#2{#2+#1}\frac{1}{2}`,
  String.raw`\renewcommand{\frac}[2]{#1}\frac12`,
  String.raw`\renewcommand\frac{x}\frac`,
  String.raw`\providecommand{\frac}{x}\frac12`,
  String.raw`\def\sqrt#1{#1!}\sqrt2`,
  String.raw`\def\sqrt[#1]#2{#1#2}\sqrt[3]{x}`,
  String.raw`\def\left{x}\left`,
  String.raw`\def\right{x}\right`,
  String.raw`\def\left#1{#1}\left( x`,
  String.raw`\def\begin#1{#1}\begin{matrix}`,
  String.raw`\def\text#1{#1}\text{x}`,
  String.raw`\def\text{x}\text{x}`,
  String.raw`\def\text#1{[#1]}\text{x}`,
  String.raw`\def\text#1{#1+#1}\text{x}`,
  String.raw`\def\color{x}\color`,
  String.raw`\def\color#1{#1}\color{red}`,
  String.raw`\def\mathbf#1{\mathit{#1}}\mathbf{x}`,
  String.raw`\def\mathbf{x}\mathbf`,
  String.raw`\def\operatorname{x}\operatorname{y}`,
  String.raw`\def\overset#1#2{#1+#2}\overset ab`,
  String.raw`\def\genfrac{x}\genfrac`,
  String.raw`\def\mathchoice{x}\mathchoice{a}{b}{c}{d}`,
  String.raw`\def\def{x}\def`,
  String.raw`\def\def#1{#1}\def abc`,
  String.raw`\def\newcommand{x}\newcommand`,
  String.raw`\def\let{x}\let`,
  String.raw`\def\futurelet{x}\futurelet`,
  String.raw`\def\noexpand{x}\noexpand`,
  String.raw`\def\relax{x}\relax`,
  String.raw`\def\relax#1{#1}\relax abc`,
  String.raw`\renewcommand{\relax}{x}\relax`,
  String.raw`\def\htmlClass#1#2{[#2]}\htmlClass{a  b}{x}`,
  String.raw`\def\htmlData#1#2{[#2]}\htmlData{a  b}{x}`,
  String.raw`\def\includegraphics#1{\mathbf{x}}\includegraphics{x.png}`,
  String.raw`\def\frac{x}{\frac}y`,
  String.raw`{\def\frac{x}\frac}\frac12`,
  String.raw`\def\frac{x}{\let\frac=\relax\frac}\frac12`,
  String.raw`\let\foo=\frac\def\frac{\relax}\foo12`,
  String.raw`\def\frac{\relax}\let\foo=\frac\foo12`,
  String.raw`\def\a{x}\def\a{y}\a`,
  String.raw`\let\frac=\relax\frac12`,
  String.raw`\def\frac#1[x]{#1}\frac y[x]`,
  String.raw`\def\overset#1#2{#1#2}\overset{x}{y}`,
  String.raw`\def\textcolor#1#2{#2}\textcolor{red}{x}`,
  String.raw`\def\xrightarrow{x}\xrightarrow`,
  String.raw`\def\over{x}\over`,
  String.raw`\renewcommand{\sqrt}{x}\sqrt2`,
  String.raw`\renewcommand{\@char}{x}\@char`,
  String.raw`\renewcommand{\textdegree}{x}\text{\textdegree}`,
  String.raw`\renewcommand{\i}{x}\text{\i}`,
  String.raw`\renewcommand{\i}{x}\i`,
  String.raw`\let\foo=\frac\foo12`,
  String.raw`\def\a{x}\def\b{\a}\edef\a{y}\b`,
  String.raw`\def\a{x}\def\b{\a}\xdef\a{y}\b`,
  String.raw`\def\a{x}\edef\a{\a}\a`,
  String.raw`\edef\frac{x}\frac`,
  String.raw`\xdef\color{x}\color`,
  String.raw`\def\a{x}\edef\b{\noexpand\a}\def\a{y}\b`,
  String.raw`\def\a{x}\edef\b{\noexpand\frac}\b12`,
  String.raw`\def\frac{x}\edef\b{\frac}\b`,
  String.raw`\edef\a{\noexpand\frac}\def\frac{x}\a12`,
  String.raw`\def\frac{x}\xdef\a{\frac}\a`,
  String.raw`\def\frac{x}\let\b=\frac\def\frac{y}\b\b`,
  String.raw`\let\f=\frac\def\frac{x}\f12`,
  String.raw`\def\frac#1#2{#2#1}\let\f=\frac\f12`,
  String.raw`\def\left{x}\left^2`,
  String.raw`\def\sum{x}\sum_1^2`,
  String.raw`\def\alpha{x}\alpha^2`,
  String.raw`\def\frac{x}\frac^2`,
  String.raw`\def\mathchoice#1#2#3#4{#2}\mathchoice{a}{b}{c}{d}`,
  String.raw`\def\overset#1#2{#1+#2}\overset xy`,
  String.raw`\def\operatorname#1{[#1]}\operatorname{rank}_1`,
  String.raw`\def\left#1{[#1]}\left x`,
  String.raw`\def\right#1{[#1]}\right x`,
  String.raw`\def\begin#1{<#1>}\begin{matrix}`,
  String.raw`\def\end#1{<#1>}\end{matrix}`,
  String.raw`\def\boxed#1{(#1)}\boxed{x}`,
  String.raw`\def\overbrace#1{#1}\overbrace{x}^2`,
  String.raw`\def\color#1{[#1]}\color{red}`,
  String.raw`\def\textcolor#1#2{[#1#2]}\textcolor{red}{x}`,
  String.raw`\def\a{x}\gdef\a{y}\a`,
  String.raw`{\def\a{x}\gdef\b{x}}\b`,
  String.raw`\def\a#1{\def\a{#1}}\a{x}\a`,
  String.raw`\def\a#1{\def\a{#1}}\a{x}\a{y}\a`,
  String.raw`\def\a{x}\left({\def\a{y}\a}\right)\a`,
  String.raw`\def\a{x}{\def\a{y}\a}\a`,
  String.raw`\def\a{x}\begin{matrix}\def\a{y}\a&a\end{matrix}\a`,
  String.raw`\def\\alpha{x}\begin{matrix}\alpha&a\end{matrix}`,
  String.raw`\def\alpha{x}\begin{matrix}\alpha&a\end{matrix}`,
  String.raw`\def\a{x}\text{\def\a{y}\a}\a`,
  String.raw`\def\a{x}\fbox{\def\a{y}\a}\a`,
  String.raw`\def\a{x}\edef\b{\def\a{y}}\b\a`,
  String.raw`\def\a{x}\let\b\a\def\a{y}\b\a`,
  String.raw`\def\a#1{\a#1}\def\a#1{#1}\a x`,
  String.raw`\def\a{x}\global\def\a{y}\a`,
  String.raw`\def\a{x}{\def\a{y}}\a`,
  String.raw`\begingroup\def\frac{x}\frac\endgroup\frac12`,
  String.raw`\def\a{x}\futurelet\b\a\a\b`,
  String.raw`\def\a{x}\noexpand\a\a`,
  String.raw`\def\frac{x}\noexpand\frac\frac`,
  String.raw`\def\a{x}\def\textbf#1{[#1]}\text{a \textbf{b} c}`,
  String.raw`\def\text#1{#1+#1}\text{x}`,
  String.raw`\def\text{x}\text{a \text b}`,
  String.raw`\def\textbf#1{[#1]}\text{a \textbf{b} c}`,
  String.raw`\def\color{red}\text{\color}`,
  String.raw`\def\htmlClass#1#2{#2}\text{a\htmlClass{x  y}{b}c}`,
  String.raw`\def\a{x}\text{a \htmlClass{x  y}{b} c}`,
  String.raw`\def\a{x}\text{a \htmlClass{\a}{b} c}`,
  // Trailing `#` before the definition group.
  String.raw`\def\a#1#{#1}\a 1{x}`,
  String.raw`\def\a#1#{#1}\a 1{y}z`,
  String.raw`\def\a#1#{#1}\a 12{x}`,
  String.raw`\def\a#1#2#{#1#2}\a 12{x}`,
  String.raw`\def\a#1#{A#1B}\a 1{x}`,
  String.raw`\def\a#1#{A#1B}\a 1{y}z`,
  String.raw`\edef\a#{}`,
  String.raw`\def\a#{}`,
  String.raw`\xdef\a#{}`,
  String.raw`\edef\a#1#{#1}\a 1{x}`,
  // Zero-parameter macro bodies keep literal parameter markers.
  String.raw`\def\a{a#1}`,
  String.raw`\edef\a{a#1}`,
  String.raw`\xdef\a{a#1}`,
];
const rawArgumentParityCases = [
  String.raw`\htmlClass{a b}{x}`, String.raw`\htmlClass{a  b}{x}`,
  String.raw`\htmlClass{  a  b  }{x}`, String.raw`\htmlClass{a	b}{x}`,
  "\\htmlClass{a\nb}{x}", "\\htmlClass{a\r\nb}{x}",
  String.raw`\htmlClass{\c}{x}`, String.raw`\htmlClass{\c b}{x}`,
  String.raw`\htmlClass{a\c b}{x}`, String.raw`\htmlClass{\alpha beta}{x}`,
  String.raw`\htmlClass{\alpha  beta}{x}`, "\\htmlClass{a%c\nb}{x}",
  String.raw`\htmlClass{a\%b}{x}`, String.raw`\htmlClass{a\{b\}c}{x}`,
  String.raw`\htmlClass{a{b}c}{x}`, String.raw`\htmlClass{a{b c}d}{x}`,
  String.raw`\htmlClass{{a}}{x}`, String.raw`\def\c{foo}\htmlClass{\c}{x}`,
  String.raw`\def\c{foo}\htmlClass{a\c b}{x}`,
  String.raw`\def\c{foo}\htmlClass{\c bar}{x}`,
  String.raw`\def\c{foo bar}\htmlClass{\c}{x}`,
  String.raw`\def\c{a b}\htmlClass{x\c y}{x}`,
  String.raw`\def\c{a#1}\htmlClass{\c}{x}`,
  String.raw`\htmlClass\c{x}`, String.raw`\def\c{foo}\htmlClass\c{x}`,
  String.raw`\def\c{a}\htmlClass\c{x}`, String.raw`\def\c{a b}\htmlClass\c{x}`,
  String.raw`\def\c{a}\htmlClass\c b{x}`, String.raw`\htmlClass\alpha{x}`,
  String.raw`\def\a{x}\htmlClass{\def\b{y}\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\edef\b{\a}\b}{z}`,
  String.raw`\def\a{x}\htmlClass{\let\b=\a\b}{z}`,
  String.raw`\def\a{x}\htmlClass{\frac12\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\unknown\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\a}{z}\a`,
  String.raw`\htmlClass{\text{a b}}{x}`, String.raw`\htmlClass{\frac12}{x}`,
  String.raw`\htmlClass{a\ b}{x}`, String.raw`\htmlClass{a\\b}{x}`,
  String.raw`\htmlClass{a\ c}{x}`, String.raw`\htmlClass{\a\b}{x}`,
  String.raw`\htmlClass{\rarr}{x}`, String.raw`\htmlClass{\rarr x}{x}`,
  String.raw`\htmlClass{a%c
 b}{x}`, "\\htmlClass{a\n b}{x}",
  "\\def\\b{z}\\htmlClass{a%c\n  \n b}{x}",
  String.raw`\def\b{z}\htmlClass{a%c
b}{x}`, "\\def\\b{z}\\htmlClass{a%c\n b}{x}",
  String.raw`\def\a{x}\htmlClass{\noexpand\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\message{hi}\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\expandafter\a\a}{z}`,
  String.raw`\def\a{x}\htmlClass{\def\b{\a}\b}{z}`,
  String.raw`\def\a{foo}\htmlClass{\a\a  bar}{z}`,
  String.raw`\htmlId{a  b}{x}`, String.raw`\htmlStyle{a:  b}{x}`,
  String.raw`\htmlData{k=a  b}{x}`, String.raw`\htmlData{\k=v}{x}`,
  String.raw`\def\k{foo}\htmlData{\k=v}{x}`,
  String.raw`\def\k{foo}\htmlData{k=\k}{x}`,
  String.raw`\htmlData{k=a\ b}{x}`,
  String.raw`\htmlData{a  b=c  d}{x}`,
  String.raw`\htmlData{k=a%c
 b}{x}`, String.raw`\htmlData{ =x}{y}`,
  String.raw`\htmlClass{ =x}{y}`, String.raw`\htmlData{{,}=x}{y}`,
  String.raw`\htmlData{k={,}}{x}`,
  String.raw`\def\c{https://e}\href{\c}{x}`,
  String.raw`\def\c{https://e}\url{\c}`,
  String.raw`\def\c{width=2em}\includegraphics[\c]{x.png}`,
  String.raw`\def\c{alt=a b}\includegraphics[\c]{x.png}`,
  String.raw`\includegraphics[width=2em, alt=a b]{x.png}`,
  String.raw`\def\c{image.png}\includegraphics{\c}`,
  String.raw`\def\c{x}\text{a \htmlClass{\c}{b} c}`,
  String.raw`\def\c{x}\text{a \htmlClass{x  y}{b} c}`,
  String.raw`\def\a{x}\text{a \htmlClass{x  y}{b} c}`,
  String.raw`\def\a{x}\text{a \htmlClass{\a}{b} c}`,
  String.raw`\htmlClass{a}{ \def\c{x}\c }`,
  String.raw`\htmlClass{}{x}`, String.raw`\htmlClass{ }{x}`,
  String.raw`\htmlClass{,}{x}`, String.raw`\htmlData{k= x }{y}`,
  String.raw`\htmlData{k = v}{y}`,
  String.raw`\htmlClass{a\  b}{x}`,
  String.raw`\htmlClass{\def\a{q}}{x}`,
  String.raw`\htmlClass{a\verb|b c|}{x}`,
  String.raw`\htmlClass{\verb|a b|}{x}`,
  String.raw`\def\a{x}\htmlClass{a{b  c}d}{z}`,
  String.raw`\htmlClass{\frac12}{x}`, String.raw`\htmlClass{\sqrt2}{x}`,
  String.raw`\def\a{x}\includegraphics[alt=\a  b]{x.png}`,
  String.raw`\includegraphics[a\ b]{x.png}`,
  String.raw`\includegraphics[\rarr]{x.png}`,
  String.raw`\def\c{alt=a  b}\includegraphics[\c]{x.png}`,
  String.raw`\includegraphics[alt=\c  d]{x.png}`,
];
const macroEdgeRejectionParityCases = [
  [String.raw`\newcommand{\frac}{x}`, false],
  [String.raw`\newcommand{\@char}{x}`, false],
  [String.raw`\providecommand{\i}{x}\i`, false],
  [String.raw`\providecommand{\textdegree}{x}\textdegree`, false],
  [String.raw`\def\a{a#1}\a`, false],
  [String.raw`\def\a{a##1}\a`, false],
  [String.raw`\def\a{a#x}\a`, false],
  [String.raw`\def\a#1#{#1}\a`, false],
  [String.raw`\def\a#1#{#1}\a{1}{x}`, false],
  [String.raw`{\def\a{x}\gdef\b{\a}}\b`, false],
  [String.raw`\def\frac{x}\futurelet\a\b\frac\a\b`, false],
  [String.raw`\htmlData{k={a,b}}{x}`, false],
  [String.raw`\htmlClass{\def\a{q}}{x}\a`, false],
  [String.raw`\def\a{x}\htmlClass{\def\b{y}\a}{z}\b`, false],
];
const rawArgumentErrorParityCases = [
  [String.raw`\def\a{x}\htmlData{foo}{x}`, false],
  [String.raw`\def\a{x}\htmlData{a=b,,c=d}{x}`, false],
  [String.raw`\def\a{x}\includegraphics[bad=1]{x.png}`, false],
  [String.raw`\def\a{x}\includegraphics[width=bad]{x.png}`, false],
  [String.raw`\def\a{x}\includegraphics[width=2zz]{x.png}`, false],
  [String.raw`\def\a{x}\htmlClass`, false],
  [String.raw`\htmlClass{a}`, false],
  [String.raw`\def\a{x}\htmlClass{a}`, false],
  [String.raw`\def\a{x}\includegraphics`, false],
  [String.raw`\def\a{x}\includegraphics[alt=]`, false],
  [String.raw`\htmlClass{`, false],
  [String.raw`\def\a#1#{#1}\a 1`, false],
  ["\\htmlClass{a\\", false],
  [String.raw`\htmlData{k=a,b}{x}`, false],
  [String.raw`\def\a{x}\htmlData{k}{x}`, false],
];
const unicodeScriptParityCases = [];
for (const character of "₊₋₌₍₎₀₁₂₃₄₅₆₇₈₉ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ") {
  unicodeScriptParityCases.push("x" + character);
}
for (const character of "⁺⁻⁼⁽⁾⁰¹²³⁴⁵⁶⁷⁸⁹ᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᵝᵞᵟᵠᵡᶿ") {
  unicodeScriptParityCases.push("x" + character);
}
unicodeScriptParityCases.push(
  "x²", "x³", "x¹²", "x⁰¹²³⁴⁵⁶⁷⁸⁹", "x₁₂", "x₀₁₂₃₄₅₆₇₈₉",
  "x⁺⁻", "x⁼", "x⁽y⁾", "x⁽⁾", "xᵦᵧ", "xᵩᵪ", "xᴬᴮ", "xᵃᵇᶜ",
  "x²_1", "x₂^3", "x^2₃", "x_{a}²", "x^3 ²", "x² ³", "x²²", "x²³",
  "x¹₂", "x^1²_2", "x^1_2³", "x_1₂", "x_{1}₂", "x₁₂^3", "x^3₁₂",
  "x²%c\n³", "x^3%c\r\n²", "x²\n³", "x²\t³", "x²%c\n ³", "x²%c\n\n³",
  "²²", "²₂", "²^2", "²_2", "x^²", "x_²", "x²{a}", String.raw`x²\alpha`,
  "\\mathbf{x²}", "\\mathrm{x²}", "\\hat{x}²", String.raw`\left(x\right)²`,
  "\\sum²", "\\sum_1²", "\\sum²_1", "\\sqrt{x}²", "\\frac12²", "\\sqrt[3]²",
  "\\text{x²}", "\\text{²²}", "\\textbf{x²}", "\\operatorname{x²}",
  "x^\\text{²}", "x_\\text{²}", String.raw`\def\a{x}\a²`, String.raw`\def\a{²}\a²`,
  String.raw`\def\a{x}²`, String.raw`\frac²{2}`, String.raw`\frac{²}{2}`,
  String.raw`\sqrt²`, String.raw`\mathbf{²}`, String.raw`\text{²}`, String.raw`\operatorname{²}`,
  String.raw`\begin{matrix}x²&y₂\end{matrix}`,
);

const textLigatureParityCases = [
  String.raw`\text{--}`, String.raw`\text{---}`, String.raw`\text{----}`,
  String.raw`\text{-----}`, String.raw`\text{------}`, "\\text{``}",
  String.raw`\text{''}`, "\\text{````}", String.raw`\text{''''}`,
  "\\text{```}", String.raw`\text{'''}`, "\\text{``a''}",
  String.raw`\text{a--b}`, String.raw`\text{a---b}`, String.raw`\text{a--b--c}`,
  String.raw`\text{x---y}`, "\\text{a``b''c}", String.raw`\text{a'b}`,
  "\\text{a`b}", String.raw`\text{a{-}{-}b}`, String.raw`\text{a-{--}b}`,
  String.raw`\text{a--{ }b}`, String.raw`\text{a\relax-b}`,
  String.raw`\text{a-\relax-b}`, "\\text{a-%c\n-b}", "\\text{a-%c\n  -b}",
  "\\text{a-\n-b}", "\\text{a-\n  -b}", "\\text{a%c\n b}",
  String.raw`\text{\@char{45}\@char{45}}`,
  String.raw`\text{a\@char{45}\@char{45}b}`,
  String.raw`\text{a-\@char{45}-b}`,
  String.raw`\text{\@char{39}\@char{39}}`,
  String.raw`\text{\@char{96}\@char{96}}`,
  String.raw`\text{\@char{96}a'}`,
  String.raw`\text{a-\textbf{-}b}`, String.raw`\text{\textbf{a--}b}`,
  String.raw`\text{a--\textbf{b}}`, String.raw`\text{\textbf{--}}`,
  String.raw`\textbf{--}`, String.raw`\textit{--}`, String.raw`\textsf{--}`,
  String.raw`\emph{--}`, String.raw`\textnormal{--}`,
  String.raw`\text{$-$-}`, String.raw`\text{--$-$}`, String.raw`\text{$-$$-$}`,
  String.raw`\texttt{--}`, String.raw`\texttt{---}`, "\\texttt{``}",
  String.raw`\texttt{''}`, String.raw`\text{\tt --}`, String.raw`\text{\tt ''}`,
  "\\text{\\tt ``}", String.raw`\text{a\texttt{--}b}`,
  String.raw`\text{a\texttt{''}b}`, "\\text{a\\texttt{``}b}",
  String.raw`\def\d{-}\text{a\d\d b}`, String.raw`\text{\def\a{--}\a\a}`,
  String.raw`\def\a{x}\text{a--\a--b}`, String.raw`\text{\text{a--}b--c}`,
  "\\text{\\emph{``a''}}", String.raw`\fbox{--}`,
  "\\fbox{``}", String.raw`\colorbox{yellow}{--}`,
  String.raw`\textcolor{red}{--}`, String.raw`\raisebox{2pt}{--}`,
  String.raw`\sout{--}`, String.raw`\textcircled{--}`,
  String.raw`\underline{--}`, String.raw`\hbox{--}`, "\\text{--%c\n--}",
  "\\text{--%c\n --}",
];

const textVerbParityCases = [
  String.raw`\text{\verb|a|}`, String.raw`\text{\verb+ab+}`,
  String.raw`\text{a\verb|b c|d}`, String.raw`\text{a\verb*|b c|d}`,
  String.raw`\text{\verb+x+y+}`, String.raw`\text{\verb||d}`,
  String.raw`\text{a\verb||b}`, String.raw`\text{a\verb*||b}`,
  String.raw`\text{a\verb a b}`, String.raw`\text{a\verb|b\relax c|d}`,
  String.raw`\text{a\verb|b$c|d}`, String.raw`\text{a\verb|b%c|d}`,
  String.raw`\text{a\verb|b\{c|d}`, String.raw`\text{a\verb|b{c|d}`,
  String.raw`\text{a\verb|b}c|d}`,
  String.raw`\text{a\verb|b c|d\verb|e f|g}`,
  String.raw`\textbf{a\verb|b c|d}`, String.raw`\textit{a\verb*|b c|d}`,
  String.raw`\text{a{b\verb|c|d}e}`, String.raw`\def\a{x}\text{\a\verb|b c|d}`,
  String.raw`\text{\verb|\alpha|}`, String.raw`\text{\verb|<>&|}`,
  String.raw`\text{a\verb~b c~d}`, String.raw`\text{\textbf\verb|x|}`,
  String.raw`\fbox{\verb|a b|}`, String.raw`\colorbox{yellow}{\verb|a b|}`,
  String.raw`\textcolor{red}{\verb|a b|}`, String.raw`\text{\verb|a|b}`,
];

const textLigatureDisplayParityCases = [
  String.raw`\tag{a--b}`, String.raw`\tag{a---b}`,
  "\\tag{``a''}", String.raw`\tag{\verb|x|}`,
];

const unicodeScriptErrorParityCases = [
  [String.raw`x²^2`, false], [String.raw`x²^2`, true],
  [String.raw`x²_1^3`, false], [String.raw`x₂_2`, false],
  [String.raw`x₂_2`, true], [String.raw`x²^3_4`, false],
  [String.raw`x²'`, false], [String.raw`x₂^2_3`, false],
  [String.raw`x^2₂^3`, false], [String.raw`x²²^3`, false],
  [String.raw`x² ³^4`, false], [String.raw`x₂_2^3`, false],
];
const textVerbErrorParityCases = [
  [String.raw`\text{\verb}`, false],
  [String.raw`\text{a\verb|}`, false],
  [String.raw`\text{a\verb|b`, false],
  ["\\text{a\\verb|b\nc|d}", false],
  [String.raw`\text{a\verb*|b}`, false],
  ["\\text{a\\verb*|b\nc|d}", false],
  [String.raw`\text{a\verb|b c}`, false],
  [String.raw`\text{a\verb}`, false],
];
const textArgumentParityCases = [
  String.raw`\text x`, String.raw`\text  x`,
  String.raw`\text x y`, String.raw`\text --`,
  String.raw`\text -`, String.raw`\text ~`,
  String.raw`\text \%`, String.raw`\text \&`,
  String.raw`\text \{`, String.raw`\text \textbackslash`,
  String.raw`\text \i`, String.raw`\text \j`,
  String.raw`\text \ss`, String.raw`\text \lq`,
  String.raw`\text \rq`, String.raw`\text \space`,
  String.raw`\text \nobreakspace`, String.raw`\text \textcopyright`,
  String.raw`\text \textdegree`, String.raw`\textbf x`,
  String.raw`\textbf  x`, String.raw`\textit y`,
  String.raw`\texttt --`, String.raw`\textsf --`,
  String.raw`\textrm --`, String.raw`\textnormal --`,
  String.raw`\textmd --`, String.raw`\textup --`,
  String.raw`\emph --`, String.raw`\hbox x`,
  String.raw`\text\verb|a b|`, String.raw`\text{a \textbf b}`,
  String.raw`\text{a \textit b c}`, String.raw`\text{a \fbox b}`,
  String.raw`\text{a \textbf x{} b}`,
];

const textEmptyGroupParityCases = [
  String.raw`\text{-{}-}`, String.raw`\text{{}x}`,
  String.raw`\text{x{}}`, String.raw`\text{x{}y}`,
  String.raw`\text{x {} y}`, String.raw`\text{{}{}x}`,
  String.raw`\text{x{}{}}`, String.raw`\text{a{{}}b}`,
  String.raw`\text{a{{}b}c}`, String.raw`\text{{}-}`,
  String.raw`\text{-{}}`, String.raw`\text{a{ }b}`,
  String.raw`\textbf{x{}}`, String.raw`\textit{x{}}`,
  String.raw`\texttt{--{}--}`, String.raw`\textsf{x{}}`,
  String.raw`\textrm{x{}}`, String.raw`\textnormal{x{}}`,
  String.raw`\textmd{x{}}`, String.raw`\textup{x{}}`,
  String.raw`\emph{x{}}`, String.raw`\hbox{x{}}`,
  String.raw`\text{a \textbf{x{}} b}`, String.raw`\text{a \fbox x{} b}`,
  String.raw`\fbox{x{}}`, String.raw`\angl{x{}}`,
  String.raw`\colorbox{yellow}{x{}}`, String.raw`\fcolorbox{red}{blue}{x{}}`,
  String.raw`\raisebox{2pt}{x{}}`, String.raw`\reflectbox{x{}}`,
  String.raw`\sout{x{}}`, String.raw`\textcolor{red}{x{}}`,
  String.raw`\text{a \textcolor{red}{x{}} b}`, String.raw`\text{a \color{red}x{} b}`,
  String.raw`\text{a \colorbox{red}{x{}} b}`, String.raw`\operatorname{\text{x{}}}`,
  String.raw`\operatorname*{\text{x{}}}`, String.raw`\sqrt{\text{x{}}}`,
  String.raw`\frac{\text{x{}}}{2}`, String.raw`\boxed{\text{x{}}}`,
  String.raw`\text{{}x{}}`, String.raw`\text{{}-{}-{}}`,
];

const textModeCommandParityCases = [
  String.raw`\text{\rule{1pt}{2pt}}`, String.raw`\text{\rule[1pt]{1pt}{2pt}}`,
  String.raw`\text{\rule[-1pt]{1pt}{2pt}}`, String.raw`\text{\rule 1pt 2pt}`,
  String.raw`\text{\rule[0pt]{0pt}{0pt}}`, String.raw`\text{\rule{}{}}`,
  String.raw`\text{\rule{1em}{2em}}`, String.raw`\text{a\rule{1pt}{2pt}b}`,
  String.raw`\textbf{\rule{1pt}{2pt}}`, String.raw`\text{\phantom{x}}`,
  String.raw`\text{\phantom x}`, String.raw`\text{\phantom{}}`,
  String.raw`\text{\phantom{a b}}`, String.raw`\text{a\phantom{x}b}`,
  String.raw`\text{\vphantom{x}}`, String.raw`\text{\vphantom x}`,
  String.raw`\text{\vphantom{}}`, String.raw`\text{\hphantom{x}}`,
  String.raw`\text{\hphantom x}`, String.raw`\text{\hphantom{}}`,
  String.raw`\text{\phantom{\textbf x}}`, String.raw`\text{a\vphantom{\textbf x y} b}`,
  String.raw`\text{\phantom\relax}`, String.raw`\text{\phantom{{}}}`,
  String.raw`\text{\smash{x}}`, String.raw`\text{\smash x}`,
  String.raw`\text{\smash{}}`, String.raw`\text{\smash{a b}}`,
  String.raw`\text{\smash[t]{x}}`, String.raw`\text{\smash[b]{x}}`,
  String.raw`\text{\smash[tb]{x}}`, String.raw`\text{\smash[x]{x}}`,
  String.raw`\text{\smash[tt]{x}}`, String.raw`\text{\smash[tB]{x}}`,
  String.raw`\text{\smash[]{x}}`, String.raw`\text{\smash[ ]{x}}`,
  String.raw`\text{\smash[ t ]{x}}`, String.raw`\text{\smash[{x}]{y}}`,
  String.raw`\text{a\smash{x}b}`, String.raw`\text{\smash{\textbf x}}`,
  String.raw`\smash[x]{x}`, String.raw`\smash[tB]{x}`,
  String.raw`\smash[tt]{x}`, String.raw`\smash[]{x}`,
  String.raw`\smash[{x}]{y}`, String.raw`\smash[t t]{x}`,
  String.raw`\smash[ t ]{x}`, String.raw`\text{\mathllap{x}}`,
  String.raw`\text{\mathrlap{x}}`, String.raw`\text{\mathclap{x}}`,
  String.raw`\text{\mathllap x}`, String.raw`\text{\mathrlap{a b}}`,
  String.raw`\text{\mathclap{}}`, String.raw`\text{a\mathllap{x}b}`,
  String.raw`\text{\llap{x}}`, String.raw`\text{\rlap{x}}`,
  String.raw`\text{\clap{x}}`, String.raw`\text{\mathllap{\textbf x}}`,
  String.raw`\text{\pmb{x}}`, String.raw`\text{\pmb x}`,
  String.raw`\text{\pmb{}}`, String.raw`\text{\pmb{a b}}`,
  String.raw`\text{\pmb{\textbf x}}`, String.raw`\text{\pmb{\textbf x y}}`,
  String.raw`\text{a\pmb{x}b}`, String.raw`\text{\tiny x}`,
  String.raw`\text{\tiny  x}`, String.raw`\text{\tiny}`,
  String.raw`\text{\tiny{}}`, String.raw`\text{\tiny x y}`,
  String.raw`\text{\tiny x\normalsize y}`, String.raw`\text{\sixptsize x}`,
  String.raw`\text{\scriptsize x}`, String.raw`\text{\footnotesize x}`,
  String.raw`\text{\small x}`, String.raw`\text{\normalsize x}`,
  String.raw`\text{\large x}`, String.raw`\text{\Large x}`,
  String.raw`\text{\LARGE x}`, String.raw`\text{\huge x}`,
  String.raw`\text{\Huge x}`, String.raw`\text{a\tiny x b}`,
  String.raw`\text{{a\tiny b}c}`, String.raw`\text{\tiny a\textbf b}`,
  String.raw`\text{\textbf{\tiny x y}}`, String.raw`\text{\displaystyle x}`,
  String.raw`\text{\displaystyle  x}`, String.raw`\text{\displaystyle}`,
  String.raw`\text{\displaystyle x y}`, String.raw`\text{\displaystyle{x}y}`,
  String.raw`\text{\textstyle x}`, String.raw`\text{\scriptstyle x}`,
  String.raw`\text{\scriptscriptstyle x}`, String.raw`\text{a\scriptstyle b c}`,
  String.raw`\text{{a\displaystyle b}c}`, String.raw`\text{\displaystyle\textbf x}`,
  String.raw`\text{\textcircled\textbf{x}}`, String.raw`\text{\textcircled\textbf x}`,
];

const textAccentSpaceParityCases = [
  String.raw`\text{\' x}`, String.raw`\text{\'  x}`,
  String.raw`\text{\'\textbf{x}}`, String.raw`\text{\'\textbf x}`,
  String.raw`\text{\u\textbf{x}}`, String.raw`\text{\u\textbf x}`,
  String.raw`\text{\textbf{\' x}}`, String.raw`\text{\textbf{\'  x}}`,
  String.raw`\text{\'\&}`, String.raw`\text{\'\text{a}}`,
  String.raw`\text{\'\text{a b}}`,
];

const unbracedColorParityCases = [
  String.raw`\textcolor r{x}`, String.raw`\textcolor r x`,
  String.raw`\textcolor red x`, String.raw`\text{\textcolor r{x}}`,
  String.raw`\text{\textcolor r{x} y}`, String.raw`\text{\textcolor red x}`,
  String.raw`\text{\color r{x}}`, String.raw`\text{\color red x}`,
  String.raw`\color r x`, String.raw`\color red x`,
  String.raw`\text{\colorbox r{x}}`, String.raw`\text{\fcolorbox r b{x}}`,
  String.raw`\colorbox r{x}`, String.raw`\fcolorbox r b{x}`,
];

const blankSizeParityCases = [
  String.raw`\kern{}`, String.raw`\kern{}2`,
  String.raw`\mkern{}`, String.raw`\hskip{}`,
  String.raw`\mskip{}`, String.raw`\rule{}{}`,
  String.raw`\rule{}1pt`, String.raw`\rule{1pt}{}`,
  String.raw`\rule[1pt]{}2pt`, String.raw`\rule[1pt]{}{}`,
  String.raw`\raisebox{}{x}`, String.raw`\raisebox{2pt}{}`,
  String.raw`\text{\kern{}}`, String.raw`\text{\mkern{}}`,
  String.raw`\text{\hskip{}}`, String.raw`\text{\mskip{}}`,
  String.raw`\text{\rule{}{}}`, String.raw`\text{\raisebox{}{x}}`,
  String.raw`\text{\rule[1pt]{}2pt}`,
];

const macroArgumentBoundaryParityCases = [
  String.raw`\text{\let x}`, String.raw`\text{\let\foo}`,
  String.raw`\text{\let\foo=}`, String.raw`\text{\let\foo y}`,
  String.raw`\text{a\let x}`, String.raw`\text{a\let\foo}`,
  String.raw`\text{a\let\foo=}`, String.raw`\text{a\let\foo y}`,
  String.raw`\text{\futurelet x}`, String.raw`\text{\futurelet\foo}`,
  String.raw`\text{\futurelet\foo\relax}`, String.raw`\text{a\futurelet\foo}`,
  String.raw`\text{\def\x{a}}`, String.raw`\text{\gdef\x{a}}`,
  String.raw`\text{\edef\x{a}}`, String.raw`\text{\xdef\x{a}}`,
  String.raw`\text{ \let x}`, String.raw`\text{\let x }`,
  String.raw`\textbf{\let x}`, String.raw`\textit{\let\foo}`,
  String.raw`\texttt{a\let x}`, String.raw`\textsf{\futurelet\foo}`,
  String.raw`\hbox{\let x}`, String.raw`\hbox{a\futurelet\foo}`,
  String.raw`\fbox{\let x}`, String.raw`\fbox{a\let x}`,
  String.raw`\colorbox{yellow}{\let x}`,
  String.raw`\colorbox{yellow}{a\let x}`,
  String.raw`\fcolorbox{red}{blue}{\let x}`,
  String.raw`\raisebox{2pt}{\let x}`, String.raw`\raisebox{2pt}{a\futurelet\foo}`,
  String.raw`\reflectbox{\let x}`, String.raw`\angl{\let x}`,
  String.raw`\sout{\let x}`, String.raw`\textcolor{red}{\let x}`,
  String.raw`\textcolor{red}{a\let x}`, String.raw`\frac{2}{\let x}`,
  String.raw`\dfrac{2}{\let x}`, String.raw`\tfrac{2}{\let x}`,
  String.raw`\binom{2}{\let x}`, String.raw`\genfrac{[}{]}{1pt}{0}{1}{\let x}`,
  String.raw`\hat{\let x}`, String.raw`\overline{\let x}`,
  String.raw`\underline{\let x}`, String.raw`\overbrace{\let x}`,
  String.raw`\underbrace{\let x}`, String.raw`\overbracket{\let x}`,
  String.raw`\underbracket{\let x}`, String.raw`\phantom{\let x}`,
  String.raw`\hphantom{\let x}`, String.raw`\vphantom{\let x}`,
  String.raw`\smash{\let x}`, String.raw`\cancel{\let x}`,
  String.raw`\bcancel{\let x}`, String.raw`\xcancel{\let x}`,
  String.raw`\phase{\let x}`, String.raw`\overset{a}{\let x}`,
  String.raw`\underset{a}{\let x}`, String.raw`\stackrel{a}{\let x}`,
  String.raw`\xrightarrow{\let x}`, String.raw`\xleftarrow{\let x}`,
  String.raw`\operatorname{\let x}`, String.raw`\operatorname*{\let x}`,
  String.raw`\operatornamewithlimits{\let x}`, String.raw`\operatorname@{\let x}`,
  String.raw`\operatorname{a\let x}`, String.raw`\operatorname{\futurelet\foo}`,
  String.raw`\mathbf{\let x}`, String.raw`\mathrm{\let x}`,
  String.raw`\mathit{\let x}`, String.raw`\mathsf{\let x}`,
  String.raw`\mathtt{\let x}`, String.raw`\mathcal{\let x}`,
  String.raw`\mathbb{\let x}`, String.raw`\mathfrak{\let x}`,
  String.raw`\boldsymbol{\let x}`, String.raw`\bm{\let x}`,
  String.raw`\mathllap{\let x}`, String.raw`\mathrlap{\let x}`,
  String.raw`\mathclap{\let x}`, String.raw`\pmb{\let x}`,
  String.raw`\vcenter{\let x}`,
  String.raw`\text{a\textbf{b\let x}}`,
  String.raw`\text{\let\f\TextOrMath\f{T}{M}}`,
];

const braketTextParityCases = [
  String.raw`\braket{\text{a|b}}`, String.raw`\braket{\text{a|b}|c}`,
  String.raw`\braket{a|\text{b|c}}`, String.raw`\braket{\text{|}}`,
  String.raw`\braket{a|\text{b|c|d}|e}`, String.raw`\bra{\text{a|b}}`,
  String.raw`\bra{\text|}`, String.raw`\bra{a|\text{b|c}|}`,
  String.raw`\ket{\text{a|b}}`, String.raw`\ket{\text|a|}`,
  String.raw`\ket{|a|\text{b|c}}`, String.raw`\Bra{\text{a|b}}`,
  String.raw`\Ket{\text{a|b}}`, String.raw`\Bra{a|\text{b|c}}`,
  String.raw`\Ket{\text{a|b}|c}`,
  String.raw`\braket{\text{a\textbf{b|c}}}`,
  String.raw`\braket{\text{a\textit{b|c}}}`,
  String.raw`\braket{\text{a\textnormal{b|c}}}`,
  String.raw`\braket{\text{a\fbox{b|c}}}`,
  String.raw`\braket{\text{a\textcolor{red}{b|c}}}`,
  String.raw`\braket{\text{a\color{red}b|c}}`,
  String.raw`\braket{\text{a\raisebox{2pt}{b|c}}}`,
  String.raw`\braket{\text{a\underline{b|c}}}`,
  String.raw`\braket{\text{a\sout{b|c}}}`,
  String.raw`\braket{\text{a\phantom{b|c}}}`,
  String.raw`\braket{\text{a\textcircled{b|c}}}`,
  String.raw`\braket{\text{a\html@mathml{x|y}{b|c}}}`,
  String.raw`\braket{\text{\textbf{a|b}}|c}`,
  "\\braket{\\text{a|${b|c}$d}}",
  String.raw`\braket{\text{a\(b|c\)d}}`,
  String.raw`\braket{\text{a\verb|b|c|d}}`,
  String.raw`\braket{\text{\relax|a|}}`,
  String.raw`\braket{\operatorname{a|b}}`,
  String.raw`\braket{\sqrt{a|b}}`, String.raw`\braket{\left(a|b\right)}`,
  String.raw`\Braket{\text{$a|b$}}`, String.raw`\Set{\text{$a|b$}}`,
  String.raw`\Braket{\operatorname{a|b}}`, String.raw`\Set{\operatorname{a|b}}`,
  String.raw`\Braket{\html@mathml{a}{c|d}}`,
  String.raw`\Set{a|\text{b|c}}`, String.raw`\set{a|\text{b|c}}`,
  String.raw`\Set{a|b|\text{c|d}}`, String.raw`\set{a|b|\text{c|d}}`,
  String.raw`\Set{a|b|c}`, String.raw`\set{a|b|c}`,
  String.raw`\Braket{{a|b}}`, String.raw`\Set{{a|b}}`,
  String.raw`\html@mathml{a}{x+y}^2`,
  String.raw`\html@mathml{a}{xy}^2`,
  String.raw`\left(\html@mathml{a}{x+y}\right)`,
  String.raw`\Braket{\html@mathml{a}{x+y}}`,
  String.raw`\sqrt{\html@mathml{a}{x+y}}`,
  String.raw`\frac{\html@mathml{a}{x+y}}{2}`,
  String.raw`\mathbin{\html@mathml{a}{xy}}`,
  String.raw`\text{\html@mathml{a}{c|d}}`,
];

const digitGroupingParityCases = [
  String.raw`\TextOrMath\frac12{3}`,
  String.raw`\TextOrMath{a}{1}{2}`,
  String.raw`\TextOrMath{a}{1}2{3}`,
  String.raw`\TextOrMath\frac12{3}{4}`,
  String.raw`\TextOrMath\frac {1}{2}`,
  String.raw`\TextOrMath\frac{1}{2}{3}`,
  String.raw`\TextOrMath\mathbf{1}{2}`,
  String.raw`\TextOrMath\mathrm{1}{2}`,
  String.raw`1 2`, String.raw`1   2`, String.raw`1 2 3`,
  String.raw`1{2}`, String.raw`{1}2`, String.raw`1{2}3`,
  String.raw`{1}{2}`, String.raw`1{{2}}3`, String.raw`1{2}{3}`,
  String.raw`1{2}{}3`, String.raw`12{3}`,
  String.raw`1\relax2`, String.raw`1\relax{2}3`,
  "1%comment\n2", "1{2}%comment\n3",
  String.raw`1{2}^3`, String.raw`1{2}_3`,
  String.raw`1{2}_3^4`, String.raw`1_2 3`, String.raw`1^2 3`,
  String.raw`\mathbf{1}2`, String.raw`1\mathbf{2}3`,
  String.raw`\mathbf{1{2}}3`, String.raw`\mathbf{1}{2}_3`,
  String.raw`1\mathbf{2}^3`, String.raw`{\mathbf1}{2}^3`,
  String.raw`\@nleqq{1}{2}`, String.raw`\@cdots{1}{2}`,
  String.raw`\@gvertneqq{1}{2}`, String.raw`\@imath{1}{2}`,
  String.raw`\frac{1{2}}{3}`, String.raw`\sqrt{1{2}}`,
  String.raw`\frac12{3}`, String.raw`\begin{matrix}1{2}&1 2\end{matrix}`,
  String.raw`1{}2`, String.raw`1{ }2`, String.raw`1\,2`,
  String.raw`1\mathord{2}`, String.raw`1\text{2}`,
  String.raw`\begin{matrix}1&2\\34&56\end{matrix}`,
];

const genfracDelimiterParityCases = [
  String.raw`\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\genfrac{(}{)}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{[}{]}{}{}{a}{b}`,
  String.raw`\genfrac{[}{]}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\{}{\}}{}{}{a}{b}`,
  String.raw`\genfrac{\{}{\}}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lbrace}{\rbrace}{}{}{a}{b}`,
  String.raw`\genfrac{\lbrace}{\rbrace}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\langle}{\rangle}{}{}{a}{b}`,
  String.raw`\genfrac{\langle}{\rangle}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lfloor}{\rfloor}{}{}{a}{b}`,
  String.raw`\genfrac{\lfloor}{\rfloor}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lceil}{\rceil}{}{}{a}{b}`,
  String.raw`\genfrac{\lceil}{\rceil}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lvert}{\rvert}{}{}{a}{b}`,
  String.raw`\genfrac{\lvert}{\rvert}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lVert}{\rVert}{}{}{a}{b}`,
  String.raw`\genfrac{\lVert}{\rVert}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lgroup}{\rgroup}{}{}{a}{b}`,
  String.raw`\genfrac{\lgroup}{\rgroup}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lmoustache}{\rmoustache}{}{}{a}{b}`,
  String.raw`\genfrac{\lmoustache}{\rmoustache}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lbrack}{\rbrack}{}{}{a}{b}`,
  String.raw`\genfrac{\lbrack}{\rbrack}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\lparen}{\rparen}{}{}{a}{b}`,
  String.raw`\genfrac{\lparen}{\rparen}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\@ulcorner}{\@urcorner}{}{}{a}{b}`,
  String.raw`\genfrac{\@ulcorner}{\@urcorner}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\@llcorner}{\@lrcorner}{}{}{a}{b}`,
  String.raw`\genfrac{\@llcorner}{\@lrcorner}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{⟨}{⟩}{}{}{a}{b}`,
  String.raw`\genfrac{⟨}{⟩}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{⟮}{⟯}{}{}{a}{b}`,
  String.raw`\genfrac{⟮}{⟯}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{⎰}{⎱}{}{}{a}{b}`,
  String.raw`\genfrac{⎰}{⎱}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{┌}{┐}{}{}{a}{b}`,
  String.raw`\genfrac{┌}{┐}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{└}{┘}{}{}{a}{b}`,
  String.raw`\genfrac{└}{┘}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{(}{]}{}{}{a}{b}`,
  String.raw`\genfrac{(}{]}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{[}{)}{}{}{a}{b}`,
  String.raw`\genfrac{[}{)}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{\langle}{\rangle}{}{}{a}{b}`,
  String.raw`\genfrac{\langle}{\rangle}{1pt}{0}{a}{b}`,
  String.raw`\genfrac{?}{}{}{}{a}{b}`,
  String.raw`\genfrac{}{?}{}{}{a}{b}`,
  String.raw`\genfrac{!}{}{}{}{a}{b}`,
  String.raw`\genfrac{}{!}{}{}{a}{b}`,
  String.raw`\genfrac{}{?}{1pt}{2}{a}{b}`,
  String.raw`\genfrac{}{!}{1pt}{2}{a}{b}`,
  String.raw`\genfrac{)}{)}{}{0}{a}{b}`,
  String.raw`\genfrac{]}{[}{}{0}{a}{b}`,
  String.raw`\genfrac{\rangle}{\langle}{}{0}{a}{b}`,
  String.raw`\genfrac{\}}{\{}{}{0}{a}{b}`,
  String.raw`\genfrac{.}{.}{}{}{a}{b}`,
  String.raw`\genfrac{{}}{}{}{}{a}{b}`,
  String.raw`\genfrac{}{{}}{}{}{a}{b}`,
  String.raw`\genfrac{}{}{}{}{a}{b}`,
  String.raw`\genfrac{x}{y}{}{}{a}{b}`,
  String.raw`\genfrac{ab}{}{}{0}{a}{b}`,
  String.raw`\genfrac{+}{-}{}{0}{a}{b}`,
  String.raw`\genfrac{\alpha}{\beta}{}{0}{a}{b}`,
  String.raw`\genfrac{\sqrt{2}}{\sqrt2}{}{0}{a}{b}`,
  String.raw`\genfrac{\frac12}{\binom{1}{2}}{}{0}{a}{b}`,
  String.raw`\genfrac{\left(\right.)}{}{}{0}{a}{b}`,
  String.raw`\genfrac{\mathord{(}}{\mathclose{)}}{}{0}{a}{b}`,
  String.raw`\genfrac{\mathrm{(}}{\mathbf{(}}{}{0}{a}{b}`,
  String.raw`\genfrac{\text{(}}{\rlap{(}}{}{0}{a}{b}`,
  String.raw`\genfrac{(a)}{(^2}{}{0}{a}{b}`,
  String.raw`\genfrac{(_2}{a+b}{}{0}{a}{b}`,
  String.raw`\genfrac{{(}}{{)}}{}{0}{a}{b}`,
  String.raw`\genfrac{\relax}{\relax}{}{0}{a}{b}`,
  String.raw`\genfrac{\relax(}{(\relax}{}{0}{a}{b}`,
  String.raw`\genfrac{\relax(\relax}{\relax\relax)}{}{0}{a}{b}`,
  "\\genfrac{(%c\n)}{%c\n[}{}{0}{a}{b}",
  "\\genfrac{\\relax %c\n ( \\relax}{\\relax %c\n ) \\relax}{}{0}{a}{b}",
  String.raw`\def\d{\langle}\def\r{\rangle}\genfrac{\d}{\r}{}{}{a}{b}`,
  String.raw`\def\l{(}\def\r{)}\genfrac{\l}{\r}{}{2}{a}{b}`,
  String.raw`\genfrac(){}{}{a}{b}`,
  String.raw`\genfrac[] {}{}{a}{b}`,
  String.raw`\genfrac\langle\rangle{}{}{a}{b}`,
  String.raw`\genfrac\langle\rangle{}{2}{a}{b}`,
  String.raw`\genfrac\langle\rangle{}{3}{x}{y}`,
  String.raw`\genfrac{(}{)}{}{}{a}{b}^2`,
  String.raw`\genfrac{(}{)}{}{2}{a}{b}_1^2`,
  String.raw`\scriptstyle\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\displaystyle\genfrac{(}{)}{}{3}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{0}{\frac12}{x+1}`,
  String.raw`\genfrac{(}{)}{}{}{}{}`,
  String.raw`\genfrac{(}{)}{1pt}{2}{\sqrt{x}}{y}`,
  String.raw`\genfrac{\mathopen{(}}{\mathclose{)}}{}{0}{a}{b}`,
  String.raw`\genfrac{\mathbin{(x)}}{\text{)}}{}{0}{a}{b}`,
  String.raw`\genfrac{\def\x{(}\x}{\def\y{)}\y}{}{0}{a}{b}`,
  String.raw`\genfrac{\operatorname{(}}{\mathrm{)}}{}{0}{a}{b}`,
  String.raw`\genfrac{\left\langle\right.}{}{}{0}{a}{b}`,
  String.raw`\genfrac{}{\left.\right\rangle}{}{0}{a}{b}`,
  String.raw`\genfrac{\sqrt[3]{2}}{\lvert}{}{1}{a}{b}`,
  String.raw`\genfrac{\hat{x}}{\bar{y}}{}{1}{a}{b}`,
  String.raw`\genfrac{\{a\}}{\}b\{}{}{2}{a}{b}`,
  "\\genfrac{%c\n(}{)}{}{0}{a}{b}",
  "\\genfrac{}{(%c\n)}{}{3}{a}{b}",
];

const genfracStyleParityCases = [
  String.raw`\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{0}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{1}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{3}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{4}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{-1}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{x}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{0a}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{10}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{20}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{30}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{00}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{01}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{02}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{03}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{-}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{+}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{.}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{a}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{ab}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2a}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2x}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2 }{a}{b}`,
  String.raw`\genfrac{(}{)}{}{a }{a}{b}`,
  String.raw`\genfrac{(}{)}{}{😀}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{--}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{---}{a}{b}`,
  "\\genfrac{(}{)}{}{``}{a}{b}",
  String.raw`\genfrac{(}{)}{}{''}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\&}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\%}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\$}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\#}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\_}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\{}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\}}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textdegree}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textbackslash}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textasciicircum}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textasciitilde}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textunderscore}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textbraceleft}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textbraceright}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textless}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textgreater}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textbar}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\textbardbl}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\S}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\P}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\dag}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\ddag}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\pounds}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\checkmark}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\degree}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\circledR}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\yen}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\maltese}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\i}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\j}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\ss}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\ae}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\oe}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\o}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\AE}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\OE}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\O}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\lq}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\rq}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\relax}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\relax 2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\relax2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\relax\relax2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2\text{x}}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2\textdegree}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\&2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\i2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{\relax 09}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\genfrac(){}{}{a}{b}`,
  String.raw`\genfrac[] {}{}{a}{b}`,
  String.raw`\genfrac\langle\rangle{}{2}{a}{b}`,
  String.raw`\genfrac{(}{)}{}{}{a}{b}`,
  String.raw`\def\s{2}\genfrac{(}{)}{}{\s}{a}{b}`,
  String.raw`\def\s{0}\genfrac{(}{)}{}{\s}{a}{b}`,
  String.raw`\genfrac{(}{)}{}0{a}{b}`,
  String.raw`\genfrac{(}{)}{}2{a}{b}`,
  String.raw`\genfrac{(}{)}{}x{a}{b}`,
  String.raw`\genfrac{(}{)}{}\&{a}{b}`,
  String.raw`\genfrac{(}{)}{}\textdegree{a}{b}`,
  String.raw`\genfrac{(}{)}{}\relax{a}{b}`,
  String.raw`\genfrac{(}{)}{}{2}{a}{b}^3`,
  "\\genfrac{(}{)}{}{%c\n2}{a}{b}",
  "\\genfrac{(}{)}{}{2%c\n}{a}{b}",
];

const genfracArgumentErrorParityCases = [
  [String.raw`\genfrac{\unknown}{)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{\unknown}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{\sqrt}{)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{\frac}{)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{\left(}{)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{\right)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{\middle|}{)}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{\middle|}{}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{ 2}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{ 2 }{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{ }{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{{2}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{{}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{^}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{_}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{~}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\ }{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\,}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\quad}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\text{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textbf{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textit{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textmd{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\emph{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\hbox{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\fbox{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textcolor{red}{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\color{red}x}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textcircled{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\'e}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\'{e}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\aa}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textellipsis}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textcopyright}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\textregistered}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\copyright}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\rlap{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\mathrm{x}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\mathbf{2}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\sqrt{2}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\frac12}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\alpha}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\unknown}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{$x$}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{2\unknown}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{2\frac12}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{2^2}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{é}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\relax{2}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{{\relax 2}}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\space}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{}{\nobreakspace}{a}{b}`, false],
  [String.raw`\genfrac`, false],
  [String.raw`\genfrac{(}{)}`, false],
  [String.raw`\genfrac{(}{)}{}`, false],
  [String.raw`\genfrac{(}{)}{}{}`, false],
  [String.raw`\genfrac{(}{)}{}{0}`, false],
  [String.raw`\genfrac{(}{)}{}{0}{a}`, false],
  [String.raw`\genfrac{`, false],
  [String.raw`\genfrac{(}{)}{}{0}{a}{b`, false],
];

const macroArgumentBoundaryErrorParityCases = [
  [String.raw`\frac{\let x}{2}`, false],
  [String.raw`\sqrt{\let x}`, false],
  [String.raw`\boxed{\let x}`, false],
  [String.raw`\mathord{\let x}`, false],
  [String.raw`\mathbin{\let x}`, false],
  [String.raw`\mathrel{\let x}`, false],
  [String.raw`\mathinner{\let x}`, false],
  [String.raw`\mathop{\let x}`, false],
  [String.raw`\substack{\let x}`, false],
  [String.raw`{\let\foo}`, false],
  [String.raw`\left(\let\foo\right)`, false],
  [String.raw`\text{\let}`, false],
  [String.raw`\text{\futurelet}`, false],
  [String.raw`\text{{\let x}}`, false],
  [String.raw`\text{\let x`, false],
  [String.raw`\text{a\let x`, false],
  [String.raw`\Set{\text{a|b}}`, false],
  [String.raw`\Braket{\text{a|b}}`, false],
  [String.raw`\text{$\middle|x$}`, false],
  [String.raw`\braket{\text{a\|b}}`, false],
  [String.raw`\braket{\text{a|b}`, false],
];

const adjacentTextParityCases = [
  String.raw`\text{a}\text{b}`,
  String.raw`\text{a}\text{b}\text{c}`,
  String.raw`\textbf{a}\textbf{b}`,
  String.raw`\text{a}\textbf{b}`,
  String.raw`\textbf{a}\text{b}`,
  String.raw`\text{a}\textbf{b}\textbf{c}`,
  String.raw`\textbf{a}\textbf{b}\text{c}`,
  String.raw`\textit{a}\textit{b}`,
  String.raw`\textsf{a}\textsf{b}`,
  String.raw`\texttt{a}\texttt{b}`,
  String.raw`\textrm{a}\textrm{b}`,
  String.raw`\textnormal{a}\textnormal{b}`,
  String.raw`\emph{a}\emph{b}`,
  String.raw`\text{a}\text{a}`,
  String.raw`x\text{a}\text{b}y`,
  String.raw`\text{a} + \text{b}`,
  String.raw`\text{a}{\text{b}}`,
  String.raw`{\text{a}}\text{b}`,
  String.raw`{\text{a}}{\text{b}}`,
  String.raw`\text{a}{\text{b}{c}}`,
  String.raw`\text{a}\mathbb{\text{b}}`,
  String.raw`\text{a}\mathrm{\text{b}}`,
  String.raw`\text{a}\mathbf{\text{b}}`,
  String.raw`\text{a}\textcolor{red}{b}`,
  String.raw`\text{a}\textcolor{red}{\text{b}}`,
  String.raw`\text{a}\color{red}\text{b}`,
  String.raw`\text{a}\hat{\text{b}}`,
  String.raw`\text{a}\text{}`,
  String.raw`\text{}\text{a}`,
  String.raw`\text{}\text{}`,
  String.raw`\text{a}\text{}\text{b}`,
  String.raw`x\text{}`,
  String.raw`\text{}x`,
  String.raw`\text{a}\text{ }\text{b}`,
  String.raw`\text{a}\text{--}\text{b}`,
  String.raw`\text{a}\text{---}\text{b}`,
  String.raw`\text{a}\text{''}\text{b}`,
  String.raw`\text{a}\text{\&}\text{b}`,
  String.raw`\text{a}\text{é}\text{b}`,
  String.raw`\text{a}\text{$x$}\text{b}`,
  String.raw`\text{a}\text{\(x\)}\text{b}`,
  "\\text{a}\\text{b}%c\n\\text{c}",
  String.raw`\text{a}\hbox{b}`,
  String.raw`\hbox{a}\text{b}`,
  String.raw`\text{a}\mskip3mu\text{b}`,
  String.raw`\text{a}\kern3mu\text{b}`,
  String.raw`\text{a}\,\text{b}`,
  String.raw`\text{a}\,\,\text{b}`,
  String.raw`\text{a}\space\text{b}`,
  String.raw`\text{a}\nobreakspace\text{b}`,
  String.raw`\text{a}~\text{b}`,
  String.raw`\text{a}\rule{1pt}{2pt}\text{b}`,
  String.raw`\text{a}\phantom{x}\text{b}`,
  String.raw`\text{a}\pmb{b}`,
  String.raw`\text{a}\textcircled{b}`,
  String.raw`\sqrt{\text{a}\text{b}}`,
  String.raw`\frac{\text{a}\text{b}}{c}`,
  String.raw`\frac{c}{\text{a}\text{b}}`,
  String.raw`\left(\text{a}\text{b}\right)`,
  String.raw`\boxed{\text{a}\text{b}}`,
  String.raw`\hat{\text{a}\text{b}}`,
  String.raw`\overset{\text{a}\text{b}}{x}`,
  String.raw`\underline{\text{a}\text{b}}`,
  String.raw`\textcolor{red}{\text{a}\text{b}}`,
  String.raw`\mathbb{\text{a}\text{b}}`,
  String.raw`\begin{matrix}\text{a}\text{b}&\text{c}\text{d}\end{matrix}`,
  String.raw`\operatorname{\text{a}\text{b}}`,
  String.raw`\operatorname*{\text{a}\text{b}}`,
  String.raw`\braket{\text{a|b}\text{c|d}}`,
  String.raw`\braket{\text{a}\text{b}|c}`,
  String.raw`\braket{a|\text{b}\text{c}}`,
  String.raw`\Braket{\text{a}\text{b}}`,
  String.raw`\Set{a|\text{b|c}}`,
  String.raw`\Set{\text{a}\text{b}}`,
  String.raw`\set{a|\text{b}\text{c}}`,
  String.raw`\text{a}\html@mathml{x}{\text{b}}`,
  String.raw`\html@mathml{x}{\text{a}}\text{b}`,
  String.raw`\text{a}\text{\text{b}\text{c}}\text{d}`,
  String.raw`\text{a}\textbf{b c}\textbf{d}`,
  String.raw`\textbf{a \fbox{b} c}`,
  String.raw`\textbf{a}\fbox{b}`,
  String.raw`\text{a}\begin{matrix}\text{b}\end{matrix}`,
  String.raw`\def\f#1{#1}\f{\text{a}\text{b}}`,
  String.raw`\def\g#1{#1}\g{\text a\text b}`,
  String.raw`a\mod b`,
  String.raw`a\bmod b`,
  String.raw`a\pmod b`,
  String.raw`\text{a}\textbf{b}\textbf{c}\textbf{d}`,
];

const letSpillParityCases = [
  String.raw`\text{\let x}2`,
  String.raw`\text{\let x}22`,
  String.raw`\text{\let x}{a}`,
  String.raw`\text{\let x}{a}b`,
  String.raw`\text{\let x}{a}{b}`,
  String.raw`\text{\let x} {a}`,
  String.raw`\text{\let x}\text{b}`,
  String.raw`\text{\let x}\text{a}{b}`,
  String.raw`\text{\let x}{a}\text{c}`,
  String.raw`\text{\let x}2\text{b}`,
  String.raw`\text{\let x}\text{b}2`,
  String.raw`\text{\let x=}2`,
  String.raw`\text{\let x=y}2`,
  String.raw`\text{\let x y}2`,
  String.raw`\text{a\let x}b`,
  String.raw`\text{a\let x}bb`,
  String.raw`\text{a\let x=}b`,
  String.raw`\text{a\let x=y}b`,
  String.raw`\text{a\let x y}b`,
  String.raw`\text{a\let\foo}b`,
  String.raw`\text{a\let\relax}b`,
  String.raw`\text{a\let\unknown}b`,
  String.raw`a\text{\let x}b`,
  String.raw`\text{a\let x}b\text{c}`,
  String.raw`\text{a\let x}b\text c`,
  String.raw`\text{a\let x}b\let y2`,
  String.raw`\text{a\let x}b\let y2c`,
  String.raw`\text{a\textbf{b\let x}c}`,
  String.raw`\text{a\textbf{b\let x}c}d`,
  String.raw`\text{a\textbf{b\let x}c}{d}`,
  String.raw`\text{a \textbf{b\let x}c}`,
  String.raw`\textbf{\let x}2`,
  String.raw`\textbf{a\let x}b`,
  String.raw`\fbox{\let x}2`,
  String.raw`\fbox{a\let x}b`,
  String.raw`\operatorname{\let x}2`,
  String.raw`\operatorname{a\let x}b`,
  String.raw`\operatorname*{\let x}2`,
  String.raw`\operatorname@{\let x}2`,
  String.raw`\textbf{\let x}\text{y}2`,
  String.raw`\text{\let x}\text{\let y}2`,
  String.raw`\text{a\let x}b\text{c\let y}d`,
  String.raw`\text{\let x}\let y2`,
  String.raw`\frac{2}{\let x}3`,
  String.raw`\frac{2}{\text{\let x}}3`,
  String.raw`\frac{2}{\text{a\let x}b}3`,
  String.raw`\dfrac{2}{\let x}3`,
  String.raw`\tfrac{2}{\let x}3`,
  String.raw`\binom{2}{\let x}3`,
  String.raw`\text{\let x}2\text{b}`,
  String.raw`\text{\let x}{a}\text{c}`,
  String.raw`\text{a\let x}{b}`,
  String.raw`\text{a\let x}{b}c`,
  String.raw`\text{\let x}\text{\let y}2b`,
  String.raw`\text{a\let x}b\let y2\text{c}`,
  String.raw`\text{\futurelet x y}2`,
  String.raw`\text{a\futurelet x y}b`,
  String.raw`\text{a\futurelet x y}b2`,
];

const genfracSizeParityCases = [
  String.raw`\genfrac{}{}{1ptx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1.5ptx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{-1ptx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1emo}{0}{a}{b}`,
  String.raw`\genfrac{}{}{xx1ptxx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{a1pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{-+1pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{+-1pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1pt{x}}{0}{a}{b}`,
  String.raw`\genfrac{}{}{{1pt}}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1pt{}}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1pt\relax}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1 pt x}{0}{a}{b}`,
  "\\genfrac{}{}{%c\n1pt}{0}{a}{b}",
  "\\genfrac{}{}{1pt%c\n}{0}{a}{b}",
  "\\genfrac{(}{)}{%c\n}{0}{a}{b}",
  "\\genfrac{}{}{1pt%c\nx}{0}{a}{b}",
  String.raw`\genfrac{}{}{1pt	x}{0}{a}{b}`,
  "\\genfrac{}{}{1pt\nx}{0}{a}{b}",
  "\\genfrac{}{}{1pt\u00a0x}{0}{a}{b}",
  String.raw`\genfrac{}{}{16384pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{99999pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{-16384pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{0.0pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{-0pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{+0pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1 pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{+ 1pt}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1emx}{2}{a}{b}`,
  String.raw`\genfrac{}{}{2bpx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{3pcx}{0}{a}{b}`,
  String.raw`\genfrac{}{}{.5ex}{0}{a}{b}`,
  String.raw`\genfrac{}{}{1.25mux}{0}{a}{b}`,
  String.raw`\genfrac{}{}{xx2ptxx}{0}{a}{b}^2`,
  String.raw`\scriptstyle\genfrac{(}{)}{1ptx}{0}{a}{b}`,
  String.raw`\genfrac{(}{)}{1ptx}{0}{a}{b}`,
  String.raw`\genfrac{(}{)}{1ptx}{0}{\frac12}{x+1}`,
  String.raw`\def\t{1pt}\genfrac{(}{)}{\t}{0}{a}{b}`,
  String.raw`\def\s{xx2ptxx}\genfrac{(}{)}{\s}{0}{a}{b}`,
  String.raw`a\above{1ptx} b`,
  String.raw`a\above{1.5ptx} b`,
  String.raw`a\above1ptx b`,
  String.raw`a\above1pt b`,
  String.raw`a\above 1pt b`,
  String.raw`a\above 1 pt b`,
  String.raw`a\above{} b`,
  String.raw`a\above{}x b`,
  String.raw`a\above1pt x`,
  String.raw`a\above-1pt b`,
  String.raw`a\above16384pt b`,
  String.raw`a\above{xx2ptxx} b`,
  String.raw`a\above{-1ptx} b`,
  "a\\above1%c\npt b",
  "a\\above1pt%c\nx b",
  String.raw`\above1pt`,
  String.raw`\genfrac{(}{)}1ptx{0}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{2}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptq{0}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptqr{7}{8}{9}`,
  String.raw`\genfrac{(}{)}1ptqr{7}{8}`,
  String.raw`\genfrac{(}{)}1pt2{0}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt0{2}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt0{a}{b}{c}`,
  String.raw`\genfrac{(}{)}1pt\relax{0}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt\relax\relax{0}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx\relax{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx y{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{a}{b}{c}`,
  String.raw`\genfrac{(}{)}1ptx{3}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{4}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{-1}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{\text{x}}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx{{2}}{a}{b}`,
  String.raw`\genfrac{(}{)}1ptx {2}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt x{2}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt x y{a}{b}`,
  "\\genfrac{(}{)}1pt%c\nx{2}{a}{b}",
  "\\genfrac{(}{)}1ptx%c\n{2}{a}{b}",
  String.raw`\genfrac{(}{)}+1ptx{2}{a}{b}`,
  String.raw`\genfrac{(}{)}1pt2{a}{b}{c}`,
  String.raw`\genfrac{(}{)}1ptx{a}{b}{c}{d}`,
  String.raw`\genfrac{(}{)}1ptx{0}{a}{b}^2`,
];

const letSpillErrorParityCases = [
  [String.raw`\sqrt{\text{\let x}}2`, false],
  [String.raw`\sqrt{\text{\let x}}`, false],
  [String.raw`\sqrt{\text{a\let x}b}`, false],
  [String.raw`\sqrt{\text{a\let x}b}c`, false],
  [String.raw`\sqrt{\text{a\textbf{b\let x}c}}`, false],
  [String.raw`\sqrt{\text{a\textbf{b\let x}c}}d`, false],
  [String.raw`\frac{\text{\let x}}{2}`, false],
  [String.raw`\frac{\text{a\let x}b}{2}`, false],
  [String.raw`\text{a{\let x}b}`, false],
  [String.raw`\text{a{\let x}b}c`, false],
  [String.raw`\text{{\let x}}2`, false],
  [String.raw`\text{\let x}\sqrt{2}`, false],
  [String.raw`\text{\let x}\frac12`, false],
  [String.raw`\text{\let x}^2`, false],
  [String.raw`\text{\let}2`, false],
  [String.raw`\text{a\let}b`, false],
  [String.raw`\text{\let x`, false],
  [String.raw`\text{a\let x`, true],
  [String.raw`\sqrt{\text{\let x}}2`, true],
  [String.raw`\frac{\text{\let x}}{2}`, true],
  [String.raw`\text{\let x}^`, false],
  [String.raw`\text{a\let x}b}\text{c}`, false],
];

const genfracSizeErrorParityCases = [
  [String.raw`\genfrac{(}{)}{  }{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{\t}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1Ptx}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1pt{x?`, false],
  [String.raw`\genfrac{(}{)}{1zz}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1zzz}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1p}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{x}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{abc}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1EM}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1Ptx}{2}{a}{b}`, true],
  [String.raw`\genfrac{(}{)}{+}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{-}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{.}{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}{1pt`, false],
  [String.raw`\genfrac{(}{)}{1ptx}{0}{a}{b`, false],
  [String.raw`\genfrac{(}{)}1pt{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}1pt{7}{8}{9}`, false],
  [String.raw`\genfrac{(}{)}1pt{}`, false],
  [String.raw`\genfrac{(}{)}1pt`, false],
  [String.raw`\genfrac{(}{)}1ptx`, false],
  [String.raw`\genfrac{(}{)}1pt}x{a}{b}`, false],
  [String.raw`\genfrac{(}{)}1zzx{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}1pt%c\n{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}--1ptx{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}1pt\unknown{0}{a}{b}`, false],
  [String.raw`\genfrac{(}{)}1pt\unknown{0}{a}{b}`, true],
  [String.raw`a\above{ } b`, false],
  [String.raw`a\above{  }{b}`, false],
  [String.raw`a\above1zz b`, false],
  [String.raw`a\above1p b`, false],
  [String.raw`a\above1 b`, false],
  [String.raw`a\abovex b`, false],
  [String.raw`a\above{1pt b`, false],
  [String.raw`a\above{1pt b`, true],
];

const spacingCommandParityCases = [
  "\\!",
  "\\:",
  "\\;",
  "\\>",
  "\\thinspace",
  "\\medspace",
  "\\thickspace",
  "\\negthinspace",
  "\\quad",
  "\\qquad",
  "\\@hspace{1pt}",
  "\\@hspace{1em}",
  "\\@hspace{-1pt}",
  "\\@hspace{+1pt}",
  "\\@hspace{.5em}",
  "\\@hspace{2.5pt}",
  "\\@hspace{1 pt}",
  "\\@hspace {2pt}",
  "\\@hspace%c\n{1pt}",
  "\\@hspacer{1pt}",
  "\\@hspacer{0pt}",
  "\\@hspacer{-1pt}",
  "\\@hspacer{1mu}",
  "\\@hspacer{2.5pt}",
  "\\@hspacer {1em}",
  "a\\!b",
  "a\\:b",
  "a\\;b",
  "a\\>b",
  "a\\thinspace b",
  "a\\medspace b",
  "a\\thickspace b",
  "a\\negthinspace b",
  "a\\quad b",
  "a\\qquad b",
  "a\\@hspace{1pt}b",
  "a\\@hspacer{1pt}b",
  "{x}\\!y",
  "x\\!{y}",
  "x\\!2",
  "\\!x",
  "\\!{x}",
  "\\!\\relax",
  "\\!\\left(x\\right)",
  "\\!^2",
  "\\!_1^2",
  "\\:^2",
  "\\;_1^2",
  "\\>^2",
  "\\>_1^2",
  "\\medspace^2",
  "\\negthinspace_1^2",
  "\\thickspace^2",
  "\\thinspace^2",
  "\\quad^2",
  "\\quad_1^2",
  "\\qquad^2",
  "\\qquad_1^2",
  "\\@hspace{1pt}^2",
  "\\@hspacer{1pt}^2",
  "\\scriptstyle \\!a",
  "\\scriptstyle \\:a",
  "\\scriptstyle \\;a",
  "\\scriptstyle \\>a",
  "\\scriptstyle \\thinspace a",
  "\\scriptstyle \\negthinspace a",
  "\\scriptstyle \\negmedspace",
  "\\scriptstyle \\negthickspace",
  "\\scriptscriptstyle \\quad",
  "\\text{a\\!b}",
  "\\text{a\\:b}",
  "\\text{a\\;b}",
  "\\text{a\\>b}",
  "\\text{a\\thinspace b}",
  "\\text{a\\medspace b}",
  "\\text{a\\thickspace b}",
  "\\text{a\\negthinspace b}",
  "\\text{a\\quad b}",
  "\\text{a\\qquad b}",
  "\\text{a\\@hspace{1pt}b}",
  "\\text{a\\@hspacer{1pt}b}",
  "\\text{\\@hspace{1pt}}",
  "\\text{\\@hspacer{1pt}}",
  "\\operatorname{a\\!b}",
  "\\operatorname{a\\:b}",
  "\\operatorname{a\\;b}",
  "\\operatorname{a\\>b}",
  "\\operatorname{a\\medspace b}",
  "\\operatorname{a\\thickspace b}",
  "\\operatorname{a\\negthinspace b}",
  "\\operatorname{a\\quad b}",
  "\\operatorname{a\\qquad b}",
  "\\operatorname{a\\@hspace{1pt}b}",
  "\\frac{\\@hspace{1pt}}{2}",
  "\\frac{1}{\\@hspace{1pt}}",
  "\\@hspacer{1pt}\\@hspace{2pt}",
];

const tagInternalDisplayParityCases = [
  "\\tag@literal{x}",
  "\\tag@literal{a b}",
  "\\tag@literal{a+b}",
  "\\tag@literal{1}",
  "\\tag@literal{}",
  "\\tag@literal{\\relax}",
  "\\tag@literal{\\textbf{x}}",
  "\\tag@literal{a\\text{b}c}",
  "\\tag@literal{a--b}",
  "\\tag@literal{\\'{e}}",
  "\\tag@literal{\\verb|x|}",
  "\\tag@literal {x}",
  "\\tag@literal%c\n{x}",
  "\\tag@literal{x}y",
  "\\tag@literal{x}y^2",
  "\\tag@literal*{x}",
  "\\tag@literal{x}^2",
  "{\\tag@literal{x}}",
  "\\frac{\\tag@literal{x}}{2}",
  "\\tag@paren{x}",
  "\\tag@paren{a b}",
  "\\tag@paren{a+b}",
  "\\tag@paren{}",
  "\\tag@paren{\\relax}",
  "\\tag@paren{\\textbf{x}}",
  "\\tag@paren{a\\text{b}c}",
  "\\tag@paren{\\textbf{a}\\text{b}}",
  "\\tag@paren*{x}",
  "\\tag@paren{x}y",
  "\\tag@paren{x}^2",
  "x\\tag{}",
  "x\\tag*{}",
  "x\\tag{ }",
  "x\\tag*{ }",
  "x\\tag{\\text{a}}",
  "x\\tag{\\text{a}\\text{b}}",
  "x\\tag{\\textbf{a}\\text{b}}",
  "x\\tag{\\relax}",
  "x\\tag*{\\relax}",
  "x\\tag*{\\text{}}",
  "x\\tag{1}^2",
  "x\\tag*{1}^2",
  "\\tag{\\TextOrMath{T}{M}}x",
  "x\\tag{--}",
  "\\begin{align}a&=b\\tag@literal{x}\\end{align}",
  "\\begin{align}a&=b\\tag@paren{x}\\end{align}",
  "\\begin{align}a&=b\\tag@literal{x}\\\\c&=d\\tag@literal{y}\\end{align}",
  "\\begin{align}a&=b\\tag@literal{x}\\\\c&=d\\tag@paren{y}\\end{align}",
  "\\begin{align*}a&=b\\tag@literal{x}\\end{align*}",
];

const macroScopeParityCases = [
  "\\def\\a{x}\\left(\\def\\a{y}\\a\\right)\\a",
  "\\left(\\def\\a{x}\\a\\right)\\a",
  "\\left(\\def\\a{x}\\right)\\a",
  "\\def\\a{x}\\left.\\def\\a{y}\\right.\\a",
  "\\def\\a{x}\\left(\\gdef\\a{y}\\right)\\a",
  "\\def\\a{x}\\left({\\def\\a{y}\\a}\\right)\\a",
  "\\def\\a{x}{\\left(\\def\\a{y}\\a\\right)\\a}\\a",
  "\\def\\a{x}\\left(\\def\\a{y}\\a\\right)\\text{\\a}",
  "\\def\\a{x}\\left(\\def\\a{y}\\right)\\a^2",
  "\\newcommand{\\a}{x}\\left(\\renewcommand{\\a}{y}\\a\\right)\\a",
  "\\def\\a{x}\\left(\\let\\b=\\a\\def\\a{y}\\b\\right)\\b",
  "\\left(\\def\\a{x}\\a\\middle|\\a\\right)\\a",
  "\\left(\\left.\\def\\a{x}\\right.\\right)\\a",
  "\\def\\a{x}\\begin{matrix}\\left(\\def\\a{y}\\right)\\end{matrix}\\a",
];

const tableArgumentParityCases = [
  "\\begin{cases}a&b&c\\end{cases}",
  "\\begin{cases}a&b&c&d\\end{cases}",
  "\\begin{dcases}a&b&c\\end{dcases}",
  "\\begin{rcases}a&b&c\\end{rcases}",
  "\\begin{drcases}a&b&c\\end{drcases}",
  "\\begin{cases}a&b&c\\\\d&e&f\\end{cases}",
  "\\begin{dcases}a&b&c\\end{dcases}^2",
  "\\begin{cases}a&\\frac12&\\text{x}\\end{cases}",
  "\\begin{subarray}c a\\end{subarray}",
  "\\begin{subarray}l a\\\\b\\end{subarray}",
  "\\begin{subarray}c\\end{subarray}",
  "\\begin{subarray}l\\end{subarray}",
  "\\begin{subarray}c\\begin{subarray}l a\\end{subarray}\\end{subarray}",
];

const accentOverlayPhantomParityCases = [
  "\\dddot{x}", "\\dddot{a b}", "\\dddot x", "\\dddot{x}^2", "\\dddot{x}_1^2",
  "\\ddddot{x}", "\\ddddot{a b}",
  "\\not{x}", "\\not{xy}", "\\not{=}", "\\not{\\le}", "\\not{\\alpha}",
  "\\not{\\mathord{x}}", "\\not{\\mathbf{x}}", "\\not{1}", "\\not{12}", "\\not{+}",
  "\\not{\\frac12}", "\\not{\\text{x}}", "\\not{{x}}", "\\not{\\not{x}}",
  "\\not\\not{x}", "\\not^2", "\\not_1^2", "\\not\\not^2", "\\not{x}^2",
  "\\not\\relax", "\\not\\relax^2", "\\not{}",
  "\\phantom{a b}", "\\phantom{ab}", "\\phantom{a b c}", "\\phantom{a+b}",
  "\\phantom{\\frac12}", "\\phantom{{a b}}", "\\phantom{\\mathbf{a b}}",
  "\\vphantom{a b}", "\\vphantom{ab}", "\\hphantom{a b}", "\\hphantom{ab}",
  "\\phantom{x}", "\\vphantom{x}", "\\hphantom{x}",
];

const modularRelationOperatorParityCases = [
  "\\pod{a b}", "\\pmod{a b}", "\\mod{a b}", "\\pod{ab}", "\\pmod{a+b}", "\\mod{a+b}",
  "\\pod{}", "\\pmod{}", "\\mod{}", "\\pod\\relax", "\\pmod\\relax", "\\mod\\relax",
  "\\pod{{a b}}", "\\pmod{{a b}}", "\\mod{{a b}}", "\\pod{a}", "\\pmod{b^2}",
  "\\mod\\frac12", "\\iff", "\\implies", "\\impliedby", "\\iff^2", "\\iff_1^2",
  "\\implies^2", "\\implies_1^2", "\\impliedby^2", "\\impliedby_1^2", "\\iff^2 x",
  "\\iff\\relax^2", "\\oiint", "\\oiiint", "\\oiint^2", "\\oiint_1^2",
  "\\oiint\\nolimits^2", "\\oiint\\limits^2", "\\oiiint^2", "\\oiiint_1^2",
  "\\int^2", "\\int_1^2", "\\intop^2", "∫^2", "∫_1^2", "∯^2", "∯_1^2",
  "∰^2", "∰_1^2", "\\smallint^2", "\\notag^2", "\\notag_1^2", "\\nonumber^2",
  "\\nonumber_1^2", "\\html@mathml{a}{}^2", "{\\notag}^2", "{\\nonumber}^2",
];

const controlSymbolParityCases = [
  "\\#", "\\$", "\\&", "\\Vert", "\\vert", "\\backslash",
  "\\#^2", "\\$^2", "\\&^2", "\\Vert^2", "\\vert^2", "\\backslash^2",
  "\\#_1^2", "\\Vert_1^2", "\\mathbf{\\#}", "\\mathbf{\\Vert}",
  "\\mathbf{\\backslash}", "\\left(\\Vert\\right)^2", "\\left(\\vert\\right)^2",
  "\\left(\\backslash\\right)^2", "\\left\\Vert x\\right\\Vert",
  "\\left\\vert x\\right\\vert", "\\#+\\$+\\&+\\Vert+\\vert+\\backslash",
];

const textControlParityCases = [
  "\\text{\\ordinarycolon}", "\\text{a\\ordinarycolon b}",
  "\\operatorname{\\ordinarycolon}", "\\text{a\\nonumber b}", "\\text{a\\notag b}",
  "\\text{\\nonumber x}", "\\text{\\notag x}", "\\text{a{\\notag}b}",
  "\\text{a\\ordinarycolon\\notag b}",
];

const gatheredAlignedatParityCases = [
  "\\begin{gathered}a&b\\end{gathered}",
  "\\begin{gathered}a&b\\\\c&d\\end{gathered}",
  "\\begin{gathered}a&b\\\\c\\end{gathered}",
  "\\begin{gathered}\\end{gathered}",
  "\\begin{gathered}a\\\\b\\end{gathered}",
  "\\begin{gathered}a&b\\\\c&d\\end{gathered}^2",
  "\\begin{alignedat}{2}\\end{alignedat}",
  "\\begin{alignedat}{2}a&=b\\end{alignedat}",
];

const modularCommandMacroParityCases = [
  "\\mod^2", "\\mod_1", "\\mod_1^2", "\\mod ^2", "\\mod{}^2", "\\mod^2 x", "\\mod_1^2 x",
  "\\pmod^2", "\\pmod_1", "\\pmod_1^2", "\\pmod ^2", "\\pmod^2 x", "\\pmod_1^2 x",
  "\\pod^2", "\\pod_1", "\\pod_1^2", "\\pod ^2", "\\pod^2 x", "\\pod_1^2 x",
  "\\pod\\frac12", "\\pod\\frac{a}{b}", "\\pmod\\frac12", "\\pmod\\frac{a}{b}",
  "\\mod\\frac12", "\\mod\\frac{a}{b}", "\\pod\\text{ab}", "\\pod\\text{a b}",
  "\\pmod\\text{ab}", "\\pmod\\text{a b}", "\\mod\\text{ab}", "\\mod\\text{a b}",
  "\\pod\\sqrt{x}", "\\pmod\\sqrt{x}", "\\mod\\sqrt{x}",
  "\\pod\\alpha", "\\pmod\\alpha", "\\mod\\alpha",
  "\\pod\\frac12^2", "\\pmod\\frac12^2", "\\mod\\frac12^2",
  "\\pod\\text{ab}^2", "\\pmod\\text{ab}^2",
  "\\scriptstyle\\mod^2", "\\displaystyle\\pod^2", "\\scriptscriptstyle\\pmod_1^2",
  "x+\\pod\\frac12+y", "\\pmod{\\pod{a}}", "\\pod{a\\pmod b}", "\\mod\\frac{a}{b}^2",
  "\\def\\m{mod}\\m^2", "\\pod\\relax^2", "\\pmod\\relax^2", "\\mod\\relax^2",
];

const braketSetBodyParityCases = [
  "\\Set{^2}", "\\Set{_2}", "\\Set{_1^2}", "\\set{^2}", "\\set{_2}", "\\set{_1^2}",
  "\\Set{x^2}", "\\Set x^2", "\\Set{{^2}}", "\\set x^2", "\\set{{^2}}",
  "\\Set{\\frac12}^2", "\\set{\\frac{a}{b}}^2", "\\Set{\\sqrt{x}}^2", "\\set{\\sqrt{x}}_i",
  "\\Set{\\mathbf{x}}_i", "\\Set{\\text{a b}}^2", "\\set{\\alpha}^2",
  "\\Set{a|b}^2", "\\set{a|b}^2", "\\Set{}^2", "\\set{}^2", "\\Set\\alpha^2", "\\set\\sum^2",
];

const operatorNameValidTextControlParityCases = [
  "\\operatorname{\\text{\\textdegree}}", "\\operatorname{\\text{a\\textdegree b}}",
  "\\operatorname{\\degree}", "\\operatorname{\\S}", "\\operatorname{\\P}",
  "\\operatorname{\\pounds}", "\\operatorname{\\yen}", "\\operatorname{\\checkmark}",
  "\\operatorname{\\textcopyright}", "\\operatorname{\\textregistered}",
  "\\operatorname{\\text{\\i}}", "\\operatorname{\\text{\\j}}", "\\operatorname{\\text{\\ss}}",
  "\\operatorname{\\text{a b}}", "\\operatorname*{\\text{argmax}}",
];

const modularCommandMacroErrorParityCases = [
  ["{\\mod}^2", false], ["{\\mod}^2", true],
  ["\\mod{", false], ["\\pod{", false], ["\\pmod{", false],
  ["\\mod{a", false], ["\\pod{a b", false], ["\\pmod{a b", false],
  ["\\mod\\unknown", false], ["\\pod\\unknown", false], ["\\pmod\\unknown", false],
  ["\\mod^2\\unknown", false], ["\\pod^2\\unknown", false], ["\\pmod^2\\unknown", false],
  ["\\mod\\frac", false], ["\\pod\\frac", false], ["\\pmod\\frac", false],
  ["\\mod\\frac12\\right)", false], ["\\pmod{\\unknown}", false], ["\\pod{a\\unknown}", false],
];

const braketSetBodyErrorParityCases = [
  ["\\Set^2", false], ["\\Set_2", false], ["\\Set^2 x", false], ["\\Set_2 x", false],
  ["\\Set ^2", false], ["\\Set _2", false], ["\\set^2", false], ["\\set_2", false],
  ["\\set^2 x", false], ["\\set_2 x", false], ["\\set ^2", false], ["\\set _2", false],
  ["\\Set{^}", false], ["\\Set{_}", false], ["\\set{^}", false], ["\\set{_}", false],
  ["\\Set\\frac12", false], ["\\Set\\frac{a}{b}", false],
  ["\\set\\frac12", false], ["\\set\\frac{a}{b}", false],
  ["\\Set\\sqrt{x}", false], ["\\Set\\sqrt2", false],
  ["\\set\\sqrt{x}", false], ["\\set\\sqrt2", false],
  ["\\Set\\hat{x}", false], ["\\set\\hat{x}", false],
  ["\\Set\\mathbf{x}", false], ["\\set\\mathrm{x}", false],
  ["\\Set\\overline{x}", false], ["\\Set\\underline{x}", false],
  ["\\Set\\operatorname{x}", false], ["\\Set\\phantom{x}", false],
  ["\\Set\\overset{a}{b}", false], ["\\Set\\cancel{x}", false],
  ["\\Set\\text{x}", false], ["\\Set\\textbf{x}", false], ["\\Set\\xleftarrow{x}", false],
  ["\\Set\\frac12", true], ["\\set^2", true], ["\\Set\\sqrt{x}", true],
];

const operatorNameTextControlErrorParityCases = [
  ["\\operatorname{\\textdegree}", false], ["\\operatorname{\\textdegree x}", false],
  ["\\operatorname{\\textdegree}^2", false], ["\\operatorname{\\textdegree}_1", false],
  ["\\operatorname*{\\textdegree}", false], ["\\operatornamewithlimits{\\textdegree}", false],
  ["\\operatorname{\\textemdash}", false], ["\\operatorname{\\textendash}", false],
  ["\\operatorname{\\textbackslash}", false], ["\\operatorname{\\textbackslash x}", false],
  ["\\operatorname{\\textbar}", false], ["\\operatorname{\\textbardbl}", false],
  ["\\operatorname{\\textbraceleft}", false], ["\\operatorname{\\textbraceright}", false],
  ["\\operatorname{\\textdagger}", false], ["\\operatorname{\\textdaggerdbl}", false],
  ["\\operatorname{\\textdollar}", false], ["\\operatorname{\\textless}", false],
  ["\\operatorname{\\textgreater}", false], ["\\operatorname{\\textquotedblleft}", false],
  ["\\operatorname{\\textquotedblright}", false], ["\\operatorname{\\textquoteleft}", false],
  ["\\operatorname{\\textquoteright}", false], ["\\operatorname{\\textsterling}", false],
  ["\\operatorname{\\textunderscore}", false], ["\\operatorname{\\textasciicircum}", false],
  ["\\operatorname{\\textasciitilde}", false],
  ["\\operatorname{\\i}", false], ["\\operatorname{\\i x}", false], ["\\operatorname{\\j}", false],
  ["\\operatorname{\\ss}", false], ["\\operatorname{\\ae}", false], ["\\operatorname{\\oe}", false],
  ["\\operatorname{\\o}", false], ["\\operatorname{\\O}", false], ["\\operatorname{\\AE}", false],
  ["\\operatorname{\\OE}", false], ["\\operatorname{a\\textdegree b}", false],
  ["\\operatorname{a\\i b}", false], ["\\operatorname{\\textdegree x}", true],
];

const declarationArgumentParityCases = [];
{
  const declarations = [
    "\\displaystyle", "\\textstyle", "\\scriptstyle", "\\scriptscriptstyle",
    "\\rm", "\\sf", "\\tt", "\\bf", "\\it", "\\cal",
    "\\tiny", "\\sixptsize", "\\scriptsize", "\\footnotesize", "\\small", "\\normalsize",
    "\\large", "\\Large", "\\LARGE", "\\huge", "\\Huge",
  ];
  const contexts = [
    (d) => "\\frac" + d + "{b}", (d) => "\\frac" + d + "12",
    (d) => "\\dfrac" + d + "{b}", (d) => "\\tfrac" + d + "{b}",
    (d) => "\\binom" + d + "{b}", (d) => "\\sqrt[3]" + d,
    (d) => "\\hat" + d, (d) => "\\overline" + d,
    (d) => "\\underline" + d, (d) => "\\mathbf" + d,
    (d) => "\\mathrm" + d, (d) => "\\boldsymbol" + d,
    (d) => "\\text" + d, (d) => "\\textbf" + d,
    (d) => "\\textcolor{red}" + d, (d) => "\\boxed" + d,
    (d) => "\\cancel" + d, (d) => "\\overset" + d + "{b}",
    (d) => "\\overset{a}" + d, (d) => "\\underset" + d + "{b}",
    (d) => "\\stackrel" + d + "{b}", (d) => "\\operatorname" + d,
    (d) => "\\operatorname{" + d + "}", (d) => "\\phantom" + d,
    (d) => "\\smash" + d, (d) => "\\colorbox{yellow}" + d,
    (d) => "\\fcolorbox{red}{blue}" + d, (d) => "\\fbox" + d,
    (d) => "\\angl" + d, (d) => "\\raisebox{2pt}" + d,
    (d) => "\\reflectbox" + d, (d) => "\\mathllap" + d,
    (d) => "\\xrightarrow" + d, (d) => "\\xleftarrow" + d,
    (d) => "\\html@mathml" + d + "{b}",
    (d) => "\\html@mathml{a}" + d,
    (d) => "\\@binrel" + d + "{b}", (d) => "\\@binrel{a}" + d,
    (d) => "\\substack" + d, (d) => "\\pmb" + d,
    (d) => "\\vcenter" + d, (d) => "\\acute" + d,
    (d) => "\\widecheck" + d, (d) => "\\overbracket" + d,
  ];
  for (const context of contexts) {
    for (const declaration of declarations) declarationArgumentParityCases.push(context(declaration));
  }
}

const textSingleTokenParityCases = [];
{
  const commands = [
    "\\,", "\\:", "\\;", "\\!", "\\>", "\\enspace", "\\enskip", "\\negmedspace",
    "\\negthickspace", "\\quad", "\\qquad", "\\displaystyle", "\\scriptstyle",
    "\\rm", "\\bf", "\\tiny", "\\Huge", "\\vdots",
  ];
  const wrappers = [
    (c) => "\\text" + c, (c) => "\\textrm" + c, (c) => "\\textbf" + c,
    (c) => "\\textit" + c, (c) => "\\fbox" + c, (c) => "\\angl" + c,
    (c) => "\\colorbox{yellow}" + c, (c) => "\\fcolorbox{red}{blue}" + c,
    (c) => "\\raisebox{2pt}" + c, (c) => "\\reflectbox" + c,
    (c) => "\\sout" + c, (c) => "\\textcolor{red}" + c, (c) => "\\hbox" + c,
  ];
  for (const wrapper of wrappers) {
    for (const command of commands) textSingleTokenParityCases.push(wrapper(command));
  }
  textSingleTokenParityCases.push(
    String.raw`\text{a\,b}`, String.raw`\text{a\:b}`, String.raw`\text{a\enskip b}`,
    String.raw`\text{a\negmedspace b}`, String.raw`\text{a\negthickspace b}`,
    String.raw`\text{a\displaystyle b}`, String.raw`\text{a\tiny b}`, String.raw`\text{a\rm b}`,
    String.raw`\text{a\textbf\,b}`, String.raw`\text{\rm}`, String.raw`\text{\tiny}`,
    String.raw`\text{\displaystyle}`, String.raw`\textbf{\,}`, String.raw`\textbf{\tiny}`,
    String.raw`\textbf{\rm}`, String.raw`\fbox{\tiny}`, String.raw`\colorbox{yellow}{\tiny}`,
  );
}

const braketSpacingParityCases = [
  String.raw`\Set\substack`, String.raw`\Set\substack x`, String.raw`\Set\substack{x}`,
  String.raw`\Set\substack\frac12`, String.raw`\Set\tiny`, String.raw`\Set\tiny x`,
  String.raw`\Set\tiny{x}`, String.raw`\Set{\tiny x}`, String.raw`\Set{a\tiny b}`,
  String.raw`\set\substack{x}`, String.raw`\set\tiny x`, String.raw`\set{\tiny x}`,
  String.raw`\set\substack x`, String.raw`\Set\displaystyle x`, String.raw`\Set\rm x`,
  String.raw`\Set\bf x`, String.raw`\Set\scriptstyle x`, String.raw`\Set\Huge x`,
  String.raw`\Set{a|\tiny b}`, String.raw`\Set{a\|b}`, String.raw`\set{a|\tiny b}`,
  String.raw`\Set{a b}`,
];

const braketInternalBodyParityCases = [
  String.raw`\bra@set{\{}{\mid}{}{\}}\frac12`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\frac{x}{y}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\sqrt{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\hat{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathop{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathord{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathbin{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathrel{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathopen{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathclose{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathpunct{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathinner{x}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\mathchoice{a}{b}{c}{d}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\vphantom{(}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\hat x`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\bf x`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\rm x`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\text{ab}`,
  String.raw`\bra@set{\{}{\mid}{}{\}}\alpha`,
];

const sizedSpacingParityCases = [
  String.raw`\tiny\:`, String.raw`\scriptsize\:`, String.raw`\footnotesize\:`,
  String.raw`\small\:`, String.raw`\large\:`, String.raw`\tiny\;`, String.raw`\tiny\,`,
  String.raw`\small\,`, String.raw`\tiny\negmedspace`, String.raw`\tiny\negthickspace`,
  String.raw`\scriptstyle\:`, String.raw`\scriptstyle\,`, String.raw`\scriptscriptstyle\,`,
  String.raw`\scriptstyle\negmedspace`, String.raw`x^{\:}`, String.raw`x^{\negmedspace}`,
  String.raw`\frac{\:}{b}`, String.raw`\frac{\negmedspace}{b}`,
  String.raw`\overset{\negmedspace}{a}`, String.raw`\sqrt[3]\:`,
  String.raw`\substack\,`, String.raw`\substack\:`, String.raw`\substack\negmedspace`,
  String.raw`\frac\enskip{b}`, String.raw`\frac\negmedspace{b}`,
  String.raw`\frac\negthickspace{b}`, String.raw`\hat\negmedspace`,
  String.raw`\overline\negmedspace`, String.raw`\mathbf\enskip`,
  String.raw`\phantom\enskip`, String.raw`\xrightarrow\enskip`,
];

const verbAndTextParityCases = [
  String.raw`\frac\verb|a|{b}`, String.raw`\dfrac\verb|a|{b}`,
  String.raw`\binom\verb|a|12`, String.raw`\mathbf\verb|a|`,
  String.raw`\phantom\verb|a|`, String.raw`\xrightarrow\verb|a|`,
  String.raw`\operatorname\verb|a|`, String.raw`\hat\verb|a|`,
  String.raw`\sqrt\verb|a|`, String.raw`\boxed\verb|a|`, String.raw`x^\verb|a|`,
  String.raw`\sqrt[3]\verb|a|`, String.raw`\text\verb|a|`,
  String.raw`\substack\relax`, String.raw`\text{a\boxed{x}b}`,
  String.raw`\text{a\boxed{x+y}b}`, String.raw`\text{\boxed{x}}`,
  String.raw`\text{a\boxed{\frac12}b}`, String.raw`\text{a\boxed{\sum}b}`,
];

const declarationArgumentErrorParityCases = [];
{
  const sources = [
    String.raw`\sqrt\displaystyle`, String.raw`\sqrt\rm`, String.raw`\sqrt\tiny`,
    String.raw`\mathchoice\displaystyle{a}{b}{c}{d}`, String.raw`\mathchoice\tiny{a}{b}{c}{d}`,
    String.raw`\mathop\displaystyle`, String.raw`\mathord\displaystyle`, String.raw`\mathbin\tiny`,
    String.raw`\mathrel\rm`, String.raw`\mathinner\displaystyle`, String.raw`\x^\displaystyle`,
    String.raw`\x_\scriptstyle`, String.raw`\x^\rm`, String.raw`\x_\tiny`,
    String.raw`\text{\r\tiny}`, String.raw`\text{\'\displaystyle}`, String.raw`\text{\u\Huge}`,
    String.raw`\frac\color{red}{b}`, String.raw`\text\color{red}`, String.raw`\text\kern1pt`,
    String.raw`\text\mskip1mu`, String.raw`\text{\r\Huge}`,
  ];
  for (const source of sources) {
    declarationArgumentErrorParityCases.push([source, false], [source, true]);
  }
}

const braketInternalErrorParityCases = [];
{
  const sources = [
    String.raw`\@braketbar`, String.raw`\@braketvert`, String.raw`\@braketmed`,
    String.raw`\@braketthick`, String.raw`\@iffarrow`, String.raw`\@impliesarrow`,
    String.raw`\@impliedbyarrow`, String.raw`\Set\@braketbar`, String.raw`\Set\mathop x`,
    String.raw`\Set\mathord x`, String.raw`\Set\mathbin x`, String.raw`\Set\mathrel x`,
    String.raw`\Set\mathinner x`, String.raw`\Set\sqrt{x}`, String.raw`\Set\hat{x}`,
    String.raw`\Set\frac12`, String.raw`\set\frac12`, String.raw`\Set\tiny x\unknown`,
    String.raw`\substack\frac12`, String.raw`\substack\hat{x}`, String.raw`\@braketbar{x}`,
    String.raw`\bra@set{<}{|}{|}{>}\@braketbar`,
  ];
  for (const source of sources) {
    braketInternalErrorParityCases.push([source, false], [source, true]);
  }
}

const unbracedRenderParityCases = [];
{
  const primitiveContexts = [
    "\\sqrt", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen", "\\mathclose",
    "\\mathpunct", "\\mathinner", "\\mathop", "x^", "x_",
  ];
  const dotArguments = [
    "\\dots", "\\cdots", "\\ldots", "\\dotso", "\\dotsc", "\\dotsb",
    "\\dotsm", "\\dotsx", "\\@cdots",
  ];
  for (const context of primitiveContexts) {
    for (const argument of dotArguments) unbracedRenderParityCases.push(context + argument);
    unbracedRenderParityCases.push(context + "\\html@mathml{a}{b}");
  }
  for (const argument of dotArguments) {
    unbracedRenderParityCases.push(
      "\\frac" + argument + "2", "\\frac2" + argument,
      "\\hat" + argument, "\\overline" + argument, "\\textcolor{red}" + argument,
      "\\overset{" + argument + "}{a}", "\\overset{a}" + argument,
      "\\boxed" + argument, "\\operatorname" + argument,
    );
  }
  const spacingArguments = ["\\enskip", "\\negmedspace", "\\negthickspace"];
  for (const argument of spacingArguments) {
    for (const outer of ["\\frac", "\\dfrac", "\\tfrac", "\\binom"]) {
      unbracedRenderParityCases.push(outer + argument + "2", outer + "2" + argument);
    }
    for (const outer of [
      "\\hat", "\\overline", "\\underline", "\\textcolor{red}", "\\boxed",
      "\\cancel", "\\phantom", "\\smash", "\\vcenter", "\\pmb", "\\mathllap",
      "\\operatorname", "\\substack",
    ]) {
      unbracedRenderParityCases.push(outer + argument);
    }
    for (const outer of ["\\overset{a}", "\\underset{a}", "\\stackrel{a}"]) {
      unbracedRenderParityCases.push(outer + argument);
    }
  }
  unbracedRenderParityCases.push(
    "\\def\\a{\\@char{65}}\\hat\\a",
    "\\def\\a{\\enskip}\\hat\\a",
    "\\def\\a{\\dots}\\sqrt\\a",
    "\\def\\a{\\dots}x^\\a",
    "\\def\\a{\\@binrel{x}{y}}\\hat\\a",
    "\\def\\a{\\html@mathml{a}{b}}\\hat\\a",
  );
}

const unbracedPrimitiveErrorParityCases = [];
{
  const primitiveContexts = [
    "\\sqrt", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen", "\\mathclose",
    "\\mathpunct", "\\mathinner", "\\mathop", "x^", "x_",
  ];
  const rejectedArguments = [
    "\\enskip", "\\negmedspace", "\\negthickspace", "\\@char{65}", "\\@binrel{x}{y}",
    "\\htmlClass{a}{b}", "\\href{https://x}{y}", "\\url{https://x}", "\\includegraphics{x.png}",
  ];
  const rejectedSources = [];
  for (const context of primitiveContexts) {
    for (const argument of rejectedArguments) rejectedSources.push(context + argument);
  }
  for (const argument of ["\\@char{65}", "\\@binrel{x}{y}", "\\htmlClass{a}{b}",
    "\\href{https://x}{y}", "\\url{https://x}", "\\includegraphics{x.png}"]) {
    rejectedSources.push("\\sqrt[3]" + argument);
  }
  for (const context of [
    "\\sqrt", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen", "\\mathclose",
    "\\mathpunct", "\\mathinner", "\\mathop", "x^", "x_",
  ]) {
    rejectedSources.push(context + "\\dotsi");
  }
  for (const source of new Set(rejectedSources)) {
    unbracedPrimitiveErrorParityCases.push([source, false], [source, true]);
  }
  for (const source of [
    "\\def\\a{\\enskip}\\sqrt\\a",
    "\\def\\a{\\enskip}\\mathord\\a",
    "\\def\\a{\\@char{65}}\\sqrt\\a",
  ]) {
    unbracedPrimitiveErrorParityCases.push([source, false], [source, true]);
  }
}

const unbracedScannedErrorParityCases = [];
{
  const rejectedArguments = [
    "\\@char{65}", "\\@binrel{x}{y}", "\\html@mathml{a}{b}", "\\htmlClass{a}{b}",
    "\\href{https://x}{y}", "\\url{https://x}", "\\includegraphics{x.png}",
  ];
  const oneArgumentOuters = [
    "\\hat", "\\widehat", "\\overline", "\\underline", "\\textcolor{red}",
    "\\boxed", "\\cancel", "\\phantom", "\\smash", "\\vcenter", "\\pmb",
    "\\mathllap", "\\mathrlap", "\\mathclap", "\\fbox", "\\colorbox{red}",
    "\\operatorname", "\\substack",
  ];
  const twoArgumentOuters = ["\\overset{a}", "\\underset{a}", "\\stackrel{a}"];
  const rejectedSources = [];
  for (const outer of oneArgumentOuters) {
    for (const argument of rejectedArguments) rejectedSources.push(outer + argument);
  }
  for (const outer of twoArgumentOuters) {
    for (const argument of rejectedArguments) rejectedSources.push(outer + argument + "{b}");
  }
  for (const argument of rejectedArguments) {
    rejectedSources.push(
      "\\frac" + argument + "2", "\\frac2" + argument, "\\tfrac" + argument + "2",
      "\\dfrac{2}" + argument, "\\binom" + argument + "2",
    );
  }
  for (const source of new Set(rejectedSources)) {
    unbracedScannedErrorParityCases.push([source, false], [source, true]);
  }
  unbracedScannedErrorParityCases.push(
    ["\\def\\a{\\@char}\\hat\\a{65}", false],
    ["\\def\\a{\\@char}\\hat\\a{65}", true],
  );
}

const internalDotsErrorParityCases = [
  ["\\@dotsord", false],
  ["\\@dotsord", true],
  ["\\@dotsispacing", false],
  ["\\@dotsispacing", true],
  ["\\def\\a{x}\\@dotsord", false],
  ["\\def\\a{x}\\@dotsord", true],
  ["\\def\\a{x}\\@dotsispacing", false],
  ["\\def\\a{x}\\@dotsispacing", true],
  ["\\text{\\@dotsord}", false],
  ["\\text{\\@dotsord}", true],
  ["\\text{\\@dotsispacing}", false],
  ["\\text{\\@dotsispacing}", true],
];

const unbracedInfixRenderParityCases = [];
{
  const args = ["\\over", "\\atop", "\\choose", "\\brace", "\\brack"];
  const contexts = [
    (a) => `\\frac${a}2`, (a) => `\\frac2${a}`, (a) => `\\dfrac${a}2`, (a) => `\\tfrac${a}2`,
    (a) => `\\binom${a}2`, (a) => `\\dbinom${a}2`, (a) => `\\tbinom${a}2`,
    (a) => `\\cfrac${a}2`, (a) => `\\cfrac2${a}`,
    (a) => `\\hat${a}`, (a) => `\\widehat${a}`, (a) => `\\overline${a}`, (a) => `\\underline${a}`,
    (a) => `\\vec${a}`, (a) => `\\tilde${a}`, (a) => `\\acute${a}`, (a) => `\\grave${a}`,
    (a) => `\\breve${a}`, (a) => `\\check${a}`, (a) => `\\mathring${a}`,
    (a) => `\\overbrace${a}`, (a) => `\\underbrace${a}`, (a) => `\\overbracket${a}`,
    (a) => `\\underbracket${a}`, (a) => `\\textcolor{red}${a}`, (a) => `\\boxed${a}`,
    (a) => `\\cancel${a}`, (a) => `\\bcancel${a}`, (a) => `\\xcancel${a}`, (a) => `\\sout${a}`,
    (a) => `\\phase${a}`, (a) => `\\phantom${a}`, (a) => `\\hphantom${a}`, (a) => `\\vphantom${a}`,
    (a) => `\\smash${a}`, (a) => `\\mathbf${a}`, (a) => `\\mathrm${a}`, (a) => `\\mathit${a}`,
    (a) => `\\mathsf${a}`, (a) => `\\mathtt${a}`, (a) => `\\mathcal${a}`, (a) => `\\mathbb${a}`,
    (a) => `\\mathfrak${a}`, (a) => `\\mathnormal${a}`, (a) => `\\mathsfit${a}`,
    (a) => `\\boldsymbol${a}`, (a) => `\\bm${a}`, (a) => `\\pmb${a}`, (a) => `\\vcenter${a}`,
    (a) => `\\mathllap${a}`, (a) => `\\mathrlap${a}`, (a) => `\\mathclap${a}`,
    (a) => `\\operatorname${a}`, (a) => `\\substack${a}`,
    (a) => `\\overset{a}${a}`, (a) => `\\overset${a}{a}`, (a) => `\\underset{a}${a}`,
    (a) => `\\underset${a}{a}`, (a) => `\\stackrel{a}${a}`, (a) => `\\stackrel${a}{a}`,
    (a) => `\\xrightarrow${a}`, (a) => `\\xleftarrow${a}`, (a) => `\\sqrt[3]${a}`,
    (a) => `\\html@mathml${a}{a+b}`, (a) => `\\@binrel{=}${a}`,
    (a) => `\\genfrac{}{}{}{0}${a}{2}`, (a) => `\\genfrac{}{}{}{0}2${a}`,
  ];
  for (const context of contexts) {
    for (const arg of args) unbracedInfixRenderParityCases.push(context(arg));
  }
  unbracedInfixRenderParityCases.push(
    "\\def\\a{\\over}\\frac\\a2", "\\def\\a{\\over}\\hat\\a",
    "\\def\\a{\\atop}\\frac{\\a}{2}", "\\def\\a{\\choose}\\sqrt[3]\\a",
  );
}

const unbracedInfixErrorParityCases = [];
{
  const args = ["\\over", "\\atop", "\\choose", "\\brace", "\\brack", "\\above1pt"];
  for (const arg of args) {
    for (const context of [
      (a) => `x^${a}`, (a) => `x_${a}`, (a) => `\\sqrt${a}`, (a) => `\\mathord${a}`,
      (a) => `\\mathbin${a}`, (a) => `\\mathrel${a}`, (a) => `\\mathopen${a}`,
      (a) => `\\mathclose${a}`, (a) => `\\mathpunct${a}`, (a) => `\\mathinner${a}`,
      (a) => `\\mathop${a}`, (a) => `\\mathchoice${a}{a}{b}{c}`,
    ]) unbracedInfixErrorParityCases.push(context(arg));
    unbracedInfixErrorParityCases.push(`\\frac${arg}`);
  }
  unbracedInfixErrorParityCases.push("\\hat\\above1pt");
}

const unbracedNotRenderParityCases = [];
{
  const contexts = [
    (a) => `\\frac${a}2`, (a) => `\\frac2${a}`, (a) => `\\dfrac${a}2`, (a) => `\\tfrac${a}2`,
    (a) => `\\binom${a}2`, (a) => `\\dbinom${a}2`, (a) => `\\cfrac${a}{2}`,
    (a) => `\\hat${a}`, (a) => `\\widehat${a}`, (a) => `\\overline${a}`, (a) => `\\underline${a}`,
    (a) => `\\vec${a}`, (a) => `\\tilde${a}`, (a) => `\\acute${a}`, (a) => `\\grave${a}`,
    (a) => `\\breve${a}`, (a) => `\\check${a}`, (a) => `\\mathring${a}`,
    (a) => `\\overbrace${a}`, (a) => `\\underbrace${a}`, (a) => `\\overbracket${a}`,
    (a) => `\\underbracket${a}`, (a) => `\\textcolor{red}${a}`, (a) => `\\boxed${a}`,
    (a) => `\\cancel${a}`, (a) => `\\bcancel${a}`, (a) => `\\xcancel${a}`, (a) => `\\sout${a}`,
    (a) => `\\phase${a}`, (a) => `\\phantom${a}`, (a) => `\\hphantom${a}`, (a) => `\\vphantom${a}`,
    (a) => `\\smash${a}`, (a) => `\\mathbf${a}`, (a) => `\\mathrm${a}`, (a) => `\\mathit${a}`,
    (a) => `\\mathsf${a}`, (a) => `\\mathtt${a}`, (a) => `\\mathcal${a}`, (a) => `\\mathbb${a}`,
    (a) => `\\mathfrak${a}`, (a) => `\\mathnormal${a}`, (a) => `\\mathsfit${a}`,
    (a) => `\\boldsymbol${a}`, (a) => `\\bm${a}`, (a) => `\\pmb${a}`, (a) => `\\vcenter${a}`,
    (a) => `\\mathllap${a}`, (a) => `\\mathrlap${a}`, (a) => `\\mathclap${a}`,
    (a) => `\\operatorname${a}`, (a) => `\\substack${a}`,
    (a) => `\\overset{a}${a}`, (a) => `\\overset${a}{a}`, (a) => `\\underset{a}${a}`,
    (a) => `\\underset${a}{a}`, (a) => `\\stackrel{a}${a}`, (a) => `\\stackrel${a}{a}`,
    (a) => `\\xrightarrow${a}`, (a) => `\\xleftarrow${a}`, (a) => `\\sqrt${a}`,
    (a) => `\\sqrt[3]${a}`, (a) => `x^${a}`, (a) => `x_${a}`, (a) => `\\mathord${a}`,
    (a) => `\\mathbin${a}`, (a) => `\\mathrel${a}`, (a) => `\\mathopen${a}`,
    (a) => `\\mathclose${a}`, (a) => `\\mathpunct${a}`, (a) => `\\mathinner${a}`,
    (a) => `\\mathop${a}`, (a) => `\\mathchoice${a}{a}{b}{c}`, (a) => `\\html@mathml${a}{a+b}`,
    (a) => `\\@binrel{=}${a}`, (a) => `\\genfrac{}{}{}{0}${a}{2}`,
    (a) => `\\genfrac{}{}{}{0}2${a}`,
  ];
  for (const context of contexts) unbracedNotRenderParityCases.push(context("\\not"));
  unbracedNotRenderParityCases.push(
    "\\frac\\not=x", "\\mathrm\\not=", "\\mathrm\\not2", "\\mathrm\\not{x}",
    "\\mathbb\\not=", "\\mathbf\\not=", "\\boldsymbol\\not=", "\\bm\\not=",
    "\\boldsymbol{\\not}", "\\boldsymbol{\\not}=",
    "\\frac\\not\\alpha", "\\frac\\not\\not2", "\\def\\a{\\not}\\frac\\a2",
    "\\def\\a{\\not}\\hat\\a", "\\def\\a{\\not}\\mathord\\a",
  );
}

const unbracedBmodRenderParityCases = [];
{
  const contexts = [
    (a) => `\\frac${a}2`, (a) => `\\frac2${a}`, (a) => `\\dfrac${a}2`, (a) => `\\tfrac${a}2`,
    (a) => `\\binom${a}2`, (a) => `\\dbinom${a}2`, (a) => `\\cfrac${a}{2}`,
    (a) => `\\hat${a}`, (a) => `\\widehat${a}`, (a) => `\\overline${a}`, (a) => `\\underline${a}`,
    (a) => `\\vec${a}`, (a) => `\\tilde${a}`, (a) => `\\acute${a}`, (a) => `\\grave${a}`,
    (a) => `\\overbrace${a}`, (a) => `\\underbrace${a}`, (a) => `\\textcolor{red}${a}`,
    (a) => `\\boxed${a}`, (a) => `\\cancel${a}`, (a) => `\\bcancel${a}`, (a) => `\\xcancel${a}`,
    (a) => `\\sout${a}`, (a) => `\\phase${a}`, (a) => `\\phantom${a}`, (a) => `\\hphantom${a}`,
    (a) => `\\vphantom${a}`, (a) => `\\smash${a}`, (a) => `\\mathbf${a}`, (a) => `\\mathrm${a}`,
    (a) => `\\mathit${a}`, (a) => `\\mathsf${a}`, (a) => `\\mathtt${a}`, (a) => `\\mathcal${a}`,
    (a) => `\\mathbb${a}`, (a) => `\\mathfrak${a}`, (a) => `\\mathnormal${a}`,
    (a) => `\\mathsfit${a}`, (a) => `\\boldsymbol${a}`, (a) => `\\bm${a}`,
    (a) => `\\operatorname${a}`, (a) => `\\substack${a}`,
    (a) => `\\overset{a}${a}`, (a) => `\\overset${a}{a}`, (a) => `\\underset{a}${a}`,
    (a) => `\\underset${a}{a}`, (a) => `\\stackrel{a}${a}`, (a) => `\\stackrel${a}{a}`,
    (a) => `\\xrightarrow${a}`, (a) => `\\xleftarrow${a}`, (a) => `\\sqrt[3]${a}`,
    (a) => `\\html@mathml${a}{a+b}`, (a) => `\\@binrel{=}${a}`,
    (a) => `\\genfrac{}{}{}{0}${a}{2}`, (a) => `\\genfrac{}{}{}{0}2${a}`,
  ];
  for (const context of contexts) unbracedBmodRenderParityCases.push(context("\\bmod"));
  unbracedBmodRenderParityCases.push(
    "\\frac{a\\bmod b}{2}", "\\dfrac{a\\bmod b}{2}", "\\tfrac{a\\bmod b}{2}",
    "\\frac{a\\bmod b}{\\frac{\\bmod}{2}}", "\\frac\\bmod\\bmod",
    "\\def\\a{\\bmod}\\frac\\a2", "\\def\\a{\\bmod}\\hat\\a",
    "\\def\\a{\\bmod}\\frac{\\a}{2}",
  );
}

const unbracedBmodErrorParityCases = [];
{
  for (const context of [
    (a) => `\\sqrt${a}`, (a) => `x^${a}`, (a) => `x_${a}`, (a) => `\\mathord${a}`,
    (a) => `\\mathbin${a}`, (a) => `\\mathrel${a}`, (a) => `\\mathopen${a}`,
    (a) => `\\mathclose${a}`, (a) => `\\mathpunct${a}`, (a) => `\\mathinner${a}`,
    (a) => `\\mathop${a}`, (a) => `\\mathchoice${a}{a}{b}{c}`,
  ]) unbracedBmodErrorParityCases.push(context("\\bmod"));
  unbracedBmodErrorParityCases.push("\\frac\\bmod");
}

const unbracedAtcharRenderParityCases = [
  "\\@char65", "\\@char 65", "\\@char12", "\\@char9", "\\@char31", "\\@char31x",
  "\\@char{65}", "\\@char{ 65 }", "\\@char{6 5}", "\\@char{65}2", "\\@char{0}",
  "\\@char{9}", "\\@char{1114111}", "\\text{\\@char65}", "\\text{\\@char 65}",
  "\\text{a\\@char65b}", "\\text{\\@char{65}}", "\\text{\\@char{32}}", "\\textbf{\\@char65}",
  "\\def\\a{\\@char65}\\a", "\\def\\a{\\@char65}\\hat\\a", "\\def\\a{6}\\@char\\a5",
  "\\def\\a{6}\\@char{\\a}5", "{\\@char65}", "\\frac{\\@char65}{2}", "x^{\\@char65}",
  "\\@char{65}{66}", "\\mathord{\\@char65}", "\\text{\\def\\a{\\@char65}\\a}",
];

const unbracedAtcharErrorParityCases = [
  "\\@char", "\\@char x", "\\@char{x}", "\\@char{", "\\@char{65", "\\@char{}",
  "\\@char{ }", "\\@char{1a}", "\\@char{1114112}", "\\@char{-1}", "\\@char+65",
  "\\@char\"41", "\\@char\\alpha", "\\@char\\relax", "\\@char\\char54",
  "x^\\@char65", "\\sqrt\\@char65", "\\hat\\@char65", "\\frac\\@char65 2",
  "\\frac\\@char{65}2", "\\sqrt[3]\\@char65", "\\boxed\\@char65",
  "\\text{\\@char}", "\\text{\\@char{x}}", "\\text{\\@char{", "\\text{\\@char65",
];

const unbracedExpansionRenderParityCases = [];
{
  const args = ["\\expandafter", "\\noexpand", "\\show", "\\nonumber", "\\notag"];
  const oneArg = [
    "\\hat", "\\widehat", "\\overline", "\\underline", "\\vec", "\\tilde", "\\acute", "\\grave",
    "\\breve", "\\check", "\\mathring", "\\overbrace", "\\underbrace", "\\overbracket",
    "\\underbracket", "\\textcolor{red}", "\\cancel", "\\bcancel", "\\xcancel", "\\sout",
    "\\phase", "\\phantom", "\\hphantom", "\\vphantom", "\\smash", "\\mathbf", "\\mathrm",
    "\\mathit", "\\mathsf", "\\mathtt", "\\mathcal", "\\mathbb", "\\mathfrak", "\\mathnormal",
    "\\mathsfit", "\\boldsymbol", "\\bm", "\\pmb", "\\vcenter", "\\mathllap", "\\mathrlap",
    "\\mathclap", "\\operatorname", "\\sqrt[3]", "\\@binrel{=}", "\\fbox", "\\angl",
    "\\colorbox{yellow}", "\\fcolorbox{red}{blue}", "\\raisebox{2pt}", "\\reflectbox",
  ];
  const fractions = ["\\frac", "\\dfrac", "\\tfrac", "\\cfrac", "\\binom", "\\dbinom", "\\tbinom"];
  const stacks = ["\\overset", "\\underset", "\\stackrel"];
  const primitives = [
    "\\sqrt", "x^", "x_", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen",
    "\\mathclose", "\\mathpunct", "\\mathinner", "\\mathop",
  ];
  for (const arg of args) {
    for (const outer of oneArg) {
      unbracedExpansionRenderParityCases.push(outer + arg, outer + arg + " x", outer + arg + "{2}");
    }
    for (const outer of fractions) {
      unbracedExpansionRenderParityCases.push(`${outer}2${arg}`, `${outer}2${arg} x`);
      if (arg !== "\\show") {
        unbracedExpansionRenderParityCases.push(`${outer}${arg}2`, `${outer}${arg} x`);
      }
    }
    for (const outer of stacks) {
      unbracedExpansionRenderParityCases.push(`${outer}{a}${arg}`, `${outer}{a}${arg} x`);
      if (arg !== "\\show") unbracedExpansionRenderParityCases.push(`${outer}${arg}{a}`);
    }
    unbracedExpansionRenderParityCases.push(
      `\\text${arg} x`, `\\textbf${arg} x`, `\\text${arg}{2}`, `\\textbf${arg}{2}`,
    );
    if (arg !== "\\show") {
      unbracedExpansionRenderParityCases.push(`\\text${arg}`, `\\textbf${arg}`);
    }
  }
  for (const outer of primitives) {
    unbracedExpansionRenderParityCases.push(
      `${outer}\\expandafter x`, `${outer}\\noexpand x`,
    );
  }
  unbracedExpansionRenderParityCases.push(
    "\\sqrt\\show x+y", "\\mathord\\show x+y", "\\mathop\\show x+y",
    "x^\\show x y", "x_\\show x y",
    "\\sqrt\\show x\\alpha", "\\mathord\\show x\\alpha", "x^\\show x\\alpha",
    "\\hat\\show", "\\hat\\show x y", "\\hat\\show{x}", "\\hat\\show{x}y",
    "\\hat\\show 2", "\\hat\\show{}",
    "\\frac2\\show x", "\\frac2\\show", "\\frac2\\show{2}",
    "\\sqrt[3]\\show x y",
    "\\left(\\show x y\\right)",
    "\\hat\\show\\begin{matrix}a&b\\end{matrix}",
    "\\hphantom\\show x", "\\hphantom\\show{2}", "\\hphantom\\show x y",
    "\\boldsymbol\\show{2}", "\\bm\\show{2}",
    "\\text\\show x", "\\text\\show{x}", "\\text\\show x y",
    "\\operatorname\\show x", "\\operatorname\\show\\frac12",
    "\\text\\expandafter x", "\\text\\noexpand x", "\\text\\nonumber x", "\\text\\notag x",
    "\\text{\\expandafter x}", "\\text{\\noexpand x}", "\\text{\\show x}",
    "\\def\\a{x}\\text{\\noexpand\\a}", "\\def\\a{x}\\text{\\show\\a}",
    "\\def\\a{y}\\frac\\expandafter\\a2", "\\def\\a{y}\\hat\\expandafter\\a x",
    "\\def\\a#1{[#1]}\\frac\\expandafter\\a x2", "\\def\\a#1{[#1]}\\hat\\expandafter\\a x",
    "\\def\\a{y}\\frac\\noexpand\\a2", "\\def\\a{y}\\hat\\noexpand\\a x",
    "\\def\\a{x}\\def\\b{y}\\frac\\expandafter\\expandafter\\a\\b2",
    "\\def\\a{x}\\expandafter\\a\\show y z", "\\def\\a{x}\\show\\a y",
    "\\def\\a{x}\\frac{\\noexpand\\a}{2}", "\\def\\a{x}\\frac{\\expandafter\\a}{2}",
    "\\def\\a{x}\\hat{\\noexpand\\a}", "\\def\\a{x}\\hat{\\expandafter\\a}",
    "\\def\\a{x}\\text{\\noexpand\\a}", "\\def\\a{x}\\text{\\expandafter\\a}",
    "\\def\\a{x}\\operatorname{\\noexpand\\a}", "\\def\\a{x}\\operatorname{\\expandafter\\a}",
    "\\def\\a{\\nonumber}\\frac\\a2", "\\def\\a{\\expandafter}\\frac\\a x2",
    "\\def\\a{\\noexpand}\\frac\\a x2", "\\def\\a{\\expandafter}\\sqrt\\a x",
    "\\mathchoice\\expandafter x{a}{b}{c}", "\\mathchoice\\expandafter{a}{b}{c}{d}",
    "\\mathchoice\\noexpand x{a}{b}{c}",
    "\\mathchoice\\show x{a}{b}{c}{d} y",
    "\\genfrac{}{}{}{0}\\expandafter2", "\\genfrac{}{}{}{0}\\noexpand2",
    "\\genfrac{}{}{}{0}2\\show x", "\\genfrac{}{}{}{0}\\nonumber2",
    "\\@binrel{=}\\expandafter x", "\\@binrel{=}\\noexpand x",
    "\\@binrel{=}\\show x", "\\@binrel{=}\\nonumber",
    "\\text\\expandafter", "\\text\\noexpand", "\\text\\show", "\\text\\nonumber", "\\text\\notag",
  );
}

const unbracedExpansionErrorParityCases = [];
{
  const primitives = [
    "\\sqrt", "x^", "x_", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen",
    "\\mathclose", "\\mathpunct", "\\mathinner", "\\mathop",
  ];
  for (const outer of primitives) {
    for (const arg of ["\\nonumber", "\\notag"]) {
      unbracedExpansionErrorParityCases.push(outer + arg, outer + arg + " x", outer + arg + "{2}");
    }
    unbracedExpansionErrorParityCases.push(outer + "\\show x", outer + "\\show{2}");
    if (outer !== "x^" && outer !== "x_") unbracedExpansionErrorParityCases.push(outer + "\\show x y");
    unbracedExpansionErrorParityCases.push(outer + "\\expandafter", outer + "\\noexpand");
  }
  unbracedExpansionErrorParityCases.push(
    "\\sqrt\\noexpand \\frac12", "\\mathord\\noexpand \\frac12",
    "\\mathop\\noexpand \\frac12",
    "\\sqrt\\show x y", "\\mathord\\show x y",
    "\\boxed\\show", "\\boxed\\show x", "\\boxed\\show{2}",
    "\\substack\\show", "\\substack\\show x", "\\substack\\show{2}",
    "\\substack\\noexpand", "\\substack\\noexpand x", "\\substack\\noexpand{2}",
    "\\substack\\noexpand\\alpha",
    "\\frac\\show2", "\\frac\\show x", "\\frac\\show{2}", "\\frac\\show x2",
    "\\frac\\show{x}2", "\\dfrac\\show x", "\\tfrac\\show x", "\\binom\\show x",
    "\\overset\\show{a}", "\\underset\\show{a}", "\\stackrel\\show{a}",
    "\\sqrt\\show x", "\\sqrt\\show{2}",
    "\\hat\\show x}", "\\hat\\show x&y", "{\\hat\\show x}",
    "\\text\\show\\alpha", "\\fbox\\show\\alpha", "\\textit\\show\\alpha",
    "\\mathchoice\\show x{a}{b}{c}",
    "\\mathchoice\\nonumber{a}{b}{c}{d}", "\\mathchoice\\notag{a}{b}{c}{d}",
    "\\frac\\expandafter", "\\frac\\noexpand",
    "\\sqrt\\show{2}2", "\\mathord\\show{2}2", "x^\\show{2}2", "\\frac\\show{x}",
  );
}

const expansionControlDisplayParityCases = [
  "\\begin{align}\\frac\\nonumber2&x\\end{align}",
  "\\begin{align}\\hat\\nonumber&x\\end{align}",
  "\\begin{align}\\overset{a}\\nonumber&x\\end{align}",
  "\\begin{align}a&=b\\nonumber\\\\c&=d\\end{align}",
  "\\begin{align}\\text{a\\nonumber b}\\end{align}",
  "\\begin{gather}\\frac\\nonumber2\\\\b\\end{gather}",
];

const macroBoundaryRenderParityCases = [];
{
  const args = ["\\expandafter", "\\noexpand", "\\show", "\\nonumber", "\\notag"];
  const oneArg = [
    "\\hat", "\\widehat", "\\overline", "\\underline", "\\vec", "\\tilde", "\\acute", "\\grave",
    "\\breve", "\\check", "\\mathring", "\\overbrace", "\\underbrace", "\\overbracket",
    "\\underbracket", "\\textcolor{red}", "\\cancel", "\\bcancel", "\\xcancel", "\\sout",
    "\\phase", "\\phantom", "\\hphantom", "\\vphantom", "\\smash", "\\mathbf", "\\mathrm",
    "\\mathit", "\\mathsf", "\\mathtt", "\\mathcal", "\\mathbb", "\\mathfrak", "\\mathnormal",
    "\\mathsfit", "\\boldsymbol", "\\bm", "\\pmb", "\\vcenter", "\\mathllap", "\\mathrlap",
    "\\mathclap", "\\operatorname", "\\sqrt[3]", "\\@binrel{=}", "\\fbox", "\\angl",
    "\\colorbox{yellow}", "\\fcolorbox{red}{blue}", "\\raisebox{2pt}", "\\reflectbox",
  ];
  const fractions = ["\\frac", "\\dfrac", "\\tfrac", "\\cfrac", "\\binom", "\\dbinom", "\\tbinom"];
  const stacks = ["\\overset", "\\underset", "\\stackrel"];
  const primitives = [
    "\\sqrt", "x^", "x_", "\\mathord", "\\mathbin", "\\mathrel", "\\mathopen",
    "\\mathclose", "\\mathpunct", "\\mathinner", "\\mathop",
  ];
  for (const def of args) {
    for (const outer of oneArg) {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}${outer}\\a`, `\\def\\a{${def}}${outer}\\a x`,
        `\\def\\a{${def}}${outer}\\a{2}`, `\\def\\a{${def}}${outer}{\\a}`,
        `\\def\\a{${def}}${outer}{\\a} x`,
      );
    }
    for (const outer of fractions) {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}${outer}2\\a`, `\\def\\a{${def}}${outer}2\\a x`,
        `\\def\\a{${def}}${outer}{2}{\\a} x`,
      );
      if (def !== "\\show") {
        macroBoundaryRenderParityCases.push(`\\def\\a{${def}}${outer}{\\a}{2} x`);
      }
    }
    for (const outer of stacks) {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}${outer}{a}\\a`, `\\def\\a{${def}}${outer}{a}\\a x`,
        `\\def\\a{${def}}${outer}{a}{\\a} x`,
      );
      if (def !== "\\show") {
        macroBoundaryRenderParityCases.push(`\\def\\a{${def}}${outer}{\\a}{a} x`);
      }
    }
    if (def !== "\\show" && def !== "\\nonumber" && def !== "\\notag") {
      for (const outer of primitives) {
        macroBoundaryRenderParityCases.push(
          `\\def\\a{${def}}${outer}\\a x`, `\\def\\a{${def}}${outer}{\\a} x`,
        );
      }
    }
    for (const outer of ["\\text", "\\textbf", "\\textit", "\\hbox"]) {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}${outer}\\a x`, `\\def\\a{${def}}${outer}{\\a} x`,
        `\\def\\a{${def}}${outer} a\\a b`,
      );
      if (def !== "\\show") {
        macroBoundaryRenderParityCases.push(`\\def\\a{${def}}${outer} a{\\a} b`);
      }
    }
    macroBoundaryRenderParityCases.push(
      `\\def\\a{${def}}\\operatorname{\\a} x`, `\\def\\a{${def}}\\sqrt[3]{\\a} x`,
      `\\def\\a{${def}}\\genfrac{}{}{}{0}{2}{\\a} x`,
      `\\def\\a{${def}}\\html@mathml{a}{\\a} x`,
      `\\def\\a{${def}}\\href{x}{\\a} y`,
      `\\def\\a{${def}}\\begin{matrix}\\a&x\\end{matrix}`,
    );
    if (def !== "\\show") {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}\\mathchoice{\\a}{b}{c}{d} x`,
        `\\def\\a{${def}}\\genfrac{}{}{}{0}{\\a}{2} x`,
        `\\def\\a{${def}}\\boxed{\\a}`,
      );
    }
    if (def !== "\\show" && def !== "\\noexpand") {
      macroBoundaryRenderParityCases.push(
        `\\def\\a{${def}}\\substack{\\a}`, `\\def\\a{${def}}\\substack\\a`,
      );
    }
  }
  macroBoundaryRenderParityCases.push(
    "\\def\\a{x\\show}\\hat\\a y", "\\def\\a{\\show x}\\hat\\a y",
    "\\def\\b{\\show}\\def\\a{\\b}\\hat\\a x y",
    "\\def\\a{\\show}\\hat{\\frac{2}{\\a}} x",
    "\\def\\a{\\show}\\frac{2}{\\frac{3}{\\a} x} y",
    "\\def\\a{\\show}\\frac{2}{\\hat\\a x} y",
    "\\hphantom\\show x y", "\\def\\a{\\show}\\hphantom\\a x y",
    "\\def\\a{\\show}\\hphantom{a\\a} x",
  );
}

const macroBoundaryErrorParityCases = [
  "\\def\\a{\\show}\\frac\\a2", "\\def\\a{\\show}\\frac{\\a}{2} x",
  "\\def\\a{\\show}\\sqrt{\\a}", "\\def\\a{\\show}\\sqrt{\\a} x",
  "\\def\\a{\\show}\\sqrt\\a x", "\\def\\a{\\show}\\boxed{\\a}",
  "\\def\\a{\\show}\\substack{\\a}", "\\def\\a{\\show}\\substack\\a",
  "\\def\\a{\\show}\\mathord{\\a}", "\\def\\a{\\show}\\mathop{\\a}",
  "\\def\\a{\\show}\\genfrac{}{}{}{0}{\\a}{2}",
  "\\def\\a{\\show}\\overset{\\a}{b}",
  "\\def\\a{\\show}\\mathchoice{\\a}{b}{c}{d} x",
  "\\def\\a{\\show}\\html@mathml{\\a}{b}",
  "\\def\\a{\\show}\\href{\\a}{y}",
  "{\\def\\a{\\show}\\hat\\a x}", "\\def\\a{\\show}{\\hat\\a x}",
  "\\def\\a{\\show}\\left(\\hat\\a x\\right)",
  "\\def\\a{\\show}\\left(\\frac{2}{\\a} x\\right)",
  "\\def\\a{\\show}\\begin{matrix}\\hat\\a x&y\\end{matrix}",
  "\\def\\a{\\show}\\hat\\a x&y",
  "\\def\\a{\\show}\\hat\\a x}",
  "\\def\\a{\\show}\\text\\show\\alpha",
  "\\def\\a{\\show}\\boxed{\\a} x",
  "\\def\\a{\\noexpand}\\substack\\a", "\\def\\a{\\noexpand}\\substack{\\a}",
  "\\substack{\\noexpand}", "\\substack\\noexpand",
];

const macroBoundaryDisplayParityCases = [
  "\\def\\a{\\nonumber}\\begin{align}a&=b\\a\\\\c&=d\\end{align}",
  "\\def\\a{\\notag}\\begin{align}a&=b\\a\\\\c&=d\\end{align}",
  "\\def\\a{\\nonumber}\\begin{align}\\frac\\a2&x\\end{align}",
  "\\def\\a{\\show}\\begin{matrix}a&b\\end{matrix}",
  "\\def\\a{\\nonumber}\\begin{gather}a\\a\\\\b\\end{gather}",
  "\\begin{align}a&=b\\noexpand\\\\c&=d\\end{align}",
  "\\def\\a{\\noexpand}\\begin{align}a&=b\\a\\\\c&=d\\end{align}",
];

const macroBoundaryTrustedParityCases = [
  "\\href{x}{\\show} y", "\\def\\a{\\show}\\href{x}{\\a} y",
  "\\def\\a{\\show}\\href{x}{a\\a} y", "\\def\\a{\\show}\\url{a\\a} y",
  "\\def\\a{\\show}\\href{x}{\\a}",
];

const htmlMathmlEmptyParityCases = [
  "\\html@mathml{}{}x", "\\html@mathml{}{}{}x", "\\html@mathml{a}{}x",
  "\\html@mathml{a}{\\relax}x", "\\html@mathml{a}{\\relax}x y",
  "\\frac{\\html@mathml{a}{}}{2}", "\\frac{\\html@mathml{a}{\\relax}}{2}",
  "\\sqrt{\\html@mathml{a}{}}", "\\hat{\\html@mathml{a}{}}",
  "\\overset{\\html@mathml{a}{}}{x}", "\\left(\\html@mathml{a}{}\\right)",
  "\\html@mathml{}{\\html@mathml{a}{}}x", "\\html@mathml{a}{}^2",
  "\\begin{matrix}\\html@mathml{a}{}x&y\\end{matrix}",
];

const boldsymbolGroupParityCases = [
  "\\boldsymbol{2}", "\\boldsymbol{{2}}", "\\boldsymbol{{{2}}}",
  "\\boldsymbol{{x}}", "\\boldsymbol{{x+y}}", "\\boldsymbol{{x}_i}",
  "\\boldsymbol{({2})}", "\\boldsymbol{{\\alpha}}", "\\boldsymbol{{2}}^2",
  "\\boldsymbol{{2}+3}", "\\boldsymbol{{\\frac12}}", "\\boldsymbol{{\\sin x}}",
  "\\boldsymbol{{}}", "\\boldsymbol{{\\relax}}", "\\boldsymbol{{\\text{x}}}",
  "\\bm{{2}}", "\\mathbf{{2}}", "\\mathrm{{2}}", "\\mathit{{2}}",
  "\\mathsf{{2}}", "\\mathtt{{2}}", "\\mathbb{{2}}", "\\mathcal{{2}}",
  "\\mathfrak{{2}}", "\\mathnormal{{2}}", "\\mathsfit{{2}}",
  "\\boldsymbol{23}", "\\boldsymbol{{23}}", "\\boldsymbol{2{3}}",
  "\\boldsymbol{{2}3}", "\\boldsymbol{{2}{3}}", "\\boldsymbol{\\mathbf{2}}",
  "\\boldsymbol{{\\mathbf{2}}}", "\\boldsymbol{\\boldsymbol{2}}",
  "\\boldsymbol{\\bm{2}}", "\\boldsymbol{\\infty}", "\\boldsymbol{\\sum}",
  "\\boldsymbol{\\operatorname{x}}", "\\boldsymbol{\\hat x}",
];

const multipleEmptyTextParityCases = [
  "\\text{{}{}}", "\\text{{}{}{}}", "\\text{{}{}}x", "\\textbf{{}{}}",
  "\\emph{{}{}}", "\\text{{\\relax}{}}", "\\text{{}{}x}", "\\text{x{}{}}",
  "\\text{{}x{}}", "\\text{a{}{}b}", "\\text{{}{}} + x",
];

const expansionTextBoundaryParityCases = [
  "\\text{\\expandafter}", "\\text{\\expandafter x}",
  "\\def\\a{\\expandafter}\\text\\a", "\\def\\a{\\expandafter}\\text{\\a}",
  "\\def\\a{\\nonumber}\\text\\a", "\\def\\a{\\nonumber}\\text{\\a}",
  "\\def\\a{\\notag}\\text\\a", "\\def\\a{\\notag}\\text{\\a}",
  "\\def\\a{\\show}\\text\\a", "\\def\\a{\\show}\\text{\\a}",
];

const noexpandRowBreakParityCases = [
  "a\\noexpand\\\\ b", "a\\noexpand\\, b", "a\\noexpand\\end b",
  "\\begin{matrix}a\\noexpand\\\\b&c\\end{matrix}",
  "\\begin{matrix}a\\noexpand\\,b&c\\end{matrix}",
  "\\def\\a{\\noexpand}\\begin{matrix}a&b\\a\\\\c&d\\end{matrix}",
];

const parameterizedBoundaryRenderParityCases = [];
{
  const defs = [
    String.raw`\def\a#1{\show #1}`, String.raw`\def\a#1{#1\show}`, String.raw`\def\a#1{\show}`,
    String.raw`\def\a#1{\nonumber #1}`, String.raw`\def\a#1{#1\nonumber}`,
    String.raw`\def\a#1{\notag #1}`, String.raw`\def\a#1{#1\notag}`,
    String.raw`\def\a#1{\expandafter #1}`, String.raw`\def\a#1{#1\expandafter}`,
    String.raw`\def\a#1{\noexpand #1}`, String.raw`\def\a#1{#1\noexpand}`,
  ];
  const calls = [String.raw`\a x`, String.raw`\a{x}`, String.raw`\a x y`];
  const wrappers = [
    (c) => String.raw`\hphantom{` + c + String.raw`} y`,
    (c) => String.raw`\hphantom{` + c + String.raw`} y z`,
    (c) => String.raw`\hphantom{` + c + String.raw`}`,
    (c) => String.raw`\phantom{` + c + String.raw`} y`,
    (c) => String.raw`\vphantom{` + c + String.raw`} y`,
    (c) => String.raw`\smash{` + c + String.raw`} y`,
    (c) => String.raw`\hat{` + c + String.raw`} y`,
    (c) => String.raw`\text{` + c + String.raw`} y`,
    (c) => String.raw`\textbf{` + c + String.raw`} y`,
    (c) => String.raw`\text{a ` + c + String.raw` b} y`,
    (c) => String.raw`\textbf{a ` + c + String.raw` b} y`,
    (c) => String.raw`\text{a ` + c + String.raw` b}`,
    (c) => String.raw`\text{` + c + String.raw` b} y`,
    (c) => String.raw`\text{a ` + c + String.raw`} y`,
  ];
  for (const def of defs) {
    for (const call of calls) {
      for (const wrap of wrappers) parameterizedBoundaryRenderParityCases.push(def + wrap(call));
    }
  }
  const nested = [
    [String.raw`\def\b#1{#1\show}\def\a#1{\b{#1}}`, String.raw`\a x`],
    [String.raw`\def\b#1{#1\show}\def\a#1{\b #1}`, String.raw`\a x`],
    [String.raw`\def\b{\show}\def\a#1{\b #1}`, String.raw`\a x`],
    [String.raw`\def\a#1#2{#1#2\show}`, String.raw`\a x y`],
    [String.raw`\def\a#1#2{#2#1\show}`, String.raw`\a x y`],
    [String.raw`\def\a#1#2{#1\show #2}`, String.raw`\a x y`],
    [String.raw`\def\a#1#2{#1#2\show}`, String.raw`\a{x}{y}`],
  ];
  for (const [def, call] of nested) {
    for (const wrap of wrappers) parameterizedBoundaryRenderParityCases.push(def + wrap(call));
  }
}

const parameterizedBoundaryErrorParityCases = [
  String.raw`\def\a#1{\show #1}\hphantom{\a} y`,
  String.raw`\def\a#1{#1\show}\hphantom{\a} y`,
  String.raw`\def\a#1{\show #1}\hat{\a} y`,
  String.raw`\def\a#1#2{#1#2\show}\hphantom{\a x} y`,
  String.raw`\def\a#1{\show #1}\text{\a} y`,
  String.raw`\def\b#1{#1\show}\def\a#1{\b{#1}}\hphantom{\a{x}{y}} y`,
  String.raw`\def\a#1{\show #1}\textbf{\a} y`,
  String.raw`\def\a#1{#1\show}{\a x} y`,
  String.raw`\def\a#1{#1\show}{\a{x}} y`,
  String.raw`\def\a#1{\show}{\a x} y`,
  String.raw`\def\a#1{\show}{\a{x}} y`,
  String.raw`\def\b#1{#1\show}\def\a#1{\b{#1}}{\a x} y`,
  String.raw`\def\b#1{#1\show}\def\a#1{\b #1}{\a x} y`,
  String.raw`\def\a#1#2{#1#2\show}{\a x y} y`,
  String.raw`\def\a#1#2{#2#1\show}{\a x y} y`,
  String.raw`\def\a#1#2{#1#2\show}{\a{x}{y}} y`,
];

const textSpaceBoundaryParityCases = [];
{
  const defs = [
    String.raw`\def\a#1{\show #1}`, String.raw`\def\a#1{#1\show}`, String.raw`\def\a#1{\show}`,
    String.raw`\def\a#1{#1\nonumber}`, String.raw`\def\a#1{\nonumber #1}`,
    String.raw`\def\a#1{#1\notag}`, String.raw`\def\a#1{\notag #1}`,
    String.raw`\def\a#1{#1\expandafter}`, String.raw`\def\a#1{\expandafter #1}`,
    String.raw`\def\a#1{#1\noexpand}`, String.raw`\def\a#1{\noexpand #1}`,
  ];
  const calls = [String.raw`\a x`, String.raw`\a{x}`, String.raw`\a x y`];
  const wrappers = [
    (c) => String.raw`\text{a ` + c + String.raw` b} y`,
    (c) => String.raw`\text{` + c + String.raw` b} y`,
    (c) => String.raw`\text{a ` + c + String.raw`} y`,
    (c) => String.raw`\text{a` + c + String.raw` b} y`,
    (c) => String.raw`\textbf{a ` + c + String.raw` b} y`,
    (c) => String.raw`\textbf{a` + c + String.raw`b} y`,
    (c) => String.raw`\textit{x ` + c + String.raw` y} z`,
    (c) => String.raw`\texttt{x ` + c + String.raw` y} z`,
    (c) => String.raw`\text{ \textbf{a ` + c + String.raw` b}} y`,
    (c) => String.raw`\text{a \textcolor{red}{` + c + String.raw`} b} y`,
    (c) => String.raw`\text{a \fbox{` + c + String.raw`} b} y`,
    (c) => String.raw`\text{a  ` + c + String.raw`  b} y`,
    (c) => String.raw`\text{a \ ` + c + String.raw` b} y`,
    (c) => String.raw`\text{a~` + c + String.raw`b} y`,
    (c) => String.raw`\text{a $x$ ` + c + String.raw` b} y`,
    (c) => String.raw`\text{a \relax ` + c + String.raw` b} y`,
    (c) => String.raw`\textcolor{red}{x ` + c + String.raw` y} z`,
    (c) => String.raw`\fbox{x ` + c + String.raw` y} z`,
    (c) => String.raw`\text{a {} ` + c + String.raw` b} y`,
  ];
  for (const def of defs) {
    for (const call of calls) {
      for (const wrap of wrappers) textSpaceBoundaryParityCases.push(def + wrap(call));
    }
  }
}

const textSpaceBoundaryErrorParityCases = [
  String.raw`\def\a#1{\show #1}\text{a \a} y`,
  String.raw`\def\a#1{#1\show}\text{a \a} y`,
  String.raw`\def\a#1{\show}\textbf{a\ab} y`,
  String.raw`\def\a#1{#1\show}\text{a {\a x} b} y`,
  String.raw`\def\a#1{#1\show}\text{a {\a{x}} b} y`,
  String.raw`\def\a#1{\show}\text{a {\a x} b} y`,
  String.raw`\def\a#1{\show}\text{a {\a{x}} b} y`,
  String.raw`\def\a#1{#1\show}\text{a \a{x}{y} b} y`,
  String.raw`\def\a#1{#1\show}\text{\a{x}{y} b} y`,
  String.raw`\def\a#1{#1\show}\text{a \a{x}{y}} y`,
];

const rawUrlExpansionParityCases = [
  String.raw`\url{a\show}`, String.raw`\url{a\show}b`, String.raw`\url{a\show} y`,
  String.raw`\url{a\expandafter} y`, String.raw`\url{a\noexpand} y`,
  String.raw`\url{a\nonumber} y`, String.raw`\url{a\notag} y`,
  String.raw`\url{a\dots b}`, String.raw`\url{a\ldots b}`, String.raw`\url{a\cdots b}`,
  String.raw`\url{a\alpha b}`, String.raw`\url{a\frac12 b}`, String.raw`\url{a\sqrt{x} b}`,
  String.raw`\url{a\varGamma b}`, String.raw`\url{a\relax b}`, String.raw`\url{a\TeX b}`,
  String.raw`\url{a\LaTeX b}`, String.raw`\url{a\KaTeX b}`, String.raw`\url{a\red{x} b}`,
  String.raw`\url{a\unknown b}`, String.raw`\url{a\noexpand\alpha b}`,
  String.raw`\url{a\expandafter\alpha b}`, String.raw`\url{a\show b}`,
  String.raw`\url{a\show{x} b}`, String.raw`\url{a\show{x}} b`,
  String.raw`\url{a\nonumber b}`, String.raw`\url{a\def b}`, String.raw`\url{a\gdef b}`,
  String.raw`\url{a\char65 b}`, String.raw`\url{a\@firstoftwo{x}{y} b}`,
  String.raw`\url{a\@ifnextchar x{y}{z} b}`, String.raw`\url{a%20b}`,
  String.raw`\url{a~b}`, String.raw`\url{a\%20b}`, String.raw`\url{a\#b}`,
  String.raw`\url{a b}`, String.raw`\url{a  b}`, String.raw`\url{a{b}c}`,
  String.raw`\url{\show}`, String.raw`\url{\show x} y`, String.raw`\url{a\show b} c`,
  String.raw`\url{a\show b}`, String.raw`\url{a\show}{b}`, String.raw`\url\show x`,
  String.raw`\url\show`, String.raw`\url\expandafter x`, String.raw`\url\noexpand x`,
  String.raw`\url{\url{a}}`, String.raw`\url{a\verb|x| b}`,
  String.raw`\url{a\htmlClass{c}{d} b}`, String.raw`\url{a\href{x}{y} b}`,
  String.raw`\url{a\left(x\right) b}`, String.raw`\url{a\(x\) b}`,
  String.raw`\href{a\dots b}{x}`, String.raw`\href{a\nonumber b}{x}`,
  String.raw`\href{a\expandafter}{b}`, String.raw`\href{a\noexpand}{b}`,
  String.raw`\href{a%20b}{x}`, String.raw`\hat{\url{a\show}} y`,
  String.raw`\text{\url{a\show}} y`, String.raw`\href{x}{\url{a\show}} y`,
  String.raw`\textbf{\url{a\show}} y`, String.raw`\text{a \url{a\show} b} y`,
  String.raw`\text{a \url{a\expandafter} b} y`, String.raw`\text{a \url{a\noexpand} b} y`,
];

const rawUrlErrorParityCases = [
  String.raw`\url{a`, String.raw`\url{a\show`, String.raw`\href{a\show}{b}`,
  String.raw`\href{a\show} b`, String.raw`{\url{a\show}} b`,
  String.raw`\frac{\url{a\show}}{2} y`, String.raw`\sqrt{\url{a\show}} y`,
  String.raw`\text{\url{a%20b}} y`,
];

const spacingCommandErrorParityCases = [
  ["\\@hspace", false],
  ["\\@hspace{1pt", false],
  ["\\@hspace{ }", false],
  ["\\@hspace{1zz}", false],
  ["\\@hspace{1}", false],
  ["\\@hspace*{1em}", false],
  ["\\@hspace 1pt", false],
  ["\\@hspacer", false],
  ["\\@hspacer{1pt", false],
  ["\\@hspacer{ }", false],
  ["\\@hspacer{1zz}", false],
  ["\\@hspacer{1}", false],
  ["\\@hspacer*{1em}", false],
  ["\\@hspacer 1em", false],
  ["\\text{\\@hspace{1pt}", false],
  ["\\text{\\@hspace{1zz}}", false],
  ["\\text{\\@hspacer{1pt}", false],
  ["\\text{\\@hspacer{1zz}}", false],
  ["\\@hspace", true],
  ["\\@hspace{1pt", true],
  ["\\@hspace{ }", true],
  ["\\@hspace{1zz}", true],
  ["\\@hspace*{1em}", true],
  ["\\@hspacer", true],
  ["\\@hspacer{1zz}", true],
  ["\\@hspacer*{1em}", true],
];

const tagInternalErrorParityCases = [
  ["\\tag@literal{x}", false],
  ["\\tag@paren{x}", false],
  ["\\tag@literal", false],
  ["\\tag@paren", false],
  ["\\tag@literal{}", false],
  ["\\tag@paren{}", false],
  ["\\tag@literal", true],
  ["\\tag@paren", true],
  ["\\tag@literal{x}\\tag@literal{y}", true],
  ["\\tag@literal{x}\\tag{y}", true],
  ["\\tag@paren{x}\\tag@literal{y}", true],
  ["\\tag@literal{\\unknown}", true],
  ["\\tag@literal{\\alpha}", true],
  ["\\tag@paren{\\alpha}", true],
  ["\\begin{align}a&=b\\tag@literal{x}\\end{align}", false],
  ["\\begin{align}a&=b\\tag@paren{x}\\end{align}", false],
  ["x\\tag", true],
  ["x\\tag{", true],
  ["x\\tag{1", true],
  ["x\\tag^2", true],
  ["x\\tag*{\\unknown}", true],
];

const tableArgumentErrorParityCases = [
  ["\\begin{subarray} x\\end{subarray}", false],
  ["\\begin{subarray}\\end{subarray}", false],
  ["\\begin{subarray} r a\\end{subarray}", false],
  ["\\begin{cases}a&b&c", false],
];

const compatibilitySlice21ErrorParityCases = [
  ["\\dddot", false], ["\\dddot{", false], ["\\dddot{x", false], ["\\dddot", true],
  ["\\phantom", false], ["\\phantom{", false], ["\\phantom{x", false],
  ["\\vphantom", false], ["\\hphantom", false], ["\\pmod", false], ["\\pod", false],
  ["\\mod", false], ["\\pmod{", false], ["\\pod{a b", false], ["\\mod{a", false],
  ["\\pmod", true], ["\\pod", true], ["\\mod", true], ["\\oiint_", false],
  ["\\oiiint^", false], ["∫^", true], ["\\text{\\ordinarycolon", false],
  ["\\text{\\ordinarycolon}}", false], ["\\text{\\Vert}", false],
  ["\\text{\\vert}", false], ["\\begin{gathered}a&", false],
  ["\\begin{gathered}a&b", false], ["\\begin{gathered}a\\\\", false],
  ["\\begin{alignedat}{2}a&", false], ["\\begin{alignedat}", false],
  ["\\not{\\unknown}", false], ["\\dddot{\\unknown}", false],
  ["\\phantom{\\unknown}", false],
];

const textModeErrorParityCases = [
  [String.raw`\text`, false],
  [String.raw`\text\rule{1pt}{2pt}`, false],
  [String.raw`\text\phantom{x}`, false],
  [String.raw`\text\textbf x`, false],
  [String.raw`\text{a\rule}`, false],
  [String.raw`\text{a\rule{1pt}}`, false],
  [String.raw`\text{a\phantom}`, false],
  [String.raw`\text{a\phantom{x`, false],
  [String.raw`\text{\smash[t}{x}}`, false],
  [String.raw`\text{\smash[x`, false],
  [String.raw`\text{\mathllap}`, false],
  [String.raw`\text{\pmb}`, false],
  [String.raw`\text{\pmb x^2}`, false],
  [String.raw`\text{\tiny x^2}`, false],
  [String.raw`\text{\rule{1zz}{2pt}}`, false],
  [String.raw`\text{\rule{1pt}}`, false],
  [String.raw`\text{\rule{`, false],
  [String.raw`\text{\phantom{`, false],
  [String.raw`\text{\textcolor}`, false],
  [String.raw`\text{\color}`, false],
  [String.raw`\text{\textcolor!x}`, false],
  [String.raw`\smash[t`, false],
  [String.raw`\smash[t]{x`, false],
  [String.raw`\text{\smash[t}{x}}`, false],
  [String.raw`\text{\smash[t`, false],
  [String.raw`\hspace{}`, false],
  [String.raw`\hspace*{}`, false],
  [String.raw`\kern{ }`, false],
  [String.raw`\kern{\t}`, false],
  [String.raw`\rule[]{1pt}{2pt}`, false],
  [String.raw`\rule[ ]{1pt}{2pt}`, false],
  [String.raw`\rule{ }{ }`, false],
  [String.raw`\raisebox{ }{x}`, false],
  [String.raw`\text{\hspace{}}`, false],
  [String.raw`\text{\kern{ }}`, false],
  [String.raw`\text{\raisebox{ }{x}}`, false],
  [String.raw`\text{\rule[ ]{1pt}{2pt}}`, false],
  [String.raw`\textcolor!x`, false],
  [String.raw`\color!x`, false],
  [String.raw`\textcolor \alpha{x}`, false],
  [String.raw`\text{\textcolor!x}`, false],
  [String.raw`\textcolor#ff0000{x}`, false],
  [String.raw`\text{\'}`, false],
  [String.raw`\text{\'\relax}`, false],
  [String.raw`\text{\'\'x}`, false],
  [String.raw`\text{\u}`, false],
  [String.raw`\text{\'\rule{1pt}{2pt}}`, false],
  [String.raw`\text{\tiny x`, false],
  [String.raw`\text{\displaystyle`, false],
  [String.raw`\text{\color r{x}`, false],
  [String.raw`\text \~`, false],
];

const arrayRuleParityCases = [
  "\\begin{array}{cc}a&b\\end{array}",
  "\\begin{array}{cc}\\hline a&b\\end{array}",
  "\\begin{array}{cc}\\hdashline a&b\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hline\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hdashline\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hline c&d\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hdashline c&d\\end{array}",
  "\\begin{array}{cc}\\hline a&b\\\\\\hline c&d\\end{array}",
  "\\begin{array}{cc}\\hline\\hline a&b\\end{array}",
  "\\begin{array}{cc}\\hline\\hdashline a&b\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hline\\hline c&d\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hdashline\\hline c&d\\end{array}",
  "\\begin{array}{cc}a&b\\\\\\hline c&d\\\\\\hline\\end{array}",
  "\\begin{array}{cc}\\hline a&b\\\\\\hline c&d\\\\\\hline\\end{array}",
  "\\begin{array}{cc}\\end{array}",
  "\\begin{array}{cc}\\hline\\end{array}",
  "\\begin{array}{c|c}a&b\\end{array}",
  "\\begin{array}{c||c}a&b\\end{array}",
  "\\begin{array}{c:c}a&b\\end{array}",
  "\\begin{array}{|c|}a\\end{array}",
  "\\begin{array}{|c}a\\end{array}",
  "\\begin{array}{c|}a\\end{array}",
  "\\begin{array}{||c||}a\\end{array}",
  "\\begin{array}{|c|c|}a&b\\end{array}",
  "\\begin{array}{||c|c||}a&b\\end{array}",
  "\\begin{array}{|c|c|c|}a&b&c\\end{array}",
  "\\begin{array}{|c|}\\hline a\\end{array}",
  "\\begin{array}{|c|}\\hline a\\\\\\hline\\end{array}",
  "\\begin{array}{|c|c|}\\hline a&b\\end{array}",
  "\\begin{array}{|c|c|}a&b\\\\\\hline\\end{array}",
  "\\begin{array}{|c|c|}\\hline a&b\\\\\\hline c&d\\\\\\hline\\end{array}",
  "\\begin{array}{c|c}a&b\\\\\\hline c&d\\end{array}",
  "\\begin{array}{c|c}a&b\\\\\\hline c&d\\\\\\hline\\end{array}",
  "\\begin{array}{|c|c}\\hline a&b\\end{array}",
  "\\begin{array}{c|c|}\\hline a&b\\end{array}",
  "\\begin{darray}{|c|}\\hline a\\end{darray}",
  "\\begin{darray}{c|c}\\hline a&b\\\\\\hline c&d\\end{darray}",
  "\\begin{array}{cc}a&b\\\\[2pt]\\hline c&d\\end{array}",
  "\\begin{array}{|cc|}\\hline a&b\\\\\\hline\\end{array}",
  "\\begin{matrix}a&b\\\\\\hline c&d\\end{matrix}",
  "\\begin{matrix}\\hline a&b\\end{matrix}",
  "\\begin{matrix}a&b\\\\\\hline\\end{matrix}",
  "\\begin{pmatrix}a&b\\\\\\hline c&d\\end{pmatrix}",
  "\\begin{pmatrix}\\hline a&b\\end{pmatrix}",
  "\\begin{pmatrix}a&b\\\\\\hline\\end{pmatrix}",
  "\\begin{smallmatrix}a&b\\\\\\hline c&d\\end{smallmatrix}",
  "\\begin{smallmatrix}\\hline a&b\\end{smallmatrix}",
  "\\begin{smallmatrix}a&b\\\\\\hline\\end{smallmatrix}",
  "\\begin{aligned}a&b\\\\\\hline c&d\\end{aligned}",
  "\\begin{aligned}\\hline a&b\\end{aligned}",
  "\\begin{aligned}a&b\\\\\\hline\\end{aligned}",
  "\\begin{gathered}a&b\\\\\\hline c&d\\end{gathered}",
  "\\begin{gathered}\\hline a&b\\end{gathered}",
  "\\begin{gathered}a&b\\\\\\hline\\end{gathered}",
  "\\begin{cases}a&b\\\\\\hline c&d\\end{cases}",
  "\\begin{cases}\\hline a&b\\end{cases}",
  "\\begin{cases}a&b\\\\\\hline\\end{cases}",
];

const textExpandedSpaceParityCases = [
  "\\def\\a{x}\\text{pre \\a \\kern1em post} y",
  "\\def\\a{x}\\text{pre \\a \\kern 1em post} y",
  "\\def\\a{x}\\textbf{pre \\a \\kern 1em post} y",
  "\\def\\a{x}\\text{pre \\a \\kern 1em post} y",
  "\\def\\a{x}\\text{pre \\a \\kern  1em post} y",
  "\\def\\a{x}\\textbf{pre \\a \\kern  1em post} y",
  "\\def\\a{x}\\text{pre \\a \\kern1em  post} y",
  "\\def\\a{x}\\text{pre \\a \\kern 1em  post} y",
  "\\def\\a{x}\\textbf{pre \\a \\kern 1em  post} y",
  "\\def\\a{x}\\text{pre \\a \\kern{1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\kern {1em} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\kern {1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern 3mu post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mkern 3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern 3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern  3mu post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mkern  3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern3mu  post} y",
  "\\def\\a{x}\\text{pre \\a \\mkern 3mu  post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mkern 3mu  post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip1em post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip 1em post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hskip 1em post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip 1em post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip  1em post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hskip  1em post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip1em  post} y",
  "\\def\\a{x}\\text{pre \\a \\hskip 1em  post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hskip 1em  post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip 3mu post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mskip 3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip 3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip  3mu post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mskip  3mu post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip3mu  post} y",
  "\\def\\a{x}\\text{pre \\a \\mskip 3mu  post} y",
  "\\def\\a{x}\\textbf{pre \\a \\mskip 3mu  post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace{1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace {1em} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hspace {1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace {1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace  {1em} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hspace  {1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace{ 1em } post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace { 1em } post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hspace { 1em } post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace*{1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace* {1em} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hspace* {1em} post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace* {1em } post} y",
  "\\def\\a{x}\\text{pre \\a \\hspace*  {1em } post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hspace*  {1em } post} y",
  "\\def\\a{x}\\text{pre \\a \\rule{1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule {1em}{2pt} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\rule {1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule {1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule  {1em}{2pt} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\rule  {1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule{ 1em }{ 2pt } post} y",
  "\\def\\a{x}\\text{pre \\a \\rule { 1em }{ 2pt } post} y",
  "\\def\\a{x}\\textbf{pre \\a \\rule { 1em }{ 2pt } post} y",
  "\\def\\a{x}\\text{pre \\a \\rule [1pt]{1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule  [1pt]{1em}{2pt} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\rule  [1pt]{1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule[ 1pt ]{1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\rule [ 1pt ]{1em}{2pt} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\rule [ 1pt ]{1em}{2pt} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox{1pt}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox {1pt}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\raisebox {1pt}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox {1pt}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox  {1pt}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\raisebox  {1pt}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox{ 1pt }{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\raisebox { 1pt }{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\raisebox { 1pt }{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcolor{red}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcolor {red}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textcolor {red}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcolor {red}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcolor  {red}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textcolor  {red}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\colorbox{yellow}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\colorbox {yellow}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\colorbox {yellow}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\colorbox {yellow}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\colorbox  {yellow}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\colorbox  {yellow}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fcolorbox{red}{blue}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fcolorbox {red}{blue}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\fcolorbox {red}{blue}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fcolorbox {red}{blue}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fcolorbox  {red}{blue}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\fcolorbox  {red}{blue}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fbox{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fbox {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\fbox {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fbox {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\fbox  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\fbox  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\boxed{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\boxed {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\boxed {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\boxed {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\boxed  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\boxed  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\phantom{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\phantom {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\phantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\phantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\phantom  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\phantom  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\vphantom{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\vphantom {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\vphantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\vphantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\vphantom  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\vphantom  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\hphantom{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\hphantom {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hphantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\hphantom {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\hphantom  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\hphantom  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\smash {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\smash  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash[t]{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\smash [t]{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\smash [t]{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textbf{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textbf {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textbf {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textbf {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textbf  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textbf  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textit{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textit {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textit {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textit {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textit  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textit  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\texttt{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\texttt {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\texttt {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\texttt {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\texttt  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\texttt  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textrm{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textrm {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textrm {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textrm {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textrm  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textrm  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\text{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\text {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\text {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\text {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\text  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\text  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\underline{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\underline {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\underline {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\underline {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\underline  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\underline  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\sout{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\sout {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\sout {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\sout {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\sout  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\sout  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcircled{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcircled {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textcircled {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcircled {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\textcircled  {q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\textcircled  {q} post} y",
  "\\def\\a{x}\\text{pre \\a \\href{http://x}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\href {http://x}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\href {http://x}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\href {http://x}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\href  {http://x}{q} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\href  {http://x}{q} post} y",
  "\\def\\a{x}\\text{pre \\a \\url{http://x} post} y",
  "\\def\\a{x}\\text{pre \\a \\url {http://x} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\url {http://x} post} y",
  "\\def\\a{x}\\text{pre \\a \\url {http://x} post} y",
  "\\def\\a{x}\\text{pre \\a \\url  {http://x} post} y",
  "\\def\\a{x}\\textbf{pre \\a \\url  {http://x} post} y",
  "\\def\\a{x}\\text{pre \\a \\color{red}q post} y",
  "\\def\\a{x}\\text{pre \\a \\color {red}q post} y",
  "\\def\\a{x}\\textbf{pre \\a \\color {red}q post} y",
  "\\def\\a{x}\\text{pre \\a \\color {red}q post} y",
  "\\def\\a{x}\\text{pre \\a \\color  {red}q post} y",
  "\\def\\a{x}\\textbf{pre \\a \\color  {red}q post} y",
];

const ruleBoundaryRenderParityCases = [
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule 1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule 1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{0pt}{0pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{}{} r} y",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule 1em 2pt r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule1em 2pt r",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{}{} r} y",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule 1em 2pt r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule1em 2pt r",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{}{} r} y",
  "\\def\\a#1{#1\\show}q \\a \\rule[ 1pt ]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule[+1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule[-1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule[0pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule[1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule[1pt]{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{ 1em }{ 2pt } r",
  "\\def\\a#1{#1\\show}q \\a \\rule{0pt}{0pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{1pt}{2pt} r",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\text{q \\rule 1em 2pt r} y",
  "\\text{q \\rule1em 2pt r} y",
  "\\text{q \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\text{q \\rule[+1pt]{1em}{2pt} r} y",
  "\\text{q \\rule[-1pt]{1em}{2pt} r} y",
  "\\text{q \\rule[0pt]{1em}{2pt} r} y",
  "\\text{q \\rule[1pt]1em 2pt r} y",
  "\\text{q \\rule[1pt]{1em}{2pt} r} y",
  "\\text{q \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\expandafter 1em 2pt r} y",
  "\\text{q \\rule\\expandafter1em 2pt r} y",
  "\\text{q \\rule\\noexpand 1em 2pt r} y",
  "\\text{q \\rule\\noexpand1em 2pt r} y",
  "\\text{q \\rule\\show[ 1pt ]{1em}{2pt} r} y",
  "\\text{q \\rule\\show[+1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\show[-1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\show[0pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\show[1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\show[1pt]{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\show{ 1em }{ 2pt } r} y",
  "\\text{q \\rule\\show{0pt}{0pt} r} y",
  "\\text{q \\rule\\show{1em}{2pt} r} y",
  "\\text{q \\rule\\show{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\show{1pt}{2pt} r} y",
  "\\text{q \\rule{ 1em }{ 2pt } r} y",
  "\\text{q \\rule{0pt}{0pt} r} y",
  "\\text{q \\rule{1em}{2pt} r} y",
  "\\text{q \\rule{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule{1em}{} r} y",
  "\\text{q \\rule{1pt}{2pt} r} y",
  "\\text{q \\rule{}{2pt} r} y",
  "\\text{q \\rule{}{} r} y",
  "q \\rule\\expandafter 1em 2pt r",
  "q \\rule\\expandafter1em 2pt r",
  "q \\rule\\noexpand 1em 2pt r",
  "q \\rule\\noexpand1em 2pt r",
  "q \\rule\\show[ 1pt ]{1em}{2pt} r",
  "q \\rule\\show[+1pt]{1em}{2pt} r",
  "q \\rule\\show[-1pt]{1em}{2pt} r",
  "q \\rule\\show[0pt]{1em}{2pt} r",
  "q \\rule\\show[1pt]{1em}{2pt} r",
  "q \\rule\\show[1pt]{1em}{2pt}{3pt} r",
  "q \\rule\\show{ 1em }{ 2pt } r",
  "q \\rule\\show{0pt}{0pt} r",
  "q \\rule\\show{1em}{2pt} r",
  "q \\rule\\show{1em}{2pt}{3pt} r",
  "q \\rule\\show{1pt}{2pt} r",
];

const ruleBoundaryErrorParityCases = [
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{0pt}{0pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{1em} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{1em}{} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{1pt}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{q \\a x \\rule{}{} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{0pt}{0pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{1em} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{1em}{} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{1pt}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{q \\a x \\rule{}{} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule 1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{1em} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{1em}{} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{}{2pt} r} y",
  "\\def\\a#1#2{#1#2\\show}\\text{q \\a x \\rule{}{} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{1em} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a \\rule{}{} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\expandafter}\\text{q \\a{x} \\rule{1em} r} y",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[ 1pt ]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[+1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[-1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[0pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[1pt]1em 2pt r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[1pt]{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule[]{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{ 1em }{ 2pt } r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{0pt}{0pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{1em} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{1em}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{1em}{} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{1pt}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{}{2pt} r",
  "\\def\\a#1{#1\\expandafter}q \\a \\rule{}{} r",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{1em} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a \\rule{}{} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\noexpand}\\text{q \\a{x} \\rule{1em} r} y",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[ 1pt ]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[+1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[-1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[0pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[1pt]1em 2pt r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[1pt]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[1pt]{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule[]{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{ 1em }{ 2pt } r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{0pt}{0pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{1em} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{1em}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{1em}{2pt}{3pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{1em}{} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{1pt}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{}{2pt} r",
  "\\def\\a#1{#1\\noexpand}q \\a \\rule{}{} r",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{1em} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a \\rule{}{} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule[]{1em}{2pt} r} y",
  "\\def\\a#1{#1\\show}\\text{q \\a{x} \\rule{1em} r} y",
  "\\def\\a#1{#1\\show}q \\a \\rule 1em 2pt r",
  "\\def\\a#1{#1\\show}q \\a \\rule r",
  "\\def\\a#1{#1\\show}q \\a \\rule1em 2pt r",
  "\\def\\a#1{#1\\show}q \\a \\rule[1pt]1em 2pt r",
  "\\def\\a#1{#1\\show}q \\a \\rule[]{1em}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{1em} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{1em}{} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{}{2pt} r",
  "\\def\\a#1{#1\\show}q \\a \\rule{}{} r",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[ 1pt ]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[+1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[-1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[0pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{ 1em }{ 2pt } r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{0pt}{0pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{2pt}{3pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1pt}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule 1em 2pt r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule1em 2pt r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[1pt]1em 2pt r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule[]{1em}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{1em}{} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{2pt} r} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{q \\a \\rule{}{} r} y",
  "\\text{q \\rule r} y",
  "\\text{q \\rule[]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter r} y",
  "\\text{q \\rule\\expandafter[ 1pt ]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter[+1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter[-1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter[0pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter[1pt]1em 2pt r} y",
  "\\text{q \\rule\\expandafter[1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter[1pt]{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\expandafter[]{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter{ 1em }{ 2pt } r} y",
  "\\text{q \\rule\\expandafter{0pt}{0pt} r} y",
  "\\text{q \\rule\\expandafter{1em} r} y",
  "\\text{q \\rule\\expandafter{1em}{2pt} r} y",
  "\\text{q \\rule\\expandafter{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\expandafter{1em}{} r} y",
  "\\text{q \\rule\\expandafter{1pt}{2pt} r} y",
  "\\text{q \\rule\\expandafter{}{2pt} r} y",
  "\\text{q \\rule\\expandafter{}{} r} y",
  "\\text{q \\rule\\noexpand r} y",
  "\\text{q \\rule\\noexpand[ 1pt ]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand[+1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand[-1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand[0pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand[1pt]1em 2pt r} y",
  "\\text{q \\rule\\noexpand[1pt]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand[1pt]{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\noexpand[]{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand{ 1em }{ 2pt } r} y",
  "\\text{q \\rule\\noexpand{0pt}{0pt} r} y",
  "\\text{q \\rule\\noexpand{1em} r} y",
  "\\text{q \\rule\\noexpand{1em}{2pt} r} y",
  "\\text{q \\rule\\noexpand{1em}{2pt}{3pt} r} y",
  "\\text{q \\rule\\noexpand{1em}{} r} y",
  "\\text{q \\rule\\noexpand{1pt}{2pt} r} y",
  "\\text{q \\rule\\noexpand{}{2pt} r} y",
  "\\text{q \\rule\\noexpand{}{} r} y",
  "\\text{q \\rule\\show 1em 2pt r} y",
  "\\text{q \\rule\\show r} y",
  "\\text{q \\rule\\show1em 2pt r} y",
  "\\text{q \\rule\\show[1pt]1em 2pt r} y",
  "\\text{q \\rule\\show[]{1em}{2pt} r} y",
  "\\text{q \\rule\\show{1em} r} y",
  "\\text{q \\rule\\show{1em}{} r} y",
  "\\text{q \\rule\\show{}{2pt} r} y",
  "\\text{q \\rule\\show{}{} r} y",
  "\\text{q \\rule{1em} r} y",
  "q \\rule\\expandafter r",
  "q \\rule\\expandafter[ 1pt ]{1em}{2pt} r",
  "q \\rule\\expandafter[+1pt]{1em}{2pt} r",
  "q \\rule\\expandafter[-1pt]{1em}{2pt} r",
  "q \\rule\\expandafter[0pt]{1em}{2pt} r",
  "q \\rule\\expandafter[1pt]1em 2pt r",
  "q \\rule\\expandafter[1pt]{1em}{2pt} r",
  "q \\rule\\expandafter[1pt]{1em}{2pt}{3pt} r",
  "q \\rule\\expandafter[]{1em}{2pt} r",
  "q \\rule\\expandafter{ 1em }{ 2pt } r",
  "q \\rule\\expandafter{0pt}{0pt} r",
  "q \\rule\\expandafter{1em} r",
  "q \\rule\\expandafter{1em}{2pt} r",
  "q \\rule\\expandafter{1em}{2pt}{3pt} r",
  "q \\rule\\expandafter{1em}{} r",
  "q \\rule\\expandafter{1pt}{2pt} r",
  "q \\rule\\expandafter{}{2pt} r",
  "q \\rule\\expandafter{}{} r",
  "q \\rule\\noexpand r",
  "q \\rule\\noexpand[ 1pt ]{1em}{2pt} r",
  "q \\rule\\noexpand[+1pt]{1em}{2pt} r",
  "q \\rule\\noexpand[-1pt]{1em}{2pt} r",
  "q \\rule\\noexpand[0pt]{1em}{2pt} r",
  "q \\rule\\noexpand[1pt]1em 2pt r",
  "q \\rule\\noexpand[1pt]{1em}{2pt} r",
  "q \\rule\\noexpand[1pt]{1em}{2pt}{3pt} r",
  "q \\rule\\noexpand[]{1em}{2pt} r",
  "q \\rule\\noexpand{ 1em }{ 2pt } r",
  "q \\rule\\noexpand{0pt}{0pt} r",
  "q \\rule\\noexpand{1em} r",
  "q \\rule\\noexpand{1em}{2pt} r",
  "q \\rule\\noexpand{1em}{2pt}{3pt} r",
  "q \\rule\\noexpand{1em}{} r",
  "q \\rule\\noexpand{1pt}{2pt} r",
  "q \\rule\\noexpand{}{2pt} r",
  "q \\rule\\noexpand{}{} r",
  "q \\rule\\show 1em 2pt r",
  "q \\rule\\show r",
  "q \\rule\\show1em 2pt r",
  "q \\rule\\show[1pt]1em 2pt r",
  "q \\rule\\show[]{1em}{2pt} r",
  "q \\rule\\show{1em} r",
  "q \\rule\\show{1em}{} r",
  "q \\rule\\show{}{2pt} r",
  "q \\rule\\show{}{} r",
];

const argumentBoundaryPrimitiveRenderParityCases = [
  "\\def\\a#1{#1\\show}\\text{a \\a \\fbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\fbox{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\fbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\fbox{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\fbox{a b} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\fbox{a b} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\fbox{a b} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\fbox{a b} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\fbox{} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\fbox{} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\fbox{} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\fbox{} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textbf{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textbf{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textbf{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textbf{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textit{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textit{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textit{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textit{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\texttt{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\texttt{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\texttt{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\texttt{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textrm{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textrm{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textrm{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textrm{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textsf{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textsf{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textsf{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textsf{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textnormal{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textnormal{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textnormal{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textnormal{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textup{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\textup{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\textup{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textup{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\emph{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\emph{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\emph{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\emph{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\hbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\hbox{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\hbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\hbox{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\reflectbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\reflectbox{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\reflectbox{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\reflectbox{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\phantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\phantom{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\phantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\phantom{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\vphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\vphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\vphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\vphantom{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\hphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\hphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\hphantom{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\hphantom{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\smash{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\smash{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\smash{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\smash{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\underline{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\underline{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\underline{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\underline{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\sout{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\sout{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\sout{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\sout{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\href{http://x}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\href{http://x}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\href{http://x}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\url{http://x} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\url{http://x} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\url{http://x} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\url{http://x} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\text{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\text{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\text{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\text{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\text q b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\text q b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\text q b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\text q b}} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\textcircled{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\textcircled{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\fbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\fbox{a b} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\fbox{} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textbf{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textit{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\texttt{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textrm{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textsf{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textnormal{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\textup{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\emph{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\hbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\reflectbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\phantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\vphantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\hphantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\smash{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\underline{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\sout{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\url{http://x} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\text{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\text q b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\fbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\fbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\fbox{a b} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\fbox{a b} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\fbox{} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\fbox{} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textbf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textbf{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textit{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textit{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\texttt{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\texttt{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textrm{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textrm{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textsf{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textsf{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textnormal{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textnormal{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\textup{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\textup{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\emph{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\emph{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\hbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\hbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\reflectbox{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\reflectbox{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\phantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\phantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\vphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\vphantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\hphantom{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\hphantom{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\smash{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\smash{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\underline{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\underline{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\sout{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\sout{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\href{http://x}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\url{http://x} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\url{http://x} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\text{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\text{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\text q b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\text q b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\fbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\fbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\fbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\fbox{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\fbox{a b} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\fbox{a b} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\fbox{a b} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\fbox{a b} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\fbox{} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\fbox{} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\fbox{} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\fbox{} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textbf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textbf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textbf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textbf{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textit{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textit{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textit{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textit{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\texttt{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\texttt{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\texttt{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\texttt{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textrm{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textrm{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textrm{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textrm{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textsf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textsf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textsf{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textsf{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textnormal{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textnormal{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textnormal{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textnormal{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\textup{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\textup{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textup{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textup{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\emph{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\emph{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\emph{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\emph{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\hbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\hbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hbox{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\reflectbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\reflectbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\reflectbox{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\reflectbox{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\phantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\phantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\phantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\phantom{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\vphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\vphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\vphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\vphantom{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\hphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\hphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hphantom{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hphantom{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\smash{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\smash{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\smash{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\smash{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\underline{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\underline{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\underline{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\underline{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\sout{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\sout{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\sout{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\sout{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\href{http://x}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\href{http://x}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\href{http://x}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\url{http://x} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\url{http://x} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\url{http://x} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\url{http://x} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\text{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\text{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\text{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\text{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\text q b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\text q b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\text q b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\text q b}} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{\\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\textbf{a \\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\textbf{\\a x \\textcircled{q} b}} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{\\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\textbf{a \\a x \\textcircled{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\textbf{\\a x \\textcircled{q} b}} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{\\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textcircled{q} b}} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{\\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\textcircled{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\textcircled{q} b}} y",
];

const argumentBoundaryPrimitiveErrorParityCases = [
  "\\def\\a#1{#1\\show}\\text{a \\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\textcircled{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\textcircled{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\href{http://x}{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\raisebox{1pt}{q} b}} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\hspace{1em} b}} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\raisebox{1pt}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\hspace{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\hspace{1em} b}} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\hspace*{1em} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a{x} \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a{x} \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a{x} \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a{x} \\hspace*{1em} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{\\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\textbf{a \\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\textbf{\\a x \\raisebox{1pt}{q} b}} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{\\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\textbf{a \\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\textbf{\\a x \\hspace{1em} b}} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{\\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\textbf{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\expandafter}\\text{a \\textbf{\\a x \\hspace*{1em} b}} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{\\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\textbf{a \\a x \\raisebox{1pt}{q} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\textbf{\\a x \\raisebox{1pt}{q} b}} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{\\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\textbf{a \\a x \\hspace{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\textbf{\\a x \\hspace{1em} b}} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{\\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\textbf{a \\a x \\hspace*{1em} b} y",
  "\\def\\a#1#2{#1#2\\noexpand}\\text{a \\textbf{\\a x \\hspace*{1em} b}} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{\\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\raisebox{1pt}{q} b}} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{\\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hspace{1em} b}} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\expandafter}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{\\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\raisebox{1pt}{q} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\raisebox{1pt}{q} b}} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{\\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hspace{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hspace{1em} b}} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{\\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\hspace*{1em} b} y",
  "\\def\\b#1{#1\\noexpand}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\hspace*{1em} b}} y",
];

const trustBoundaryRenderParityCases = [
  "\\def\\a#1{#1\\show}\\text{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\a \\href{http://x/y}{q} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\href{http://x/y}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\href{http://x/y}{q} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\href{http://x/y}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\href{http://x/y}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\href{http://x/y}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\href{http://x/y}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\href{http://x/y}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\href{http://x/y}{q} b} y",
  "\\def\\a#1{#1\\show}\\a \\url{http://x/y} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\url{http://x/y} b}} y",
  "\\def\\a#1{#1\\expandafter}\\a \\url{http://x/y} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\url{http://x/y} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\url{http://x/y} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\url{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\url{http://x/y} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\url{http://x/y} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\url{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\url{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\url{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\url{http://x/y} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\url{http://x/y} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\url{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\url{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\url{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\url{http://x/y} b}} y",
  "\\def\\a#1{#1\\show}\\a \\includegraphics{http://x/y} y",
  "\\def\\a#1{#1\\expandafter}\\a \\includegraphics{http://x/y} y",
  "\\def\\a#1{#1\\noexpand}\\a \\includegraphics{http://x/y} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\includegraphics{http://x/y} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\includegraphics{http://x/y} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\a \\htmlClass{c}{q} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\htmlClass{c}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\htmlClass{c}{q} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\htmlClass{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\htmlClass{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\htmlClass{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\htmlClass{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\htmlClass{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\htmlClass{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\a \\htmlId{c}{q} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\htmlId{c}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\htmlId{c}{q} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\htmlId{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\htmlId{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\htmlId{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\htmlId{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\htmlId{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\htmlId{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\htmlId{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\a \\htmlStyle{c}{q} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\htmlStyle{c}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\htmlStyle{c}{q} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\htmlStyle{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\htmlStyle{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\htmlStyle{c}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\htmlStyle{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\htmlStyle{c}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\htmlStyle{c}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\htmlData{k=v}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\htmlData{k=v}{q} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\htmlData{k=v}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\htmlData{k=v}{q} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\htmlData{k=v}{q} b} y",
  "\\text{a \\htmlClass\\show{c}{q} b} y",
  "\\text{\\htmlClass\\show{c}{q} b} y",
  "\\textbf{a \\htmlClass\\show{c}{q} b} y",
  "\\htmlClass{c}\\show{q} y",
  "\\text{a \\htmlClass{c}\\show{q} b} y",
  "\\text{\\htmlClass{c}\\show{q} b} y",
  "\\textbf{a \\htmlClass{c}\\show{q} b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\show{q} b}} y",
  "\\text{a \\htmlClass{c\\show}{q} b} y",
  "\\text{\\htmlClass{c\\show}{q} b} y",
  "\\textbf{a \\htmlClass{c\\show}{q} b} y",
  "\\htmlClass{\\show c}{q} y",
  "\\text{a \\htmlClass{\\show c}{q} b} y",
  "\\text{\\htmlClass{\\show c}{q} b} y",
  "\\textbf{a \\htmlClass{\\show c}{q} b} y",
  "\\text{a \\textbf{\\htmlClass{\\show c}{q} b}} y",
  "\\htmlClass{c}\\show q y",
  "\\text{a \\htmlClass{c}\\show q b} y",
  "\\text{\\htmlClass{c}\\show q b} y",
  "\\textbf{a \\htmlClass{c}\\show q b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\show q b}} y",
  "\\text{a \\htmlId\\show{c}{q} b} y",
  "\\text{\\htmlId\\show{c}{q} b} y",
  "\\textbf{a \\htmlId\\show{c}{q} b} y",
  "\\htmlId{c}\\show{q} y",
  "\\text{a \\htmlId{c}\\show{q} b} y",
  "\\text{\\htmlId{c}\\show{q} b} y",
  "\\textbf{a \\htmlId{c}\\show{q} b} y",
  "\\text{a \\textbf{\\htmlId{c}\\show{q} b}} y",
  "\\text{a \\htmlId{c\\show}{q} b} y",
  "\\text{\\htmlId{c\\show}{q} b} y",
  "\\textbf{a \\htmlId{c\\show}{q} b} y",
  "\\htmlId{\\show c}{q} y",
  "\\text{a \\htmlId{\\show c}{q} b} y",
  "\\text{\\htmlId{\\show c}{q} b} y",
  "\\textbf{a \\htmlId{\\show c}{q} b} y",
  "\\text{a \\textbf{\\htmlId{\\show c}{q} b}} y",
  "\\htmlId{c}\\show q y",
  "\\text{a \\htmlId{c}\\show q b} y",
  "\\text{\\htmlId{c}\\show q b} y",
  "\\textbf{a \\htmlId{c}\\show q b} y",
  "\\text{a \\textbf{\\htmlId{c}\\show q b}} y",
  "\\text{a \\htmlStyle\\show{c}{q} b} y",
  "\\text{\\htmlStyle\\show{c}{q} b} y",
  "\\textbf{a \\htmlStyle\\show{c}{q} b} y",
  "\\htmlStyle{c}\\show{q} y",
  "\\text{a \\htmlStyle{c}\\show{q} b} y",
  "\\text{\\htmlStyle{c}\\show{q} b} y",
  "\\textbf{a \\htmlStyle{c}\\show{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\show{q} b}} y",
  "\\text{a \\htmlStyle{c\\show}{q} b} y",
  "\\text{\\htmlStyle{c\\show}{q} b} y",
  "\\textbf{a \\htmlStyle{c\\show}{q} b} y",
  "\\htmlStyle{\\show c}{q} y",
  "\\text{a \\htmlStyle{\\show c}{q} b} y",
  "\\text{\\htmlStyle{\\show c}{q} b} y",
  "\\textbf{a \\htmlStyle{\\show c}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{\\show c}{q} b}} y",
  "\\htmlStyle{c}\\show q y",
  "\\text{a \\htmlStyle{c}\\show q b} y",
  "\\text{\\htmlStyle{c}\\show q b} y",
  "\\textbf{a \\htmlStyle{c}\\show q b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\show q b}} y",
  "\\text{a \\htmlData\\show{k=v}{q} b} y",
  "\\text{\\htmlData\\show{k=v}{q} b} y",
  "\\textbf{a \\htmlData\\show{k=v}{q} b} y",
  "\\htmlData{k=v}\\show{q} y",
  "\\text{a \\htmlData{k=v}\\show{q} b} y",
  "\\text{\\htmlData{k=v}\\show{q} b} y",
  "\\textbf{a \\htmlData{k=v}\\show{q} b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\show{q} b}} y",
  "\\text{a \\htmlData{k=v\\show}{q} b} y",
  "\\text{\\htmlData{k=v\\show}{q} b} y",
  "\\textbf{a \\htmlData{k=v\\show}{q} b} y",
  "\\htmlData{\\show k=v}{q} y",
  "\\text{a \\htmlData{\\show k=v}{q} b} y",
  "\\text{\\htmlData{\\show k=v}{q} b} y",
  "\\textbf{a \\htmlData{\\show k=v}{q} b} y",
  "\\text{a \\textbf{\\htmlData{\\show k=v}{q} b}} y",
  "\\htmlData{k=v}\\show q y",
  "\\text{a \\htmlData{k=v}\\show q b} y",
  "\\text{\\htmlData{k=v}\\show q b} y",
  "\\textbf{a \\htmlData{k=v}\\show q b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\show q b}} y",
  "\\includegraphics\\show{http://x/y} y",
  "\\includegraphics\\show[alt=z]{http://x/y} y",
  "\\includegraphics[alt=z]\\show{http://x/y} y",
  "\\includegraphics{http://x/y\\show} y",
  "\\includegraphics{\\show http://x/y} y",
  "\\includegraphics[width=2em]\\show{http://x/y} y",
  "\\text{a \\href{http://x/y\\show}{q} b} y",
  "\\text{\\href{http://x/y\\show}{q} b} y",
  "\\textbf{a \\href{http://x/y\\show}{q} b} y",
  "\\href{\\show http://x/y}{q} y",
  "\\text{a \\href{\\show http://x/y}{q} b} y",
  "\\text{\\href{\\show http://x/y}{q} b} y",
  "\\textbf{a \\href{\\show http://x/y}{q} b} y",
  "\\text{a \\textbf{\\href{\\show http://x/y}{q} b}} y",
  "\\href{http://x/y}{q\\show} y",
  "\\text{a \\href{http://x/y}{q\\show} b} y",
  "\\text{\\href{http://x/y}{q\\show} b} y",
  "\\textbf{a \\href{http://x/y}{q\\show} b} y",
  "\\text{a \\textbf{\\href{http://x/y}{q\\show} b}} y",
  "\\href{http://x/y}\\show{q} y",
  "\\text{a \\href{http://x/y}\\show{q} b} y",
  "\\text{\\href{http://x/y}\\show{q} b} y",
  "\\textbf{a \\href{http://x/y}\\show{q} b} y",
  "\\text{a \\textbf{\\href{http://x/y}\\show{q} b}} y",
  "\\url{http://x/y\\show} y",
  "\\text{a \\url{http://x/y\\show} b} y",
  "\\text{\\url{http://x/y\\show} b} y",
  "\\textbf{a \\url{http://x/y\\show} b} y",
  "\\text{a \\textbf{\\url{http://x/y\\show} b}} y",
  "\\url{\\show http://x/y} y",
  "\\text{a \\url{\\show http://x/y} b} y",
  "\\text{\\url{\\show http://x/y} b} y",
  "\\textbf{a \\url{\\show http://x/y} b} y",
  "\\text{a \\textbf{\\url{\\show http://x/y} b}} y",
  "\\url{http://x/y}\\show q y",
  "\\text{a \\url{http://x/y}\\show q b} y",
  "\\text{\\url{http://x/y}\\show q b} y",
  "\\textbf{a \\url{http://x/y}\\show q b} y",
  "\\text{a \\textbf{\\url{http://x/y}\\show q b}} y",
  "\\htmlClass\\expandafter{c}{q} y",
  "\\text{a \\htmlClass\\expandafter{c}{q} b} y",
  "\\text{\\htmlClass\\expandafter{c}{q} b} y",
  "\\textbf{a \\htmlClass\\expandafter{c}{q} b} y",
  "\\text{a \\textbf{\\htmlClass\\expandafter{c}{q} b}} y",
  "\\htmlClass{c}\\expandafter{q} y",
  "\\text{a \\htmlClass{c}\\expandafter{q} b} y",
  "\\text{\\htmlClass{c}\\expandafter{q} b} y",
  "\\textbf{a \\htmlClass{c}\\expandafter{q} b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\expandafter{q} b}} y",
  "\\htmlClass{c\\expandafter}{q} y",
  "\\text{a \\htmlClass{c\\expandafter}{q} b} y",
  "\\text{\\htmlClass{c\\expandafter}{q} b} y",
  "\\textbf{a \\htmlClass{c\\expandafter}{q} b} y",
  "\\text{a \\textbf{\\htmlClass{c\\expandafter}{q} b}} y",
  "\\htmlClass{\\expandafter c}{q} y",
  "\\text{a \\htmlClass{\\expandafter c}{q} b} y",
  "\\text{\\htmlClass{\\expandafter c}{q} b} y",
  "\\textbf{a \\htmlClass{\\expandafter c}{q} b} y",
  "\\text{a \\textbf{\\htmlClass{\\expandafter c}{q} b}} y",
  "\\htmlClass{c}\\expandafter q y",
  "\\text{a \\htmlClass{c}\\expandafter q b} y",
  "\\text{\\htmlClass{c}\\expandafter q b} y",
  "\\textbf{a \\htmlClass{c}\\expandafter q b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\expandafter q b}} y",
  "\\htmlId\\expandafter{c}{q} y",
  "\\text{a \\htmlId\\expandafter{c}{q} b} y",
  "\\text{\\htmlId\\expandafter{c}{q} b} y",
  "\\textbf{a \\htmlId\\expandafter{c}{q} b} y",
  "\\text{a \\textbf{\\htmlId\\expandafter{c}{q} b}} y",
  "\\htmlId{c}\\expandafter{q} y",
  "\\text{a \\htmlId{c}\\expandafter{q} b} y",
  "\\text{\\htmlId{c}\\expandafter{q} b} y",
  "\\textbf{a \\htmlId{c}\\expandafter{q} b} y",
  "\\text{a \\textbf{\\htmlId{c}\\expandafter{q} b}} y",
  "\\htmlId{c\\expandafter}{q} y",
  "\\text{a \\htmlId{c\\expandafter}{q} b} y",
  "\\text{\\htmlId{c\\expandafter}{q} b} y",
  "\\textbf{a \\htmlId{c\\expandafter}{q} b} y",
  "\\text{a \\textbf{\\htmlId{c\\expandafter}{q} b}} y",
  "\\htmlId{\\expandafter c}{q} y",
  "\\text{a \\htmlId{\\expandafter c}{q} b} y",
  "\\text{\\htmlId{\\expandafter c}{q} b} y",
  "\\textbf{a \\htmlId{\\expandafter c}{q} b} y",
  "\\text{a \\textbf{\\htmlId{\\expandafter c}{q} b}} y",
  "\\htmlId{c}\\expandafter q y",
  "\\text{a \\htmlId{c}\\expandafter q b} y",
  "\\text{\\htmlId{c}\\expandafter q b} y",
  "\\textbf{a \\htmlId{c}\\expandafter q b} y",
  "\\text{a \\textbf{\\htmlId{c}\\expandafter q b}} y",
  "\\htmlStyle\\expandafter{c}{q} y",
  "\\text{a \\htmlStyle\\expandafter{c}{q} b} y",
  "\\text{\\htmlStyle\\expandafter{c}{q} b} y",
  "\\textbf{a \\htmlStyle\\expandafter{c}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle\\expandafter{c}{q} b}} y",
  "\\htmlStyle{c}\\expandafter{q} y",
  "\\text{a \\htmlStyle{c}\\expandafter{q} b} y",
  "\\text{\\htmlStyle{c}\\expandafter{q} b} y",
  "\\textbf{a \\htmlStyle{c}\\expandafter{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\expandafter{q} b}} y",
  "\\htmlStyle{c\\expandafter}{q} y",
  "\\text{a \\htmlStyle{c\\expandafter}{q} b} y",
  "\\text{\\htmlStyle{c\\expandafter}{q} b} y",
  "\\textbf{a \\htmlStyle{c\\expandafter}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{c\\expandafter}{q} b}} y",
  "\\htmlStyle{\\expandafter c}{q} y",
  "\\text{a \\htmlStyle{\\expandafter c}{q} b} y",
  "\\text{\\htmlStyle{\\expandafter c}{q} b} y",
  "\\textbf{a \\htmlStyle{\\expandafter c}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{\\expandafter c}{q} b}} y",
  "\\htmlStyle{c}\\expandafter q y",
  "\\text{a \\htmlStyle{c}\\expandafter q b} y",
  "\\text{\\htmlStyle{c}\\expandafter q b} y",
  "\\textbf{a \\htmlStyle{c}\\expandafter q b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\expandafter q b}} y",
  "\\htmlData{k=v}\\expandafter{q} y",
  "\\text{a \\htmlData{k=v}\\expandafter{q} b} y",
  "\\text{\\htmlData{k=v}\\expandafter{q} b} y",
  "\\textbf{a \\htmlData{k=v}\\expandafter{q} b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\expandafter{q} b}} y",
  "\\htmlData{k=v\\expandafter}{q} y",
  "\\text{a \\htmlData{k=v\\expandafter}{q} b} y",
  "\\text{\\htmlData{k=v\\expandafter}{q} b} y",
  "\\textbf{a \\htmlData{k=v\\expandafter}{q} b} y",
  "\\text{a \\textbf{\\htmlData{k=v\\expandafter}{q} b}} y",
  "\\htmlData{\\expandafter k=v}{q} y",
  "\\text{a \\htmlData{\\expandafter k=v}{q} b} y",
  "\\text{\\htmlData{\\expandafter k=v}{q} b} y",
  "\\textbf{a \\htmlData{\\expandafter k=v}{q} b} y",
  "\\text{a \\textbf{\\htmlData{\\expandafter k=v}{q} b}} y",
  "\\htmlData{k=v}\\expandafter q y",
  "\\text{a \\htmlData{k=v}\\expandafter q b} y",
  "\\text{\\htmlData{k=v}\\expandafter q b} y",
  "\\textbf{a \\htmlData{k=v}\\expandafter q b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\expandafter q b}} y",
  "\\includegraphics\\expandafter{http://x/y} y",
  "\\includegraphics\\expandafter[alt=z]{http://x/y} y",
  "\\includegraphics[alt=z]\\expandafter{http://x/y} y",
  "\\includegraphics{http://x/y\\expandafter} y",
  "\\includegraphics{\\expandafter http://x/y} y",
  "\\includegraphics[alt=z\\expandafter]{http://x/y} y",
  "\\includegraphics[\\expandafter]{http://x/y} y",
  "\\includegraphics[width=2em]\\expandafter{http://x/y} y",
  "\\href{http://x/y\\expandafter}{q} y",
  "\\text{a \\href{http://x/y\\expandafter}{q} b} y",
  "\\text{\\href{http://x/y\\expandafter}{q} b} y",
  "\\textbf{a \\href{http://x/y\\expandafter}{q} b} y",
  "\\text{a \\textbf{\\href{http://x/y\\expandafter}{q} b}} y",
  "\\href{\\expandafter http://x/y}{q} y",
  "\\text{a \\href{\\expandafter http://x/y}{q} b} y",
  "\\text{\\href{\\expandafter http://x/y}{q} b} y",
  "\\textbf{a \\href{\\expandafter http://x/y}{q} b} y",
  "\\text{a \\textbf{\\href{\\expandafter http://x/y}{q} b}} y",
  "\\href{http://x/y}{q\\expandafter} y",
  "\\text{a \\href{http://x/y}{q\\expandafter} b} y",
  "\\text{\\href{http://x/y}{q\\expandafter} b} y",
  "\\textbf{a \\href{http://x/y}{q\\expandafter} b} y",
  "\\text{a \\textbf{\\href{http://x/y}{q\\expandafter} b}} y",
  "\\href{http://x/y}\\expandafter{q} y",
  "\\text{a \\href{http://x/y}\\expandafter{q} b} y",
  "\\text{\\href{http://x/y}\\expandafter{q} b} y",
  "\\textbf{a \\href{http://x/y}\\expandafter{q} b} y",
  "\\text{a \\textbf{\\href{http://x/y}\\expandafter{q} b}} y",
  "\\url{http://x/y\\expandafter} y",
  "\\text{a \\url{http://x/y\\expandafter} b} y",
  "\\text{\\url{http://x/y\\expandafter} b} y",
  "\\textbf{a \\url{http://x/y\\expandafter} b} y",
  "\\text{a \\textbf{\\url{http://x/y\\expandafter} b}} y",
  "\\url{\\expandafter http://x/y} y",
  "\\text{a \\url{\\expandafter http://x/y} b} y",
  "\\text{\\url{\\expandafter http://x/y} b} y",
  "\\textbf{a \\url{\\expandafter http://x/y} b} y",
  "\\text{a \\textbf{\\url{\\expandafter http://x/y} b}} y",
  "\\url{http://x/y}\\expandafter q y",
  "\\text{a \\url{http://x/y}\\expandafter q b} y",
  "\\text{\\url{http://x/y}\\expandafter q b} y",
  "\\textbf{a \\url{http://x/y}\\expandafter q b} y",
  "\\text{a \\textbf{\\url{http://x/y}\\expandafter q b}} y",
  "\\htmlClass\\noexpand{c}{q} y",
  "\\text{a \\htmlClass\\noexpand{c}{q} b} y",
  "\\text{\\htmlClass\\noexpand{c}{q} b} y",
  "\\textbf{a \\htmlClass\\noexpand{c}{q} b} y",
  "\\text{a \\textbf{\\htmlClass\\noexpand{c}{q} b}} y",
  "\\htmlClass{c}\\noexpand{q} y",
  "\\text{a \\htmlClass{c}\\noexpand{q} b} y",
  "\\text{\\htmlClass{c}\\noexpand{q} b} y",
  "\\textbf{a \\htmlClass{c}\\noexpand{q} b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\noexpand{q} b}} y",
  "\\htmlClass{c\\noexpand}{q} y",
  "\\text{a \\htmlClass{c\\noexpand}{q} b} y",
  "\\text{\\htmlClass{c\\noexpand}{q} b} y",
  "\\textbf{a \\htmlClass{c\\noexpand}{q} b} y",
  "\\text{a \\textbf{\\htmlClass{c\\noexpand}{q} b}} y",
  "\\htmlClass{\\noexpand c}{q} y",
  "\\text{a \\htmlClass{\\noexpand c}{q} b} y",
  "\\text{\\htmlClass{\\noexpand c}{q} b} y",
  "\\textbf{a \\htmlClass{\\noexpand c}{q} b} y",
  "\\text{a \\textbf{\\htmlClass{\\noexpand c}{q} b}} y",
  "\\htmlClass{c}\\noexpand q y",
  "\\text{a \\htmlClass{c}\\noexpand q b} y",
  "\\text{\\htmlClass{c}\\noexpand q b} y",
  "\\textbf{a \\htmlClass{c}\\noexpand q b} y",
  "\\text{a \\textbf{\\htmlClass{c}\\noexpand q b}} y",
  "\\htmlId\\noexpand{c}{q} y",
  "\\text{a \\htmlId\\noexpand{c}{q} b} y",
  "\\text{\\htmlId\\noexpand{c}{q} b} y",
  "\\textbf{a \\htmlId\\noexpand{c}{q} b} y",
  "\\text{a \\textbf{\\htmlId\\noexpand{c}{q} b}} y",
  "\\htmlId{c}\\noexpand{q} y",
  "\\text{a \\htmlId{c}\\noexpand{q} b} y",
  "\\text{\\htmlId{c}\\noexpand{q} b} y",
  "\\textbf{a \\htmlId{c}\\noexpand{q} b} y",
  "\\text{a \\textbf{\\htmlId{c}\\noexpand{q} b}} y",
  "\\htmlId{c\\noexpand}{q} y",
  "\\text{a \\htmlId{c\\noexpand}{q} b} y",
  "\\text{\\htmlId{c\\noexpand}{q} b} y",
  "\\textbf{a \\htmlId{c\\noexpand}{q} b} y",
  "\\text{a \\textbf{\\htmlId{c\\noexpand}{q} b}} y",
  "\\htmlId{\\noexpand c}{q} y",
  "\\text{a \\htmlId{\\noexpand c}{q} b} y",
  "\\text{\\htmlId{\\noexpand c}{q} b} y",
  "\\textbf{a \\htmlId{\\noexpand c}{q} b} y",
  "\\text{a \\textbf{\\htmlId{\\noexpand c}{q} b}} y",
  "\\htmlId{c}\\noexpand q y",
  "\\text{a \\htmlId{c}\\noexpand q b} y",
  "\\text{\\htmlId{c}\\noexpand q b} y",
  "\\textbf{a \\htmlId{c}\\noexpand q b} y",
  "\\text{a \\textbf{\\htmlId{c}\\noexpand q b}} y",
  "\\htmlStyle\\noexpand{c}{q} y",
  "\\text{a \\htmlStyle\\noexpand{c}{q} b} y",
  "\\text{\\htmlStyle\\noexpand{c}{q} b} y",
  "\\textbf{a \\htmlStyle\\noexpand{c}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle\\noexpand{c}{q} b}} y",
  "\\htmlStyle{c}\\noexpand{q} y",
  "\\text{a \\htmlStyle{c}\\noexpand{q} b} y",
  "\\text{\\htmlStyle{c}\\noexpand{q} b} y",
  "\\textbf{a \\htmlStyle{c}\\noexpand{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\noexpand{q} b}} y",
  "\\htmlStyle{c\\noexpand}{q} y",
  "\\text{a \\htmlStyle{c\\noexpand}{q} b} y",
  "\\text{\\htmlStyle{c\\noexpand}{q} b} y",
  "\\textbf{a \\htmlStyle{c\\noexpand}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{c\\noexpand}{q} b}} y",
  "\\htmlStyle{\\noexpand c}{q} y",
  "\\text{a \\htmlStyle{\\noexpand c}{q} b} y",
  "\\text{\\htmlStyle{\\noexpand c}{q} b} y",
  "\\textbf{a \\htmlStyle{\\noexpand c}{q} b} y",
  "\\text{a \\textbf{\\htmlStyle{\\noexpand c}{q} b}} y",
  "\\htmlStyle{c}\\noexpand q y",
  "\\text{a \\htmlStyle{c}\\noexpand q b} y",
  "\\text{\\htmlStyle{c}\\noexpand q b} y",
  "\\textbf{a \\htmlStyle{c}\\noexpand q b} y",
  "\\text{a \\textbf{\\htmlStyle{c}\\noexpand q b}} y",
  "\\htmlData{k=v}\\noexpand{q} y",
  "\\text{a \\htmlData{k=v}\\noexpand{q} b} y",
  "\\text{\\htmlData{k=v}\\noexpand{q} b} y",
  "\\textbf{a \\htmlData{k=v}\\noexpand{q} b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\noexpand{q} b}} y",
  "\\htmlData{k=v\\noexpand}{q} y",
  "\\text{a \\htmlData{k=v\\noexpand}{q} b} y",
  "\\text{\\htmlData{k=v\\noexpand}{q} b} y",
  "\\textbf{a \\htmlData{k=v\\noexpand}{q} b} y",
  "\\text{a \\textbf{\\htmlData{k=v\\noexpand}{q} b}} y",
  "\\htmlData{\\noexpand k=v}{q} y",
  "\\text{a \\htmlData{\\noexpand k=v}{q} b} y",
  "\\text{\\htmlData{\\noexpand k=v}{q} b} y",
  "\\textbf{a \\htmlData{\\noexpand k=v}{q} b} y",
  "\\text{a \\textbf{\\htmlData{\\noexpand k=v}{q} b}} y",
  "\\htmlData{k=v}\\noexpand q y",
  "\\text{a \\htmlData{k=v}\\noexpand q b} y",
  "\\text{\\htmlData{k=v}\\noexpand q b} y",
  "\\textbf{a \\htmlData{k=v}\\noexpand q b} y",
  "\\text{a \\textbf{\\htmlData{k=v}\\noexpand q b}} y",
  "\\includegraphics\\noexpand{http://x/y} y",
  "\\includegraphics\\noexpand[alt=z]{http://x/y} y",
  "\\includegraphics[alt=z]\\noexpand{http://x/y} y",
  "\\includegraphics{http://x/y\\noexpand} y",
  "\\includegraphics{\\noexpand http://x/y} y",
  "\\includegraphics[alt=z\\noexpand]{http://x/y} y",
  "\\includegraphics[\\noexpand]{http://x/y} y",
  "\\includegraphics[width=2em]\\noexpand{http://x/y} y",
  "\\href{http://x/y\\noexpand}{q} y",
  "\\text{a \\href{http://x/y\\noexpand}{q} b} y",
  "\\text{\\href{http://x/y\\noexpand}{q} b} y",
  "\\textbf{a \\href{http://x/y\\noexpand}{q} b} y",
  "\\text{a \\textbf{\\href{http://x/y\\noexpand}{q} b}} y",
  "\\href{\\noexpand http://x/y}{q} y",
  "\\text{a \\href{\\noexpand http://x/y}{q} b} y",
  "\\text{\\href{\\noexpand http://x/y}{q} b} y",
  "\\textbf{a \\href{\\noexpand http://x/y}{q} b} y",
  "\\text{a \\textbf{\\href{\\noexpand http://x/y}{q} b}} y",
  "\\href{http://x/y}{q\\noexpand} y",
  "\\text{a \\href{http://x/y}{q\\noexpand} b} y",
  "\\text{\\href{http://x/y}{q\\noexpand} b} y",
  "\\textbf{a \\href{http://x/y}{q\\noexpand} b} y",
  "\\text{a \\textbf{\\href{http://x/y}{q\\noexpand} b}} y",
  "\\href{http://x/y}\\noexpand{q} y",
  "\\text{a \\href{http://x/y}\\noexpand{q} b} y",
  "\\text{\\href{http://x/y}\\noexpand{q} b} y",
  "\\textbf{a \\href{http://x/y}\\noexpand{q} b} y",
  "\\text{a \\textbf{\\href{http://x/y}\\noexpand{q} b}} y",
  "\\url{http://x/y\\noexpand} y",
  "\\text{a \\url{http://x/y\\noexpand} b} y",
  "\\text{\\url{http://x/y\\noexpand} b} y",
  "\\textbf{a \\url{http://x/y\\noexpand} b} y",
  "\\text{a \\textbf{\\url{http://x/y\\noexpand} b}} y",
  "\\url{\\noexpand http://x/y} y",
  "\\text{a \\url{\\noexpand http://x/y} b} y",
  "\\text{\\url{\\noexpand http://x/y} b} y",
  "\\textbf{a \\url{\\noexpand http://x/y} b} y",
  "\\text{a \\textbf{\\url{\\noexpand http://x/y} b}} y",
  "\\url{http://x/y}\\noexpand q y",
  "\\text{a \\url{http://x/y}\\noexpand q b} y",
  "\\text{\\url{http://x/y}\\noexpand q b} y",
  "\\textbf{a \\url{http://x/y}\\noexpand q b} y",
  "\\text{a \\textbf{\\url{http://x/y}\\noexpand q b}} y",
];

const trustBoundaryErrorParityCases = [
  "\\def\\a#1{#1\\show}\\a \\href{http://x/y}{q} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\href{http://x/y}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\href{http://x/y}{q} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\href{http://x/y}{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\href{http://x/y}{q} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\href{http://x/y}{q} b}} y",
  "\\def\\a#1{#1\\show}\\text{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\text{\\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\textbf{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\includegraphics{http://x/y} b}} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\includegraphics{http://x/y} b}} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\includegraphics{http://x/y} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\a x \\includegraphics{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{\\a x \\includegraphics{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\textbf{a \\a x \\includegraphics{http://x/y} b} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\includegraphics{http://x/y} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{\\a \\includegraphics{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\textbf{a \\a \\includegraphics{http://x/y} b} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\includegraphics{http://x/y} b}} y",
  "\\def\\a#1{#1\\show}\\a \\htmlClass{c}{q} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\htmlClass{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\htmlClass{c}{q} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\htmlClass{c}{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\htmlClass{c}{q} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\htmlClass{c}{q} b}} y",
  "\\def\\a#1{#1\\show}\\a \\htmlId{c}{q} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\htmlId{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\htmlId{c}{q} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\htmlId{c}{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\htmlId{c}{q} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\htmlId{c}{q} b}} y",
  "\\def\\a#1{#1\\show}\\a \\htmlStyle{c}{q} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\htmlStyle{c}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\htmlStyle{c}{q} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\htmlStyle{c}{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\htmlStyle{c}{q} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\htmlStyle{c}{q} b}} y",
  "\\def\\a#1{#1\\show}\\a \\htmlData{k=v}{q} y",
  "\\def\\a#1{#1\\show}\\text{a \\textbf{\\a \\htmlData{k=v}{q} b}} y",
  "\\def\\a#1{#1\\expandafter}\\a \\htmlData{k=v}{q} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{\\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\textbf{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\expandafter}\\text{a \\textbf{\\a \\htmlData{k=v}{q} b}} y",
  "\\def\\a#1{#1\\noexpand}\\a \\htmlData{k=v}{q} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{\\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\textbf{a \\a \\htmlData{k=v}{q} b} y",
  "\\def\\a#1{#1\\noexpand}\\text{a \\textbf{\\a \\htmlData{k=v}{q} b}} y",
  "\\def\\a#1#2{#1#2\\show}\\a x \\htmlData{k=v}{q} y",
  "\\def\\a#1#2{#1#2\\show}\\text{a \\textbf{\\a x \\htmlData{k=v}{q} b}} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\a \\htmlData{k=v}{q} y",
  "\\def\\b#1{#1\\show}\\def\\a#1{\\b{#1}}\\text{a \\textbf{\\a \\htmlData{k=v}{q} b}} y",
  "\\htmlClass\\show{c}{q} y",
  "\\text{a \\textbf{\\htmlClass\\show{c}{q} b}} y",
  "\\htmlClass{c\\show}{q} y",
  "\\text{a \\textbf{\\htmlClass{c\\show}{q} b}} y",
  "\\htmlId\\show{c}{q} y",
  "\\text{a \\textbf{\\htmlId\\show{c}{q} b}} y",
  "\\htmlId{c\\show}{q} y",
  "\\text{a \\textbf{\\htmlId{c\\show}{q} b}} y",
  "\\htmlStyle\\show{c}{q} y",
  "\\text{a \\textbf{\\htmlStyle\\show{c}{q} b}} y",
  "\\htmlStyle{c\\show}{q} y",
  "\\text{a \\textbf{\\htmlStyle{c\\show}{q} b}} y",
  "\\htmlData\\show{k=v}{q} y",
  "\\text{a \\textbf{\\htmlData\\show{k=v}{q} b}} y",
  "\\htmlData{k=v\\show}{q} y",
  "\\text{a \\textbf{\\htmlData{k=v\\show}{q} b}} y",
  "\\text{a \\includegraphics\\show{http://x/y} b} y",
  "\\text{\\includegraphics\\show{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\show{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\show{http://x/y} b}} y",
  "\\text{a \\includegraphics\\show[alt=z]{http://x/y} b} y",
  "\\text{\\includegraphics\\show[alt=z]{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\show[alt=z]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\show[alt=z]{http://x/y} b}} y",
  "\\text{a \\includegraphics[alt=z]\\show{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z]\\show{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z]\\show{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z]\\show{http://x/y} b}} y",
  "\\text{a \\includegraphics{http://x/y\\show} b} y",
  "\\text{\\includegraphics{http://x/y\\show} b} y",
  "\\textbf{a \\includegraphics{http://x/y\\show} b} y",
  "\\text{a \\textbf{\\includegraphics{http://x/y\\show} b}} y",
  "\\text{a \\includegraphics{\\show http://x/y} b} y",
  "\\text{\\includegraphics{\\show http://x/y} b} y",
  "\\textbf{a \\includegraphics{\\show http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics{\\show http://x/y} b}} y",
  "\\includegraphics[alt=z\\show]{http://x/y} y",
  "\\text{a \\includegraphics[alt=z\\show]{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z\\show]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z\\show]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z\\show]{http://x/y} b}} y",
  "\\includegraphics[\\show]{http://x/y} y",
  "\\text{a \\includegraphics[\\show]{http://x/y} b} y",
  "\\text{\\includegraphics[\\show]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[\\show]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[\\show]{http://x/y} b}} y",
  "\\text{a \\includegraphics[width=2em]\\show{http://x/y} b} y",
  "\\text{\\includegraphics[width=2em]\\show{http://x/y} b} y",
  "\\textbf{a \\includegraphics[width=2em]\\show{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[width=2em]\\show{http://x/y} b}} y",
  "\\href{http://x/y\\show}{q} y",
  "\\text{a \\textbf{\\href{http://x/y\\show}{q} b}} y",
  "\\htmlData\\expandafter{k=v}{q} y",
  "\\text{a \\htmlData\\expandafter{k=v}{q} b} y",
  "\\text{\\htmlData\\expandafter{k=v}{q} b} y",
  "\\textbf{a \\htmlData\\expandafter{k=v}{q} b} y",
  "\\text{a \\textbf{\\htmlData\\expandafter{k=v}{q} b}} y",
  "\\text{a \\includegraphics\\expandafter{http://x/y} b} y",
  "\\text{\\includegraphics\\expandafter{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\expandafter{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\expandafter{http://x/y} b}} y",
  "\\text{a \\includegraphics\\expandafter[alt=z]{http://x/y} b} y",
  "\\text{\\includegraphics\\expandafter[alt=z]{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\expandafter[alt=z]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\expandafter[alt=z]{http://x/y} b}} y",
  "\\text{a \\includegraphics[alt=z]\\expandafter{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z]\\expandafter{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z]\\expandafter{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z]\\expandafter{http://x/y} b}} y",
  "\\text{a \\includegraphics{http://x/y\\expandafter} b} y",
  "\\text{\\includegraphics{http://x/y\\expandafter} b} y",
  "\\textbf{a \\includegraphics{http://x/y\\expandafter} b} y",
  "\\text{a \\textbf{\\includegraphics{http://x/y\\expandafter} b}} y",
  "\\text{a \\includegraphics{\\expandafter http://x/y} b} y",
  "\\text{\\includegraphics{\\expandafter http://x/y} b} y",
  "\\textbf{a \\includegraphics{\\expandafter http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics{\\expandafter http://x/y} b}} y",
  "\\text{a \\includegraphics[alt=z\\expandafter]{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z\\expandafter]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z\\expandafter]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z\\expandafter]{http://x/y} b}} y",
  "\\text{a \\includegraphics[\\expandafter]{http://x/y} b} y",
  "\\text{\\includegraphics[\\expandafter]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[\\expandafter]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[\\expandafter]{http://x/y} b}} y",
  "\\text{a \\includegraphics[width=2em]\\expandafter{http://x/y} b} y",
  "\\text{\\includegraphics[width=2em]\\expandafter{http://x/y} b} y",
  "\\textbf{a \\includegraphics[width=2em]\\expandafter{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[width=2em]\\expandafter{http://x/y} b}} y",
  "\\htmlData\\noexpand{k=v}{q} y",
  "\\text{a \\htmlData\\noexpand{k=v}{q} b} y",
  "\\text{\\htmlData\\noexpand{k=v}{q} b} y",
  "\\textbf{a \\htmlData\\noexpand{k=v}{q} b} y",
  "\\text{a \\textbf{\\htmlData\\noexpand{k=v}{q} b}} y",
  "\\text{a \\includegraphics\\noexpand{http://x/y} b} y",
  "\\text{\\includegraphics\\noexpand{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\noexpand{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\noexpand{http://x/y} b}} y",
  "\\text{a \\includegraphics\\noexpand[alt=z]{http://x/y} b} y",
  "\\text{\\includegraphics\\noexpand[alt=z]{http://x/y} b} y",
  "\\textbf{a \\includegraphics\\noexpand[alt=z]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics\\noexpand[alt=z]{http://x/y} b}} y",
  "\\text{a \\includegraphics[alt=z]\\noexpand{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z]\\noexpand{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z]\\noexpand{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z]\\noexpand{http://x/y} b}} y",
  "\\text{a \\includegraphics{http://x/y\\noexpand} b} y",
  "\\text{\\includegraphics{http://x/y\\noexpand} b} y",
  "\\textbf{a \\includegraphics{http://x/y\\noexpand} b} y",
  "\\text{a \\textbf{\\includegraphics{http://x/y\\noexpand} b}} y",
  "\\text{a \\includegraphics{\\noexpand http://x/y} b} y",
  "\\text{\\includegraphics{\\noexpand http://x/y} b} y",
  "\\textbf{a \\includegraphics{\\noexpand http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics{\\noexpand http://x/y} b}} y",
  "\\text{a \\includegraphics[alt=z\\noexpand]{http://x/y} b} y",
  "\\text{\\includegraphics[alt=z\\noexpand]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[alt=z\\noexpand]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[alt=z\\noexpand]{http://x/y} b}} y",
  "\\text{a \\includegraphics[\\noexpand]{http://x/y} b} y",
  "\\text{\\includegraphics[\\noexpand]{http://x/y} b} y",
  "\\textbf{a \\includegraphics[\\noexpand]{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[\\noexpand]{http://x/y} b}} y",
  "\\text{a \\includegraphics[width=2em]\\noexpand{http://x/y} b} y",
  "\\text{\\includegraphics[width=2em]\\noexpand{http://x/y} b} y",
  "\\textbf{a \\includegraphics[width=2em]\\noexpand{http://x/y} b} y",
  "\\text{a \\textbf{\\includegraphics[width=2em]\\noexpand{http://x/y} b}} y",
];

const punctuationParityCases = [
  "/",
  "//",
  "a/b",
  ":",
  "a:b",
  "http://x",
  "{http://x}",
  "\"",
  "a\"b",
  "@",
  "a@b",
  "\\text{a/b}",
  "\\text{a\"b}",
  "\\text{a@b}",
  "\\url{a/b}",
];

const legacyTextSlashErrorParityCases = [
  "\\text{\\textslash}",
  "\\text{a\\textslash b}",
  "\\operatorname{\\textslash}",
  "\\text{\\textbf{\\textslash}}",
  "\\text{\\textcolor{red}{\\textslash}}",
  "\\text{\\textslash a}",
];

const arrayArgumentRenderParityCases = [
  "\\begin{array}{}a\\end{array}",
  "\\begin{array}{   }a&b\\end{array}",
  "\\begin{array}{}a&b&c\\end{array}",
  "\\begin{array}{}a&b\\\\c&d\\end{array}",
  "\\begin{array}c a\\end{array}",
  "\\begin{array} c a\\end{array}",
  "\\begin{array}l a&b\\end{array}",
  "\\begin{array}r a&b\\end{array}",
  "\\begin{array}|a\\end{array}",
  "\\begin{array}:a\\end{array}",
  "\\begin{array}\\relax c a\\end{array}",
  "\\begin{array}\\relax a\\end{array}",
  "\\begin{array}\\relax\\relax a\\end{array}",
  "\\begin{array}{c\\relax}a\\end{array}",
  "\\begin{array}{\\relax c}a\\end{array}",
  "\\begin{array}{\\relax}a\\end{array}",
  "\\begin{array}{\\relax\\relax c}a\\end{array}",
  "\\def\\a{c}\\begin{array}{\\a}a\\end{array}",
  "\\def\\a{c}\\begin{array}\\a a\\end{array}",
  "\\begin{array}{\\def\\x{c}\\x}a\\end{array}",
  "\\begin{array}{\\char99}a\\end{array}",
  "\\begin{array}{\\@char{99}}a\\end{array}",
  "\\begin{array}{\\show c}a\\end{array}",
  "\\begin{array}{\\expandafter c}a\\end{array}",
  "\\begin{array}{\\noexpand c}a\\end{array}",
  "\\begin{darray}ca\\end{darray}",
  "\\begin{darray}{}a&b\\end{darray}",
  "\\begin{darray}{c}a&b&c\\end{darray}",
  "\\begin{array}{|}a\\end{array}",
  "\\begin{array}{||}a\\end{array}",
  "\\begin{array}{:}a\\end{array}",
  "\\begin{array}{|}a&b\\end{array}",
  "\\begin{array}{:}a&b&c\\end{array}",
  "\\begin{array}{}a&b\\\\\\hline c&d\\end{array}",
  "\\begin{array}{c}a&b\\end{array}^2",
  "\\begin{pmatrix}\\begin{array}{c}a&b\\end{array}\\end{pmatrix}",
  "\\begin{array}{c}a&b\\cr c&d&e\\end{array}",
  "\\begin{array}{c}a&b\\\\[2pt]c&d&e\\end{array}",
];

const arrayOverflowRenderParityCases = [];
for (const preamble of ["c", "cc", "lr", "|c|", "c|c", "c:c", "||c||"]) {
  for (const body of [
    "a&b", "a&b&c", "a&b&c&d", "a&", "&a", "&", "&&", "a&&b",
    "a&b\\\\c", "a&b\\\\c&d&e", "\\hline a&b", "a&b\\\\\\hline c&d&e",
    "\\hdashline a&b", "a&b\\\\\\hdashline c&d",
  ]) {
    arrayOverflowRenderParityCases.push(
      "\\begin{array}{" + preamble + "}" + body + "\\end{array}");
  }
}

const alignedatArgumentRenderParityCases = [
  "\\begin{alignedat}1a\\end{alignedat}",
  "\\begin{alignedat}1a&b\\end{alignedat}",
  "\\begin{alignedat}2a&b&c&d\\end{alignedat}",
  "\\begin{alignedat}12a\\end{alignedat}",
  "\\begin{alignedat}1.5a\\end{alignedat}",
  "\\begin{alignedat}1a\\\\b\\end{alignedat}",
  "\\begin{alignedat} 1 a\\end{alignedat}",
  "\\begin{alignedat}{1 2}a\\end{alignedat}",
  "\\begin{alignedat}{\\relax 2}a\\end{alignedat}",
  "\\begin{alignedat}{2\\relax}a\\end{alignedat}",
  "\\def\\a{1}\\begin{alignedat}\\a a\\end{alignedat}",
  "\\def\\a{1}\\begin{alignedat}{\\a}a\\end{alignedat}",
  "\\begin{alignedat}{02}a\\end{alignedat}",
  "\\begin{alignedat}2a\\end{alignedat}",
  "\\begin{alignedat}{2}a&b&c&d\\\\e&f&g&h\\end{alignedat}",
];

const alignedatArgumentDisplayParityCases = [
  "\\begin{alignat}1a\\end{alignat}",
  "\\begin{alignat}1a&b\\end{alignat}",
  "\\begin{alignat}2a&b&c&d\\end{alignat}",
  "\\begin{alignat}12a\\end{alignat}",
  "\\begin{alignat}{1 2}a\\end{alignat}",
  "\\begin{alignat*}1a\\end{alignat*}",
  "\\begin{alignat*}{2}a&b&c&d\\end{alignat*}",
  "\\begin{alignat}{2}a&b&c&d\\\\e&f&g&h\\end{alignat}",
];

const arrayArgumentErrorParityCases = [
  "\\begin{array}x a\\end{array}",
  "\\begin{array}{x}a\\end{array}",
  "\\begin{array}{{c}}a\\end{array}",
  "\\begin{array}{\\frac12}a\\end{array}",
  "\\begin{array}{c^2}a\\end{array}",
  "\\begin{array}{\\begin{matrix}c\\end{matrix}}a\\end{array}",
  "\\begin{array}{\\vert c}a\\end{array}",
  "\\begin{array}{@{}x}a\\end{array}",
  "\\begin{array}{c\\end{array}",
  "\\begin{array}\\end{array}",
  "\\begin{darray}{x}a\\end{darray}",
  "\\begin{array}{c}a&b\\end{array",
  "\\begin{array}{c}a&b\\end{darray}",
  "\\begin{array}{\\char65}a\\end{array}",
  "\\begin{array}{\\@char{65}}a\\end{array}",
  "\\begin{array}{\\unknown}a\\end{array}",
];

const alignedatArgumentErrorParityCases = [
  "\\begin{alignedat}{+2}a\\end{alignedat}",
  "\\begin{alignedat}{0}a\\end{alignedat}",
  "\\begin{alignedat}{-1}a\\end{alignedat}",
  "\\begin{alignedat}{x}a\\end{alignedat}",
  "\\begin{alignedat}{}a\\end{alignedat}",
  "\\begin{alignedat}{\\alpha}a\\end{alignedat}",
  "\\begin{alignedat}\\relax a\\end{alignedat}",
  "\\begin{alignedat}\\alpha a\\end{alignedat}",
  "\\begin{alignedat}0a\\end{alignedat}",
  "\\begin{alignedat}02a\\end{alignedat}",
  "\\begin{alignedat}{1}a&b&c\\end{alignedat}",
  "\\begin{alignedat}{2}a&b&c&d&e\\end{alignedat}",
  "\\begin{alignedat}1a&b&c\\end{alignedat}",
  "\\begin{alignedat}{1}a&b&c&d&e\\end{alignedat}",
  "\\begin{alignedat}{\\relax}a\\end{alignedat}",
  "\\begin{alignat}0a\\end{alignat}",
  "\\begin{alignat}{+2}a\\end{alignat}",
  "\\begin{alignat}{x}a\\end{alignat}",
  "\\begin{alignat*}{0}a\\end{alignat*}",
  "\\begin{alignat*}{+2}a\\end{alignat*}",
  "\\begin{alignat}1a&b&c\\end{alignat}",
  "\\begin{alignat*}{1}a&b&c\\end{alignat*}",
  "\\begin{alignat}2a&b&c&d&e\\end{alignat}",
  "\\begin{subarray}{c}a&b\\end{subarray}",
];

const optionBracketRenderParityCases = [
  "\\cfrac[a]{x}", "\\cfrac[l]{a}{b}", "\\cfrac[r]{a}{b}", "\\cfrac[l]{x}",
  "\\cfrac[ a ]{x}", "\\cfrac[a][b]{x}", "\\cfrac[]{x}", "\\cfrac[{a}]{x}",
  "\\cfrac[a]", "\\cfrac[a]x", "\\cfrac [a]{x}", "\\cfrac%c\n[a]{x}",
  "\\cfrac[l]{a}{b}^2", "\\cfrac[a]{x}_i", "\\cfrac[\\alpha]{x}",
  "\\dfrac[a]{x}", "\\frac[a]{x}", "\\tfrac[a]{x}", "\\binom[a]{x}", "\\dbinom[a]{x}",
  "\\cfrac[{a}{b}]{x}", "\\def\\a{[}\\cfrac\\a a", "\\def\\a{c}\\cfrac[\\a]{x}",
  "\\cfrac[a", "\\cfrac[\\alpha",
  "\\overbracket[a]{x}", "\\underbracket[a]{x}", "\\overbracket[l]{x}",
  "\\underbracket[l]{a}{b}", "\\overbracket[ a ]{x}", "\\overbracket[]{x}",
  "\\overbracket[a]", "\\underbracket[a]", "\\overbracket[", "\\underbracket[",
  "\\overbracket[a", "\\underbracket[a",
  "\\overbracket[a]{x}^2", "\\underbracket[a]{x}_2", "\\overbracket[a]{x}_2",
  "\\overbracket[a]{x}^2_i", "\\overbrace[a]{x}", "\\underbrace[a]{x}",
  "\\overbracket\\relax[a]{x}", "\\underbracket\\relax[a]{x}",
  "\\overbracket[\\alpha]{x}", "\\def\\a{[}\\overbracket\\a a",
  "\\overbracket%c\n[a]{x}", "\\underbracket[{a}]{x}", "\\overbracket[[]",
];

const optionBracketErrorParityCases = [
  "\\cfrac", "\\cfrac[", "\\cfrac\\unknown",
  "\\overbracket", "\\underbracket", "\\overbracket\\unknown", "\\underbracket\\unknown",
  "\\overbracket[\\unknown", "\\underbracket[\\unknown",
];

const textBoxedArgumentRenderParityCases = [
  "\\text{\\boxed x}", "\\text{a\\boxed xb}", "\\text{a\\boxed {xy}b}",
  "\\text{a\\boxed  xb}", "\\text{a\\boxed\\alpha b}", "\\text{a\\boxed\\alpha}",
  "\\text{\\boxed\\alpha}", "\\textbf{\\boxed x}", "\\textit{\\boxed y}",
  "\\texttt{\\boxed x}", "\\textsf{\\boxed x}", "\\textrm{\\boxed x}", "\\textnormal{\\boxed x}",
  "\\textmd{\\boxed x}", "\\textup{\\boxed x}", "\\emph{\\boxed x}",
  "\\text{a\\boxed x+y}", "\\text{a\\boxed 2}", "\\text{a\\boxed 1.5b}",
  "\\text{a\\boxed\\infty b}", "\\text{a\\boxed\\sum b}", "\\text{a\\boxed\\lim b}",
  "\\text{a\\boxed\\relax b}", "\\text{a\\boxed x}^2", "\\text{\\boxed x}^2",
  "\\text{\\boxed x}2", "\\text{a\\boxed{x}b}", "\\text{a\\boxed{b c}d}",
  "\\text{a\\boxed{}b}", "\\text{a\\boxed{x+y}b}", "\\text{a\\boxed{b}c}",
  "\\text{a\\boxed πb}", "\\text{a\\boxed +}", "\\text{a\\boxed --}",
  "\\text{a\\boxed\\expandafter x b}", "\\text{\\boxed\\expandafter x}",
  "\\text{a\\boxed\\{b}", "\\text{a\\boxed\\,b}", "\\text{a\\boxed\\\\b}",
  "\\text{a\\boxed\\{x}", "\\text{a\\boxed\\;x}", "\\text{a\\boxed\\alpha  b}",
  "\\text{a\\boxed\\alpha\tb}", "\\text{a\\boxed\\alpha\nb}",
  "\\text{a\\boxed\\alpha%c\nb}", "\\text{a\\boxed\\alpha %c\nb}",
  "\\text{a\\boxed x b}", "\\textbf{a\\boxed\\alpha b}",
  "\\text{a\\boxed\\pi b}", "\\text{a\\boxed\\dots b}", "\\text{a\\boxed\\# b}",
  "\\text{a\\boxed x}^2",
];

const textBoxedArgumentErrorParityCases = [
  "\\text{a\\boxed}", "\\text{\\boxed}", "\\text{a\\boxed\\show x b}",
  "\\text{a\\boxed\\frac12b}", "\\text{a\\boxed\\sqrt{x}b}",
  "\\text{a\\boxed\\operatorname{x}b}", "\\text{a\\boxed\\hat x b}",
  "\\text{a\\boxed\\unknown b}", "\\text{a\\boxed}b}",
  "\\text{a\\boxed x_y}", "\\text{a\\boxed{x}_y}", "\\text{a\\boxed x&y}",
  "\\text{a\\boxed\\@char{65}b}", "\\text{a\\boxed\\text{x}b}",
  "\\text{a\\boxed\\textbf{x}b}", "\\text{a\\boxed\\boxed x b}",
  "\\text{a\\boxed", "\\text{a\\boxed\\show x}", "\\text{a\\boxed\\unknown}",
];

const infixOperandRenderParityCases = [
  "\\atop{\\operatorname{x}}", "\\over{\\operatorname{x}}", "\\choose{\\operatorname{x}}",
  "\\brace{\\operatorname{x}}", "\\brack{\\operatorname{x}}", "\\above 1pt{\\operatorname{x}}",
  "\\sin\\over x", "{x\\over\\sin}", "{\\operatorname{x}\\over y}",
  "{\\sin\\over \\operatorname{y}}", "{\\operatorname{x}\\over\\operatorname{y}}",
  "{\\lim\\over x}", "{\\operatorname{x}\\over}", "{\\over\\operatorname{x}}",
  "{\\operatorname{x}\\choose y}", "{\\operatorname{x}\\brace y}",
  "{\\operatorname{x}\\brack y}", "{\\operatorname{x}\\atop y}",
  "\\operatorname{x}\\over y", "\\sin\\choose y", "\\sin\\atop y",
  "\\sin\\brace y", "\\sin\\brack y", "{\\sin x\\over y}",
  "{\\operatorname{x}^2\\over y}", "{\\cos+1\\over\\tan}",
  "\\log\\over\\exp", "\\operatorname*{argmax}\\over x",
  "\\operatornamewithlimits{x}\\choose y",
  "\\sin\\over\\cos", "\\lim\\over\\sin",
  "\\mod{a\\over b}", "\\mod a\\over b", "\\mod{a}\\over b",
  "\\textstyle\\mod{a\\over b}", "{\\scriptstyle\\mod a\\over b}",
  "\\set{a\\over b}", "\\set a\\over b", "\\Set{a\\over b}", "\\Set a\\over b",
  "\\set{a\\over\\operatorname{x}}", "\\Set{a\\over\\operatorname{x}}",
  "{\\scriptstyle\\set{a\\over b}}", "{\\scriptstyle\\Set{a\\over b}}",
  "{\\scriptscriptstyle\\Set{a\\over b}}",
  "\\displaystyle\\mod{a\\over b}", "\\displaystyle\\Set{a\\over b}",
  "\\frac{\\mod a}{b}", "\\frac{\\mod{a\\over b}}{c}",
  "\\mod{\\Set{a\\over b}}", "\\set{\\mod a\\over b}",
  "\\bmod\\over x", "x\\over\\bmod", "\\mod\\frac12",
  "\\frac{\\kern.1667em}{2}", "\\frac{2}{\\kern.1667em}",
  "\\frac{\\hspace{1em}}{2}", "\\frac{\\rule{1em}{1em}}{2}",
  "\\kern.1667em\\over 2", "2\\over\\kern.1667em",
  "\\kern.1667em\\over\\kern.1667em", "\\frac{a\\kern.1667em b}{c}",
  "\\scriptstyle\\frac{\\kern.1667em}{2}",
  "\\frac{\\scriptstyle\\kern.1667em}{2}",
  "x^{\\kern.1667em}", "x_{\\kern.1667em}", "x^{\\hspace{1em}}",
  "\\sqrt[\\kern.1667em]{x}", "\\overset{\\kern.1667em}{x}",
  "\\underset{\\kern.1667em}{x}", "\\stackrel{\\kern.1667em}{=}",
  "\\xrightarrow[\\kern.1667em]{x}", "\\xleftarrow{\\kern.1667em}",
  "\\scriptstyle\\mod a", "\\textstyle\\Set{a}",
  "\\frac{\\kern.1667em}{\\kern.1667em}", "\\frac{a\\kern.1667em b}{c}",
  "\\rule{1em}{1em}", "\\hspace{1em}", "\\kern1em",
];

const infixOperandErrorParityCases = [
  "\\Set\\frac12", "\\set\\frac12",
];

const notOperatorFragmentRenderParityCases = [
  "\\not{\\operatorname{x}}", "\\not\\operatorname{x}", "\\not\\sin",
  "\\not{\\sin}", "\\not\\lim", "\\not{\\lim}", "\\not\\operatorname{x}^2",
  "\\not{\\operatorname{x}^2}", "\\not{\\operatorname{x}+y}",
  "\\not{\\sin x}", "x\\not\\sin y", "\\not\\operatorname{x}y",
  "\\not\\sin^2 x", "\\not{\\sin^2 x}", "a\\not\\sin b",
  "\\not\\operatorname*{argmax}", "\\not\\operatornamewithlimits{x}",
  "\\not\\log", "\\not\\exp", "\\not\\cos", "{\\not\\sin}", "\\not{\\operatorname{x}}^2",
  "\\not\\operatorname{x}\\limits", "\\not{\\lim\\limits}",
  "\\not x", "\\not{x}", "\\not\\le", "\\not\\sum", "\\not{\\sum}",
  "\\not\\alpha", "\\not\\frac12",
];
const notOperatorFragmentErrorParityCases = ["\\not\\unknown"];

const tableRowBreakInlineEnvironments = [
  ["array}{c", "array"], ["darray}{c", "darray"], ["matrix", "matrix"],
  ["pmatrix", "pmatrix"], ["smallmatrix", "smallmatrix"], ["aligned", "aligned"],
  ["gathered", "gathered"], ["cases", "cases"], ["subarray}{c", "subarray"],
  ["alignedat}{1", "alignedat"],
];
const tableRowBreakRowBodies = [
  "a\\\\b", "a\\\\*b", "a\\\\*[2pt]b", "a\\\\* b", "a\\\\**b", "a\\\\*", "\\\\*a",
  "a\\\\ [2pt]b", "a\\\\\t[2pt]b", "a\\\\\n[2pt]b", "a\\\\%c\n[2pt]b",
  "a\\\\%c\n [2pt]b", "a\\\\%c\r\n[2pt]b", "a\\\\%c\r\n [2pt]b",
  "a\\\\%c\n% d\n[2pt]b", "a\\\\%c\n% d\n [2pt]b",
  "a\\\\[2pt]b", "a\\\\ [2pt] b", "a\\\\*b\\\\*c", "a\\\\*b\\\\c",
  "a\\\\%c\nb", "a\\\\%\nb", "a\\\\\r\n[2pt]b",
  "\\hline a\\\\*b", "a\\\\*b\\\\\\hline",
];
const tableRowBreakRenderParityCases = [];
for (const [env, name] of tableRowBreakInlineEnvironments) {
  for (const body of tableRowBreakRowBodies) {
    tableRowBreakRenderParityCases.push(`\\begin{${env}}${body}\\end{${name}}`);
  }
  if (name !== "subarray") {
    for (const body of ["a&b\\\\*c&d", "a&b\\\\ [2pt]c&d", "a&b\\\\*c&d\\\\*e&f"]) {
      tableRowBreakRenderParityCases.push(`\\begin{${env}}${body}\\end{${name}}`);
    }
  }
}
tableRowBreakRenderParityCases.push(
  "\\substack{a\\\\*b}", "\\substack{a\\\\*[2pt]b}", "\\substack{a\\\\ [2pt]b}",
  "\\substack{a\\\\%c\n[2pt]b}", "\\substack{a\\\\%c\n [2pt]b}",
  "\\substack{a\\\\* b}", "\\substack{a\\\\ [2pt] b}",
  "\\substack{a\\cr b}", "\\substack{\\cr}", "\\substack{a\\cr}",
  "\\def\\crcr{x}\\crcr", "\\newcommand{\\crcr}{x}\\crcr",
  "\\def\\crcr{x}\\begin{array}{c}\\crcr\\end{array}",
  "\\def\\crcr{x}\\begin{matrix}a\\crcr b\\end{matrix}",
  "\\def\\crcr{x}\\substack{\\crcr}", "\\let\\crcr\\alpha\\crcr",
);

const tableRowBreakDisplayEnvironments = [
  ["align", "align"], ["align*", "align*"], ["alignat}{1", "alignat"],
  ["alignat*}{1", "alignat*"], ["split", "split"], ["equation", "equation"],
];
const tableRowBreakDisplayParityCases = [];
for (const [env, name] of tableRowBreakDisplayEnvironments) {
  const bodies = name === "equation"
    ? ["a\\\\*b", "a\\\\ [2pt]b", "a\\\\%c\n [2pt]b", "a\\\\[2pt]b"]
    : ["a\\\\*b", "a\\\\ [2pt]b", "a\\\\%c\n[2pt]b", "a\\\\%c\n [2pt]b",
      "a&b\\\\*c&d", "a&b\\\\ [2pt]c&d"];
  for (const body of bodies) {
    tableRowBreakDisplayParityCases.push(`\\begin{${env}}${body}\\end{${name}}`);
  }
}
tableRowBreakDisplayParityCases.push(
  "\\begin{CD}A\\\\*B\\end{CD}", "\\begin{CD}A\\\\*B\\cr C\\end{CD}",
  "\\begin{CD}A\\\\ [2pt]B\\end{CD}", "\\begin{CD}A%c\n\\\\B\\end{CD}",
  "\\begin{CD}A\\cr B\\end{CD}", "\\begin{CD}A\\\\B\\end{CD}",
);

const tableRowBreakErrorParityCases = [];
for (const [env, name] of tableRowBreakInlineEnvironments) {
  for (const body of ["a\\crcr b", "a\\crcr", "\\crcr a", "\\crcr"]) {
    tableRowBreakErrorParityCases.push([`\\begin{${env}}${body}\\end{${name}}`, false]);
  }
}
for (const [env, name] of tableRowBreakDisplayEnvironments) {
  for (const body of ["a\\crcr b", "a\\crcr", "\\crcr a", "\\crcr"]) {
    tableRowBreakErrorParityCases.push([`\\begin{${env}}${body}\\end{${name}}`, true]);
  }
}
tableRowBreakErrorParityCases.push(
  ["\\begin{CD}A\\crcr B\\end{CD}", true],
  ["\\begin{CD}A\\crcr\\end{CD}", true],
  ["\\substack{a\\crcr b}", false],
  ["\\substack{\\crcr}", false],
  ["\\text{a\\crcr b}", false],
);

const colorCommentRenderParityCases = [];
{
  const colors = [
    "%c\nred", "re%c\nd", "red%c\n", "%c\n#abc", "#a%c\nbc", "#aabb%c\ncc",
    "#aabbcc%c\ndd", "%c\nblue%c\n", "AABB%c\nCC", "red%c\r\n", "%c\n#abcd",
  ];
  const contexts = [
    (c) => `\\textcolor{${c}}{x+y}`,
    (c) => `\\color{${c}}x+y`,
    (c) => `\\color{${c}}{x+y}a`,
    (c) => `\\colorbox{${c}}{a b}`,
    (c) => `\\fcolorbox{${c}}{blue}{x}`,
    (c) => `\\fcolorbox{red}{${c}}{x}`,
    (c) => `{\\color{${c}}a}b`,
    (c) => `\\frac{\\textcolor{${c}}{x}}{2}`,
    (c) => `x^{\\textcolor{${c}}{y}}`,
    (c) => `\\operatorname{\\textcolor{${c}}{x}y}`,
    (c) => `\\text{a\\textcolor{${c}}{b}c}`,
    (c) => `\\textbf{a\\textcolor{${c}}{b}c}`,
    (c) => `\\texttt{a\\color{${c}}b c}`,
    (c) => `\\text{a\\color{${c}}b c}`,
    (c) => `\\begin{matrix}\\textcolor{${c}}{x}&y\\end{matrix}`,
  ];
  for (const color of colors) for (const context of contexts) {
    colorCommentRenderParityCases.push(context(color));
  }
}

const colorCommentErrorParityCases = [
  "\\textcolor{%c\n}{x}", "\\textcolor{re%c\n d}{x}", "\\textcolor{red%c\n",
  "\\color{%c\n}x", "\\colorbox{%c\n}{x}", "\\fcolorbox{%c\n}{blue}{x}",
  "\\fcolorbox{red}{%c\n}{x}", "\\text{a\\textcolor{%c\n}{b}c}",
  "\\textcolor{rgb%c\n(1,2,3)}{x}", "\\textcolor{#a%c\nzz}{x}",
  "\\textcolor{red!%c\n}{x}", "\\textcolor{{red}%c\n}{x}",
  "\\color{%c\n}", "\\textcolor{gr%c\reen}{x}",
  "\\text{a\\textcolor{gr%c\reen}{b}c}", "\\colorbox{gr%c\reen}{a b}",
  "\\fcolorbox{red}{gr%c\reen}{x}", "\\text{a\\color{gr%c\reen}b c}",
];

const bracedLengthRenderParityCases = [];
{
  const sizes = [
    "1%c\nem", "1em%c\n", "1em x", "{{1em}}", "1ptx", "\\relax1em", "1em\\relax",
    "{\\relax1em}", "\\relax 1em", "1%c\nem%c\n", "%c\n1em", "1.2.3em", "..5em",
    "1em%c\nx",
  ];
  for (const command of ["\\kern", "\\mkern", "\\hskip", "\\mskip"]) {
    for (const size of sizes) {
      bracedLengthRenderParityCases.push(
        `${command}{${size}}x`, `a${command}{${size}}b`,
        `\\frac{${command}{${size}}}{2}`, `x^{${command}{${size}}}`,
        `\\text{a ${command}{${size}} b}`,
      );
    }
  }
  for (const [width, height] of [
    ["", "1ptx"], ["1em x", "2pt"], ["{{1em}}", "1pt%c\n"], ["\\relax1em", "2pt"],
    ["1%c\nem", "2pt"], ["1pt", "1em%c\n"], ["1.2.3pt", "2pt"], ["", "1pt%c\n"],
    ["1em", ""], ["1%c\nem", "1%c\npt"], ["..5pt", "2pt"],
  ]) {
    bracedLengthRenderParityCases.push(
      `\\rule{${width}}{${height}}x`, `a\\rule{${width}}{${height}}b`,
      `\\text{a\\rule{${width}}{${height}}b}`,
    );
  }
  for (const shift of [
    "1ptx", "1em x", "{{1pt}}", "{\\relax1pt}", "\\relax1pt", "1%c\npt",
    "1.2.3pt", "..5pt", "1pt%c\n",
  ]) {
    bracedLengthRenderParityCases.push(
      `\\rule[${shift}]{1em}{2pt}`, `\\rule[${shift}]{1em}{2pt}x`,
      `\\text{a\\rule[${shift}]{1em}{2pt}b}`,
    );
  }
  for (const dy of [
    "1em x", "{{1em}}", "1ptx", "1%c\nem", "1em%c\n", "\\relax1em",
    "1em\\relax", "{\\relax1em}", "1.2.3em", "..5em", "%c\n1em",
  ]) {
    bracedLengthRenderParityCases.push(
      `\\raisebox{${dy}}{x}`, `\\raisebox{${dy}}{x}^2`,
      `\\text{a\\raisebox{${dy}}{b}c}`, `\\frac{\\raisebox{${dy}}{x}}{2}`,
    );
  }
  bracedLengthRenderParityCases.push(
    "\\kern{}", "\\kern{%c\n}", "\\mkern{%c\n}", "\\hskip{%c\n}", "\\mskip{%c\n}",
  );
}

const bracedLengthErrorParityCases = [
  "\\kern{ }", "\\kern{1zz}", "\\kern{1}", "\\kern", "\\kern{1em",
  "\\mkern{ }", "\\mkern{1zz}", "\\hskip{ }", "\\hskip{1zz}",
  "\\mskip{ }", "\\mskip{1zz}", "\\kern{\\char49em}", "\\kern{\\text{zz}}",
  "\\rule{ }{1pt}", "\\rule{1pt}{ }", "\\rule[]{1pt}{2pt}", "\\rule[ ]{1pt}{2pt}",
  "\\rule[1zz]{1em}{2pt}", "\\rule{\\char49em}{}", "\\rule{1pt}{1zz}",
  "\\rule{1pt}{2pt", "\\rule[1pt{1em}{2pt}", "\\rule[1pt",
  "\\raisebox{ }{x}", "\\raisebox{1zz}{x}", "\\raisebox{\\char49em}{x}",
  "\\raisebox{1em}", "\\text{a\\kern{ }b}", "\\text{a\\rule{ }{1pt}b}",
  "\\text{a\\raisebox{1zz}{b}c}",
];

const monospaceVerbRenderParityCases = [
  "\\texttt{a\\verb|b c|d}", "\\texttt{a\\verb*|b c|d}", "\\texttt{x{}\\verb|a|y}",
  "\\texttt{a\\verb|b c|d}^2", "\\frac{\\texttt{a\\verb|b|d}}{2}",
  "\\text{a\\texttt{b\\verb|c|d}e}", "\\textbf{\\texttt{a\\verb|b|d}}",
  "\\texttt{a\\verb|b|d\\verb*|e f|g}", "\\texttt{\\verb||}",
  "\\texttt{a\\verb|<>&|b}", "\\texttt{a\\verb|--|b}", "\\texttt{a\\verb|a{b}|d}",
  "\\text{\\texttt{a\\verb|b|c}d}", "\\textbf{a\\texttt{b\\verb|c|d}e}",
  "\\texttt{\\text{a}\\verb|b|}", "\\texttt{a\\verb+|x+|y}",
  "\\texttt{\\verb|a b|}", "\\texttt{a  b\\verb|c  d|e}",
  "\\texttt{a--b\\verb|c--d|e}", "\\texttt{a\\verb|b\\relax c|d}",
  "\\texttt{a\\verb|b%c|d}", "\\texttt{\\verb|a|\\verb|b|}",
  "\\texttt{\\verb||\\verb||}", "\\texttt{a\\verb||b}", "\\texttt{\\verb||b}",
  "\\texttt{\\verb||\\verb*||}", "\\texttt{a\\verb||}",
  "\\text{\\verb||}", "\\textbf{\\verb||}", "\\frac{\\texttt{\\verb||}}{2}",
  "\\texttt{\\verb||}^2",
];

const monospaceVerbErrorParityCases = [
  "\\texttt{\\verb}", "\\texttt{a\\verb|b", "\\texttt{a\\verb|b\nc|d}",
  "\\texttt{\\verb*|b}",
];

const alignedRuleOnlyRenderParityCases = [];
{
  const bodies = [
    "\\hline", "\\hline ", "\\hdashline", "\\hline\\hline", "\\hline\\hdashline",
    "\\hline%c\n", "\\hline %c\n", "\\hline\\hline\\hline",
  ];
  for (const [env, arg, name] of [
    ["aligned", "", "aligned"], ["gathered", "", "gathered"],
    ["alignedat", "{1}", "alignedat"], ["alignedat", "{2}", "alignedat"],
  ]) {
    for (const body of bodies) {
      alignedRuleOnlyRenderParityCases.push(`\\begin{${env}}${arg}${body}\\end{${name}}`);
    }
  }
}

const alignedRuleOnlyDisplayParityCases = [];
{
  const bodies = [
    "\\hline", "\\hline ", "\\hdashline", "\\hline\\hline", "\\hline\\hdashline",
    "\\hline%c\n", "\\hline %c\n", "\\hline\\hline\\hline",
  ];
  for (const [env, arg, name] of [
    ["align", "", "align"], ["align*", "", "align*"],
    ["gather", "", "gather"], ["gather*", "", "gather*"],
    ["split", "", "split"], ["equation", "", "equation"],
    ["equation*", "", "equation*"], ["alignat", "{1}", "alignat"],
    ["alignat*", "{1}", "alignat*"],
  ]) {
    for (const body of bodies) {
      alignedRuleOnlyDisplayParityCases.push(`\\begin{${env}}${arg}${body}\\end{${name}}`);
    }
  }
}

const spacingExpansionRenderParityCases = [];
{
  const sizes = [
    "\\,", "\\thinspace", "\\quad", "\\qquad", "\\enspace", "\\enskip",
    "\\medspace", "\\thickspace", "\\negthinspace", "\\negmedspace", "\\negthickspace",
    "\\:", "\\;", "\\!", "\\>",
    "x\\,y", "1\\,em", "\\,1em", "1em\\,", "2\\,", "\\,\\,", "\\thinspace\\quad",
    "\\thinspace x", "x\\thinspace 2em", "\\, 2pt",
    "\\char49 2pt", "\\@char{49} 2pt", "\\relax1em", "1em\\relax",
    "\\relax 1em", "{\\relax1em}", "1em%c\nx", "1em%c\n", "%c\n1em", "1%c\nem",
    "\\mskip+3mu", "\\hskip1em", "\\kern1em", "\\text{1em}",
    "1.2.3em", "..5em", ".5em", "0pt", "-1.5mu", "+2pt", "1 em",
    "{1em}", "{{1em}}", "{1pt}{2pt}",
  ];
  for (const size of sizes) {
    for (const command of ["\\kern", "\\mkern", "\\hskip", "\\mskip"]) {
      spacingExpansionRenderParityCases.push(`${command}{${size}}x`);
    }
    spacingExpansionRenderParityCases.push(
      `a\\kern{${size}}b`, `\\frac{\\kern{${size}}}{2}`, `x^{\\kern{${size}}}`,
      `\\text{a \\kern{${size}} b}`,
      `\\rule{${size}}{1pt}x`, `\\rule{1pt}{${size}}x`, `\\rule[${size}]{1pt}{1pt}x`,
      `\\raisebox{${size}}{x}`, `\\text{a\\raisebox{${size}}{b}c}`,
      `\\genfrac{(}{)}{${size}}{}{a}{b}`,
    );
  }
  for (const size of [
    "\\,", "\\thinspace", "\\enspace", "\\enskip", "\\negmedspace", "\\negthickspace",
    "1em x", "1em\\relax", "\\thinspace x", "\\,2pt", "\\char49 2pt", "\\relax1em",
  ]) {
    spacingExpansionRenderParityCases.push(
      `\\def\\a{${size}}\\kern{\\a}x`,
      `\\def\\a{${size}}\\rule{\\a}{1pt}x`,
      `\\def\\a{${size}}\\raisebox{\\a}{x}`,
      `\\def\\a{${size}}\\genfrac{(}{)}{\\a}{}{a}{b}`,
    );
  }
  for (const size of ["\\,", "\\thinspace", "\\enspace", "\\,2pt"]) {
    spacingExpansionRenderParityCases.push(
      `\\text{a\\rule{${size}}{1pt}b}`, `\\text{a\\rule{1pt}{${size}}b}`,
      `\\raisebox{${size}}{x}^2`, `\\frac{\\raisebox{${size}}{x}}{2}`,
    );
  }
}

const hspaceMacroRenderParityCases = [];
{
  const args = [
    "1em", "1em x", "1em  x", "1em%c\nx", "1em%c\n", "1em%c\n x",
    "{{1em}}", "{{1em}{2em}}", "{{}{1em}}", "{1 pt}", "{ 1em }", "{1em }",
    "1em\\relax", "1em\\show x", "1em\\,", "0pt", "-1pt", "+1mu", ".5em",
    "1em%c\r\nx", "1em}{2em",
  ];
  for (const arg of args) {
    for (const command of ["\\hspace", "\\hspace*"]) {
      hspaceMacroRenderParityCases.push(
        `${command}{${arg}}x`, `a${command}{${arg}}b`,
        `\\frac{${command}{${arg}}}{2}`, `x^{${command}{${arg}}}`,
        `\\text{a ${command}{${arg}} b}`, `\\textbf{a${command}{${arg}}b}`,
        `{\\scriptstyle${command}{${arg}}}`,
        `\\begin{matrix}${command}{${arg}}&b\\end{matrix}`,
      );
    }
  }
  for (const arg of ["1em", "1em x", "{{1em}}", "{{1em}{2em}}", "1em%c\nx", "{1 pt}"]) {
    for (const command of ["\\hspace", "\\hspace*"]) {
      hspaceMacroRenderParityCases.push(`\\operatorname{a${command}{${arg}}b}`);
    }
  }
  for (const arg of [
    "1em", "1em x", "1em%c\nx", "1em\\relax", "1em\\,", "0pt", "-1pt", "+1mu", ".5em",
  ]) {
    hspaceMacroRenderParityCases.push(
      `\\def\\a{${arg}}\\hspace{\\a}x`, `\\def\\a{${arg}}\\hspace*{\\a}x`,
    );
  }
}

const spacingExpansionErrorParityCases = [];
{
  const sizes = [
    "\\char49em", "\\char\"31em", "\\char'61em", "\\char`x", "\\@char{49}em",
    "1\\relax em", "\\relax", "\\alpha", "\\frac12", "1e m", "{}", " ", "\\ ",
  ];
  for (const size of sizes) {
    for (const command of ["\\kern", "\\mkern", "\\hskip", "\\mskip"]) {
      spacingExpansionErrorParityCases.push(`${command}{${size}}x`);
    }
    spacingExpansionErrorParityCases.push(
      `\\frac{\\kern{${size}}}{2}`, `x^{\\kern{${size}}}`, `\\text{a \\kern{${size}} b}`,
      `\\rule{${size}}{1pt}x`, `\\rule{1pt}{${size}}x`, `\\rule[${size}]{1pt}{1pt}x`,
      `\\raisebox{${size}}{x}`, `\\text{a\\raisebox{${size}}{b}c}`,
      `\\genfrac{(}{)}{${size}}{}{a}{b}`,
    );
  }
  for (const size of ["\\char49em", "1\\relax em", "\\relax", "\\alpha"]) {
    spacingExpansionErrorParityCases.push(
      `\\def\\a{${size}}\\kern{\\a}x`, `\\def\\a{${size}}\\rule{\\a}{1pt}x`,
      `\\def\\a{${size}}\\raisebox{\\a}{x}`, `\\def\\a{${size}}\\genfrac{(}{)}{\\a}{}{a}{b}`,
    );
  }
}

const hspaceMacroErrorParityCases = [];
{
  const args = [
    "\\thinspace", "\\quad", "\\enspace", "\\enskip", "\\negmedspace", "\\negthickspace",
    "\\relax1em", "\\relax", "1\\,em", "\\,1em", "\\char49em", "\\char49 2pt",
    "1.2.3em", "..5em", ".", "+", "-", "", " ", "\\unknown", "\\frac12", "\\text{1em}",
    "1\\relax em",
  ];
  for (const arg of args) {
    for (const command of ["\\hspace", "\\hspace*"]) {
      hspaceMacroErrorParityCases.push(`${command}{${arg}}x`, `a${command}{${arg}}b`);
    }
  }
  for (const arg of ["1.2.3em", "..5em", "\\relax1em", "1\\,em", "\\char49em", "\\unknown", "", " "]) {
    for (const command of ["\\hspace", "\\hspace*"]) {
      hspaceMacroErrorParityCases.push(
        `\\frac{${command}{${arg}}}{2}`, `\\text{a ${command}{${arg}} b}`,
        `\\textbf{a${command}{${arg}}b}`, `\\operatorname{a${command}{${arg}}b}`,
        `\\begin{matrix}${command}{${arg}}x&y\\end{matrix}`,
      );
    }
  }
}

const macroBracedSizeRenderParityCases = [];
{
  const bodies = ["{{1em}}", "{{{1em}}}", "{1em}", "{{1em}{2em}}", "1em x", "1em"];
  for (const body of bodies) {
    macroBracedSizeRenderParityCases.push(
      `\\def\\a{${body}}\\kern{\\a}x`,
      `\\def\\a{${body}}\\mkern{\\a}x`,
      `\\def\\a{${body}}\\hskip{\\a}x`,
      `\\def\\a{${body}}\\mskip{\\a}x`,
      `\\def\\a{${body}}\\rule{\\a}{1pt}x`,
      `\\def\\a{${body}}\\rule{1pt}{\\a}x`,
      `\\def\\a{${body}}\\rule[1pt]{\\a}{2pt}x`,
      `\\def\\a{${body}}\\raisebox{\\a}{x}`,
      `\\def\\a{${body}}\\genfrac{(}{)}{\\a}{a}{b}{c}`,
      `\\def\\a{${body}}\\hspace{{\\a}}x`,
      `\\def\\a{${body}}\\hspace*{{\\a}}x`,
      `\\def\\a{${body}}\\@hspace{{\\a}}x`,
      `\\def\\a{${body}}\\text{a\\kern{\\a}b}`,
      `\\def\\a{${body}}\\frac{\\kern{\\a}}{2}`,
      `\\def\\a{${body}}\\text{a\\raisebox{\\a}{b}c}`,
    );
  }
  for (const body of ["{{1em}}", "{{{1em}}}", "1em x", "{1em}"]) {
    macroBracedSizeRenderParityCases.push(
      `\\def\\g#1{\\kern{#1}}\\def\\a{${body}}\\g{\\a}x`,
      `\\def\\g#1{\\hspace{{#1}}}\\def\\a{${body}}\\g{\\a}x`,
    );
  }
  macroBracedSizeRenderParityCases.push("\\def\\a{{{1em}}}\\kern{%c\n\\a}x");
}

const macroBracedSizeErrorParityCases = [];
{
  const bodies = [
    "{{1em}}", "{{{1em}}}", "{{1em}{2em}}", "{{}{1em}}", "{{1pt}}",
    "{1em}", "{1pt}", "{{1em}{2em}}{3em}", "{{1em}} x", " {1em}",
    "{{1em}} ", "%c\n{1em}",
  ];
  const singles = [
    "\\kern\\a x", "\\mkern\\a x", "\\hskip\\a x", "\\mskip\\a x",
    "\\rule\\a{1pt}x", "\\rule{1pt}\\a x", "\\rule[1pt]\\a{2pt}x",
    "\\rule[1pt]{1pt}\\a x", "\\raisebox\\a{x}", "\\above\\a x",
    "\\hspace\\a x", "\\hspace*\\a x", "\\@hspace\\a x", "\\@hspacer\\a x",
    "\\hspace{\\a}x", "\\hspace*{\\a}x",
    "\\text{a\\hspace{\\a}b}", "\\textbf{a\\hspace*{\\a}b}",
    "\\operatorname{a\\hspace{\\a}b}", "\\frac{\\hspace{\\a}}{2}",
    "x^{\\hspace{\\a}}", "\\begin{matrix}\\hspace{\\a}&b\\end{matrix}",
    "\\frac{\\kern\\a}{2}", "x^{\\kern\\a}", "\\text{a\\kern\\a b}",
    "\\frac{\\rule\\a{1pt}}{2}", "\\text{a\\rule\\a{1pt}b}",
    "\\text{a\\raisebox\\a{b}c}",
  ];
  for (const body of bodies) {
    for (const single of singles) {
      macroBracedSizeErrorParityCases.push(`\\def\\a{${body}}${single}`);
    }
  }
  const wrappers = [
    (cmd) => `\\kern${cmd}x`, (cmd) => `\\mkern${cmd}x`,
    (cmd) => `\\hskip${cmd}x`, (cmd) => `\\mskip${cmd}x`,
    (cmd) => `\\rule${cmd}{1pt}x`, (cmd) => `\\rule{1pt}${cmd}x`,
    (cmd) => `\\raisebox${cmd}{x}`, (cmd) => `\\above${cmd} x`,
    (cmd) => `\\hspace{${cmd}}x`, (cmd) => `\\hspace*{${cmd}}x`,
    (cmd) => `\\genfrac{(}{)}${cmd}{a}{b}{c}`,
  ];
  for (const body of ["{{1em}}", "{{{1em}}}", "{{1em}{2em}}", "{1em}", " {1em}"]) {
    for (const wrapper of wrappers) {
      macroBracedSizeErrorParityCases.push(
        `\\def\\g#1{${wrapper("#1")}}\\def\\a{${body}}\\g{\\a}`,
      );
    }
  }
  macroBracedSizeErrorParityCases.push(
    "\\def\\a{{{1em}}}\\def\\b{\\a}\\kern\\b x",
    "\\def\\a{{{1em}}}\\def\\b{\\a}\\hspace{\\b}x",
    "\\def\\a{{{1em}}}\\def\\b#1{#1}\\b{\\a}\\kern\\b x",
    "\\def\\a{{{1em}}}\\edef\\b{\\a}\\kern\\b x",
    "\\def\\a{{{1em}}}\\edef\\b{\\a}\\hspace{\\b}x",
    "\\def\\a{{{1em}}}\\let\\b=\\a\\kern\\b x",
    "\\def\\a{{{1em}}}\\let\\b=\\a\\hspace{\\b}x",
    "\\def\\a{\\delta{1em}}\\kern\\a x",
    "\\def\\a{\\relax{1em}}\\kern\\a x",
    "\\def\\a{ {1em}}\\kern\\a x",
    "\\def\\a{ {1em}}\\hspace{\\a}x",
    "\\def\\a{%c\n{1em}}\\kern\\a x",
    "\\def\\a{%c\n{1em}}\\hspace{\\a}x",
    "\\def\\a{{{1em}}}\\kern\\a\\a x",
    "\\def\\a{{{1em}}}\\kern \\a x",
    "\\def\\a{{{1em}}}\\kern  \\a x",
  );
}

const rawUrlSpacingMacroParityCases = [];
{
  const bodies = [
    "a\\,b", "a\\, b", "a\\thinspace b", "a\\enspace b", "a\\enskip b",
    "a\\negmedspace b", "a\\negthickspace b", "a\\:b", "a\\;b", "a\\!b", "a\\>b",
    "a\\,b\\,c", "\\,", "a\\,b\\enspace c",
  ];
  for (const body of bodies) {
    rawUrlSpacingMacroParityCases.push(
      `\\url{${body}}`, `\\text{\\url{${body}}}`, `\\text{a\\url{${body}}b}`,
      `\\href{${body}}{x}`, `\\text{\\href{${body}}{x}}`,
      `\\includegraphics{${body}.png}`,
    );
  }
  for (const body of [
    "\\,", "\\enspace", "\\enskip", "\\negmedspace", "\\negthickspace",
    "\\thinspace", "\\:", "{1em}", "a b", "a\\,b",
  ]) {
    rawUrlSpacingMacroParityCases.push(
      `\\def\\a{${body}}\\url{a\\a b}`,
      `\\def\\a{${body}}\\text{a\\url{a\\a b}b}`,
      `\\def\\a{${body}}\\href{a\\a b}{x}`,
      `\\def\\a{${body}}\\includegraphics{a\\a b.png}`,
      `\\def\\g#1{#1}\\def\\a{${body}}\\url{a\\g{\\a} b}`,
    );
  }
}

const unbracedSizeRenderParityCases = [];
{
  const plainBodies = ["1pt", "1em", ".5em", "1.2pt", "+1pt", "-1pt", "1mu", " 1pt", "1pt ", "0pt"];
  for (const body of plainBodies) {
    unbracedSizeRenderParityCases.push(
      `\\def\\a{${body}}\\raisebox\\a[2pt]{x}`,
      `\\def\\a{${body}}\\raisebox\\a 2pt{x}`,
      `\\def\\a{${body}}\\rule\\a1pt x`,
      `\\def\\a{${body}}\\text{\\raisebox\\a[2pt]{x}}`,
      `\\def\\a{${body}}\\text{\\rule\\a1pt x}`,
      `\\def\\a{${body}}\\frac{\\raisebox\\a 2pt{x}}{2}`,
      `\\def\\a{${body}}x^{\\raisebox\\a[2pt]{x}}`,
      `\\def\\a{${body}}\\begin{matrix}\\raisebox\\a[2pt]{x}&y\\end{matrix}`,
    );
  }
  const junkBodies = ["1pt 2pt", "1ptx", "1pt\\relax"];
  for (const body of junkBodies) {
    unbracedSizeRenderParityCases.push(
      `\\def\\a{${body}}\\raisebox\\a{x}`,
      `\\def\\a{${body}}\\rule\\a{1pt}x`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{0}{a}{b}`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{a}{b}{c}`,
      `\\def\\a{${body}}\\text{\\raisebox\\a{x}}`,
      `\\def\\a{${body}}\\text{\\rule\\a{1pt}x}`,
      `\\def\\a{${body}}\\frac{\\genfrac{(}{)}\\a{0}{a}{b}}{2}`,
    );
  }
  unbracedSizeRenderParityCases.push(
    "\\raisebox1pt[2pt]{x}", "\\raisebox 1pt [2pt] {x}", "\\raisebox1pt 2pt{x}",
    "\\raisebox{1pt}1pt x", "\\rule1pt1pt x", "\\rule 1pt 1pt x", "\\rule{1pt}1pt x",
    "\\rule[1pt]1pt 1pt x", "\\rule[1pt] 1pt 1pt x", "\\genfrac{(}{)}1ptx{2}{a}{b}",
    "\\genfrac{(}{)}1pt2{0}{a}{b}", "\\genfrac{(}{)}1pt\\relax{0}{a}{b}",
    "\\genfrac{(}{)}1pt 2{0}{a}{b}", "\\text{\\rule1pt1pt x}",
    "\\text{\\raisebox1pt[2pt]{x}}", "\\frac{\\rule1pt1pt x}{2}",
    "\\def\\a{1pt\\relax}\\genfrac{(}{)}\\a2{a}{b}",
  );
}

const unbracedSizeErrorParityCases = [];
{
  const plainBodies = ["1pt", "1em", ".5em", "1.2pt", "+1pt", "-1pt", "1mu", " 1pt", "1pt ", "0pt"];
  for (const body of plainBodies) {
    unbracedSizeErrorParityCases.push(
      `\\def\\a{${body}}\\raisebox\\a{x}`,
      `\\def\\a{${body}}\\text{\\raisebox\\a{x}}`,
      `\\def\\a{${body}}\\frac{\\raisebox\\a{x}}{2}`,
      `\\def\\a{${body}}x^{\\raisebox\\a{x}}`,
      `\\def\\a{${body}}\\rule\\a{1pt}x`,
      `\\def\\a{${body}}\\text{\\rule\\a{1pt}x}`,
      `\\def\\a{${body}}\\frac{\\rule\\a{1pt}x}{2}`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{0}{a}{b}`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{a}{b}{c}`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a2{a}{b}`,
      `\\def\\a{${body}}\\text{\\genfrac{(}{)}\\a{0}{a}{b}}`,
    );
  }
  const invalidBodies = ["x", "1p", "\\alpha", "{1pt}", "{{1pt}}", "\\,", "\\relax1pt", "pt", "1", ".", "+"];
  for (const body of invalidBodies) {
    unbracedSizeErrorParityCases.push(
      `\\def\\a{${body}}\\raisebox\\a{x}`,
      `\\def\\a{${body}}\\raisebox\\a[2pt]{x}`,
      `\\def\\a{${body}}\\rule\\a1pt x`,
      `\\def\\a{${body}}\\rule\\a{1pt}x`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{0}{a}{b}`,
      `\\def\\a{${body}}\\genfrac{(}{)}\\a{a}{b}{c}`,
    );
  }
  unbracedSizeErrorParityCases.push(
    "\\raisebox1pt{x}", "\\rule1pt{1pt}x", "\\genfrac{(}{)}1pt{a}{b}{c}",
    "\\raisebox 1pt {x}", "\\rule 1pt {1pt}x", "\\genfrac{(}{)}1pt{0}{a}{b}",
    "\\def\\a#1{1#1}\\raisebox\\a{pt}{x}", "\\def\\a#1{1#1}\\rule\\a{pt}{1pt}x",
    "\\def\\a#1{1#1}\\genfrac{(}{)}\\a{pt}{a}{b}{c}",
    "\\def\\a{1pt}\\def\\b{\\a}\\raisebox\\b{x}",
    "\\def\\a{1pt}\\def\\b{\\a}\\rule\\b{1pt}x",
    "\\def\\a{1pt}\\def\\b{\\a}\\genfrac{(}{)}\\b{a}{b}{c}",
    "\\def\\a{1pt}\\edef\\b{\\a}\\raisebox\\b{x}",
    "\\def\\a{1pt}\\let\\b=\\a\\rule\\b{1pt}x",
    "\\def\\a{1pt}\\raisebox\\a%c\n{x}",
    "\\def\\a{1pt}\\rule\\a%c\n{1pt}x",
    "\\def\\a{1pt}\\genfrac{(}{)}\\a%c\n{a}{b}{c}",
  );
}

const macroSizeStackRenderParityCases = [];
{
  const bodies = ["1ptx", "1pt 2pt", "1pt+2pt", "1ptpt", "1pt\\relax", "1pt", "1pt "];
  const wrappers = [
    (a, b) => `\\raisebox${a}${b}{x}`,
    (a, b) => `\\raisebox${a}${b}[2pt]{x}`,
    (a, b) => `\\raisebox${a}${b} y`,
    (a, b) => `\\raisebox${a}${b}{2em}{x}`,
    (a, b) => `\\genfrac{(}{)}${a}${b}{0}{a}{b}`,
    (a, b) => `\\genfrac{(}{)}${a}${b}{a}{b}{c}`,
    (a, b) => `\\genfrac{(}{)}${a}${b}2{a}{b}`,
    (a, b) => `\\text{\\raisebox${a}${b}{x}}`,
    (a, b) => `\\frac{\\genfrac{(}{)}${a}${b}{0}{a}{b}}{2}`,
    (a, b) => `x^{\\raisebox${a}${b}{x}}`,
  ];
  for (const body of bodies) {
    const def = `\\def\\a{${body}}`;
    for (const wrap of wrappers) {
      macroSizeStackRenderParityCases.push(def + wrap("\\a", "\\a"));
      macroSizeStackRenderParityCases.push(`\\def\\b{2em}${def}` + wrap("\\a", "\\b"));
    }
    macroSizeStackRenderParityCases.push(
      `\\def\\b{${body}}\\def\\a{\\b}\\raisebox\\a\\a{x}`,
      `\\def\\b{${body}}\\def\\a{\\b}\\genfrac{(}{)}\\a\\a{0}{a}{b}`,
    );
  }
  macroSizeStackRenderParityCases.push(
    "\\def\\a{1ptx}\\raisebox\\a\\a{\\a}",
    "\\def\\a{1ptx}\\raisebox\\a\\a\\a",
    "\\def\\a{1ptx}\\raisebox\\a\\noexpand\\a{x}",
    "\\def\\a{1ptx}\\raisebox\\a\\expandafter\\a{x}",
    "\\def\\a{1ptx}\\raisebox\\a\\show\\a{x}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\relax{0}{a}{b}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\noexpand\\a{0}{a}{b}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\expandafter\\a{0}{a}{b}",
    "\\def\\a{1pt\\relax}\\raisebox\\a\\a x",
    "\\def\\a{1pt\\relax}\\genfrac{(}{)}\\a\\a2{a}{b}",
  );
}

const macroSizeStackErrorParityCases = [];
{
  const bodies = ["1pt{x}", "x", "1p", "{1pt}", "\\,"];
  for (const body of bodies) {
    const def = `\\def\\a{${body}}`;
    macroSizeStackErrorParityCases.push(
      `${def}\\raisebox\\a\\a{x}`,
      `\\def\\b{2em}${def}\\raisebox\\a\\b{x}`,
      `${def}\\genfrac{(}{)}\\a\\a{0}{a}{b}`,
      `\\def\\b{2em}${def}\\genfrac{(}{)}\\a\\b{0}{a}{b}`,
      `${def}\\text{\\raisebox\\a\\a{x}}`,
      `${def}\\frac{\\genfrac{(}{)}\\a\\a{0}{a}{b}}{2}`,
      `\\def\\b{${body}}\\def\\a{\\b}\\raisebox\\a\\a{x}`,
      `\\def\\b{${body}}\\def\\a{\\b}\\genfrac{(}{)}\\a\\a{0}{a}{b}`,
    );
  }
  macroSizeStackErrorParityCases.push(
    "\\def\\a{1ptx}\\raisebox\\a\\b{x}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\b{0}{a}{b}",
    "\\def\\a{1ptx}\\raisebox\\a\\unknown{x}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\unknown{0}{a}{b}",
    "\\def\\a{1ptx}\\genfrac{(}{)}\\a\\show{0}{a}{b}",
  );
}

const unbracedSizeSpacingRenderParityCases = [];
{
  const spacing = [
    "\\,", "\\:", "\\;", "\\!", "\\>", "\\enspace", "\\enskip",
    "\\thinspace", "\\medspace", "\\thickspace", "\\negthinspace",
    "\\negmedspace", "\\negthickspace", "\\quad", "\\qquad", "\\ ",
  ];
  const renderAll = [
    (sp) => `\\kern1pt${sp} x`,
    (sp) => `\\kern{1pt}${sp} x`,
    (sp) => `\\mkern1mu${sp} x`,
    (sp) => `\\hskip1pt${sp} x`,
    (sp) => `\\mskip1mu${sp} x`,
    (sp) => `\\def\\a{1pt${sp}}\\kern\\a x`,
    (sp) => `\\def\\a{1pt${sp}}\\hspace\\a x`,
    (sp) => `\\def\\a{1pt${sp}}\\above\\a x`,
    (sp) => `\\def\\a{1pt${sp}}\\rule{1pt}\\a x`,
    (sp) => `\\def\\s{${sp}}\\def\\a{1pt\\s}\\kern\\a x`,
  ];
  for (const sp of spacing) for (const build of renderAll) {
    unbracedSizeSpacingRenderParityCases.push(build(sp));
  }
  const loose = ["\\>", "\\ "];
  for (const sp of loose) {
    for (const build of [
      (s) => `\\raisebox1pt${s}{x}`,
      (s) => `\\raisebox1pt${s} x`,
      (s) => `\\text{\\raisebox1pt${s}{x}}`,
      (s) => `\\def\\a{1pt${s}}\\raisebox\\a{x}`,
      (s) => `\\def\\a{1pt${s}}\\raisebox\\a\\a{x}`,
      (s) => `\\def\\a{1pt${s}}\\rule\\a{1pt}x`,
      (s) => `\\def\\s{${s}}\\def\\a{1pt\\s}\\raisebox\\a{x}`,
      (s) => `\\def\\s{${s}}\\def\\a{1pt\\s}\\rule\\a{1pt}x`,
    ]) unbracedSizeSpacingRenderParityCases.push(build(sp));
  }
  for (const sp of ["\\,", "\\:", "\\;", "\\!", "\\>", "\\ "]) {
    unbracedSizeSpacingRenderParityCases.push(
      `{a\\above1pt${sp}b}`, `{a\\above{1pt}${sp}b}`,
    );
  }
  unbracedSizeSpacingRenderParityCases.push(
    "\\rule1pt\\>1pt x", "\\rule1pt\\>{1pt}x",
    "\\def\\a{1pt\\>}\\rule\\a{1pt}x",
    "\\def\\a{1pt\\ 2pt}\\raisebox\\a\\a{x}",
    "\\def\\a{1pt\\>}\\raisebox\\a\\a{x}",
  );
}

const unbracedSizeSpacingErrorParityCases = [];
{
  const spacing = [
    "\\,", "\\:", "\\;", "\\!", "\\>", "\\enspace", "\\enskip",
    "\\thinspace", "\\medspace", "\\thickspace", "\\negthinspace",
    "\\negmedspace", "\\negthickspace", "\\quad", "\\qquad", "\\ ",
  ];
  const rejecting = spacing.filter((sp) => sp !== "\\>" && sp !== "\\ ");
  for (const sp of spacing) {
    unbracedSizeSpacingErrorParityCases.push(
      `\\rule{1pt}${sp}1pt x`,
      `\\genfrac{(}{)}1pt${sp}{0}{a}{b}`,
    );
  }
  for (const sp of rejecting) {
    for (const build of [
      (s) => `\\raisebox1pt${s}{x}`,
      (s) => `\\raisebox1pt${s} x`,
      (s) => `\\text{\\raisebox1pt${s}{x}}`,
      (s) => `\\def\\a{1pt${s}}\\raisebox\\a{x}`,
      (s) => `\\def\\a{1pt${s}}\\raisebox\\a\\a{x}`,
      (s) => `\\def\\a{1pt${s}}\\rule\\a{1pt}x`,
      (s) => `\\def\\s{${s}}\\def\\a{1pt\\s}\\raisebox\\a{x}`,
      (s) => `\\rule1pt${s}1pt x`,
    ]) unbracedSizeSpacingErrorParityCases.push(build(sp));
  }
  for (const sp of [
    "\\enspace", "\\enskip", "\\thinspace", "\\medspace", "\\thickspace",
    "\\negthinspace", "\\negmedspace", "\\negthickspace", "\\quad", "\\qquad",
  ]) {
    unbracedSizeSpacingErrorParityCases.push(
      `{a\\above1pt${sp}b}`, `{a\\above{1pt}${sp}b}`,
    );
  }
}

const carriageReturnCommentRenderParityCases = [];
{
  const CR = "\r";
  const LF = "\n";
  const bareComments = [
    `%c${CR}${LF}`, `%c${CR}${CR}${LF}`, `%c${CR}${LF}${CR}${LF}`, `%${CR}${LF}`,
    `% ${CR}${LF}`, `%c${CR}${LF}%d${CR}${LF}`, `%c${CR}${LF}%d${CR}${CR}${LF}`,
  ];
  const spaceComments = [
    `%c${CR}${LF} `, `%c${CR}${LF}\t`, `%c${CR}${LF}  `,
    `%c${CR}${LF} %d${CR}${LF} `, `%c${CR}${LF}%d${CR}${LF}\t`,
  ];
  const commonWrappers = [
    (body) => `a${body}b`,
    (body) => `a${body}b${CR}c`,
    (body) => `{a${body}b}`,
    (body) => `\\frac{a${body}b}{2}`,
    (body) => `x^{a${body}b}`,
    (body) => `\\sqrt{a${body}b}`,
    (body) => `\\sqrt[3]{a${body}b}`,
    (body) => `\\text{a${body}b}`,
    (body) => `\\textbf{a${body}b}`,
    (body) => `\\boxed{a${body}b}`,
    (body) => `\\mathrm{a${body}b}`,
    (body) => `\\operatorname{a${body}b}`,
    (body) => `\\raisebox{2pt}{a${body}b}`,
    (body) => `\\begin{matrix}a${body}b&c\\end{matrix}`,
    (body) => `\\left(a${body}b\\right)`,
    (body) => `\\overline{a${body}b}`,
    (body) => `\\url{a${body}b}`,
    (body) => `\\href{a${body}b}{x}`,
    (body) => `\\text{\\url{a${body}b}}`,
    (body) => `\\frac{\\url{a${body}b}}{2}`,
    (body) => `\\def\\u#1{#1}\\u{a${body}b}`,
    (body) => `\\def\\u{a}${body}\\u`,
  ];
  const spaceWrappers = [
    (body) => `a${body}b`,
    (body) => `{a${body}b}`,
    (body) => `\\frac{a${body}b}{2}`,
    (body) => `x^{a${body}b}`,
    (body) => `\\sqrt{a${body}b}`,
    (body) => `\\text{a${body}b}`,
    (body) => `\\textbf{a${body}b}`,
    (body) => `\\boxed{a${body}b}`,
    (body) => `\\mathrm{a${body}b}`,
    (body) => `\\operatorname{a${body}b}`,
    (body) => `\\raisebox{2pt}{a${body}b}`,
    (body) => `\\begin{matrix}a${body}b&c\\end{matrix}`,
    (body) => `\\left(a${body}b\\right)`,
    (body) => `\\overline{a${body}b}`,
    (body) => `\\url{a${body}b}`,
    (body) => `\\href{a${body}b}{x}`,
    (body) => `\\text{\\url{a${body}b}}`,
    (body) => `\\frac{\\url{a${body}b}}{2}`,
    (body) => `\\def\\u#1{#1}\\u{a${body}b}`,
    (body) => `\\def\\u{a}${body}\\u`,
  ];
  for (const comment of bareComments) {
    for (const wrap of commonWrappers) carriageReturnCommentRenderParityCases.push(wrap(comment));
  }
  for (const comment of spaceComments) {
    for (const wrap of spaceWrappers) carriageReturnCommentRenderParityCases.push(wrap(comment));
  }
  for (const comment of bareComments) {
    carriageReturnCommentRenderParityCases.push(
      `\\frac{1${comment}}{2}`, `\\frac{1}{${comment}2}`, `\\sqrt{${comment}x}`,
      `\\sqrt[3]{${comment}x}`, `\\text{${comment}x}`, `\\textbf{${comment}x}`,
      `\\boxed{${comment}x}`, `\\mathrm{${comment}x}`, `\\operatorname{${comment}x}`,
      `\\kern{1${comment}em}x`, `\\hspace{1${comment}em}x`,
      `\\raisebox{${comment}1pt}{x}`, `\\rule{${comment}1pt}{1pt}x`,
      `\\rule{1pt}{${comment}1pt}x`, `\\genfrac{(}{)}{1pt}{0}{${comment}a}{b}`,
      `\\begin{matrix}x\\\\${comment}[2pt]y\\end{matrix}`,
      `\\begin{matrix}${comment}x&y\\end{matrix}`, `\\left(${comment}x\\right)`,
      `x^{${comment}2}`, `x_${comment}2`, `\\def\\a{1${comment}pt}\\kern\\a x`,
      `\\url{${comment}a}`, `\\href{${comment}a}{x}`, `\\frac{\\url{${comment}a}}{2}`,
      `\\text{\\url{${comment}a}}`, `\\def\\u#1{#1}\\u{${comment}x}`,
      `\\def\\u{a${comment}b}\\u`, `\\newcommand{\\zz}[1]{#1}\\zz{${comment}x}`,
      `\\text{a${comment}x}`, `\\text{a${comment}}`, `a${comment}`,
    );
  }
  carriageReturnCommentRenderParityCases.push(
    "\\textcolor{re%c\r\nd}{x}", "\\textcolor{re%c\r\r\nd}{x}",
    "\\textcolor{red%c\r\n}{x}", "\\textcolor{red%c\r\r\n}{x}",
  );
}

const carriageReturnCommentErrorParityCases = [];
{
  const CR = "\r";
  const errorComments = [
    `%c${CR}`, `%c${CR}${CR}`, `%c${CR} `, `%c${CR}\t`, `%${CR}`, `%c${CR}b`,
  ];
  const wrappers = [
    (body) => `\\frac{a${body}b}{2}`,
    (body) => `x^{a${body}b}`,
    (body) => `\\sqrt{a${body}b}`,
    (body) => `\\sqrt[3]{a${body}b}`,
    (body) => `\\text{a${body}b}`,
    (body) => `\\textbf{a${body}b}`,
    (body) => `\\boxed{a${body}b}`,
    (body) => `\\mathrm{a${body}b}`,
    (body) => `\\operatorname{a${body}b}`,
    (body) => `\\textcolor{red}{a${body}b}`,
    (body) => `\\raisebox{2pt}{a${body}b}`,
    (body) => `\\begin{matrix}a${body}b&c\\end{matrix}`,
    (body) => `\\left(a${body}b\\right)`,
    (body) => `\\overline{a${body}b}`,
    (body) => `\\frac{\\url{a${body}b}}{2}`,
    (body) => `\\text{\\url{a${body}b}}`,
    (body) => `\\def\\u#1{#1}\\u{a${body}b}`,
    (body) => `\\textcolor{re${body}d}{x}`,
    (body) => `\\kern{1${body}em}x`,
    (body) => `\\begin{matrix}x\\\\${body}[2pt]y\\end{matrix}`,
  ];
  for (const comment of errorComments) {
    for (const wrap of wrappers) carriageReturnCommentErrorParityCases.push(wrap(comment));
  }
  carriageReturnCommentErrorParityCases.push(
    "{x%c\ry}", "\\frac{x%c\ry}{2}", "\\text{a%c\rb}",
    "\\def\\a{1%c\ry}\\a", "\\def\\a{1%c\rpt}\\kern\\a x",
    "\\def\\u#1{#1}\\u{a%c\rb}", "\\begin{matrix}x%c\ry\\end{matrix}",
    "\\begin{matrix}x\\\\%c\r[2pt]y\\end{matrix}",
    "\\begin{array}{l%c\rr}x&y\\end{array}",
    "\\textcolor{red%c\r}{x}", "\\smash[t%c\rb]{x}",
  );
}

const urlCommentRenderParityCases = [];
{
  const candidates = [
    "\\def\\a{\\,}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{\\enspace}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{\\enskip}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{\\thinspace}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{\\negmedspace}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{{1em}}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{{x}}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{a b}\\text{\\url{\\a %c\nx}}",
    "\\def\\a{a\\,b}\\text{\\url{\\a %c\nx}}",
    "\\def\\a#1{#1}\\text{\\url{\\a %c\nx}}",
    "\\def\\a#1{#1\\,b}\\text{\\url{\\a %c\nx}}",
  ];
  urlCommentRenderParityCases.push(...candidates);
  const bodies = [
    "a%c\nb", "a %c\nb", "a%c\n b", "a%c\n\nb", "a%c\n%d\nb",
    "a\\,%c\nb", "\\a %c\nb",
  ];
  for (const body of bodies) {
    urlCommentRenderParityCases.push(
      `\\def\\a{\\,}\\text{\\url{${body}}}`,
      `\\def\\a{\\,}\\textbf{\\url{${body}}}`,
      `\\def\\a{\\,}\\text{a\\url{${body}}b}`,
      `\\def\\a{\\,}\\text{\\href{${body}}{x}}`,
      `\\frac{\\url{${body}}}{2}`,
      `\\sqrt[3]{\\url{${body}}}`,
      `\\mathrm{\\url{${body}}}`,
      `\\boxed{\\url{${body}}}`,
      `\\overset{\\url{${body}}}{x}`,
      `\\underset{x}{\\url{${body}}}`,
      `\\operatorname{\\url{${body}}}`,
      `\\textcolor{red}{\\url{${body}}}`,
      `\\text{$\\url{${body}}$}`,
    );
  }
  for (const body of ["a%c\nb", "a %c\nb", "a\\,%c\nb"]) {
    urlCommentRenderParityCases.push(
      `\\url{${body}}`, `{\\url{${body}}}`, `x^{\\url{${body}}}`,
      `\\sqrt{\\url{${body}}}`, `\\mathop{\\url{${body}}}`,
      `\\href{${body}}{x}`,
    );
  }
  urlCommentRenderParityCases.push("\\def\\a#1{#1\\,b}\\boxed{\\url{\\a %c\nb}}");
}

const urlCommentErrorParityCases = [];
{
  const bodies = ["a%c", "a %c", "\\a %c", "a%c\nx%c"];
  for (const body of bodies) {
    for (const context of [
      (url) => `\\text{${url}}`, (url) => `\\frac{${url}}{2}`, (url) => `\\sqrt[3]{${url}}`,
      (url) => `\\mathrm{${url}}`, (url) => `\\boxed{${url}}`, (url) => `\\overset{${url}}{x}`,
      (url) => `\\operatorname{${url}}`, (url) => `\\textcolor{red}{${url}}`,
    ]) {
      urlCommentErrorParityCases.push(
        "\\def\\a{\\,}" + context(`\\url{${body}}`),
        "\\def\\a{\\,}" + context(`\\href{${body}}{x}`),
        context(`\\url{${body}}`),
      );
    }
  }
}

const urlAliasRenderParityCases = [];
{
  const definitions = [
    "\\def\\u{\\url}", "\\def\\u{\\url }", "\\let\\u=\\url",
    "\\edef\\u{\\url}", "\\gdef\\u{\\url}", "\\def\\v{\\url}\\def\\u{\\v}",
  ];
  const bodies = [
    "a%c\nb", "a %c\nb", "a%c\n b", "a%c\n\nb", "a%c b", "a%c",
    "%c\nb", "a{b%c\nc}d", "a\\%b%c\nd", "a\\alpha%c\nb", "a\\,%c\nb",
    "a\\text{x%c\ny}b",
  ];
  const safeBodies = bodies.slice(0, 4).concat(bodies.slice(6));
  const contexts = [
    (u) => `\\text{${u}}`, (u) => `\\textbf{${u}}`, (u) => `\\frac{${u}}{2}`,
    (u) => `\\sqrt[3]{${u}}`, (u) => `x^{${u}}`, (u) => `\\boxed{${u}}`,
    (u) => `\\mathrm{${u}}`, (u) => `\\operatorname{${u}}`,
  ];
  const mathContexts = [
    (u) => `\\frac{${u}}{2}`, (u) => `x^{${u}}`, (u) => `\\boxed{${u}}`,
    (u) => `\\mathrm{${u}}`,
  ];
  for (const definition of definitions) {
    for (const body of bodies) {
      urlAliasRenderParityCases.push(
        `${definition} \\u{${body}}`, `${definition} {\\u{${body}}}`,
      );
    }
    for (const body of safeBodies) {
      for (const context of contexts) {
        urlAliasRenderParityCases.push(definition + " " + context(`\\u{${body}}`));
      }
    }
  }
  for (const body of bodies) {
    urlAliasRenderParityCases.push(
      `\\def\\h{\\href}\\h{${body}}{x}`,
      `\\def\\u{\\href}\\u{${body}}{x}`,
      `\\def\\i{\\includegraphics}\\i{${body}.png}`,
      `\\def\\u{\\includegraphics}\\u{${body}.png}`,
      `\\def\\u{\\includegraphics}{\\u{${body}.png}}`,
    );
  }
  for (const body of safeBodies) {
    urlAliasRenderParityCases.push(
      `\\def\\h{\\href}\\text{\\h{${body}}{x}}`,
      `\\def\\h{\\href}{\\h{${body}}{x}}`,
    );
    for (const context of contexts) {
      urlAliasRenderParityCases.push(`\\def\\u{\\href}` + context(`\\u{${body}}{x}`));
    }
    for (const context of mathContexts) {
      urlAliasRenderParityCases.push(`\\def\\u{\\includegraphics}` + context(`\\u{${body}.png}`));
    }
  }
}

const urlAliasErrorParityCases = [
  "\\def\\u{\\url}\\u{a%c\nb",
  "\\def\\u{\\url}\\u{a%c",
  "\\def\\u{\\url}\\u{a%c\nb}}",
  "\\def\\u{\\url}\\u{a%c\n",
];

const urlPercentDefinitionParityCases = [];
{
  const bodies = [
    "a%c\nb", "a%c\n b", "a%c\n\tb", "a%c\n \nb", "a%c\n  \n b", "a%c\r\n b",
    "a%c\n%d\nb", "a%c\n%d\n b", "a%c\n %d\n b", "%c\n a", "a\\%b%c\n d", "a{b%c\n c}d",
  ];
  const definitions = [
    (u) => `\\def\\u{${u}}`,
    (u) => `\\gdef\\u{${u}}`,
    (u) => `\\edef\\u{${u}}`,
    (u) => `\\def\\u{x}\\renewcommand{\\u}{${u}}`,
  ];
  const contexts = [
    (u) => `${u}\\u`, (u) => `${u}{\\u}`, (u) => `${u}\\text{\\u}`,
    (u) => `${u}\\frac{\\u}{2}`, (u) => `${u}x^{\\u}`, (u) => `${u}\\boxed{\\u}`,
    (u) => `${u}\\sqrt{\\u}`, (u) => `${u}\\mathrm{\\u}`,
    (u) => `${u}\\begin{matrix}\\u&y\\end{matrix}`,
  ];
  for (const body of bodies) {
    for (const build of definitions) {
      for (const context of contexts) {
        urlPercentDefinitionParityCases.push(context(build(`\\url{${body}}`)));
        urlPercentDefinitionParityCases.push(context(build(`\\href{${body}}{x}`)));
      }
      urlPercentDefinitionParityCases.push(`${build(`\\includegraphics{${body}.png}`)}\\u`);
    }
  }
  urlPercentDefinitionParityCases.push(
    "\\def\\u{\\url{a%c\n b}}\\text{\\u}",
    "\\def\\u{\\url{a%c\n b}}\\sqrt{\\u}",
    "\\def\\u{\\href{a%c\n b}{x}}\\u",
    "\\def\\u{\\url{%c\n a}}\\u",
    "\\def\\make{\\def\\u{\\url{a%c\n b}}}\\make\\u",
  );
}

const urlPercentArgumentParityCases = [];
{
  const tails = [
    "%c\na", "%c\n a", " %c\na", "%c\n{a}", "%c\n a{b}", "%c\nb%c\na",
    "%a%b\nc", "%\na", "% \na", "%c\r\na", "%c\na%c\nb", "%c\n{a%c\nb}",
    "%c\n1", "%c\n~", "%c\né",
  ];
  const contexts = [
    (u) => u, (u) => `{${u}}`, (u) => `x^{${u}}`, (u) => `x_{${u}}`,
    (u) => `\\frac{${u}}{2}`, (u) => `\\sqrt{${u}}`, (u) => `\\sqrt[3]{${u}}`,
    (u) => `\\text{${u}}`, (u) => `\\boxed{${u}}`, (u) => `\\mathrm{${u}}`,
    (u) => `\\operatorname{${u}}`, (u) => `\\begin{matrix}${u}&y\\end{matrix}`,
  ];
  for (const tail of tails) {
    const forms = [
      `\\url${tail}`, `\\href${tail}{x}`,
      `\\def\\u{\\url}\\u${tail}`, `\\let\\u=\\url\\u${tail}`,
      `\\edef\\u{\\url}\\u${tail}`, `\\gdef\\u{\\url}\\u${tail}`,
      `\\def\\v{\\u}\\def\\u{\\url}\\v${tail}`,
      `\\def\\h{\\href}\\h${tail}{x}`,
    ];
    for (const form of forms) {
      for (const context of contexts) urlPercentArgumentParityCases.push(context(form));
    }
  }
}

const urlMacroParameterCommentParityCases = [];
{
  const args = [
    "a%c\n b", "a%c\n  b", "a%c\n\tb", "a%c\r\n b", "a%c\n\n b",
    "a%c\n \n b", "a%c\n {b}", "a%c\n ", "a%c\n", "a%c\nb", "a%c\n b c",
  ];
  const definitions = [
    { prefix: "\\def\\u#1{\\url{#1}}", call: "\\u" },
    { prefix: "\\gdef\\u#1{\\url{#1}}", call: "\\u" },
    { prefix: "\\edef\\u#1{\\url{#1}}", call: "\\u" },
    { prefix: "\\newcommand{\\myurl}[1]{\\url{#1}}", call: "\\myurl" },
    { prefix: "\\def\\v#1{\\u{#1}}\\def\\u#1{\\url{#1}}", call: "\\v" },
    { prefix: "\\def\\u#1{\\href{#1}{x}}", call: "\\u" },
  ];
  const contexts = [
    (t) => t, (t) => `\\text{${t}}`, (t) => `\\frac{${t}}{2}`,
    (t) => `\\sqrt{${t}}`, (t) => `x^{${t}}`, (t) => `\\begin{matrix}${t}&y\\end{matrix}`,
  ];
  for (const arg of args) {
    for (const definition of definitions) {
      for (const context of contexts) {
        urlMacroParameterCommentParityCases.push(
          context(definition.prefix + `${definition.call}{${arg}}`),
        );
      }
    }
    for (const context of contexts.filter((_, index) => index !== 1)) {
      urlMacroParameterCommentParityCases.push(
        context(`\\def\\u#1{\\includegraphics{#1}}\\u{${arg}}`),
      );
    }
  }
  urlMacroParameterCommentParityCases.push(
    "\\def\\f#1{\\text{#1}}\\f{a%c\n b}",
    "\\def\\u#1{\\url{#1}}\\u{a%c\n b}^{2}",
    "\\def\\u#1{\\url{#1}}\\text{\\u{a%c\n b}}",
    "\\def\\u#1{\\url{#1}}\\frac{\\u{a%c\n b}}{2}",
    "\\def\\u#1{\\url{#1}}\\def\\v#1{\\u{#1}}\\v{a%c\n b}",
  );
}

const urlPreScannedCommentRenderParityCases = [];
{
  const tails = [
    "%c\n\\alpha", "%c\n \\alpha", "%c\n{a}", "%c\n a", "%c\r\n\\alpha",
    "%c\n\\alpha a", "%c\n\\alpha\\beta", "%c\n \n\\alpha",
  ];
  const contexts = [
    (t) => `\\frac{\\url${t}}{2}`, (t) => `\\dfrac{\\url${t}}{2}`,
    (t) => `\\tfrac{\\url${t}}{2}`, (t) => `\\sqrt[3]{\\url${t}}`,
    (t) => `\\text{\\url${t}}`, (t) => `\\textbf{\\url${t}}`,
    (t) => `\\boxed{\\url${t}}`, (t) => `\\mathrm{\\url${t}}`,
    (t) => `\\operatorname{\\url${t}}`, (t) => `\\textcolor{red}{\\url${t}}`,
    (t) => `\\overset{\\url${t}}{x}`, (t) => `\\underset{x}{\\url${t}}`,
    (t) => `\\frac{\\href${t}{x}}{2}`, (t) => `\\frac{\\includegraphics${t}}{2}`,
  ];
  for (const tail of tails) {
    for (let index = 0; index < contexts.length; index++) {
      if ((index === 4 || index === 5) && /\\alpha(?: a|\\beta)/.test(tail)) continue;
      urlPreScannedCommentRenderParityCases.push(contexts[index](tail));
    }
  }
  urlPreScannedCommentRenderParityCases.push(
    "\\sqrt{\\url%c\n\\alpha}", "{\\url%c\n\\alpha}",
    "\\mathop{\\url%c\n\\alpha}", "\\mathord{\\url%c\n\\alpha}",
  );
}

const urlAdjacentMtextRenderParityCases = [];
{
  const bodies = [
    "a%c\nb", "a%c\n b", "a%c\n\tb", "a%c\r\n b", "a%c\n%d\n b",
    "%c\n a", "a\\%b%c\n d", "a b",
  ];
  for (const body of bodies) {
    for (const definition of [
      `\\def\\u{\\url{${body}}}`,
      `\\gdef\\u{\\url{${body}}}`,
      `\\edef\\u{\\url{${body}}}`,
      `\\def\\u{x}\\renewcommand{\\u}{\\url{${body}}}`,
      `\\def\\v{\\u}\\def\\u{\\url{${body}}}`,
    ]) {
      for (const context of [
        (call) => `${call}${call}`,
        (call) => `${call}${call}${call}`,
        (call) => `${call} ${call}`,
        (call) => `\\text{${call}${call}}`,
        (call) => `\\textbf{${call}${call}}`,
        (call) => `\\texttt{${call}${call}}`,
        (call) => `\\operatorname{${call}${call}}`,
        (call) => `\\frac{${call}${call}}{2}`,
        (call) => `\\sqrt[3]{${call}${call}}`,
        (call) => `x^{${call}${call}}`,
        (call) => `\\boxed{${call}${call}}`,
        (call) => `\\begin{matrix}${call}${call}&y\\end{matrix}`,
      ]) {
        urlAdjacentMtextRenderParityCases.push(definition + context("\\u"));
      }
    }
  }
  const parameterizedBodies = ["a%c\nb", "a%c\n b", "a%c\r\n b", "a%c\n%d\n b", "a b"];
  for (const body of parameterizedBodies) {
    for (const definition of [
      `\\def\\u#1{\\url{#1}}`,
      `\\gdef\\u#1{\\url{#1}}`,
      `\\edef\\u#1{\\url{#1}}`,
      `\\newcommand{\\myurl}[1]{\\url{#1}}`,
    ]) {
      const name = definition.includes("myurl") ? "\\myurl" : "\\u";
      for (const context of [
        (call) => call,
        (call) => `\\text{${call}}`,
        (call) => `\\frac{${call}}{2}`,
      ]) {
        urlAdjacentMtextRenderParityCases.push(
          definition + context(`${name}{${body}}${name}{${body}}`),
        );
      }
    }
  }
  for (const source of [
    "\\url{ab}\\url{cd}", "\\url{ab}\\url{cd}\\url{ef}",
    "\\text{\\url{ab}\\url{cd}}", "\\text{\\url{ab}\\url{cd}\\url{ef}}",
    "\\text{\\url{ab}\\texttt{cd}}", "\\text{\\texttt{ab}\\url{cd}}",
    "\\text{\\url{ab}\\verb|cd|}", "\\text{\\verb|ab|\\url{cd}}",
    "\\text{a\\url{ab}\\url{cd}b}", "\\text{a\\url{ab}\\texttt{cd}b}",
    "\\textbf{\\url{ab}\\url{cd}}", "\\textbf{\\url{ab}\\texttt{cd}}",
    "\\textit{\\url{ab}\\url{cd}}", "\\operatorname{\\url{ab}\\url{cd}}",
    "\\frac{\\url{ab}\\url{cd}}{2}", "\\sqrt{\\url{ab}\\url{cd}}",
    "\\boxed{\\url{ab}\\url{cd}}", "x^{\\url{ab}\\url{cd}}",
    "\\begin{matrix}\\url{ab}\\url{cd}&y\\end{matrix}",
    "\\texttt{ab\\url{cd}}", "\\texttt{\\url{ab}cd}",
    "\\text{\\url{a%c\nb}\\url{c%c\nd}}",
    "\\text{\\url{a%c\n b}\\url{c%c\n d}}",
    "\\text{\\url{ab}\\url{}}", "\\text{\\url{}\\url{ab}}",
    "\\text{\\url{ab}\\texttt{\\verb|cd|}}",
  ]) urlAdjacentMtextRenderParityCases.push(source);
}

const unbracedUrlArgumentRenderParityCases = [];
{
  const spacing = ["\\,", "\\enspace", "\\enskip", "\\negmedspace", "\\negthickspace"];
  for (const macro of spacing) {
    for (const build of [
      (m) => `\\url${m} x`,
      (m) => `\\text{\\url${m} x}`,
      (m) => `\\href${m} x{y}`,
      (m) => `\\text{\\href${m} x{y}}`,
      (m) => `\\includegraphics${m} x`,
      (m) => `\\def\\a{${m}}\\url\\a x`,
      (m) => `\\def\\a{${m}}\\text{\\url\\a x}`,
    ]) unbracedUrlArgumentRenderParityCases.push(build(macro));
  }
  for (const source of ["\\url\\,x", "\\text{\\url\\,x}"]) {
    unbracedUrlArgumentRenderParityCases.push(source);
  }
  for (const tail of [" a", "  a", "\t a", "\na", "\n a", "%c\na", "%c\n a", "%c\r\n a", "%c\r\n\na"]) {
    for (const build of [
      (t) => `\\text{\\url\\alpha${t}}`,
      (t) => `\\text{a\\url\\alpha${t}b}`,
      (t) => `\\text{\\href\\alpha${t}{x}}`,
      (t) => `\\def\\u{\\url}\\text{\\u\\alpha${t}}`,
      (t) => `\\def\\u{\\url\\alpha}\\text{\\u${t}}`,
    ]) unbracedUrlArgumentRenderParityCases.push(build(tail));
  }
}

const unbracedIncludeGraphicsAliasRenderParityCases = [];
{
  const definitions = [
    "\\def\\i{\\includegraphics}", "\\def\\i{\\includegraphics }",
    "\\def\\i{ \\includegraphics}", "\\gdef\\i{\\includegraphics}",
    "\\edef\\i{\\includegraphics}", "\\xdef\\i{\\includegraphics}",
    "\\let\\i=\\includegraphics", "\\renewcommand{\\i}{\\includegraphics}",
    "\\def\\v{\\includegraphics}\\def\\i{\\v}",
    "\\def\\v{\\includegraphics}\\def\\i{ \\v }",
  ];
  const gaps = [" ", "  ", "\t", "\n", "\r\n", "%c\n", "%c\n ", "%c\r\n", "%c\n\t"];
  const args = ["x", "{x}", "\\alpha", "1", "[width=2em]x"];
  for (const definition of definitions) {
    for (const gap of gaps) {
      for (const arg of args) {
        unbracedIncludeGraphicsAliasRenderParityCases.push(definition + "\\i" + gap + arg);
      }
    }
  }
  const callArgs = ["x", "{x}", "\\alpha", "1"];
  const wrappers = [
    (s) => `{${s}}`, (s) => `\\frac{${s}}{2}`, (s) => `\\boxed{${s}}`,
    (s) => `\\sqrt{${s}}`, (s) => `\\left(${s}\\right)`, (s) => `\\operatorname{${s}}`,
    (s) => `x^{${s}}`,
  ];
  for (const definition of definitions) {
    for (const arg of callArgs) {
      for (const wrap of wrappers) {
        unbracedIncludeGraphicsAliasRenderParityCases.push(wrap(definition + "\\i " + arg));
      }
    }
  }
  for (const source of [
    "\\newcommand{\\img}{\\includegraphics}\\img x",
    "\\providecommand{\\img}{\\includegraphics}\\img x",
    "\\def\\i#1{\\includegraphics#1}\\i x",
    "\\def\\i#1{\\includegraphics#1}\\i{x}",
    "\\def\\i#1{\\includegraphics#1}\\i \\alpha",
    "\\def\\i#1{\\includegraphics #1}\\i b",
    "\\def\\i#1{\\includegraphics #1}\\i{b}",
    "\\def\\i#1{\\includegraphics{#1}}\\i a",
    "\\def\\i#1{\\includegraphics{#1}}\\i{ab}",
    "\\def\\i#1{\\includegraphics{#1}}\\i{a%c\nb}",
    "\\def\\i#1[#2]{\\includegraphics[width=#2]#1}\\i x[2em]",
    "\\def\\i#1[#2]{\\includegraphics[width=#2]#1}\\i x[2em] y",
    "\\def\\i#1{\\includegraphics[width=2em]#1}\\i x",
    "\\def\\i#1{\\includegraphics[width=2em]#1}\\i{x}",
    "\\def\\i#1#2{\\includegraphics#1#2}\\i x y",
    "\\def\\i#1{\\includegraphics#1}\\i%c\nx",
    "\\def\\i#1{\\includegraphics#1}\\i%c\n x",
    "\\def\\i{\\includegraphics}\\i{x}\\i y",
    "\\def\\i{\\includegraphics}\\i x\\i y",
    "\\def\\i{\\includegraphics}\\i x + y",
    "\\def\\i{\\includegraphics}\\i x^2",
    "\\def\\i{\\includegraphics}\\i{x}^2",
    "\\def\\i{\\includegraphics}\\i\\alpha x",
    "\\def\\i{\\includegraphics}\\i\\alpha",
    "\\def\\i{\\includegraphics}\\i~ x",
    "\\def\\a{x}\\def\\i{\\includegraphics}\\i\\a y",
    "\\def\\i{\\includegraphics}\\i\\,x",
    "\\def\\i{\\includegraphics}\\i\\,a",
    "{\\def\\i{\\includegraphics}\\i x}",
    "\\frac{\\def\\i{\\includegraphics}\\i x}{2}",
    "\\boxed{\\def\\i{\\includegraphics}\\i x}",
    "\\sqrt{\\def\\i{\\includegraphics}\\i x}",
    "\\left(\\def\\i{\\includegraphics}\\i x\\right)",
    "\\operatorname{\\def\\i{\\includegraphics}\\i x}",
    "x^{\\def\\i{\\includegraphics}\\i x}",
    "\\def\\a{x}\\includegraphics y",
    "\\def\\a{x}\\includegraphics y z",
    "\\def\\a{x}\\includegraphics[width=2em]y",
    "\\def\\a{x}\\includegraphics{y}",
    "\\newcommand{\\a}{x}\\includegraphics b",
    "\\edef\\a{x}\\includegraphics b",
    "\\let\\a=x\\includegraphics b",
    "\\def\\a{x}\\text{a}\\includegraphics b",
    "\\def\\a{x}\\htmlClass{q}{y}\\includegraphics b",
    "\\def\\a{x}\\includegraphics\\alpha",
    "\\def\\a{x}\\includegraphics1",
    "\\def\\a{x}\\includegraphics%c\ny",
    "\\def\\a{x}\\includegraphics%c\n y",
    "\\def\\a{x}\\frac{\\includegraphics y}{2}",
    "\\def\\a{x}\\boxed{\\includegraphics y}",
    "\\def\\a{x}\\sqrt{\\includegraphics y}",
  ]) unbracedIncludeGraphicsAliasRenderParityCases.push(source);
}

const unbracedIncludeGraphicsAliasErrorParityCases = [
  "\\def\\i{\\includegraphics}\\ix", "\\def\\i{\\includegraphics}\\ib",
  "\\def\\i{\\includegraphics}\\ixy", "\\def\\v{\\includegraphics}\\def\\i{\\v}\\ix",
  "\\def\\i{\\includegraphics}\\i",
  "\\def\\i{\\includegraphics}\\i ",
  "\\def\\i{\\includegraphics}\\i[width=2em]",
  "\\def\\i{\\includegraphics}\\i[bad=1]x",
  "\\def\\i{\\includegraphics}\\i[width=bad]x",
  "\\def\\i{\\includegraphics}\\i[width=2zz]x",
  "\\text{\\def\\i{\\includegraphics}\\i x}",
  "\\textbf{\\def\\i{\\includegraphics}\\i x}",
  "\\text{\\def\\i{\\includegraphics}\\i{x}}",
  "\\text{\\def\\i{\\includegraphics}\\i b}",
  "\\text{\\def\\i{\\includegraphics}\\i\\alpha}",
  "\\text{\\def\\v{\\includegraphics}\\def\\i{\\v}\\i x}",
  "\\text{\\def\\i#1{\\includegraphics#1}\\i x}",
  "\\text{{\\includegraphics{x}}}",
  "\\text{\\includegraphics{x}}",
];

const macroExpandedDotRenderParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{x}", "\\gdef\\a{}", "\\edef\\a{x}",
    "\\newcommand{\\a}{}", "\\def\\a{\\relax}", "\\def\\a{\\cdot}",
  ];
  const contexts = [
    ".", "{.}", " .", "{ .}", "\\frac{.}{2}", "\\frac {.} {2}", "\\frac .2",
    "\\sqrt{.}", "\\sqrt .", "\\sqrt[.]{x}", "\\sqrt[{.}]{x}",
    "\\hat{.}", "\\hat .", "\\overline{.}", "\\underline{.}", "\\overset{.}{x}",
    "\\underset{.}{x}", "\\overbrace{.}", "\\underbrace{.}",
    "\\mathbf{.}", "\\mathrm{.}", "\\mathit{.}", "\\mathsf{.}", "\\mathtt{.}",
    "\\mathcal{.}", "\\mathbb{.}", "\\mathfrak{.}", "\\mathscr{.}", "\\mathsfit{.}",
    "\\mathnormal{.}", "\\boldsymbol{.}", "\\bm{.}", "\\pmb{.}",
    "\\mathord{.}", "\\mathbin{.}", "\\mathrel{.}", "\\mathopen{.}",
    "\\mathclose{.}", "\\mathpunct{.}", "\\mathinner{.}", "\\mathop{.}",
    "\\operatorname{.}", "\\operatorname*{.}", "\\boxed{.}", "\\cancel{.}",
    "\\textcolor{red}{.}", "\\color{red}.", "\\colorbox{yellow}{.}",
    "\\fcolorbox{red}{blue}{.}", "\\fbox{.}", "\\phase{.}", "\\angl{.}",
    "x^{.}", "x^._{2}", "x_{.}", "x_.", "x_{.}^2", "x_{.}^{.}",
    "x^{2}_{.}", "\\sum_{.}^{.}", "\\int_{.}^{.}",
    "\\left(.\\right)", "\\left\\{.\\right\\}", "\\big.",
    "\\begin{matrix}.\\end{matrix}", "\\begin{pmatrix}.&.\\\\.&.\\end{pmatrix}",
    "\\begin{cases}.&.\\\\.&.\\end{cases}", "\\begin{aligned}.&=.\\end{aligned}",
    "\\begin{array}{c}.\\end{array}", "\\substack{.\\\\.}",
    "\\genfrac{(}{)}{}{}{.}{.}", "\\mathchoice{.}{.}{.}{.}",
    "\\text{.}", "\\textbf{.}", "\\textit{.}", "\\text{a.b}", "\\text{a . b}",
    "{.}+{.}", "1+.+.1", "a+.+b", ". .", ".+.", ".^2", "._2",
    "\\mathstrut .", "\\phantom{.}", "\\hphantom{.}", "\\vphantom{.}", "\\smash{.}",
    "\\vcenter{.}", "\\raisebox{1pt}{.}", "\\reflectbox{.}",
    "\\overset{a}{.}", "\\underset{a}{.}", "\\stackrel{.}{=}",
    "\\dots", ".\\dots", "\\@cdots .", "\\char46", "\\@char46",
  ];
  for (const definition of definitions) {
    for (const context of contexts) {
      macroExpandedDotRenderParityCases.push(definition + " \\a " + context);
    }
  }
  macroExpandedDotRenderParityCases.push(
    "\\def\\v{\\frac}\\v{.}{2}", "\\def\\v{\\sqrt}\\v .", "\\def\\v{\\hat}\\v .",
    "\\def\\v{\\mathbf}\\v .", "\\def\\v{\\operatorname}\\v .",
    "\\def\\v{\\textcolor{red}}\\v{.}", "\\def\\v{\\boxed}\\v .",
    "\\def\\v#1{#1}\\v .", "\\def\\v#1{#1}\\v{.}", "\\def\\v#1{#1^2}\\v{.}",
    "\\def\\v#1{#1}\\v .png", "\\def\\v{.}\\v", "\\def\\v{{.}}\\v",
    "\\def\\v{.}\\v x", "\\def\\v{x}\\v .", "\\def\\v{.}\\v ^2", "\\def\\v{.}\\v _1",
  );
}

const macroExpandedTrustedDotRenderParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{x}", "\\gdef\\a{}", "\\edef\\a{x}",
    "\\let\\a=\\relax", "\\newcommand{\\a}{}",
    "\\def\\a{\\includegraphics}", "\\def\\a{\\url}", "\\def\\a{\\href}",
    "\\def\\v{\\includegraphics}\\def\\a{\\v}",
  ];
  const contexts = [
    "\\includegraphics{a.png}", "\\includegraphics{x}.png",
    "\\includegraphics{.png}", "\\includegraphics{a}.png",
    "\\href{x}{.}", "\\href{x}{a.b}", "\\href{x}{.}.png",
    "\\url{.}", "\\url{a.b}", "\\url{a}.png",
    "\\text{\\url{a.b}}", "\\textbf{\\url{.}}",
    "\\href{x}{.}^2", "\\boxed{\\includegraphics{x}.png}",
    "\\frac{\\includegraphics{x}.png}{2}", "\\text{a\\url{.}b}",
  ];
  for (const definition of definitions) {
    for (const context of contexts) {
      macroExpandedTrustedDotRenderParityCases.push(definition + " " + context);
    }
  }
  for (const source of [
    "\\def\\i{\\includegraphics}\\i a.png",
    "\\def\\i{\\includegraphics}\\i{x}.png",
    "\\def\\v{\\includegraphics}\\def\\i{\\v}\\i a.png",
    "\\def\\i#1{\\includegraphics#1}\\i a.png",
    "\\def\\u{\\url}\\u a.b",
    "\\def\\h{\\href}\\h{x}{.}",
  ]) macroExpandedTrustedDotRenderParityCases.push(source);
}

const macroExpandedGroupingRenderParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{.}", "\\def\\a{,}", "\\def\\a{x}",
    "\\def\\a{1}", "\\def\\a{2}", "\\def\\a{1.2.3}", "\\def\\a{.5}",
    "\\gdef\\a{.}", "\\edef\\a{1.2.3}", "\\newcommand{\\a}{1{,}2}",
    "\\def\\a{\\char46}", "\\def\\a{\\char44}", "\\let\\a=\\relax",
  ];
  const contexts = [
    "1.2.3", "1.", ".5", "..2", "1..2", "1...2", ".1.2", "12.34.56",
    "1.2.3^2", "1.2^3", ".^2", "._2", "1{}2", "1{}.2",
    "1{2}3", "1.2{3}4", "1{.}2", "1{,}2", "1{,}2{,}3", "1{.}2.3", "1.2{.}3",
    "1{{.}}2", "1{{,}}2", "1{}{.}2", "1{}{,}2", "1,.2", ". 2", ".2 3",
    "1 . 2", "1 .2", "1. 2", "1{.} 2", "1 {.}2",
    "1%c\n.2", "1%c\n2", "1.2%c\n.3", "1%c\n{.}2", "1%c\n{,}2", "1%c\r\n.2",
    "1\\mathopen{.}2", "1\\mathclose{.}2", "1\\mathbin{.}2", "1\\mathrel{.}2",
    "1\\mathpunct{.}2", "1\\mathord{.}2", "1\\mathinner{.}2", "1\\mathrm{.}2",
    "1\\mathbf{.}2", "1\\text{.}2", "1\\mathchoice{.}{.}{.}{.}2", "1\\operatorname{.}2",
    "1\\operatorname*{.}2", "1\\operatornamewithlimits{.}2", "1\\operatorname{1}2",
    "1\\mathopen{,}2", "1\\mathclose{,}2", "1\\mathbin{,}2", "1\\mathrel{,}2",
    "1\\mathpunct{,}2", "1\\mathord{,}2", "1\\mathinner{,}2", "1\\mathrm{,}2",
    "1\\mathbf{,}2", "1\\text{,}2", "1\\mathchoice{,}{,}{,}{,}2", "1\\operatorname{,}2",
    "1\\mathopen{,}", "\\mathopen{,}2",
    "1{.}^2", "1.{2}^2", ".{2}^2", ".{.2}", "..2^3", "1.{.}_2",
    ".{.2}^2", "..{.2}^2", ".{2}3", "1.{.}2", "1..2^3", ".{.{.2}}^2",
    "{{.}}{2}^2", ".{2.1}", ".{1.2}", "..{.2}",
    "\\frac{1{.}2}{3}", "\\sqrt{1{.}2}", "\\sqrt[1{.}2]{x}", "\\hat{1{.}2}",
    "\\boxed{1{.}2}", "\\textcolor{red}{1{.}2}", "\\begin{matrix}1{.}2&1{,}2\\end{matrix}",
    "\\a 1.2.3", "\\a .2", "\\a 1.", "1\\a.2", "1\\a{.}2", "1\\a{2}3",
    "\\a 1{,}2", "1\\a{,}2", "\\a.\\a", "\\a,\\a", "\\a 1\\a", "1\\a 2",
    "\\a.", "\\a,", ".\\a", ",\\a", "1\\a.\\a 2", "1\\a{.}2\\a", "\\a 1.2.3\\a",
  ];
  for (const definition of definitions) {
    for (const context of contexts) {
      macroExpandedGroupingRenderParityCases.push(definition + " " + context);
    }
  }
  for (const source of [
    "\\let\\z=\\relax 1\\,{.}2", "\\let\\z=\\relax 1{.}\\,2",
    "\\let\\z=\\relax 1\\,{,}2", "\\let\\z=\\relax 1{,}\\,2",
    "\\let\\z=\\relax 1\\!{.}2", "\\let\\z=\\relax 1{.}\\!2",
    "\\let\\z=\\relax 1\\quad{.}2", "\\let\\z=\\relax 1{.}\\quad2",
    "\\let\\z=\\relax 1\\relax.2", "\\let\\z=\\relax 1\\relax{.}2",
    "\\let\\z=\\relax 1{.}\\relax2", "\\let\\z=\\relax 1.\\relax2",
    "\\let\\z=\\relax 1.2\\relax.3",
    "\\let\\z=\\relax \\mathbf{1.2.3}", "\\let\\z=\\relax \\mathbf{1.2}3",
    "\\let\\z=\\relax 1\\mathrm{,}2", "\\let\\z=\\relax 1\\mathrm{.}2",
    "\\let\\z=\\relax 1\\mathopen{{,}}2", "\\let\\z=\\relax 1\\mathopen{{.}}2",
    "\\let\\z=\\relax 1\\mathclose{{,}}2", "\\let\\z=\\relax 1\\mathinner{{,}}2",
    "\\let\\z=\\relax 1\\mathord{{,}}2", "\\let\\z=\\relax 1\\mathbin{{,}}2",
    "\\let\\z=\\relax 1\\not{2}3", "\\let\\z=\\relax \\not{2}3",
    "\\let\\z=\\relax 1\\not{2}.3", "\\let\\z=\\relax 1\\not{2}{3}",
    "\\let\\z=\\relax 1\\not{2}3.4", "\\let\\z=\\relax \\not\\not{2}3",
    "\\let\\z=\\relax 1\\not{.}2", "\\let\\z=\\relax 1\\not{x}2",
    "\\let\\z=\\relax 1\\char46 2", "\\let\\z=\\relax 1\\@char{46}2",
    "\\let\\z=\\relax 1\\@char{44}2", "\\let\\z=\\relax 1{\\char46}2",
    "\\let\\z=\\relax 1{\\@char{46}}2", "\\let\\z=\\relax 1{\\@char{44}}2",
    "\\let\\z=\\relax \\char46 2", "\\let\\z=\\relax .\\char46 2",
    "\\let\\z=\\relax ..\\char46 2",
    "\\let\\z=\\relax 1{.}.2", "\\let\\z=\\relax 1,..2",
    "\\let\\z=\\relax ,..2", "\\let\\z=\\relax 1{{,}}.2",
    "\\let\\z=\\relax 1{.}.2^3", "\\let\\z=\\relax 1,.2^3",
    "\\let\\z=\\relax \\frac{1.2.3}{4,!}", "\\let\\z=\\relax \\sqrt{1.2.3}",
    "\\let\\z=\\relax \\sqrt[1.2.3]{4}", "\\let\\z=\\relax x^{1.2.3}",
    "\\let\\z=\\relax x_{1.2.3}", "\\let\\z=\\relax \\hat{1.2.3}",
    "\\let\\z=\\relax \\boxed{1.2.3}", "\\let\\z=\\relax \\left(1.2.3\\right)",
    "\\let\\z=\\relax \\left.1.2.3\\right|",
    "\\let\\z=\\relax \\text{a $1.2.3$ b}", "\\let\\z=\\relax \\text{a $1{,}2$ b}",
    "\\let\\z=\\relax \\text{a $1{.}2$ b}", "\\let\\z=\\relax \\textbf{a $1.2.3$ b}",
    "\\let\\z=\\relax \\begin{matrix}1.2.3&4{,}5\\\\6{,}7&8\\end{matrix}",
    "\\let\\z=\\relax \\begin{array}{|c|c|}1.2.3&1{,}2\\end{array}",
    "\\let\\z=\\relax \\begin{cases}1{.}2&3{,}4\\end{cases}",
    "\\let\\z=\\relax \\genfrac{(}{)}{}{}{1.2.3}{4{,}5}",
    "\\def\\v#1{#1}\\v 1.2.3", "\\def\\v#1{#1}\\v{1{.}2}",
    "\\def\\v#1{#1}\\v 1{,}2", "\\def\\v#1{#1^2}\\v{.}",
    "\\def\\v{.}\\v ^2", "\\def\\v{.}\\v _1", "\\def\\v{1.2.3}\\v^2",
    "\\def\\v{1.2.3}\\v_2", "\\def\\v{.}\\v 2", "\\def\\v{1}\\v{.}2",
    "\\def\\a{1}\\def\\b{.}\\a\\b 2", "\\def\\a{1}\\def\\b{2}\\a.\\b",
    "\\def\\a{1}\\def\\b{2}\\a,\\b", "\\def\\a{1}\\def\\b{2}\\a{\\b}",
    "\\let\\a=1\\a.2",
  ]) macroExpandedGroupingRenderParityCases.push(source);
}

const macroExpandedTrustedGroupingRenderParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{.}", "\\def\\a{1}", "\\edef\\a{1.2.3}",
    "\\let\\a=\\relax", "\\def\\v{\\href}\\def\\a{\\v}",
  ];
  const contexts = [
    "\\href{x}{.}2", "\\href{x}{1.2.3}", ".\\href{x}{.2}",
    "\\href{x}{1{,}2}3", "\\htmlClass{c}{1.2.3}", "\\html@mathml{x}{1.2.3}",
    "\\text{\\href{x}{.}2}", "\\text{\\htmlClass{c}{1.2.3}}",
    "1\\includegraphics{a}.png2", "\\includegraphics{a}.png2",
  ];
  for (const definition of definitions) {
    for (const context of contexts) {
      macroExpandedTrustedGroupingRenderParityCases.push(definition + " " + context);
    }
  }
  for (const source of [
    "\\def\\a{}\\a \\href{x}{.}2",
    "\\def\\a{}\\a .\\href{x}{.2}",
    "\\def\\a{}\\a \\href{x}{1.2.3}",
    "\\def\\a{}\\a .\\href{x}{.2}3",
    "\\def\\a{}\\a \\html@mathml{x}{1.2.3}2",
    "\\def\\a{}\\a \\htmlClass{c}{1.2.3}",
    "\\let\\z=\\relax 1\\href{x}{.}2",
    "\\let\\z=\\relax .\\href{x}{.2}",
    "\\let\\z=\\relax \\html@mathml{x}{1.2.3}",
  ]) macroExpandedTrustedGroupingRenderParityCases.push(source);
}

const macroExpandedRawControlRenderParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{x}", "\\gdef\\a{x}", "\\edef\\a{x}",
    "\\newcommand{\\a}{x}", "\\let\\z=\\relax",
  ];
  const tokens = ["\\ ", "|", "\\|", "\\%", "\\_"];
  const wrappers = [
    "%", "a%b", "{%}", "a{%}b",
    "\\frac{%}{2}", "\\frac{2}{%}", "\\frac%2", "\\sqrt{%}", "\\sqrt%",
    "x^{%}", "x_{%}", "x_%", "x_{%}^2",
    "\\hat{%}", "\\overline{%}", "\\mathbf{%}", "\\mathrm{%}", "\\mathit{%}",
    "\\operatorname{%}", "\\operatorname{a%b}",
    "\\textcolor{red}{%}", "\\colorbox{yellow}{%}", "\\boxed{%}", "\\cancel{%}",
    "\\overset{%}{x}", "\\underset{%}{x}", "\\stackrel{%}{=}", "\\overset{x}{%}",
    "\\left(%\\right)", "\\left. % \\right.",
    "\\begin{matrix}%&a\\\\b&c\\end{matrix}",
    "\\begin{pmatrix}%&a\\\\b&c\\end{pmatrix}",
    "\\begin{aligned}a&=%\\\\b&=c\\end{aligned}",
    "\\begin{cases}%&a\\\\b&c\\end{cases}", "\\substack{%\\\\x}",
    "\\phantom{%}", "\\smash{%}", "\\vphantom{%}",
    "\\xrightarrow{%}A",
    "\\mathord{%}", "\\mathbin{%}", "\\mathrel{%}", "\\mathinner{%}",
    "\\not %", "\\not{%}",
    "\\@binrel{=}{%}", "\\displaystyle %",
  ];
  const textWrappers = ["\\text{a%b}", "\\text{a $%$ b}"];
  for (const definition of definitions) {
    for (const token of tokens) {
      for (const wrapper of wrappers) {
        if (token === "\\|" && wrapper.includes("\\colorbox")) continue;
        macroExpandedRawControlRenderParityCases.push(
          definition + " " + wrapper.replaceAll("%", token),
        );
      }
      if (token !== "\\|") {
        for (const wrapper of textWrappers) {
          macroExpandedRawControlRenderParityCases.push(
            definition + " " + wrapper.replaceAll("%", token),
          );
        }
      }
    }
  }
}

const literalCharReplacementRenderParityCases = [
  "\\char42", "\\char45", "\\char96", "\\char124",
  "\\char\"2A", "\\char'52", "\\char`*", "\\char\"2D", "\\char'55", "\\char`-",
  "\\char\"60", "\\char'140", "\\char`\\`", "\\char\"7C", "\\char'174", "\\char`|",
  "\\@char{42}", "\\@char{45}", "\\@char{96}", "\\@char{124}",
  "\\def\\a{\\char124}\\a", "\\def\\a{\\char42}\\a",
  "\\def\\a{\\char45}\\a", "\\def\\a{\\char96}\\a",
  "\\def\\a{\\@char{124}}\\a", "\\let\\z=\\relax \\char124", "\\let\\z=\\relax \\char42",
  "\\char124^2", "x_{\\char124}", "\\mathbf{\\char124}", "\\operatorname{\\char42}",
  "\\text{\\char124}", "\\text{\\char42}", "\\text{\\char45}", "\\text{\\char96}",
];

const macroExpandedRawControlTrustedParityCases = [];
{
  const definitions = [
    "\\def\\a{}", "\\def\\a{x}", "\\gdef\\a{x}", "\\edef\\a{x}",
  ];
  const tokens = ["\\ ", "|", "\\|", "\\%", "\\_"];
  const wrappers = [
    "\\html@mathml{x}{%}", "\\html@mathml{%}{y}", "\\href{https://x}{%}",
    "\\href{https://x}{a%b}", "\\url{%}", "\\url{a%b}", "\\htmlClass{c}{%}",
    "\\htmlId{i}{%}", "\\includegraphics{a%b.png}", "\\text{a $%$ b}",
  ];
  for (const definition of definitions) {
    for (const token of tokens) {
      for (const wrapper of wrappers) {
        macroExpandedRawControlTrustedParityCases.push(
          definition + " " + wrapper.replaceAll("%", token),
        );
      }
    }
  }
}

trustedParityCases.push(...rawArgumentParityCases, ...macroBoundaryTrustedParityCases,
  ...rawUrlExpansionParityCases, ...rawUrlSpacingMacroParityCases,
  ...carriageReturnCommentRenderParityCases,
  ...urlCommentRenderParityCases, ...urlAliasRenderParityCases,
  ...urlPercentDefinitionParityCases, ...urlPercentArgumentParityCases,
  ...urlMacroParameterCommentParityCases, ...urlPreScannedCommentRenderParityCases,
  ...urlAdjacentMtextRenderParityCases, ...unbracedUrlArgumentRenderParityCases,
  ...unbracedIncludeGraphicsAliasRenderParityCases,
  ...macroExpandedTrustedDotRenderParityCases,
  ...macroExpandedTrustedGroupingRenderParityCases,
  ...macroExpandedRawControlTrustedParityCases,
  ...trustBoundaryRenderParityCases, ...punctuationParityCases);
errorParityCases.push(...macroEdgeRejectionParityCases, ...rawArgumentErrorParityCases,
  ...unicodeScriptErrorParityCases, ...textVerbErrorParityCases,
  ...textModeErrorParityCases, ...macroArgumentBoundaryErrorParityCases,
  ...genfracArgumentErrorParityCases, ...letSpillErrorParityCases,
  ...genfracSizeErrorParityCases, ...spacingCommandErrorParityCases,
  ...tagInternalErrorParityCases, ...tableArgumentErrorParityCases,
  ...compatibilitySlice21ErrorParityCases,
  ...modularCommandMacroErrorParityCases, ...braketSetBodyErrorParityCases,
  ...operatorNameTextControlErrorParityCases,
  ...declarationArgumentErrorParityCases, ...braketInternalErrorParityCases,
  ...unbracedPrimitiveErrorParityCases, ...unbracedScannedErrorParityCases,
  ...internalDotsErrorParityCases,
  ...unbracedInfixErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedBmodErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedAtcharErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedExpansionErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...macroBoundaryErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...parameterizedBoundaryErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...textSpaceBoundaryErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...ruleBoundaryErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...argumentBoundaryPrimitiveErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...rawUrlErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...trustBoundaryErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...legacyTextSlashErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...arrayArgumentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...alignedatArgumentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...optionBracketErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...textBoxedArgumentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...infixOperandErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...notOperatorFragmentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...tableRowBreakErrorParityCases,
  ...colorCommentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...bracedLengthErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...monospaceVerbErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...spacingExpansionErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...hspaceMacroErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...macroBracedSizeErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedSizeErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...macroSizeStackErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedSizeSpacingErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...carriageReturnCommentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...urlCommentErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...urlAliasErrorParityCases.flatMap((source) => [[source, false], [source, true]]),
  ...unbracedIncludeGraphicsAliasErrorParityCases.flatMap((source) => [[source, false], [source, true]]));
displayParityCases.push(...textLigatureDisplayParityCases, ...tagInternalDisplayParityCases,
  ...expansionControlDisplayParityCases, ...macroBoundaryDisplayParityCases,
  ...alignedatArgumentDisplayParityCases, ...tableRowBreakDisplayParityCases,
  ...alignedRuleOnlyDisplayParityCases);

const parityCases = [
  ...validSources,
  ...environmentParityCases,
  ...macroParityCases,
  ...operatorParityCases,
  ...textAccentParityCases,
  ...trustParityCases,
  ...macroToolParityCases,
  ...unicodeParityCases,
  ...macroFeatureParityCases,
  ...rawUnicodeAliasParityCases,
  ...colorShortcutParityCases,
  ...macroCompletionParityCases,
  ...internalCommandParityCases,
  ...lineBreakParityCases,
  ...relaxEdgeParityCases,
  ...nestedEmptyTextParityCases,
  ...operatorFragmentParityCases,
  ...macroDefinitionEdgeParityCases,
  ...mathChoiceEdgeParityCases,
  ...builtinOverrideParityCases,
  ...builtinOverrideEdgeParityCases,
  ...unicodeScriptParityCases,
  ...textLigatureParityCases,
  ...textVerbParityCases,
  ...textArgumentParityCases,
  ...textEmptyGroupParityCases,
  ...textModeCommandParityCases,
  ...textAccentSpaceParityCases,
  ...unbracedColorParityCases,
  ...blankSizeParityCases,
  ...macroArgumentBoundaryParityCases,
  ...braketTextParityCases,
  ...digitGroupingParityCases,
  ...genfracDelimiterParityCases,
  ...genfracStyleParityCases,
  ...adjacentTextParityCases,
  ...letSpillParityCases,
  ...genfracSizeParityCases,
  ...spacingCommandParityCases,
  ...macroScopeParityCases,
  ...tableArgumentParityCases,
  ...accentOverlayPhantomParityCases,
  ...modularRelationOperatorParityCases,
  ...controlSymbolParityCases,
  ...textControlParityCases,
  ...gatheredAlignedatParityCases,
  ...modularCommandMacroParityCases,
  ...braketSetBodyParityCases,
  ...operatorNameValidTextControlParityCases,
  ...declarationArgumentParityCases,
  ...textSingleTokenParityCases,
  ...braketSpacingParityCases,
  ...braketInternalBodyParityCases,
  ...sizedSpacingParityCases,
  ...verbAndTextParityCases,
  ...unbracedRenderParityCases,
  ...unbracedInfixRenderParityCases,
  ...unbracedNotRenderParityCases,
  ...unbracedBmodRenderParityCases,
  ...unbracedAtcharRenderParityCases,
  ...unbracedExpansionRenderParityCases,
  ...macroBoundaryRenderParityCases,
  ...htmlMathmlEmptyParityCases,
  ...boldsymbolGroupParityCases,
  ...multipleEmptyTextParityCases,
  ...expansionTextBoundaryParityCases,
  ...noexpandRowBreakParityCases,
  ...parameterizedBoundaryRenderParityCases,
  ...textSpaceBoundaryParityCases,
  ...arrayRuleParityCases,
  ...textExpandedSpaceParityCases,
  ...ruleBoundaryRenderParityCases,
  ...argumentBoundaryPrimitiveRenderParityCases,
  ...rawUrlExpansionParityCases,
  ...trustBoundaryRenderParityCases,
  ...punctuationParityCases,
  ...arrayArgumentRenderParityCases,
  ...arrayOverflowRenderParityCases,
  ...alignedatArgumentRenderParityCases,
  ...optionBracketRenderParityCases,
  ...textBoxedArgumentRenderParityCases,
  ...infixOperandRenderParityCases,
  ...notOperatorFragmentRenderParityCases,
  ...tableRowBreakRenderParityCases,
  ...colorCommentRenderParityCases,
  ...bracedLengthRenderParityCases,
  ...monospaceVerbRenderParityCases,
  ...alignedRuleOnlyRenderParityCases,
  ...spacingExpansionRenderParityCases,
  ...hspaceMacroRenderParityCases,
  ...macroBracedSizeRenderParityCases,
  ...unbracedSizeRenderParityCases,
  ...macroSizeStackRenderParityCases,
  ...unbracedSizeSpacingRenderParityCases,
  ...macroExpandedDotRenderParityCases,
  ...macroExpandedGroupingRenderParityCases,
  ...macroExpandedRawControlRenderParityCases,
  ...literalCharReplacementRenderParityCases,
  ...htmlMathmlOperatorFragmentRenderParityCases,
  ...directTrailingDotRenderParityCases,
  String.raw`\text{a \textbf{b} c}`,
  String.raw`\textbf{a \textit{b} c}`,
  String.raw`\text{a \textnormal{b} c}`,
  String.raw`\text{a \textsf{b} c}`,
  String.raw`\text{a \texttt{b} c}`,
  String.raw`\text{a \textmd{b} c}`,
  String.raw`\text{a \textup{b} c}`,
  String.raw`\text{a \emph{b} c}`,
  String.raw`\textbf{a \emph{b} c}`,
  String.raw`\emph{a \emph{b} c}`,
  String.raw`\textit{a \emph{b} c}`,
  String.raw`\textit{a \text{b} c}`,
  String.raw`\textbf{a \text{b} c}`,
  String.raw`\texttt{a \text{b} c}`,
  String.raw`\textsf{a \textbf{b} \textit{c} \textbf{\textit{d}} e}`,
  String.raw`\text{a \text{b} c}`,
  String.raw`\text{a {b} c}`,
  String.raw`\textbf{a {b} c}`,
  String.raw`\text{a \textbf{b c} d}`,
  String.raw`\textbf{a \textbf{b c} d}`,
  String.raw`\text{a \textbf{} b}`,
  String.raw`\textbf{a \text{} b}`,
  String.raw`\text{a \textnormal{} b}`,
  String.raw`\text{a \textcolor{red}{b} c}`,
  String.raw`\text{a \textcolor{red}{b c} d}`,
  String.raw`\text{a \color{red}b c}`,
  String.raw`\text{a \color{red}b \color{blue}c}`,
  String.raw`\text{a \textbf{b \color{red}c} d}`,
  String.raw`\text{a \colorbox{yellow}{b} c}`,
  String.raw`\text{a \fcolorbox{red}{blue}{b} c}`,
  String.raw`\text{a \fbox{b} c}`,
  String.raw`\textbf{a \fbox{b c} d}`,
  String.raw`\textbf{a \fbox{b} d}`,
  String.raw`\text{a \raisebox{2pt}{b} c}`,
  String.raw`\text{a \reflectbox{b} c}`,
  String.raw`\text{a \sout{b} c}`,
  String.raw`\textbf{a \sout{b c} d}`,
  String.raw`\text{a \textcircled{b} c}`,
  String.raw`\textbf{a \textcircled{b c} d}`,
  String.raw`\text{a \underline{b} c}`,
  String.raw`\textbf{a \underline{b c} d}`,
  String.raw`\text{a \hbox{b} c}`,
  String.raw`\text{a \hbox{b c} d}`,
  String.raw`\text{a $b+c$ d}`,
  String.raw`\textbf{a $b+c$ d}`,
  String.raw`\text{a \(b+c\) d}`,
  String.raw`\text{a \textbf b}`,
  String.raw`\text{a \fbox b c}`,
  String.raw`\text{a \colorbox{yellow}b}`,
  String.raw`\text{a \raisebox{2pt}b}`,
  String.raw`\text{a \sout b}`,
  String.raw`\text{a \textcircled b}`,
  String.raw`\text{a \'{e} \c{c} \v{s} \H{o} \r{a} \u{g} \=a \.z \"u \~n \`a}`,
  String.raw`\textbf{a \'{e} b}`,
  String.raw`\text{a \^x}`,
  String.raw`\text{a \S\P\dag\ddag\pounds\checkmark\degree}`,
  String.raw`\text{a \textunderscore\textbraceleft\textbraceright}`,
  String.raw`\text{a \i\j\ss\ae\oe\o\AE\OE\O}`,
  String.raw`\text{a \textcolor{red}{}}`,
  String.raw`\text{a \colorbox{yellow}{} c}`,
  String.raw`\text{a \fbox{} c}`,
  String.raw`\text{a \sout{} c}`,
  String.raw`\text{a \textcircled{} c}`,
  String.raw`\text{a {\color{red}b} c}`,
  String.raw`\text{a \it c d}`,
  String.raw`\text{a \bf c \it d}`,
  String.raw`\text{a {\it c} d}`,
  String.raw`\text{\rm c}`,
  String.raw`\text{\sf c}`,
  String.raw`\text{\tt c}`,
  String.raw`\text{\cal c}`,
  String.raw`\textbf{a \it c d}`,
  String.raw`\text{a \textbf{b} {\it c}}`,
  String.raw`\textbf{a {b c} d}`,
  String.raw`\raisebox{2pt}x`,
  String.raw`\raisebox{2pt}[3pt]{x}`,
  String.raw`\raisebox{2pt}[1em][3pt]{hello}`,
  String.raw`\fbox x`,
  String.raw`\colorbox{yellow} x`,
  String.raw`\reflectbox x`,
  String.raw`\bm{x+y}`,
  String.raw`\mathscr{L}`,
  String.raw`\mathsfit{x}`,
  String.raw`\mathnormal{x}`,
  String.raw`\mathbf{x+y}`,
  String.raw`\mathbf x`,
  String.raw`\mathit{abc}`,
  String.raw`\mathsf{x}`,
  String.raw`\mathtt{x}`,
  String.raw`\mathcal{F}`,
  String.raw`\mathbb{R}`,
  String.raw`\mathfrak{g}`,
  String.raw`\boldsymbol{\alpha}`,
  String.raw`\boldsymbol{\frac12}`,
  String.raw`\boldsymbol{\sum_{i=1}^n}`,
  String.raw`\boldsymbol{\overset{a}{b}}`,
  String.raw`\rm x+y`,
  String.raw`\sf x`,
  String.raw`\tt x`,
  String.raw`\bf x`,
  String.raw`\it x`,
  String.raw`\cal A`,
  String.raw`a+\scriptstyle b+\scriptscriptstyle c`,
  String.raw`\textstyle\frac12`,
  String.raw`\mathchoice{D}{T}{S}{SS}`,
  String.raw`\textbf{bold}`,
  String.raw`\textit{a b}`,
  String.raw`\texttt{tt}`,
  String.raw`\textsf{ a b }`,
  String.raw`\textrm{rm}`,
  String.raw`\textnormal{norm}`,
  String.raw`\textmd{a b}`,
  String.raw`\textup{a b}`,
  String.raw`\emph{a b}`,
  String.raw`\textcolor{#ff0000}{x+y}`,
  String.raw`\colorbox{yellow}{x}`,
  String.raw`\fcolorbox{red}{yellow}{x+y}`,
  String.raw`\boxed{x}`,
  String.raw`\boxed{}`,
  String.raw`\boxed{\frac12}^2`,
  String.raw`\fbox{x+y}`,
  String.raw`\fbox{a b}`,
  String.raw`\cancel{x}`,
  String.raw`\bcancel{x+y}`,
  String.raw`\sout{x}`,
  String.raw`\angl{x}`,
  String.raw`\overset{a}{x+y}`,
  String.raw`\overset{a}{+}`,
  String.raw`\underset{a}{\max}`,
  String.raw`\stackrel{a}{b}`,
  String.raw`\overset{a}{b}_i^2`,
  String.raw`\Bigl\langle x \Bigr\rangle`,
  String.raw`\bigr\}`,
  String.raw`\big.`,
  String.raw`a\bmod b`,
  String.raw`\bmod^2`,
  String.raw`a\pmod b`,
  String.raw`a\pmod{b^2}`,
  String.raw`a\mod b`,
  String.raw`[a\mod b]`,
  String.raw`\pod x`,
  String.raw`a\pod{b}`,
  String.raw`\displaystyle a\bmod b`,
  String.raw`\scriptstyle a\bmod b`,
  String.raw`\displaystyle a\pmod b`,
  String.raw`\scriptstyle a\pmod b`,
  String.raw`\scriptscriptstyle a\pmod b`,
  String.raw`\displaystyle a\mod b`,
  String.raw`\scriptstyle a\mod b`,
  String.raw`\scriptscriptstyle a\mod b`,
  String.raw`\displaystyle \pod a`,
  String.raw`\scriptstyle \pod a`,
  String.raw`a\not\in b`,
  String.raw`\not\subset`,
  String.raw`\not\equiv`,
  String.raw`\not=^2`,
  String.raw`\not b`,
  String.raw`\not\frac12`,
  String.raw`\not{}`,
  String.raw`\not\not=`,
  String.raw`\not\alpha`,
  String.raw`\not+`,
  String.raw`\not!`,
  String.raw`\fbox{A \& B}`,
  String.raw`\text{A \& B}`,
  String.raw`\text{a b}`,
  String.raw`\def\red{red}\textcolor\red{x}`,
  String.raw`\def\t{x+y}\boxed\t`,
  String.raw`\def\ds{\displaystyle}\ds\frac12`,
  String.raw`\def\d{\}}\big\d`,
  String.raw`\def\b{x}\textbf\b`,
  String.raw`\def\a{a}\def\b{b}\overset\a\b`,
  ...addedSymbols.map((name) => "\\" + name),
  ...addedFeatureCases,
];

const katexEntry = process.argv[2] ?? process.env.KATEX_MJS;
if (katexEntry) {
  const { default: katex } = await import(pathToFileURL(resolve(katexEntry)).href);
  if (katex.version !== "0.19.1") throw new Error("Expected KaTeX 0.19.1, found " + katex.version);

  function decodeText(text) {
    return text
      .replace(/&#(\d+);/g, (_, n) => String.fromCodePoint(Number(n)))
      .replace(/&#x([0-9a-f]+);/gi, (_, n) => String.fromCodePoint(parseInt(n, 16)))
      .replace(/&nbsp;/g, "\u00a0")
      .replace(/&quot;/g, '"')
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">")
      .replace(/&amp;/g, "&");
  }

  function parseMath(html) {
    const start = html.indexOf("<math");
    const openEnd = html.indexOf(">", start);
    const close = html.lastIndexOf("</math>");
    const inner = html.slice(openEnd + 1, close);
    const root = { tag: "math", attrs: "", childNodes: [] };
    const stack = [root];
    const tags = /<(\/?)([a-zA-Z0-9]+)([^>]*?)(\/?)>|([^<]+)/g;
    let match;
    while ((match = tags.exec(inner))) {
      if (match[5] !== undefined) {
        stack[stack.length - 1].childNodes.push({ text: decodeText(match[5]) });
      } else if (match[1]) {
        while (stack.length > 1) {
          if (stack.pop().tag === match[2]) break;
        }
      } else {
        const node = { tag: match[2], attrs: match[3], childNodes: [] };
        stack[stack.length - 1].childNodes.push(node);
        if (match[4] !== "/") stack.push(node);
      }
    }
    return root;
  }

  function textContent(node) {
    if (node.text !== undefined) return node.text;
    return node.childNodes.map(textContent).join("");
  }

  function normalizedTree(node) {
    if (node.text !== undefined) {
      return [node.text === "\u2009" ? "mtext" : "#text", node.text];
    }
    const tag = node.tag === "mstyle" ? "mrow" : node.tag;
    if (node.tag === "semantics") {
      return normalizedTree(node.childNodes.find((child) => child.tag !== undefined));
    }
    if (!node.childNodes.some((child) => child.tag !== undefined)) {
      return [tag, textContent(node)];
    }
    const children = node.childNodes
      .filter((child) => !(
        tag === "mtd" && child.tag === "mspace" && /width="0"/.test(child.attrs) &&
        /aria-hidden="true"/.test(child.attrs)
      ))
      .map(normalizedTree);
    if (tag === "mrow" && children.length === 1) return children[0];
    if ((tag === "math" || tag === "mtd") && children.length === 1 && children[0][0] === "mrow") {
      return [tag, ...children[0].slice(1)];
    }
    return [tag, ...children];
  }

  const nativeLog = console.log;
  const nativeError = console.error;
  function renderKatex(source, displayMode, extraOptions = {}) {
    console.log = () => {};
    console.error = () => {};
    try {
      return katex.renderToString(source, {
        displayMode, output: "mathml", throwOnError: true, strict: false, ...extraOptions,
      });
    } finally {
      console.log = nativeLog;
      console.error = nativeError;
    }
  }

  let parityChecks = 0;
  function checkParity(source, displayMode, extraOptions = {}) {
    const ours = renderToString(source, { displayMode, ...extraOptions });
    const theirs = renderKatex(source, displayMode, extraOptions);
    deepStrictEqual(
      normalizedTree(parseMath(ours)),
      normalizedTree(parseMath(theirs)),
      JSON.stringify(source) + " displayMode=" + displayMode,
    );
    parityChecks++;
  }
  for (const source of parityCases) {
    checkParity(source, false);
    checkParity(source, true);
  }
  for (const source of trustedParityCases) {
    checkParity(source, false, { trust: true });
    checkParity(source, true, { trust: true });
  }
  for (const source of displayParityCases) checkParity(source, true);
  let errorParityChecks = 0;
  for (const [source, displayMode] of errorParityCases) {
    let oursRejected = false;
    try {
      renderToString(source, { displayMode });
    } catch (error) {
      ok(error instanceof ParseError, "Expected ParseError for " + JSON.stringify(source));
      oursRejected = true;
    }
    let theirsRejected = false;
    try {
      renderKatex(source, displayMode);
    } catch {
      theirsRejected = true;
    }
    ok(oursRejected && theirsRejected,
      "Expected both renderers to reject " + JSON.stringify(source) + " displayMode=" + displayMode);
    errorParityChecks++;
  }
  console.log("KaTeX 0.19.1 normalized MathML parity: " + parityChecks + " expression/mode pairs matched");
  console.log("KaTeX 0.19.1 parse-error parity: " + errorParityChecks + " rejected pairs matched");
}
console.log("Fast Math feature checks: " + checks + " assertions passed");

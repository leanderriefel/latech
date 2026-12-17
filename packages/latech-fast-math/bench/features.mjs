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
  '<mo stretchy="false">(</mo><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow>' +
  '<mspace width="0.3333em"></mspace><mrow><msup><mi>n</mi><mn>2</mn></msup></mrow>' +
  '<mo stretchy="false">)</mo>');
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
  '<mo stretchy="false">(</mo><mi>x</mi><mo stretchy="false">)</mo>');
expectMath(String.raw`a\pmod b^2`,
  '<mi>a</mi><mspace></mspace><mspace width="0.4444em"></mspace>' +
  '<mo stretchy="false">(</mo><mrow><mi mathvariant="normal">m</mi>' +
  '<mi mathvariant="normal">o</mi><mi mathvariant="normal">d</mi></mrow>' +
  '<mspace width="0.3333em"></mspace><mi>b</mi>' +
  '<msup><mo stretchy="false">)</mo><mn>2</mn></msup>');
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
expectError(String.raw`\pmod`, "Expected a math argument", 5);
expectError(String.raw`\mod^2`, "Expected a math argument", 4);
expectError(String.raw`\pod^2`, "Expected a math argument", 4);
expectError(String.raw`\text`, "Expected a text group", 5);
expectError(String.raw`\textbf x`, "Expected a text group", 8);
expectError(String.raw`\text{a \textbf{b} c}`, "Unsupported text command \\textbf", 8);
expectError(String.raw`\frac\not=x`, "Expected a grouped argument for \\not", 5);
expectError(String.raw`\mathrm\not=`, "Expected a grouped argument for \\not", 7);
expectError(String.raw`\newcommand{\mathbf}{x}`, "Already defined \\mathbf", 12);
expectError(String.raw`\renewcommand{\color}{x}`, "Cannot redefine \\color", 14);
expectError(String.raw`\def\color{x}`, "Cannot redefine \\color", 4);
expectError(String.raw`\textcolor{red}{\unknown}`, "Unsupported command \\unknown", 16);
expectError(String.raw`\def\c{rgb(1,2,3)}\textcolor{\c}{x}`, 'Invalid color "rgb(1,2,3)"', 7);
expectError(String.raw`\def\t{x+y}\boxed\unknown`, "Unsupported command \\unknown", 17);
expectError("\\displaystyle ".repeat(65) + "x", "Expression nesting exceeds 64", 909);
expectError("\\mathbf{".repeat(65) + "x" + "}".repeat(65), "Expression nesting exceeds 64", 263);
expectError("\\color{red} ".repeat(65) + "x", "Expression nesting exceeds 64", 779);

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

const addedSymbols = "And Box Bumpeq Cap Cup Diamond Doteq Finv Game Join Lleftarrow Lsh P Rrightarrow Rsh S Subset Supset Vdash Vvdash allowbreak amalg angle approxeq backepsilon backprime backsim backsimeq barwedge because beth between bigcirc bigsqcup bigstar bigtriangledown bigtriangleup biguplus blacklozenge blacksquare blacktriangle blacktriangledown blacktriangleleft blacktriangleright bowtie boxdot boxminus boxplus boxtimes bumpeq cdotp centerdot checkmark circeq circlearrowleft circlearrowright circledR circledS circledcirc circleddash clubsuit complement curlyeqprec curlyeqsucc curlyvee curlywedge curvearrowleft curvearrowright dag dagger daleth dashleftarrow dashrightarrow ddag ddagger degree diagdown diagup diamondsuit digamma divideontimes doteqdot dotplus doublebarwedge doublecap doublecup downdownarrows downharpoonleft downharpoonright eqcirc eqsim eqslantgtr eqslantless eth fallingdotseq flat frown geqq geqslant ggg gggtr gimel gnapprox gneq gneqq gnsim gt gtrapprox gtrdot gtreqless gtreqqless gtrless gtrsim heartsuit hslash imageof intercal intop ldotp leadsto leftarrowtail leftharpoondown leftharpoonup leftleftarrows leftrightarrows leftrightsquigarrow leftthreetimes leqq leqslant lessapprox lessdot lesseqgtr lesseqqgtr lessgtr lesssim lhd lll llless lnapprox lneq lneqq lnsim looparrowleft looparrowright lozenge lt ltimes maltese mathellipsis mathsterling measuredangle mho multimap nLeftarrow nLeftrightarrow nRightarrow nVDash nVdash natural ncong nearrow ngeq ngtr nleftarrow nleftrightarrow nleq nless nmid nobreak nobreakspace nparallel nprec npreceq nrightarrow nsim nsubseteq nsucc nsucceq nsupseteq ntriangleleft ntrianglelefteq ntriangleright ntrianglerighteq nvDash nvdash nwarrow oiiint oiint origof owns pitchfork pounds precapprox preccurlyeq precnapprox precneqq precnsim precsim prime restriction rhd rightarrowtail rightharpoondown rightharpoonup rightleftarrows rightrightarrows rightsquigarrow rightthreetimes risingdotseq rtimes searrow sharp shortmid shortparallel smallfrown smallint smallsetminus smallsmile smile space spadesuit sphericalangle sqsubset sqsubseteq sqsupset sqsupseteq square subseteqq subsetneq subsetneqq succapprox succcurlyeq succnapprox succneqq succnsim succsim supseteqq supsetneq supsetneqq surd swarrow therefore thickapprox thicksim triangle triangledown triangleleft trianglelefteq triangleq triangleright trianglerighteq twoheadleftarrow twoheadrightarrow unlhd unrhd upharpoonleft upharpoonright upuparrows vDash varpropto vartriangle vartriangleleft vartriangleright varvdots veebar wp wr yen".split(" ");
for (const name of addedSymbols) {
  checks++;
  const markup = renderToString("\\" + name);
  ok(markup.startsWith(INLINE) && markup.endsWith("</math>"), name);
}
ok(addedSymbols.length >= 250, "Expected the expanded symbol set");

const parityCases = [
  ...validSources,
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

  let parityChecks = 0;
  for (const source of parityCases) {
    for (const displayMode of [false, true]) {
      const ours = renderToString(source, { displayMode });
      const theirs = katex.renderToString(source, {
        displayMode, output: "mathml", throwOnError: true, strict: false,
      });
      deepStrictEqual(
        normalizedTree(parseMath(ours)),
        normalizedTree(parseMath(theirs)),
        JSON.stringify(source) + " displayMode=" + displayMode,
      );
      parityChecks++;
    }
  }
  console.log("KaTeX 0.19.1 normalized MathML parity: " + parityChecks + " expression/mode pairs matched");
}
console.log("Fast Math feature checks: " + checks + " assertions passed");

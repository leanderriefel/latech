export type TrustContext = {
  command: "\\href" | "\\url" | "\\includegraphics" | "\\htmlClass" | "\\htmlId" |
    "\\htmlStyle" | "\\htmlData";
  url?: string;
  protocol?: string;
  class?: string;
  id?: string;
  style?: string;
  attributes?: Record<string, string>;
};

export type TrustFunction = (context: TrustContext) => boolean;

export interface RenderOptions {
  displayMode?: boolean;
  trust?: boolean | TrustFunction;
}

export class ParseError extends Error {
  /** Zero-based UTF-16 offset in the source expression. */
  readonly position: number;

  constructor(message: string, position: number) {
    super(message);
    this.name = "ParseError";
    this.position = position;
  }
}

// What the parser throws. `renderToString` turns it into a ParseError. An Error object records the
// call stack, which is slow inside the parser and wasted when the parser recovers.
class Failure {
  constructor(readonly message: string, public position: number) {}
}

// A trust function may throw a ParseError of its own.
function isFailure(error: unknown): error is Failure {
  return error instanceof Failure || error instanceof ParseError;
}

const INLINE_MATH = '<math xmlns="http://www.w3.org/1998/Math/MathML">';
const DISPLAY_MATH = '<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">';
const EMPTY_ROW = "<mrow></mrow>";
const SHOW_SPACE_MARKER = "\uE007";
const SHOW_SPACE_MARKER_CODE = 0xE007;
const TEXT_SPACE_MARKER = "\uE008";
const TEXT_SPACE_MARKER_CODE = 0xE008;
const TAG_GLUE = '<mtd class="mtr-glue"></mtd>';
const TAG_NUMBER = '<mtd class="mml-eqn-num"></mtd>';
const TABLE_ROW_STRUT = rowStrut(1);
const ZERO_HEIGHT_AND_DEPTH = ' height="0" depth="0"';
const PRIME = '<mo lspace="0" rspace="0">′</mo>';
const MAX_SOURCE_LENGTH = 32_768;
const MAX_DEPTH = 64;

// Most formulas need few of the tables, so sets are filled when first queried.
function lazySet<T = string>(values: () => Iterable<T>): { has(value: T): boolean } {
  let set: Set<T> | undefined;
  return { has: (value) => (set ??= new Set(values())).has(value) };
}

const enum Code {
  Tab = 9,
  LineFeed = 10,
  CarriageReturn = 13,
  Space = 32,
  Hash = 35,
  Dollar = 36,
  Percent = 37,
  Ampersand = 38,
  Prime = 39,
  Star = 42,
  Plus = 43,
  Comma = 44,
  Minus = 45,
  Dot = 46,
  OpenBracket = 91,
  Backslash = 92,
  CloseBracket = 93,
  Superscript = 94,
  Subscript = 95,
  OpenBrace = 123,
  Pipe = 124,
  CloseBrace = 125,
}

const enum End {
  // Lists with control terminators sort before character-only lists.
  Fence = -2,
  Stack = -1,
  Cell = Code.Ampersand,
  Index = Code.CloseBracket,
  Group = Code.CloseBrace,
  Source = 0x1_0000,
}

const enum MathStyle {
  Display,
  Text,
  Script,
  ScriptScript,
}

const enum AtomContext {
  List,
  Argument,
  SimpleArgument,
}

const enum TableLayout {
  Matrix,
  SmallMatrix,
  Cases,
  Gathered,
  Aligned,
  AlignedAt,
  Array,
  Subarray,
  CD,
}

const enum CommandKind {
  PlainFraction,
  Fraction,
  Sqrt,
  Left,
  Right,
  Begin,
  Limits,
  Phantom,
  Substack,
  MathChoice,
  Mathrm,
  Font,
  FontDeclaration,
  Style,
  Text,
  TextFont,
  OperatorName,
  HorizontalMark,
  Underline,
  Infix,
  Arrow,
  Accent,
  TextAccent,
  Field,
  Color,
  TextColor,
  Enclose,
  Boxed,
  TextBox,
  Stack,
  DelimiterSize,
  Mod,
  Not,
  Expansion,
  MathClass,
  MathOp,
  Middle,
  Kern,
  Spacing,
  Rule,
  Lap,
  Pmb,
  Vcenter,
  RaiseBox,
  ReflectBox,
  MathReflectBox,
  Verb,
  Sizing,
  Macro,
  Tag,
  NoTag,
  Href,
  Url,
  Html,
  IncludeGraphics,
  Char,
  Relax,
  DotsOrd,
  DotsISpace,
  BinRel,
  HtmlMathml,
  BraketSpacing,
}

type MathFont =
  | ""
  | "normal"
  | "bold"
  | "italic"
  | "sans-serif"
  | "monospace"
  | "script"
  | "double-struck"
  | "fraktur"
  | "sans-serif-italic"
  | "boldsymbol";

const mathFontVariant: Record<Exclude<MathFont, "" | "normal" | "boldsymbol">, string> = {
  bold: "bold",
  italic: "italic",
  "sans-serif": "sans-serif",
  monospace: "monospace",
  script: "script",
  "double-struck": "double-struck",
  fraktur: "fraktur",
  "sans-serif-italic": "sans-serif-italic",
};

const mathFonts: Record<string, MathFont | undefined> = {
  __proto__: null!,
  mathrm: "normal", mathit: "italic", mathbf: "bold", mathnormal: "",
  mathsfit: "sans-serif-italic", mathbb: "double-struck", mathcal: "script",
  mathfrak: "fraktur", mathscr: "script", mathsf: "sans-serif", mathtt: "monospace",
  boldsymbol: "boldsymbol", bm: "boldsymbol",
  Bbb: "double-struck", bold: "bold", frak: "fraktur",
};

const fontDeclarations: Record<string, MathFont | undefined> = {
  __proto__: null!,
  rm: "normal", sf: "sans-serif", tt: "monospace", bf: "bold", it: "italic", cal: "script",
};

const mathStyles: Record<string, MathStyle | undefined> = {
  __proto__: null!,
  displaystyle: MathStyle.Display,
  textstyle: MathStyle.Text,
  scriptstyle: MathStyle.Script,
  scriptscriptstyle: MathStyle.ScriptScript,
};

const textFonts: Record<string, string | undefined> = {
  __proto__: null!,
  text: "", textrm: "", textnormal: "", textsf: "sans-serif", texttt: "monospace",
  textbf: "bold", textmd: "", textit: "italic", textup: "", emph: "italic", hbox: "",
};

const primitiveArgumentCommands = lazySet(() => [
  "frac", "dfrac", "tfrac", "cfrac", "binom", "dbinom", "tbinom",
  "genfrac", "html@mathml", "relax",
  "int", "iint", "iiint", "oint", "oiint", "oiiint",
  ...Object.keys(mathFonts).filter((name) => name !== "boldsymbol" && name !== "bm"),
  ...Object.keys(textFonts).filter((name) => name !== "hbox"),
]);

const primitiveArgumentRejectCommands = lazySet(() => [
  ",", ":", ";", "!", ">", "quad", "qquad", "enspace", "medspace",
  "thickspace", "thinspace", "negthinspace",
]);

const mathSizes: Record<string, string | undefined> = {
  __proto__: null!,
  tiny: "0.5em", sixptsize: "0.6em", scriptsize: "0.7em", footnotesize: "0.8em",
  small: "0.9em", normalsize: "1em", large: "1.2em", Large: "1.44em",
  LARGE: "1.728em", huge: "2.074em", Huge: "2.488em",
};
const mathSizeCategories: Record<string, number | undefined> = {
  __proto__: null!,
  tiny: 2, sixptsize: 2, scriptsize: 1, footnotesize: 1,
};

const mathClassNames: Record<string, "ord" | "bin" | "rel" | "open" | "close" | "punct" | "inner" | undefined> =
  Object.assign(Object.create(null), {
    mathord: "ord", mathbin: "bin", mathrel: "rel", mathopen: "open",
    mathclose: "close", mathpunct: "punct", mathinner: "inner",
  });

const primitiveArgumentControlNames = lazySet(() => [
  "mathop", ...Object.keys(mathClassNames),
]);

// Commands introduced after the frozen baseline reject in unbraced positions where
// KaTeX rejects; older accepted forms keep their frozen differential output.
const postBaselinePrimitiveRejectedKinds = lazySet<CommandKind>(() => [
  CommandKind.Char, CommandKind.BinRel, CommandKind.Spacing, CommandKind.DotsISpace,
  CommandKind.Href, CommandKind.Url, CommandKind.Html, CommandKind.IncludeGraphics,
  CommandKind.NoTag,
]);

const postBaselineScannedRejectedKinds = lazySet<CommandKind>(() => [
  CommandKind.Char, CommandKind.BinRel, CommandKind.HtmlMathml,
  CommandKind.Href, CommandKind.Url, CommandKind.Html, CommandKind.IncludeGraphics,
]);

const encloseNotations: Record<string, string | undefined> = {
  __proto__: null!,
  cancel: "updiagonalstrike",
  bcancel: "downdiagonalstrike",
  xcancel: "updiagonalstrike downdiagonalstrike",
  sout: "horizontalstrike",
  phase: "phasorangle",
};

const textBoxes: Record<string, string | undefined> = {
  __proto__: null!,
  fbox: "box", angl: "actuarial", colorbox: "colorbox", fcolorbox: "fcolorbox",
};

const delimiterSizes: Record<string, { size: string; fence: boolean } | undefined> =
  Object.assign(Object.create(null), {
    big: { size: "1.2em", fence: false }, bigl: { size: "1.2em", fence: true },
    bigr: { size: "1.2em", fence: true }, bigm: { size: "1.2em", fence: false },
    Big: { size: "1.8em", fence: false }, Bigl: { size: "1.8em", fence: true },
    Bigr: { size: "1.8em", fence: true }, Bigm: { size: "1.8em", fence: false },
    bigg: { size: "2.4em", fence: false }, biggl: { size: "2.4em", fence: true },
    biggr: { size: "2.4em", fence: true }, biggm: { size: "2.4em", fence: false },
    Bigg: { size: "3em", fence: false }, Biggl: { size: "3em", fence: true },
    Biggr: { size: "3em", fence: true }, Biggm: { size: "3em", fence: false },
  });



type TagMode = "none" | "auto" | "manual";
type TablePreamble = "none" | "array" | "subarray" | "pairs";
type TableEnvironment = {
  name: string;
  layout: TableLayout;
  cellStyle: MathStyle;
  prefix: string;
  suffix: string;
  matrixStar: boolean;
  optionalPosition: boolean;
  requiresDisplay: boolean;
  tagMode: TagMode;
  preamble: TablePreamble;
  singleRow: boolean;
  emptySingleRow: boolean;
  maxColumns: number | undefined;
};

type TableEnvironmentOptions = {
  layout: TableLayout;
  cellStyle: MathStyle;
  opening?: string;
  closing?: string;
  matrixStar?: boolean;
  optionalPosition?: boolean;
  requiresDisplay?: boolean;
  tagMode?: TagMode;
  preamble?: TablePreamble;
  singleRow?: boolean;
  emptySingleRow?: boolean;
  maxColumns?: number;
};

function tableEnvironment(name: string, options: TableEnvironmentOptions): TableEnvironment {
  const { layout, cellStyle } = options;
  const opening = options.opening ?? "";
  const closing = options.closing ?? "";
  const small = cellStyle === MathStyle.Script;
  const display = cellStyle === MathStyle.Display;
  const tableStyle = layout === TableLayout.AlignedAt ? ' style="border-collapse:collapse"' :
    layout === TableLayout.Array ? ' style="border-spacing:0"' : small ? ' style="border-spacing:0 0.1em"' : "";
  const table = '<mtable scriptlevel="' + (small ? 1 : 0) + '" displaystyle="' + display + '"' + tableStyle + ">";
  const wrapped = opening !== "" || closing !== "";
  const prefix = wrapped ? "<mrow>" + fence(opening, "prefix") + table : table;
  const suffix = wrapped ? "</mtable>" + fence(closing, "postfix") + "</mrow>" : "</mtable>";
  return {
    name,
    layout,
    cellStyle,
    prefix,
    suffix,
    matrixStar: options.matrixStar ?? false,
    optionalPosition: options.optionalPosition ?? false,
    requiresDisplay: options.requiresDisplay ?? false,
    tagMode: options.tagMode ?? "none",
    preamble: options.preamble ?? "none",
    singleRow: options.singleRow ?? false,
    emptySingleRow: options.emptySingleRow ?? false,
    maxColumns: options.maxColumns,
  };
}

let tableEnvironments: Map<string, TableEnvironment> | undefined;
let envStates: Uint8Array | undefined;
let envWords: (TableEnvironment | undefined)[] | undefined;

function ensureTableEnvironments(): void {
  if (tableEnvironments !== undefined) return;
  const envs = new Map<string, TableEnvironment>([
    ["cases", tableEnvironment("cases", {
      layout: TableLayout.Cases, cellStyle: MathStyle.Text, opening: "{",
    })],
    ["dcases", tableEnvironment("dcases", {
      layout: TableLayout.Cases, cellStyle: MathStyle.Display, opening: "{",
    })],
    ["rcases", tableEnvironment("rcases", {
      layout: TableLayout.Cases, cellStyle: MathStyle.Text, closing: "}",
    })],
    ["drcases", tableEnvironment("drcases", {
      layout: TableLayout.Cases, cellStyle: MathStyle.Display, closing: "}",
    })],
    ["aligned", tableEnvironment("aligned", {
      layout: TableLayout.Aligned, cellStyle: MathStyle.Display,
      optionalPosition: true, emptySingleRow: true,
    })],
    ["align", tableEnvironment("align", {
      layout: TableLayout.Aligned, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "auto", emptySingleRow: true,
    })],
    ["align*", tableEnvironment("align*", {
      layout: TableLayout.Aligned, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "manual", emptySingleRow: true,
    })],
    ["split", tableEnvironment("split", {
      layout: TableLayout.Aligned, cellStyle: MathStyle.Display,
      requiresDisplay: true, emptySingleRow: true, maxColumns: 2,
    })],
    ["alignedat", tableEnvironment("alignedat", {
      layout: TableLayout.AlignedAt, cellStyle: MathStyle.Display,
      optionalPosition: true, preamble: "pairs", emptySingleRow: true,
    })],
    ["alignat", tableEnvironment("alignat", {
      layout: TableLayout.AlignedAt, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "auto", preamble: "pairs", emptySingleRow: true,
    })],
    ["alignat*", tableEnvironment("alignat*", {
      layout: TableLayout.AlignedAt, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "manual", preamble: "pairs", emptySingleRow: true,
    })],
    ["gathered", tableEnvironment("gathered", {
      layout: TableLayout.Gathered, cellStyle: MathStyle.Display,
      optionalPosition: true, emptySingleRow: true,
    })],
    ["gather", tableEnvironment("gather", {
      layout: TableLayout.Gathered, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "auto", emptySingleRow: true,
    })],
    ["gather*", tableEnvironment("gather*", {
      layout: TableLayout.Gathered, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "manual", emptySingleRow: true,
    })],
    ["equation", tableEnvironment("equation", {
      layout: TableLayout.Gathered, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "auto", singleRow: true, emptySingleRow: true, maxColumns: 1,
    })],
    ["equation*", tableEnvironment("equation*", {
      layout: TableLayout.Gathered, cellStyle: MathStyle.Display,
      requiresDisplay: true, tagMode: "manual", singleRow: true, emptySingleRow: true, maxColumns: 1,
    })],
    ["subarray", tableEnvironment("subarray", {
      layout: TableLayout.Subarray, cellStyle: MathStyle.Script,
      preamble: "subarray", maxColumns: 1,
    })],
    ["array", tableEnvironment("array", {
      layout: TableLayout.Array, cellStyle: MathStyle.Text, optionalPosition: true, preamble: "array",
    })],
    ["darray", tableEnvironment("darray", {
      layout: TableLayout.Array, cellStyle: MathStyle.Display, optionalPosition: true, preamble: "array",
    })],
    ["CD", tableEnvironment("CD", {
      layout: TableLayout.CD, cellStyle: MathStyle.Display, requiresDisplay: true,
    })],
  ]);
  for (const [prefix, opening, closing] of [
    ["", "", ""], ["p", "(", ")"], ["b", "[", "]"], ["B", "{", "}"], ["v", "∣", "∣"], ["V", "∥", "∥"],
  ] satisfies [string, string, string][]) {
    for (const suffix of ["", "*"]) {
      const matrixName = prefix + "matrix" + suffix;
      const smallName = prefix + "smallmatrix" + suffix;
      envs.set(matrixName, tableEnvironment(matrixName, {
        layout: TableLayout.Matrix, cellStyle: MathStyle.Text,
        opening, closing, matrixStar: suffix === "*",
      }));
      envs.set(smallName, tableEnvironment(smallName, {
        layout: TableLayout.SmallMatrix, cellStyle: MathStyle.Script,
        opening, closing, matrixStar: suffix === "*",
      }));
    }
  }
  const states = new Uint8Array(64 * 200);
  const words: (TableEnvironment | undefined)[] = [undefined, undefined];
  for (const [envName, env] of envs) {
    let state = 1;
    for (let i = 0; i < envName.length; i++) {
      const code = envName.charCodeAt(i);
      const slot = state * 64 + (code === Code.Star ? 0 : (code & 63));
      if (states[slot] === 0) states[slot] = words.push(undefined) - 1;
      state = states[slot]!;
    }
    words[state] = env;
  }
  tableEnvironments = envs;
  envStates = states;
  envWords = words;
}

const alignmentStyles = {
  l: "text-align:left",
  c: "text-align:center;text-align:-webkit-center",
  r: "text-align:right;text-align:-webkit-right",
};
type Alignment = keyof typeof alignmentStyles;
type ColumnToken = { symbol: Alignment | "|" | ":" | "@"; position: number };
type TableCell = { body: string; style: string; span: number };
type TableRow = string | HorizontalRule;
type RuleRange = { first: number; last: number; position: number };
type HorizontalRule =
  | { kind: "full"; dashed: boolean; repeated: boolean }
  | { kind: "partial"; ranges: RuleRange[] };

const MAX_COLUMNS = 1000;
const MAX_TABLE_SLOTS = 262_144;
const RULE_WIDTH = "max(1px,0.04em)";
const pointsPerUnit = new Map([
  ["pt", 1], ["bp", 72.27 / 72], ["pc", 12], ["mm", 72.27 / 25.4],
  ["cm", 72.27 / 2.54], ["in", 72.27], ["em", 10], ["ex", 4.3],
]);
const rulePointsPerUnit = new Map([
  ...pointsPerUnit,
  ["ex", 4.31], ["mu", 10 / 18], ["px", 72.27 / 72], ["sp", 1 / 65536],
  ["dd", 1238 / 1157], ["cc", 14856 / 1157], ["nd", 685 / 642], ["nc", 1370 / 107],
]);

function scriptTags(spacing: string) {
  return {
    sup: "<msup" + spacing + ">", sub: "<msub" + spacing + ">", both: "<msubsup" + spacing + ">",
    over: "<mover" + spacing + ">", under: "<munder" + spacing + ">", limits: "<munderover" + spacing + ">",
  };
}

const plainScripts = scriptTags("");
const functionScripts = scriptTags(' style="margin-inline:0.166667em"');

type LimitPlacement = "side" | "movable" | "fixed";
type SymbolTable = Record<string, string | undefined>;
type MathLength = { number: number; unit: string };

type Operator = { markup: string } & (
  | { defaultLimits: "fixed"; kind: "mark"; mark: "brace" | "overbracket" | "underbracket" }
  | { defaultLimits: "side" | "movable"; kind: "symbol" }
  | { defaultLimits: "side" | "movable"; kind: "function"; base: string; displayLimits?: boolean }
  | { defaultLimits: "side" | "movable" | "fixed"; kind: "mathop" }
);

type Atom = string | Operator;
type FractionRule = "default" | "none" | { em: number; mu: boolean };
const fractionAttributes: Record<MathStyle, string> = {
  [MathStyle.Display]: ' scriptlevel="0" displaystyle="true"',
  [MathStyle.Text]: ' scriptlevel="0" displaystyle="false"',
  [MathStyle.Script]: ' scriptlevel="1" displaystyle="false"',
  [MathStyle.ScriptScript]: ' scriptlevel="2" displaystyle="false"',
};
type InfixFraction = "over" | "atop" | "above" | readonly [opening: string, closing: string];
type Declaration =
  | { declaration: "style"; style: MathStyle }
  | { declaration: "font"; font: MathFont }
  | { declaration: "color"; color: string }
  | { declaration: "size"; size: string; category: number }
  | { declaration: "not" };
type ListItem =
  | Atom
  | { infix: InfixFraction; position: number }
  | Declaration
  | { prefix: string; atom: Atom };
const infixFractions = new Map<string, InfixFraction>([
  ["over", "over"], ["atop", "atop"], ["above", "above"],
  ["choose", ["(", ")"]], ["brace", ["{", "}"]], ["brack", ["[", "]"]],
]);

// Symbols are stored as characters. Their markup is built when a formula first uses them.
const identifierSymbols: SymbolTable = {
  __proto__: null!,
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ϵ", varepsilon: "ε", zeta: "ζ", eta: "η",
  theta: "θ", vartheta: "ϑ", iota: "ι", kappa: "κ", varkappa: "ϰ", lambda: "λ", mu: "μ", nu: "ν",
  xi: "ξ", omicron: "ο", pi: "π", varpi: "ϖ", rho: "ρ", varrho: "ϱ", sigma: "σ", varsigma: "ς",
  tau: "τ", upsilon: "υ", phi: "ϕ", varphi: "φ", chi: "χ", psi: "ψ", omega: "ω", infty: "∞",
  partial: "∂", nabla: "∇", ell: "ℓ", hbar: "ℏ", imath: "ı", jmath: "ȷ", Re: "ℜ", Im: "ℑ",
  emptyset: "∅", varnothing: "∅", aleph: "ℵ", flat: "♭", natural: "♮", clubsuit: "♣", wp: "℘",
  sharp: "♯", diamondsuit: "♢", heartsuit: "♡", spadesuit: "♠", S: "§", P: "¶", dag: "†", ddag: "‡",
  hslash: "ℏ", triangledown: "▽", lozenge: "◊", circledS: "Ⓢ", circledR: "®", measuredangle: "∡",
  mho: "℧", Finv: "Ⅎ", Game: "⅁", backprime: "‵", blacktriangle: "▲", blacktriangledown: "▼",
  blacksquare: "■", blacklozenge: "⧫", bigstar: "★", sphericalangle: "∢", complement: "∁", eth: "ð",
  diagup: "╱", diagdown: "╲", square: "□", Box: "□", Diamond: "◊", yen: "¥", checkmark: "✓", beth: "ℶ",
  daleth: "ℸ", gimel: "ℷ", digamma: "ϝ", angle: "∠", triangle: "△", surd: "√", varvdots: "⋮",
  degree: "°", pounds: "£", mathsterling: "£", maltese: "✠", "@imath": "\ue131", "@jmath": "\ue237",
};
const uprightSymbols: SymbolTable = {
  __proto__: null!,
  Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π", Sigma: "Σ", Upsilon: "Υ", Phi: "Φ",
  Psi: "Ψ", Omega: "Ω", forall: "∀", exists: "∃", nexists: "∄", neg: "¬", lnot: "¬", top: "⊤", bot: "⊥",
  "#": "#", "&": "&", "$": "$", backslash: "\\", "\ue000": "∣", "\ue001": "∥", vert: "∣", Vert: "∥",
};
const operatorSymbols: SymbolTable = {
  __proto__: null!,
  times: "×", cdot: "⋅", div: "÷", pm: "±", mp: "∓", ast: "∗", star: "⋆", circ: "∘", bullet: "∙",
  oplus: "⊕", ominus: "⊖", otimes: "⊗", oslash: "⊘", cap: "∩", cup: "∪", setminus: "∖", land: "∧",
  wedge: "∧", lor: "∨", vee: "∨", le: "≤", leq: "≤", ge: "≥", geq: "≥", ne: "≠", neq: "≠", approx: "≈",
  sim: "∼", simeq: "≃", cong: "≅", equiv: "≡", propto: "∝", in: "∈", notin: "∉", ni: "∋", subset: "⊂",
  subseteq: "⊆", supset: "⊃", supseteq: "⊇", prec: "≺", preceq: "⪯", succ: "≻", succeq: "⪰", mid: "∣",
  parallel: "∥", perp: "⊥", to: "→", rightarrow: "→", gets: "←", leftarrow: "←", leftrightarrow: "↔",
  Rightarrow: "⇒", Leftarrow: "⇐", Leftrightarrow: "⇔", mapsto: "↦", uparrow: "↑", downarrow: "↓",
  updownarrow: "↕", Uparrow: "⇑", Downarrow: "⇓", Updownarrow: "⇕", longrightarrow: "⟶",
  longleftarrow: "⟵", longleftrightarrow: "⟷", longmapsto: "⟼", Longrightarrow: "⟹", Longleftarrow: "⟸",
  Longleftrightarrow: "⟺", hookrightarrow: "↪", hookleftarrow: "↩", rightleftharpoons: "⇌",
  leftrightharpoons: "⇋", ll: "≪", gg: "≫", asymp: "≍", doteq: "≐", models: "⊨", vdash: "⊢", dashv: "⊣",
  sqcup: "⊔", sqcap: "⊓", uplus: "⊎", odot: "⊙", circledast: "⊛", diamond: "⋄", ldots: "…", ddots: "⋱",
  "%": "%", _: "_", "@cdots": "⋯", bowtie: "⋈", smile: "⌣", sqsubseteq: "⊑", sqsupseteq: "⊒",
  frown: "⌢", owns: "∋", ldotp: ".", cdotp: "⋅", bigcirc: "◯", ddagger: "‡", wr: "≀", amalg: "⨿",
  And: "&", nearrow: "↗", searrow: "↘", leftharpoonup: "↼", rightharpoonup: "⇀", swarrow: "↙",
  leftharpoondown: "↽", rightharpoondown: "⇁", nwarrow: "↖", nless: "≮", lneq: "⪇", lneqq: "≨",
  lnsim: "⋦", lnapprox: "⪉", nprec: "⊀", npreceq: "⋠", precnsim: "⋨", precnapprox: "⪹", nsim: "≁",
  nmid: "∤", nvdash: "⊬", nvDash: "⊭", ntriangleleft: "⋪", ntrianglelefteq: "⋬", subsetneq: "⊊",
  subsetneqq: "⫋", ngtr: "≯", gneq: "⪈", gneqq: "≩", gnsim: "⋧", gnapprox: "⪊", nsucc: "⊁",
  nsucceq: "⋡", succnsim: "⋩", succnapprox: "⪺", ncong: "≆", nparallel: "∦", nVDash: "⊯",
  ntriangleright: "⋫", ntrianglerighteq: "⋭", supsetneq: "⊋", supsetneqq: "⫌", nVdash: "⊮",
  precneqq: "⪵", succneqq: "⪶", unlhd: "⊴", unrhd: "⊵", nleftarrow: "↚", nrightarrow: "↛",
  nLeftarrow: "⇍", nRightarrow: "⇏", nleftrightarrow: "↮", nLeftrightarrow: "⇎", vartriangle: "△",
  leqq: "≦", leqslant: "⩽", eqslantless: "⪕", lesssim: "≲", lessapprox: "⪅", approxeq: "≊",
  lessdot: "⋖", lll: "⋘", lessgtr: "≶", lesseqgtr: "⋚", lesseqqgtr: "⪋", doteqdot: "≑",
  risingdotseq: "≓", fallingdotseq: "≒", backsim: "∽", backsimeq: "⋍", subseteqq: "⫅", Subset: "⋐",
  sqsubset: "⊏", preccurlyeq: "≼", curlyeqprec: "⋞", precsim: "≾", precapprox: "⪷",
  vartriangleleft: "⊲", trianglelefteq: "⊴", vDash: "⊨", Vvdash: "⊪", smallsmile: "⌣", smallfrown: "⌢",
  bumpeq: "≏", Bumpeq: "≎", geqq: "≧", geqslant: "⩾", eqslantgtr: "⪖", gtrsim: "≳", gtrapprox: "⪆",
  gtrdot: "⋗", ggg: "⋙", gtrless: "≷", gtreqless: "⋛", gtreqqless: "⪌", eqcirc: "≖", circeq: "≗",
  triangleq: "≜", thicksim: "∼", thickapprox: "≈", supseteqq: "⫆", Supset: "⋑", sqsupset: "⊐",
  succcurlyeq: "≽", curlyeqsucc: "⋟", succsim: "≿", succapprox: "⪸", vartriangleright: "⊳",
  trianglerighteq: "⊵", Vdash: "⊩", shortmid: "∣", shortparallel: "∥", between: "≬", pitchfork: "⋔",
  varpropto: "∝", blacktriangleleft: "◀", therefore: "∴", backepsilon: "∍", blacktriangleright: "▶",
  because: "∵", llless: "⋘", gggtr: "⋙", lhd: "⊲", rhd: "⊳", eqsim: "≂", Join: "⋈", Doteq: "≑",
  dotplus: "∔", smallsetminus: "∖", Cap: "⋒", Cup: "⋓", doublebarwedge: "⩞", boxminus: "⊟",
  boxplus: "⊞", divideontimes: "⋇", ltimes: "⋉", rtimes: "⋊", leftthreetimes: "⋋", rightthreetimes: "⋌",
  curlywedge: "⋏", curlyvee: "⋎", circleddash: "⊝", centerdot: "⋅", intercal: "⊺", doublecap: "⋒",
  doublecup: "⋓", boxtimes: "⊠", dashrightarrow: "⇢", dashleftarrow: "⇠", leftleftarrows: "⇇",
  leftrightarrows: "⇆", Lleftarrow: "⇚", twoheadleftarrow: "↞", leftarrowtail: "↢", looparrowleft: "↫",
  curvearrowleft: "↶", circlearrowleft: "↺", Lsh: "↰", upuparrows: "⇈", upharpoonleft: "↿",
  downharpoonleft: "⇃", origof: "⊶", imageof: "⊷", multimap: "⊸", leftrightsquigarrow: "↭",
  rightrightarrows: "⇉", rightleftarrows: "⇄", twoheadrightarrow: "↠", rightarrowtail: "↣",
  looparrowright: "↬", curvearrowright: "↷", circlearrowright: "↻", Rsh: "↱", downdownarrows: "⇊",
  upharpoonright: "↾", downharpoonright: "⇂", rightsquigarrow: "⇝", leadsto: "⇝", Rrightarrow: "⇛",
  restriction: "↾", gt: ">", nsubseteq: "⊈", nsupseteq: "⊉", lt: "<", ngeq: "≱", nleq: "≰",
  barwedge: "⊼", veebar: "⊻", circledcirc: "⊚", boxdot: "⊡", bigtriangleup: "△", bigtriangledown: "▽",
  dagger: "†", triangleleft: "◃", triangleright: "▹", mathellipsis: "…", notni: "∌", gvertneqq: "≩",
  lvertneqq: "≨", ngeqq: "≱", ngeqslant: "≱", nleqq: "≰", nleqslant: "≰", nshortmid: "∤",
  nshortparallel: "∦", nsubseteqq: "⊈", nsupseteqq: "⊉", varsubsetneq: "⊊", varsubsetneqq: "⫋",
  varsupsetneq: "⊋", varsupsetneqq: "⫌", "@gvertneqq": "\ue00d", "@lvertneqq": "\ue00c",
  "@ngeqq": "\ue00e", "@ngeqslant": "\ue00f", "@nleqq": "\ue011", "@nleqslant": "\ue010",
  "@not": "\ue020", "@nshortmid": "\ue006", "@nshortparallel": "\ue007", "@nsubseteqq": "\ue016",
  "@nsupseteqq": "\ue018", "@varsubsetneq": "\ue01a", "@varsubsetneqq": "\ue017",
  "@varsupsetneq": "\ue01b", "@varsupsetneqq": "\ue019",
};

const largeOperators: Record<"side" | "movable", SymbolTable> = {
  side: { __proto__: null!, int: "∫", iint: "∬", iiint: "∭", oint: "∮", oiint: "∯", oiiint: "∰" },
  movable: {
    __proto__: null!,
    sum: "∑", prod: "∏", coprod: "∐", bigcup: "⋃", bigcap: "⋂", bigvee: "⋁", bigwedge: "⋀",
    bigoplus: "⨁", bigotimes: "⨂", bigodot: "⨀", biguplus: "⨄", intop: "∫", bigsqcup: "⨆", smallint: "∫",
  },
};
const functionNames = lazySet(() => [
  "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan",
  "sinh", "cosh", "tanh", "coth", "exp", "log", "ln", "lg", "arg", "deg", "dim",
  "hom", "ker",
  "arcctg", "arctg", "ch", "cosec", "cotg", "ctg", "cth", "sh", "th", "tg",
]);
const limitFunctionNames: SymbolTable = {
  __proto__: null!,
  lim: "lim", sup: "sup", inf: "inf", max: "max", min: "min", det: "det", gcd: "gcd", Pr: "Pr",
  liminf: "lim\u2009inf", limsup: "lim\u2009sup",
};
const displayLimitFunctionNames: SymbolTable = {
  __proto__: null!,
  argmax: "arg\u2009max", argmin: "arg\u2009min", injlim: "inj\u2009lim", projlim: "proj\u2009lim",
};
const colonRelations: SymbolTable = {
  __proto__: null!,
  dblcolon: "∷", coloncolon: "∷", coloneqq: "≔", colonequals: "≔", Coloneqq: "∷=", coloncolonequals: "∷=",
  eqqcolon: "≕", equalscolon: "≕", Eqqcolon: "=∷", equalscoloncolon: "=∷", coloneq: ":−", colonminus: ":−",
  Coloneq: "∷−", coloncolonminus: "∷−", eqcolon: "∹", minuscolon: "∹", Eqcolon: "−∷", minuscoloncolon: "−∷",
  colonapprox: ":≈", Colonapprox: "∷≈", coloncolonapprox: "∷≈",
  colonsim: ":∼", Colonsim: "∷∼", coloncolonsim: "∷∼",
};
const ascii: (string | undefined)[] = new Array(128).fill(undefined);

function isLetter(code: number): boolean {
  return ((code | 32) - 97) >>> 0 < 26;
}

function isControlWordLetter(code: number): boolean {
  return isLetter(code) || code === 64;
}

function isControlWord(name: string): boolean {
  if (name.length === 0) return false;
  for (let i = 0; i < name.length; i++) {
    if (!isControlWordLetter(name.charCodeAt(i))) return false;
  }
  return true;
}

function isDigit(code: number): boolean {
  return code >= 48 && code <= 57;
}

function hexDigitValue(text: string): number | undefined {
  if (text.length !== 1) return undefined;
  const code = text.charCodeAt(0);
  if (code >= 48 && code <= 57) return code - 48;
  if (code >= 97 && code <= 102) return code - 87;
  if (code >= 65 && code <= 70) return code - 55;
  return undefined;
}

function isSpace(code: number): boolean {
  return code === Code.Space || code === Code.Tab ||
    code === Code.LineFeed || code === Code.CarriageReturn;
}

function isScript(code: number): boolean {
  return code === Code.Superscript || code === Code.Subscript || code === Code.Prime;
}

const unicodeSubScripts: Record<string, string | undefined> = {
  __proto__: null!,
  [0x208a]: "+", [0x208b]: "-", [0x208c]: "=", [0x208d]: "(", [0x208e]: ")",
  [0x2080]: "0", [0x2081]: "1", [0x2082]: "2", [0x2083]: "3", [0x2084]: "4",
  [0x2085]: "5", [0x2086]: "6", [0x2087]: "7", [0x2088]: "8", [0x2089]: "9",
  [0x2090]: "a", [0x2091]: "e", [0x2095]: "h", [0x1d62]: "i", [0x2c7c]: "j",
  [0x2096]: "k", [0x2097]: "l", [0x2098]: "m", [0x2099]: "n", [0x2092]: "o",
  [0x209a]: "p", [0x1d63]: "r", [0x209b]: "s", [0x209c]: "t", [0x1d64]: "u",
  [0x1d65]: "v", [0x2093]: "x", [0x1d66]: "β", [0x1d67]: "γ",
  [0x1d68]: "ρ", [0x1d69]: "ϕ", [0x1d6a]: "χ",
};
const unicodeSuperScripts: Record<string, string | undefined> = {
  __proto__: null!,
  [0x207a]: "+", [0x207b]: "-", [0x207c]: "=", [0x207d]: "(", [0x207e]: ")",
  [0x2070]: "0", [0x00b9]: "1", [0x00b2]: "2", [0x00b3]: "3", [0x2074]: "4",
  [0x2075]: "5", [0x2076]: "6", [0x2077]: "7", [0x2078]: "8", [0x2079]: "9",
  [0x1d2c]: "A", [0x1d2e]: "B", [0x1d30]: "D", [0x1d31]: "E", [0x1d33]: "G",
  [0x1d34]: "H", [0x1d35]: "I", [0x1d36]: "J", [0x1d37]: "K", [0x1d38]: "L",
  [0x1d39]: "M", [0x1d3a]: "N", [0x1d3c]: "O", [0x1d3e]: "P", [0x1d3f]: "R",
  [0x1d40]: "T", [0x1d41]: "U", [0x2c7d]: "V", [0x1d42]: "W", [0x1d43]: "a",
  [0x1d47]: "b", [0x1d9c]: "c", [0x1d48]: "d", [0x1d49]: "e", [0x1da0]: "f",
  [0x1d4d]: "g", [0x02b0]: "h", [0x2071]: "i", [0x02b2]: "j", [0x1d4f]: "k",
  [0x02e1]: "l", [0x1d50]: "m", [0x207f]: "n", [0x1d52]: "o", [0x1d56]: "p",
  [0x02b3]: "r", [0x02e2]: "s", [0x1d57]: "t", [0x1d58]: "u", [0x1d5b]: "v",
  [0x02b7]: "w", [0x02e3]: "x", [0x02b8]: "y", [0x1dbb]: "z", [0x1d5d]: "β",
  [0x1d5e]: "γ", [0x1d5f]: "δ", [0x1d60]: "ϕ", [0x1d61]: "χ", [0x1dbf]: "θ",
};

function isUnicodeScript(code: number): boolean {
  if (!(code >= 0xb2)) return false;
  return unicodeSubScripts[code] !== undefined || unicodeSuperScripts[code] !== undefined;
}

function fractionStyle(style: MathStyle): MathStyle {
  if (style === MathStyle.Display) return MathStyle.Text;
  if (style === MathStyle.Text) return MathStyle.Script;
  return MathStyle.ScriptScript;
}

function scriptStyle(style: MathStyle): MathStyle {
  return style < MathStyle.Script ? MathStyle.Script : MathStyle.ScriptScript;
}

function token(tag: string, text: string, attributes = ""): string {
  return "<" + tag + attributes + ">" + text + "</" + tag + ">";
}

// Flatten reusable symbols once so consuming a formula need not traverse their individual tags.
function staticToken(tag: string, text: string, attributes = ""): string {
  return ["<", tag, attributes, ">", text, "</", tag, ">"].join("");
}

function uprightLetter(code: number): string {
  return staticToken("mi", String.fromCharCode(code), ' mathvariant="normal"');
}

function row(body: string): string {
  return "<mrow>" + body + "</mrow>";
}

function fence(delimiter: string, form: "prefix" | "postfix"): string {
  if (!delimiter) return "";
  return token("mo", delimiter,
    ' fence="true" stretchy="true" symmetric="true" form="' + form + '" lspace="0" rspace="0"');
}

function fraction(body: string, rule: FractionRule, opening = "", closing = "", style?: MathStyle): string {
  const attributes = style === undefined ? "" : fractionAttributes[style];
  let thickness = "";
  if (rule === "none") {
    thickness = ' linethickness="0"';
  } else if (rule !== "default") {
    // KaTeX uses the script font quad for mu, and text-size units for other lengths.
    let em = rule.em;
    if (style === MathStyle.Script) em *= rule.mu ? 1.171 : 1 / 0.7;
    if (style === MathStyle.ScriptScript) em *= rule.mu ? 1.472 : 1 / 0.5;
    thickness = ' linethickness="' + Number(em.toFixed(4)) + 'em"';
  }
  if (!opening && !closing) return token("mfrac", body, attributes + thickness);
  const fenced = row(fence(opening, "prefix") + token("mfrac", body, thickness) + fence(closing, "postfix"));
  return attributes ? token("mstyle", fenced, attributes) : fenced;
}

function rowStrut(stretch: number): string {
  return '<mspace width="0" height="' + 0.84 * stretch + 'em" depth="' + 0.36 * stretch +
    'em" aria-hidden="true"></mspace>';
}

function arrayColumnStyles(tokens: ColumnToken[]): string[] {
  const styles: string[] = [];
  let leading = "";
  let alignment: Alignment | undefined;
  let noPadding = false;
  let rule = "";
  for (let i = 0; i <= tokens.length; i++) {
    const { symbol, position } = tokens[i] ?? { symbol: undefined, position: 0 };
    if (symbol === "|" || symbol === ":") {
      if (rule && (rule !== "|" || symbol !== "|")) {
        throw new Failure("Expected |, ||, or : between columns", position);
      }
      rule += symbol;
      continue;
    }
    if (symbol === "@") {
      if (noPadding) throw new Failure("Repeated @{} between columns", position);
      noPadding = true;
      continue;
    }
    const border = rule === "||" ? "max(3px,0.24em) double" :
      rule === ":" ? RULE_WIDTH + " dashed" : RULE_WIDTH + " solid";
    if (alignment) {
      styles.push(alignmentStyles[alignment] + ";padding:0 0.5em" + leading +
        (rule ? ";border-right:" + border : "") + (noPadding ? ";padding-right:0" : ""));
    }
    leading = (!alignment && rule ? ";border-left:" + border : "") +
      (noPadding ? ";padding-left:0" : "");
    alignment = symbol;
    noPadding = false;
    rule = "";
  }
  return styles;
}

function ruleCell(span: number, border: string): string {
  return '<mtd columnspan="' + span + '" style="padding:0' + border + '"></mtd>';
}

function ruleRow(rule: HorizontalRule, width: number): string {
  let cells = "";
  const solid = ";border-bottom:" + RULE_WIDTH + " solid";
  if (rule.kind === "full") {
    const border = rule.dashed ? ";border-bottom:" + RULE_WIDTH + " dashed" : solid;
    cells = ruleCell(width, border + (rule.repeated ? ";padding-top:0.16em" : ""));
  } else {
    let column = 1;
    for (const { first, last, position } of rule.ranges.sort((a, b) => a.first - b.first)) {
      if (last > width) throw new Failure("Rule extends past the last column", position);
      if (first > column) cells += ruleCell(first - column, "");
      const start = Math.max(first, column);
      if (last >= start) cells += ruleCell(last - start + 1, solid);
      column = Math.max(column, last + 1);
    }
  }
  return '<mtr aria-hidden="true">' + cells + "</mtr>";
}

function tableCell(
  layout: TableLayout, column: number, body: string, style: string, span: number, strut: string, spacing: string,
): string {
  if (!spacing && !style) {
    if (layout === TableLayout.Matrix || layout === TableLayout.Gathered) return "<mtd>" + body + "</mtd>";
    if (layout === TableLayout.Cases) return '<mtd style="text-align:left">' + body + "</mtd>";
  }
  if (layout === TableLayout.Aligned || layout === TableLayout.AlignedAt) {
    const spaced = layout === TableLayout.Aligned;
    if (column % 2 !== 0) {
      style = alignmentStyles.l + (spaced ? ";padding-inline:0 0.5em" : ";padding:0");
      if (body) body = EMPTY_ROW + body;
    } else {
      style = alignmentStyles.r + (spaced ? ";padding-inline:0.5em 0" : ";padding:0");
    }
  } else if (layout === TableLayout.Cases) {
    style = alignmentStyles.l;
  }
  if (column === 0 && strut) body = strut + row(body);
  if (spacing) {
    const gap = strut || layout === TableLayout.SmallMatrix ? spacing : "calc(0.2155em + " + spacing + ")";
    style += (style ? ";" : "") + "padding-bottom:" + gap;
  }
  const attributes = span > 1 ? ' columnspan="' + span + '"' : "";
  const styles = style ? ' style="' + style + '"' : "";
  return "<mtd" + attributes + styles + ">" + body + "</mtd>";
}

function stackRow(body: string, spacing = 0): string {
  const padding = spacing ? "padding:0 0 " + spacing + "px;" : "padding:0;";
  return '<mtr><mtd style="' + padding + 'height:0.7em">' + body + "</mtd></mtr>";
}

function escapeText(text: string): string {
  return text.replace(/[&<>]/g, (character) =>
    character === "&" ? "&amp;" : character === "<" ? "&lt;" : "&gt;");
}

function escapeMarkup(text: string): string {
  return text.replace(/[&<>"']/g, (character) =>
    character === "&" ? "&amp;" : character === "<" ? "&lt;" : character === ">" ? "&gt;" :
      character === '"' ? "&quot;" : "&#x27;");
}

const GRAPHIC_PT_PER_UNIT: Record<string, number> = {
  __proto__: null!,
  pt: 1, mm: 7227 / 2540, cm: 7227 / 254, in: 72.27, bp: 803 / 800, pc: 12,
  dd: 1238 / 1157, cc: 14856 / 1157, nd: 685 / 642, nc: 1370 / 107,
  sp: 1 / 65536, px: 803 / 800,
};

function makeEm(value: number): string {
  return (+value.toFixed(4)) + "em";
}

function calculateGraphicSize(size: MathLength): number {
  if (GRAPHIC_PT_PER_UNIT[size.unit] !== undefined) return size.number * GRAPHIC_PT_PER_UNIT[size.unit]! / 10;
  if (size.unit === "mu") return size.number / 18;
  if (size.unit === "ex") return size.number * 0.431;
  if (size.unit === "em") return size.number;
  throw new Failure("Invalid unit: '" + size.unit + "'", 0);
}

function addRootAttribute(markup: string, name: string, value: string): string {
  const escaped = escapeMarkup(value);
  if (topLevelCount(markup) === 1) {
    const openEnd = markup.indexOf(">");
    if (openEnd >= 0) {
      return markup.slice(0, openEnd) + " " + name + '="' + escaped + '"' + markup.slice(openEnd);
    }
  }
  return '<mrow ' + name + '="' + escaped + '">' + markup + "</mrow>";
}

function protocolFromUrl(url: string): string | null {
  const protocol = /^[\x00-\x20]*([^\\/#?]*?)(:|&#0*58|&#x0*3a|&colon)/i.exec(url);
  if (!protocol) return "_relative";
  if (protocol[2] !== ":") return null;
  if (!/^[a-zA-Z][a-zA-Z0-9+\-.]*$/.test(protocol[1]!)) return null;
  return protocol[1]!.toLowerCase();
}

function variantTextMarkup(body: string, variant: string): string {
  if (!variant) return "<mtext>" + body + "</mtext>";
  const parts = body.split("&#160;");
  const segments: string[] = [];
  let spaces = 0;
  const flushSpaces = (): void => {
    if (spaces === 0) return;
    segments.push("<mtext>" + "\u00a0".repeat(spaces) + "</mtext>");
    spaces = 0;
  };
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i]!;
    if (part) {
      flushSpaces();
      segments.push('<mtext mathvariant="' + variant + '">' + part + "</mtext>");
    }
    if (i + 1 < parts.length) spaces++;
  }
  flushSpaces();
  return segments.length > 1 ? "<mrow>" + segments.join("") + "</mrow>" : segments.join("");
}

function textGroupMarkup(body: string, variant: string): string {
  if (!body.includes("\u0000")) return variantTextMarkup(body, variant);
  const pieces = body.split("\u0000");
  let markup = "";
  for (let i = 0; i < pieces.length; i++) {
    if (i > 0) markup += "<mo>…</mo>";
    const piece = pieces[i]!;
    if (piece) markup += variantTextMarkup(piece, variant);
  }
  return markup;
}

function ligateText(raw: string, monospace: boolean): string {
  const tokens = Array.from(raw);
  let n = tokens.length - 1;
  for (let i = 0; i < n; i++) {
    const value = tokens[i]!;
    const next = tokens[i + 1]!;
    if (value === "-" && next === "-") {
      if (i + 1 < n && tokens[i + 2] === "-") {
        tokens.splice(i, 3, "---");
        n -= 2;
      } else {
        tokens.splice(i, 2, "--");
        n -= 1;
      }
    } else if ((value === "'" || value === "`") && next === value) {
      tokens.splice(i, 2, value + value);
      n -= 1;
    }
  }
  let result = "";
  for (const token of tokens) {
    switch (token) {
      case "--": result += monospace ? "--" : "–"; break;
      case "---": result += monospace ? "---" : "—"; break;
      case "''": result += monospace ? "''" : "”"; break;
      case "``": result += monospace ? "``" : "“"; break;
      case "'": result += "’"; break;
      case "`": result += "‘"; break;
      default: result += token; break;
    }
  }
  return escapeText(result);
}

type TextState = {
  family: "" | "textrm" | "textsf" | "texttt";
  weight: "" | "textbf";
  shape: "" | "textit";
  mathFont: "" | "mathbf" | "mathit" | "mathsf" | "mathtt" | "mathcal";
};
type TextItem =
  | { kind: "text"; text: string; variant: string }
  | { kind: "markup"; markup: string };
type TextParseResult = { items: TextItem[]; legacy: string; complex: boolean };
const DEFAULT_TEXT_STATE: TextState = { family: "", weight: "", shape: "", mathFont: "" };
// Other punctuation can form ligatures, needs escaping, or is special in text.
const plainTextCodes: (true | undefined)[] = new Array(128).fill(undefined);
for (const character of ",.:;!?()[]/+=*|@\"") plainTextCodes[character.charCodeAt(0)] = true;
const textFontDeclarations: Record<string, TextState["mathFont"]> = {
  __proto__: null!,
  rm: "", sf: "mathsf", tt: "mathtt", bf: "mathbf", it: "mathit", cal: "mathcal",
};
type CDTokenKind = "char" | "command" | "group" | "row" | "amp" | "end";
type CDToken = { kind: CDTokenKind; char?: string; start: number; end: number };

function textStateVariant(state: TextState): string {
  if (state.family === "texttt") return "monospace";
  if (state.family === "textsf") {
    if (state.shape === "textit" && state.weight === "textbf") return "sans-serif-bold-italic";
    if (state.shape === "textit") return "sans-serif-italic";
    if (state.weight === "textbf") return "bold-sans-serif";
    return "sans-serif";
  }
  if (state.shape === "textit" && state.weight === "textbf") return "bold-italic";
  if (state.shape === "textit") return "italic";
  if (state.weight === "textbf") return "bold";
  if (state.mathFont === "mathbf") return "bold";
  if (state.mathFont === "mathit") return "italic";
  if (state.mathFont === "mathsf") return "sans-serif";
  if (state.mathFont === "mathtt") return "monospace";
  if (state.mathFont === "mathcal") return "script";
  return "";
}

const textUnicodeReplacements: Record<string, string | undefined> = {
  __proto__: null!,
  "·": "⋅", "ℂ": "C", "ℍ": "H", "ℕ": "N", "ℙ": "P", "ℚ": "Q", "ℝ": "R", "ℤ": "Z",
  "`": "‘", "'": "’",
};

function textUnicodeRawMarkup(character: string, state: TextState): string | undefined {
  if (character === "…") return "<mo>…</mo>";
  if (character === "ℎ") {
    const variant = textStateVariant(state);
    return variant ? '<mi mathvariant="' + variant + '">h</mi>' : "<mi>h</mi>";
  }
  return undefined;
}

function applyTextFontState(state: TextState, name: string): TextState {
  switch (name) {
    case "text": return { ...state, shape: "" };
    case "textrm":
    case "textnormal": return { ...state, family: "textrm" };
    case "textsf": return { ...state, family: "textsf" };
    case "texttt": return { ...state, family: "texttt" };
    case "textbf": return { ...state, weight: "textbf" };
    case "textmd": return { ...state, weight: "" };
    case "textit": return { ...state, shape: "textit" };
    case "textup": return { ...state, shape: "" };
    case "emph": return { ...state, shape: state.shape === "textit" ? "" : "textit" };
    default: return state;
  }
}

type TextItemMText = { attributes: string; variant: string; content: string; url: boolean };

function textItemMText(item: TextItem): TextItemMText | undefined {
  if (item.kind === "text") {
    return {
      attributes: item.variant ? ' mathvariant="' + item.variant + '"' : "",
      variant: item.variant,
      content: item.text,
      url: false,
    };
  }
  const element = textElement(item.markup);
  if (!element) return undefined;
  return {
    attributes: element.attributes,
    variant: element.variant ?? "",
    content: element.content,
    url: /\bhref="/.test(element.attributes),
  };
}

function mergeTextItems(items: readonly TextItem[]): TextItem[] {
  const merged: TextItem[] = [];
  const descriptors: (TextItemMText | undefined)[] = [];
  const urlRuns: boolean[] = [];
  for (const item of items) {
    const descriptor = textItemMText(item);
    const previous = merged[merged.length - 1];
    const previousDescriptor = descriptors[descriptors.length - 1];
    const previousUrlRun = urlRuns[urlRuns.length - 1] === true;
    if (item.kind === "text" && previous?.kind === "text" &&
      previous.variant === item.variant) {
      previous.text += item.text;
      descriptors[descriptors.length - 1] = textItemMText(previous);
      continue;
    }
    if (descriptor !== undefined && previousDescriptor !== undefined &&
      previousDescriptor.variant === descriptor.variant &&
      (previousUrlRun || previousDescriptor.url || descriptor.url)) {
      const content = previousDescriptor.content + descriptor.content;
      merged[merged.length - 1] = {
        kind: "markup",
        markup: "<mtext" + previousDescriptor.attributes + ">" + content + "</mtext>",
      };
      descriptors[descriptors.length - 1] = {
        attributes: previousDescriptor.attributes,
        variant: previousDescriptor.variant,
        content,
        url: previousDescriptor.url || descriptor.url,
      };
      urlRuns[urlRuns.length - 1] = true;
      continue;
    }
    if (item.kind === "text") {
      merged.push({ kind: "text", text: item.text, variant: item.variant });
    } else {
      merged.push(item);
    }
    descriptors.push(descriptor);
    urlRuns.push(descriptor?.url === true);
  }
  return merged;
}

function textRunMarkup(item: Extract<TextItem, { kind: "text" }>, literalPlainSpaces: boolean): string {
  if (item.variant) {
    return '<mtext mathvariant="' + item.variant + '">' + item.text + "</mtext>";
  }
  if (literalPlainSpaces && /^(?:&#160;)+$/.test(item.text)) {
    return "<mtext>" + "\u00a0".repeat(item.text.length / 6) + "</mtext>";
  }
  return "<mtext>" + item.text + "</mtext>";
}

function serializeTextNodes(nodes: readonly TextItem[], literalPlainSpaces: boolean): string {
  let markup = "";
  for (const node of nodes) {
    markup += node.kind === "text" ? textRunMarkup(node, literalPlainSpaces) : node.markup;
  }
  return markup;
}

function renderTextExpression(nodes: readonly TextItem[], literalPlainSpaces: boolean): string {
  if (nodes.length === 0) return EMPTY_ROW;
  if (nodes.length === 1) {
    const node = nodes[0]!;
    return node.kind === "text" ? textRunMarkup(node, literalPlainSpaces) : node.markup;
  }
  return "<mrow>" + serializeTextNodes(nodes, literalPlainSpaces) + "</mrow>";
}

for (let code = 48; code <= 122; code++) {
  if (code <= 57) ascii[code] = "<mn>" + String.fromCharCode(code) + "</mn>";
  else if (isLetter(code)) ascii[code] = "<mi>" + String.fromCharCode(code) + "</mi>";
}
for (const code of [33, 43, 44, 58, 59, 61, 63]) ascii[code] = "<mo>" + String.fromCharCode(code) + "</mo>";
ascii[60] = "<mo>&lt;</mo>";
ascii[62] = "<mo>&gt;</mo>";
ascii[42] = "<mo>∗</mo>";
ascii[45] = "<mo>−</mo>";
ascii[46] = '<mo lspace="0" rspace="0">.</mo>';
const ordinaryDot = '<mi mathvariant="normal">.</mi>';
const ordinaryPipe = '<mi mathvariant="normal">∣</mi>';
const commaNumberPunctuation = '<mo separator="true" lspace="0em" rspace="0em">,</mo>';
const preExpandedControlAtoms: Record<string, string | undefined> = {
  __proto__: null!,
  "%": '<mi mathvariant="normal">%</mi>',
  _: '<mi mathvariant="normal">_</mi>',
  "|": '<mi mathvariant="normal">∥</mi>',
};
const literalCharReplacements: Record<string, string | undefined> = {
  __proto__: null!,
  42: "∗", 45: "−", 96: "‘", 124: "∣",
};
ascii[96] = '<mi mathvariant="normal">‘</mi>';
ascii[34] = '<mi mathvariant="normal">&quot;</mi>';
ascii[47] = '<mi mathvariant="normal">/</mi>';
ascii[64] = '<mi mathvariant="normal">@</mi>';
ascii[126] = "<mtext>\u00a0</mtext>";
const FIXED_FENCE_ATTRIBUTES = ' stretchy="false" lspace="0" rspace="0"';
for (const character of "()[]|") {
  ascii[character.charCodeAt(0)] = staticToken("mo", character, FIXED_FENCE_ATTRIBUTES);
}

// A shape summarizes serialized elements, so lists know whether neighbors merge without rescanning tags.
// Seven bits classify the first element and seven the last. A flag marks neighbors that may merge.
// The remaining bits count top-level elements up to three.
const enum Shape {
  Number = 1,
  DottedNumber = 2,
  Punctuation = 4,
  Script = 8,
  Text = 16,
  Wild = 32,
  Call = 64,
  Class = 127,
  Last = 7,
  Mergeable = 1 << 14,
  Count = 15,
  One = 1 << 15,
  Two = 2 << 15,
}
const FUNCTION_CALL = '<mo lspace="0" rspace="0.166667em">\u2061</mo>';

function joinShapes(left: number, right: number, mergePunctuation: boolean): number {
  if (left < Shape.One) return right;
  if (right < Shape.One) return left;
  const count = (left >> Shape.Count) + (right >> Shape.Count);
  const joined = (left & Shape.Class) | (right & (Shape.Class << Shape.Last)) |
    ((left | right) & Shape.Mergeable) | (count > 3 ? 3 : count) << Shape.Count;
  const before = (left >> Shape.Last) & Shape.Class;
  const after = right & Shape.Class;
  if ((before | after) === 0) return joined;
  const punctuation = mergePunctuation ? Shape.Punctuation : 0;
  const merges = ((before | after) & Shape.Wild) !== 0 || (before & after & Shape.Text) !== 0 ||
    ((before & (Shape.Number | Shape.DottedNumber | punctuation)) !== 0 &&
      (after & (Shape.Number | Shape.DottedNumber | Shape.Script | punctuation |
        (before & Shape.DottedNumber ? Shape.Punctuation : 0))) !== 0);
  return merges ? joined | Shape.Mergeable : joined;
}

function rowShape(shape: number): number {
  if (shape >> Shape.Count !== 1) return Shape.One;
  const kind = shape & (Shape.Class & ~(Shape.Script | Shape.Call));
  return kind | kind << Shape.Last | Shape.One;
}

function isFragmentShape(shape: number): boolean {
  return shape >> Shape.Count === 2 && (shape & (Shape.Call << Shape.Last)) !== 0;
}

function elementEnd(markup: string, start: number): number {
  let depth = 1;
  let open = start;
  while (depth > 0) {
    open = markup.indexOf("<", open + 1);
    if (open < 0) return -1;
    if (markup.charCodeAt(open + 1) === 47) depth--;
    else depth++;
  }
  return markup.indexOf(">", open) + 1;
}

// Classes overestimate what may merge. The merge itself decides.
function elementClass(markup: string, start: number, end: number): number {
  const second = markup.charCodeAt(start + 2);
  const third = markup.charCodeAt(start + 3);
  const closed = third === 62 || third === 32;
  if (second === 110) return markup.charCodeAt(end - 6) === Code.Dot ? Shape.DottedNumber : Shape.Number;
  if (second === 105 || (second === 111 && closed)) {
    const content = markup.indexOf(">", start) + 1;
    if (end - 5 !== content + 1) return 0;
    const code = markup.charCodeAt(content);
    if (code === Code.Dot || code === Code.Comma) return Shape.Punctuation;
    if (code === 0x0338) return Shape.Wild;
    return code === 0x2061 && markup.slice(start, end) === FUNCTION_CALL ? Shape.Call : 0;
  }
  if (second === 116 && markup.startsWith("ext", start + 3)) {
    const content = markup.indexOf(">", start) + 1;
    if (end - 8 > content + 2) return Shape.Text;
    const text = markup.slice(content, end - 8);
    return text === "" ? Shape.Wild : spaceNodeCharacters.has(text) ? 0 : Shape.Text;
  }
  if (second === 115) {
    const next = markup.charCodeAt(start + 5);
    if (!markup.startsWith("<msu", start) || (next !== 62 && next !== 32)) return 0;
    let base = markup.indexOf(">", start) + 1;
    while (markup.startsWith("<mrow>", base)) base += 6;
    return markup.startsWith("<mn", base) ? Shape.Script : 0;
  }
  if (second === 114 && markup.startsWith("<mrow>", start)) {
    const first = start + 6;
    if (markup.charCodeAt(first + 1) === 47 || elementEnd(markup, first) !== end - 7) return 0;
    return elementClass(markup, first, end - 7) & ~(Shape.Script | Shape.Call);
  }
  return 0;
}

function markupShape(markup: string): number {
  // One identifier or operator around one character is the most common atom.
  const last = markup.length - 6;
  if (last > 3 && last < 64 && markup.charCodeAt(1) === 109 && markup.charCodeAt(2) === 105 &&
    markup.charCodeAt(last - 1) === 62 && markup.charCodeAt(last) > Code.Dot && markup.charCodeAt(last) < 0x338 &&
    markup.indexOf("<", 1) === last + 1) return Shape.One;
  let shape = 0;
  let start = 0;
  while (start < markup.length) {
    const end = elementEnd(markup, start);
    if (end <= 0) return Shape.Mergeable | 3 << Shape.Count;
    const kind = elementClass(markup, start, end);
    shape = joinShapes(shape, kind | kind << Shape.Last | Shape.One, true);
    start = end;
  }
  return shape;
}

function topLevelCount(markup: string): number {
  let count = 0;
  let start = 0;
  while (start < markup.length && count < 2) {
    const end = elementEnd(markup, start);
    if (end <= 0) return topLevelElementSpans(markup).length;
    count++;
    start = end;
  }
  return count;
}

const spaceNodeCharacters = new Set([
  "\u200a", "\u2009", "\u2005", "\u2005\u200a",
  "\u200a\u2063", "\u2009\u2063", "\u205f\u2063", "\u2005\u2063",
]);

// Build each single-atom group as one string so scripts and fractions can reuse it directly.
const groupedAscii = ascii.map(value => value === undefined ? undefined : ["<mrow>", value, "</mrow>"].join(""));

// In a list, digits and dots may start numbers. A bare argument consumes one token.
const listAscii = ascii.map((value, code) => isDigit(code) || code === Code.Dot ? undefined : value);
const DIGITS_SHAPE = Shape.Number | Shape.Number << Shape.Last | Shape.One;
const DOTTED_SHAPE = Shape.DottedNumber | Shape.DottedNumber << Shape.Last | Shape.One;
const PUNCTUATION_SHAPE = Shape.Punctuation | Shape.Punctuation << Shape.Last | Shape.One;
const TEXT_SHAPE = Shape.Text | Shape.Text << Shape.Last | Shape.One;
const SLASH_SHAPE = Shape.Wild | Shape.Wild << Shape.Last | Shape.One;
const SCRIPTED_NUMBER_SHAPE = Shape.Script | Shape.Script << Shape.Last | Shape.One;
const asciiShapes = ascii.map((value, code) => value === undefined ? 0 : isDigit(code) ? DIGITS_SHAPE :
  code === Code.Dot || code === Code.Comma ? PUNCTUATION_SHAPE : code === 126 ? TEXT_SHAPE : Shape.One);
const enum RunKind { None, Element, Digit, Comma, Command, Group }
const runKinds = Uint8Array.from(asciiShapes, (shape, code) => isDigit(code) ? RunKind.Digit :
  code === Code.Comma ? RunKind.Comma : code === Code.Backslash ? RunKind.Command : code === Code.OpenBrace ? RunKind.Group :
    shape === Shape.One ? RunKind.Element : RunKind.None);

const VCENTCOLON = "<mo><mo><mo>:</mo></mo></mo>";
const NBSP_TEXT = "<mtext>\u00a0</mtext>";
// Atoms that no symbol table describes, then every atom a formula has used.
const atoms: Record<string, Atom | undefined> = {
  __proto__: null!,
  arraystretch: "<mn>1</mn>", prime: PRIME, ordinarycolon: "<mo>:</mo>",
  space: NBSP_TEXT, nobreakspace: NBSP_TEXT, nobreak: "<mspace></mspace>", allowbreak: "<mspace></mspace>",
  vdots: '<mrow><mi mathvariant="normal">⋮</mi>' +
    '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>',
  "\\": '<mspace linebreak="newline"></mspace>',
  ",": '<mtext style="width:0.166667em">\u2009</mtext>',
  " ": '<mspace width="0.333333em"></mspace>', enspace: '<mspace width="0.5em"></mspace>',
  textcopyright: '<mi mathvariant="normal">©</mi>', textregistered: '<mi mathvariant="normal">®</mi>',
  // Private control names keep invented braket and implication helpers out of user input.
  "\uE000": '<mi mathvariant="normal">∣</mi>', "\uE001": '<mi mathvariant="normal">∥</mi>',
  "\uE004": "<mo>⟺</mo>", "\uE005": "<mo>⟹</mo>", "\uE006": "<mo>⟸</mo>",
  vcentcolon: VCENTCOLON, ratio: VCENTCOLON,
  ulcorner: '<mo><mi mathvariant="normal">⌜</mi></mo>', urcorner: '<mo><mi mathvariant="normal">⌝</mi></mo>',
  llcorner: '<mo><mi mathvariant="normal">⌞</mi></mo>', lrcorner: '<mo><mi mathvariant="normal">⌟</mi></mo>',
  "@ulcorner": '<mo stretchy="false">┌</mo>', "@urcorner": '<mo stretchy="false">┐</mo>',
  "@llcorner": '<mo stretchy="false">└</mo>', "@lrcorner": '<mo stretchy="false">┘</mo>',
  llbracket: '<mo lspace="0em" rspace="0em">⟦</mo>', rrbracket: '<mo lspace="0em" rspace="0em">⟧</mo>',
  lBrace: '<mo lspace="0em" rspace="0em">⦃</mo>', rBrace: '<mo lspace="0em" rspace="0em">⦄</mo>',
  minuso: '<mo lspace="0.22em" rspace="0.22em"><mi mathvariant="normal">⦵</mi></mo>',
  mapsfrom: '<mo mathvariant="normal">↤</mo>',
  plim: {
    kind: "mathop", markup: '<mo><mi mathvariant="normal">plim</mi>' + FUNCTION_CALL + "</mo>", defaultLimits: "fixed",
  },
};

// Unknown names stay out of the cache, so its size is bounded by the tables.
function commandAtom(name: string): Atom | undefined {
  const known = atoms[name];
  if (known !== undefined) return known;
  const atom = buildAtom(name);
  if (atom !== undefined) atoms[name] = atom;
  return atom;
}

function buildAtom(name: string): Atom | undefined {
  let text = identifierSymbols[name];
  if (text !== undefined) return staticToken("mi", escapeText(text));
  if ((text = uprightSymbols[name]) !== undefined) return staticToken("mi", escapeText(text), ' mathvariant="normal"');
  if ((text = operatorSymbols[name]) !== undefined) return staticToken("mo", escapeText(text), ' stretchy="false"');
  if ((text = delimiters["\\" + name]) !== undefined) return staticToken("mo", text, FIXED_FENCE_ATTRIBUTES);
  if ((text = largeOperators.movable[name]) !== undefined) return largeOperator(text, "movable");
  if ((text = largeOperators.side[name]) !== undefined) return largeOperator(text, "side");
  if (functionNames.has(name)) return namedOperator(name, "side");
  if ((text = limitFunctionNames[name]) !== undefined) return namedOperator(text, "movable");
  if ((text = displayLimitFunctionNames[name]) !== undefined) return namedOperator(text, "movable", true);
  if ((text = colonRelations[name]) !== undefined) {
    let markup = "<mo>";
    for (const character of text) markup += '<mi mathvariant="normal">' + character + "</mi>";
    return markup + "</mo>";
  }
  switch (name) {
    case "varlimsup": return decoratedLimit("mover", "accent", "‾");
    case "varliminf": return decoratedLimit("munder", "accentunder", "‾");
    case "varinjlim": return decoratedLimit("munder", "accentunder", "→");
    case "varprojlim": return decoratedLimit("munder", "accentunder", "←");
    default: return undefined;
  }
}

let unicodeAtoms: Record<string, Atom | undefined> | undefined;

function unicodeAtom(character: string): Atom | undefined {
  return (unicodeAtoms ??= buildUnicodeAtoms())[character];
}

// Where several commands share a character, the last table wins.
function buildUnicodeAtoms(): Record<string, Atom | undefined> {
  const result: Record<string, Atom | undefined> = { __proto__: null! };
  for (const symbols of [identifierSymbols, uprightSymbols, operatorSymbols]) {
    for (const name in symbols) result[symbols[name]!] = commandAtom(name);
  }
  for (const name in delimiters) result[delimiters[name]!] ??= commandAtom(name.slice(1));
  for (const symbols of [largeOperators.movable, largeOperators.side]) {
    for (const name in symbols) {
      if (name !== "intop" && name !== "smallint") result[symbols[name]!] = commandAtom(name);
    }
  }
  result["⊥"] = commandAtom("bot");
  result["⋯"] = commandAtom("@cdots");
  result["′"] = '<mo stretchy="false">′</mo>';
  result["−"] = ascii[45];
  return result;
}

// A value that starts with a backslash names the command that supplies the markup.
const rawUnicodeAliases: SymbolTable = {
  __proto__: null!,
  "ℬ": '<mi mathvariant="script">B</mi>',
  "ℰ": '<mi mathvariant="script">E</mi>',
  "ℱ": '<mi mathvariant="script">F</mi>',
  "ℋ": '<mi mathvariant="script">H</mi>',
  "ℐ": '<mi mathvariant="script">I</mi>',
  "ℒ": '<mi mathvariant="script">L</mi>',
  "ℳ": '<mi mathvariant="script">M</mi>',
  "ℛ": '<mi mathvariant="script">R</mi>',
  "ℭ": '<mi mathvariant="fraktur">C</mi>',
  "ℌ": '<mi mathvariant="fraktur">H</mi>',
  "ℨ": '<mi mathvariant="fraktur">Z</mi>',
  "≠": "\\ne",
  "∉": "\\notin",
  "≘": '<mo mathvariant="normal">≘</mo>',
  "≙": '<mo mathvariant="normal">≘</mo>',
  "≚": '<mo mathvariant="normal">≚</mo>',
  "≛": '<mo mathvariant="normal">≛</mo>',
  "≝": '<mo mathvariant="normal">≝</mo>',
  "≞": '<mo mathvariant="normal">≞</mo>',
  "≟": '<mo mathvariant="normal">≟</mo>',
  "⟂": "\\perp",
  "‼": '<mo lspace="0em" rspace="0em"><mo stretchy="false">!</mo>' +
    '<mspace width="-0.0444em"></mspace><mo stretchy="false">!</mo></mo>',
  "∌": "\\notni",
  "⌜": "\\ulcorner",
  "⌝": "\\urcorner",
  "⌞": "\\llcorner",
  "⌟": "\\lrcorner",
  "©": "<mtext>©</mtext>",
  "®": '<mi mathvariant="normal">®</mi>',
  "⋮": "\\vdots",
  "∷": "\\dblcolon",
  "∹": "\\eqcolon",
  "≔": "\\coloneqq",
  "≕": "\\eqqcolon",
  "⩴": "\\Coloneqq",
  "⟦": "\\llbracket",
  "⟧": "\\rrbracket",
  "⦃": "\\lBrace",
  "⦄": "\\rBrace",
  "↤": "\\mapsfrom",
  "⦵": "\\minuso",
};

function unicodeAlias(character: string): string | undefined {
  const alias = rawUnicodeAliases[character];
  return alias !== undefined && alias.charCodeAt(0) === Code.Backslash
    ? commandAtom(alias.slice(1)) as string : alias;
}
const rawUnicodeTextRejected = lazySet(() => [
  "ℬ", "ℰ", "ℱ", "ℋ", "ℐ", "ℒ", "ℳ", "ℛ", "ℭ", "ℌ", "ℨ",
  "≠", "∉", "≘", "≙", "≚", "≛", "≝", "≞", "≟", "⟂", "‼", "∌",
  "⌜", "⌝", "⌞", "⌟", "∷", "∹", "≔", "≕", "⩴",
  "⟦", "⟧", "⦃", "⦄", "↤", "⦵",
]);
const rawMathUnicodeSymbols = lazySet(() => 
  "£¥§¬°±¶·Ð×Þð÷þıȷΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩαβγδεζηθικλμνξοπρςστυφχψωϑϕϖϝϱϵ…ℂℍℎℏℑℓℕ℘ℙℚℜℝℤℲℵℶℷℸ⅁←↑→↓↔↕↖↗↘↙↚↛↞↠↢↣↦↩↪↫↬↭↮↰↱↶↷↺↻↼↽↾↿⇀⇁⇂⇃⇄⇆⇇⇈⇉⇊⇋⇌⇍⇎⇏⇐⇑⇒⇓⇔⇕⇚⇛⇝⇠⇢∀∁∂∃∇∈∋−∓∔∖∗∘∙∝∞∠∡∢∣∤∦∧∨∩∪∴∵∼∽≀≁≂≃≅≆≈≊≍≎≏≐≑≒≓≖≗≜≡≤≥≦≧≨≩≪≫≬≮≯≰≱≲≳≶≷≺≻≼≽≾≿⊀⊁⊂⊃⊆⊇⊈⊉⊊⊋⊎⊏⊐⊑⊒⊓⊔⊕⊖⊗⊘⊙⊚⊛⊝⊞⊟⊠⊡⊢⊣⊨⊩⊪⊬⊭⊮⊯⊶⊷⊸⊺⊻⊼⋅⋇⋈⋉⋊⋋⋌⋍⋎⋏⋐⋑⋒⋓⋔⋘⋙⋚⋛⋞⋟⋠⋡⋦⋧⋨⋩⋬⋭⋯⋱⌈⌉⌊⌋⌢⌣⎰⎱┌┐└┘◯♠♡♢♣♭♮♯✓⟨⟩⟮⟯⟵⟶⟷⟸⟹⟺⟼⩞⩽⩾⪅⪆⪇⪈⪉⪊⪋⪌⪕⪖⪯⪰⪵⪶⪷⪸⪹⪺⫅⫆⫋⫌",
);
const rawMathUnicodeExtras: Record<string, string> = {
  __proto__: null!,
  "·": "<mo>⋅</mo>",
  "Ð": "<mi>Ð</mi>", "Þ": "<mi>Þ</mi>", "þ": "<mi>þ</mi>",
  "Α": '<mi mathvariant="normal">A</mi>', "Β": '<mi mathvariant="normal">B</mi>',
  "Ε": '<mi mathvariant="normal">E</mi>', "Ζ": '<mi mathvariant="normal">Z</mi>',
  "Η": '<mi mathvariant="normal">H</mi>', "Ι": '<mi mathvariant="normal">I</mi>',
  "Κ": '<mi mathvariant="normal">K</mi>', "Μ": '<mi mathvariant="normal">M</mi>',
  "Ν": '<mi mathvariant="normal">N</mi>', "Ο": '<mi mathvariant="normal">O</mi>',
  "Ρ": '<mi mathvariant="normal">P</mi>', "Τ": '<mi mathvariant="normal">T</mi>',
  "Χ": '<mi mathvariant="normal">X</mi>',
  "ℂ": '<mi mathvariant="normal">C</mi>', "ℍ": '<mi mathvariant="normal">H</mi>',
  "ℕ": '<mi mathvariant="normal">N</mi>', "ℙ": '<mi mathvariant="normal">P</mi>',
  "ℚ": '<mi mathvariant="normal">Q</mi>', "ℝ": '<mi mathvariant="normal">R</mi>',
  "ℤ": '<mi mathvariant="normal">Z</mi>', "ℎ": "<mi>h</mi>",
  "┌": "<mo>┌</mo>", "┐": "<mo>┐</mo>", "└": "<mo>└</mo>", "┘": "<mo>┘</mo>",
};
const rawMathUnicodeOperators = lazySet(() => "∏∐∑⋀⋁⋂⋃⨀⨁⨂⨄⨆∫∬∭∮∯∰");
const wideMathUnicodeRanges: readonly (readonly [number, number])[] = [
  [0x1d400, 0x1d433], [0x1d434, 0x1d467], [0x1d468, 0x1d49b],
  [0x1d49c, 0x1d4b5], [0x1d504, 0x1d537], [0x1d538, 0x1d551],
  [0x1d55c, 0x1d55c], [0x1d56c, 0x1d59f], [0x1d5a0, 0x1d5d3],
  [0x1d5d4, 0x1d607], [0x1d608, 0x1d63b], [0x1d670, 0x1d6a3],
  [0x1d7ce, 0x1d7d7], [0x1d7e2, 0x1d7eb], [0x1d7ec, 0x1d7f5],
  [0x1d7f6, 0x1d7ff],
];

function isWideMathUnicodeCharacter(point: number): boolean {
  for (const [first, last] of wideMathUnicodeRanges) {
    if (point >= first && point <= last) return true;
  }
  return false;
}

function isExcludedUnicodeCharacter(point: number): boolean {
  return point === 0x7f || point === 0x2028 || point === 0x2029 ||
    (point >= 0xe000 && point <= 0xf8ff);
}
const textVdotsMarkup = '<mrow><mtext>⋮</mtext>' +
  '<mpadded height="0em" voffset="0em"><mspace mathbackground="black" width="0em" height="1.5em"></mspace></mpadded></mrow>';

type Delimiters = Record<string, string | undefined>;
const openingDelimiters: Delimiters = {
  __proto__: null!,
  "(": "(", "[": "[", "⟨": "⟨", "⌊": "⌊", "⌈": "⌈", ".": "",
  "\\lparen": "(", "\\lbrack": "[", "\\{": "{", "\\lbrace": "{", "\\langle": "⟨",
  "\\lfloor": "⌊", "\\lceil": "⌈", "\\lvert": "∣", "\\lVert": "∥",
  "\\lgroup": "⟮", "⟮": "⟮", "\\lmoustache": "⎰", "⎰": "⎰",
};
const closingDelimiters: Delimiters = {
  __proto__: null!,
  ")": ")", "]": "]", "⟩": "⟩", "⌋": "⌋", "⌉": "⌉", ".": "",
  "\\rparen": ")", "\\rbrack": "]", "\\}": "}", "\\rbrace": "}", "\\rangle": "⟩",
  "\\rfloor": "⌋", "\\rceil": "⌉", "\\rvert": "∣", "\\rVert": "∥",
  "\\rgroup": "⟯", "⟯": "⟯", "\\rmoustache": "⎱", "⎱": "⎱",
};
const delimiters: Delimiters = Object.assign(Object.create(null), openingDelimiters, closingDelimiters, {
  "/": "/", "|": "∣", "<": "⟨", ">": "⟩", "∣": "∣", "∥": "∥",
  "\\vert": "∣", "\\|": "∥", "\\Vert": "∥", "\\backslash": "\\",
  "\\uparrow": "↑", "\\downarrow": "↓", "\\updownarrow": "↕",
  "\\Uparrow": "⇑", "\\Downarrow": "⇓", "\\Updownarrow": "⇕",
});
const genfracLeftDelimiterText: Record<string, string | undefined> = {
  __proto__: null!,
    "(": "(", "[": "[", "⟨": "⟨", "⌊": "⌊", "⌈": "⌈",
    "⟮": "⟮", "⎰": "⎰", "┌": "┌", "└": "└",
    "\\{": "{", "\\lbrace": "lbrace", "\\lbrack": "lbrack",
    "\\lparen": "lparen", "\\langle": "langle", "\\lfloor": "lfloor",
    "\\lceil": "lceil", "\\lvert": "lvert", "\\lVert": "lVert",
    "\\lgroup": "lgroup", "\\lmoustache": "lmoustache",
    "\\@ulcorner": "@ulcorner", "\\@llcorner": "@llcorner",
};
const genfracRightDelimiterText: Record<string, string | undefined> = {
  __proto__: null!,
    ")": ")", "]": "]", "⟩": "⟩", "⌋": "⌋", "⌉": "⌉",
    "⟯": "⟯", "⎱": "⎱", "┐": "┐", "┘": "┘", "?": "?", "!": "!",
    "\\}": "}", "\\rbrace": "rbrace", "\\rbrack": "rbrack",
    "\\rparen": "rparen", "\\rangle": "rangle", "\\rfloor": "rfloor",
    "\\rceil": "rceil", "\\rvert": "rvert", "\\rVert": "rVert",
    "\\rgroup": "rgroup", "\\rmoustache": "rmoustache",
    "\\@urcorner": "@urcorner", "\\@lrcorner": "@lrcorner",
};
const middleDelimiters: Delimiters = Object.assign(Object.create(null), delimiters, {
  "|": "|", "\\vert": "|", ".": ".", "\\lt": "<", "\\gt": ">",
});
const fences: Record<"prefix" | "postfix", Delimiters> = {
  prefix: { __proto__: null! }, postfix: { __proto__: null! },
};

function rowFence(character: string, form: "prefix" | "postfix"): string {
  return fences[form][character] ??= form === "prefix"
    ? ["<mrow>", fence(character, form)].join("") : [fence(character, form), "</mrow>"].join("");
}

const horizontalMarks = { overbrace: "⏞", underbrace: "⏟", overbracket: "⎴", underbracket: "⎵" };

function horizontalMark(body: string, name: keyof typeof horizontalMarks, styleBody = true): Operator {
  const displayBody = styleBody
    ? '<mstyle scriptlevel="0" displaystyle="true">' + body + "</mstyle>" : body;
  const above = name === "overbrace" || name === "overbracket";
  const mark = name === "overbrace" || name === "underbrace" ? "brace" : name;
  const symbol = '<mo stretchy="true">' + horizontalMarks[name] + "</mo>";
  const markup = above
    ? '<mover accent="true">' + displayBody + symbol + "</mover>"
    : '<munder accentunder="true">' + displayBody + symbol + "</munder>";
  return { kind: "mark", markup, defaultLimits: "fixed", mark };
}

function namedOperator(text: string, defaultLimits: "side" | "movable", displayLimits = false): Operator {
  const markup = token("mi", text, ' mathvariant="normal" style="margin-inline-start:0.166667em"') +
    '<mo lspace="0" rspace="0.166667em">\u2061</mo>';
  const base = row(token("mi", text, ' mathvariant="normal"') + '<mo lspace="0" rspace="0">\u2061</mo>');
  return displayLimits
    ? { kind: "function", markup, base, defaultLimits, displayLimits: true }
    : { kind: "function", markup, base, defaultLimits };
}

function operatorNameMarkup(label: string, defaultLimits: "side" | "movable"): Operator {
  const content = token("mi", label, ' mathvariant="normal"');
  const markup = token("mi", label, ' mathvariant="normal" style="margin-inline-start:0.166667em"') +
    '<mo lspace="0" rspace="0.166667em">\u2061</mo>';
  const base = row(content + '<mo lspace="0" rspace="0">\u2061</mo>');
  return { kind: "function", markup, base, defaultLimits };
}

function operatorNameString(markup: string): string | undefined {
  if (markup.includes("\u2061")) return undefined;
  const elements = topLevelElements(markup);
  if (elements.length === 0) return "";
  let result = "";
  for (const element of elements) {
    const text = operatorNameElementText(element);
    if (text === undefined) return undefined;
    result += text;
  }
  return result;
}

function operatorNameElementText(element: string): string | undefined {
  const match = /^<([a-zA-Z]+)([^>]*)>([\s\S]*)<\/\1>$/.exec(element);
  if (!match) return undefined;
  const tag = match[1]!;
  const attributes = match[2]!;
  const inner = match[3]!;
  if (tag === "mi" || tag === "mn" || tag === "mtext") {
    return inner.includes("<") ? undefined : inner;
  }
  if (tag === "mspace") {
    if (inner !== "") return undefined;
    const width = / width="(-?[0-9.]+)em"/.exec(attributes);
    if (width) {
      const value = Number(width[1]);
      if (Math.abs(value - 0.333333) < 0.001) return "\u00a0";
      const text = spaceText(value);
      if (text !== undefined) return text;
      return value > 0 ? " " : "";
    }
    const style = /margin-inline-end:(-?[0-9.]+)em/.exec(attributes);
    if (style) return spaceText(Number(style[1])) ?? "";
    return "";
  }
  if (tag === "mo") {
    if (inner === "" || inner.includes("<")) return undefined;
    const text = inner.replace(/\u2212/g, "-").replace(/\u2217/g, "*");
    return / fence="true"/.test(attributes) ? text : text.replace(/\|/g, "∣");
  }
  if (tag === "mrow") {
    const children = topLevelElements(inner);
    if (children.length !== 1) return undefined;
    return operatorNameElementText(children[0]!);
  }
  return undefined;
}

function largeOperator(symbol: string, defaultLimits: "side" | "movable"): Operator {
  const markup = staticToken("mo", symbol, ' form="prefix" largeop="true" movablelimits="false"');
  return { kind: "symbol", markup, defaultLimits };
}

function customFunctionOperator(label: string, defaultLimits: "side" | "movable"): Operator {
  const markup = '<mi mathvariant="normal">' + label + "</mi>" +
    '<mo lspace="0" rspace="0.166667em">\u2061</mo>';
  const base = row('<mi mathvariant="normal">' + label + "</mi>" +
    '<mo lspace="0" rspace="0">\u2061</mo>');
  return { kind: "function", markup, base, defaultLimits, displayLimits: true };
}

function decoratedLimit(tag: "mover" | "munder", accent: "accent" | "accentunder", mark: string): Operator {
  return customFunctionOperator("<" + tag + " " + accent + '="true"><mrow><mi mathvariant="normal">l</mi>' +
    '<mi mathvariant="normal">i</mi><mi mathvariant="normal">m</mi></mrow>' +
    '<mo stretchy="true">' + mark + "</mo></" + tag + ">", "movable");
}

const extensibleArrows: Record<string, string | undefined> = {
  __proto__: null!,
  xleftarrow: "←", xrightarrow: "→", xleftrightarrow: "↔",
  xLeftarrow: "⇐", xRightarrow: "⇒", xLeftrightarrow: "⇔",
  xhookleftarrow: "↩", xhookrightarrow: "↪", xmapsto: "↦",
  xleftharpoonup: "↼", xleftharpoondown: "↽", xrightharpoonup: "⇀", xrightharpoondown: "⇁",
  xrightleftharpoons: "⇌", xleftrightharpoons: "⇋", xlongequal: "=",
  xtwoheadleftarrow: "↞", xtwoheadrightarrow: "↠", xtofrom: "⇄",
  xrightleftarrows: "⇄", xrightequilibrium: "⇌", xleftequilibrium: "⇋",
};

function arrowLabel(body: string): string {
  // Chromium treats a relative mpadded width as an absolute width.
  const style = "display:inline-flex;justify-content:center;min-width:2em;padding-inline:.3em";
  return token("mpadded", body, ' style="' + style + '"');
}

const textAccentGlyphs: Record<string, string | undefined> = {
  __proto__: null!,
  "'": "ˊ", "`": "ˋ", "^": "ˆ", "~": "˜", "=": "ˉ", u: "˘", ".": "˙", '"': "¨",
  c: "¸", r: "˚", H: "˝", v: "ˇ",
};
const mathTextAccents: Record<string, string | undefined> = Object.assign(
  Object.create(null), textAccentGlyphs, { textcircled: "◯" },
);
const UNICODE_ACCENT_BASES = new Set([
  ..."abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
  ..."αβγδεϵζηθϑικλμνξοπϖρϱςστυφϕχψωΓΔΘΛΞΠΣΥΦΨΩ",
]);
const unicodeAccentGlyphs: Record<string, { math: string; text: string } | undefined> =
  Object.assign(Object.create(null), {
    "\u0301": { math: "ˊ", text: "ˊ" },
    "\u0300": { math: "ˋ", text: "ˋ" },
    "\u0308": { math: "¨", text: "¨" },
    "\u0303": { math: "~", text: "˜" },
    "\u0304": { math: "ˉ", text: "ˉ" },
    "\u0306": { math: "˘", text: "˘" },
    "\u030c": { math: "ˇ", text: "ˇ" },
    "\u0302": { math: "^", text: "ˆ" },
    "\u0307": { math: "˙", text: "˙" },
    "\u030a": { math: "˚", text: "˚" },
    "\u030b": { math: "\\H", text: "˝" },
    "\u0327": { math: "\\c", text: "¸" },
  });

function isCombiningAccent(code: number): boolean {
  return code >= 0x0300 && code <= 0x036f;
}

function decomposeUnicodeAccents(character: string):
  { base: string; marks: readonly string[] } | undefined {
  if (character.length !== 1) return undefined;
  const code = character.charCodeAt(0);
  if (code < 128) return undefined;
  const decomposed = character.normalize("NFD");
  if (decomposed.length <= 1 || decomposed === character) return undefined;
  if (character.normalize("NFC") !== character) return undefined;
  const base = decomposed[0]!;
  if (!UNICODE_ACCENT_BASES.has(base)) return undefined;
  const marks = Array.from(decomposed.slice(1));
  if (marks.length < 1 || marks.length > 2) return undefined;
  if (marks.length === 2 && marks[0] === marks[1]) return undefined;
  for (const mark of marks) {
    if (unicodeAccentGlyphs[mark] === undefined) return undefined;
  }
  return { base, marks };
}

function applyUnicodeAccents(markup: string, marks: readonly string[], mode: "math" | "text"): string {
  let result = markup;
  for (const mark of marks) {
    const glyph = unicodeAccentGlyphs[mark]![mode];
    result = '<mover accent="true">' + result + "<mo>" + glyph + "</mo></mover>";
  }
  return result;
}

const accents: Record<string, string | undefined> = {
  __proto__: null!,
  hat: '<mo stretchy="false">^</mo>',
  widehat: '<mo stretchy="true">^</mo>',
  tilde: '<mo stretchy="false">~</mo>',
  widetilde: '<mo stretchy="true">~</mo>',
  bar: '<mo stretchy="false">ˉ</mo>',
  overline: '<mo stretchy="true">‾</mo>',
  vec: '<mo stretchy="false">⃗</mo>',
  dot: '<mo stretchy="false">˙</mo>',
  ddot: '<mo stretchy="false">¨</mo>',
};

type FieldAccent = readonly [glyph: string, placement: "fixed" | "over" | "under"];
const fieldAccents: Record<string, FieldAccent | undefined> = Object.assign(Object.create(null), {
  breve: ["˘", "fixed"], check: ["ˇ", "fixed"], acute: ["ˊ", "fixed"],
  grave: ["ˋ", "fixed"], mathring: ["˚", "fixed"],
  widecheck: ["ˇ", "over"], utilde: ["~", "under"],
  overrightarrow: ["→", "over"], overleftarrow: ["←", "over"], overleftrightarrow: ["↔", "over"],
  underrightarrow: ["→", "under"], underleftarrow: ["←", "under"], underleftrightarrow: ["↔", "under"],
  Overrightarrow: ["⇒", "over"], overleftharpoon: ["↼", "over"], overrightharpoon: ["⇀", "over"],
  overgroup: ["⏠", "over"], undergroup: ["⏡", "under"],
  overlinesegment: ["undefined", "over"], underlinesegment: ["undefined", "under"],
} satisfies Record<string, FieldAccent>);

const textControls: Record<string, string | undefined> = {
  __proto__: null!,
  "{": "{", "}": "}", "%": "%", "#": "#", "&": "&amp;", "$": "$", _: "_",
  " ": "&#160;", textbackslash: "\\", textasciicircum: "^", textasciitilde: "~",
  textcopyright: "©", textregistered: "®", textdegree: "°", textsterling: "£",
  textdollar: "$", textendash: "–", textemdash: "—", textquoteleft: "‘",
  textquoteright: "’", textquotedblleft: "“", textquotedblright: "”",
  textless: "&lt;", textgreater: "&gt;", textbar: "|", textbardbl: "∥",
  textellipsis: "\u0000", textdagger: "†", textdaggerdbl: "‡",
  textunderscore: "_", textbraceleft: "{", textbraceright: "}",
  copyright: "©", circledR: "®", i: "ı", j: "ȷ", ss: "ß", ae: "æ", oe: "œ",
  o: "ø", AE: "Æ", OE: "Œ", O: "Ø", S: "§", P: "¶", dag: "†", ddag: "‡",
  pounds: "£", checkmark: "✓", degree: "°", yen: "¥", maltese: "✠",
  space: "&#160;", nobreakspace: "&#160;", ordinarycolon: ":",
  nonumber: "", notag: "",
};
const operatorControls: typeof textControls = Object.assign(Object.create(null), textControls, {
  ",": "\u2009", thinspace: "\u2009", ":": "\u205f", ">": "\u205f", medspace: "\u205f",
  ";": "\u2005", thickspace: "\u2005", enspace: "\u2002", quad: "\u2003", qquad: "\u2003\u2003",
  textellipsis: undefined,
});

const nonRelationNames = lazySet(() => ["@cdots", "ldots", "ddots", "%", "_", "ldotp", "cdotp", "prime", "mathellipsis"]);
const binRelMarkups = lazySet(() => {
  const markups = [..."+-*=<>"].map((character) => ascii[character.charCodeAt(0)]!);
  const add = (name: string): void => {
    const atom = commandAtom(name);
    if (typeof atom === "string") markups.push(atom);
  };
  for (const name in operatorSymbols) {
    if (!nonRelationNames.has(name)) add(name);
  }
  for (const name in colonRelations) add(name);
  for (const name of ["vcentcolon", "ratio", "mapsfrom"]) add(name);
  return markups;
});

const binAtomCommandNames = [
  "mp", "ominus", "uplus", "sqcap", "ast", "sqcup", "bigcirc", "bullet", "ddagger", "wr", "amalg",
  "And", "unlhd", "unrhd", "lessdot", "gtrdot", "lhd", "rhd", "dotplus", "smallsetminus", "Cap",
  "Cup", "doublebarwedge", "boxminus", "boxplus", "divideontimes", "ltimes", "rtimes",
  "leftthreetimes", "rightthreetimes", "curlywedge", "curlyvee", "circleddash", "circledast",
  "centerdot", "intercal", "doublecap", "doublecup", "boxtimes", "*", "+", "-", "cdot", "circ",
  "div", "pm", "times", "cap", "cup", "setminus", "land", "lor", "wedge", "vee", "barwedge",
  "veebar", "odot", "oplus", "otimes", "oslash", "circledcirc", "boxdot", "bigtriangleup",
  "bigtriangledown", "dagger", "diamond", "star", "triangleleft", "triangleright",
];
const macroBackedAtomCommands = lazySet(() => [
  "!", ",", ":", ";", ">", "Colonapprox", "Coloneq", "Coloneqq", "Colonsim", "Eqcolon", "Eqqcolon",
  "colonapprox", "coloncolon", "coloncolonapprox", "coloncolonequals", "coloncolonminus",
  "coloncolonsim", "coloneq", "coloneqq", "colonequals", "colonminus", "colonsim", "dblcolon",
  "enspace", "eqcolon", "eqqcolon", "equalscolon", "equalscoloncolon", "gvertneqq", "iff", "imath",
  "impliedby", "implies", "jmath", "lBrace", "llbracket", "llcorner", "lrcorner", "lvertneqq",
  "mapsfrom", "medspace", "minuscolon", "minuscoloncolon", "minuso", "ne", "negthinspace", "neq",
  "ngeqq", "ngeqslant", "nleqq", "nleqslant", "notin", "notni", "nshortmid", "nshortparallel",
  "nsubseteqq", "nsupseteqq", "qquad", "quad", "rBrace", "ratio", "rrbracket",
  "textcopyright", "textregistered", "thickspace", "thinspace", "ulcorner", "urcorner",
  "varsubsetneq", "varsubsetneqq", "varsupsetneq", "varsupsetneqq", "vcentcolon", "vdots",
]);
const ordOnlyAtomCommands = lazySet(() => ["ldotp", "cdotp", "prime", "mathellipsis"]);
const binSymbolMarkups = lazySet(() => {
  const markups = [..."+-*"].map((character) => ascii[character.charCodeAt(0)]!);
  for (const name of binAtomCommandNames) {
    const atom = commandAtom(name);
    if (typeof atom === "string") markups.push(atom);
  }
  return markups;
});

// Relations are the marked symbols that are not binary operators.
function isRelSymbolMarkup(markup: string): boolean {
  return markup === ascii[58] || (binRelMarkups.has(markup) && !binSymbolMarkups.has(markup));
}

const MOD_MARKUP = "<mrow><mi mathvariant=\"normal\">m</mi><mi mathvariant=\"normal\">o</mi>" +
  "<mi mathvariant=\"normal\">d</mi></mrow>";
const NOT_SLASH = '<mi mathvariant="normal">\u0338</mi>';

function notSlashes(count: number): string {
  return count === 1 ? NOT_SLASH : '<mi mathvariant="normal">' + "\u0338".repeat(count) + "</mi>";
}

const boldSymbolMarkups = new Map<string, string>();
const overlaidMarkups = new Map<string, string | null>();

function overlayNot(markup: string): string | undefined {
  if (markup.length > 96) return buildOverlay(markup);
  let overlaid = overlaidMarkups.get(markup);
  if (overlaid === undefined) {
    overlaid = buildOverlay(markup) ?? null;
    if (overlaidMarkups.size < 256) overlaidMarkups.set(markup, overlaid);
  }
  return overlaid ?? undefined;
}

function buildOverlay(markup: string): string | undefined {
  let target = markup;
  for (;;) {
    if (!target.startsWith("<mrow>") || !target.endsWith("</mrow>")) break;
    const spans = topLevelElementSpans(target);
    if (spans.length !== 1 || spans[0]!.text !== target) break;
    target = target.slice(6, -7);
  }
  const match = /^<(mi|mo|mn)([^>]*)>([^<]*)<\/\1>$/.exec(target);
  if (!match) return undefined;
  const text = match[3]!;
  if (!text) return undefined;
  let cut = 1;
  if (text.charCodeAt(0) === 38) {
    const semi = text.indexOf(";");
    if (semi > 0) cut = semi + 1;
  } else if (text.length > 1 && text.charCodeAt(0) >= 0xd800 && text.charCodeAt(0) <= 0xdbff) {
    cut = 2;
  }
  return "<" + match[1] + match[2] + ">" + text.slice(0, cut) + "\u0338" + text.slice(cut) +
    "</" + match[1] + ">";
}

function muScale(style: MathStyle): number {
  return style === MathStyle.Script ? 1.171 : style === MathStyle.ScriptScript ? 1.472 : 1;
}

function formatEm(value: number): string {
  return Number(value.toFixed(4)) + "em";
}

const lengthUnits: Record<string, number | undefined> = {
  __proto__: null!,
  pt: 0.1, bp: 803 / 8000, pc: 1.2, mm: 7227 / 25400, cm: 7227 / 2540,
  in: 7.227, em: 1, ex: 0.431, dd: 1238 / 11570, cc: 14856 / 11570,
  nd: 685 / 6420, nc: 1370 / 1070, sp: 1 / 655360, px: 803 / 8000,
};

function lengthScale(style: MathStyle): number {
  return style === MathStyle.Script ? 10 / 7 : style === MathStyle.ScriptScript ? 2 : 1;
}

function spaceText(width: number): string | undefined {
  if (width >= 0.05555 && width <= 0.05556) return "\u200a";
  if (width >= 0.1666 && width <= 0.1667) return "\u2009";
  if (width >= 0.2222 && width <= 0.2223) return "\u2005";
  if (width >= 0.2777 && width <= 0.2778) return "\u2005\u200a";
  if (width >= -0.05556 && width <= -0.05555) return "\u200a\u2063";
  if (width >= -0.1667 && width <= -0.1666) return "\u2009\u2063";
  if (width >= -0.2223 && width <= -0.2222) return "\u205f\u2063";
  if (width >= -0.2778 && width <= -0.2777) return "\u2005\u2063";
  return undefined;
}

// The style choices in the expansions of \pmod, \mod and \colon, with their mu widths.
const builtinChoices: [string, number[]][] = [
  ["{\\mkern18mu}{\\mkern8mu}{\\mkern8mu}{\\mkern8mu}", [18, 8, 8, 8]],
  ["{\\mkern18mu}{\\mkern12mu}{\\mkern12mu}{\\mkern12mu}", [18, 12, 12, 12]],
  ["{\\mkern-3mu}{\\mkern-3mu}{}{}", [-3, -3, 0, 0]],
];

const spaceMarkups = new Map<number, string>();
// Whole mu widths from -18 to 18 in the three math sizes.
const muSpaceMarkups: (string | undefined)[] = new Array(111).fill(undefined);

function spaceMarkup(width: number): string {
  const cached = spaceMarkups.get(width);
  if (cached !== undefined) return cached;
  const text = spaceText(width);
  const markup = text !== undefined
    ? "<mtext>" + text + "</mtext>"
    : '<mspace width="' + Number(width.toFixed(4)) + 'em"></mspace>';
  if (spaceMarkups.size < 256) spaceMarkups.set(width, markup);
  return markup;
}

function muScaleAtCategory(category: number | undefined): number {
  return category === 2 ? 1.472 : category === 1 ? 1.171 : 1;
}

function markup(atom: Atom): string {
  return typeof atom === "string" ? atom : atom.markup;
}

function argumentMarkup(atom: Atom): string {
  if (typeof atom === "string") return atom;
  return atom.kind === "function" ? atom.base : atom.markup;
}

function applyFont(markup: string, font: MathFont): string {
  if (font === "" || font === "normal") return markup;
  let variant: string;
  if (font === "boldsymbol") {
    if (markup.startsWith("<mn")) variant = "bold";
    else if (markup.startsWith("<mi")) variant = "bold-italic";
    else return markup;
  } else {
    variant = mathFontVariant[font];
    if (!markup.startsWith("<mi") && !markup.startsWith("<mn")) return markup;
  }
  const end = markup.indexOf(">");
  if (end < 0) return markup;
  const opening = markup.slice(0, end);
  const replacement = / mathvariant="[^"]*"/.test(opening)
    ? opening.replace(/ mathvariant="[^"]*"/, ' mathvariant="' + variant + '"')
    : opening + ' mathvariant="' + variant + '"';
  return replacement + markup.slice(end);
}

function applyAtomFont(atom: Atom, font: MathFont): Atom {
  return typeof atom === "string" ? applyFont(atom, font) : atom;
}

type FontTable = {
  atoms: readonly (string | undefined)[];
  // Digits and dots may start a longer number, so lists read them separately.
  listAtoms: readonly (string | undefined)[];
  groups: readonly (string | undefined)[];
  numberOpening: string;
};
const plainFontTable: FontTable = {
  atoms: ascii, listAtoms: listAscii, groups: groupedAscii, numberOpening: "<mn>",
};
const fontTables = new Map<MathFont, FontTable>();

function fontTable(font: MathFont): FontTable {
  if (font === "") return plainFontTable;
  const cached = fontTables.get(font);
  if (cached !== undefined) return cached;
  const atoms = ascii.map((value, code) => value === undefined ? undefined :
    font === "normal" && isLetter(code) ? uprightLetter(code) : applyFont(value, font));
  const number = applyFont("<mn>0</mn>", font);
  const table: FontTable = {
    atoms,
    listAtoms: atoms.map((value, code) => isDigit(code) || code === Code.Dot ? undefined : value),
    groups: atoms.map((value, code) => value === undefined || code === Code.Dot || code === Code.Pipe
      ? undefined : ["<mrow>", value, "</mrow>"].join("")),
    numberOpening: number.slice(0, number.indexOf(">") + 1),
  };
  fontTables.set(font, table);
  return table;
}

function unicodeFallbackMarkup(character: string, font: MathFont, marked: boolean): string {
  const text = escapeText(character);
  if (font === "boldsymbol" && !marked) return '<mi mathvariant="bold">' + text + "</mi>";
  const variant = font === "boldsymbol" ? "bold" :
    font === "" || font === "normal" ? "" : mathFontVariant[font];
  return variant
    ? '<mtext mathvariant="' + variant + '">' + text + "</mtext>"
    : "<mtext>" + text + "</mtext>";
}

const enum TokenFlag {
  Frozen = 1 << 0,
  Literal = 1 << 1,
  Internal = 1 << 2,
  TreatAsRelax = 1 << 3,
  Boundary = 1 << 4,
  ArgSentinel = 1 << 5,
  RejectNoexpandBoundary = 1 << 6,
  UrlArgument = 1 << 7,
  UrlCommentScan = 1 << 8,
  UrlCommentNewline = 1 << 9,
  FromExpansion = 1 << 10,
  RawEnd = 1 << 11,
}

type TokenDetail = {
  readonly rawWhitespace?: string | undefined;
  readonly comment?: string | undefined;
  readonly commentPosition?: number | undefined;
  readonly commentWhitespace?: string | undefined;
  readonly commentWhitespacePosition?: number | undefined;
  readonly urlCommentEnd?: number | undefined;
};

// Every token has the same fields, so the expander's property reads stay monomorphic.
// Marks share one integer. Whitespace and comment details are rare and live in an immutable record.
class MacroToken {
  constructor(
    public text: string,
    public position: number,
    public end: number | undefined = undefined,
    public flags = 0,
    public argumentClose: MacroToken | undefined = undefined,
    private detail: TokenDetail | undefined = undefined,
  ) {}

  copy(flags = 0, position = this.position): MacroToken {
    return new MacroToken(this.text, position, this.end, this.flags | flags, this.argumentClose, this.detail);
  }

  private mark(flag: TokenFlag, value: boolean): void {
    this.flags = value ? this.flags | flag : this.flags & ~flag;
  }

  get frozen(): boolean { return (this.flags & TokenFlag.Frozen) !== 0; }
  set frozen(value: boolean) { this.mark(TokenFlag.Frozen, value); }
  get literal(): boolean { return (this.flags & TokenFlag.Literal) !== 0; }
  set literal(value: boolean) { this.mark(TokenFlag.Literal, value); }
  get internal(): boolean { return (this.flags & TokenFlag.Internal) !== 0; }
  set internal(value: boolean) { this.mark(TokenFlag.Internal, value); }
  get treatAsRelax(): boolean { return (this.flags & TokenFlag.TreatAsRelax) !== 0; }
  set treatAsRelax(value: boolean) { this.mark(TokenFlag.TreatAsRelax, value); }
  get boundary(): boolean { return (this.flags & TokenFlag.Boundary) !== 0; }
  set boundary(value: boolean) { this.mark(TokenFlag.Boundary, value); }
  get argSentinel(): boolean { return (this.flags & TokenFlag.ArgSentinel) !== 0; }
  set argSentinel(value: boolean) { this.mark(TokenFlag.ArgSentinel, value); }
  get rejectNoexpandBoundary(): boolean { return (this.flags & TokenFlag.RejectNoexpandBoundary) !== 0; }
  set rejectNoexpandBoundary(value: boolean) { this.mark(TokenFlag.RejectNoexpandBoundary, value); }
  get urlArgument(): boolean { return (this.flags & TokenFlag.UrlArgument) !== 0; }
  set urlArgument(value: boolean) { this.mark(TokenFlag.UrlArgument, value); }
  get urlCommentScan(): boolean { return (this.flags & TokenFlag.UrlCommentScan) !== 0; }
  set urlCommentScan(value: boolean) { this.mark(TokenFlag.UrlCommentScan, value); }
  get urlCommentNewline(): boolean { return (this.flags & TokenFlag.UrlCommentNewline) !== 0; }
  set urlCommentNewline(value: boolean) { this.mark(TokenFlag.UrlCommentNewline, value); }
  get fromExpansion(): boolean { return (this.flags & TokenFlag.FromExpansion) !== 0; }
  set fromExpansion(value: boolean) { this.mark(TokenFlag.FromExpansion, value); }
  get rawEnd(): boolean { return (this.flags & TokenFlag.RawEnd) !== 0; }
  set rawEnd(value: boolean) { this.mark(TokenFlag.RawEnd, value); }

  get rawWhitespace(): string | undefined { return this.detail?.rawWhitespace; }
  set rawWhitespace(value: string | undefined) { this.detail = { ...this.detail, rawWhitespace: value }; }
  get comment(): string | undefined { return this.detail?.comment; }
  set comment(value: string | undefined) { this.detail = { ...this.detail, comment: value }; }
  get commentPosition(): number | undefined { return this.detail?.commentPosition; }
  set commentPosition(value: number | undefined) { this.detail = { ...this.detail, commentPosition: value }; }
  get commentWhitespace(): string | undefined { return this.detail?.commentWhitespace; }
  set commentWhitespace(value: string | undefined) { this.detail = { ...this.detail, commentWhitespace: value }; }
  get commentWhitespacePosition(): number | undefined { return this.detail?.commentWhitespacePosition; }
  set commentWhitespacePosition(value: number | undefined) { this.detail = { ...this.detail, commentWhitespacePosition: value }; }
  get urlCommentEnd(): number | undefined { return this.detail?.urlCommentEnd; }
  set urlCommentEnd(value: number | undefined) { this.detail = { ...this.detail, urlCommentEnd: value }; }
}

function whitespaceToken(position: number, end: number | undefined, rawWhitespace: string): MacroToken {
  return new MacroToken(" ", position, end, 0, undefined, { rawWhitespace });
}
type MacroArgument = MacroToken | MacroToken[];
const closeGroupDelimiter: readonly string[] = ["}"];
const closeBracketDelimiter: readonly string[] = ["]"];

type Macro = {
  prefix: readonly string[];
  delimiters: readonly (readonly string[])[];
  firstDefault: MacroToken[] | undefined;
  firstDefaultWork: number;
  body: readonly (MacroToken | number)[];
  bodyWork: number;
  paramIndices: readonly number[];
  builtin?: boolean;
};
const EMPTY_STRINGS: readonly string[] = [];
const EMPTY_NUMBERS: readonly number[] = [];

const definitionNames = lazySet(() => [
  "def", "gdef", "edef", "xdef", "newcommand", "renewcommand", "providecommand",
  "DeclareMathOperator", "let", "futurelet", "global", "long", "noexpand",
]);
const prefixTargetControls = lazySet(() => [
  "\\global", "\\long", "\\def", "\\gdef", "\\edef", "\\xdef", "\\let", "\\futurelet",
]);
function startsWithExpansion(source: string): boolean {
  if (source.charCodeAt(0) !== Code.Backslash) return false;
  switch (source.charCodeAt(1)) {
    case 100: return source.startsWith("\\def", 0) && !isLetter(source.charCodeAt(4)); // d
    case 101: return source.startsWith("\\edef", 0) && !isLetter(source.charCodeAt(5)); // e
    case 102: return source.startsWith("\\futurelet", 0) && !isLetter(source.charCodeAt(10)); // f
    case 103: // g
      return (source.startsWith("\\gdef", 0) && !isLetter(source.charCodeAt(5))) ||
        (source.startsWith("\\global", 0) && !isLetter(source.charCodeAt(7)));
    case 108: // l
      return (source.startsWith("\\let", 0) && !isLetter(source.charCodeAt(4))) ||
        (source.startsWith("\\long", 0) && !isLetter(source.charCodeAt(5)));
    case 110: // n
      return (source.startsWith("\\newcommand", 0) && !isLetter(source.charCodeAt(11))) ||
        (source.startsWith("\\noexpand", 0) && !isLetter(source.charCodeAt(9)));
    case 114: return source.startsWith("\\renewcommand", 0) && !isLetter(source.charCodeAt(13)); // r
    case 112: return source.startsWith("\\providecommand", 0) && !isLetter(source.charCodeAt(15)); // p
    case 120: return source.startsWith("\\xdef", 0) && !isLetter(source.charCodeAt(5)); // x
    case 68: return source.startsWith("\\DeclareMathOperator", 0) && !isLetter(source.charCodeAt(20)); // D
    case 98: // b; guards the common \begin prefix before the full \begingroup comparison.
      return source.charCodeAt(6) === 103 && source.startsWith("\\begingroup", 0) &&
        !isLetter(source.charCodeAt(11));
    default: return false;
  }
}

const builtinMacroSources: Record<string, string> = {
  __proto__: null!,
  varGamma: "\\mathit{\\Gamma}", varDelta: "\\mathit{\\Delta}",
  varTheta: "\\mathit{\\Theta}", varLambda: "\\mathit{\\Lambda}",
  varXi: "\\mathit{\\Xi}", varPi: "\\mathit{\\Pi}",
  varSigma: "\\mathit{\\Sigma}", varUpsilon: "\\mathit{\\Upsilon}",
  varPhi: "\\mathit{\\Phi}", varPsi: "\\mathit{\\Psi}",
  varOmega: "\\mathit{\\Omega}",
  Bbbk: "\\mathbb{k}",
  mathstrut: "\\vphantom{(}",
  llap: "\\mathllap{\\textrm{#1}}",
  rlap: "\\mathrlap{\\textrm{#1}}",
  clap: "\\mathclap{\\textrm{#1}}",
  underbar: "\\underline{\\text{#1}}",
  newline: "\\\\" + "\\relax",
  bgroup: "{",
  egroup: "}",
  relax: "",
  copyright: "\\text{©}",
  darr: "\\downarrow", dArr: "\\Downarrow", Darr: "\\Downarrow",
  lang: "\\langle", rang: "\\rangle",
  uarr: "\\uparrow", uArr: "\\Uparrow", Uarr: "\\Uparrow",
  N: "\\mathbb{N}", R: "\\mathbb{R}", Z: "\\mathbb{Z}",
  alef: "\\aleph", alefsym: "\\aleph",
  Alpha: "\\mathrm{A}", Beta: "\\mathrm{B}", Chi: "\\mathrm{X}",
  Epsilon: "\\mathrm{E}", Eta: "\\mathrm{H}", Iota: "\\mathrm{I}",
  Kappa: "\\mathrm{K}", Mu: "\\mathrm{M}", Nu: "\\mathrm{N}",
  Omicron: "\\mathrm{O}", Rho: "\\mathrm{P}", Tau: "\\mathrm{T}",
  Zeta: "\\mathrm{Z}",
  bull: "\\bullet", clubs: "\\clubsuit", diamonds: "\\diamondsuit",
  hearts: "\\heartsuit", spades: "\\spadesuit",
  cnums: "\\mathbb{C}", Complex: "\\mathbb{C}",
  Dagger: "\\ddagger", empty: "\\emptyset", exist: "\\exists",
  harr: "\\leftrightarrow", hArr: "\\Leftrightarrow", Harr: "\\Leftrightarrow",
  larr: "\\leftarrow", lArr: "\\Leftarrow", Larr: "\\Leftarrow",
  rarr: "\\rightarrow", rArr: "\\Rightarrow", Rarr: "\\Rightarrow",
  lrarr: "\\leftrightarrow", lrArr: "\\Leftrightarrow", Lrarr: "\\Leftrightarrow",
  image: "\\Im", infin: "\\infty", isin: "\\in",
  natnums: "\\mathbb{N}", plusmn: "\\pm", real: "\\Re",
  reals: "\\mathbb{R}", Reals: "\\mathbb{R}",
  sdot: "\\cdot", sect: "\\S", sub: "\\subset", sube: "\\subseteq",
  supe: "\\supseteq", thetasym: "\\vartheta", weierp: "\\wp",
  TeX: "\\textrm{\\html@mathml{T\\kern-.1667em\\raisebox{-.5ex}{E}\\kern-.125emX}{TeX}}",
  LaTeX: "\\textrm{\\html@mathml{L\\kern-.36em\\raisebox{0.205em}{\\scriptstyle A}\\kern-.15em\\textrm{\\html@mathml{T\\kern-.1667em\\raisebox{-.5ex}{E}\\kern-.125emX}{TeX}}}{LaTeX}}",
  KaTeX: "\\textrm{\\html@mathml{K\\kern-.17em\\raisebox{0.205em}{\\scriptstyle A}\\kern-.15em\\textrm{\\html@mathml{T\\kern-.1667em\\raisebox{-.5ex}{E}\\kern-.125emX}{TeX}}}{KaTeX}}",
  dddot: "{\\overset{\\raisebox{-0.1ex}{\\normalsize ...}}{#1}}",
  ddddot: "{\\overset{\\raisebox{-0.1ex}{\\normalsize ....}}{#1}}",
  iff: "\\DOTSB\\;\\\uE004\\;",
  implies: "\\DOTSB\\;\\\uE005\\;",
  impliedby: "\\DOTSB\\;\\\uE006\\;",
  "@ifstar": "\\@ifnextchar *{\\@firstoftwo{#1}}",
  Braket: "\\bra@ket{\\left\\langle}{\\,\\middle\\vert\\,}{\\,\\middle\\vert\\,}{\\right\\rangle}",
  Set: "\\bra@set{\\left\\{\\\uE002\\relax}{\\\uE003\\relax\\middle\\vert\\\uE003\\relax}{\\\uE003\\relax\\middle\\Vert\\\uE003\\relax}{\\\uE002\\relax\\right\\}}",
  set: "\\bra@set{\\{\\,\\relax}{\\mid}{}{\\,\\relax\\}}",
  lq: "`", rq: "'", aa: "\\r a", AA: "\\r A",
  angln: "{\\angl n}",
  dotsb: "\\cdots", dotsm: "\\cdots",
  dotsi: "\\@dotsispacing\\cdots",
  DOTSI: "\\relax", DOTSB: "\\relax", DOTSX: "\\relax",
  tmspace: "\\TextOrMath{\\kern#1#3}{\\mskip#1#2}\\relax",
  thinspace: "\\tmspace+{3mu}{.1667em}",
  ":": "\\tmspace+{4mu}{.2222em}",
  ";": "\\tmspace+{5mu}{.2777em}",
  "!": "\\tmspace-{3mu}{.1667em}",
  ">": "\\mskip{4mu}",
  medspace: "\\:",
  thickspace: "\\;",
  negthinspace: "\\!",
  quad: "\\hskip1em\\relax",
  qquad: "\\hskip2em\\relax",
  "@hspace": "\\hskip #1\\relax",
  "@hspacer": "\\rule{0pt}{0pt}\\hskip #1\\relax",
  hspace: "\\@ifstar\\@hspacer\\@hspace",
  colon: "\\nobreak\\mskip2mu\\mathpunct{}\\mathchoice{\\mkern-3mu}{\\mkern-3mu}{}{}{:}\\mskip6mu\\relax",
  pod: "\\allowbreak\\mathchoice{\\mkern18mu}{\\mkern8mu}{\\mkern8mu}{\\mkern8mu}(#1)",
  pmod: "\\pod{{\\rm mod}\\mkern6mu#1}",
  mod: "\\allowbreak\\mathchoice{\\mkern18mu}{\\mkern12mu}{\\mkern12mu}{\\mkern12mu}{\\rm mod}\\thinspace\\thinspace#1",
  simcolon: "\\mathrel{\\sim\\mathrel{\\mkern-1.2mu}\\vcentcolon}",
  simcoloncolon: "\\mathrel{\\sim\\mathrel{\\mkern-1.2mu}\\dblcolon}",
  approxcolon: "\\mathrel{\\approx\\mathrel{\\mkern-1.2mu}\\vcentcolon}",
  approxcoloncolon: "\\mathrel{\\approx\\mathrel{\\mkern-1.2mu}\\dblcolon}",
  blue: "\\textcolor{##6495ed}{#1}", orange: "\\textcolor{##ffa500}{#1}", pink: "\\textcolor{##ff00af}{#1}", red: "\\textcolor{##df0030}{#1}",
  green: "\\textcolor{##28ae7b}{#1}", gray: "\\textcolor{gray}{#1}", purple: "\\textcolor{##9d38bd}{#1}", blueA: "\\textcolor{##ccfaff}{#1}",
  blueB: "\\textcolor{##80f6ff}{#1}", blueC: "\\textcolor{##63d9ea}{#1}", blueD: "\\textcolor{##11accd}{#1}", blueE: "\\textcolor{##0c7f99}{#1}",
  tealA: "\\textcolor{##94fff5}{#1}", tealB: "\\textcolor{##26edd5}{#1}", tealC: "\\textcolor{##01d1c1}{#1}", tealD: "\\textcolor{##01a995}{#1}",
  tealE: "\\textcolor{##208170}{#1}", greenA: "\\textcolor{##b6ffb0}{#1}", greenB: "\\textcolor{##8af281}{#1}", greenC: "\\textcolor{##74cf70}{#1}",
  greenD: "\\textcolor{##1fab54}{#1}", greenE: "\\textcolor{##0d923f}{#1}", goldA: "\\textcolor{##ffd0a9}{#1}", goldB: "\\textcolor{##ffbb71}{#1}",
  goldC: "\\textcolor{##ff9c39}{#1}", goldD: "\\textcolor{##e07d10}{#1}", goldE: "\\textcolor{##a75a05}{#1}", redA: "\\textcolor{##fca9a9}{#1}",
  redB: "\\textcolor{##ff8482}{#1}", redC: "\\textcolor{##f9685d}{#1}", redD: "\\textcolor{##e84d39}{#1}", redE: "\\textcolor{##bc2612}{#1}",
  maroonA: "\\textcolor{##ffbde0}{#1}", maroonB: "\\textcolor{##ff92c6}{#1}", maroonC: "\\textcolor{##ed5fa6}{#1}", maroonD: "\\textcolor{##ca337c}{#1}",
  maroonE: "\\textcolor{##9e034e}{#1}", purpleA: "\\textcolor{##ddd7ff}{#1}", purpleB: "\\textcolor{##c6b9fc}{#1}", purpleC: "\\textcolor{##aa87ff}{#1}",
  purpleD: "\\textcolor{##7854ab}{#1}", purpleE: "\\textcolor{##543b78}{#1}", mintA: "\\textcolor{##f5f9e8}{#1}", mintB: "\\textcolor{##edf2df}{#1}",
  mintC: "\\textcolor{##e0e5cc}{#1}", grayA: "\\textcolor{##f6f7f7}{#1}", grayB: "\\textcolor{##f0f1f2}{#1}", grayC: "\\textcolor{##e3e5e6}{#1}",
  grayD: "\\textcolor{##d6d8da}{#1}", grayE: "\\textcolor{##babec2}{#1}", grayF: "\\textcolor{##888d93}{#1}", grayG: "\\textcolor{##626569}{#1}",
  grayH: "\\textcolor{##3b3e40}{#1}", grayI: "\\textcolor{##21242c}{#1}", kaBlue: "\\textcolor{##314453}{#1}", kaGreen: "\\textcolor{##71B307}{#1}",
};

const spacingMacroNames = lazySet(() => [
  ":", ";", "!", ">", "thinspace", "medspace", "thickspace", "negthinspace",
  "quad", "qquad", "@hspace", "@hspacer",
]);

const specialMacroNames = lazySet(() => [
  "\\@firstoftwo", "\\@secondoftwo", "\\@ifnextchar", "\\char", "\\bra", "\\ket",
  "\\braket", "\\Bra", "\\Ket", "\\bra@ket", "\\bra@set",
  "\\TextOrMath", "\\message", "\\errmessage", "\\show",
  "\\cdots", "\\dots", "\\dotso", "\\dotsc", "\\dotsx",
]);

const braketSetRejectedKinds = lazySet<CommandKind>(() => [
  CommandKind.PlainFraction, CommandKind.Fraction, CommandKind.Sqrt,
  CommandKind.Font, CommandKind.Accent, CommandKind.TextAccent,
  CommandKind.Underline, CommandKind.Phantom, CommandKind.Stack,
  CommandKind.Enclose, CommandKind.OperatorName, CommandKind.Text,
  CommandKind.TextFont, CommandKind.Arrow, CommandKind.Field,
  CommandKind.Verb, CommandKind.NoTag, CommandKind.MathClass,
  CommandKind.MathOp, CommandKind.MathChoice,
]);

const dotsByToken: Record<string, string> = {
  __proto__: null!,
  ",": "\\dotsc",
  "\\not": "\\dotsb",
  "+": "\\dotsb", "=": "\\dotsb", "<": "\\dotsb", ">": "\\dotsb",
  "-": "\\dotsb", "*": "\\dotsb", ":": "\\dotsb",
  "\\DOTSB": "\\dotsb",
  "\\coprod": "\\dotsb", "\\bigvee": "\\dotsb", "\\bigwedge": "\\dotsb",
  "\\biguplus": "\\dotsb", "\\bigcap": "\\dotsb", "\\bigcup": "\\dotsb",
  "\\prod": "\\dotsb", "\\sum": "\\dotsb", "\\bigotimes": "\\dotsb",
  "\\bigoplus": "\\dotsb", "\\bigodot": "\\dotsb", "\\bigsqcup": "\\dotsb",
  "\\And": "\\dotsb", "\\longrightarrow": "\\dotsb",
  "\\Longrightarrow": "\\dotsb", "\\longleftarrow": "\\dotsb",
  "\\Longleftarrow": "\\dotsb", "\\longleftrightarrow": "\\dotsb",
  "\\Longleftrightarrow": "\\dotsb", "\\mapsto": "\\dotsb",
  "\\longmapsto": "\\dotsb", "\\hookrightarrow": "\\dotsb",
  "\\doteq": "\\dotsb",
  "\\mathbin": "\\dotsb", "\\mathrel": "\\dotsb",
  "\\relbar": "\\dotsb", "\\Relbar": "\\dotsb",
  "\\xrightarrow": "\\dotsb", "\\xleftarrow": "\\dotsb",
  "\\DOTSI": "\\dotsi",
  "\\int": "\\dotsi", "\\oint": "\\dotsi", "\\iint": "\\dotsi",
  "\\iiint": "\\dotsi", "\\iiiint": "\\dotsi", "\\idotsint": "\\dotsi",
  "\\DOTSX": "\\dotsx",
};

const dotsVirtualExpansion: Record<string, string> = {
  __proto__: null!,
  "\\not": "\\html@mathml",
  "\\neq": "\\html@mathml",
  "\\ne": "\\html@mathml",
  "\\notin": "\\html@mathml",
  "\\notni": "\\html@mathml",
  "\\ordinarycolon": ":",
  "\\vcentcolon": "\\mathrel",
  "\\iff": "\\DOTSB",
  "\\implies": "\\DOTSB",
  "\\impliedby": "\\DOTSB",
  "\\argmax": "\\DOTSB",
  "\\argmin": "\\DOTSB",
  "\\injlim": "\\DOTSB",
  "\\projlim": "\\DOTSB",
  "\\varlimsup": "\\DOTSB",
  "\\varliminf": "\\DOTSB",
  "\\varinjlim": "\\DOTSB",
  "\\varprojlim": "\\DOTSB",
  "\\plim": "\\DOTSB",
  "\\liminf": "\\DOTSB",
  "\\limsup": "\\DOTSB",
  "\\notag": "\\html@mathml",
  "\\minuso": "\\mathbin",
};

const spaceAfterDots = lazySet(() => [
  ")", "]", "\\rbrack", "\\}", "\\rbrace", "\\rangle", "\\rceil", "\\rfloor",
  "\\rgroup", "\\rmoustache", "\\right", "\\bigr", "\\biggr", "\\Bigr", "\\Biggr",
  "$", ";", ".", ",",
]);

const dotsbCommandTokens = lazySet(() => [
  "*", "+", "-", ":", "<", "=", ">", "\\@gvertneqq",
  "\\@lvertneqq", "\\@ngeqq", "\\@ngeqslant", "\\@nleqq", "\\@nleqslant", "\\@not", "\\@nshortmid", "\\@nshortparallel",
  "\\@nsubseteqq", "\\@nsupseteqq", "\\@varsubsetneq", "\\@varsubsetneqq", "\\@varsupsetneq", "\\@varsupsetneqq", "\\And", "\\Bumpeq",
  "\\Cap", "\\Cup", "\\Doteq", "\\Downarrow", "\\Join", "\\Leftarrow", "\\Leftrightarrow", "\\Lleftarrow",
  "\\Longleftarrow", "\\Longleftrightarrow", "\\Longrightarrow", "\\Lsh", "\\Rightarrow", "\\Rrightarrow", "\\Rsh", "\\Subset",
  "\\Supset", "\\Uparrow", "\\Updownarrow", "\\Vdash", "\\Vvdash", "\\amalg", "\\approx", "\\approxeq",
  "\\ast", "\\asymp", "\\backepsilon", "\\backsim", "\\backsimeq", "\\barwedge", "\\because", "\\between",
  "\\bigcirc", "\\bigtriangledown", "\\bigtriangleup", "\\blacktriangleleft", "\\blacktriangleright", "\\bowtie", "\\boxdot", "\\boxminus",
  "\\boxplus", "\\boxtimes", "\\bullet", "\\bumpeq", "\\cap", "\\cdot", "\\centerdot", "\\circ",
  "\\circeq", "\\circlearrowleft", "\\circlearrowright", "\\circledast", "\\circledcirc", "\\circleddash", "\\cong", "\\cup",
  "\\curlyeqprec", "\\curlyeqsucc", "\\curlyvee", "\\curlywedge", "\\curvearrowleft", "\\curvearrowright", "\\dagger", "\\dashleftarrow",
  "\\dashrightarrow", "\\dashv", "\\ddagger", "\\diamond", "\\div", "\\divideontimes", "\\doteq", "\\doteqdot",
  "\\dotplus", "\\doublebarwedge", "\\doublecap", "\\doublecup", "\\downarrow", "\\downdownarrows", "\\downharpoonleft", "\\downharpoonright",
  "\\eqcirc", "\\eqsim", "\\eqslantgtr", "\\eqslantless", "\\equiv", "\\fallingdotseq", "\\frown", "\\ge",
  "\\geq", "\\geqq", "\\geqslant", "\\gets", "\\gg", "\\ggg", "\\gggtr", "\\gnapprox",
  "\\gneq", "\\gneqq", "\\gnsim", "\\gt", "\\gtrapprox", "\\gtrdot", "\\gtreqless", "\\gtreqqless",
  "\\gtrless", "\\gtrsim", "\\hookleftarrow", "\\hookrightarrow", "\\imageof", "\\in", "\\intercal", "\\land",
  "\\le", "\\leadsto", "\\leftarrow", "\\leftarrowtail", "\\leftharpoondown", "\\leftharpoonup", "\\leftleftarrows", "\\leftrightarrow",
  "\\leftrightarrows", "\\leftrightharpoons", "\\leftrightsquigarrow", "\\leftthreetimes", "\\leq", "\\leqq", "\\leqslant", "\\lessapprox",
  "\\lessdot", "\\lesseqgtr", "\\lesseqqgtr", "\\lessgtr", "\\lesssim", "\\lhd", "\\ll", "\\lll",
  "\\llless", "\\lnapprox", "\\lneq", "\\lneqq", "\\lnsim", "\\longleftarrow", "\\longleftrightarrow", "\\longmapsto",
  "\\longrightarrow", "\\looparrowleft", "\\looparrowright", "\\lor", "\\lt", "\\ltimes", "\\mapsto", "\\mid",
  "\\models", "\\mp", "\\multimap", "\\nLeftarrow", "\\nLeftrightarrow", "\\nRightarrow", "\\nVDash", "\\nVdash",
  "\\ncong", "\\nearrow", "\\ngeq", "\\ngtr", "\\ni", "\\nleftarrow", "\\nleftrightarrow", "\\nleq",
  "\\nless", "\\nmid", "\\nparallel", "\\nprec", "\\npreceq", "\\nrightarrow", "\\nsim", "\\nsubseteq",
  "\\nsucc", "\\nsucceq", "\\nsupseteq", "\\ntriangleleft", "\\ntrianglelefteq", "\\ntriangleright", "\\ntrianglerighteq", "\\nvDash",
  "\\nvdash", "\\nwarrow", "\\odot", "\\ominus", "\\oplus", "\\origof", "\\oslash", "\\otimes",
  "\\owns", "\\parallel", "\\perp", "\\pitchfork", "\\pm", "\\prec", "\\precapprox", "\\preccurlyeq",
  "\\preceq", "\\precnapprox", "\\precneqq", "\\precnsim", "\\precsim", "\\propto", "\\restriction", "\\rhd",
  "\\rightarrow", "\\rightarrowtail", "\\rightharpoondown", "\\rightharpoonup", "\\rightleftarrows", "\\rightleftharpoons", "\\rightrightarrows", "\\rightsquigarrow",
  "\\rightthreetimes", "\\risingdotseq", "\\rtimes", "\\searrow", "\\setminus", "\\shortmid", "\\shortparallel", "\\sim",
  "\\simeq", "\\smallfrown", "\\smallsetminus", "\\smallsmile", "\\smile", "\\sqcap", "\\sqcup", "\\sqsubset",
  "\\sqsubseteq", "\\sqsupset", "\\sqsupseteq", "\\star", "\\subset", "\\subseteq", "\\subseteqq", "\\subsetneq",
  "\\subsetneqq", "\\succ", "\\succapprox", "\\succcurlyeq", "\\succeq", "\\succnapprox", "\\succneqq", "\\succnsim",
  "\\succsim", "\\supset", "\\supseteq", "\\supseteqq", "\\supsetneq", "\\supsetneqq", "\\swarrow", "\\therefore",
  "\\thickapprox", "\\thicksim", "\\times", "\\to", "\\triangleleft", "\\trianglelefteq", "\\triangleq", "\\triangleright",
  "\\trianglerighteq", "\\twoheadleftarrow", "\\twoheadrightarrow", "\\unlhd", "\\unrhd", "\\uparrow", "\\updownarrow", "\\upharpoonleft",
  "\\upharpoonright", "\\uplus", "\\upuparrows", "\\vDash", "\\varpropto", "\\vartriangle", "\\vartriangleleft", "\\vartriangleright",
  "\\vdash", "\\vee", "\\veebar", "\\wedge", "\\wr",
]);

const dotsbUnicodeTokens = lazySet(() => [
  "≡", "≺", "≻", "∼", "⪯", "⪰", "≃", "∣", "≪", "≫", "≍", "⋈", "⌣", "⊑", "⊒", "≐",
  "⌢", "∋", "∝", "⊢", "⊣", "∓", "⊖", "⊎", "⊓", "⊔", "◯", "∙", "≀", "⟵", "⇐", "⟸",
  "⟶", "⇒", "⟹", "↔", "⟷", "⇔", "⟺", "↦", "⟼", "↗", "↩", "↪", "↘", "↼", "⇀", "↙",
  "↽", "⇁", "↖", "⇌", "≮", "⪇", "≨", "⋦", "⪉", "⊀", "⋠", "⋨", "⪹", "≁", "∤", "⊬",
  "⊭", "⋬", "⊊", "⫋", "≯", "⪈", "≩", "⋧", "⪊", "⊁", "⋡", "⋩", "⪺", "≆", "∦", "⊯",
  "⋭", "⊋", "⫌", "⊮", "⪵", "⪶", "↚", "↛", "⇍", "⇏", "↮", "⇎", "≦", "⩽", "⪕", "≲",
  "⪅", "≊", "⋘", "≶", "⋚", "⪋", "≓", "≒", "∽", "⋍", "⫅", "⋐", "⊏", "≼", "⋞", "≾",
  "⪷", "⊨", "⊪", "≏", "≎", "≧", "⩾", "⪖", "≳", "⪆", "⋙", "≷", "⋛", "⪌", "≖", "≗",
  "≜", "⫆", "⋑", "⊐", "≽", "⋟", "≿", "⪸", "⊩", "≬", "⋔", "∴", "∵", "≂", "≑", "∔",
  "⋒", "⋓", "⩞", "⊟", "⊞", "⋇", "⋉", "⋊", "⋋", "⋌", "⋏", "⋎", "⊝", "⊛", "⊺", "⊠",
  "⇢", "⇠", "⇇", "⇆", "⇚", "↞", "↢", "↫", "⇋", "↶", "↺", "↰", "⇈", "↿", "⇃", "⊶",
  "⊷", "⊸", "↭", "⇉", "⇄", "↠", "↣", "↬", "↷", "↻", "↱", "⇊", "↾", "⇂", "⇝", "⇛",
  "∗", "−", "⋅", "∘", "÷", "±", "×", "∩", "∪", "∖", "∧", "∨", "≈", "≅", "≥", "∈",
  "⊂", "⊃", "⊆", "⊇", "⊈", "⊉", "←", "≤", "→", "≱", "≰", "⊼", "⊻", "⊙", "⊕", "⊗",
  "⊘", "⊚", "⊡", "↑", "⇑", "↓", "⇓", "↕", "⇕",
]);

const textArgumentTargets: Record<string, number | undefined> = {
  __proto__: null!,
  text: 1, textrm: 1, textnormal: 1, textsf: 1, texttt: 1, textbf: 1, textmd: 1,
  textit: 1, textup: 1, emph: 1, hbox: 1, fbox: 1, angl: 1, reflectbox: 1,
  colorbox: 2, fcolorbox: 3, raisebox: 2, tag: 1, "tag@literal": 1, "tag@paren": 1,
};

const hphantomMacro = lazyMacros({ "\\hphantom": "\\smash{\\phantom{#1}}" });
// KaTeX retokenizes these spacing macros inside size strings; ordinary math keeps direct markup.
const sizeSpacingMacros = lazyMacros({
  "\\,": "\\tmspace+{3mu}{.1667em}",
  "\\enspace": "\\kern.5em ",
  "\\enskip": "\\hskip.5em\\relax",
  "\\negmedspace": "\\tmspace-{4mu}{.2222em}",
  "\\negthickspace": "\\tmspace-{5mu}{.277em}",
});
type ExpansionArity = 0 | 1 | 2 | 3 | 6;
type ControlRules = {
  // Whether the control only copies itself to the output.
  inert: boolean;
  // Whether the control is a built-in macro. `builtinMacro` compiles it.
  expands: boolean;
  special: boolean;
  action: ExpansionArity | undefined;
  // Whether the arguments need only the default marks.
  inPlace: boolean;
  textTarget: number | undefined;
  mathClass: boolean;
  arrow: boolean;
  direct: DirectRoute;
};
const enum DirectRoute { None, Text, Call, Dots }
const UNKNOWN_CONTROL_RULES: ControlRules = {
  inert: false, expands: false, special: false, action: undefined, inPlace: false,
  textTarget: undefined, mathClass: false, arrow: false, direct: DirectRoute.None,
};
const controlRules = new Map<string, ControlRules>();
const unknownControls = new Set<string>();
const MAX_REMEMBERED_NAMES = 1024;

// Names from user input. The limits keep a long session from accumulating them.
function rememberName(names: Set<string>, name: string): void {
  if (name.length > 40) return;
  if (names.size === MAX_REMEMBERED_NAMES) names.clear();
  names.add(name);
}
const activeControls = lazySet(() => [
  "\\hphantom", "\\hspace", "\\expandafter", "\\noexpand", "\\show", "\\nonumber", "\\notag",
  "\\left", "\\right", "\\begin", "\\end", "\\begingroup", "\\endgroup", "\\\\", "\\cr", "\\(", "\\)", "\\ ",
  "\\@dotsord", "\\@dotsispacing", "\\verb",
  "\\htmlClass", "\\htmlId", "\\htmlStyle", "\\htmlData", "\\includegraphics",
]);

// Unknown names are kept apart, so user input cannot grow the cache without bound.
function rulesFor(control: string): ControlRules {
  const cached = controlRules.get(control);
  if (cached !== undefined) return cached;
  if (unknownControls.has(control)) return UNKNOWN_CONTROL_RULES;
  const name = control.slice(1);
  const expands = control !== "\\relax" && builtinMacros.has(control);
  const special = specialMacroNames.has(control);
  const action = expansionArity(control);
  const textTarget = textArgumentTargets[name];
  const known = commandAtom(name) !== undefined || commandKind(name) !== undefined;
  if (!known && !expands && !special && action === undefined && textTarget === undefined) {
    rememberName(unknownControls, control);
    return UNKNOWN_CONTROL_RULES;
  }
  const inert = known && !activeControls.has(control) && !expands && !special &&
    action === undefined && textTarget === undefined;
  const mathClass = mathClassNames[name] !== undefined;
  const arrow = extensibleArrows[name] !== undefined;
  const inPlace = action !== undefined && action > 0 && !arrow && !mathClass && !delayedArgumentNames.has(name);
  const direct = directCallNames.has(control) ? DirectRoute.Call : directDots.has(control) ? DirectRoute.Dots :
    expands ? DirectRoute.Text : DirectRoute.None;
  const rules: ControlRules = { inert, expands, special, action, inPlace, textTarget, mathClass, arrow, direct };
  controlRules.set(control, rules);
  return rules;
}

function compileBuiltinMacro(bodyText: string): Macro {
  const tokens = macroTokens(bodyText).reverse();
  const body: (MacroToken | number)[] = [];
  const paramIndices: number[] = [];
  let parameterCount = 0;
  let bodyWork = 0;
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i]!;
    if (token.text === "#") {
      const next = tokens[++i];
      if (next?.text === "#") {
        body.push(new MacroToken("#", 0, undefined, TokenFlag.Literal));
        bodyWork++;
      } else if (next !== undefined && next.text.length === 1 &&
        next.text.charCodeAt(0) >= 49 && next.text.charCodeAt(0) <= 57) {
        const digit = next.text.charCodeAt(0) - 48;
        if (digit > 9) throw new Error("Invalid built-in macro parameter");
        body.push(digit - 1);
        paramIndices.push(digit - 1);
        if (digit > parameterCount) parameterCount = digit;
        bodyWork++;
      } else {
        throw new Error("Invalid built-in macro parameter");
      }
    } else {
      const compiled: MacroToken = new MacroToken(token.text, 0);
      if (token.text === "\\@dotsord" || token.text === "\\@dotsispacing") compiled.internal = true;
      body.push(compiled);
      bodyWork += token.text.length;
    }
  }
  const delimiters = Array.from({ length: parameterCount }, () => EMPTY_STRINGS);
  return {
    prefix: EMPTY_STRINGS as string[],
    delimiters,
    firstDefault: undefined,
    firstDefaultWork: 0,
    body,
    bodyWork,
    paramIndices: paramIndices.length ? paramIndices : EMPTY_NUMBERS,
    builtin: true,
  };
}

type LazyMacros = { has(control: string): boolean; get(control: string): Macro | undefined };

// Compiles each body when it is first expanded.
function lazyMacros(sources: Record<string, string | undefined>, prefix = ""): LazyMacros {
  const compiled = new Map<string, Macro>();
  const source = (control: string): string | undefined =>
    control.startsWith(prefix) && Object.hasOwn(sources, control.slice(prefix.length))
      ? sources[control.slice(prefix.length)] : undefined;
  return {
    has: (control) => source(control) !== undefined,
    get(control) {
      let macro = compiled.get(control);
      if (macro === undefined) {
        const body = source(control);
        if (body !== undefined) compiled.set(control, macro = compileBuiltinMacro(body));
      }
      return macro;
    },
  };
}
const builtinMacros = lazyMacros(builtinMacroSources, "\\");

function builtinMacro(control: string): Macro | undefined {
  if (control.charCodeAt(0) !== Code.Backslash) return undefined;
  return rulesFor(control).expands || control === "\\relax" ? builtinMacros.get(control) : undefined;
}

const fixedArities: Record<string, ExpansionArity | undefined> = {
  __proto__: null!,
  frac: 2, dfrac: 2, tfrac: 2, cfrac: 2, genfrac: 6, binom: 2, dbinom: 2, tbinom: 2,
  phantom: 1, hphantom: 1, vphantom: 1, smash: 1, sqrt: 1, substack: 1, mathrm: 1, text: 1,
  operatorname: 1, "operatorname@": 1, operatornamewithlimits: 1, underline: 1,
  mathop: 1, pmb: 1, vcenter: 1, raisebox: 2, reflectbox: 1, mathreflectbox: 1,
  mathllap: 1, mathrlap: 1, mathclap: 1, "@binrel": 2, "html@mathml": 2,
  textcolor: 2, color: 1, colorbox: 2, fcolorbox: 3, boxed: 1, overset: 2, underset: 2, stackrel: 2,
  href: 2, url: 1,
};
const delayedArgumentNames = lazySet(() => [
  "boxed", "substack", "mathop", "sqrt", "smash", "hphantom", "raisebox", "genfrac",
  "url", "href", "operatorname", "operatorname@", "operatornamewithlimits",
]);

function isHorizontalMark(name: string): boolean {
  return Object.hasOwn(horizontalMarks, name);
}

// How many arguments a control protects from expansion. Definitions read their own.
function expansionArity(control: string): ExpansionArity | undefined {
  if (control.charCodeAt(0) !== Code.Backslash) return undefined;
  const name = control.slice(1);
  if (definitionNames.has(name)) return 0;
  return fixedArities[name] ?? (mathFonts[name] !== undefined || textFonts[name] !== undefined ||
    mathClassNames[name] !== undefined || encloseNotations[name] !== undefined ||
    textBoxes[name] !== undefined || isHorizontalMark(name) || extensibleArrows[name] !== undefined ||
    fieldAccents[name] !== undefined || accents[name] !== undefined || mathTextAccents[name] !== undefined
    ? 1 : undefined);
}

const reservedNames = lazySet(() => [
  "bmod", "not", "begingroup", "endgroup", "left", "right", "begin", "end", "cr",
  "limits", "nolimits", "displaylimits", "mathchoice", "hline", "hdashline", "cline", "multicolumn",
  "middle", "kern", "mkern", "hskip", "mskip", "hspace", "rule", "verb",
  "tag", "tag@literal", "tag@paren", "notag", "nonumber", "href", "url", "htmlClass", "htmlId", "htmlStyle",
  "htmlData", "includegraphics",
]);

function isReservedName(name: string): boolean {
  return reservedNames.has(name) || infixFractions.has(name) || fontDeclarations[name] !== undefined ||
    mathStyles[name] !== undefined || mathSizes[name] !== undefined || delimiterSizes[name] !== undefined ||
    (expansionArity("\\" + name) !== undefined && accents[name] === undefined && mathTextAccents[name] === undefined);
}

const definedTextNames = lazySet(() => [
  "enskip", "negmedspace", "negthickspace", "expandafter",
  "@char", "i", "j", "ss", "ae", "oe", "o", "AE", "OE", "O",
  "textbackslash", "textasciicircum", "textasciitilde", "textdegree",
  "textsterling", "textdollar", "textendash", "textemdash",
  "textquoteleft", "textquoteright", "textquotedblleft", "textquotedblright",
  "textless", "textgreater", "textbar", "textbardbl", "textellipsis",
  "textdagger", "textdaggerdbl", "textunderscore", "textbraceleft", "textbraceright",
]);

function isBuiltinDefined(control: string): boolean {
  const name = control.slice(1);
  return isReservedName(name) || definedTextNames.has(name) || commandAtom(name) !== undefined ||
    builtinMacro(control) !== undefined || specialMacroNames.has(control) ||
    accents[name] !== undefined || mathTextAccents[name] !== undefined;
}

const primitiveNames = lazySet(() => [
  "begin", "end", "begingroup", "endgroup", "left", "right", "middle",
  "limits", "nolimits", "displaylimits",
  "hbox", "kern", "mkern", "hskip", "mskip", "mathchoice", "mathop",
]);

function isPrimitiveName(name: string): boolean {
  return primitiveNames.has(name) || definitionNames.has(name) || delimiterSizes[name] !== undefined ||
    mathClassNames[name] !== undefined || mathStyles[name] !== undefined || fontDeclarations[name] !== undefined;
}

const fixedCommandKinds: Record<string, CommandKind | undefined> = {
  __proto__: null!,
  frac: CommandKind.PlainFraction,
  dfrac: CommandKind.Fraction,
  tfrac: CommandKind.Fraction,
  cfrac: CommandKind.Fraction,
  genfrac: CommandKind.Fraction,
  binom: CommandKind.Fraction,
  dbinom: CommandKind.Fraction,
  tbinom: CommandKind.Fraction,
  sqrt: CommandKind.Sqrt,
  left: CommandKind.Left,
  right: CommandKind.Right,
  begin: CommandKind.Begin,
  limits: CommandKind.Limits,
  nolimits: CommandKind.Limits,
  displaylimits: CommandKind.Limits,
  phantom: CommandKind.Phantom,
  hphantom: CommandKind.Phantom,
  vphantom: CommandKind.Phantom,
  smash: CommandKind.Phantom,
  substack: CommandKind.Substack,
  mathchoice: CommandKind.MathChoice,
  operatorname: CommandKind.OperatorName,
  "operatorname@": CommandKind.OperatorName,
  operatornamewithlimits: CommandKind.OperatorName,
  textcolor: CommandKind.TextColor,
  color: CommandKind.Color,
  boxed: CommandKind.Boxed,
  overset: CommandKind.Stack,
  underset: CommandKind.Stack,
  stackrel: CommandKind.Stack,
  bmod: CommandKind.Mod,
  not: CommandKind.Not,
  underline: CommandKind.Underline,
  mathop: CommandKind.MathOp,
  middle: CommandKind.Middle,
  kern: CommandKind.Kern,
  mkern: CommandKind.Kern,
  hskip: CommandKind.Kern,
  mskip: CommandKind.Kern,
  enskip: CommandKind.Spacing,
  negmedspace: CommandKind.Spacing,
  negthickspace: CommandKind.Spacing,
  "\uE002": CommandKind.BraketSpacing,
  "\uE003": CommandKind.BraketSpacing,
  rule: CommandKind.Rule,
  mathllap: CommandKind.Lap,
  mathrlap: CommandKind.Lap,
  mathclap: CommandKind.Lap,
  pmb: CommandKind.Pmb,
  vcenter: CommandKind.Vcenter,
  raisebox: CommandKind.RaiseBox,
  reflectbox: CommandKind.ReflectBox,
  mathreflectbox: CommandKind.MathReflectBox,
  verb: CommandKind.Verb,
  tag: CommandKind.Tag,
  "tag@literal": CommandKind.Tag,
  "tag@paren": CommandKind.Tag,
  notag: CommandKind.NoTag,
  nonumber: CommandKind.NoTag,
  href: CommandKind.Href,
  url: CommandKind.Url,
  htmlClass: CommandKind.Html,
  htmlId: CommandKind.Html,
  htmlStyle: CommandKind.Html,
  htmlData: CommandKind.Html,
  includegraphics: CommandKind.IncludeGraphics,
  "@char": CommandKind.Char,
  relax: CommandKind.Relax,
  "@dotsord": CommandKind.DotsOrd,
  "@dotsispacing": CommandKind.DotsISpace,
  "@binrel": CommandKind.BinRel,
  "html@mathml": CommandKind.HtmlMathml,
  begingroup: CommandKind.Expansion,
  expandafter: CommandKind.Expansion,
};

// Later checks lose to earlier ones, and any atom hides the kind of the same name.
function commandKind(name: string): CommandKind | undefined {
  if (commandAtom(name) !== undefined) return undefined;
  const fixed = fixedCommandKinds[name];
  if (fixed !== undefined) return fixed;
  if (builtinMacroSources[name] !== undefined || specialMacroNames.has("\\" + name)) return CommandKind.Macro;
  if (mathSizes[name] !== undefined) return CommandKind.Sizing;
  if (mathClassNames[name] !== undefined) return CommandKind.MathClass;
  if (definitionNames.has(name)) return CommandKind.Expansion;
  if (fieldAccents[name] !== undefined) return CommandKind.Field;
  if (mathTextAccents[name] !== undefined) return CommandKind.TextAccent;
  if (accents[name] !== undefined) return CommandKind.Accent;
  if (extensibleArrows[name] !== undefined) return CommandKind.Arrow;
  if (infixFractions.has(name)) return CommandKind.Infix;
  if (isHorizontalMark(name)) return CommandKind.HorizontalMark;
  if (delimiterSizes[name] !== undefined) return CommandKind.DelimiterSize;
  if (textBoxes[name] !== undefined) return CommandKind.TextBox;
  if (encloseNotations[name] !== undefined) return CommandKind.Enclose;
  if (textFonts[name] !== undefined) return CommandKind.TextFont;
  if (mathStyles[name] !== undefined) return CommandKind.Style;
  if (fontDeclarations[name] !== undefined) return CommandKind.FontDeclaration;
  return mathFonts[name] === undefined ? undefined : CommandKind.Font;
}

// How readPlainRun handles a command. It leaves the others to readListCore.
const enum RunCommand { None, Symbol, Operator, Single, Fence, Relax, Measured, Label }
type Command = { name: string; control: string; atom: Atom | undefined; kind: CommandKind | undefined; shape: number; single: boolean; run: RunCommand; rules: ControlRules | undefined; delimiter: string | undefined; prefix: Prefix };
// Recognizes names already seen one letter at a time, so repeated commands are neither copied nor interned.
// Letters have distinct low six bits. State 0 rejects every continuation and state 1 starts a name.
const MAX_COMMAND_STATES = 4096;
const commandStates = new Uint16Array(64 * MAX_COMMAND_STATES);
const commandWords: (Command | undefined)[] = [undefined, undefined];
const commandSymbols: (Command | undefined)[] = new Array(128).fill(undefined);

const unknownCommands = new Set<string>();
// Known commands that no longer fit into the states.
const otherCommands = new Map<string, Command>();

// What a command before a macro says about the first pass, which stops at the macro.
const enum Prefix { Other, Plain, Macro, Delimiter, Label, Break }
const prefixKinds = lazySet<CommandKind>(() => [
  CommandKind.PlainFraction, CommandKind.Fraction, CommandKind.Sqrt, CommandKind.Accent, CommandKind.Font,
  CommandKind.Mathrm,
]);
// Sources that are still searched for a macro before the first pass. Each macro found renews it.
let macroSearches = 0;
const MACRO_SEARCHES = 64;

function learnCommand(name: string): Command | undefined {
  if (unknownCommands.has(name)) return undefined;
  const other = otherCommands.get(name);
  if (other !== undefined) return other;
  const atom = commandAtom(name);
  const kind = commandKind(name);
  const command: Command = {
    name, control: "\\" + name, atom, kind, shape: atom === undefined ? 0 : markupShape(markup(atom)),
    single: kind !== undefined && singleElementKinds.has(kind), run: RunCommand.None, rules: undefined,
    delimiter: delimiters["\\" + name],
    prefix: name === "\\" ? Prefix.Break : atom !== undefined || (prefixKinds.has(kind!) && name !== "genfrac") ? Prefix.Plain :
      kind === CommandKind.Macro ? Prefix.Macro :
        kind === CommandKind.Left || kind === CommandKind.Right ? Prefix.Delimiter :
          kind === CommandKind.Text || kind === CommandKind.OperatorName ? Prefix.Label : Prefix.Other,
  };
  if (atom === undefined) {
    if (command.single) command.run = RunCommand.Single;
    else if (kind === CommandKind.Left) command.run = RunCommand.Fence;
    else if (kind === CommandKind.Relax) command.run = RunCommand.Relax;
    else if (measuredKinds.has(kind!) && name !== "hbox") command.run = RunCommand.Measured;
    else if (kind === CommandKind.OperatorName) command.run = RunCommand.Label;
  } else if (isControlWordLetter(name.charCodeAt(0))) {
    if (typeof atom !== "string") command.run = RunCommand.Operator;
    else if (command.shape === Shape.One) command.run = RunCommand.Symbol;
  }
  if (atom === undefined && kind === undefined) {
    rememberName(unknownCommands, name);
    return undefined;
  }
  if (!isControlWordLetter(name.charCodeAt(0))) return commandSymbols[name.charCodeAt(0)] = command;
  if (commandWords.length + name.length > MAX_COMMAND_STATES) {
    otherCommands.set(name, command);
    return command;
  }
  let state = 1;
  for (let i = 0; i < name.length; i++) {
    const slot = state * 64 + (name.charCodeAt(i) & 63);
    if (commandStates[slot] === 0) commandStates[slot] = commandWords.push(undefined) - 1;
    state = commandStates[slot]!;
  }
  return commandWords[state] = command;
}

// Kinds whose markup is always one element that never merges with a neighbor.
const singleElementKinds = lazySet<CommandKind>(() => [
  CommandKind.PlainFraction, CommandKind.Fraction, CommandKind.Sqrt, CommandKind.Begin,
  CommandKind.Substack, CommandKind.Enclose, CommandKind.Boxed, CommandKind.TextColor,
  CommandKind.TextBox, CommandKind.Stack, CommandKind.DelimiterSize, CommandKind.HorizontalMark,
  CommandKind.Underline, CommandKind.Arrow, CommandKind.Accent, CommandKind.TextAccent,
  CommandKind.Field, CommandKind.Lap, CommandKind.Pmb, CommandKind.Vcenter,
  CommandKind.RaiseBox, CommandKind.ReflectBox, CommandKind.Kern,
]);
// Kinds that return one atom whose shape depends on their arguments.
const measuredKinds = lazySet<CommandKind>(() => [
  CommandKind.Font, CommandKind.TextFont, CommandKind.Spacing, CommandKind.Phantom,
  CommandKind.MathClass, CommandKind.MathOp, CommandKind.BinRel, CommandKind.MathChoice,
]);
const NEEDS_EXPANSION = Symbol();
const MAX_EXPANSIONS = 4096;

function macroTokens(source: string, trackUrls = true): MacroToken[] {
  const tokens: MacroToken[] = [];
  let skipSpace = false;
  const length = source.length;
  let end = 0;
  let urlArgsPending = 0;
  let urlDepth = 0;
  const trackToken = (text: string): void => {
    if (!trackUrls) return;
    if (urlDepth > 0) {
      if (text === "{") urlDepth++;
      else if (text === "}") urlDepth--;
      return;
    }
    if (text === "{" && urlArgsPending > 0) {
      urlDepth = 1;
      urlArgsPending = 0;
      return;
    }
    if (text === "\\url" || text === "\\href") {
      urlArgsPending = 1;
      return;
    }
    if (text !== " ") urlArgsPending = 0;
  };
  while (end < length) {
    const position = end;
    const code = source.charCodeAt(position);
    if (code === Code.Percent && (!trackUrls || (urlDepth === 0 && urlArgsPending === 0))) {
      end++;
      let newline = false;
      while (end < length) {
        if (source.charCodeAt(end) === Code.LineFeed) {
          end++;
          newline = true;
          break;
        }
        end++;
      }
      const tailStart = end;
      while (end < length && (source.charCodeAt(end) === Code.Space || source.charCodeAt(end) === Code.Tab)) end++;
      const commentToken = new MacroToken("", position, undefined, 0, undefined, {
        comment: source.slice(position, end), commentPosition: position,
      });
      if (newline && end > tailStart) {
        commentToken.commentWhitespace = source.slice(tailStart, end);
        commentToken.commentWhitespacePosition = tailStart;
      }
      tokens.push(commentToken);
      skipSpace = false;
      continue;
    }
    if (code === Code.Percent) {
      // Keep the literal URL token while recording the comment line range for pre-scanned arguments.
      const token: MacroToken = new MacroToken("%", position);
      let lineEnd = position + 1;
      while (lineEnd < length && source.charCodeAt(lineEnd) !== Code.LineFeed) lineEnd++;
      if (lineEnd < length) {
        lineEnd++;
        token.urlCommentNewline = true;
        let tailEnd = lineEnd;
        while (tailEnd < length && (source.charCodeAt(tailEnd) === Code.Space || source.charCodeAt(tailEnd) === Code.Tab)) {
          tailEnd++;
        }
        token.urlCommentEnd = tailEnd;
        if (tailEnd > lineEnd) {
          token.commentWhitespace = source.slice(lineEnd, tailEnd);
          token.commentWhitespacePosition = lineEnd;
        }
      } else {
        token.urlCommentEnd = length;
      }
      skipSpace = false;
      tokens.push(token);
      trackToken("%");
      end++;
      continue;
    }
    if (code === Code.Space || code === Code.Tab || code === Code.LineFeed || code === Code.CarriageReturn) {
      do {
        end++;
      } while (
        source.charCodeAt(end) === Code.Space || source.charCodeAt(end) === Code.Tab ||
        source.charCodeAt(end) === Code.LineFeed || source.charCodeAt(end) === Code.CarriageReturn
      );
      if (!skipSpace) {
        const token: MacroToken = new MacroToken(" ", position, end);
        if (trackUrls && urlDepth > 0) token.rawWhitespace = source.slice(position, end);
        tokens.push(token);
      }
      continue;
    }
    const control = code === Code.Backslash;
    if (!control && (code < 0xd800 || code > 0xdbff)) {
      skipSpace = false;
      const character = source[position]!;
      tokens.push(new MacroToken(character, position));
      if (urlDepth > 0 || urlArgsPending > 0) trackToken(character);
      end++;
      continue;
    }
    if (control) {
      if (source.startsWith("\\verb", position) && !isLetter(source.charCodeAt(position + 5))) {
        let delimiterAt = position + 5;
        let starred = false;
        if (source.charCodeAt(delimiterAt) === Code.Star) {
          starred = true;
          delimiterAt++;
        }
        const delimiterCode = source.charCodeAt(delimiterAt);
        if (delimiterCode === delimiterCode &&
          (starred || (!isLetter(delimiterCode) && delimiterCode !== Code.Star))) {
          const delimiter = String.fromCodePoint(source.codePointAt(delimiterAt)!);
          let close = -1;
          for (let i = delimiterAt + delimiter.length; i < length; i++) {
            const c = source.charCodeAt(i);
            if (c === Code.LineFeed || c === Code.CarriageReturn) break;
            if (source.startsWith(delimiter, i)) {
              close = i;
              break;
            }
          }
          if (close >= 0) {
            end = close + delimiter.length;
            const verbText = source.slice(position, end);
            tokens.push(new MacroToken(verbText, position));
            trackToken(verbText);
            skipSpace = false;
            continue;
          }
        }
      }
      end++;
      if (end === length) throw new Failure("Expected a control sequence", position);
    }
    const next = source.charCodeAt(end);
    skipSpace = control && isControlWordLetter(next);
    if (skipSpace) {
      let state = 1;
      let letter = next;
      do {
        state = commandStates[state * 64 + (letter & 63)]!;
        letter = source.charCodeAt(++end);
      } while (isControlWordLetter(letter));
      const known = commandWords[state];
      if (known !== undefined) {
        tokens.push(new MacroToken(known.control, position));
        if (trackUrls) trackToken(known.control);
        continue;
      }
    } else if (control && next === Code.CarriageReturn &&
      source.charCodeAt(end + 1) === Code.LineFeed) {
      end += 2;
    } else {
      const low = source.charCodeAt(end + 1);
      end += next >= 0xd800 && next <= 0xdbff && low >= 0xdc00 && low <= 0xdfff ? 2 : 1;
    }
    const tokenText = source.slice(position, end);
    tokens.push(new MacroToken(tokenText, position));
    trackToken(tokenText);
  }
  return tokens.reverse();
}

function isRawWhitespace(code: number): boolean {
  return code === Code.Space || code === Code.Tab || code === Code.LineFeed || code === Code.CarriageReturn;
}

function rawMacroTokens(source: string, basePosition = 0, limit?: number): MacroToken[] {
  const tokens: MacroToken[] = [];
  const length = source.length;
  let end = 0;
  while (end < length && (limit === undefined || tokens.length < limit)) {
    const position = end;
    const code = source.charCodeAt(position);
    if (isRawWhitespace(code)) {
      do {
        end++;
      } while (end < length && isRawWhitespace(source.charCodeAt(end)));
      tokens.push(new MacroToken(" ", basePosition + position, basePosition + end));
      continue;
    }
    if (code === Code.Backslash) {
      if (source.startsWith("\\verb", position) && !isLetter(source.charCodeAt(position + 5))) {
        let delimiterAt = position + 5;
        let starred = false;
        if (source.charCodeAt(delimiterAt) === Code.Star) {
          starred = true;
          delimiterAt++;
        }
        const delimiterCode = source.charCodeAt(delimiterAt);
        if (delimiterCode === delimiterCode &&
          (starred || (!isLetter(delimiterCode) && delimiterCode !== Code.Star))) {
          const delimiter = String.fromCodePoint(source.codePointAt(delimiterAt)!);
          let close = -1;
          for (let i = delimiterAt + delimiter.length; i < length; i++) {
            const c = source.charCodeAt(i);
            if (c === Code.LineFeed || c === Code.CarriageReturn) break;
            if (source.startsWith(delimiter, i)) {
              close = i;
              break;
            }
          }
          if (close >= 0) {
            end = close + delimiter.length;
            tokens.push(new MacroToken(source.slice(position, end), basePosition + position, basePosition + end));
            continue;
          }
        }
      }
      const nextStart = position + 1;
      if (nextStart >= length) throw new Failure("Expected a control sequence", basePosition + position);
      const next = source.charCodeAt(nextStart);
      if (isRawWhitespace(next)) {
        end = nextStart;
        let sawNewline = false;
        while (end < length) {
          const c = source.charCodeAt(end);
          if (c === Code.LineFeed) {
            if (sawNewline) break;
            sawNewline = true;
            end++;
          } else if (c === Code.Space || c === Code.Tab || c === Code.CarriageReturn) {
            end++;
          } else {
            break;
          }
        }
        tokens.push(new MacroToken("\\ ", basePosition + position, basePosition + end));
        continue;
      }
      if (isControlWordLetter(next)) {
        end = nextStart + 1;
        while (end < length && isControlWordLetter(source.charCodeAt(end))) end++;
        const wordEnd = end;
        while (end < length && isRawWhitespace(source.charCodeAt(end))) end++;
        tokens.push(new MacroToken(source.slice(position, wordEnd), basePosition + position, basePosition + end));
        continue;
      }
      const point = source.codePointAt(nextStart)!;
      end = nextStart + (point > 0xffff ? 2 : 1);
      tokens.push(new MacroToken(source.slice(position, end), basePosition + position, basePosition + end));
      continue;
    }
    const point = source.codePointAt(position)!;
    end = position + (point > 0xffff ? 2 : 1);
    while (end < length) {
      const mark = source.charCodeAt(end);
      if (mark < 0x0300 || mark > 0x036f) break;
      end++;
    }
    tokens.push(new MacroToken(source.slice(position, end), basePosition + position, basePosition + end));
  }
  return tokens;
}

// Braces keep an identity per expansion because scopes compare and mark them. Other tokens are immutable.
function expandedToken(token: MacroToken): MacroToken {
  return token.fromExpansion && token.text !== "{" && token.text !== "}"
    ? token : token.copy(TokenFlag.FromExpansion);
}

function tokensWork(tokens: readonly MacroToken[]): number {
  let work = 0;
  for (let i = 0; i < tokens.length; i++) work += tokens[i]!.text.length;
  return work;
}

// Maps expanded offsets to source offsets. Consecutive characters usually share one difference.
class PositionMap {
  private readonly starts: number[] = [];
  private readonly shifts: number[] = [];
  private lastShift = NaN;

  add(start: number, position: number): void {
    const shift = position - start;
    if (shift === this.lastShift) return;
    this.lastShift = shift;
    this.starts.push(start);
    this.shifts.push(shift);
  }

  // The part of the map that describes the text from `start` to `end`.
  part(start: number, end: number): PositionMap {
    const result = new PositionMap();
    if (start < end) result.add(0, this.at(start));
    for (let i = 0; i < this.starts.length && this.starts[i]! < end; i++) {
      if (this.starts[i]! > start) result.add(this.starts[i]! - start, this.starts[i]! + this.shifts[i]!);
    }
    return result;
  }

  append(positions: PositionMap, start: number, position: number): void {
    const { starts, shifts } = positions;
    for (let i = 0; i < starts.length; i++) {
      const offset = starts[i]!;
      this.add(start + offset, position + offset + shifts[i]!);
    }
  }

  at(offset: number): number {
    const { starts } = this;
    let low = 0;
    let high = starts.length;
    while (high - low > 1) {
      const middle = (low + high) >> 1;
      if (starts[middle]! <= offset) low = middle;
      else high = middle;
    }
    return offset + this.shifts[low]!;
  }
}

class MacroScope {
  end = "";
  names: Map<string, Macro> | undefined = undefined;
  mode: "math" | "text" = "math";
  inlineMath = false;
  boundary = false;
  argumentSentinel = false;
  closeToken: MacroToken | undefined = undefined;
  rejectNoexpandBoundary = false;
  url = false;
  urlStrip = false;
  merge = false;
  spilled = false;
  textArg = false;
  hadAssignment = false;
  outputStart = 0;
  pendingTextArg: { target: number; seen: number; allowStar: boolean } | undefined = undefined;
}

class MacroExpander {
  private readonly pending: MacroToken[];
  private readonly scopes: MacroScope[] = [new MacroScope()];
  private scopeDepth = 0;
  private singleName = "";
  private singleMacro: Macro | undefined = undefined;
  private rootNames: Map<string, Macro> | undefined = undefined;
  private localScopeCount = 0;
  private remaining = 8 * MAX_SOURCE_LENGTH;
  private expansions = 0;
  private hasMacros = false;
  // Shortcuts assume that built-in controls keep their meaning.
  private expandsDirectly = true;
  private readonly uncheckedNames: string[] = [];
  private hasNonControlMacros = false;
  private skipCurrentControl = false;
  // Calls never overlap. Each pushes its replacement onto the stack before the next reads arguments.
  private readonly args: MacroArgument[] = [];
  private readonly argWork: number[] = [];
  private readonly argumentGroups: number[] = [];
  private readonly sizeExpansion: boolean;
  // Only percent signs in the source create comment tokens.
  private readonly hasComments: boolean;

  constructor(private readonly source: string, rawArgument = false,
    initialMode: "math" | "text" = "math", sizeExpansion = false) {
    this.hasComments = source.includes("%");
    this.pending = rawArgument ? rawMacroTokens(source).reverse() : macroTokens(source);
    this.scopes[0]!.mode = initialMode;
    this.sizeExpansion = sizeExpansion;
  }

  private dropComments(): void {
    if (!this.hasComments) return;
    const pending = this.pending;
    while (pending.length && pending[pending.length - 1]!.comment !== undefined) pending.pop();
  }

  // KaTeX consumes URL percent lines as comments when an outer argument group was scanned first.
  private stripUrlPercentComment(): boolean {
    if (!this.hasComments) return false;
    const pending = this.pending;
    const top = pending[pending.length - 1];
    if (top === undefined || top.comment !== undefined || top.urlCommentEnd === undefined ||
      top.urlCommentNewline !== true) return false;
    pending.pop();
    const end = top.urlCommentEnd;
    let remainder: MacroToken | undefined;
    while (pending.length) {
      const next = pending[pending.length - 1]!;
      if (next.position >= end) break;
      if (next.comment === undefined && next.text === " " && next.end !== undefined && next.end > end) {
        pending.pop();
        remainder = whitespaceToken(end, next.end, this.source.slice(end, next.end));
        break;
      }
      pending.pop();
    }
    const tailStart = top.commentWhitespacePosition;
    if (top.commentWhitespace !== undefined && tailStart !== undefined) {
      if (remainder !== undefined) {
        const remainderEnd = remainder.end ?? end;
        pending.push(whitespaceToken(tailStart, remainderEnd, this.source.slice(tailStart, remainderEnd)));
      } else {
        pending.push(whitespaceToken(tailStart, tailStart + top.commentWhitespace.length, top.commentWhitespace));
      }
    } else if (remainder !== undefined) {
      pending.push(remainder);
    }
    return true;
  }

  // KaTeX scans macro arguments with normal comment rules, keeping newline-following whitespace.
  private preserveDelimitedComments(argument: MacroToken[]): void {
    if (!this.hasComments) return;
    const pending = this.pending;
    const spaces: MacroToken[] = [];
    while (pending.length) {
      const top = pending[pending.length - 1]!;
      if (top.comment === undefined) break;
      pending.pop();
      if (top.commentWhitespace !== undefined && top.commentWhitespacePosition !== undefined) {
        if (argument.length > 0) {
          const space = this.commentTailSpace(top);
          if (space !== undefined) spaces.push(space);
        }
      } else if (argument.length === 0) {
        const next = pending[pending.length - 1];
        if (next !== undefined && next.comment === undefined && next.text === " " && next.end !== undefined) {
          pending.pop();
        }
      }
    }
    for (let i = spaces.length - 1; i >= 0; i--) pending.push(spaces[i]!);
  }

  private take(): MacroToken {
    this.dropComments();
    const token = this.pending.pop();
    if (!token) throw new Failure("Incomplete macro or argument", this.source.length);
    return token;
  }

  private takeOptional(): MacroToken {
    this.dropComments();
    return this.pending.pop() ?? new MacroToken("", this.source.length);
  }

  private peek(): string | undefined {
    this.dropComments();
    const pending = this.pending;
    return pending.length ? pending[pending.length - 1]!.text : undefined;
  }

  private skipSpaces(): void {
    const pending = this.pending;
    for (;;) {
      this.dropComments();
      if (pending.length && pending[pending.length - 1]!.text === " ") pending.pop();
      else break;
    }
  }

  private currentMode(): "math" | "text" {
    const depth = this.scopeDepth;
    return this.scopes[depth]!.mode === "text" && !this.scopes[depth]!.inlineMath ? "text" : "math";
  }

  private inUrlContent(): boolean {
    return this.scopeDepth > 0 && this.scopes[this.scopeDepth]!.url === true;
  }

  private pushScope(
    end: string, position: number, mode?: "text", boundary = false, outputStart = 0, merge = false,
    argumentClose?: MacroToken, argSentinel = false, rejectNoexpandBoundary = false,
    urlArgument = false, urlCommentScan = false,
  ): void {
    const nextDepth = this.scopeDepth + 1;
    if (nextDepth > MAX_DEPTH) {
      throw new Failure("Macro scope nesting exceeds " + MAX_DEPTH, position);
    }
    const parent = this.scopes[this.scopeDepth]!;
    const scope = this.scopes[nextDepth] ??= new MacroScope();
    const text = mode === "text";
    scope.end = end;
    scope.names = undefined;
    scope.mode = text ? "text" : parent.mode;
    scope.inlineMath = !text && parent.inlineMath;
    scope.boundary = text || boundary;
    scope.argumentSentinel = argSentinel;
    scope.closeToken = argumentClose;
    scope.rejectNoexpandBoundary = rejectNoexpandBoundary;
    scope.url = urlArgument;
    scope.urlStrip = urlArgument
      ? parent.urlStrip
      : parent.urlStrip || argSentinel || text || urlCommentScan;
    scope.merge = merge;
    scope.spilled = false;
    scope.textArg = text;
    scope.hadAssignment = false;
    scope.outputStart = outputStart;
    scope.pendingTextArg = undefined;
    this.scopeDepth = nextDepth;
    if (urlArgument && parent.urlStrip) this.stripUrlComments();
  }

  private stripUrlComments(): void {
    const pending = this.pending;
    let depth = 0;
    let closeIndex = -1;
    for (let i = pending.length - 1; i >= 0; i--) {
      const token = pending[i]!;
      if (token.comment !== undefined) continue;
      if (token.text === "{") depth++;
      else if (token.text === "}") {
        if (depth === 0) {
          closeIndex = i;
          break;
        }
        depth--;
      }
    }
    if (closeIndex < 0) return;
    const forward: MacroToken[] = [];
    for (let i = pending.length - 1; i > closeIndex; i--) forward.push(pending[i]!);
    const output: MacroToken[] = [];
    let inComment = false;
    for (const token of forward) {
      if (inComment) {
        if (token.comment !== undefined) continue;
        if (token.rawWhitespace !== undefined) {
          const match = /\n/.exec(token.rawWhitespace);
          if (match === null) continue;
          inComment = false;
          const rest = token.rawWhitespace.slice(match.index + 1);
          if (rest.length > 0) {
            const space = token.copy();
            space.text = " ";
            space.rawWhitespace = rest;
            output.push(space);
          }
        }
        continue;
      }
      if (token.comment === undefined && token.text === "%") {
        inComment = true;
        continue;
      }
      output.push(token);
    }
    if (inComment) return;
    pending.length = closeIndex + 1;
    for (let i = output.length - 1; i >= 0; i--) pending.push(output[i]!);
  }

  private popScope(): void {
    const depth = this.scopeDepth;
    const scope = this.scopes[depth]!;
    const { names } = scope;
    if (names !== undefined) {
      scope.names = undefined;
      if (scope.merge) {
        const parent = depth - 1;
        if (parent >= 1) {
          const parentNames = this.scopes[parent]!.names;
          if (parentNames === undefined) {
            this.scopes[parent]!.names = names;
          } else {
            for (const [key, macro] of names) parentNames.set(key, macro);
            this.localScopeCount--;
          }
        } else {
          for (const [key, macro] of names) this.storeRoot(key, macro);
          this.localScopeCount--;
        }
      } else {
        this.localScopeCount--;
      }
    }
    this.scopeDepth = depth - 1;
  }

  private clearCurrentScope(): void {
    const depth = this.scopeDepth;
    if (depth === 0) {
      this.singleName = "";
      this.singleMacro = undefined;
      this.rootNames = undefined;
    } else if (this.scopes[depth]!.names !== undefined) {
      this.scopes[depth]!.names = undefined;
      this.localScopeCount--;
    }
  }

  private argument(slot: number): void {
    this.skipSpaces();
    const token = this.take();
    if (token.text === "}") throw new Failure("Expected a macro argument", token.position);
    if (token.text !== "{") {
      this.args[slot] = token;
      this.argWork[slot] = token.text.length;
      return;
    }
    const pending = this.pending;
    this.dropComments();
    const len = pending.length;
    if (len >= 2) {
      const closing = pending[len - 2]!;
      if (closing.comment === undefined && closing.text === "}") {
        const single = pending[len - 1]!;
        if (single.comment === undefined && single.text !== "{" && single.text !== "}") {
          this.charge(single.text.length, single.position);
          this.charge(1, closing.position);
          pending.pop();
          pending.pop();
          this.args[slot] = single;
          this.argWork[slot] = single.text.length;
          return;
        }
      }
    }
    const list = this.delimited(closeGroupDelimiter, false);
    this.args[slot] = list;
    this.argWork[slot] = tokensWork(list);
  }

  private matches(delimiter: readonly string[]): boolean {
    const pending = this.pending;
    const taken: MacroToken[] = [];
    for (let i = 0; i < delimiter.length; i++) {
      this.dropComments();
      const next = pending[pending.length - 1];
      if (!next) {
        for (let j = taken.length - 1; j >= 0; j--) pending.push(taken[j]!);
        return false;
      }
      this.charge(next.text.length, next.position);
      if (next.text !== delimiter[i]) {
        for (let j = taken.length - 1; j >= 0; j--) pending.push(taken[j]!);
        return false;
      }
      taken.push(pending.pop()!);
    }
    return true;
  }

  private delimited(
    delimiter: readonly string[], stripGroup = true, span?: { close: number },
  ): MacroToken[] {
    const argument: MacroToken[] = [];
    let depth = 0;
    let units = 0;
    const single = delimiter.length === 1 ? delimiter[0] : undefined;
    for (;;) {
      this.preserveDelimitedComments(argument);
      if (!this.inUrlContent()) this.stripUrlPercentComment();
      if (!depth && single === undefined && this.matches(delimiter)) break;
      const token = this.take();
      if (depth === 0) {
        if (single !== undefined) {
          this.charge(token.text.length, token.position);
          if (token.text === single) {
            if (single === "{" && argument.length === 0) {
              throw new Failure("Incomplete macro or argument", token.position);
            }
            if (span !== undefined) span.close = token.position;
            break;
          }
        }
        units++;
      }
      if (token.text === "{") {
        if (++depth > MAX_DEPTH) {
          throw new Failure("Macro argument nesting exceeds " + MAX_DEPTH, token.position);
        }
      } else if (token.text === "}" && --depth < 0) {
        throw new Failure("Missing macro delimiter", token.position);
      }
      argument.push(token);
    }
    return stripGroup && units === 1 && argument[0]?.text === "{" ? argument.slice(1, -1) : argument;
  }

  private option(): MacroToken[] | undefined {
    this.skipSpaces();
    if (this.peek() !== "[") return undefined;
    this.take();
    return this.delimited(closeBracketDelimiter);
  }

  // Classify defined names only when a shortcut could apply.
  private keepsBuiltins(): boolean {
    const names = this.uncheckedNames;
    while (names.length) {
      if (this.isKnownControl(names.pop()!)) {
        this.expandsDirectly = false;
        names.length = 0;
      }
    }
    return this.expandsDirectly;
  }

  private lookup(control: string): Macro | undefined {
    if (this.localScopeCount === 0) {
      if (this.rootNames !== undefined) return this.rootNames.get(control);
      return control === this.singleName ? this.singleMacro : undefined;
    }
    const { scopes } = this;
    for (let i = this.scopeDepth; i >= 1; i--) {
      const names = scopes[i]!.names;
      if (names !== undefined) {
        const macro = names.get(control);
        if (macro !== undefined) return macro;
      }
    }
    if (this.rootNames !== undefined) return this.rootNames.get(control);
    return control === this.singleName ? this.singleMacro : undefined;
  }

  private storeRoot(targetText: string, macro: Macro): void {
    if (this.rootNames !== undefined) {
      this.rootNames.set(targetText, macro);
    } else if (this.singleMacro === undefined || this.singleName === targetText) {
      this.singleName = targetText;
      this.singleMacro = macro;
    } else {
      const map = new Map<string, Macro>();
      map.set(this.singleName, this.singleMacro);
      map.set(targetText, macro);
      this.rootNames = map;
      this.singleName = "";
      this.singleMacro = undefined;
    }
  }

  private isDefinedName(name: string): boolean {
    if (this.lookup(name) !== undefined) return true;
    if (name.charCodeAt(0) === Code.Backslash) return !freshNames.has(name) && isBuiltinDefined(name);
    if (name === "^" || name === "_" || name === "$" || name === "~") return true;
    if (name.length === 1) {
      const code = name.charCodeAt(0);
      if (isLetter(code) || isDigit(code)) return true;
      if ("!@*()-=+\";:?/.,[]|".includes(name)) return true;
      if (ascii[code] !== undefined || delimiters[name] !== undefined) return true;
      if (unicodeAtom(name) !== undefined || rawMathUnicodeSymbols.has(name) ||
        rawMathUnicodeOperators.has(name) || rawUnicodeAliases[name] !== undefined ||
        rawMathUnicodeExtras[name] !== undefined) return true;
    }
    return false;
  }

  private storeMacro(targetText: string, macro: Macro, global: boolean): void {
    this.hasMacros = true;
    if (targetText.charCodeAt(0) !== Code.Backslash) this.hasNonControlMacros = true;
    else if (this.expandsDirectly) this.uncheckedNames.push(targetText);
    if (global) {
      for (let i = 1; i <= this.scopeDepth; i++) {
        const names = this.scopes[i]!.names;
        if (names !== undefined && names.delete(targetText) && names.size === 0) {
          this.scopes[i]!.names = undefined;
          this.localScopeCount--;
        }
      }
      this.storeRoot(targetText, macro);
      return;
    }
    const depth = this.scopeDepth;
    if (depth === 0) {
      this.storeRoot(targetText, macro);
      return;
    }
    let names = this.scopes[depth]!.names;
    if (names === undefined) {
      names = new Map<string, Macro>();
      this.scopes[depth]!.names = names;
      this.localScopeCount++;
    }
    names.set(targetText, macro);
  }

  private isExpandableToken(token: MacroToken): boolean {
    if (token.frozen || token.rawEnd) return false;
    if (token.text === "\\\\" || token.text === "\\," || token.text === "\\begin" ||
      token.text === "\\end" || token.text === "\\hline" || token.text === "$" ||
      token.text === "\\(" || token.text === "\\)" || token.text === "\\[" ||
      token.text === "\\]") return true;
    if (token.text.charCodeAt(0) !== Code.Backslash) {
      return this.hasNonControlMacros && this.lookup(token.text) !== undefined;
    }
    if (this.lookup(token.text) !== undefined || builtinMacro(token.text) !== undefined ||
      specialMacroNames.has(token.text)) return true;
    const name = token.text.slice(1);
    return commandKind(name) !== undefined && !isPrimitiveName(name);
  }

  private isKnownControl(control: string): boolean {
    if (control === "\\(" || control === "\\)" || control === "\\[" || control === "\\]") {
      return true;
    }
    const name = control.slice(1);
    return commandAtom(name) !== undefined || commandKind(name) !== undefined ||
      expansionArity(control) !== undefined || isReservedName(name) ||
      builtinMacro(control) !== undefined || specialMacroNames.has(control) ||
      delimiters[control] !== undefined || textControls[name] !== undefined;
  }

  private noexpand(): void {
    this.dropComments();
    if (!this.pending.length) return;
    const upcoming = this.pending[this.pending.length - 1]!;
    if (this.scopeDepth > 0 && this.scopes[this.scopeDepth]!.rejectNoexpandBoundary &&
      this.scopes[this.scopeDepth]!.closeToken === upcoming) {
      throw new Failure("Expected & or \\\\ or \\cr or \\end at end of input", upcoming.position);
    }
    const next = this.take();
    const frozen: MacroToken = next.frozen ? next : next.copy(
      this.isExpandableToken(next) ? TokenFlag.Frozen | TokenFlag.TreatAsRelax : TokenFlag.Frozen,
    );
    if (frozen !== next) {
      for (let i = 1; i <= this.scopeDepth; i++) {
        if (this.scopes[i]!.closeToken === next) this.scopes[i]!.closeToken = frozen;
      }
    }
    this.pending.push(frozen);
  }

  private expandRawTokens(tokens: MacroToken[]): string {
    const saved = this.pending.slice();
    const pending = this.pending;
    pending.length = 0;
    for (let i = tokens.length - 1; i >= 0; i--) pending.push(tokens[i]!);
    let result = "";
    try {
      while (pending.length) {
        this.dropComments();
        if (!pending.length) break;
        if (!this.expandOnce(true)) {
          const token = pending.pop()!;
          result += token.treatAsRelax ? "\\relax" : token.text;
        }
      }
    } finally {
      pending.length = 0;
      for (let i = 0; i < saved.length; i++) pending.push(saved[i]!);
    }
    return result;
  }

  resolveRawArgument(): string {
    return this.expandRawTokens(this.pending.slice().reverse());
  }

  private expandRawComment(token: MacroToken): void {
    const raw = rawMacroTokens(token.comment!, token.commentPosition ?? token.position);
    if (raw.length && raw[raw.length - 1]!.text === " ") {
      const next = this.pending[this.pending.length - 1];
      if (next !== undefined && next.comment === undefined && next.text === " ") this.pending.pop();
    }
    for (let i = raw.length - 1; i >= 0; i--) this.pending.push(raw[i]!);
  }

  private isCombiningMarkToken(token: MacroToken): boolean {
    if (token.comment !== undefined || token.text.length !== 1) return false;
    const code = token.text.charCodeAt(0);
    return code >= 0x0300 && code <= 0x036f;
  }

  private readRawTokenGroup(mode: "brace" | "bracket"): MacroToken[] | undefined {
    this.skipSpaces();
    const pending = this.pending;
    if (mode === "bracket") {
      if (!pending.length || pending[pending.length - 1]!.text !== "[") return undefined;
      pending.pop();
    } else {
      if (!pending.length) throw new Failure("Expected a braced group", this.source.length);
      const first = pending[pending.length - 1]!;
      if (first.text === "}") throw new Failure("Expected a braced group", first.position);
      if (first.text !== "{") {
        const tokens = [pending.pop()!];
        while (pending.length) {
          const top = pending[pending.length - 1]!;
          if (!this.isCombiningMarkToken(top)) break;
          tokens.push(pending.pop()!);
        }
        return tokens;
      }
      pending.pop();
    }
    const tokens: MacroToken[] = [];
    let depth = 0;
    for (;;) {
      if (!pending.length) {
        throw new Failure(mode === "bracket"
          ? "Expected ] after \\includegraphics options" : "Expected }", this.source.length);
      }
      const top = pending[pending.length - 1]!;
      if (top.comment !== undefined) {
        pending.pop();
        this.expandRawComment(top);
        continue;
      }
      const token = pending.pop()!;
      if (mode === "bracket") {
        if (token.text === "]") {
          if (depth === 0) break;
          tokens.push(token);
        } else if (token.text === "{") {
          depth++;
          tokens.push(token);
        } else if (token.text === "}") {
          if (depth > 0) depth--;
          tokens.push(token);
        } else {
          tokens.push(token);
        }
      } else if (token.text === "{") {
        depth++;
        tokens.push(token);
      } else if (token.text === "}") {
        if (depth === 0) break;
        depth--;
        tokens.push(token);
      } else {
        tokens.push(token);
      }
    }
    return tokens;
  }

  private expandSharedRawGroup(tokens: readonly MacroToken[]): string {
    const pending = this.pending;
    const position = tokens[0]?.position ?? this.source.length;
    pending.push(new MacroToken("", position, undefined, TokenFlag.RawEnd));
    for (let i = tokens.length - 1; i >= 0; i--) pending.push(tokens[i]!.copy());
    let result = "";
    let depth = 0;
    for (;;) {
      this.dropComments();
      if (!pending.length) break;
      if (this.expandOnce(true)) continue;
      const token = pending.pop()!;
      if (token.rawEnd) break;
      if (token.text === "}") {
        if (depth > 0) {
          depth--;
          result += "}";
        } else if (this.scopeDepth > 0) {
          this.scopes[this.scopeDepth]!.spilled = true;
          break;
        } else {
          result += "}";
        }
      } else if (token.text === "{") {
        depth++;
        result += "{";
      } else {
        result += token.treatAsRelax ? "\\relax" : token.text;
      }
    }
    return result;
  }

  private readExpandedRawArgument(): string {
    return this.expandSharedRawGroup(this.readRawTokenGroup("brace")!);
  }

  private readExpandedRawBracket(): string | undefined {
    const tokens = this.readRawTokenGroup("bracket");
    return tokens === undefined ? undefined : this.expandSharedRawGroup(tokens);
  }

  private rawCommandTail(value: string): string | null {
    if (value === "\\htmlClass" || value === "\\htmlId" ||
      value === "\\htmlStyle" || value === "\\htmlData") {
      const raw = this.readExpandedRawArgument();
      const body: MacroToken[] = [];
      this.protectArgument(value, 1, 2, body, false, true, false);
      this.pushForward(body);
      return "{" + raw + "}";
    }
    if (value === "\\includegraphics") {
      const raw = this.readExpandedRawBracket();
      const url: MacroToken[] = [];
      this.protectArgument(value, 0, 1, url, false, true, false);
      this.pushForward(url);
      return raw === undefined ? "" : "[" + raw + "]";
    }
    return null;
  }

  private expandOnce(allowUndefined = false): boolean {
    const pending = this.pending;
    this.dropComments();
    if (!pending.length) return false;
    const token = pending[pending.length - 1]!;
    if (token.frozen || token.rawEnd) return false;
    if (token.text.charCodeAt(0) !== Code.Backslash) {
      if (!this.hasNonControlMacros) return false;
      const macro = this.lookup(token.text);
      if (macro === undefined) return false;
      pending.pop();
      this.expand(macro, token);
      return true;
    }
    if (token.text === "\\expandafter") {
      pending.pop();
      this.expandAfter();
      return true;
    }
    if (token.text === "\\noexpand") {
      pending.pop();
      this.noexpand();
      return true;
    }
    if (this.sizeExpansion) {
      const sizeMacro = sizeSpacingMacros.get(token.text);
      if (sizeMacro !== undefined) {
        pending.pop();
        this.expand(sizeMacro, token);
        return true;
      }
    }
    const macro = this.lookup(token.text);
    if (macro !== undefined) {
      pending.pop();
      this.expand(macro, token);
      return true;
    }
    if (token.text === "\\relax") return false;
    const builtIn = builtinMacro(token.text);
    if (builtIn !== undefined) {
      pending.pop();
      this.expand(builtIn, token);
      return true;
    }
    if (specialMacroNames.has(token.text)) {
      pending.pop();
      this.expandSpecial(token);
      return true;
    }
    if (!this.isKnownControl(token.text)) {
      if (!allowUndefined) throw new Failure("Undefined control sequence: " + token.text, token.position);
      return false;
    }
    return false;
  }

  private expandAfter(): void {
    const pending = this.pending;
    this.dropComments();
    if (!pending.length) return;
    const first = pending.pop()!;
    this.expandOnce();
    pending.push(first);
  }

  private lookaheadTokenAfterExpansion(): MacroToken | undefined {
    this.dropComments();
    if (!this.pending.length) return undefined;
    this.expandOnce(true);
    this.dropComments();
    return this.pending.length ? this.pending[this.pending.length - 1] : undefined;
  }

  private pushLiteralTokens(source: string, position: number): void {
    const tokens = macroTokens(source).reverse();
    for (const token of tokens) {
      token.position = position;
      token.internal = true;
    }
    this.pushForward(tokens);
  }

  private checkMacroTarget(control: string, target: MacroToken): string {
    const targetText = target.text;
    if (targetText === "" || targetText === "\\" || targetText === "{" || targetText === "}" ||
      targetText === "$" || targetText === "&" || targetText === "#" || targetText === "^" ||
      targetText === "_") {
      throw new Failure("Expected a control word for " + control, target.position);
    }
    return targetText;
  }

  private bindLet(targetText: string, rhs: MacroToken, global: boolean): void {
    let macro = this.lookup(rhs.text);
    if (macro === undefined) macro = builtinMacro(rhs.text);
    if (macro === undefined && specialMacroNames.has(rhs.text)) {
      macro = {
        prefix: EMPTY_STRINGS as string[],
        delimiters: [],
        firstDefault: undefined,
        firstDefaultWork: 0,
        body: [new MacroToken(rhs.text, rhs.position)],
        bodyWork: rhs.text.length,
        paramIndices: EMPTY_NUMBERS,
      };
    } else if (macro === undefined) {
      const frozen: MacroToken = new MacroToken(rhs.text, rhs.position, undefined, TokenFlag.Frozen);
      macro = {
        prefix: EMPTY_STRINGS as string[],
        delimiters: [],
        firstDefault: undefined,
        firstDefaultWork: 0,
        body: [frozen],
        bodyWork: rhs.text.length,
        paramIndices: EMPTY_NUMBERS,
      };
    }
    this.storeMacro(targetText, macro, global);
  }

  private letDefinition(control: string, global: boolean): void {
    const target = this.take();
    const targetText = this.checkMacroTarget(control, target);
    this.skipSpaces();
    let rhs = this.takeOptionalRhs(true);
    if (rhs.text === "=") {
      rhs = this.takeOptionalRhs(true);
      if (rhs.text === " ") rhs = this.takeOptionalRhs(true);
    }
    this.bindLet(targetText, rhs, global);
  }

  private atArgumentEnd(): boolean {
    const depth = this.scopeDepth;
    if (!this.scopes[depth]!.boundary || this.scopes[depth]!.end !== "}") return false;
    this.dropComments();
    const pending = this.pending;
    return pending.length > 0 && pending[pending.length - 1]!.text === "}";
  }

  private takeOptionalRhs(spill = false): MacroToken {
    this.dropComments();
    if (this.atArgumentEnd()) {
      if (spill) {
        this.pending.pop();
        this.scopes[this.scopeDepth]!.spilled = true;
      }
      return new MacroToken("", this.source.length);
    }
    return this.pending.pop() ?? new MacroToken("", this.source.length);
  }

  private futureletDefinition(control: string, global: boolean): void {
    const target = this.take();
    const targetText = this.checkMacroTarget(control, target);
    const middle = this.takeOptionalRhs();
    const tok = this.takeOptionalRhs();
    this.bindLet(targetText, tok, global);
    if (tok.text) this.pending.push(tok);
    if (middle.text) this.pending.push(middle);
  }

  private assignment(control: string, position: number): void {
    if (control === "\\noexpand") {
      this.noexpand();
      return;
    }
    let global = false;
    let current = control;
    if (current === "\\global" || current === "\\long") {
      while (current === "\\global" || current === "\\long") {
        if (current === "\\global") global = true;
        this.skipSpaces();
        const next = this.take();
        current = next.text;
        if (!prefixTargetControls.has(current)) {
          throw new Failure("Invalid token after macro prefix", next.position);
        }
      }
    }
    switch (current) {
      case "\\def": this.define("\\def", position, global, false); break;
      case "\\gdef": this.define("\\gdef", position, true, false); break;
      case "\\edef": this.define("\\edef", position, global, true); break;
      case "\\xdef": this.define("\\xdef", position, true, true); break;
      case "\\let": this.letDefinition("\\let", global); break;
      case "\\futurelet": this.futureletDefinition("\\futurelet", global); break;
      default: this.define(current, position, false, false);
    }
  }

  private matchesSource(tokens: readonly MacroToken[], start: number, end: number): boolean {
    if (this.hasComments) return false;
    const { source } = this;
    let position = start;
    for (const token of tokens) {
      const { text } = token;
      if (token.position !== position) return false;
      if (text === " ") {
        if (token.end === undefined || !isSpace(source.charCodeAt(position))) return false;
        position = token.end;
        continue;
      }
      if (text.length === 1) {
        if (source.charCodeAt(position++) !== text.charCodeAt(0)) return false;
        continue;
      }
      if (!source.startsWith(text, position)) return false;
      position += text.length;
      if (text.charCodeAt(0) === Code.Backslash && isControlWordLetter(text.charCodeAt(1))) {
        while (isSpace(source.charCodeAt(position))) position++;
      }
    }
    return position === end;
  }

  private relexDefinitionBody(start: number, end: number): MacroToken[] {
    let tokens: MacroToken[];
    try {
      tokens = macroTokens(this.source.slice(start, end), false);
    } catch (error) {
      if (isFailure(error)) throw new Failure(error.message, start + error.position);
      throw error;
    }
    const result: MacroToken[] = [];
    let commentSpace = false;
    for (let i = tokens.length - 1; i >= 0; i--) {
      const token = tokens[i]!;
      if (token.comment !== undefined) {
        if (token.commentWhitespace !== undefined) {
          result.push(new MacroToken(" ", start + (token.commentWhitespacePosition ?? token.position)));
          commentSpace = true;
        } else {
          commentSpace = false;
        }
        continue;
      }
      if (commentSpace && token.text === " ") {
        commentSpace = false;
        continue;
      }
      commentSpace = false;
      result.push(token.copy(0, start + token.position));
    }
    return result;
  }

  private define(control: string, position: number, global: boolean, expand: boolean): void {
    this.skipSpaces();
    const primitive = control === "\\def" || control === "\\gdef" ||
      control === "\\edef" || control === "\\xdef";
    const declareOperator = control === "\\DeclareMathOperator";
    const star = declareOperator && this.peek() === "*" ? this.take() : undefined;
    if (star) this.skipSpaces();
    const grouped = !primitive && this.peek() === "{";
    if (grouped) this.take();
    const target = this.take();
    const targetText = target.text;
    if (declareOperator) {
      let controlWord = targetText.charCodeAt(0) === Code.Backslash && targetText.length > 1;
      if (controlWord) {
        for (let i = 1; i < targetText.length; i++) {
          if (!isControlWordLetter(targetText.charCodeAt(i))) {
            controlWord = false;
            break;
          }
        }
      }
      if (!controlWord) {
        throw new Failure("Expected a control word for " + control, target.position);
      }
    } else if (primitive) {
      this.checkMacroTarget(control, target);
    } else if (targetText === "" || targetText === "{" || targetText === "}") {
      throw new Failure("Expected one macro name", target.position);
    }
    if (grouped) {
      const closing = this.take();
      if (closing.text !== "}") throw new Failure("Expected one macro name", closing.position);
    }
    const defined = this.isDefinedName(targetText);
    if ((control === "\\newcommand" || declareOperator) && defined) {
      throw new Failure("Already defined " + shortName(targetText), target.position);
    }
    if (control === "\\renewcommand" && !defined) {
      throw new Failure("Undefined " + shortName(targetText), target.position);
    }

    const prefix: string[] = primitive ? [] : (EMPTY_STRINGS as string[]);
    const delimiters: (readonly string[])[] = [];
    let firstDefault: MacroToken[] | undefined;
    let firstDefaultWork = 0;
    let trailingParameterAtGroup = false;
    if (primitive) {
      let delimiter = prefix;
      while (this.peek() !== "{") {
        const token = this.take();
        if (token.text === "#") {
          if (this.peek() === "{") {
            delimiter.push("{");
            trailingParameterAtGroup = true;
            break;
          }
          const index = this.take();
          if (delimiters.length === 9 || index.text !== String(delimiters.length + 1)) {
            throw new Failure("Expected consecutive macro parameters #1 to #9", index.position);
          }
          delimiter = [];
          delimiters.push(delimiter);
        } else {
          if (token.text === "}") throw new Failure("Expected a macro body", token.position);
          delimiter.push(token.text);
        }
      }
    } else if (!declareOperator) {
      const count = this.option();
      if (count) {
        if (count.length !== 1 || !isDigit(count[0]!.text.charCodeAt(0))) {
          throw new Failure("Expected a parameter count from 0 to 9", count[0]?.position ?? target.position);
        }
        const parameterCount = count[0]!.text.charCodeAt(0) - 48;
        for (let i = 0; i < parameterCount; i++) delimiters.push(EMPTY_STRINGS);
        if (delimiters.length) {
          firstDefault = this.option();
          if (firstDefault) firstDefaultWork = tokensWork(firstDefault);
        }
      }
    }
    this.skipSpaces();
    const opening = this.take();
    let replacement: MacroToken[];
    if (!primitive && !declareOperator && opening.text !== "{") {
      if (opening.text === "}") throw new Failure("Expected a group", opening.position);
      replacement = [opening];
    } else {
      if (opening.text !== "{") throw new Failure("Expected a group", opening.position);
      const bodySpan = { close: -1 };
      replacement = this.delimited(closeGroupDelimiter, false, bodySpan);
      if (trailingParameterAtGroup) replacement.push(opening);
      else if (opening.fromExpansion !== true && bodySpan.close > opening.position &&
        this.source.charCodeAt(opening.position) === Code.OpenBrace &&
        this.source.charCodeAt(bodySpan.close) === Code.CloseBrace &&
        !replacement.some((token) => token.fromExpansion === true || token.internal === true)) {
        const start = opening.position + 1;
        // Lexing the same characters again would produce the same tokens.
        replacement = this.matchesSource(replacement, start, bodySpan.close)
          ? replacement.map(({ text, position, end }) =>
            new MacroToken(text, position, end === undefined ? undefined : end - start))
          : this.relexDefinitionBody(start, bodySpan.close);
      }
    }
    if (expand) replacement = this.expandReplacement(replacement);
    const body: (MacroToken | number)[] = [];
    const paramIndices: number[] = [];
    let bodyWork = 0;
    if (declareOperator) {
      body.push(new MacroToken("\\operatorname", position));
      bodyWork += 13;
      if (star) {
        body.push(star);
        bodyWork += star.text.length;
      }
      body.push(new MacroToken("{", position));
      bodyWork += 1;
    }
    if (delimiters.length === 0 && !declareOperator) {
      for (const token of replacement) {
        body.push(token);
        bodyWork += token.text.length;
      }
    } else {
      for (let i = 0; i < replacement.length; i++) {
        const token = replacement[i]!;
        if (token.text !== "#" || token.literal) {
          body.push(token);
          bodyWork += token.text.length;
          continue;
        }
        const parameter = replacement[++i];
        const parameterText = parameter?.text;
        if (parameterText === "#") {
          body.push(token.copy(TokenFlag.Literal));
          bodyWork += 1;
        } else if (parameterText !== undefined && parameterText.length === 1) {
          const digit = parameterText.charCodeAt(0) - 48;
          if (digit >= 1 && digit <= 9 && digit <= delimiters.length) {
            body.push(digit - 1);
            paramIndices.push(digit - 1);
            bodyWork += 1;
          } else {
            throw new Failure("Invalid macro parameter", token.position);
          }
        } else {
          throw new Failure("Invalid macro parameter", token.position);
        }
      }
    }
    if (declareOperator) {
      body.push(new MacroToken("}", position));
      bodyWork += 1;
    }
    if (control !== "\\providecommand" || !defined) {
      const macro: Macro = {
        prefix, delimiters, firstDefault, firstDefaultWork, body, bodyWork,
        paramIndices: paramIndices.length ? paramIndices : EMPTY_NUMBERS,
      };
      this.storeMacro(targetText, macro, global);
    }
  }

  private expandReplacement(tokens: readonly MacroToken[]): MacroToken[] {
    const saved = this.pending.slice();
    const pending = this.pending;
    pending.length = 0;
    for (let i = tokens.length - 1; i >= 0; i--) pending.push(tokens[i]!);
    const output: MacroToken[] = [];
    try {
      while (pending.length) {
        this.dropComments();
        if (!pending.length) break;
        const token = pending.pop()!;
        if (!token.frozen && token.text.charCodeAt(0) !== Code.Backslash &&
          this.hasNonControlMacros) {
          const macro = this.lookup(token.text);
          if (macro !== undefined) {
            this.expand(macro, token);
            continue;
          }
        }
        if (token.text === "\\noexpand" && !token.frozen) {
          const next = this.take();
          if (this.isExpandableToken(next)) {
            output.push(next.frozen ? next : new MacroToken(next.text, next.position));
          } else {
            pending.push(next);
          }
          continue;
        }
        if (token.text.charCodeAt(0) === Code.Backslash && !token.frozen) {
          const macro = this.lookup(token.text);
          if (macro !== undefined) {
            this.expand(macro, token);
            continue;
          }
          const builtIn = token.text === "\\relax" ? undefined : builtinMacro(token.text);
          if (builtIn !== undefined) {
            this.expand(builtIn, token);
            continue;
          }
          if (specialMacroNames.has(token.text)) {
            this.expandSpecial(token);
            continue;
          }
          if (token.text === "\\expandafter") {
            const pending2 = this.pending;
            if (pending2.length) {
              const first = pending2.pop()!;
              this.expandOnce();
              pending2.push(first);
            }
            continue;
          }
          if (!this.isKnownControl(token.text)) {
            throw new Failure("Undefined control sequence: " + token.text, token.position);
          }
        }
        output.push(token);
      }
    } finally {
      pending.length = 0;
      for (let i = 0; i < saved.length; i++) pending.push(saved[i]!);
    }
    return output;
  }

  private charge(units: number, position: number): void {
    this.remaining -= units;
    if (this.remaining < 0) throw new Failure("Macro work limit exceeded", position);
  }

  private pushForward(tokens: readonly MacroToken[]): void {
    const pending = this.pending;
    for (let i = tokens.length - 1; i >= 0; i--) pending.push(tokens[i]!);
  }

  private takeArgument(): MacroToken[] {
    this.skipSpaces();
    const token = this.take();
    if (token.text === "}") throw new Failure("Expected a macro argument", token.position);
    if (token.text !== "{") return [token];
    return this.delimited(closeGroupDelimiter, false);
  }

  private expandChar(call: MacroToken): void {
    this.dropComments();
    let token = this.pending.pop();
    if (!token) throw new Failure("Invalid base-10 digit EOF", this.source.length);
    let base = 0;
    let number = 0;
    if (token.text === "'") {
      base = 8;
      this.dropComments();
      token = this.pending.pop();
      if (!token) throw new Failure("Invalid base-8 digit EOF", this.source.length);
    } else if (token.text === '"') {
      base = 16;
      this.dropComments();
      token = this.pending.pop();
      if (!token) throw new Failure("Invalid base-16 digit EOF", this.source.length);
    } else if (token.text === "`") {
      this.dropComments();
      token = this.pending.pop();
      if (!token) throw new Failure("\\char` missing argument", call.position);
      number = token.text.charCodeAt(0) === Code.Backslash
        ? token.text.charCodeAt(1)
        : token.text.charCodeAt(0);
    } else {
      base = 10;
    }
    if (base) {
      const first = hexDigitValue(token.text);
      if (first === undefined || first >= base) {
        throw new Failure("Invalid base-" + base + " digit " + token.text, token.position);
      }
      number = first;
      for (;;) {
        const next = this.peek();
        if (next === undefined) break;
        const digit = hexDigitValue(next);
        if (digit === undefined || digit >= base) break;
        this.take();
        number = number * base + digit;
      }
    }
    this.pushForward([
      new MacroToken("\\@char", call.position),
      new MacroToken("{", call.position),
      new MacroToken(String(number), call.position),
      new MacroToken("}", call.position),
    ]);
  }

  private textModeMask(body: readonly MacroToken[]): boolean[] {
    const mask = new Array<boolean>(body.length).fill(false);
    const frames: { mode: "math" | "text"; inline: boolean; pending: number }[] = [
      { mode: "math", inline: false, pending: 0 },
    ];
    for (let i = 0; i < body.length; i++) {
      const token = body[i]!;
      const text = token.text;
      if (token.comment !== undefined || text === "") continue;
      const frame = frames[frames.length - 1]!;
      mask[i] = frame.mode === "text" && !frame.inline;
      if (text === "}") {
        if (frames.length > 1) frames.pop();
        continue;
      }
      if (text === "{") {
        let childText = frame.mode === "text" && !frame.inline;
        let childInline = frame.inline;
        if (frame.pending > 0) {
          frame.pending--;
          childText = true;
          childInline = false;
        }
        frames.push({ mode: childText ? "text" : "math", inline: childInline, pending: 0 });
        continue;
      }
      if (frame.pending > 0) {
        if (text === " ") continue;
        mask[i] = true;
        frame.pending--;
        if (text !== "$" && text !== "\\(" && text !== "\\)") continue;
      }
      if (text === "$" || text === "\\(" || text === "\\)") {
        if (frame.mode === "text") frame.inline = !frame.inline;
        continue;
      }
      if (text.charCodeAt(0) === Code.Backslash) {
        const count = textArgumentTargets[text.slice(1)];
        if (count !== undefined) frame.pending += count;
      }
    }
    return mask;
  }

  private replaceOrdinaryBars(body: readonly MacroToken[]): MacroToken[] {
    const mask = this.textModeMask(body);
    const output: MacroToken[] = [];
    for (let i = 0; i < body.length; i++) {
      const token = body[i]!;
      if (mask[i]) output.push(token);
      else if (token.text === "|") output.push(new MacroToken("\\\uE000", token.position));
      else if (token.text === "\\|") output.push(new MacroToken("\\\uE001", token.position));
      else output.push(token);
    }
    return output;
  }

  private shiftArgumentSentinel(close: MacroToken): void {
    const pending = this.pending;
    let carry = close;
    let depth = this.scopeDepth;
    while (depth > 1 && this.scopes[depth - 1]!.argumentSentinel) {
      const parentClose = this.scopes[depth - 1]!.closeToken;
      if (parentClose === undefined) break;
      const index = pending.indexOf(parentClose);
      if (index < 0) break;
      pending[index] = carry;
      carry = parentClose;
      depth--;
    }
    if (depth === 1) pending.unshift(carry);
  }

  private expandSpecial(call: MacroToken): void {
    if (++this.expansions > MAX_EXPANSIONS) {
      throw new Failure("Macro expansion exceeds " + MAX_EXPANSIONS + " calls", call.position);
    }
    const name = call.text;
    if (name === "\\dots") {
      const token = this.lookaheadTokenAfterExpansion();
      let next = token?.text;
      if (token !== undefined && !token.frozen && next !== undefined) {
        const virtual = dotsVirtualExpansion[next];
        if (virtual !== undefined) next = virtual;
      }
      let target = "\\dotso";
      if (next !== undefined) {
        const mapped = dotsByToken[next];
        if (mapped !== undefined) target = mapped;
        else if (next.startsWith("\\not")) target = "\\dotsb";
        else if (dotsbCommandTokens.has(next) || dotsbUnicodeTokens.has(next)) target = "\\dotsb";
      }
      this.pushForward([new MacroToken(target, call.position)]);
      return;
    }
    if (name === "\\dotsx") {
      this.pushLiteralTokens((this.currentMode() === "math" ? "\\@dotsord" : "") +
        "\\ldots\\tmspace+{3mu}{.1667em}", call.position);
      return;
    }
    if (name === "\\dotso" || name === "\\dotsc") {
      const next = this.peek();
      const addSpace = next !== undefined && spaceAfterDots.has(next) &&
        !(name === "\\dotsc" && next === ",");
      const body = addSpace ? "\\ldots\\tmspace+{3mu}{.1667em}" : "\\ldots";
      this.pushLiteralTokens((this.currentMode() === "math" ? "\\@dotsord" : "") + body, call.position);
      return;
    }
    if (name === "\\cdots") {
      const next = this.peek();
      const addSpace = next !== undefined && spaceAfterDots.has(next);
      const body = addSpace ? "\\@cdots\\tmspace+{3mu}{.1667em}" : "\\@cdots";
      this.pushLiteralTokens((this.currentMode() === "math" ? "\\@dotsord" : "") + body, call.position);
      return;
    }
    if (name === "\\TextOrMath") {
      const text = this.takeArgument();
      const math = this.takeArgument();
      this.pushForward(this.currentMode() === "text" ? text : math);
      return;
    }
    if (name === "\\message" || name === "\\errmessage") {
      this.takeArgument();
      return;
    }
    if (name === "\\show") {
      this.dropComments();
      const popped = this.pending.pop();
      let shifted = false;
      if (popped !== undefined && this.scopeDepth > 0 &&
        this.scopes[this.scopeDepth]!.argumentSentinel &&
        this.scopes[this.scopeDepth]!.closeToken === popped) {
        this.shiftArgumentSentinel(popped);
        shifted = true;
      }
      if (this.inUrlContent()) return;
      if (this.currentMode() === "math") {
        if (!shifted) {
          this.dropComments();
          const pending = this.pending;
          const next = pending[pending.length - 1];
          if (next !== undefined && next.text === " ") {
            const marker = next.copy();
            marker.text = SHOW_SPACE_MARKER;
            pending[pending.length - 1] = marker;
          }
        }
      } else {
        for (let i = this.scopeDepth; i >= 1; i--) {
          if (this.scopes[i]!.textArg) this.scopes[i]!.hadAssignment = true;
        }
      }
      return;
    }
    if (name === "\\@firstoftwo" || name === "\\@secondoftwo") {
      const first = this.takeArgument();
      const second = this.takeArgument();
      this.pushForward(name === "\\@firstoftwo" ? first : second);
      return;
    }
    if (name === "\\@ifnextchar") {
      const symbol = this.takeArgument();
      const yes = this.takeArgument();
      const no = this.takeArgument();
      this.skipSpaces();
      const next = this.peek();
      const matched = symbol.length === 1 && symbol[0]!.text === (next ?? "EOF");
      this.pushForward(matched ? yes : no);
      return;
    }
    if (name === "\\char") {
      this.expandChar(call);
      return;
    }
    if (name === "\\bra" || name === "\\ket" || name === "\\braket") {
      const body = this.replaceOrdinaryBars(this.takeArgument());
      const pos = call.position;
      const token = (text: string): MacroToken => (new MacroToken(text, pos));
      if (name === "\\bra") {
        this.pushForward([
          token("\\mathinner"), token("{"), token("\\langle"), token("{"),
          ...body, token("}"), token("\\\uE000"), token("}"),
        ]);
      } else if (name === "\\ket") {
        this.pushForward([
          token("\\mathinner"), token("{"), token("\\\uE000"), token("{"),
          ...body, token("}"), token("\\rangle"), token("}"),
        ]);
      } else {
        this.pushForward([
          token("\\mathinner"), token("{"), token("\\langle"), token("{"),
          ...body, token("}"), token("\\rangle"), token("}"),
        ]);
      }
      return;
    }
    if (name === "\\Bra" || name === "\\Ket") {
      const body = this.replaceOrdinaryBars(this.takeArgument());
      const pos = call.position;
      const token = (text: string): MacroToken => (new MacroToken(text, pos));
      this.pushForward(name === "\\Bra"
        ? [token("\\left"), token("\\langle"), ...body, token("\\right"), token("|")]
        : [token("\\left"), token("|"), ...body, token("\\right"), token("\\rangle")]);
      return;
    }
    if (name === "\\bra@ket" || name === "\\bra@set") {
      const left = this.takeArgument();
      const middle = this.takeArgument();
      const middleDouble = this.takeArgument();
      const right = this.takeArgument();
      const body = this.takeArgument();
      const one = name === "\\bra@set";
      const rightSpacing = right[0]?.text === "\\\uE002" || right[0]?.text === "\\,";
      if (one && rightSpacing && body.length === 1) {
        const first = body[0]!;
        const firstCode = first.text.charCodeAt(0);
        if (first.text === "^" || first.text === "_") {
          throw new Failure("Expected a math argument", first.position);
        }
        if (firstCode === Code.Backslash) {
          const raw = first.text.slice(1);
          if (isControlWord(raw)) {
            const kind = commandKind(raw);
            if (kind !== undefined && braketSetRejectedKinds.has(kind)) {
              throw new Failure("Expected a math argument", first.position);
            }
          }
        }
      }
      const textMask = one ? this.textModeMask(body) : undefined;
      const transformed: MacroToken[] = [];
      let used = false;
      for (let i = 0; i < body.length; i++) {
        const token = body[i]!;
        const bar = token.text === "|";
        const doubleBar = token.text === "\\|";
        if ((bar || doubleBar) && (!one || !used)) {
          if (doubleBar && middleDouble.length === 0) {
            transformed.push(new MacroToken("\\\uE001", token.position));
            continue;
          }
          let doubled = doubleBar;
          if (bar && middleDouble.length > 0 && i + 1 < body.length &&
            body[i + 1]!.text === "|") {
            doubled = true;
            i++;
          }
          const replacement = doubled ? middleDouble : middle;
          for (const item of replacement) transformed.push(item);
          if (one) used = true;
          continue;
        }
        if (bar) {
          if (textMask?.[i]) transformed.push(token);
          else transformed.push(new MacroToken("\\\uE000", token.position));
        } else if (doubleBar) {
          if (textMask?.[i]) transformed.push(token);
          else transformed.push(new MacroToken("\\\uE001", token.position));
        } else transformed.push(token);
      }
      this.pushForward([...left, ...transformed, ...right]);
      return;
    }
    throw new Error("Unhandled special macro " + name);
  }

  private expand(macro: Macro, call: MacroToken): void {
    if (++this.expansions > MAX_EXPANSIONS) {
      throw new Failure("Macro expansion exceeds " + MAX_EXPANSIONS + " calls", call.position);
    }
    const prefix = macro.prefix;
    if (prefix.length && !this.matches(prefix)) {
      throw new Failure("Expected macro parameter prefix", call.position);
    }
    const delimiters = macro.delimiters;
    const args = this.args;
    const argWork = this.argWork;
    for (let index = 0; index < delimiters.length; index++) {
      const delimiter = delimiters[index]!;
      if (index === 0 && macro.firstDefault) {
        const opt = this.option();
        if (opt !== undefined) {
          args[0] = opt;
          argWork[0] = tokensWork(opt);
        } else {
          args[0] = macro.firstDefault;
          argWork[0] = macro.firstDefaultWork;
        }
      } else if (delimiter.length) {
        const list = this.delimited(delimiter);
        args[index] = list;
        argWork[index] = tokensWork(list);
      } else {
        this.argument(index);
      }
    }
    let work = macro.bodyWork;
    const paramIndices = macro.paramIndices;
    for (let i = 0; i < paramIndices.length; i++) {
      work += argWork[paramIndices[i]!]!;
    }
    this.remaining -= work;
    if (this.remaining < 0) throw new Failure("Macro work limit exceeded", call.position);

    const pending = this.pending;
    const body = macro.body;
    for (let i = body.length - 1; i >= 0; i--) {
      const part = body[i]!;
      if (typeof part === "number") {
        const arg = args[part]!;
        if (!Array.isArray(arg)) {
          pending.push(expandedToken(arg));
          continue;
        }
        for (let j = arg.length - 1; j >= 0; j--) pending.push(expandedToken(arg[j]!));
      } else if (macro.builtin) {
        const pushed: MacroToken = new MacroToken(part.text, call.position, undefined, TokenFlag.FromExpansion);
        if (part.literal) pushed.literal = true;
        if (part.internal) pushed.internal = true;
        pending.push(pushed);
      } else {
        pending.push(expandedToken(part));
      }
    }
  }

  // URL aliases expand before their argument is scanned; restore `%` comments as literal URL tokens.
  private restoreUrlComments(): void {
    if (!this.hasComments) return;
    const pending = this.pending;
    while (pending.length) {
      const top = pending[pending.length - 1]!;
      if (top.comment === undefined || top.fromExpansion) break;
      pending.pop();
      const comment = top.comment;
      const base = top.commentPosition ?? top.position;
      const raw = rawMacroTokens(comment, base);
      for (let i = 0; i < raw.length; i++) {
        const token = raw[i]!;
        if (token.text === " ") {
          token.rawWhitespace = comment.slice(token.position - base, token.end! - base);
        }
      }
      const last = raw[raw.length - 1];
      const next = pending[pending.length - 1];
      if (last?.text === " " && next !== undefined && next.comment === undefined && next.text === " ") {
        pending.pop();
      }
      for (let i = raw.length - 1; i >= 0; i--) pending.push(raw[i]!);
    }
  }

  private commentTailSpace(top: MacroToken): MacroToken | undefined {
    if (top.commentWhitespace === undefined || top.commentWhitespacePosition === undefined) return undefined;
    const tailStart = top.commentWhitespacePosition;
    let tailEnd = tailStart + top.commentWhitespace.length;
    const next = this.pending[this.pending.length - 1];
    if (next !== undefined && next.comment === undefined && next.text === " " && next.end !== undefined) {
      this.pending.pop();
      tailEnd = next.end;
    }
    return whitespaceToken(tailStart, tailEnd, this.source.slice(tailStart, tailEnd));
  }

  // KaTeX preserves whitespace after a comment newline while scanning argument groups.
  private expandCommentTails(): void {
    if (!this.hasComments) return;
    const pending = this.pending;
    const spaces: MacroToken[] = [];
    while (pending.length) {
      const top = pending[pending.length - 1]!;
      if (top.comment === undefined) break;
      pending.pop();
      const space = this.commentTailSpace(top);
      if (space !== undefined) spaces.push(space);
    }
    for (let i = spaces.length - 1; i >= 0; i--) pending.push(spaces[i]!);
  }

  private copyGroup(
    tokens: MacroToken[], end: "]" | "}", scoped = false, boundary = false, sentinel = false,
    rejectNoexpandBoundary = false, urlArgument = false, stripUrlPercents = false,
  ): void {
    const opening = this.take();
    const openToken: MacroToken = opening.copy();
    if (boundary) openToken.boundary = true;
    if (sentinel) openToken.argSentinel = true;
    if (rejectNoexpandBoundary) openToken.rejectNoexpandBoundary = true;
    if (urlArgument) openToken.urlArgument = true;
    tokens.push(openToken);
    if (scoped) tokens.push(new MacroToken("{", opening.position));
    let depth = 0;
    for (;;) {
      if (urlArgument) this.restoreUrlComments();
      else {
        if (stripUrlPercents) this.stripUrlPercentComment();
        this.expandCommentTails();
      }
      const token = this.take();
      this.charge(token.text.length, token.position);
      if (!depth && token.text === end) {
        if (scoped) tokens.push(new MacroToken("}", token.position));
        if ((sentinel || rejectNoexpandBoundary) && end === "}") {
          const close: MacroToken = token.copy();
          openToken.argumentClose = close;
          tokens.push(close);
        } else {
          tokens.push(token);
        }
        return;
      }
      tokens.push(token);
      if (token.text === "{") depth++;
      if (token.text === "}" && --depth < 0) throw new Failure("Expected " + end, token.position);
    }
  }

  private expandBoundaryShowPrefix(tokens: MacroToken[]): MacroToken[] | undefined {
    const work = tokens.slice().reverse();
    const output: MacroToken[] = [];
    let steps = 0;
    while (work.length) {
      const token = work.pop()!;
      if (token.comment !== undefined || token.text === " ") {
        output.push(token);
        continue;
      }
      if (token.text.charCodeAt(0) === Code.Backslash) {
        const macro = this.lookup(token.text) ?? builtinMacro(token.text);
        if (macro !== undefined && macro.delimiters.length === 0 && !macro.firstDefault &&
          macro.body.every((part) => typeof part !== "number")) {
          if (++steps > MAX_EXPANSIONS) return undefined;
          for (let i = macro.body.length - 1; i >= 0; i--) {
            work.push((macro.body[i] as MacroToken).copy(TokenFlag.FromExpansion));
          }
          continue;
        }
      }
      output.push(token);
    }
    let last = output.length - 1;
    while (last >= 0 && (output[last]!.comment !== undefined || output[last]!.text === " ")) last--;
    if (last < 0 || output[last]!.text !== "\\show") return undefined;
    return output.slice(0, last);
  }

  private peekTopGroup(): { tokens: MacroToken[]; count: number } | undefined {
    const pending = this.pending;
    if (pending.length === 0 || pending[pending.length - 1]!.text !== "{") return undefined;
    const tokens: MacroToken[] = [];
    let depth = 0;
    let count = 0;
    for (let i = pending.length - 1; i >= 0; i--) {
      const token = pending[i]!;
      count++;
      if (token.comment !== undefined) {
        tokens.push(token);
        continue;
      }
      if (token.text === "{") depth++;
      else if (token.text === "}") {
        depth--;
        if (depth === 0) return { tokens: tokens.slice(1), count };
      }
      tokens.push(token);
    }
    return undefined;
  }

  // A scoped \show consumes the enclosing argument marker, extending the argument to the scope end.
  private takeScopedShowRest(): MacroToken[] | undefined {
    const depth = this.scopeDepth;
    if (depth <= 0 || !this.scopes[depth]!.boundary) return undefined;
    const close = this.scopes[depth]!.closeToken;
    if (close === undefined) return undefined;
    const index = this.pending.lastIndexOf(close);
    if (index < 0) return undefined;
    const forward = this.pending.splice(index).reverse();
    forward.pop();
    this.scopes[depth]!.spilled = true;
    return forward;
  }

  private pushShowArgument(
    tokens: MacroToken[], position: number, forward: readonly MacroToken[], topLevel: boolean,
  ): void {
    if (forward.length === 0) {
      tokens.push(new MacroToken("{", position), new MacroToken("}", position));
      return;
    }
    if (topLevel) this.validateShowArgumentRest(forward);
    if (this.restIsSingleGroup(forward)) tokens.push(...forward);
    else tokens.push(new MacroToken("{", position), ...forward, new MacroToken("}", position));
  }

  private protectArgument(
    control: string, i: number, count: number, tokens: MacroToken[],
    primitiveArguments: boolean, scannedArgument: boolean, rejectNoexpandBoundary: boolean,
    skipMacroWrap = false,
  ): void {
    this.skipSpaces();
    if (control === "\\hphantom" && this.peek() === "{") {
      const group = this.peekTopGroup();
      if (group !== undefined) {
        const expanded = this.expandBoundaryShowPrefix(group.tokens);
        if (expanded !== undefined) {
          const rest = this.pending.slice(0, this.pending.length - group.count).reverse();
          if (rest.some((token) => token.comment === undefined && token.text !== " ")) {
            this.validateShowArgumentRest(rest);
            this.pending.length = 0;
            this.skipCurrentControl = true;
            const pos = group.tokens[0]?.position ?? 0;
            tokens.push(
              new MacroToken("\\smash", pos, undefined, TokenFlag.FromExpansion), new MacroToken("{", pos),
              new MacroToken("\\phantom", pos, undefined, TokenFlag.FromExpansion), new MacroToken("{", pos),
              ...expanded, new MacroToken("}", pos), ...rest, new MacroToken("}", pos),
            );
            return;
          }
        }
      }
    }
    if (this.peek() === "{") {
      const command = control.slice(1);
      const preservesBoundary = control !== "\\boxed" && control !== "\\substack" &&
        control !== "\\mathop" && control !== "\\sqrt" &&
        !Object.prototype.hasOwnProperty.call(mathClassNames, command);
      const urlArgument = control === "\\url" || control === "\\includegraphics" ||
        (control === "\\href" && i === 0);
      const openIndex = tokens.length;
      this.copyGroup(tokens, "}", false, i + 1 === count && preservesBoundary, scannedArgument,
        rejectNoexpandBoundary, urlArgument,
        !urlArgument && (scannedArgument || control === "\\boxed" || control === "\\substack"));
      if (control === "\\boxed" || control === "\\substack") {
        tokens[openIndex]!.urlCommentScan = true;
      }
      return;
    }
    const start = this.take();
    const primitiveArgControl = Object.prototype.hasOwnProperty.call(mathTextAccents, control.slice(1));
    // Primitive arguments expand boundary controls before reading the next group.
    if (primitiveArgControl &&
      (start.text === "\\expandafter" || start.text === "\\noexpand" || start.text === "\\show")) {
      if (start.text === "\\show") {
        this.dropComments();
        this.pending.pop();
      } else if (start.text === "\\noexpand") {
        this.noexpand();
      } else {
        this.expandAfter();
      }
      this.protectArgument(control, i, count, tokens,
        primitiveArguments, scannedArgument, rejectNoexpandBoundary, skipMacroWrap);
      return;
    }
    if (control === "\\raisebox" && i === 0 &&
      (start.text === "\\show" || start.text === "\\expandafter" || start.text === "\\noexpand")) {
      throw new Failure("Invalid size: '" + start.text + "'", start.position);
    }
    if (!primitiveArguments) {
      if ((control === "\\boxed" || control === "\\substack") && start.text === "\\show") {
        throw new Failure("Unexpected argument boundary control after " + control, start.position);
      }
      if (control === "\\substack" && start.text === "\\noexpand") {
        throw new Failure("Unexpected argument boundary control after " + control, start.position);
      }
      if (control === "\\text" && (start.text === "\\expandafter" || start.text === "\\noexpand" ||
        start.text === "\\nonumber" || start.text === "\\notag")) {
        if (start.text === "\\expandafter") this.expandOnce();
        this.skipCurrentControl = true;
        if (start.text === "\\nonumber" || start.text === "\\notag") {
          tokens.push(new MacroToken("{", start.position), start, new MacroToken("}", start.position));
        } else {
          tokens.push(new MacroToken("{", start.position), new MacroToken("}", start.position));
        }
        return;
      }
      if (control === "\\text" && start.text === "\\show") {
        const scoped = this.takeScopedShowRest();
        if (scoped !== undefined) {
          if (!scoped.some((token) => token.comment === undefined && token.text !== " ")) {
            this.skipCurrentControl = true;
            this.pushShowArgument(tokens, start.position, [], false);
          } else {
            this.pushShowArgument(tokens, start.position, scoped, false);
          }
          return;
        }
        const rest = this.pending.splice(0).reverse();
        if (!rest.some((token) => token.comment === undefined && token.text !== " ")) {
          this.skipCurrentControl = true;
          tokens.push(new MacroToken("{", start.position), new MacroToken("}", start.position));
        } else {
          this.pushShowArgument(tokens, start.position, rest, true);
        }
        return;
      }
      if (control === "\\hphantom") {
        const expanded = this.expandBoundaryShowPrefix([start]);
        if (expanded !== undefined) {
          const scoped = this.takeScopedShowRest();
          const rest = scoped ?? this.pending.splice(0).reverse();
          if (rest.some((token) => token.comment === undefined && token.text !== " ")) {
            if (scoped === undefined) this.validateShowArgumentRest(rest);
            this.skipCurrentControl = true;
            const pos = start.position;
            tokens.push(
              new MacroToken("\\smash", pos, undefined, TokenFlag.FromExpansion), new MacroToken("{", pos),
              new MacroToken("\\phantom", pos, undefined, TokenFlag.FromExpansion), new MacroToken("{", pos),
              ...expanded, new MacroToken("}", pos), ...rest, new MacroToken("}", pos),
            );
            return;
          }
          if (scoped === undefined) this.pending.push(...rest.reverse());
        }
      }
      if (start.text === "\\expandafter") {
        this.expandOnce();
        tokens.push(new MacroToken("{", start.position), new MacroToken("}", start.position));
        return;
      }
      if (start.text === "\\noexpand") {
        tokens.push(new MacroToken("{", start.position), new MacroToken("}", start.position));
        return;
      }
      if (start.text === "\\nonumber" || start.text === "\\notag") {
        tokens.push(new MacroToken("{", start.position), start, new MacroToken("}", start.position));
        return;
      }
      if (start.text === "\\show") {
        const scoped = this.takeScopedShowRest();
        if (scoped !== undefined) {
          this.pushShowArgument(tokens, start.position, scoped, false);
          return;
        }
        const rest = this.pending.splice(0).reverse();
        this.pushShowArgument(tokens, start.position, rest, true);
        return;
      }
    }
    const spacingUnderTextAccent = mathTextAccents[control.slice(1)] !== undefined &&
      spacingMacroNames.has(start.text.slice(1));
    const unbracedSizeMacro = (control === "\\raisebox" && i === 0) ||
      (control === "\\genfrac" && i === 2);
    if (start.text.charCodeAt(0) === Code.Backslash && !spacingUnderTextAccent &&
      !unbracedSizeMacro && !skipMacroWrap && !primitiveArguments &&
      (this.lookup(start.text) !== undefined || builtinMacro(start.text) !== undefined ||
        specialMacroNames.has(start.text))) {
      const close: MacroToken = new MacroToken("}", start.position);
      const open: MacroToken = new MacroToken("{", start.position);
      if (scannedArgument || rejectNoexpandBoundary) open.argumentClose = close;
      if (scannedArgument) open.argSentinel = true;
      if (rejectNoexpandBoundary) open.rejectNoexpandBoundary = true;
      if (control === "\\url" || control === "\\includegraphics" ||
        (control === "\\href" && i === 0)) open.urlArgument = true;
      if (control === "\\boxed" || control === "\\substack") open.urlCommentScan = true;
      tokens.push(open, start, close);
    } else {
      tokens.push(start);
    }
  }

  // KaTeX's unbraced size regex can stop inside a macro expansion and leave trailing tokens for the next argument.
  private sizeExpansionTokens(
    token: MacroToken, budget: { remaining: number },
  ): MacroToken[] | undefined {
    if (token.text.charCodeAt(0) !== Code.Backslash) return [token];
    if (token.text === "\\relax") return [token];
    const macro = this.lookup(token.text) ?? builtinMacro(token.text);
    if (macro === undefined || macro.prefix.length !== 0 || macro.delimiters.length !== 0 ||
      macro.paramIndices.length !== 0 || macro.firstDefault !== undefined) return undefined;
    const tokens: MacroToken[] = [];
    for (const part of macro.body) {
      if (typeof part === "number" || --budget.remaining < 0) return undefined;
      if (part.text.charCodeAt(0) === Code.Backslash && part.text !== "\\relax") {
        const nested = this.lookup(part.text) ?? builtinMacro(part.text);
        if (nested !== undefined) {
          const expanded = this.sizeExpansionTokens(part, budget);
          if (expanded === undefined) return undefined;
          for (const item of expanded) tokens.push(item);
          continue;
        }
      }
      tokens.push(part.copy(TokenFlag.FromExpansion));
    }
    return tokens;
  }

  private unbracedSizeMacroRemainder(): number | undefined {
    const pending = this.pending;
    if (!pending.length) return undefined;
    const token = pending[pending.length - 1]!;
    if (token.comment !== undefined || token.frozen || token.text.charCodeAt(0) !== Code.Backslash) {
      return undefined;
    }
    const expanded = this.sizeExpansionTokens(token, { remaining: 64 });
    if (expanded === undefined || expanded.length === 0) return undefined;
    const collect = /^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/;
    let text = "";
    for (let i = 0; i < expanded.length; i++) {
      const part = expanded[i]!;
      if (part.comment !== undefined) continue;
      const next = text + part.text;
      if (!collect.test(next)) {
        if (text === "") return undefined;
        let count = 0;
        for (let j = i + 1; j < expanded.length; j++) {
          const rest = expanded[j]!;
          if (rest.comment === undefined && rest.text !== " ") count++;
        }
        return count;
      }
      text = next;
    }
    return undefined;
  }

  private prepareUrlArgumentComment(): void {
    const pending = this.pending;
    let index = pending.length - 1;
    while (index >= 0) {
      const token = pending[index]!;
      if (token.comment === undefined && token.text === " ") index--;
      else break;
    }
    if (index < 0) return;
    const top = pending[index]!;
    const stripContext = !this.inUrlContent() && this.scopeDepth > 0 &&
      this.scopes[this.scopeDepth]!.urlStrip === true;
    if (stripContext) {
      if (top.comment !== undefined && top.comment.charCodeAt(0) === Code.Percent) {
        pending.length = index;
        if (top.commentWhitespace !== undefined) {
          pending.push(whitespaceToken(top.commentWhitespacePosition ?? top.position, undefined, top.commentWhitespace));
        }
        return;
      }
      if (top.comment === undefined && top.urlCommentEnd !== undefined) {
        if (top.urlCommentNewline !== true) return;
        pending.length = index + 1;
        while (this.stripUrlPercentComment()) { /* stripped */ }
        return;
      }
    }
    if (top.comment === undefined || top.fromExpansion === true ||
      top.comment.charCodeAt(0) !== Code.Percent) return;
    const comment = top.comment;
    const base = top.commentPosition ?? top.position;
    const percent: MacroToken = new MacroToken("%", base);
    const restRaw = comment.slice(1);
    const restored: MacroToken[] = [percent];
    if (restRaw.length) {
      let tokens: MacroToken[];
      try {
        tokens = macroTokens(restRaw);
      } catch (error) {
        if (isFailure(error)) {
          throw new Failure(error.message, base + 1 + error.position);
        }
        throw error;
      }
      for (let i = tokens.length - 1; i >= 0; i--) {
        const token = tokens[i]!;
        const mapped: MacroToken = token.copy(0, base + 1 + token.position);
        if (token.commentPosition !== undefined) mapped.commentPosition = base + 1 + token.commentPosition;
        if (token.commentWhitespacePosition !== undefined) {
          mapped.commentWhitespacePosition = base + 1 + token.commentWhitespacePosition;
        }
        restored.push(mapped);
      }
    }
    pending.length = index;
    this.pushForward(restored);
  }

  // Mark ordinary arguments in place when no comment, space, or macro can change their extent.
  private protectBracedArguments(control: string, count: 1 | 2 | 3 | 6): boolean {
    if (this.hasComments || !rulesFor(control).inPlace) return false;
    const { pending } = this;
    const groups = this.argumentGroups;
    groups.length = 0;
    let index = pending.length - 1;
    let work = 0;
    for (let i = 0; i < count; i++, index--) {
      if (index < 0) return false;
      const { text } = pending[index]!;
      if (text !== "{") {
        const code = text.charCodeAt(0);
        if (code === Code.Backslash || code === Code.CloseBrace || code === Code.Space) return false;
        continue;
      }
      const open = index;
      let depth = 1;
      do {
        if (--index < 0) return false;
        const { text } = pending[index]!;
        work += text.length;
        if (text === "{") depth++;
        else if (text === "}") depth--;
      } while (depth > 0);
      groups.push(open, index);
    }
    if (work > this.remaining) return false;
    this.remaining -= work;
    for (let i = 0; i < groups.length; i += 2) {
      const close: MacroToken = pending[groups[i + 1]!]!.copy();
      const open: MacroToken = pending[groups[i]!]!.copy(TokenFlag.ArgSentinel);
      open.argumentClose = close;
      if (groups[i + 1] === index + 1) open.boundary = true;
      pending[groups[i]!] = open;
      pending[groups[i + 1]!] = close;
    }
    return true;
  }

  private protectArguments(control: string, count: 1 | 2 | 3 | 6): void {
    if (this.protectBracedArguments(control, count)) return;
    // LaTeX collects arguments before expansion. An unindexed radical scans a math field instead.
    if (control === "\\url" || control === "\\href") this.prepareUrlArgumentComment();
    const tokens: MacroToken[] = [];
    const arrow = extensibleArrows[control.slice(1)] !== undefined;
    this.skipSpaces();
    const sqrtOptional = control === "\\sqrt" && this.peek() === "[";
    const primitiveArguments = control === "\\mathop" ||
      primitiveArgumentControlNames.has(control.slice(1)) ||
      (control === "\\sqrt" && !sqrtOptional);
    const scannedArgument = control === "\\sqrt"
      ? sqrtOptional
      : control !== "\\boxed" && control !== "\\substack" &&
        control !== "\\mathop" &&
        !Object.prototype.hasOwnProperty.call(mathClassNames, control.slice(1));
    const rejectNoexpandBoundary = control === "\\substack";
    const unstarredOperator = control === "\\operatorname@"
      ? true : control === "\\operatorname" && this.peek() !== "*";
    if (control === "\\operatorname" && this.peek() === "*") {
      tokens.push(this.take());
    } else if ((control === "\\sqrt" || control === "\\smash" || arrow) && this.peek() === "[") {
      this.copyGroup(tokens, "]", arrow, false, false, false, false, true);
    } else if (control === "\\sqrt") {
      return;
    }
    let raiseboxUnbracedSize = false;
    let genfracUnbracedSize = false;
    let wrapUnbracedFollowMacro = false;
    for (let i = 0; i < count; i++) {
      if (control === "\\raisebox" && i === 0) {
        this.skipSpaces();
        raiseboxUnbracedSize = this.peek() !== "{";
        // The hbox argument consumes one trailing size token; wrap the next macro only when none remain.
        wrapUnbracedFollowMacro = raiseboxUnbracedSize &&
          this.unbracedSizeMacroRemainder() === 0;
      }
      if (control === "\\genfrac" && i === 2) {
        this.skipSpaces();
        genfracUnbracedSize = this.peek() !== "{";
        const remainder = genfracUnbracedSize ? this.unbracedSizeMacroRemainder() : undefined;
        // Style, numerator, and denominator consume three trailing tokens; wrap when fewer remain.
        wrapUnbracedFollowMacro = remainder !== undefined && remainder <= 2;
      }
      const skipMacroWrap = ((control === "\\raisebox" && i === 1 && raiseboxUnbracedSize) ||
        (control === "\\genfrac" && i === 3 && genfracUnbracedSize)) && !wrapUnbracedFollowMacro;
      this.protectArgument(control, i, count, tokens,
        primitiveArguments, scannedArgument, rejectNoexpandBoundary, skipMacroWrap);
    }
    // AMS checks the next token before expansion. A macro that emits \limits still stacks scripts.
    if (unstarredOperator) {
      this.skipSpaces();
      if (this.peek() === "\\limits") this.take();
    }
    const pending = this.pending;
    for (let i = tokens.length - 1; i >= 0; i--) pending.push(tokens[i]!);
  }

  private restIsSingleGroup(tokens: readonly MacroToken[]): boolean {
    let first = 0;
    while (first < tokens.length && (tokens[first]!.comment !== undefined || tokens[first]!.text === " ")) {
      first++;
    }
    if (first >= tokens.length || tokens[first]!.text !== "{") return false;
    let depth = 0;
    let close = -1;
    for (let i = first; i < tokens.length; i++) {
      const text = tokens[i]!.text;
      if (text === "{") depth++;
      else if (text === "}") {
        depth--;
        if (depth === 0) {
          close = i;
          break;
        }
      }
    }
    if (close < 0) return false;
    for (let i = close + 1; i < tokens.length; i++) {
      if (tokens[i]!.comment === undefined && tokens[i]!.text !== " ") return false;
    }
    return true;
  }

  private validateShowArgumentRest(tokens: readonly MacroToken[]): void {
    let braceDepth = 0;
    let groupDepth = 0;
    let environmentDepth = 0;
    let leftDepth = 0;
    for (const token of tokens) {
      if (token.comment !== undefined) continue;
      const text = token.text;
      if (text === "{") {
        braceDepth++;
      } else if (text === "}") {
        if (braceDepth === 0) throw new Failure("Expected 'EOF', got '}'", token.position);
        braceDepth--;
      } else if (text === "\\begingroup") {
        groupDepth++;
      } else if (text === "\\endgroup") {
        if (groupDepth === 0) throw new Failure("Expected 'EOF', got '\\endgroup'", token.position);
        groupDepth--;
      } else if (text === "\\begin") {
        environmentDepth++;
      } else if (text === "\\end") {
        if (environmentDepth === 0) throw new Failure("Expected 'EOF', got '\\end'", token.position);
        environmentDepth--;
      } else if (text === "\\left") {
        leftDepth++;
      } else if (text === "\\right") {
        if (leftDepth === 0) throw new Failure("Expected 'EOF', got '\\right'", token.position);
        leftDepth--;
      } else if (text === "&" && environmentDepth === 0) {
        throw new Failure("Expected 'EOF', got '&'", token.position);
      }
    }
  }

  private arrayStretch(position: number): number {
    const stretch = this.lookup("\\arraystretch");
    if (!stretch) return 1;
    this.charge(stretch.body.length, position);
    const literal = stretch.body.map(part => typeof part === "number" ? "#" : part.text).join("").trim();
    const factor = Number(literal);
    if (stretch.prefix.length || stretch.delimiters.length || !/^\+?(\d+(?:\.\d*)?|\.\d+)$/.test(literal) ||
      !(factor > 0 && factor <= 1000)) {
      throw new Failure("Expected a positive decimal \\arraystretch up to 1000", position);
    }
    return factor;
  }

  // Expand a control through the ordinary rules, recording what the shortcut must account for.
  expandDirectly(): DirectExpansion {
    this.expandsDirectly = false;
    const { text, positions } = this.resolve(true);
    return {
      text, positions: positions!, expansions: this.expansions,
      work: 8 * MAX_SOURCE_LENGTH - this.remaining, endsInWord: ENDS_IN_WORD.test(text), source: this.source, cut: 0,
    };
  }

  resolve(recordPositions = false): {
    text: string;
    positions: PositionMap | undefined;
    tableStretches: Map<number, number> | undefined;
    emptyTextGroups: Set<number> | undefined;
    macroBraceStarts: Map<number, number> | undefined;
  } {
    let text = "";
    const positions = recordPositions ? new PositionMap() : undefined;
    let tableStretches: Map<number, number> | undefined;
    let emptyTextGroups: Set<number> | undefined;
    // KaTeX's size regex path expands a leading macro token; a first emitted
    // "{" from that expansion rejects instead of parsing as a braced group.
    let macroBraceStarts: Map<number, number> | undefined;
    let macroHead = false;
    let afterWord = false;
    let previousToken = "";
    const pending = this.pending;
    const { scopes } = this;
    while (pending.length) {
      this.dropComments();
      if (!pending.length) break;
      const token = pending.pop()!;
      const scope = scopes[this.scopeDepth]!;
      // Most tokens reach the output unchanged. Handle them before the rules for active tokens.
      if (!token.frozen && !scope.url && !this.hasNonControlMacros && !this.sizeExpansion &&
        scope.end !== "delimiter") {
        const { text: value } = token;
        const first = value.charCodeAt(0);
        const control = first === Code.Backslash;
        if (control
          ? rulesFor(value).inert && (!this.hasMacros || this.lookup(value) === undefined)
          : value.length === 1 && first !== Code.OpenBrace && first !== Code.CloseBrace &&
            first !== Code.Ampersand && first !== Code.Space && first !== Code.Dollar) {
          const textArgument = scope.pendingTextArg;
          if (textArgument !== undefined && !(textArgument.allowStar && first === Code.Star)) {
            scope.pendingTextArg = undefined;
          }
          if (afterWord && isControlWordLetter(first)) {
            text += " ";
            positions?.add(text.length - 1, token.position);
          }
          if (text.length + value.length > MAX_SOURCE_LENGTH) {
            throw new Failure("Expanded expression exceeds " + MAX_SOURCE_LENGTH + " UTF-16 code units",
              token.position);
          }
          macroHead = false;
          positions?.add(text.length, token.position);
          text += value;
          afterWord = control && isControlWordLetter(value.charCodeAt(1));
          previousToken = value;
          continue;
        }
        if (control && this.expandsDirectly && (scope.mode === "math" || scope.inlineMath)) {
          const direct = directExpansion(value);
          if (direct !== undefined && this.keepsBuiltins() && this.scopeDepth <= MAX_DEPTH - DIRECT_SCOPE_DEPTH &&
            this.expansions + direct.expansions <= MAX_EXPANSIONS && this.remaining >= direct.work &&
            text.length + direct.text.length <= MAX_SOURCE_LENGTH) {
            this.expansions += direct.expansions;
            this.remaining -= direct.work;
            scope.pendingTextArg = undefined;
            positions?.append(directPositions(direct), text.length, token.position);
            text += direct.text;
            macroHead = false;
            afterWord = direct.endsInWord;
            previousToken = "";
            continue;
          }
        }
      }
      if (token.treatAsRelax && this.currentMode() === "text") continue;
      const value = token.treatAsRelax ? "\\relax" : token.text;
      if ((value === "\\@dotsord" || value === "\\@dotsispacing") && !token.internal) {
        throw new Failure("Undefined control sequence: " + value, token.position);
      }
      if (this.inUrlContent() && (value === "\\@dotsord" || value === "\\@dotsispacing")) continue;
      const firstCode = value.charCodeAt(0);
      const backslash = firstCode === Code.Backslash;
      const rules = backslash ? rulesFor(value) : UNKNOWN_CONTROL_RULES;
      const ruleBoundary = !token.frozen && !this.inUrlContent() && previousToken === "\\rule" &&
        (value === "\\show" || value === "\\expandafter" || value === "\\noexpand");
      if (!backslash && !token.frozen && this.hasNonControlMacros) {
        const macro = this.lookup(value);
        if (macro !== undefined) {
          macroHead = true;
          this.expand(macro, token);
          continue;
        }
      }
      if (backslash && !ruleBoundary) {
        if (!token.frozen) {
          const macro = this.localScopeCount === 0
            ? (this.rootNames !== undefined ? this.rootNames.get(value) : (value === this.singleName ? this.singleMacro : undefined))
            : this.lookup(value);
          if (macro !== undefined) {
            macroHead = true;
            this.expand(macro, token);
            continue;
          }
          if (value === "\\hphantom" && this.currentMode() === "math" && hphantomMacro !== undefined) {
            macroHead = true;
            this.expand(hphantomMacro.get("\\hphantom")!, token);
            continue;
          }
          if (this.sizeExpansion) {
            const sizeMacro = sizeSpacingMacros.get(value);
            if (sizeMacro !== undefined) {
              macroHead = true;
              this.expand(sizeMacro, token);
              continue;
            }
          }
          if (this.inUrlContent()) {
            const urlSpacing = sizeSpacingMacros.get(value);
            if (urlSpacing !== undefined) {
              macroHead = true;
              this.expand(urlSpacing, token);
              continue;
            }
          }
          if (value === "\\hspace" && !token.frozen && !this.inUrlContent() &&
            (this.peek() === "\\show" || this.peek() === "\\expandafter" ||
              this.peek() === "\\noexpand")) {
            throw new Failure("Invalid size: '\\relax'", token.position);
          }
          const builtIn = rules.expands ? builtinMacros.get(value) : undefined;
          if (builtIn !== undefined) {
            macroHead = true;
            this.expand(builtIn, token);
            continue;
          }
          if (rules.special) {
            macroHead = true;
            this.expandSpecial(token);
            continue;
          }
          if (value === "\\expandafter") {
            for (let i = this.scopeDepth; i >= 1; i--) {
              if (this.scopes[i]!.textArg) this.scopes[i]!.hadAssignment = true;
            }
            macroHead = true;
            this.expandAfter();
            continue;
          }
        }
        if (value === "\\noexpand" && !ruleBoundary) {
          this.noexpand();
          for (let i = this.scopeDepth; i >= 1; i--) {
            if (this.scopes[i]!.textArg) this.scopes[i]!.hadAssignment = true;
          }
          continue;
        }
        if (!this.inUrlContent() && !ruleBoundary) {
          if ((value === "\\nonumber" || value === "\\notag") && token.fromExpansion) {
            for (let i = this.scopeDepth; i >= 1; i--) {
              if (this.scopes[i]!.textArg) this.scopes[i]!.hadAssignment = true;
            }
          }
          const { action } = rules;
          if (action !== undefined) {
            if (action === 0) {
              this.assignment(value, token.position);
              for (let i = this.scopeDepth; i >= 1; i--) {
                if (this.scopes[i]!.textArg) this.scopes[i]!.hadAssignment = true;
              }
              continue;
            }
            this.protectArguments(value, action);
            if (this.skipCurrentControl) {
              this.skipCurrentControl = false;
              continue;
            }
          }
        }
      }
      const rawTail = backslash && !this.inUrlContent() ? this.rawCommandTail(value) : null;
      let emitted = rawTail === null ? value : value + rawTail;
      if (this.inUrlContent() && rawTail === null && (value === "\\nonumber" || value === "\\notag")) {
        emitted = "\\gdef\\@eqnsw{0}";
      } else if (value === " " && this.inUrlContent()) {
        emitted = token.rawWhitespace ?? TEXT_SPACE_MARKER;
      } else if (value === " " && this.currentMode() === "text") {
        emitted = TEXT_SPACE_MARKER;
      } else if (value === "\\ " && token.fromExpansion && !this.inUrlContent() &&
        this.currentMode() === "math") {
        emitted = "\\nobreakspace";
      } else if (this.inUrlContent() && rawTail === null &&
        (value === "{" || (value === "}" && token !== this.scopes[this.scopeDepth]!.closeToken))) {
        emitted = "\\" + value;
      }

      const depth = this.scopeDepth;
      if (!this.inUrlContent()) {
        if (firstCode !== Code.OpenBrace && value !== " ") {
          const pending = this.scopes[depth]!.pendingTextArg;
          if (pending !== undefined && !(pending.allowStar && value === "*")) {
            this.scopes[depth]!.pendingTextArg = undefined;
          }
        }
        if (backslash) {
          const { textTarget } = rules;
          if (textTarget !== undefined) {
            this.scopes[depth]!.pendingTextArg = {
              target: textTarget, seen: 0, allowStar: value === "\\tag",
            };
          } else if ((value === "\\(" || value === "\\)") && this.scopes[depth]!.mode === "text") {
            this.scopes[depth]!.inlineMath = !this.scopes[depth]!.inlineMath;
          }
        } else if (firstCode === 36 && this.scopes[depth]!.mode === "text") {
          this.scopes[depth]!.inlineMath = !this.scopes[depth]!.inlineMath;
        }
      }
      const curEnd = scopes[depth]!.end;
      if (curEnd === "delimiter") {
        if (value === " ") continue;
        this.popScope();
      } else if (backslash) {
        if (!this.inUrlContent()) {
          const c1 = value.charCodeAt(1);
          if (c1 === 108 || c1 === 98 || c1 === 101 || c1 === 114 || c1 === 92 || c1 === 99) {
            if (value === "\\left" || value === "\\begin" || value === "\\begingroup") {
              this.pushScope(value === "\\left" ? "\\right" : value === "\\begin" ? "\\end" : "\\endgroup",
                token.position, undefined, false, text.length, value === "\\left");
              if (value === "\\begin") {
                const stretch = this.arrayStretch(token.position);
                if (stretch !== 1) (tableStretches ??= new Map()).set(text.length, stretch);
              }
              if (value === "\\begingroup") continue;
            } else if (value === curEnd) {
              if (value === "\\right") scopes[depth]!.end = "delimiter";
              else this.popScope();
              if (value === "\\endgroup") continue;
            } else if (value === "\\endgroup" || value === "\\right" || value === "\\end") {
              throw new Failure("Unexpected " + value, token.position);
            } else if (value === "\\\\" || value === "\\cr") {
              this.clearCurrentScope();
            }
          }
        }
      } else if (firstCode === Code.OpenBrace) {
        if (!this.inUrlContent()) {
          const pending = this.scopes[depth]!.pendingTextArg;
          if (pending === undefined) {
            this.pushScope("}", token.position, undefined, token.boundary === true, text.length,
              false, token.argumentClose, token.argSentinel === true,
              token.rejectNoexpandBoundary === true, token.urlArgument === true,
              token.urlCommentScan === true);
          } else {
            pending.seen++;
            if (pending.seen >= pending.target) {
              this.scopes[depth]!.pendingTextArg = undefined;
              this.pushScope("}", token.position, "text", true, text.length, false, token.argumentClose,
                token.argSentinel === true, token.rejectNoexpandBoundary === true,
                token.urlArgument === true, token.urlCommentScan === true);
            } else {
              this.pushScope("}", token.position, undefined, token.boundary === true, text.length,
                false, token.argumentClose, token.argSentinel === true,
                token.rejectNoexpandBoundary === true, token.urlArgument === true,
                token.urlCommentScan === true);
            }
          }
        }
      } else if (firstCode === Code.CloseBrace) {
        if (this.inUrlContent() && token !== this.scopes[depth]!.closeToken) {
          // Braces inside a URL argument are ordinary tokens, not scope boundaries.
        } else if (curEnd === "}") {
          const spilled = this.scopes[depth]!.spilled;
          const parent = depth - 1;
          if (spilled && (parent <= 0 || !this.scopes[parent]!.boundary)) {
            throw new Failure("Expected }", token.position);
          }
          if (this.scopes[depth]!.textArg && this.scopes[depth]!.hadAssignment) {
            (emptyTextGroups ??= new Set()).add(this.scopes[depth]!.outputStart);
          }
          this.popScope();
          if (spilled) this.scopes[parent]!.spilled = true;
        } else {
          throw new Failure("Unexpected }", token.position);
        }
      } else if (firstCode === Code.Ampersand) {
        if (!this.inUrlContent()) this.clearCurrentScope();
      }

      if (!this.inUrlContent() && afterWord && isControlWordLetter(firstCode)) {
        positions?.add(text.length, token.position);
        text += " ";
      }
      if (text.length + emitted.length > MAX_SOURCE_LENGTH) {
        throw new Failure("Expanded expression exceeds " + MAX_SOURCE_LENGTH + " UTF-16 code units",
          token.position);
      }
      if (macroHead && value !== " " && emitted.length > 0) {
        if (emitted.charCodeAt(0) === Code.OpenBrace) {
          macroBraceStarts ??= new Map();
          macroBraceStarts.set(text.length, text.length);
        }
        macroHead = false;
      }
      if (emitted.length > 0) positions?.add(text.length, token.position);
      text += emitted;
      // An empty raw command tail still ends in its control word.
      afterWord = (rawTail === null || rawTail === "") && backslash &&
        (isControlWordLetter(value.charCodeAt(1)) || emitted === "\\nobreakspace") &&
        !(value.startsWith("\\verb") && !isControlWordLetter(value.charCodeAt(5)));
      if (value !== " ") previousToken = value;
    }
    while (this.scopeDepth > 0 && this.scopes[this.scopeDepth]!.spilled &&
      scopes[this.scopeDepth]!.end === "}") {
      const depth = this.scopeDepth;
      if (this.scopes[depth]!.textArg && this.scopes[depth]!.hadAssignment) {
        (emptyTextGroups ??= new Set()).add(this.scopes[depth]!.outputStart);
      }
      positions?.add(text.length, this.source.length);
      text += "}";
      this.popScope();
    }
    if (this.scopeDepth !== 0) {
      throw new Failure("Expected " + scopes[this.scopeDepth]!.end, this.source.length);
    }
    positions?.add(text.length, this.source.length);
    return { text, positions, tableStretches, emptyTextGroups, macroBraceStarts };
  }
}

// Built-in macros whose math expansion depends on neither the following tokens nor the scope.
type DirectExpansion = {
  text: string; expansions: number; work: number; endsInWord: boolean;
  // Source for the token path, which computes the positions of the text from `cut` on demand.
  source: string; cut: number; positions: PositionMap | undefined;
};
// Texts of the spacing macros. Computing them would load the whole token path for the first formula.
// The numbers count expansions and work on that path.
const knownExpansions: Record<string, [string, number, number]> = {
  __proto__: null!,
  "\\;": ["\\mskip+5mu\\relax", 3, 108], "\\:": ["\\mskip+4mu\\relax", 3, 108], "\\!": ["\\mskip-3mu\\relax", 3, 108],
  "\\thinspace": ["\\mskip+3mu\\relax", 3, 108], "\\medspace": ["\\mskip+4mu\\relax", 4, 110],
  "\\thickspace": ["\\mskip+5mu\\relax", 4, 110], "\\negthinspace": ["\\mskip-3mu\\relax", 4, 110],
  "\\iff": ["\\relax\\mskip+5mu\\relax\\\uE004\\mskip+5mu\\relax", 8, 234],
  "\\implies": ["\\relax\\mskip+5mu\\relax\\\uE005\\mskip+5mu\\relax", 8, 234],
  "\\impliedby": ["\\relax\\mskip+5mu\\relax\\\uE006\\mskip+5mu\\relax", 8, 234],
};
const knownCalls: Record<string, [string, string, number, number]> = {
  __proto__: null!,
  "\\pod": ["\\allowbreak\\mathchoice{\\mkern18mu}{\\mkern8mu}{\\mkern8mu}{\\mkern8mu}(", ")", 1, 73],
  "\\pmod": ["\\allowbreak\\mathchoice{\\mkern18mu}{\\mkern8mu}{\\mkern8mu}{\\mkern8mu}({\\rm mod}\\mkern6mu", ")", 2, 127],
  "\\hspace": ["\\hskip", "\\relax", 4, 94],
  "\\bra": ["\\mathinner{\\langle{", "}\\\uE000}", 1, 15],
  "\\ket": ["\\mathinner{\\\uE000{", "}\\rangle}", 1, 15],
  "\\braket": ["\\mathinner{\\langle{", "}\\rangle}", 1, 20],
};

function known(source: string, cut: number, text: string, expansions: number, work: number): DirectExpansion {
  return { text, expansions, work, endsInWord: ENDS_IN_WORD.test(text), source, cut, positions: undefined };
}

function directPositions(direct: DirectExpansion): PositionMap {
  return direct.positions ??= new MacroExpander(direct.source).expandDirectly().positions!
    .part(direct.cut, direct.cut + direct.text.length);
}
const ENDS_IN_WORD = /\\[A-Za-z@]+$/;
const DIRECT_SCOPE_DEPTH = 8;
const directExpansions = new Map<string, DirectExpansion | undefined>();
// Spacing macros whose body needs no further expansion.
const directSpacing = lazySet(() => ["\\>", "\\quad", "\\qquad", "\\colon"]);

function directExpansion(control: string): DirectExpansion | undefined {
  if (!rulesFor(control).expands) return undefined;
  const cached = directExpansions.get(control);
  if (cached !== undefined || directExpansions.has(control)) return cached;
  const body = builtinMacroSources[control.slice(1)]!;
  const spacing = knownExpansions[control];
  let direct: DirectExpansion | undefined;
  if (spacing !== undefined) {
    direct = known(control, 0, ...spacing);
  } else if (/^\\math(?:bb|rm|it)\{(?:[A-Za-z]|\\[A-Z][a-z]+)\}$/.test(body)) {
    // The body is charged once, its braced argument once more with one extra unit.
    direct = known(control, 0, body, 1, body.length + 1 + body.length - "\\mathbb{}".length);
  } else if (directSpacing.has(control) || (/^\\[A-Za-z]+$/.test(body) && rulesFor(body).inert)) {
    direct = known(control, 0, body, 1, body.length + (control === "\\colon" ? 1 : 0));
  }
  directExpansions.set(control, direct);
  return direct;
}

// Built-in macros with one argument that they copy without looking at it.
type DirectCall = { before: DirectExpansion; after: DirectExpansion; groups: number };
const directCallNames = lazySet(() => ["\\pod", "\\pmod", "\\mod", "\\bra", "\\ket", "\\braket", "\\hspace"]);
const directCalls = new Map<string, DirectCall>();
const ARGUMENT_MARK = "\u00a7";
const directDots = lazySet(() => ["\\dots", "\\cdots", "\\dotsb", "\\dotsm", "\\dotsc", "\\dotso"]);

function directCall(control: string): DirectCall {
  let call = directCalls.get(control);
  if (call === undefined) {
    const source = control + "{" + ARGUMENT_MARK + "}";
    let parts = knownCalls[control];
    if (parts === undefined) {
      const whole = new MacroExpander(source).expandDirectly();
      const cut = whole.text.indexOf(ARGUMENT_MARK);
      parts = [whole.text.slice(0, cut), whole.text.slice(cut + 1), whole.expansions, whole.work];
    }
    const [before, after, expansions, work] = parts;
    call = {
      before: known(source, 0, before, expansions, work),
      after: known(source, before.length + 1, after, 0, 0),
      groups: before.split("{").length - before.split("}").length,
    };
    directCalls.set(control, call);
  }
  return call;
}

type SourceRange = { start: number; end: number; args: SourceRange[] | undefined; size: number };
type SourceMacro = {
  body: SourceRange;
  parameters: number;
  firstDefault: SourceRange | undefined;
  // Position of the \DeclareMathOperator that defined the macro, or -1.
  operator: number;
  star: number;
};
const enum GroupEnd { Brace, Right, Environment }
type Expansion = {
  text: string;
  positions: { at(offset: number): number } | undefined;
  tableStretches: Map<number, number> | undefined;
  emptyTextGroups: Set<number> | undefined;
  macroBraceStarts: Map<number, number> | undefined;
};

// Whether a control is directly followed by all its arguments in braces.
function hasBracedArguments(source: string, position: number, end: number, count: number): boolean {
  for (; count > 0; count--) {
    if (position >= end || source.charCodeAt(position) !== Code.OpenBrace) return false;
    position = sourceBraces[position]! + 1;
  }
  return true;
}

function dotsBefore(control: string, next: string): DirectExpansion | undefined {
  const key = control + next;
  let expansion = directExpansions.get(key);
  if (expansion !== undefined) return expansion;
  if (next.length === 1) {
    let centered = control === "\\cdots" || control === "\\dotsb" || control === "\\dotsm";
    if (control === "\\dots") centered = "+=<>-*:".includes(next);
    const spaced = ")].;".includes(next) || (next === "," && control !== "\\dots" && control !== "\\dotsc");
    expansion = known(key, 0, "\\@dotsord" + (centered ? "\\@cdots" : "\\ldots") + (spaced ? "\\mskip+3mu\\relax" : ""),
      spaced ? 4 : 3, spaced ? 91 : 6);
  } else {
    const { text, expansions, work } = new MacroExpander(key).expandDirectly();
    if (!text.endsWith(next)) return undefined;
    expansion = known(key, 0, text.slice(0, -next.length), expansions, work);
  }
  directExpansions.set(key, expansion);
  return expansion;
}

const sourceBraces = new Uint16Array(MAX_SOURCE_LENGTH + 1);
const freshNames = new Set<string>();

// Whether no built-in uses the name of a control word.
function isFreshName(control: string): boolean {
  if (freshNames.has(control)) return true;
  const name = control.slice(1);
  if (isBuiltinDefined(control) || commandKind(name) !== undefined || textControls[name] !== undefined ||
    delimiters[control] !== undefined) return false;
  rememberName(freshNames, control);
  return true;
}

// Definitions that started the last source. Their ranges and brace pairs stay valid for sources that start alike.
let preamble: {
  source: string; text: string; macros: Map<string, SourceMacro>;
  redefinesBuiltins: boolean; lastHash: number;
} | undefined;

// Only errors and adjacent text elements ask where expanded text came from. Expanding again answers them.
class SourcePositions {
  private map: PositionMap | undefined = undefined;

  constructor(private readonly source: string) {}

  at(offset: number): number {
    if (this.map === undefined) {
      this.map = new PositionMap();
      new SourceExpander(this.source, this.map).expand();
    }
    return this.map.at(offset);
  }
}

// Expands ordinary definitions and calls by copying ranges of the source instead of building tokens.
// It only accepts input that MacroExpander expands without an error, and produces the same result.
// Anything else returns undefined and takes the token path.
class SourceExpander {
  private text = "";
  private macroBraceStarts: Map<number, number> | undefined = undefined;
  private macros: Map<string, SourceMacro> | undefined = undefined;
  private sharesMacros = false;
  private readonly groups: GroupEnd[] = [];
  private lastHash = -1;
  private command: Command | undefined = undefined;
  private argumentEnd = 0;
  // Number of open groups when the outermost text argument started, or zero in math.
  private textDepth = 0;
  private afterWord = false;
  private macroHead = false;
  private dropSpaces = false;
  private redefinesBuiltins = false;
  private expansions = 0;
  // An upper bound for the work that the token path charges.
  private work = 0;

  constructor(private readonly source: string, private readonly positions?: PositionMap) {}

  expand(): Expansion | undefined {
    const { source, positions } = this;
    let start = 0;
    if (preamble === undefined || source.slice(0, preamble.source.length) !== preamble.source) {
      preamble = undefined;
    } else if (positions === undefined) {
      start = preamble.source.length;
      this.text = preamble.text;
      this.macros = preamble.macros;
      this.sharesMacros = true;
      this.redefinesBuiltins = preamble.redefinesBuiltins;
      this.lastHash = preamble.lastHash;
    }
    if (!this.matchBraces(start)) return undefined;
    start = this.definePreamble(start);
    if (start < 0 || !this.copy({ start, end: source.length, args: undefined, size: source.length }, 0) ||
      this.groups.length !== 0) return undefined;
    positions?.add(this.text.length, source.length);
    return {
      text: this.text, positions: positions ?? new SourcePositions(source), tableStretches: undefined, emptyTextGroups: undefined,
      macroBraceStarts: this.macroBraceStarts,
    };
  }

  // Stores the definitions at the start and remembers them, since formulas of one document often share them.
  private definePreamble(start: number): number {
    const { source } = this;
    const { length } = source;
    let position = start;
    for (;;) {
      const next = this.skipSpaces(position, length);
      if (source.charCodeAt(next) !== Code.Backslash) break;
      const wordEnd = this.controlEnd(next, length);
      if (wordEnd === 0) return -1;
      const control = this.command?.control ?? source.slice(next, wordEnd);
      if (this.rules(control).action !== 0 || this.macro(control) !== undefined) break;
      if (next > position) this.emitText(" ", position);
      position = this.define(control, next, this.skipSpaces(wordEnd, length), length);
      if (position < 0) return -1;
    }
    if (position > start && this.positions === undefined) {
      preamble = {
        source: source.slice(0, position), text: this.text,
        macros: this.macros!, redefinesBuiltins: this.redefinesBuiltins, lastHash: source.lastIndexOf("#", position),
      };
      this.sharesMacros = true;
    }
    return position;
  }

  private matchBraces(start: number): boolean {
    const { source } = this;
    const { length } = source;
    const open: number[] = [];
    for (let i = start; i < length; i++) {
      const code = source.charCodeAt(i);
      if (code === Code.Backslash) {
        if (++i === length || (source.charCodeAt(i) === 118 && source.startsWith("verb", i))) return false;
      } else if (code === Code.OpenBrace) {
        if (open.length === 40) return false;
        open.push(i);
      } else if (code === Code.CloseBrace) {
        if (open.length === 0) return false;
        sourceBraces[open.pop()!] = i;
      } else if (code === Code.Hash) {
        this.lastHash = i;
      } else if (code === Code.Percent || code >= 0xd800) {
        return false;
      }
    }
    return open.length === 0;
  }

  private emit(start: number, end: number): boolean {
    this.positions?.add(this.text.length, start);
    this.text += this.source.slice(start, end);
    return this.text.length <= MAX_SOURCE_LENGTH;
  }

  private emitText(text: string, position: number): void {
    this.positions?.add(this.text.length, position);
    this.text += text;
  }

  private skipSpaces(position: number, end: number): number {
    while (position < end && isRawWhitespace(this.source.charCodeAt(position))) position++;
    return position;
  }

  // End of the control sequence at a backslash, or zero for characters the token path must handle.
  // Leaves the built-in it names, when that is known, in `command`.
  private controlEnd(position: number, end: number): number {
    const { source } = this;
    let next = position + 1;
    let code = source.charCodeAt(next);
    if (!isControlWordLetter(code)) {
      this.command = code < 128 ? commandSymbols[code] : undefined;
      return next >= end || code === Code.Tab || code === Code.LineFeed || code === Code.CarriageReturn ? 0 : next + 1;
    }
    let state = 1;
    do {
      state = commandStates[state * 64 + (code & 63)]!;
      code = source.charCodeAt(++next);
    } while (isControlWordLetter(code));
    this.command = commandWords[state];
    return next;
  }

  private macro(control: string): SourceMacro | undefined {
    return this.macros !== undefined && (this.command === undefined || this.redefinesBuiltins)
      ? this.macros.get(control) : undefined;
  }

  private rules(control: string): ControlRules {
    const { command } = this;
    return command === undefined ? rulesFor(control) : command.rules ??= rulesFor(control);
  }

  private range(start: number, end: number, args: SourceRange[] | undefined): SourceRange {
    const { source } = this;
    let size = end - start;
    if (args !== undefined && start <= this.lastHash) {
      for (let i = source.indexOf("#", start); i >= 0 && i < end; i = source.indexOf("#", i + 1)) {
        size += args[source.charCodeAt(i + 1) - 49]?.size ?? 0;
      }
    }
    return { start, end, args, size };
  }

  private charge(size: number): boolean {
    this.work += size + 16;
    return this.work <= MAX_SOURCE_LENGTH * 2;
  }

  // Position of the bracket that closes the one at `position`, or -1.
  private bracketEnd(position: number, end: number, args: SourceRange[] | undefined): number {
    const { source } = this;
    for (let i = position + 1; i < end; i++) {
      const code = source.charCodeAt(i);
      if (code === Code.Backslash) i++;
      else if (code === Code.OpenBrace) i = sourceBraces[i]!;
      else if (code === Code.CloseBracket) return i;
      else if (code === Code.CloseBrace || (code === Code.Hash && args !== undefined)) return -1;
    }
    return -1;
  }

  // Copies a range, expanding its calls. False hands the whole source to the token path.
  private copy(range: SourceRange, level: number): boolean {
    const { source, groups } = this;
    const { end, args } = range;
    let i = range.start;
    // Start of the characters that still have to be copied, or -1.
    let from = -1;
    while (i < end) {
      const code = source.charCodeAt(i);
      if (this.dropSpaces) {
        if (isRawWhitespace(code)) {
          i++;
          continue;
        }
        if (code !== Code.Hash) this.dropSpaces = false;
        if (code === Code.Backslash && source.startsWith("limits", i + 1)) return false;
      }
      switch (code) {
        case Code.Space: case Code.Tab: case Code.LineFeed: case Code.CarriageReturn: {
          const next = this.skipSpaces(i + 1, end);
          if (code === Code.Space && next === i + 1 && this.textDepth === 0) {
            if (from < 0) from = i;
          } else {
            if (from >= 0 && !this.emit(from, i)) return false;
            from = -1;
            this.emitText(this.textDepth === 0 ? " " : TEXT_SPACE_MARKER, i);
          }
          this.afterWord = false;
          i = next;
          continue;
        }
        case Code.OpenBrace:
          if (groups.length >= 48) return false;
          if (this.macroHead) {
            if (from >= 0 && !this.emit(from, i)) return false;
            from = -1;
            (this.macroBraceStarts ??= new Map()).set(this.text.length, this.text.length);
          }
          groups.push(GroupEnd.Brace);
          break;
        case Code.CloseBrace:
          if (groups.pop() !== GroupEnd.Brace) return false;
          if (groups.length < this.textDepth) this.textDepth = 0;
          break;
        case Code.Ampersand:
          if (groups.length === 0) this.macros = undefined;
          break;
        case Code.Dollar:
          return false;
        case Code.Hash: {
          const argument = args?.[source.charCodeAt(i + 1) - 49];
          if (argument === undefined) return false;
          if (from >= 0 && !this.emit(from, i)) return false;
          from = -1;
          if (!this.copy(argument, level)) return false;
          i += 2;
          continue;
        }
        case Code.Backslash: {
          const wordEnd = this.controlEnd(i, end);
          if (wordEnd === 0) return false;
          const word = isControlWordLetter(source.charCodeAt(i + 1));
          const next = word ? this.skipSpaces(wordEnd, end) : wordEnd;
          const control = this.command?.control ?? source.slice(i, wordEnd);
          const macro = this.macro(control);
          if (macro !== undefined) {
            if (from >= 0 && !this.emit(from, i)) return false;
            from = -1;
            i = this.call(macro, next, range, level);
            if (i < 0) return false;
            continue;
          }
          const rules = this.rules(control);
          if (!rules.inert) {
            if (rules.special || rules.expands) {
              if (this.textDepth === 0 && rules.direct === DirectRoute.Call) {
                if (from >= 0 && !this.emit(from, i)) return false;
                from = -1;
                i = this.callDirectly(control, i, next, range, level);
                if (i < 0) return false;
                continue;
              }
              const direct = this.textDepth !== 0 || rules.direct === DirectRoute.None ? undefined
                : rules.direct === DirectRoute.Dots ? this.dotsExpansion(control, next, range, level)
                  : directExpansion(control);
              if (direct === undefined || (this.redefinesBuiltins && this.usesMacro(control))) return false;
              if (from >= 0 && !this.emit(from, i)) return false;
              from = -1;
              this.expansions += direct.expansions;
              if (this.expansions > MAX_EXPANSIONS || !this.charge(direct.work)) return false;
              this.positions?.append(directPositions(direct), this.text.length, i);
              this.text += direct.text;
              this.macroHead = false;
              this.afterWord = direct.endsInWord;
              i = next;
              continue;
            }
            if (rules.action === 0) {
              if (level !== 0 || groups.length !== 0) return false;
              if (from >= 0 && !this.emit(from, i)) return false;
              from = -1;
              i = this.define(control, i, next, end);
              if (i < 0) return false;
              continue;
            }
            if (rules.action !== undefined) {
              if (rules.inPlace && rules.textTarget === undefined && hasBracedArguments(source, next, end, rules.action)) {
                // The groups are copied like any others.
                if (!this.charge(range.size)) return false;
                if (from < 0) from = i;
                this.afterWord = word;
                this.macroHead = false;
                i = next;
                if (next > wordEnd) {
                  if (!this.emit(from, wordEnd)) return false;
                  from = -1;
                }
                continue;
              }
              if (from < 0) from = i;
              if (!this.emit(from, wordEnd)) return false;
              from = -1;
              this.afterWord = word;
              this.macroHead = false;
              i = this.copyArguments(control, rules, next, range, level);
              if (i < 0) return false;
              continue;
            }
            if (rules.textTarget !== undefined) return false;
            switch (control) {
              case "\\left":
                if (groups.length >= 48) return false;
                groups.push(GroupEnd.Right);
                break;
              case "\\begin":
                if (groups.length >= 48) return false;
                groups.push(GroupEnd.Environment);
                break;
              case "\\end":
                if (groups.pop() !== GroupEnd.Environment) return false;
                break;
              case "\\right":
                if (groups.pop() !== GroupEnd.Right || !this.isPlainToken(next, end)) return false;
                break;
              case "\\\\":
                if (groups.length === 0) this.macros = undefined;
                break;
              case "\\ ":
                if (level > 0 && this.textDepth === 0) {
                  if (from >= 0 && !this.emit(from, i)) return false;
                  from = -1;
                  this.emitText("\\nobreakspace", i);
                  this.macroHead = false;
                  this.afterWord = true;
                  i = next;
                  continue;
                }
                break;
              default:
                return false;
            }
          }
          if (from < 0) from = i;
          if (next > wordEnd) {
            if (!this.emit(from, wordEnd)) return false;
            from = -1;
          }
          this.afterWord = word;
          this.macroHead = false;
          i = next;
          continue;
        }
        default:
          if (this.afterWord && isControlWordLetter(code)) {
            if (from >= 0 && !this.emit(from, i)) return false;
            from = -1;
            this.emitText(" ", i);
          }
      }
      this.afterWord = false;
      this.macroHead = false;
      if (from < 0) from = i;
      i++;
    }
    return from < 0 || this.emit(from, end);
  }

  // Dots depend on the token that follows them.
  private dotsExpansion(control: string, position: number, range: SourceRange, level: number): DirectExpansion | undefined {
    const { source } = this;
    if (this.redefinesBuiltins) return undefined;
    // A digit stands for every token without influence on the dots.
    let next = "0";
    if (position >= range.end) {
      if (level !== 0 || range.end !== source.length) return undefined;
    } else {
      const code = source.charCodeAt(position);
      if (code === Code.Backslash) {
        const end = this.controlEnd(position, range.end);
        const name = this.command?.control;
        if (end === 0 || name === undefined) return undefined;
        if (name === "\\right") next = ")";
        else if (name !== "\\\\" && name !== "\\end") {
          if (!this.isPlainToken(position, range.end)) return undefined;
          next = name;
        }
      } else if (code === Code.Hash || code === Code.Dollar || code >= 128) return undefined;
      else if (!isControlWordLetter(code) && code !== Code.OpenBrace && code !== Code.CloseBrace && code !== Code.Ampersand) {
        next = source[position]!;
      }
    }
    return dotsBefore(control, next);
  }

  // Whether the next token is a character or control that is copied without further rules.
  private isPlainToken(position: number, end: number): boolean {
    if (position >= end) return false;
    const { source } = this;
    switch (source.charCodeAt(position)) {
      case Code.OpenBrace: case Code.CloseBrace: case Code.Ampersand: case Code.Dollar: case Code.Hash:
        return false;
      case Code.Backslash: {
        const controlEnd = this.controlEnd(position, end);
        if (controlEnd === 0) return false;
        const control = this.command?.control ?? source.slice(position, controlEnd);
        return control !== "\\relax" && this.macro(control) === undefined && this.rules(control).inert;
      }
      default:
        return true;
    }
  }

  // Copies the arguments that a built-in control protects. Returns the position after them, or -1.
  private copyArguments(
    control: string, rules: ControlRules, position: number, range: SourceRange, level: number,
  ): number {
    const { source } = this;
    const { end, args } = range;
    const { textTarget } = rules;
    if (position >= end || source.charCodeAt(position) === Code.Hash) return -1;
    let star = false;
    switch (control) {
      case "\\hphantom": case "\\raisebox": case "\\genfrac": case "\\url": case "\\href":
        return -1;
      case "\\operatorname":
        star = source.charCodeAt(position) === Code.Star;
        if (star) {
          if (!this.copy(this.range(position, position + 1, undefined), level)) return -1;
          position++;
        }
        break;
      case "\\sqrt": case "\\smash":
        if (source.charCodeAt(position) === Code.OpenBracket) {
          const close = this.bracketEnd(position, end, args);
          if (close < 0 || !this.charge(close - position) ||
            !this.copy(this.range(position, close + 1, args), level)) return -1;
          position = close + 1;
        } else if (control === "\\sqrt") return position;
        break;
      case "\\mathop":
        return position;
      default:
        if (rules.mathClass) return position;
        if (rules.arrow && source.charCodeAt(position) === Code.OpenBracket) return -1;
        if (textTarget !== undefined && textTarget !== 1) return -1;
    }
    for (let count = rules.action!; count > 0; count--) {
      position = this.skipSpaces(position, end);
      if (position < end && source.charCodeAt(position) === Code.OpenBrace) {
        const group = this.range(position, sourceBraces[position]! + 1, args);
        if (!this.charge(group.size)) return -1;
        if (textTarget !== undefined && this.textDepth === 0) this.textDepth = this.groups.length + 1;
        if (!this.copy(group, level)) return -1;
        position = group.end;
        continue;
      }
      if (textTarget !== undefined || !this.isPlainToken(position, end)) return -1;
      const next = source.charCodeAt(position) === Code.Backslash ? this.controlEnd(position, end) : position + 1;
      if (!this.copy(this.range(position, next, undefined), level)) return -1;
      position = next > position + 2 ? this.skipSpaces(next, end) : next;
    }
    if (control === "\\operatorname@" || (control === "\\operatorname" && !star)) this.dropSpaces = true;
    return position;
  }

  private callDirectly(control: string, start: number, position: number, range: SourceRange, level: number): number {
    const { source, groups } = this;
    if (this.redefinesBuiltins || (control === "\\hspace" && source.charCodeAt(position) === Code.Star)) return -1;
    const { before, after, groups: opened } = directCall(control);
    const replacesBars = specialMacroNames.has(control);
    if (replacesBars && source.includes("|")) return -1;
    position = this.skipSpaces(position, range.end);
    if (position >= range.end) return -1;
    const argument = this.argument(position, range);
    if (argument === undefined || groups.length + opened >= 48) return -1;
    this.expansions += before.expansions;
    if (this.expansions > MAX_EXPANSIONS || !this.charge(before.work + argument.size * 4)) return -1;
    this.positions?.append(directPositions(before), this.text.length, start);
    this.text += before.text;
    this.macroHead = false;
    this.afterWord = before.endsInWord;
    for (let i = 0; i < opened; i++) groups.push(GroupEnd.Brace);
    position = this.argumentEnd;
    if (!this.copy(argument, replacesBars ? level : level + 1)) return -1;
    for (let i = 0; i < opened; i++) if (groups.pop() !== GroupEnd.Brace) return -1;
    if (after.text === "") return position;
    this.dropSpaces = false;
    this.positions?.append(directPositions(after), this.text.length, start);
    this.text += after.text;
    this.macroHead = false;
    this.afterWord = after.endsInWord;
    return position;
  }

  // The argument at a position that is not a space. Its end goes to `argumentEnd`.
  private argument(position: number, range: SourceRange): SourceRange | undefined {
    const { source } = this;
    const code = source.charCodeAt(position);
    if (code === Code.OpenBrace) {
      const close = sourceBraces[position]!;
      this.argumentEnd = close + 1;
      return this.range(position + 1, close, range.args);
    }
    if (code === Code.Backslash) {
      const next = this.controlEnd(position, range.end);
      if (next === 0) return undefined;
      this.argumentEnd = isControlWordLetter(source.charCodeAt(position + 1)) ? this.skipSpaces(next, range.end) : next;
      return this.range(position, next, undefined);
    }
    if (code === Code.CloseBrace || code === Code.Hash) return undefined;
    this.argumentEnd = position + 1;
    return this.range(position, position + 1, undefined);
  }

  // Reads the arguments of a call and copies its body. Returns the position after the call, or -1.
  private call(macro: SourceMacro, position: number, range: SourceRange, level: number): number {
    if (++this.expansions > MAX_EXPANSIONS || level >= 40) return -1;
    const { source } = this;
    const { end } = range;
    let args: SourceRange[] | undefined;
    for (let index = 0; index < macro.parameters; index++) {
      position = this.skipSpaces(position, end);
      if (position >= end) return -1;
      const code = source.charCodeAt(position);
      args ??= [];
      if (index === 0 && macro.firstDefault !== undefined) {
        if (code === Code.OpenBracket) {
          const close = this.bracketEnd(position, end, range.args);
          if (close < 0) return -1;
          args.push(this.optionRange(position, close, range.args));
          position = close + 1;
        } else if (code === Code.Hash) return -1;
        else args.push(macro.firstDefault);
      } else {
        const argument = this.argument(position, range);
        if (argument === undefined) return -1;
        args.push(argument);
        position = this.argumentEnd;
      }
    }
    this.macroHead = true;
    const body = args === undefined ? macro.body : this.range(macro.body.start, macro.body.end, args);
    if (!this.charge(body.size)) return -1;
    if (macro.operator < 0) return this.copy(body, level + 1) ? position : -1;
    if (this.groups.length >= 48 || this.redefinesBuiltins) return -1;
    this.emitText("\\operatorname", macro.operator);
    if (macro.star >= 0) this.emitText("*", macro.star);
    this.emitText("{", macro.operator);
    this.macroHead = false;
    this.afterWord = false;
    this.groups.push(GroupEnd.Brace);
    if (!this.copy(body, level + 1) || this.groups.pop() !== GroupEnd.Brace) return -1;
    this.emitText("}", macro.operator);
    this.macroHead = false;
    this.afterWord = false;
    this.dropSpaces = macro.star < 0;
    return position;
  }

  private optionRange(open: number, close: number, args: SourceRange[] | undefined): SourceRange {
    const start = open + 1;
    return this.source.charCodeAt(start) === Code.OpenBrace && sourceBraces[start] === close - 1
      ? this.range(start + 1, close - 1, args) : this.range(start, close, args);
  }

  // Stores a definition. Returns the position after it, or -1.
  private define(control: string, start: number, position: number, end: number): number {
    const { source } = this;
    const operator = control === "\\DeclareMathOperator";
    const primitive = control === "\\def" || control === "\\gdef";
    if (!operator && !primitive && control !== "\\newcommand" && control !== "\\renewcommand" &&
      control !== "\\providecommand") return -1;
    let star = -1;
    if (operator && source.charCodeAt(position) === Code.Star) {
      star = position;
      position = this.skipSpaces(position + 1, end);
    }
    const group = !primitive && source.charCodeAt(position) === Code.OpenBrace ? position : -1;
    if (group >= 0) position++;
    if (source.charCodeAt(position) !== Code.Backslash || !isControlWordLetter(source.charCodeAt(position + 1))) return -1;
    const nameEnd = this.controlEnd(position, end);
    const name = source.slice(position, nameEnd);
    position = this.skipSpaces(nameEnd, end);
    if (group >= 0) {
      if (position !== sourceBraces[group]) return -1;
      position++;
    }
    let defined = this.macros?.has(name) === true;
    if (!defined && !isFreshName(name)) {
      if (name === "\\arraystretch") return -1;
      this.redefinesBuiltins = true;
      defined = isBuiltinDefined(name);
    }
    if (!primitive && defined !== (control === "\\renewcommand")) return -1;
    let parameters = 0;
    let firstDefault: SourceRange | undefined;
    if (primitive) {
      while (source.charCodeAt(position) === Code.Hash) {
        if (parameters === 9 || source.charCodeAt(position + 1) !== 49 + parameters) return -1;
        parameters++;
        position += 2;
      }
    } else {
      position = this.skipSpaces(position, end);
      if (!operator && source.charCodeAt(position) === Code.OpenBracket) {
        parameters = source.charCodeAt(position + 1) - 48;
        if (!(parameters >= 0 && parameters <= 9) || source.charCodeAt(position + 2) !== Code.CloseBracket) return -1;
        position = this.skipSpaces(position + 3, end);
        if (parameters > 0 && source.charCodeAt(position) === Code.OpenBracket) {
          const close = this.bracketEnd(position, end, undefined);
          if (close < 0) return -1;
          firstDefault = this.optionRange(position, close, undefined);
          if (this.hasHash(firstDefault)) return -1;
          position = this.skipSpaces(close + 1, end);
        }
      }
    }
    if (source.charCodeAt(position) !== Code.OpenBrace) return -1;
    const body = this.range(position + 1, sourceBraces[position]!, undefined);
    if (parameters === 0 ? this.hasHash(body) : !this.hasValidParameters(body, parameters)) return -1;
    if (this.sharesMacros) {
      this.macros = new Map(this.macros);
      this.sharesMacros = false;
    }
    (this.macros ??= new Map()).set(name, { body, parameters, firstDefault, operator: operator ? start : -1, star });
    return body.end + 1;
  }

  // Whether the expansion of a built-in macro reaches a name that the source has redefined.
  private usesMacro(control: string): boolean {
    if (this.macros?.has(control)) return true;
    const body = builtinMacroSources[control.slice(1)];
    return body !== undefined && (body.match(/\\(?:[A-Za-z@]+|[^])/g) ?? []).some((name) => this.usesMacro(name));
  }

  private hasHash({ start, end }: SourceRange): boolean {
    if (start > this.lastHash) return false;
    const hash = this.source.indexOf("#", start);
    return hash >= 0 && hash < end;
  }

  private hasValidParameters({ start, end }: SourceRange, parameters: number): boolean {
    const { source } = this;
    for (let i = source.indexOf("#", start); i >= 0 && i < end; i = source.indexOf("#", i + 2)) {
      const digit = source.charCodeAt(i + 1) - 48;
      if (!(digit >= 1 && digit <= parameters) || source.charCodeAt(i - 1) === Code.Backslash) return false;
    }
    return true;
  }
}

type KaTeXToken = { text: string; start: number; end: number };

function katexTokenAt(source: string, position: number): KaTeXToken | undefined {
  const length = source.length;
  let p = position;
  for (;;) {
    if (p >= length) return undefined;
    const code = source.charCodeAt(p);
    if (code === Code.Percent) {
      p++;
      while (p < length) {
        const next = source.charCodeAt(p);
        p++;
        if (next === Code.LineFeed) break;
      }
      continue;
    }
    if (isSpace(code) || code === TEXT_SPACE_MARKER_CODE || code === SHOW_SPACE_MARKER_CODE) {
      const start = p;
      do {
        p++;
      } while (p < length && (isSpace(source.charCodeAt(p)) ||
        source.charCodeAt(p) === TEXT_SPACE_MARKER_CODE ||
        source.charCodeAt(p) === SHOW_SPACE_MARKER_CODE));
      return { text: " ", start, end: p };
    }
    if (code === Code.Backslash) {
      const start = p;
      let end = p + 1;
      if (end >= length) return { text: "\\", start, end };
      const next = source.charCodeAt(end);
      if (isControlWordLetter(next)) {
        do {
          end++;
        } while (end < length && isControlWordLetter(source.charCodeAt(end)));
        const textEnd = end;
        while (end < length && (isSpace(source.charCodeAt(end)) ||
          source.charCodeAt(end) === TEXT_SPACE_MARKER_CODE ||
          source.charCodeAt(end) === SHOW_SPACE_MARKER_CODE)) end++;
        return { text: source.slice(start, textEnd), start, end };
      }
      if (isSpace(next) || next === TEXT_SPACE_MARKER_CODE || next === SHOW_SPACE_MARKER_CODE) {
        do {
          end++;
        } while (end < length && (isSpace(source.charCodeAt(end)) ||
          source.charCodeAt(end) === TEXT_SPACE_MARKER_CODE ||
          source.charCodeAt(end) === SHOW_SPACE_MARKER_CODE));
        return { text: "\\ ", start, end };
      }
      const point = source.codePointAt(end)!;
      end += point > 0xffff ? 2 : 1;
      return { text: source.slice(start, end), start, end };
    }
    const point = source.codePointAt(p)!;
    let end = p + (point > 0xffff ? 2 : 1);
    while (end < length) {
      const mark = source.charCodeAt(end);
      if (mark < 0x0300 || mark > 0x036f) break;
      end++;
    }
    return { text: source.slice(p, end), start: p, end };
  }
}

// KaTeX expands spacing macros before an unbraced size regex checks tokens.
const sizeSpacingMathExpansion: Record<string, readonly string[] | undefined> = {
  __proto__: null!,
    "\\,": ["\\mskip", "+", "3", "m", "u", "\\relax"],
    "\\thinspace": ["\\mskip", "+", "3", "m", "u", "\\relax"],
    "\\:": ["\\mskip", "+", "4", "m", "u", "\\relax"],
    "\\medspace": ["\\mskip", "+", "4", "m", "u", "\\relax"],
    "\\;": ["\\mskip", "+", "5", "m", "u", "\\relax"],
    "\\thickspace": ["\\mskip", "+", "5", "m", "u", "\\relax"],
    "\\!": ["\\mskip", "-", "3", "m", "u", "\\relax"],
    "\\negthinspace": ["\\mskip", "-", "3", "m", "u", "\\relax"],
    "\\negmedspace": ["\\mskip", "-", "4", "m", "u", "\\relax"],
    "\\negthickspace": ["\\mskip", "-", "5", "m", "u", "\\relax"],
    "\\>": ["\\mskip", "{", "4", "m", "u", "}"],
    "\\enspace": ["\\kern", ".", "5", "e", "m", " "],
    "\\enskip": ["\\hskip", ".", "5", "e", "m", "\\relax"],
    "\\quad": ["\\hskip", "1", "e", "m", "\\relax"],
    "\\qquad": ["\\hskip", "2", "e", "m", "\\relax"],
};
const sizeSpacingTextExpansion: Record<string, readonly string[] | undefined> = {
  __proto__: null!,
    "\\,": ["\\kern", "+", ".", "1", "6", "6", "7", "e", "m", "\\relax"],
    "\\thinspace": ["\\kern", "+", ".", "1", "6", "6", "7", "e", "m", "\\relax"],
    "\\:": ["\\kern", "+", ".", "2", "2", "2", "2", "e", "m", "\\relax"],
    "\\medspace": ["\\kern", "+", ".", "2", "2", "2", "2", "e", "m", "\\relax"],
    "\\;": ["\\kern", "+", ".", "2", "7", "7", "7", "e", "m", "\\relax"],
    "\\thickspace": ["\\kern", "+", ".", "2", "7", "7", "7", "e", "m", "\\relax"],
    "\\!": ["\\kern", "-", ".", "1", "6", "6", "7", "e", "m", "\\relax"],
    "\\negthinspace": ["\\kern", "-", ".", "1", "6", "6", "7", "e", "m", "\\relax"],
    "\\negmedspace": ["\\kern", "-", ".", "2", "2", "2", "2", "e", "m", "\\relax"],
    "\\negthickspace": ["\\kern", "-", ".", "2", "7", "7", "e", "m", "\\relax"],
    "\\>": ["\\mskip", "{", "4", "m", "u", "}"],
    "\\enspace": ["\\kern", ".", "5", "e", "m", " "],
    "\\enskip": ["\\hskip", ".", "5", "e", "m", "\\relax"],
    "\\quad": ["\\hskip", "1", "e", "m", "\\relax"],
    "\\qquad": ["\\hskip", "2", "e", "m", "\\relax"],
};

class KaTeXArgumentStream {
  private readonly stack: KaTeXToken[] = [];
  private cached: KaTeXToken | null = null;
  position: number;

  constructor(private readonly source: string, position: number, private readonly textMode = false) {
    this.position = position;
  }

  private lex(): KaTeXToken {
    const token = katexTokenAt(this.source, this.position);
    if (token === undefined) {
      const end = this.source.length;
      return { text: "EOF", start: end, end };
    }
    this.position = token.end;
    return token;
  }

  private futureGullet(): KaTeXToken {
    if (this.stack.length === 0) this.stack.push(this.lex());
    return this.stack[this.stack.length - 1]!;
  }

  private popGullet(): KaTeXToken {
    this.futureGullet();
    return this.stack.pop()!;
  }

  private pushForward(tokens: readonly KaTeXToken[]): void {
    for (let i = tokens.length - 1; i >= 0; i--) this.stack.push(tokens[i]!);
  }

  private consumeSpaces(): void {
    for (;;) {
      const token = this.futureGullet();
      if (token.text !== " ") break;
      this.stack.pop();
    }
  }

  private nextExpanded(): KaTeXToken {
    for (;;) {
      const token = this.stack.length ? this.stack.pop()! : this.lex();
      if (token.text.charCodeAt(0) === Code.Backslash) {
        const expansion = (this.textMode ? sizeSpacingTextExpansion : sizeSpacingMathExpansion)[token.text];
        if (expansion !== undefined) {
          for (let i = expansion.length - 1; i >= 0; i--) {
            this.stack.push({ text: expansion[i]!, start: token.start, end: token.end });
          }
          continue;
        }
      }
      return token;
    }
  }

  private fetch(): KaTeXToken {
    if (this.cached !== null) return this.cached;
    this.cached = this.nextExpanded();
    return this.cached;
  }

  private consume(): void {
    this.cached = null;
  }

  private consumeArg(): { tokens: KaTeXToken[]; start: KaTeXToken; end: KaTeXToken } {
    this.consumeSpaces();
    const start = this.futureGullet();
    const tokens: KaTeXToken[] = [];
    let depth = 0;
    let token: KaTeXToken;
    do {
      token = this.popGullet();
      tokens.push(token);
      if (token.text === "{") {
        depth++;
      } else if (token.text === "}") {
        depth--;
        if (depth === -1) throw new Failure("Extra }", token.start);
      } else if (token.text === "EOF") {
        throw new Failure("Unexpected end of input in a macro argument, expected '}'", token.start);
      }
    } while (depth !== 0);
    if (start.text === "{" && tokens[tokens.length - 1]!.text === "}") {
      tokens.pop();
      tokens.shift();
    }
    return { tokens, start, end: token };
  }

  private consumeDelimitedArg(delims: readonly string[]): {
    tokens: KaTeXToken[]; start: KaTeXToken; end: KaTeXToken;
  } {
    const start = this.futureGullet();
    const tokens: KaTeXToken[] = [];
    let depth = 0;
    let match = 0;
    let token: KaTeXToken;
    do {
      token = this.popGullet();
      tokens.push(token);
      if (token.text === "{") {
        depth++;
      } else if (token.text === "}") {
        depth--;
        if (depth === -1) throw new Failure("Extra }", token.start);
      } else if (token.text === "EOF") {
        throw new Failure("Unexpected end of input in a macro argument, expected '" +
          (delims[match] ?? "}") + "'", token.start);
      }
      if ((depth === 0 || (depth === 1 && delims[match] === "{")) &&
        token.text === delims[match]) {
        match++;
        if (match === delims.length) {
          tokens.splice(-match, match);
          break;
        }
      } else {
        match = 0;
      }
    } while (true);
    if (start.text === "{" && tokens[tokens.length - 1]?.text === "}") {
      tokens.pop();
      tokens.shift();
    }
    return { tokens, start, end: token };
  }

  private scanArgument(optional: boolean): { token: KaTeXToken; tokens: KaTeXToken[] } | null {
    if (optional) {
      this.consumeSpaces();
      if (this.futureGullet().text !== "[") return null;
      const start = this.popGullet();
      const { tokens, end } = this.consumeDelimitedArg(["]"]);
      this.stack.push({ text: "EOF", start: end.start, end: end.end });
      this.pushForward(tokens);
      return { token: { text: "", start: start.start, end: end.end }, tokens };
    }
    const { tokens, start, end } = this.consumeArg();
    this.stack.push({ text: "EOF", start: end.start, end: end.end });
    this.pushForward(tokens);
    return { token: { text: "", start: start.start, end: end.end }, tokens };
  }

  private parseStringGroup(optional: boolean): { text: string; token: KaTeXToken } | null {
    const arg = this.scanArgument(optional);
    if (arg === null) return null;
    let text = "";
    for (;;) {
      const next = this.fetch();
      if (next.text === "EOF") break;
      text += next.text;
      this.consume();
    }
    this.consume();
    return { text, token: { ...arg.token, text } };
  }

  private parseRegexGroup(regex: RegExp): { text: string; token: KaTeXToken } {
    const first = this.fetch();
    let last = first;
    let text = "";
    for (;;) {
      const next = this.fetch();
      if (next.text === "EOF") break;
      if (!regex.test(text + next.text)) break;
      last = next;
      text += last.text;
      this.consume();
    }
    if (text === "") throw new Failure("Invalid size: '" + first.text + "'", first.start);
    return { text, token: { text, start: first.start, end: last.end } };
  }

  parseSizeGroup(optional: boolean): {
    number: number; unit: string; blank: boolean; token: KaTeXToken;
  } | null {
    this.consumeSpaces();
    let res: { text: string; token: KaTeXToken } | null;
    if (!optional && this.futureGullet().text !== "{") {
      res = this.parseRegexGroup(/^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/);
    } else {
      res = this.parseStringGroup(optional);
    }
    if (res === null) return null;
    let text = res.text;
    let blank = false;
    if (!optional && text.length === 0) {
      text = "0pt";
      blank = true;
    }
    const match = /([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/.exec(text);
    if (!match) throw new Failure("Invalid size: '" + text + "'", res.token.start);
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid unit: '" + unit + "'", res.token.start);
    }
    return {
      number: Number((match[1] ?? "") + match[2]!), unit, blank, token: { ...res.token, text },
    };
  }

  takeArgumentTokens(): KaTeXToken[] | null {
    const cached = this.cached !== null && this.cached.text !== "EOF" ? this.cached : undefined;
    const arg = this.scanArgument(false);
    if (arg === null) return null;
    this.cached = null;
    for (let i = 0; i < arg.tokens.length; i++) this.popGullet();
    this.popGullet();
    const tokens: KaTeXToken[] = [];
    if (cached !== undefined) tokens.push(cached);
    tokens.push(...arg.tokens);
    return tokens;
  }

  remainingPosition(): number {
    let position = this.position;
    if (this.cached !== null && this.cached.text !== "EOF") {
      position = Math.min(position, this.cached.start);
    }
    for (const token of this.stack) {
      if (token.text !== "EOF") position = Math.min(position, token.start);
    }
    return position;
  }
}

type RowTagState = { auto: boolean; manual: boolean; notag: boolean };

class Parser {
  private position = 0;
  private remainingTableSlots = MAX_TABLE_SLOTS;
  private lastStyleChoice = -1;
  private fractionStarts?: Set<number>;
  private mathPeriodOrd = false;
  private fenceDepth = 0;
  private singleRowCell = false;
  // Empty text groups keep an empty mrow inside operator labels and accent bases.
  private emptyTextMrowDepth = 0;
  private genfracStyleParsing = false;
  private sizeCategory: number | undefined = undefined;
  private spacingStyle: MathStyle | undefined = undefined;
  private sizeSpaceStarts: Set<number> | undefined = undefined;
  private scannedArgumentDepth = 0;
  private localMacroBraceStarts: Map<number, number> | undefined = undefined;
  private readonly tagContexts: RowTagState[] = [];
  private topTag: string | undefined;
  // Shape of the list or fence read last. A negative value asks readers to scan its markup.
  private listShape = 0;
  // The first pass over a source stops at its first macro. Returning from the outermost list is faster than throwing.
  private defersExpansion = false;
  private needsExpansion = false;
  // An item that readPlainRun read but could not append, because it may merge with its neighbors.
  private runItem: string | undefined = undefined;
  private runItemShape = 0;
  private runItemStart = 0;
  // Start of a text element that ended the last run, or -1.
  private runText = -1;

  constructor(
    private readonly source: string,
    private readonly expansion?: Expansion,
    private readonly displayMode = false,
    private readonly trust: boolean | TrustFunction = false,
    private readonly preExpanded = false,
  ) {}

  parse(style: MathStyle): string {
    if (startsWithExpansion(this.source)) {
      return this.parseExpanded(style);
    }
    // A trust function must not be asked twice.
    if (macroSearches > 0 && typeof this.trust !== "function") {
      macroSearches--;
      if (this.reachesMacro()) {
        macroSearches = MACRO_SEARCHES;
        try {
          return this.parseExpanded(style);
        } catch (error) {
          if (!isFailure(error)) throw error;
          // The first pass may find another error before the macro.
        }
      }
    }
    this.defersExpansion = true;
    try {
      const body = this.readExpression(style);
      if (!this.needsExpansion) return body;
    } catch (error) {
      if (error !== NEEDS_EXPANSION) throw error;
    }
    macroSearches = MACRO_SEARCHES;
    return this.parseExpanded(style);
  }
  // Whether the first pass would certainly stop at a macro, unless it fails before. Leaving the parser
  // from inside its groups costs more than this search.
  private reachesMacro(): boolean {
    const { source } = this;
    let delimiter = false;
    for (let i = source.indexOf("\\"); i >= 0; i = source.indexOf("\\", i)) {
      let code = source.charCodeAt(++i);
      let command: Command | undefined;
      if (isControlWordLetter(code)) {
        let state = 1;
        do {
          state = commandStates[state * 64 + (code & 63)]!;
          code = source.charCodeAt(++i);
        } while (isControlWordLetter(code));
        command = commandWords[state];
      } else {
        command = commandSymbols[code];
        i++;
      }
      if (command === undefined) return false;
      const { prefix } = command;
      if (prefix === Prefix.Macro) {
        const comment = source.indexOf("%");
        return !delimiter && (comment < 0 || comment > i);
      }
      if (prefix === Prefix.Other) return false;
      delimiter = prefix === Prefix.Delimiter;
      if (prefix === Prefix.Break) {
        // A size may contain the macro, which the first pass rejects.
        let next = i;
        while (isSpace(source.charCodeAt(next))) next++;
        code = source.charCodeAt(next);
        if (code === Code.OpenBracket || code === Code.Star) return false;
      }
      if (prefix === Prefix.Label) {
        if (code !== Code.OpenBrace) return false;
        while (code !== Code.CloseBrace) {
          code = source.charCodeAt(++i);
          if (!(isLetter(code) || code === Code.Space || code === Code.CloseBrace)) return false;
        }
      }
    }
    return false;
  }

  private parseExpanded(style: MathStyle): string {
    const expansion = new SourceExpander(this.source).expand() ?? new MacroExpander(this.source).resolve(true);
    try {
      return new Parser(expansion.text, expansion, this.displayMode, this.trust, true).readExpression(style);
    } catch (error) {
      if (isFailure(error)) {
        error.position = expansion.positions!.at(error.position);
      }
      throw error;
    }
  }

  private readExpression(style: MathStyle): string {
    let body = this.readList(End.Source, 0, "", style);
    // An infix operator changes the style of its already parsed numerator.
    // Replay once if a numerator chose markup based on the original style.
    if (this.fractionStarts && !this.needsExpansion) {
      this.position = 0;
      this.lastStyleChoice = -1;
      this.remainingTableSlots = MAX_TABLE_SLOTS;
      this.singleRowCell = false;
      this.tagContexts.length = 0;
      this.topTag = undefined;
      body = this.readList(End.Source, 0, "", style);
    }
    if (this.topTag === undefined) return body;
    return '<mtable width="100%"><mtr><mtd width="50%"></mtd><mtd>' + body +
      '</mtd><mtd width="50%"></mtd><mtd>' + this.topTag + "</mtd></mtr></mtable>";
  }

  private usesOrdinaryDot(): boolean {
    return this.preExpanded || this.mathPeriodOrd;
  }

  private skipComment(): void {
    const { source } = this;
    while (this.position < source.length) {
      const code = source.charCodeAt(this.position);
      if (code === Code.LineFeed) break;
      this.position++;
    }
  }

  private skipUrlSpace(): number {
    const { source } = this;
    let position = this.position;
    let code = source.charCodeAt(position);
    while (position < source.length) {
      if (code === Code.Space || code === Code.Tab || code === Code.LineFeed ||
        code === Code.CarriageReturn || code === TEXT_SPACE_MARKER_CODE) {
        position++;
        code = source.charCodeAt(position);
      } else {
        break;
      }
    }
    this.position = position;
    return position < source.length ? code : End.Source;
  }

  private skipSpace(): number {
    const { source } = this;
    let position = this.position;
    let code = source.charCodeAt(position);
    if (code > Code.Percent && code !== TEXT_SPACE_MARKER_CODE) return code;
    const length = source.length;
    while (position < length) {
      if (code === Code.Space || code === Code.Tab || code === Code.LineFeed ||
        code === Code.CarriageReturn || code === TEXT_SPACE_MARKER_CODE) {
        position++;
        code = source.charCodeAt(position);
      } else if (code === Code.Percent) {
        this.position = position + 1;
        this.skipComment();
        position = this.position;
        code = source.charCodeAt(position);
      } else {
        break;
      }
    }
    this.position = position;
    return position < length ? code : End.Source;
  }

  private readControlName(): string {
    const { source, position: start } = this;
    let code = source.charCodeAt(start);
    if (code !== code) throw new Failure("Expected a control sequence", start - 1);
    let end = start + 1;
    if (isControlWordLetter(code)) {
      code = source.charCodeAt(end);
      while (isControlWordLetter(code)) code = source.charCodeAt(++end);
    } else if (code === Code.Space || code === Code.Tab || code === Code.LineFeed ||
      code === Code.CarriageReturn) {
      this.position = code === Code.CarriageReturn && source.charCodeAt(end) === Code.LineFeed
        ? end + 1
        : end;
      return " ";
    }
    this.position = end;
    return source.slice(start, end);
  }

  private readKnownCommand(): Command | undefined {
    const { source, position: start } = this;
    let code = source.charCodeAt(start);
    if (!isControlWordLetter(code)) {
      const name = this.readControlName();
      return commandSymbols[name.charCodeAt(0)] ?? learnCommand(name);
    }
    let state = 1;
    let end = start;
    do {
      state = commandStates[state * 64 + (code & 63)]!;
      code = source.charCodeAt(++end);
    } while (isControlWordLetter(code));
    this.position = end;
    return commandWords[state] ?? learnCommand(source.slice(start, end));
  }

  private atControl(name: string): boolean {
    return this.source.startsWith(name, this.position + 1) &&
      !isControlWordLetter(this.source.charCodeAt(this.position + 1 + name.length));
  }

  private checkDepth(depth: number): void {
    if (depth > MAX_DEPTH) {
      throw new Failure("Expression nesting exceeds " + MAX_DEPTH, this.position);
    }
  }

  private readList(end: End, depth: number, font: MathFont, outerStyle: MathStyle, part?: "denominator"): string {
    if (this.fractionStarts?.has(this.position)) {
      const previousSpacingStyle = this.spacingStyle;
      if (previousSpacingStyle === undefined) this.spacingStyle = outerStyle;
      try {
        return this.readListItems(end, depth, font, outerStyle, part, fractionStyle(outerStyle));
      } finally {
        this.spacingStyle = previousSpacingStyle;
      }
    }
    return this.readListItems(end, depth, font, outerStyle, part, outerStyle);
  }

  // Most lists are one plain run up to their closing token.
  private readListItems(
    end: End, depth: number, font: MathFont, outerStyle: MathStyle, part: "denominator" | undefined, style: MathStyle,
  ): string {
    this.checkDepth(depth);
    const { source, position: start } = this;
    const closing = end === End.Stack ? Code.CloseBrace : end;
    let code = source.charCodeAt(start);
    if (!(code > Code.Percent)) code = this.skipSpace();
    let body = "";
    this.listShape = 0;
    if (font === "" && runKinds[code]! > 0) {
      body = this.readPlainRun(body, code, closing, depth, style);
      if (this.runItem === undefined) {
        code = source.charCodeAt(this.position);
        if (code === closing && this.position < source.length) {
          if (end > End.Cell) this.position++;
          return this.finishList(body, this.listShape, 0, undefined, undefined, undefined);
        }
        if (this.position >= source.length && (end === End.Source || end === End.Cell)) {
          return this.finishList(body, this.listShape, 0, undefined, undefined, undefined);
        }
      }
    }
    return this.readListCore(end, depth, font, outerStyle, part, style, start, body);
  }

  private readListCore(
    end: End, depth: number, font: MathFont, outerStyle: MathStyle, part: "denominator" | undefined, style: MathStyle,
    start: number, body: string,
  ): string {
    const { source } = this;
    const closing = end === End.Stack ? Code.CloseBrace : end;
    const stopAtControl = end <= End.Cell;
    let pendingNot = 0;
    const { preExpanded } = this;
    const { listAtoms } = fontTable(font);
    let shape = this.listShape;
    let blockedStarts: Set<number> | undefined;
    let isolatedStarts: Set<number> | undefined;
    let leadingDotStarts: Set<number> | undefined;
    let previousTextStart = body === "" ? -1 : this.runText;
    let previousTextPresent = previousTextStart >= 0;
    let previousTextMergeable = previousTextPresent;
    let previousTextUrl = false;
    let code = source.charCodeAt(this.position);
    if (!(code > Code.Percent)) code = this.skipSpace();
    while (this.position < source.length || this.runItem !== undefined) {
      const { runItem } = this;
      if (runItem !== undefined) {
        // The run stopped after reading this item.
      } else if (code === SHOW_SPACE_MARKER_CODE || code === TEXT_SPACE_MARKER_CODE) {
        this.position++;
        code = this.source.charCodeAt(this.position);
        if (!(code > Code.Percent)) code = this.skipSpace();
        continue;
      } else if (code === closing) {
        if (!stopAtControl) this.position++;
        return this.finishList(body, shape, pendingNot, blockedStarts, isolatedStarts, leadingDotStarts);
      } else if (stopAtControl && code === Code.Backslash) {
        const next = source.charCodeAt(this.position + 1);
        if (end === End.Fence) {
          if (next === 114 && this.atControl("right")) {
            this.position += 6;
            return this.finishList(body, shape, pendingNot, blockedStarts, isolatedStarts, leadingDotStarts);
          }
        } else if (end === End.Cell && this.singleRowCell) {
          if (next === 101 && this.atControl("end")) {
            return this.finishList(body, shape, pendingNot, blockedStarts, isolatedStarts, leadingDotStarts);
          }
        } else if (next === Code.Backslash ||
          (end === End.Cell && next === 101 && this.atControl("end")) ||
          (next === 99 && this.atControl("cr"))) {
          return this.finishList(body, shape, pendingNot, blockedStarts, isolatedStarts, leadingDotStarts);
        }
      }

      if (runItem === undefined && font === "" && pendingNot === 0 && runKinds[code]! > 0) {
        const runStart = this.position;
        this.listShape = shape;
        body = this.readPlainRun(body, code, closing, depth, style);
        if (this.position !== runStart) {
          if (this.runItem === undefined || this.runItemStart !== runStart) {
            previousTextStart = this.runText;
            previousTextPresent = previousTextStart >= 0;
            previousTextMergeable = true;
            previousTextUrl = false;
          }
          shape = this.listShape;
          code = source.charCodeAt(this.position);
          continue;
        }
      }

      let atom: Atom;
      let prefix = "";
      let singleCharacterAtom = false;
      let commandNumberAtom = false;
      let fragmentAtom = false;
      let leadingDotNumber = false;
      let overlayBarrier = false;
      let textMergeWrapper = false;
      // A negative shape defers to the markup itself.
      let atomShape = -1;
      const elementStart = runItem === undefined ? this.position : this.runItemStart;
      const simple = listAtoms[code];
      if (runItem !== undefined) {
        atom = runItem;
        atomShape = this.runItemShape;
        this.runItem = undefined;
      } else if (simple !== undefined) {
        this.position++;
        singleCharacterAtom = true;
        atomShape = asciiShapes[code]!;
        atom = code === Code.Pipe && preExpanded ? applyFont(ordinaryPipe, font) : simple;
      } else if (isDigit(code) || code === Code.Dot) {
        atom = this.readNumber(code, font);
        singleCharacterAtom = true;
        atomShape = code === Code.Dot && this.position === elementStart + 1 ? asciiShapes[code]!
          : source.charCodeAt(this.position - 1) === Code.Dot ? DOTTED_SHAPE : DIGITS_SHAPE;
        leadingDotNumber = preExpanded && code === Code.Dot && /^<mn(?:\s[^>]*)?>\./.test(atom);
      } else if (isScript(code)) {
        if (pendingNot) {
          if (pendingNot > 1) prefix = notSlashes(pendingNot - 1);
          atom = NOT_SLASH;
          pendingNot = 0;
        } else {
          atom = EMPTY_ROW;
        }
      } else if (code === Code.Backslash) {
        const atomStart = this.position;
        this.position++;
        const command = this.readKnownCommand();
        if (command?.kind === CommandKind.Macro && this.defersExpansion && depth === 0) {
          this.needsExpansion = true;
          return "";
        }
        if (command?.name === "hbox") textMergeWrapper = true;
        const item = this.readCommand(command, atomStart, depth, font, style, AtomContext.List);
        if (typeof item !== "string" && "infix" in item) {
          if (part === "denominator") {
            throw new Failure("Only one infix fraction is allowed per list", item.position);
          }
          if (this.lastStyleChoice >= start) (this.fractionStarts ??= new Set()).add(start);
          const numerator = this.finishList(body, shape, 0, blockedStarts, isolatedStarts, leadingDotStarts);
          return this.readInfixFraction(item.infix,
            isFragmentShape(this.shapeOf(numerator)) ? numerator : row(numerator), end, depth, font, outerStyle);
        }
        if (typeof item !== "string" && "declaration" in item) {
          if (item.declaration === "not") {
            pendingNot++;
            code = source.charCodeAt(this.position);
            if (!(code > Code.Percent)) code = this.skipSpace();
            continue;
          }
          if (pendingNot) {
            body += notSlashes(pendingNot);
            shape = joinShapes(shape, SLASH_SHAPE, preExpanded);
            pendingNot = 0;
          }
          if (item.declaration === "style") {
            const previousSpacingStyle = this.spacingStyle;
            this.spacingStyle = undefined;
            let rest: string;
            try {
              rest = this.readList(end, depth + 1, font, item.style, part);
            } finally {
              this.spacingStyle = previousSpacingStyle;
            }
            const head = this.finishList(body, shape, 0, blockedStarts, isolatedStarts, leadingDotStarts);
            this.listShape = joinShapes(this.shapeOf(head), Shape.One, preExpanded);
            return head + "<mstyle" + fractionAttributes[item.style] + ">" + rest + "</mstyle>";
          }
          if (item.declaration === "font") {
            const rest = this.readList(end, depth + 1, item.font, style, part);
            let restShape = this.shapeOf(rest);
            let wrapped = rest;
            if (rest === "") {
              wrapped = EMPTY_ROW;
              restShape = Shape.One;
            } else if (body !== "" && restShape >= Shape.Two) {
              wrapped = row(rest);
              restShape = Shape.One;
            }
            const head = this.finishList(body, shape, 0, blockedStarts, isolatedStarts, leadingDotStarts);
            this.listShape = joinShapes(this.shapeOf(head), restShape, preExpanded);
            return head + wrapped;
          }
          if (item.declaration === "size") {
            const previousSizeCategory = this.sizeCategory;
            this.sizeCategory = item.category;
            let rest: string;
            try {
              rest = this.readList(end, depth + 1, font, style, part);
            } finally {
              this.sizeCategory = previousSizeCategory;
            }
            const head = this.finishList(body, shape, 0, blockedStarts, isolatedStarts, leadingDotStarts);
            this.listShape = joinShapes(this.shapeOf(head), Shape.One, preExpanded);
            return head + '<mstyle mathsize="' + item.size + '">' + rest + "</mstyle>";
          }
          const rest = this.readList(end, depth + 1, font, style, part);
          const head = this.finishList(body, shape, 0, blockedStarts, isolatedStarts, leadingDotStarts);
          this.listShape = joinShapes(this.shapeOf(head), Shape.One, preExpanded);
          return head + '<mstyle mathcolor="' + item.color + '">' + rest + "</mstyle>";
        }
        if (typeof item !== "string" && "prefix" in item) {
          prefix = item.prefix;
          atom = item.atom;
        } else {
          atom = item;
        }
        const kind = command?.kind;
        if (kind === undefined) {
          if (atom === command!.atom) atomShape = command!.shape;
          commandNumberAtom = typeof atom === "string" && (command!.shape & Shape.Number) !== 0 &&
            atom.startsWith("<mn");
        } else if (command!.single) {
          atomShape = Shape.One;
        } else if (kind === CommandKind.Left) {
          atomShape = this.listShape;
        }
        fragmentAtom = preExpanded && kind === CommandKind.OperatorName;
      } else if (code === Code.OpenBrace) {
        this.position++;
        if (!font && source.charCodeAt(this.position + 1) === Code.CloseBrace) {
          const inner = source.charCodeAt(this.position);
          const group = inner === Code.Dot && this.usesOrdinaryDot() ? row(ordinaryDot) :
            inner === Code.Comma && preExpanded ? row(commaNumberPunctuation) :
              inner === Code.Pipe && preExpanded ? row(ordinaryPipe) :
                groupedAscii[inner];
          if (group !== undefined) {
            this.checkDepth(depth + 1);
            this.position += 2;
            atom = group;
            atomShape = rowShape(asciiShapes[inner]!);
          } else {
            atom = this.readGroup(depth + 1, font, style);
            atomShape = this.listShape;
          }
        } else {
          atom = this.readGroup(depth + 1, font, style);
          atomShape = this.listShape;
        }
      } else {
        atom = this.readSymbol(code, font);
        singleCharacterAtom = true;
      }
      if (atomShape < 0) atomShape = markupShape(markup(atom));
      if (!fragmentAtom && preExpanded && typeof atom === "string" &&
        isFragmentShape(atomShape)) fragmentAtom = true;

      if (singleCharacterAtom && isCombiningAccent(source.charCodeAt(this.position))) {
        const marks = this.readTrailingAccentMarks();
        if (marks.length) {
          atomShape = -1;
          if (code === 105 || code === 106) {
            atom = applyUnicodeAccents(this.accentBaseMarkup(String.fromCharCode(code), font)!, marks, "math");
          } else {
            atom = applyUnicodeAccents(markup(atom), marks, "math");
          }
        }
      }
      code = source.charCodeAt(this.position);
      if (!(code > Code.Percent)) code = this.skipSpace();
      let rendered: string;
      if (isScript(code) || isUnicodeScript(code) || (code === Code.Backslash && typeof atom !== "string")) {
        rendered = this.readScripts(atom, code, depth, font, style);
        code = source.charCodeAt(this.position);
        if (typeof atom === "string" || rendered !== atom.markup) {
          atomShape = atomShape >= 0 && (atomShape & (Shape.Number | Shape.DottedNumber)) === 0
            ? Shape.One : SCRIPTED_NUMBER_SHAPE;
        }
        if (pendingNot) {
          rendered = notSlashes(pendingNot) + rendered;
          pendingNot = 0;
          atomShape = -1;
        }
      } else {
        rendered = markup(atom);
        if (pendingNot) {
          atomShape = -1;
          const operatorFragment = isOperatorFragment(rendered);
          if (pendingNot === 1) {
            const overlaid = overlayNot(rendered);
            if (overlaid !== undefined) {
              rendered = overlaid;
              overlayBarrier = true;
            } else {
              rendered = NOT_SLASH + rendered;
              if (operatorFragment) {
                (blockedStarts ??= new Set()).add(body.length + prefix.length + NOT_SLASH.length);
              }
            }
          } else {
            rendered = notSlashes(pendingNot) + rendered;
          }
          pendingNot = 0;
        }
      }
      const chunk = prefix === "" ? rendered : prefix + rendered;
      if (prefix !== "" || atomShape < 0) atomShape = markupShape(chunk);
      if (commandNumberAtom || fragmentAtom) (blockedStarts ??= new Set()).add(body.length + prefix.length);
      if (preExpanded) {
        if (overlayBarrier) (isolatedStarts ??= new Set()).add(body.length + prefix.length);
        if (leadingDotNumber) (leadingDotStarts ??= new Set()).add(body.length + prefix.length);
      }
      const text = (atomShape & (Shape.Text | Shape.Wild)) !== 0 && atomShape < Shape.Two
        ? textElement(chunk) : undefined;
      if (text) {
        const currentMergeable = !textMergeWrapper;
        const currentUrl = /\bhref="/.test(text.attributes);
        if (previousTextPresent &&
          (!currentMergeable || !previousTextMergeable ||
            (!currentUrl && !previousTextUrl &&
              this.originOf(previousTextStart) === this.originOf(elementStart)))) {
          (blockedStarts ??= new Set()).add(body.length + prefix.length);
        }
        previousTextPresent = true;
        previousTextMergeable = currentMergeable;
        previousTextUrl = currentUrl;
        previousTextStart = elementStart;
      } else {
        previousTextPresent = false;
      }
      shape = joinShapes(shape, atomShape, preExpanded);
      body += chunk;
    }

    if (end === End.Source || end === End.Cell) return this.finishList(body, shape, pendingNot, blockedStarts, isolatedStarts, leadingDotStarts);
    const token = closing === Code.CloseBrace ? "}" : end === End.Index ? "]" : "\\right";
    throw new Failure("Expected " + token, this.position);
  }

  // Appends the items that need no list state beyond their shape. Stops before the first item that readListCore
  // has to handle, or after storing one in `runItem`. `listShape` carries the shape in and out.
  private readPlainRun(body: string, code: number, closing: number, depth: number, style: MathStyle): string {
    const { source, preExpanded } = this;
    let shape = this.listShape;
    let { position } = this;
    // Adjacent text elements need the general reader, a single one does not.
    let text = body === "" ? -1 : -2;
    while (code !== closing) {
      const kind = runKinds[code];
      let end = position + 1;
      let item: Atom;
      let itemShape: number = Shape.One;
      let next = source.charCodeAt(end);
      if (kind === RunKind.Element) {
        if (isCombiningAccent(next)) break;
        item = code === Code.Pipe && preExpanded ? ordinaryPipe : ascii[code]!;
      } else if (kind === RunKind.Digit) {
        while (isDigit(next)) next = source.charCodeAt(++end);
        if (next === Code.Dot || isCombiningAccent(next)) break;
        item = end === position + 1 ? ascii[code]! : "<mn>" + source.slice(position, end) + "</mn>";
        itemShape = DIGITS_SHAPE;
      } else if (kind === RunKind.Command) {
        let state = 1;
        while (isControlWordLetter(next)) {
          state = commandStates[state * 64 + (next & 63)]!;
          next = source.charCodeAt(++end);
        }
        const command = commandWords[state] ?? (end > position + 1 ? learnCommand(source.slice(position + 1, end)) : undefined);
        if (command === undefined || command.run === RunCommand.None ||
          (preExpanded && command.run === RunCommand.Label)) break;
        if (command.run <= RunCommand.Operator) {
          itemShape = command.shape;
          if (preExpanded && isFragmentShape(itemShape)) break;
          item = command.atom!;
        } else if (command.run === RunCommand.Relax) {
          if (!(next > Code.Percent)) {
            this.position = end;
            next = this.skipSpace();
            end = this.position;
          }
          if (isScript(next) || isUnicodeScript(next)) break;
          position = end;
          code = next;
          text = -1;
          continue;
        } else {
          this.position = end;
          item = this.readCommand(command, position, depth, "", style, AtomContext.List) as Atom;
          if (command.run === RunCommand.Fence) itemShape = this.listShape;
          else if (command.run >= RunCommand.Measured) itemShape = markupShape(markup(item));
          end = this.position;
          next = source.charCodeAt(end);
        }
      } else if (kind === RunKind.Group) {
        const single = source.charCodeAt(position + 2) === Code.CloseBrace;
        if (single && (next === Code.Dot || next === Code.Comma || next === Code.Pipe)) break;
        const group = single ? groupedAscii[next] : undefined;
        if (group !== undefined && depth < MAX_DEPTH) {
          item = group;
          itemShape = rowShape(asciiShapes[next]!);
          end = position + 3;
        } else {
          this.position = end;
          item = this.readGroup(depth + 1, "", style);
          itemShape = this.listShape;
          end = this.position;
        }
        next = source.charCodeAt(end);
      } else if (kind === RunKind.Comma) {
        if (isCombiningAccent(next)) break;
        item = ascii[code]!;
        itemShape = PUNCTUATION_SHAPE;
      } else break;
      let isText = false;
      if (typeof item === "string" && (((itemShape & (Shape.Text | Shape.Wild)) !== 0 && itemShape < Shape.Two) ||
        (preExpanded && isFragmentShape(itemShape)))) {
        isText = text === -1 && itemShape === TEXT_SHAPE && item.startsWith("<mtext") && !item.includes('href="');
        if (!isText) {
          this.runItem = item;
          this.runItemShape = itemShape;
          this.runItemStart = position;
          position = end;
          break;
        }
      }
      if (!(next > Code.Percent)) {
        this.position = end;
        next = this.skipSpace();
        end = this.position;
      }
      let rendered: string;
      if (isScript(next) || isUnicodeScript(next) || (next === Code.Backslash && typeof item !== "string")) {
        this.position = end;
        rendered = this.readScripts(item, next, depth, "", style);
        if (typeof item === "string" || rendered !== item.markup) {
          itemShape = (itemShape & (Shape.Number | Shape.DottedNumber)) === 0 ? Shape.One : SCRIPTED_NUMBER_SHAPE;
        }
        isText = false;
        next = source.charCodeAt(this.position);
        if (!(next > Code.Percent)) next = this.skipSpace();
        end = this.position;
      } else rendered = markup(item);
      body += rendered;
      shape = joinShapes(shape, itemShape, preExpanded);
      text = isText ? position : -1;
      position = end;
      code = next;
    }
    this.runText = text;
    this.position = position;
    this.listShape = shape;
    return body;
  }

  private originOf(position: number): number {
    return this.expansion?.positions?.at(position) ?? position;
  }

  // Merge neighbors that TeX typesets as one number or text run, then record the shape of the result.
  private finishList(
    body: string, shape: number, pendingNot: number, blocked: Set<number> | undefined,
    isolated: Set<number> | undefined, leadingDots: Set<number> | undefined,
  ): string {
    if ((shape & Shape.Mergeable) === 0 && pendingNot === 0) {
      this.listShape = shape;
      return body;
    }
    this.listShape = -1;
    const merged = (shape & Shape.Mergeable) === 0 ? body
      : mergeAdjacentNodes(body, blocked, this.preExpanded, isolated, leadingDots);
    return pendingNot ? merged + notSlashes(pendingNot) : merged;
  }

  private shapeOf(list: string): number {
    if (this.listShape < 0) this.listShape = markupShape(list);
    return this.listShape;
  }

  // Read a braced group after its opening brace. A lone named operator stays unwrapped.
  private readGroup(depth: number, font: MathFont, style: MathStyle): string {
    const content = this.readList(End.Group, depth, font, style);
    const shape = this.shapeOf(content);
    if (isFragmentShape(shape)) return content;
    this.listShape = rowShape(shape);
    return row(content);
  }

  private readInfixFraction(
    infix: InfixFraction, numerator: string, end: End, depth: number, font: MathFont, style: MathStyle,
  ): string {
    const rule = infix === "above" ? this.readRuleThickness("above") : infix === "over" ? "default" : "none";
    if (isScript(this.skipSpace())) throw new Failure("Expected a denominator before the script", this.position);
    const denominatorContent = this.withSpacingStyle(style, () =>
      this.readList(end, depth, font, fractionStyle(style), "denominator"));
    const denominator = isFragmentShape(this.shapeOf(denominatorContent))
      ? denominatorContent : row(denominatorContent);
    this.listShape = Shape.One;
    if (typeof infix !== "string") return fraction(numerator + denominator, rule, infix[0], infix[1]);
    return fraction(numerator + denominator, rule);
  }

  private nextMathTokenIsOpenBrace(position: number): boolean {
    const { source } = this;
    while (position < source.length) {
      const code = source.charCodeAt(position);
      if (isSpace(code)) {
        position++;
      } else if (code === Code.Percent) {
        const newline = source.indexOf("\n", position + 1);
        if (newline < 0) return false;
        position = newline + 1;
      } else if (code === Code.Backslash && source.startsWith("\\relax", position) &&
        !isControlWordLetter(source.charCodeAt(position + 6))) {
        position += 6;
      } else {
        return code === Code.OpenBrace;
      }
    }
    return false;
  }

  private readNumber(code: number, font: MathFont): string {
    const { source, position: start } = this;
    let end = start + 1;
    let next = source.charCodeAt(end);
    while (next >= 48 && next <= 57) {
      next = source.charCodeAt(++end);
    }
    if (code !== Code.Dot && next === Code.Dot) {
      const after = source.charCodeAt(end + 1);
      if (after >= 48 && after <= 57) {
        end += 2;
        next = source.charCodeAt(end);
        while (next >= 48 && next <= 57) {
          next = source.charCodeAt(++end);
        }
        if (next === Code.Dot && !this.preExpanded && this.nextMathTokenIsOpenBrace(end + 1)) {
          end += 1;
          next = source.charCodeAt(end);
        }
      } else if (!this.preExpanded && this.nextMathTokenIsOpenBrace(end + 1)) {
        end += 1;
        next = source.charCodeAt(end);
      }
    }
    if (end > start + 1 && isCombiningAccent(source.charCodeAt(end)) &&
      !source.slice(start, end).includes(".")) {
      end--;
    }
    this.position = end;
    if (end > start + 1) return fontTable(font).numberOpening + source.slice(start, end) + "</mn>";
    return code === Code.Dot && this.usesOrdinaryDot()
      ? applyFont(ordinaryDot, font) : fontTable(font).atoms[code]!;
  }

  private readTrailingAccentMarks(): string[] {
    const { source } = this;
    const marks: string[] = [];
    while (this.position < source.length) {
      const code = source.charCodeAt(this.position);
      if (!isCombiningAccent(code)) break;
      const mark = source[this.position]!;
      if (unicodeAccentGlyphs[mark] === undefined) {
        throw new Failure("Unknown accent '" + mark + "'", this.position);
      }
      marks.push(mark);
      this.position++;
    }
    return marks;
  }

  private accentBaseMarkup(base: string, font: MathFont): string | undefined {
    const key = base === "i" ? "ı" : base === "j" ? "ȷ" : base;
    if (key === "ı" || key === "ȷ") {
      const markup = '<mi mathvariant="normal">' + key + "</mi>";
      return font ? applyFont(markup, font) : markup;
    }
    const code = key.charCodeAt(0);
    if (code < 128) {
      const simple = code === Code.Pipe && this.preExpanded ? ordinaryPipe : ascii[code];
      if (simple === undefined) return undefined;
      return font === "normal" && isLetter(code) ? uprightLetter(code) :
        font ? applyFont(simple, font) : simple;
    }
    const value = unicodeAtom(key);
    return value === undefined ? undefined : typeof value === "string"
      ? (font ? applyFont(value, font) : value) : markup(value);
  }

  private readSymbol(code: number, font: MathFont): Atom {
    const { source, position: start } = this;
    if (code === Code.CloseBrace) throw new Failure("Unexpected }", start);
    const point = source.codePointAt(start)!;
    if (point >= 0xd800 && point <= 0xdfff) {
      throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
    }
    if (isCombiningAccent(point)) {
      throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
    }
    const character = String.fromCodePoint(point);
    this.position = start + character.length;
    const hasTrailingMark = this.position < source.length &&
      isCombiningAccent(source.charCodeAt(this.position));
    const alias = unicodeAlias(character);
    if (alias !== undefined && !hasTrailingMark) return alias;
    if (code >= 128 && (rawMathUnicodeSymbols.has(character) || isWideMathUnicodeCharacter(point))) {
      const value = unicodeAtom(character) ?? rawMathUnicodeExtras[character];
      let result: Atom = value === undefined
        ? applyAtomFont("<mi>" + escapeText(character) + "</mi>", font)
        : applyAtomFont(value, font);
      const marks = this.readTrailingAccentMarks();
      if (marks.length) result = applyUnicodeAccents(markup(result), marks, "math");
      return result;
    }
    if (rawMathUnicodeOperators.has(character) && !hasTrailingMark) {
      return applyAtomFont(unicodeAtom(character)!, font);
    }
    const decomposed = decomposeUnicodeAccents(character);
    if (decomposed !== undefined) {
      const base = this.accentBaseMarkup(decomposed.base, font);
      if (base !== undefined) {
        const marks = [...decomposed.marks, ...this.readTrailingAccentMarks()];
        return applyUnicodeAccents(base, marks, "math");
      }
    }
    if (point >= 0x80 && !isExcludedUnicodeCharacter(point)) {
      const base = unicodeFallbackMarkup(character, font, hasTrailingMark);
      const marks = this.readTrailingAccentMarks();
      return marks.length ? applyUnicodeAccents(base, marks, "math") : base;
    }
    throw new Failure("Unexpected character " + JSON.stringify(character), start);
  }

  private muScaleFor(style: MathStyle): number {
    if (this.sizeCategory !== undefined) return muScaleAtCategory(this.sizeCategory);
    return muScale(this.spacingStyle ?? style);
  }

  private muSpaceMarkup(mu: number, style: MathStyle): string {
    const scale = this.muScaleFor(style);
    if (!(mu >= -18 && mu <= 18) || mu !== (mu | 0)) return spaceMarkup(mu * scale / 18);
    const slot = (mu + 18) * 3 + (scale === 1 ? 0 : scale === 1.171 ? 1 : 2);
    return muSpaceMarkups[slot] ??= spaceMarkup(mu * scale / 18);
  }

  private withSpacingStyle<T>(style: MathStyle, run: () => T): T {
    const previous = this.spacingStyle;
    if (previous === undefined) this.spacingStyle = style;
    try {
      return run();
    } finally {
      this.spacingStyle = previous;
    }
  }

  private declarationArgumentMarkup(kind: CommandKind, name: string): string | undefined {
    if (kind === CommandKind.Style) {
      return "<mstyle" + fractionAttributes[mathStyles[name]!] + "></mstyle>";
    }
    if (kind === CommandKind.FontDeclaration) return "<mrow><mrow></mrow></mrow>";
    if (kind === CommandKind.Sizing) {
      return '<mstyle mathsize="' + mathSizes[name] + '"></mstyle>';
    }
    return undefined;
  }

  private emptyInfixFraction(infix: InfixFraction): string {
    const rule: FractionRule = infix === "over" ? "default" : "none";
    const body = EMPTY_ROW + EMPTY_ROW;
    if (typeof infix === "string") return fraction(body, rule);
    return fraction(body, rule, infix[0], infix[1]);
  }

  private modMarkup(style: MathStyle): { prefix: string; atom: string } {
    const spacing = (this.spacingStyle ?? style) <= MathStyle.Text ? 1 : 5;
    const space = this.muSpaceMarkup(spacing, style);
    return {
      prefix: space + '<mo lspace="0.22em" rspace="0.22em">' + MOD_MARKUP + "</mo>",
      atom: space,
    };
  }

  private readArgument(
    depth: number, font: MathFont, style: MathStyle, context = AtomContext.Argument,
    allowDeclaration = true, primitive = false, flat = false,
  ): string {
    this.checkDepth(depth);
    let code = this.source.charCodeAt(this.position);
    if (primitive && code === SHOW_SPACE_MARKER_CODE) {
      throw new Failure("Expected a math argument", this.position);
    }
    if (!(code > Code.Percent)) code = this.skipSpace();
    if (code === End.Source || code === Code.CloseBrace || isScript(code)) {
      throw new Failure("Expected a math argument", this.position);
    }
    const table = fontTable(font);
    const simple = code === Code.Dot && this.usesOrdinaryDot() ? applyFont(ordinaryDot, font) :
      code === Code.Pipe && this.preExpanded ? applyFont(ordinaryPipe, font) : table.atoms[code];
    if (simple !== undefined) {
      this.position++;
      let markup = simple;
      if (!isCombiningAccent(this.source.charCodeAt(this.position))) return markup;
      const marks = this.readTrailingAccentMarks();
      if (marks.length) {
        if (code === 105 || code === 106) {
          markup = applyUnicodeAccents(this.accentBaseMarkup(String.fromCharCode(code), font)!, marks, "math");
        } else {
          markup = applyUnicodeAccents(markup, marks, "math");
        }
      }
      return markup;
    }
    if (code === Code.Backslash) {
      const start = this.position;
      this.position++;
      const command = this.readKnownCommand();
      if (command?.name === "expandafter" || command?.name === "noexpand") {
        throw NEEDS_EXPANSION;
      }
      if (!primitive && command?.kind === CommandKind.NoTag) {
        const target = this.tagContexts.at(-1);
        if (target !== undefined) target.notag = true;
        return flat ? "" : EMPTY_ROW;
      }
      if (command?.kind === CommandKind.DotsOrd) {
        if (!this.preExpanded) throw new Failure("Unsupported command \\@dotsord", start);
        this.mathPeriodOrd = true;
        return this.readArgument(depth, font, style, context, allowDeclaration, primitive, flat);
      }
      if (command?.kind === CommandKind.Not) return NOT_SLASH;
      if (command?.kind === CommandKind.Relax) return EMPTY_ROW;
      if (!primitive && command?.kind === CommandKind.Infix) {
        const infix = infixFractions.get(command.name);
        if (infix !== undefined && infix !== "above") {
          const content = this.emptyInfixFraction(infix);
          return flat ? content : row(content);
        }
      }
      if (!primitive && command?.kind === CommandKind.Mod) {
        const mod = this.modMarkup(style);
        const content = mod.prefix + mod.atom;
        return flat ? content : row(content);
      }
      if (allowDeclaration && command?.kind !== undefined) {
        const declaration = this.declarationArgumentMarkup(command.kind, command.name);
        if (declaration !== undefined) return declaration;
      }
      if (primitive && command?.kind !== undefined &&
        postBaselinePrimitiveRejectedKinds.has(command.kind)) {
        throw new Failure("Got function '\\" + command.name + "' with no arguments as argument", start);
      }
      if (!primitive && command?.kind !== undefined &&
        postBaselineScannedRejectedKinds.has(command.kind)) {
        throw new Failure("Expected a grouped argument for \\" + command.name, start);
      }
      const atom = this.readCommand(command, start, depth, font, style, context);
      if (typeof atom !== "string") {
        if ("infix" in atom) {
          throw new Failure("Expected a grouped argument for an infix fraction", atom.position);
        }
        if ("declaration" in atom) {
          throw new Failure("Expected a grouped argument for a declaration", start);
        }
        if ("prefix" in atom) {
          throw new Failure("Expected a grouped argument for a multi-part command", start);
        }
      }
      return argumentMarkup(atom);
    }
    if (code === Code.OpenBrace) {
      const start = ++this.position;
      if (depth < MAX_DEPTH) {
        const { source } = this;
        const first = source.charCodeAt(start);
        const second = source.charCodeAt(start + 1);
        if (second === Code.CloseBrace) {
          const group = !font && first === Code.Dot && this.usesOrdinaryDot() ? row(ordinaryDot) :
            !font && first === Code.Pipe && this.preExpanded ? row(ordinaryPipe) : table.groups[first];
          if (group !== undefined) {
            this.position = start + 2;
            return group;
          }
        } else if (isDigit(first) && isDigit(second)) {
          let end = start + 2;
          let c = source.charCodeAt(end);
          while (isDigit(c)) c = source.charCodeAt(++end);
          if (c === Code.CloseBrace) {
            this.position = end + 1;
            return "<mrow>" + table.numberOpening + source.slice(start, end) + "</mn></mrow>";
          }
        }
      }
      if (!primitive) this.scannedArgumentDepth++;
      try {
        return this.readGroup(depth + 1, font, style);
      } finally {
        if (!primitive) this.scannedArgumentDepth--;
      }
    }
    return argumentMarkup(this.readSymbol(code, font));
  }

  private readScripts(
    atom: Atom, code: number, depth: number, font: MathFont, style: MathStyle,
  ): string {
    if (atom === "") atom = EMPTY_ROW;
    if (typeof atom === "string" && !font && depth < MAX_DEPTH &&
      (code === Code.Superscript || code === Code.Subscript)) {
      const { source } = this;
      const len = source.length;
      let p = this.position + 1;
      const c1 = source.charCodeAt(p);
      let arg1: string | undefined;
      const a1 = c1 === Code.Dot && this.usesOrdinaryDot() ? ordinaryDot :
        c1 === Code.Pipe && this.preExpanded ? ordinaryPipe : ascii[c1];
      if (a1 !== undefined) {
        arg1 = a1;
        p++;
      } else if (c1 === Code.OpenBrace && depth < MAX_DEPTH - 1) {
        const inner = source.charCodeAt(p + 1);
        const after = source.charCodeAt(p + 2);
        if (after === Code.CloseBrace) {
          arg1 = inner === Code.Dot && this.usesOrdinaryDot() ? row(ordinaryDot) :
            inner === Code.Pipe && this.preExpanded ? row(ordinaryPipe) : groupedAscii[inner];
          if (arg1 !== undefined) p += 3;
        } else if (isDigit(inner) && isDigit(after)) {
          let end = p + 3;
          let d = source.charCodeAt(end);
          while (isDigit(d)) d = source.charCodeAt(++end);
          if (d === Code.CloseBrace) {
            arg1 = "<mrow><mn>" + source.slice(p + 1, end) + "</mn></mrow>";
            p = end + 1;
          }
        }
      }
      if (arg1 !== undefined && !isCombiningAccent(source.charCodeAt(p))) {
        let next = source.charCodeAt(p);
        while (next === Code.Space) next = source.charCodeAt(++p);
        if ((next > Code.Percent && !isScript(next) && !isUnicodeScript(next)) || p === len) {
          this.position = p;
          if (code === Code.Superscript) {
            return plainScripts.sup + atom + arg1 + "</msup>";
          }
          return plainScripts.sub + atom + arg1 + "</msub>";
        }
        const other = code === Code.Superscript ? Code.Subscript : Code.Superscript;
        if (next === other) {
          let p2 = p + 1;
          const c2 = source.charCodeAt(p2);
          let arg2: string | undefined = c2 === Code.Dot && this.usesOrdinaryDot() ? ordinaryDot :
            c2 === Code.Pipe && this.preExpanded ? ordinaryPipe : ascii[c2];
          if (arg2 !== undefined) {
            p2++;
          } else if (c2 === Code.OpenBrace && depth < MAX_DEPTH - 1) {
            const inner = source.charCodeAt(p2 + 1);
            const after = source.charCodeAt(p2 + 2);
            if (after === Code.CloseBrace) {
              arg2 = inner === Code.Dot && this.usesOrdinaryDot() ? row(ordinaryDot) :
                inner === Code.Pipe && this.preExpanded ? row(ordinaryPipe) : groupedAscii[inner];
              if (arg2 !== undefined) p2 += 3;
            } else if (isDigit(inner) && isDigit(after)) {
              let end = p2 + 3;
              let d = source.charCodeAt(end);
              while (isDigit(d)) d = source.charCodeAt(++end);
              if (d === Code.CloseBrace) {
                arg2 = "<mrow><mn>" + source.slice(p2 + 1, end) + "</mn></mrow>";
                p2 = end + 1;
              }
            }
          }
          if (arg2 !== undefined && !isCombiningAccent(source.charCodeAt(p2))) {
            let next2 = source.charCodeAt(p2);
            while (next2 === Code.Space) next2 = source.charCodeAt(++p2);
            if ((next2 > Code.Percent && !isScript(next2) && !isUnicodeScript(next2)) || p2 === len) {
              this.position = p2;
              return code === Code.Subscript
                ? plainScripts.both + atom + arg1 + arg2 + "</msubsup>"
                : plainScripts.both + atom + arg2 + arg1 + "</msubsup>";
            }
          }
        }
      }
    }
    const argumentStyle = scriptStyle(style);
    const op = typeof atom === "string" ? undefined : atom;
    let placement: LimitPlacement = op?.defaultLimits ?? "side";
    let sub: string | undefined;
    let sup: string | undefined;
    const skipScriptSpace = (): void => {
      for (;;) {
        this.skipSpace();
        if (this.source.charCodeAt(this.position) !== SHOW_SPACE_MARKER_CODE) break;
        this.position++;
      }
    };
    const readScriptArgument = (script: "^" | "_"): string => {
      const errorPosition = this.position;
      skipScriptSpace();
      if (this.atControl("relax")) {
        do {
          this.position += 6;
          skipScriptSpace();
        } while (this.atControl("relax"));
        const next = this.source.charCodeAt(this.position);
        if (this.position >= this.source.length || next === Code.CloseBrace || isScript(next)) {
          throw new Failure("Expected group after '" + script + "'", errorPosition);
        }
      }
      return this.withSpacingStyle(style, () =>
        this.readArgument(depth + 1, font, argumentStyle, AtomContext.Argument, false, true));
    };
    for (;;) {
      const position = this.position;
      if (code === Code.Subscript) {
        if (sub !== undefined) throw new Failure("Double subscript", position);
        this.position++;
        sub = readScriptArgument("_");
      } else if (code === Code.Superscript) {
        if (sup !== undefined) throw new Failure("Double superscript", position);
        this.position++;
        sup = readScriptArgument("^");
      } else if (code === Code.Prime) {
        if (sup !== undefined) throw new Failure("Double superscript", position);
        let count = 0;
        do {
          count++;
          this.position++;
          const next = this.source.charCodeAt(this.position);
          code = next > Code.Percent ? next : this.skipSpace();
        } while (code === Code.Prime);
        const primes = PRIME.repeat(count);
        if (code === Code.Superscript) {
          this.position++;
          sup = row(primes + readScriptArgument("^"));
        } else {
          sup = count === 1 ? PRIME : row(primes);
        }
      } else if (isUnicodeScript(code)) {
        const subKind = unicodeSubScripts[code] !== undefined;
        let mapped = (subKind ? unicodeSubScripts[code] : unicodeSuperScripts[code])!;
        this.position++;
        const { source } = this;
        const length = source.length;
        for (;;) {
          let p = this.position;
          while (source.charCodeAt(p) === Code.Percent) {
            p++;
            while (p < length) {
              const next = source.charCodeAt(p);
              if (next === Code.LineFeed) break;
              p++;
            }
            if (source.charCodeAt(p) === Code.LineFeed) p++;
          }
          const nextCode = source.charCodeAt(p);
          const nextReplacement = subKind ? unicodeSubScripts[nextCode] : unicodeSuperScripts[nextCode];
          if (nextReplacement === undefined) break;
          mapped += nextReplacement;
          this.position = p + 1;
        }
        const parser = new Parser(mapped, undefined, this.displayMode, this.trust, true);
        parser.spacingStyle = this.spacingStyle ?? style;
        const content = parser.readList(End.Source, depth + 1, font, argumentStyle);
        const script = topLevelCount(content) > 1 ? row(content) : content;
        if (subKind) sub = script;
        else sup = script;
      } else if (op && code === Code.Backslash) {
        if (op.kind === "mark" && op.mark !== "brace") break;
        if (this.atControl("limits")) {
          placement = "fixed";
          this.position += 7;
        } else if (this.atControl("nolimits")) {
          placement = op.kind === "function" && op.displayLimits
            ? (style === MathStyle.Display ? "movable" : "side") : "side";
          this.position += 9;
        } else if (this.atControl("displaylimits")) {
          placement = "movable";
          this.position += 14;
        } else {
          break;
        }
      } else {
        break;
      }
      const next = this.source.charCodeAt(this.position);
      code = next > Code.Percent ? next : this.skipSpace();
    }

    if (sub === undefined && sup === undefined) return markup(atom);
    const fixedMark = op?.kind === "mark";
    if (fixedMark && ((op.mark === "overbracket" && sub !== undefined) ||
      (op.mark === "underbracket" && sup !== undefined))) {
      placement = "side";
    } else if (placement === "movable") {
      this.lastStyleChoice = this.position;
      placement = style === MathStyle.Display ? "fixed" : "side";
    } else if (placement === "fixed" && op?.kind === "mathop" &&
      style !== MathStyle.Display && sub !== undefined && sup !== undefined) {
      placement = "side";
    }
    const base = argumentMarkup(atom);
    const tags = op?.kind === "function" ? functionScripts : plainScripts;
    if (placement === "side") {
      if (sub === undefined) return tags.sup + base + sup + "</msup>";
      if (sup === undefined) return tags.sub + base + sub + "</msub>";
      return tags.both + base + sub + sup + "</msubsup>";
    }
    if (sub === undefined) {
      return (fixedMark ? '<mover accent="false">' : tags.over) + base + sup + "</mover>";
    }
    if (sup === undefined) {
      return (fixedMark ? '<munder accentunder="false">' : tags.under) + base + sub + "</munder>";
    }
    const opening = fixedMark ? '<munderover accent="false" accentunder="false">' : tags.limits;
    return opening + base + sub + sup + "</munderover>";
  }

  private readCommand(
    command: Command | undefined, start: number, depth: number, font: MathFont, style: MathStyle, context: AtomContext,
  ): ListItem {
    if (command?.name === " ") {
      if (this.preExpanded) {
        this.sizeSpaceStarts?.delete(start);
        return "<mtext>\u00a0</mtext>";
      }
      if (this.sizeSpaceStarts?.delete(start)) return "<mtext>\u00a0</mtext>";
    }
    if (command?.atom !== undefined) {
      if (command.name === "\\") return this.readLineBreak(style);
      if (command.name === "," &&
        (this.sizeCategory !== undefined ||
          (this.spacingStyle === undefined &&
            (style === MathStyle.Script || style === MathStyle.ScriptScript)))) {
        return this.muSpaceMarkup(3, style);
      }
      if (this.preExpanded) {
        const raw = preExpandedControlAtoms[command.name];
        if (raw !== undefined) return applyAtomFont(raw, font);
      }
      return applyAtomFont(command.atom, font);
    }
    if (command?.kind === CommandKind.Macro) throw NEEDS_EXPANSION;
    if (command?.kind === CommandKind.Relax && context === AtomContext.SimpleArgument) return EMPTY_ROW;
    if (command?.kind === CommandKind.BraketSpacing) {
      return this.muSpaceMarkup(command.name === "\uE002" ? 4 : 5, style);
    }

    if (command === undefined ||
      (context === AtomContext.SimpleArgument &&
        command.kind !== CommandKind.Spacing && command.kind !== CommandKind.Verb)) {
      const problem = context === AtomContext.SimpleArgument
        ? "Expected a grouped argument for \\"
        : "Unsupported command \\";
      throw new Failure(problem + shortName(this.source.slice(start + 1, this.position)), start);
    }
    const { name, kind } = command;
    switch (kind) {
      case CommandKind.PlainFraction:
        return "<mfrac>" + this.readFractionBody(depth, font, style) + "</mfrac>";
      case CommandKind.Fraction: {
        let opening = "";
        let closing = "";
        let rule: FractionRule = "default";
        let forcedStyle: MathStyle | undefined;
        if (name === "genfrac") {
          opening = this.readGenfracDelimiter(depth, style, false);
          closing = this.readGenfracDelimiter(depth, style, true);
          const sizeAndStyle = this.readGenfracSizeAndStyle(depth);
          rule = sizeAndStyle.rule;
          forcedStyle = sizeAndStyle.style;
        } else {
          if (name[0] === "d" || name === "cfrac") forcedStyle = MathStyle.Display;
          else if (name[0] === "t") forcedStyle = MathStyle.Text;
          if (name.endsWith("binom")) {
            opening = "(";
            closing = ")";
            rule = "none";
          }
        }
        const body = this.readFractionBody(depth, font, forcedStyle ?? style);
        return fraction(body, rule, opening, closing, forcedStyle);
      }
      case CommandKind.Sqrt: {
        if (this.skipSpace() !== Code.OpenBracket) {
          if (this.atControl("relax")) {
            throw new Failure("Got group of unknown type: 'internal'", this.position);
          }
          return "<msqrt>" +
            this.readArgument(depth + 1, font, style, AtomContext.Argument, false, true) + "</msqrt>";
        }
        this.position++;
        const index = row(this.withSpacingStyle(style, () =>
          this.readList(End.Index, depth + 1, font, MathStyle.ScriptScript)));
        const radicand = this.readArgument(depth + 1, font, style);
        return "<mroot>" + radicand + index + "</mroot>";
      }
      case CommandKind.Left: {
        const opening = rowFence(this.readDelimiter(delimiters), "prefix");
        this.fenceDepth++;
        let body: string;
        try {
          body = this.readList(End.Fence, depth + 1, font, style);
        } finally {
          this.fenceDepth--;
        }
        const shape = this.shapeOf(body);
        const closing = rowFence(this.readDelimiter(delimiters), "postfix");
        this.listShape = opening === "<mrow>" && closing === "</mrow>" ? rowShape(shape) : Shape.One;
        return opening + body + closing;
      }
      case CommandKind.Right:
        throw new Failure("Unexpected \\right", start);
      case CommandKind.Begin:
        return this.readTable(start, depth + 1, font);
      case CommandKind.MathChoice:
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\mathchoice", start);
        }
        return this.readMathChoice(depth, font, style);
      case CommandKind.Mathrm:
      case CommandKind.Font: {
        const selected = mathFonts[name] ?? "";
        if (selected === "boldsymbol") {
          const argumentStart = this.position;
          const body = this.readArgument(depth + 1, "boldsymbol", style, AtomContext.SimpleArgument);
          const raw = this.source.slice(argumentStart, this.position);
          return this.boldSymbolMarkup(raw, body);
        }
        return this.readArgument(depth + 1, selected, style, AtomContext.SimpleArgument);
      }
      case CommandKind.FontDeclaration:
        return { declaration: "font", font: fontDeclarations[name] ?? "" };
      case CommandKind.Style:
        return { declaration: "style", style: mathStyles[name]! };
      case CommandKind.Text:
      case CommandKind.TextFont: {
        const plain = this.readPlainText(depth + 1);
        if (plain !== undefined) return variantTextMarkup(plain, textFonts[name] ?? "");
        return this.readTextCommand(name, depth);
      }
      case CommandKind.OperatorName:
        return this.readOperatorName(name, depth, style);
      case CommandKind.Accent: {
        const accent = accents[name]!;
        return '<mover accent="true">' + this.readArgument(depth + 1, font, style) + accent + "</mover>";
      }
      case CommandKind.MathClass: {
        if (this.atUnbracedRelax()) {
          throw new Failure("Got group of unknown type: 'internal'", this.position);
        }
        const argumentStart = this.position;
        const body = this.readFlatArgument(depth + 1, font, style, false, true);
        let raw = this.source.slice(argumentStart, this.position);
        if (this.source.charCodeAt(argumentStart) === Code.OpenBrace && raw.endsWith("}")) {
          raw = raw.slice(1, -1);
        }
        return mathClassMarkup(name, body, startsWithNonCharacterFunction(raw), this.preExpanded);
      }
      case CommandKind.MathOp: {
        if (this.atUnbracedRelax()) {
          throw new Failure("Got group of unknown type: 'internal'", this.position);
        }
        const body = this.readFlatArgument(depth + 1, font, style, false, true);
        const atom: Operator = { kind: "mathop", markup: "<mo>" + body + "</mo>", defaultLimits: "side" };
        return atom;
      }
      case CommandKind.Kern: {
        const length = this.readLength(true);
        this.rememberSizeSpace();
        return length.unit === "mu" ? this.muSpaceMarkup(length.number, style) : spaceMarkup(this.lengthEm(length, style));
      }
      case CommandKind.Relax: {
        const next = this.skipSpace();
        return isScript(next) ? this.readScripts(EMPTY_ROW, next, depth, font, style) : "";
      }
      default:
        return this.readOtherCommand(command, start, depth, font, style, context);
    }
  }

  private readTextCommand(name: string, depth: number): string {
    const derived = applyTextFontState(DEFAULT_TEXT_STATE, name);
    const arg = this.readTextArgumentItems(depth + 1, derived, false);
    if (!arg.complex) {
      const variant = textFonts[name] ?? "";
      if (arg.legacy === "" &&
        (name !== "text" || this.emptyTextMrowDepth > 0 || depth > 0)) {
        return EMPTY_ROW;
      }
      return textGroupMarkup(arg.legacy, variant);
    }
    const nodes = mergeTextItems(arg.items);
    const literalSpaces = textStateVariant(derived) !== "";
    if (name === "hbox") {
      return "<mrow>" + serializeTextNodes(nodes, literalSpaces) + "</mrow>";
    }
    return nodes.length === 0 ? "<mrow></mrow>" : renderTextExpression(nodes, literalSpaces);
  }

  private readOperatorName(name: string, depth: number, style: MathStyle): Atom {
    const star = name === "operatorname" && this.skipSpace() === Code.Star;
    if (star) this.position++;
    const movable = star || name === "operatornamewithlimits";
    const labelStart = this.position;
    let label = this.readPlainOperatorLabel(depth + 1, style);
    let labelMarkup: string | undefined;
    if (label !== undefined) {
      // The label is already complete.
    } else if (this.skipSpace() === Code.OpenBrace) {
      this.position = labelStart;
      this.skipSpace();
      this.position++;
      let mathError: Failure | undefined;
      this.emptyTextMrowDepth++;
      this.scannedArgumentDepth++;
      try {
        labelMarkup = this.readList(End.Group, depth + 1, "normal", style);
      } catch (error) {
        if (!isFailure(error)) throw error;
        mathError = error;
      } finally {
        this.scannedArgumentDepth--;
        this.emptyTextMrowDepth--;
      }
      if (mathError !== undefined) {
        this.position = labelStart;
        try {
          label = this.readText(depth + 1, "operator");
        } catch {
          throw mathError;
        }
      }
    } else {
      this.position = labelStart;
      const code = this.skipSpace();
      if (code === End.Source || code === Code.CloseBrace || isScript(code)) {
        label = this.readText(depth + 1, "operator");
      } else {
        try {
          labelMarkup = this.readUnbracedOperatorLabel(depth, style);
        } catch (error) {
          if (!isFailure(error)) throw error;
          this.position = labelStart;
          label = this.readText(depth + 1, "operator");
        }
      }
    }
    if (!movable && !this.expansion && this.skipSpace() === Code.Backslash && this.atControl("limits")) {
      this.position += 7;
    }
    if (label !== undefined) return namedOperator(label, movable ? "movable" : "side");
    const operatorText = operatorNameString(labelMarkup!);
    return operatorText !== undefined
      ? namedOperator(operatorText, movable ? "movable" : "side")
      : operatorNameMarkup(labelMarkup!, movable ? "movable" : "side");
  }

  // Less common commands are apart, so the first formulas compile less code.
  private readOtherCommand(
    command: Command, start: number, depth: number, font: MathFont, style: MathStyle, context: AtomContext,
  ): ListItem {
    const { name, kind } = command;
    switch (kind) {
      case CommandKind.Limits:
        throw new Failure("\\" + name + " requires an operator", start);
      case CommandKind.Color:
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\color", start);
        }
        return { declaration: "color", color: this.readColor() };
      case CommandKind.TextColor: {
        const color = this.readColor();
        const body = this.readArgument(depth + 1, font, style);
        return '<mstyle mathcolor="' + color + '">' + body + "</mstyle>";
      }
      case CommandKind.Enclose: {
        const notation = encloseNotations[name]!;
        const body = this.readArgument(depth + 1, font, style);
        return '<menclose notation="' + notation + '">' + body + "</menclose>";
      }
      case CommandKind.Boxed: {
        const body = this.readArgument(depth + 1, font, MathStyle.Display);
        return '<menclose notation="box"><mstyle' + fractionAttributes[MathStyle.Display] + ">" +
          body + "</mstyle></menclose>";
      }
      case CommandKind.Stack: {
        const label = this.withSpacingStyle(style, () =>
          this.readArgument(depth + 1, font, scriptStyle(style)));
        const base = this.readFlatArgument(depth + 1, font, style);
        const stack = name === "underset"
          ? '<munder><mo>' + base + "</mo>" + label + "</munder>"
          : '<mover><mo>' + base + "</mo>" + label + "</mover>";
        const outer = name === "stackrel" || isBinRelMarkup(base) ? "mo" : "mi";
        return "<" + outer + ">" + stack + "</" + outer + ">";
      }
      case CommandKind.DelimiterSize: {
        const sizing = delimiterSizes[name]!;
        const delimiter = this.readDelimiter(delimiters);
        return token("mo", delimiter, ' fence="' + sizing.fence + '" stretchy="true" minsize="' +
          sizing.size + '" maxsize="' + sizing.size + '"');
      }
      case CommandKind.Not:
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\not", start);
        }
        return { declaration: "not" };
      case CommandKind.Mod:
        return this.modMarkup(style);
      case CommandKind.HorizontalMark: {
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\" + name, start);
        }
        const body = this.readArgument(depth + 1, font, MathStyle.Display, AtomContext.SimpleArgument);
        return horizontalMark(body, name as keyof typeof horizontalMarks, !isOperatorFragment(body));
      }
      case CommandKind.Underline:
        return '<munder accentunder="true">' + this.readArgument(depth + 1, font, style) +
          '<mo stretchy="true">‾</mo></munder>';
      case CommandKind.Infix:
        return { infix: infixFractions.get(name)!, position: start };
      case CommandKind.Arrow: {
        const arrow = extensibleArrows[name]!;
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\" + name, start);
        }
        const labelStyle = scriptStyle(style);
        let below = "";
        if (this.skipSpace() === Code.OpenBracket) {
          this.position++;
          below = arrowLabel(row(this.withSpacingStyle(style, () =>
            this.readList(End.Index, depth + 1, font, labelStyle))));
        }
        const above = arrowLabel(this.withSpacingStyle(style, () =>
          this.readArgument(depth + 1, font, labelStyle, AtomContext.SimpleArgument)));
        const base = token("mo", arrow, ' stretchy="true" minsize="3.0em"');
        return token(below ? "munderover" : "mover", base + below + above);
      }
      case CommandKind.TextAccent: {
        if (context === AtomContext.Argument) {
          throw new Failure("Expected a grouped argument for \\" + name, start);
        }
        const glyph = mathTextAccents[name]!;
        const base = this.readAccentArgument(depth + 1, font, style, isLetter(name.charCodeAt(0)));
        return '<mover accent="true">' + base + "<mo>" + glyph + "</mo></mover>";
      }
      case CommandKind.Middle: {
        if (this.fenceDepth <= 0) throw new Failure("\\middle without preceding \\left", start);
        const delimiter = this.readDelimiter(middleDelimiters);
        return '<mo fence="true" lspace="0.05em" rspace="0.05em">' + delimiter + "</mo>";
      }
      case CommandKind.Spacing: {
        const markup = name === "enskip" ? '<mspace width="0.5em"></mspace>' :
          this.muSpaceMarkup(name === "negmedspace" ? -4 : -5, style);
        return this.appendScriptsOnEmptyBase(markup, depth, font, style);
      }
      case CommandKind.Sizing:
        return { declaration: "size", size: mathSizes[name]!, category: mathSizeCategories[name] ?? 0 };
      case CommandKind.Expansion:
        throw NEEDS_EXPANSION;
      case CommandKind.DotsOrd:
        if (!this.preExpanded) throw new Failure("Unsupported command \\@dotsord", start);
        this.mathPeriodOrd = true;
        return "";
      default:
        return this.readRareCommand(command, start, depth, font, style, context);
    }
  }

  private readRareCommand(
    command: Command, start: number, depth: number, font: MathFont, style: MathStyle, context: AtomContext,
  ): ListItem {
    const { name, kind } = command;
    switch (kind) {
      case CommandKind.Phantom: {
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\" + name, start);
        }
        const dimensions = name === "smash" ? this.readSmashDimensions() :
          name === "hphantom" ? ZERO_HEIGHT_AND_DEPTH : name === "vphantom" ? ' width="0"' : "";
        const argument = this.readArgument(depth + 1, font, style, AtomContext.SimpleArgument);
        // Keep operator spacing inside the box and start its scripts uncramped.
        let box: string;
        if (name === "smash") {
          box = token("mrow", argument, ' style="display:inline-flex;math-shift:normal"');
          box = token("mpadded", box, dimensions);
        } else {
          let inner: string;
          if (argument === EMPTY_ROW || argument === "") {
            inner = "";
          } else {
            const unwrapped = unwrapOuterRow(argument);
            const elements = unwrapped === "" ? [] : topLevelElements(unwrapped);
            inner = elements.length > 1
              ? unwrapped
              : token("mrow", argument, ' style="display:inline-flex;math-shift:normal"');
          }
          box = token("mphantom", inner, ' aria-hidden="true"');
          if (dimensions) box = token("mpadded", box, dimensions);
        }
        return this.appendScriptsOnEmptyBase(box, depth, font, style);
      }
      case CommandKind.Substack:
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\substack", start);
        }
        return this.readSubstack(depth + 1, font);
      case CommandKind.TextBox: {
        const box = textBoxes[name]!;
        if (box === "box" || box === "actuarial") {
          const arg = this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
          return '<menclose notation="' + box + '"><mstyle' + fractionAttributes[MathStyle.Text] + ">" +
            this.topLevelTextMarkup(arg, false) + "</mstyle></menclose>";
        }
        if (box === "colorbox") {
          const color = this.readColor();
          const arg = this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
          return '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" mathbackground="' +
            color + '"><mstyle' + fractionAttributes[MathStyle.Text] + ">" +
            this.topLevelTextMarkup(arg, false) + "</mstyle></mpadded>";
        }
        const border = this.readColor();
        const background = this.readColor();
        const arg = this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
        return '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" style="border: 0.04em solid ' +
          border + '" mathbackground="' + background + '"><mstyle' + fractionAttributes[MathStyle.Text] +
          ">" + this.topLevelTextMarkup(arg, false) + "</mstyle></mpadded>";
      }
      case CommandKind.BinRel: {
        this.emptyTextMrowDepth++;
        try {
          this.skipSpace();
          const firstStart = this.position;
          const first = this.readFlatArgument(depth + 1, font, style);
          const firstEnd = this.position;
          let raw = this.source.slice(firstStart, firstEnd);
          if (this.source.charCodeAt(firstStart) === Code.OpenBrace && raw.endsWith("}")) {
            raw = raw.slice(1, -1);
          }
          const className = classifyBinRelArgument(raw, first);
          this.skipSpace();
          const bodyStart = this.position;
          const body = this.readFlatArgument(depth + 1, font, style);
          let rawBody = this.source.slice(bodyStart, this.position);
          const bracedBody = this.source.charCodeAt(bodyStart) === Code.OpenBrace;
          if (bracedBody && rawBody.endsWith("}")) rawBody = rawBody.slice(1, -1);
          const normalizedBody = !bracedBody && body === EMPTY_ROW ? "" : body;
          return mathClassMarkup("math" + (className ?? "ord"), normalizedBody,
            startsWithNonCharacterFunction(rawBody), this.preExpanded);
        } finally {
          this.emptyTextMrowDepth--;
        }
      }
      case CommandKind.HtmlMathml: {
        this.emptyTextMrowDepth++;
        try {
          this.readFlatArgument(depth + 1, font, style);
          const mathml = this.readFlatArgument(depth + 1, font, style);
          if (mathml === "") return EMPTY_ROW;
          return !isOperatorFragment(mathml) && topLevelCount(mathml) > 1
            ? row(mathml) : mathml;
        } finally {
          this.emptyTextMrowDepth--;
        }
      }
      case CommandKind.Rule:
        return this.readRuleMarkup(style);
      case CommandKind.Lap: {
        const body = unwrapSingleRow(this.readArgument(depth + 1, font, style));
        const offset = name === "mathllap" ? ' lspace="-1width"' :
          name === "mathclap" ? ' lspace="-0.5width"' : "";
        return "<mpadded" + offset + ' width="0px">' + body + "</mpadded>";
      }
      case CommandKind.Pmb:
        return '<mstyle style="text-shadow: 0.02em 0.01em 0.04px">' +
          this.readFlatArgument(depth + 1, font, style) + "</mstyle>";
      case CommandKind.Vcenter: {
        const body = unwrapSingleRow(this.readArgument(depth + 1, font, style));
        return '<mrow><mpadded class="vcenter">' + body + "</mpadded></mrow>";
      }
      case CommandKind.RaiseBox: {
        const { size, arg } = this.readRaiseBoxArguments(depth);
        return '<mpadded voffset="' + size.number + size.unit + '">' +
          '<mstyle scriptlevel="0" displaystyle="false">' + this.topLevelTextMarkup(arg, false) +
          "</mstyle></mpadded>";
      }
      case CommandKind.ReflectBox: {
        const arg = this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
        return '<mstyle scriptlevel="0" displaystyle="false">' + this.topLevelTextMarkup(arg, false) + "</mstyle>";
      }
      case CommandKind.MathReflectBox:
        return unwrapSingleRow(this.readArgument(depth + 1, font, style));
      case CommandKind.Verb:
        return this.readVerb(start);
      case CommandKind.Tag: {
        if (!this.displayMode) throw new Failure("\\tag works only in display equations", start);
        let starred = false;
        if (name === "tag") {
          starred = this.skipSpace() === Code.Star;
          if (starred) this.position++;
        }
        const literal = name === "tag@literal" || starred;
        const label = this.readTagText(depth + 1);
        let markup: string;
        if (literal) {
          markup = label.complex
            ? renderTextExpression(mergeTextItems(label.items), false)
            : label.legacy === "" ? EMPTY_ROW : textGroupMarkup(label.legacy, "");
        } else if (label.complex) {
          const nodes = mergeTextItems(label.items);
          const items: TextItem[] = [{ kind: "text", text: "(", variant: "" }];
          if (nodes.length === 0) items.push({ kind: "markup", markup: EMPTY_ROW });
          else if (nodes.length === 1) items.push(nodes[0]!);
          else items.push({ kind: "markup", markup: "<mrow>" + serializeTextNodes(nodes, false) + "</mrow>" });
          items.push({ kind: "text", text: ")", variant: "" });
          markup = renderTextExpression(mergeTextItems(items), false);
        } else if (label.legacy === "") {
          markup = "<mrow><mtext>(</mtext><mrow></mrow><mtext>)</mtext></mrow>";
        } else {
          markup = textGroupMarkup("(" + label.legacy + ")", "");
        }
        const target = this.tagContexts.at(-1);
        if (target !== undefined) {
          if (target.manual) throw new Failure("Multiple \\tag", start);
          target.manual = true;
        } else {
          if (this.topTag !== undefined) throw new Failure("Multiple \\tag", start);
          this.topTag = markup;
        }
        const next = this.skipSpace();
        return isScript(next)
          ? this.readScripts(EMPTY_ROW, next, depth, font, style) : "";
      }
      case CommandKind.NoTag: {
        const target = this.tagContexts.at(-1);
        if (target !== undefined) target.notag = true;
        return "";
      }
      case CommandKind.Field: {
        const field = fieldAccents[name]!;
        if (context !== AtomContext.List) {
          throw new Failure("Expected a grouped argument for \\" + name, start);
        }
        const body = this.readArgument(depth + 1, font, style, AtomContext.SimpleArgument);
        const [glyph, placement] = field;
        const symbol = '<mo stretchy="' + (placement !== "fixed") + '">' + glyph + "</mo>";
        return placement === "under"
          ? '<munder accentunder="true">' + body + symbol + "</munder>"
          : '<mover accent="true">' + body + symbol + "</mover>";
      }
      case CommandKind.DotsISpace:
        if (!this.preExpanded) throw new Failure("Unsupported command \\@dotsispacing", start);
        return this.muSpaceMarkup(-3, style);
      case CommandKind.Char: {
        const code = this.readAttCharCode();
        const character = String.fromCodePoint(code);
        const markup = /^[0-9]$/.test(character)
          ? "<mn>" + character + "</mn>"
          : '<mi mathvariant="normal">' +
            escapeText(literalCharReplacements[code] ?? character) + "</mi>";
        return font ? applyFont(markup, font) : markup;
      }
      case CommandKind.Href: {
        const href = this.readUrlArgument();
        const body = this.readArgument(depth + 1, font, style);
        if (!this.isTrusted({ command: "\\href", url: href })) {
          return this.unsupportedCommand("\\href");
        }
        return addRootAttribute(unwrapSingleRow(body), "href", href);
      }
      case CommandKind.Url: {
        const href = this.readUrlArgument();
        if (!this.isTrusted({ command: "\\url", url: href })) {
          return this.unsupportedCommand("\\url");
        }
        return this.urlMarkup(href);
      }
      case CommandKind.Html: {
        const value = this.readRawArgument();
        const body = unwrapSingleRow(this.readArgument(depth + 1, font, style));
        const context = this.htmlTrustContext(name, value, start);
        if (!this.isTrusted(context)) return this.unsupportedCommand("\\" + name);
        return body;
      }
      case CommandKind.IncludeGraphics: {
        this.skipSpace();
        let optionAttributes = "";
        if (this.source.charCodeAt(this.position) === Code.OpenBracket) {
          optionAttributes = this.readRawBracketArgument();
        }
        const src = this.readUrlArgument();
        let width = { number: 0, unit: "em" };
        let height = { number: 0.9, unit: "em" };
        let totalheight = { number: 0, unit: "em" };
        let alt = "";
        for (const attribute of optionAttributes.split(",")) {
          const keyVal = attribute.split("=");
          if (keyVal.length !== 2) continue;
          const key = keyVal[0]!.trim();
          const value = keyVal[1]!.trim();
          switch (key) {
            case "alt": alt = value; break;
            case "width": width = this.parseGraphicSize(value); break;
            case "height": height = this.parseGraphicSize(value); break;
            case "totalheight": totalheight = this.parseGraphicSize(value); break;
            default: throw new Failure("Invalid key: '" + key + "' in \\includegraphics.", start);
          }
        }
        if (alt === "") {
          alt = src.replace(/^.*[\\/]/, "");
          alt = alt.substring(0, alt.lastIndexOf("."));
        }
        if (!this.isTrusted({ command: "\\includegraphics", url: src })) {
          return this.unsupportedCommand("\\includegraphics");
        }
        let markup = "<mglyph alt=\"" + escapeMarkup(alt) + "\"";
        const heightEm = calculateGraphicSize(height);
        let depth = 0;
        if (totalheight.number > 0) {
          depth = calculateGraphicSize(totalheight) - heightEm;
          markup += " valign=\"" + makeEm(-depth) + "\"";
        }
        markup += " height=\"" + makeEm(heightEm + depth) + "\"";
        if (width.number > 0) markup += " width=\"" + makeEm(calculateGraphicSize(width)) + "\"";
        return markup + " src=\"" + escapeMarkup(src) + "\"></mglyph>";
      }
      default:
        throw new Failure("Unsupported command \\" + shortName(name), start);
    }
  }

  private readPlainOperatorLabel(depth: number, style: MathStyle): string | undefined {
    if (depth > MAX_DEPTH || this.skipSpace() !== Code.OpenBrace) return undefined;
    const { source } = this;
    let start = this.position + 1;
    let end = start;
    let label = "";
    for (;;) {
      let code = source.charCodeAt(end);
      while (isLetter(code) || isDigit(code)) code = source.charCodeAt(++end);
      if (end === start) return undefined;
      if (code === Code.CloseBrace) break;
      // A thin space between words is text unless scripts make its width depend on the style.
      if (code !== Code.Backslash || source.charCodeAt(end + 1) !== Code.Comma || style > MathStyle.Text ||
        this.sizeCategory !== undefined || !isLetter(source.charCodeAt(end + 2)) || isDigit(source.charCodeAt(end - 1))) {
        return undefined;
      }
      label += source.slice(start, end) + "\u2009";
      start = end += 2;
    }
    this.position = end + 1;
    return label + source.slice(start, end);
  }

  private isPrimitiveArgumentCommand(command: Command): boolean {
    const { name, kind } = command;
    if (command.atom !== undefined) {
      if (typeof command.atom === "string") {
        return name !== "," && name !== ":" && name !== ";" && name !== "!" &&
          name !== ">" && name !== "quad" && name !== "qquad" &&
          name !== "enspace" && name !== "thinspace" && name !== "medspace" &&
          name !== "thickspace" && name !== "negthinspace";
      }
      return name === "int" || name === "iint" || name === "iiint" ||
        name === "oint" || name === "oiint" || name === "oiiint";
    }
    switch (kind) {
      case CommandKind.PlainFraction:
      case CommandKind.Fraction:
        return true;
      case CommandKind.Font:
        return name !== "boldsymbol" && name !== "bm";
      case CommandKind.Text:
      case CommandKind.TextFont:
        return name !== "hbox";
      default:
        return false;
    }
  }

  private readAccentArgument(
    depth: number, font: MathFont, style: MathStyle, skipLeadingSpace: boolean,
  ): string {
    this.emptyTextMrowDepth++;
    try {
      return this.readAccentArgumentCore(depth, font, style, skipLeadingSpace);
    } finally {
      this.emptyTextMrowDepth--;
    }
  }

  private readAccentArgumentCore(
    depth: number, font: MathFont, style: MathStyle, skipLeadingSpace: boolean,
  ): string {
    this.checkDepth(depth);
    const { source } = this;
    let code: number;
    if (skipLeadingSpace) {
      code = this.skipSpace();
    } else {
      code = source.charCodeAt(this.position);
      // Control-symbol accents do not skip spaces, but comments leave KaTeX's token stream.
      while (code === Code.Percent) {
        this.position++;
        while (this.position < source.length) {
          const current = source.charCodeAt(this.position);
          if (current === Code.LineFeed) break;
          this.position++;
        }
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
        code = source.charCodeAt(this.position);
      }
      if (isSpace(code)) throw new Failure("Expected a math argument", this.position);
    }
    if (code === End.Source || code === Code.CloseBrace || isScript(code)) {
      throw new Failure("Expected a math argument", this.position);
    }
    if (code === Code.OpenBrace) {
      this.position++;
      return this.readGroup(depth + 1, font, style);
    }
    if (code === Code.Backslash) {
      const start = this.position;
      this.position++;
      const command = this.readKnownCommand();
      if (command === undefined || command.name === "relax") {
        throw new Failure("Expected a math argument", start);
      }
      if (command.kind === CommandKind.Macro) throw NEEDS_EXPANSION;
      if (command.kind === CommandKind.Not) return NOT_SLASH;
      if (!this.isPrimitiveArgumentCommand(command)) {
        throw new Failure("Expected a math argument", start);
      }
      const atom = this.readCommand(command, start, depth, font, style, AtomContext.Argument);
      if (typeof atom !== "string" &&
        ("infix" in atom || "declaration" in atom || "prefix" in atom)) {
        throw new Failure("Expected a math argument", start);
      }
      return argumentMarkup(atom);
    }
    return this.readArgument(depth, font, style, AtomContext.SimpleArgument);
  }

  private readUnbracedOperatorLabel(depth: number, style: MathStyle): string {
    const { source } = this;
    const start = this.position;
    const code = source.charCodeAt(start);
    let tokenSource: string;
    if (code === Code.Backslash) {
      this.position++;
      if (source.startsWith("verb", start + 1) &&
        !isLetter(source.charCodeAt(start + 5))) {
        let p = start + 5;
        if (source.charCodeAt(p) === Code.Star) p++;
        const delimiter = String.fromCodePoint(source.codePointAt(p)!);
        p += delimiter.length;
        let close = -1;
        for (let i = p; i < source.length; i++) {
          const c = source.charCodeAt(i);
          if (c === Code.LineFeed || c === Code.CarriageReturn) break;
          if (source.startsWith(delimiter, i)) {
            close = i;
            break;
          }
        }
        if (close >= 0) this.position = close + delimiter.length;
        else this.readKnownCommand();
      } else {
        this.readKnownCommand();
      }
      tokenSource = source.slice(start, this.position);
    } else {
      const point = source.codePointAt(start)!;
      this.position = start + (point > 0xffff ? 2 : 1);
      while (this.position < source.length &&
        isCombiningAccent(source.charCodeAt(this.position))) {
        this.position++;
      }
      tokenSource = source.slice(start, this.position);
    }
    const sub = new Parser(tokenSource, undefined, this.displayMode, this.trust, this.preExpanded);
    try {
      return sub.readList(End.Source, depth + 1, "normal", style);
    } catch (error) {
      if (isFailure(error)) {
        throw new Failure(error.message, start + error.position);
      }
      throw error;
    }
  }

  private boldSymbolMarkup(raw: string, body: string): string {
    if (raw.length > 32 || body.length > 96) return this.buildBoldSymbol(raw, body);
    const key = raw + "\u0000" + body;
    let markup = boldSymbolMarkups.get(key);
    if (markup === undefined) {
      markup = this.buildBoldSymbol(raw, body);
      if (boldSymbolMarkups.size < 256) boldSymbolMarkups.set(key, markup);
    }
    return markup;
  }
  private buildBoldSymbol(raw: string, body: string): string {
    if (this.isCharacterBoxSource(raw)) {
      const content = unwrapSingleRow(body);
      const token = /^<(mi|mo|mn)([^>]*)>([^<]*)<\/\1>$/.exec(content);
      if (token) {
        if (token[1] === "mn") return "<mi" + content.slice(3, -5) + "</mi>";
        if (token[1] === "mo" && token[2] === "" && token[3] === "⋅") return "<mi>⋅</mi>";
        if (token[1] === "mi") return content === NOT_SLASH ? "<mi>" + content + "</mi>" : content;
        if (token[1] === "mo") {
          if (!content.includes("largeop=\"true\"") && !isBinRelMarkup(content)) {
            return content.replace(/^<mo/, "<mi").replace(/<\/mo>$/, "</mi>");
          }
          return content;
        }
      }
    }
    const wrapped = body.startsWith("<mrow>") && body.endsWith("</mrow>");
    const content = wrapped ? body.slice(6, -7) : body;
    const elements = topLevelElements(content);
    const outer = elements.length > 0 && isBinRelMarkup(elements[0]!) ? "mo" : "mi";
    const inner = body === EMPTY_ROW ? EMPTY_ROW :
      elements.length > 1 && wrapped ? "<mrow>" + content + "</mrow>" : content;
    return "<" + outer + ">" + inner + "</" + outer + ">";
  }
  private isCharacterBoxSource(raw: string): boolean {
    const tokens = macroTokens(raw).reverse()
      .filter((token) => token.comment === undefined && token.text !== " " &&
        token.text !== SHOW_SPACE_MARKER && token.text !== "\\nonumber" &&
        token.text !== "\\notag" && token.text !== "\\relax");
    return this.isCharacterBoxTokens(tokens);
  }

  private isCharacterBoxTokens(tokens: MacroToken[]): boolean {
    if (tokens.length === 0) return false;
    if (tokens.length === 1) {
      const text = tokens[0]!.text;
      if (text === "{" || text === "}") return false;
      if (text.charCodeAt(0) === Code.Backslash) {
        const atom = commandAtom(text.slice(1));
        return typeof atom === "string" &&
          (atom.startsWith("<mi") || atom.startsWith("<mo"));
      }
      return true;
    }
    const first = tokens[0]!;
    if (first.text === "{") {
      let depth = 0;
      for (let i = 0; i < tokens.length; i++) {
        const text = tokens[i]!.text;
        if (text === "{") depth++;
        else if (text === "}" && --depth === 0) {
          if (i !== tokens.length - 1) return false;
          return this.isCharacterBoxTokens(tokens.slice(1, -1));
        }
      }
      return false;
    }
    if (first.text.charCodeAt(0) === Code.Backslash) {
      const font = mathFonts[first.text.slice(1)];
      if (font !== undefined && font !== "boldsymbol") {
        const rest = tokens.slice(1);
        if (rest.length === 0) return false;
        if (rest[0]!.text === "{") {
          let depth = 0;
          for (let i = 0; i < rest.length; i++) {
            const text = rest[i]!.text;
            if (text === "{") depth++;
            else if (text === "}" && --depth === 0) {
              if (i !== rest.length - 1) return false;
              return this.isCharacterBoxTokens(rest.slice(1, -1));
            }
          }
          return false;
        }
        if (rest.length === 1) return this.isCharacterBoxTokens(rest);
      }
    }
    return false;
  }

  private readFlatArgument(
    depth: number, font: MathFont, style: MathStyle, allowDeclaration = true, primitive = false,
  ): string {
    this.checkDepth(depth);
    let code = this.source.charCodeAt(this.position);
    if (!(code > Code.Percent)) code = this.skipSpace();
    if (code === End.Source || code === Code.CloseBrace || isScript(code)) {
      throw new Failure("Expected a math argument", this.position);
    }
    if (code === Code.OpenBrace) {
      this.position++;
      if (!primitive) this.scannedArgumentDepth++;
      try {
        return this.readList(End.Group, depth + 1, font, style);
      } finally {
        if (!primitive) this.scannedArgumentDepth--;
      }
    }
    return this.readArgument(depth, font, style, AtomContext.Argument, allowDeclaration, primitive, true);
  }

  private atUnbracedRelax(): boolean {
    this.skipSpace();
    return this.atControl("relax");
  }

  private readLineBreakSize(style: MathStyle): string | undefined {
    if (this.source.charCodeAt(this.position) !== Code.OpenBracket) return undefined;
    this.position++;
    const { source } = this;
    const start = this.position;
    let depth = 0;
    let content = "";
    let closed = false;
    while (this.position < source.length) {
      const code = source.charCodeAt(this.position);
      if (code === Code.Percent) {
        this.position++;
        while (this.position < source.length) {
          const next = source.charCodeAt(this.position);
          if (next === Code.LineFeed) break;
          this.position++;
        }
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
        content += "{";
        this.position++;
        continue;
      }
      if (code === Code.CloseBrace) {
        if (depth > 0) depth--;
        content += "}";
        this.position++;
        continue;
      }
      if (code === Code.CloseBracket && depth === 0) {
        this.position++;
        closed = true;
        break;
      }
      const point = source.codePointAt(this.position)!;
      const character = String.fromCodePoint(point);
      content += character;
      this.position += character.length;
    }
    if (!closed) throw new Failure("Expected ] after a line break size", this.position);
    const match = /([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/.exec(content);
    if (!match) throw new Failure("Invalid size: '" + content + "'", start);
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid unit: '" + unit + "'", start);
    }
    const size: MathLength = { number: Number((match[1] ?? "") + match[2]!), unit };
    return ' height="' + formatEm(this.lengthEm(size, style)) + '"';
  }

  private readLineBreak(style: MathStyle): string {
    const size = this.readLineBreakSize(style);
    return '<mspace linebreak="newline"' + (size ?? "") + "></mspace>";
  }

  private scanBracedLength(start: number): { raw: string; end: number } | undefined {
    const { source } = this;
    let p = start;
    let depth = 1;
    let raw = "";
    while (p < source.length) {
      const code = source.charCodeAt(p);
      if (code === Code.Percent) {
        p++;
        while (p < source.length) {
          const next = source.charCodeAt(p);
          p++;
          if (next === Code.LineFeed) break;
        }
        continue;
      }
      if (isSpace(code) || code === TEXT_SPACE_MARKER_CODE) {
        do {
          p++;
        } while (p < source.length && (isSpace(source.charCodeAt(p)) ||
          source.charCodeAt(p) === TEXT_SPACE_MARKER_CODE));
        raw += " ";
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
        raw += "{";
        p++;
        continue;
      }
      if (code === Code.CloseBrace) {
        p++;
        depth--;
        if (depth === 0) return { raw, end: p };
        raw += "}";
        continue;
      }
      const point = source.codePointAt(p)!;
      const character = String.fromCodePoint(point);
      raw += character;
      p += character.length;
    }
    return undefined;
  }

  private expandSizeText(raw: string, position: number, textMode = false): string {
    if (!raw.includes("\\")) return raw;
    try {
      return new MacroExpander(raw, false, textMode ? "text" : "math", true).resolve(true).text;
    } catch (error) {
      if (isFailure(error)) throw new Failure(error.message, position);
      throw error;
    }
  }

  private lengthFromBracedText(raw: string, position: number, textMode = false): MathLength {
    const expanded = this.expandSizeText(raw, position, textMode);
    const match = /([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/.exec(expanded);
    if (!match) throw new Failure("Expected a length with a unit", position);
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid length unit " + JSON.stringify(unit), position);
    }
    return { number: Number((match[1] ?? "") + match[2]!), unit };
  }

  private macroBraceStartAt(position: number): number | undefined {
    if (this.localMacroBraceStarts !== undefined) return this.localMacroBraceStarts.get(position);
    return this.expansion?.macroBraceStarts?.get(position);
  }

  private rememberSizeSpace(): void {
    const { source } = this;
    let p = this.position;
    let code = source.charCodeAt(p);
    for (;;) {
      if (code === Code.Space || code === Code.Tab || code === Code.LineFeed ||
        code === Code.CarriageReturn || code === TEXT_SPACE_MARKER_CODE) {
        p++;
        code = source.charCodeAt(p);
        continue;
      }
      if (code === Code.Percent) {
        p++;
        while (p < source.length && source.charCodeAt(p) !== Code.LineFeed) p++;
        if (p < source.length) p++;
        code = source.charCodeAt(p);
        continue;
      }
      break;
    }
    if (code !== Code.Backslash) return;
    const next = source.charCodeAt(p + 1);
    if (next === Code.Space || next === Code.Tab || next === Code.LineFeed ||
      next === Code.CarriageReturn) {
      (this.sizeSpaceStarts ??= new Set()).add(p);
    }
  }

  private readLength(allowBlank = false, textMode = false): MathLength {
    const start = this.position;
    let code = this.source.charCodeAt(this.position);
    if (!(code > Code.Percent) || code === TEXT_SPACE_MARKER_CODE) code = this.skipSpace();
    if (code === Code.OpenBrace) {
      const macroBrace = this.macroBraceStartAt(this.position);
      if (macroBrace !== undefined) throw new Failure("Invalid size: '{'", macroBrace);
      this.position++;
      const scan = this.scanBracedLength(this.position);
      if (scan === undefined) throw new Failure("Expected } after a length", this.source.length);
      this.position = scan.end;
      if (allowBlank && scan.raw === "") return { number: 0, unit: "pt" };
      return this.lengthFromBracedText(scan.raw, start, textMode);
    }
    const plain = this.readPlainLength();
    if (plain !== undefined) return plain;
    const match = /^[ \t\r\n\uE008]*([-+]?)[ \t\r\n\uE008]*(\d+(?:\.\d*)?|\.\d+)[ \t\r\n\uE008]*([a-z]{2})[ \t\r\n\uE008]*/
      .exec(this.source.slice(this.position));
    if (!match) throw new Failure("Expected a length with a unit", start);
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid length unit " + JSON.stringify(unit), start);
    }
    this.position += match[0].length;
    return { number: Number((match[1] ?? "") + match[2]!), unit };
  }

  // Read a length without inner spaces. Anything else is left to the full pattern.
  private readPlainLength(): MathLength | undefined {
    const { source, position: start } = this;
    let p = start;
    let code = source.charCodeAt(p);
    if (code === Code.Plus || code === Code.Minus) code = source.charCodeAt(++p);
    let digits = 0;
    let value = 0;
    for (; isDigit(code); digits++) {
      value = value * 10 + code - 48;
      code = source.charCodeAt(++p);
    }
    const whole = code !== Code.Dot && digits < 10;
    if (code === Code.Dot) {
      code = source.charCodeAt(++p);
      for (; isDigit(code); digits++) code = source.charCodeAt(++p);
    }
    if (digits === 0) return undefined;
    let unit = "mu";
    if (source.charCodeAt(p + 1) === 109 && source.charCodeAt(p) === 101) unit = "em";
    else if (source.charCodeAt(p + 1) !== 117 || source.charCodeAt(p) !== 109) {
      unit = source.slice(p, p + 2);
      if (lengthUnits[unit] === undefined) return undefined;
    }
    const number = !whole ? Number(source.slice(start, p)) : source.charCodeAt(start) === Code.Minus ? -value : value;
    p += 2;
    code = source.charCodeAt(p);
    while (isSpace(code) || code === TEXT_SPACE_MARKER_CODE) code = source.charCodeAt(++p);
    this.position = p;
    return { number, unit };
  }

  private lengthFromLiteral(raw: string, position: number): MathLength {
    const normalized = raw.replace(/\uE008/g, " ");
    const match = /^[ \t\r\n]*([-+]?)[ \t\r\n]*(\d+(?:\.\d*)?|\.\d+)[ \t\r\n]*([a-z]{2})[ \t\r\n]*$/
      .exec(normalized);
    if (!match) throw new Failure("Expected a length with a unit", position);
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid length unit " + JSON.stringify(unit), position);
    }
    return { number: Number((match[1] ?? "") + match[2]!), unit };
  }

  private lengthEm(length: MathLength, style: MathStyle): number {
    if (length.unit === "mu") return length.number * this.muScaleFor(style) / 18;
    return length.number * lengthUnits[length.unit]! * lengthScale(this.spacingStyle ?? style);
  }

  private readVerbBody(start: number): string {
    const { source } = this;
    let star = false;
    if (source.charCodeAt(this.position) === Code.Star) {
      star = true;
      this.position++;
    }
    if (this.position >= source.length ||
      source.charCodeAt(this.position) === Code.LineFeed ||
      source.charCodeAt(this.position) === Code.CarriageReturn) {
      throw new Failure("\\verb ended by end of line instead of matching delimiter", start);
    }
    const delimiter = String.fromCodePoint(source.codePointAt(this.position)!);
    this.position += delimiter.length;
    const contentStart = this.position;
    let end = contentStart;
    while (end < source.length) {
      const code = source.charCodeAt(end);
      if (code === Code.LineFeed || code === Code.CarriageReturn) break;
      if (source.startsWith(delimiter, end)) break;
      end++;
    }
    if (end >= source.length || source.charCodeAt(end) === Code.LineFeed ||
      source.charCodeAt(end) === Code.CarriageReturn) {
      throw new Failure("\\verb ended by end of line instead of matching delimiter", start);
    }
    const body = source.slice(contentStart, end);
    this.position = end + delimiter.length;
    return star ? body.replace(/ /g, "\u2423") : body.replace(/ /g, "\u00a0");
  }

  private readVerb(start: number): string {
    return '<mtext mathvariant="monospace">' + escapeText(this.readVerbBody(start)) + "</mtext>";
  }

  private readColor(): string {
    const code = this.skipSpace();
    if (code === Code.OpenBrace) {
      this.position++;
      const { source } = this;
      const start = this.position;
      let end = start;
      let raw = "";
      while (end < source.length) {
        const current = source.charCodeAt(end);
        if (current === Code.Percent) {
          end++;
          while (end < source.length) {
            const next = source.charCodeAt(end);
            end++;
            if (next === Code.LineFeed) break;
          }
          continue;
        }
        if (current === Code.CloseBrace) {
          this.position = end + 1;
          const match = /^(#[a-f0-9]{3,4}|#[a-f0-9]{6}|#[a-f0-9]{8}|[a-f0-9]{6}|[a-z]+)$/i.exec(raw);
          if (!match) throw new Failure("Invalid color " + JSON.stringify(raw), start);
          let color = match[0];
          if (/^[0-9a-f]{6}$/i.test(color)) color = "#" + color;
          return color;
        }
        if (current === Code.OpenBrace || current === Code.Backslash) {
          throw new Failure("Invalid color", start);
        }
        raw += source[end]!;
        end++;
      }
      throw new Failure("Expected } after a color", end);
    }
    if (code === End.Source || code === Code.CloseBrace) {
      throw new Failure("Expected a braced color", this.position);
    }
    const { source } = this;
    const start = this.position;
    let raw: string;
    if (code === Code.Backslash) {
      this.position++;
      this.readControlName();
      raw = source.slice(start, this.position);
    } else {
      const point = source.codePointAt(start)!;
      const character = String.fromCodePoint(point);
      this.position = start + character.length;
      while (this.position < source.length && isCombiningAccent(source.charCodeAt(this.position))) {
        this.position++;
      }
      raw = source.slice(start, this.position);
    }
    const match = /^(#[a-f0-9]{3,4}|#[a-f0-9]{6}|#[a-f0-9]{8}|[a-f0-9]{6}|[a-z]+)$/i.exec(raw);
    if (!match) throw new Failure("Invalid color " + JSON.stringify(raw), start);
    let color = match[0];
    if (/^[0-9a-f]{6}$/i.test(color)) color = "#" + color;
    return color;
  }

  private readFractionBody(depth: number, font: MathFont, style: MathStyle): string {
    const argumentStyle = fractionStyle(style);
    return this.withSpacingStyle(style, () => {
      const numerator = this.readArgument(depth + 1, font, argumentStyle, AtomContext.SimpleArgument);
      const denominator = this.readArgument(depth + 1, font, argumentStyle, AtomContext.SimpleArgument);
      return numerator + denominator;
    });
  }

  private findGroupEnd(open: number): number {
    const { source } = this;
    const length = source.length;
    let depth = 0;
    let position = open;
    while (position < length) {
      const code = source.charCodeAt(position);
      if (code === Code.Backslash) {
        position++;
        if (position >= length) return -1;
        if (isControlWordLetter(source.charCodeAt(position))) {
          position++;
          while (position < length && isControlWordLetter(source.charCodeAt(position))) position++;
        } else {
          const point = source.codePointAt(position)!;
          position += point > 0xffff ? 2 : 1;
        }
        continue;
      }
      if (code === Code.Percent) {
        position++;
        while (position < length && source.charCodeAt(position) !== Code.LineFeed) {
          position++;
        }
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
      } else if (code === Code.CloseBrace) {
        depth--;
        if (depth === 0) return position;
      }
      position++;
    }
    return -1;
  }

  private genfracDelimiterFromGroup(start: number, end: number, right: boolean): string {
    const { source } = this;
    let position = start;
    const skipIgnored = (): void => {
      while (position < end) {
        const code = source.charCodeAt(position);
        if (isSpace(code)) {
          position++;
          continue;
        }
        if (code === Code.Percent) {
          position++;
          while (position < end) {
            const current = source.charCodeAt(position);
            if (current === Code.LineFeed) {
              position++;
              break;
            }
            position++;
          }
          continue;
        }
        if (code === Code.Backslash && source.startsWith("\\relax", position) &&
          !isControlWordLetter(source.charCodeAt(position + 6))) {
          position += 6;
          while (position < end && isSpace(source.charCodeAt(position))) position++;
          continue;
        }
        break;
      }
    };
    skipIgnored();
    if (position >= end) return "";
    let token: string;
    if (source.charCodeAt(position) === Code.Backslash) {
      const tokenStart = position++;
      if (position >= end) return "";
      const controlWord = isControlWordLetter(source.charCodeAt(position));
      if (controlWord) {
        do {
          position++;
        } while (position < end && isControlWordLetter(source.charCodeAt(position)));
      } else {
        const point = source.codePointAt(position)!;
        position += point > 0xffff ? 2 : 1;
      }
      token = source.slice(tokenStart, position);
      if (controlWord) {
        while (position < end && isSpace(source.charCodeAt(position))) position++;
      }
    } else {
      const tokenStart = position;
      const point = source.codePointAt(position)!;
      position += point > 0xffff ? 2 : 1;
      while (position < end && isCombiningAccent(source.charCodeAt(position))) position++;
      token = source.slice(tokenStart, position);
    }
    skipIgnored();
    if (position !== end) return "";
    const map = right ? genfracRightDelimiterText : genfracLeftDelimiterText;
    return map[token] ?? "";
  }

  private readGenfracDelimiter(
    depth: number, style: MathStyle, right: boolean,
  ): string {
    this.checkDepth(depth);
    const code = this.skipSpace();
    if (code === End.Source || code === Code.CloseBrace) {
      throw new Failure("Expected a math argument", this.position);
    }
    if (code === Code.OpenBrace) {
      const open = this.position;
      const close = this.findGroupEnd(open);
      if (close < 0) throw new Failure("Expected }", this.source.length);
      const contentStart = open + 1;
      this.position = close + 1;
      this.parseRange(contentStart, close, depth + 1, style);
      return this.genfracDelimiterFromGroup(contentStart, close, right);
    }
    const start = this.position;
    if (code === Code.Backslash) {
      this.position++;
      this.readControlName();
    } else {
      const point = this.source.codePointAt(this.position)!;
      this.position += point > 0xffff ? 2 : 1;
      while (this.position < this.source.length &&
        isCombiningAccent(this.source.charCodeAt(this.position))) this.position++;
    }
    const token = this.source.slice(start, this.position);
    this.parseRange(start, this.position, depth + 1, style);
    const map = right ? genfracRightDelimiterText : genfracLeftDelimiterText;
    return map[token] ?? "";
  }

  private genfracStyleFirstNode(
    start: number, end: number,
  ): { kind: "none" } | { kind: "textord"; char: string } | { kind: "other" } {
    const { source } = this;
    let position = start;
    while (position < end) {
      const code = source.charCodeAt(position);
      if (isSpace(code)) return { kind: "other" };
      if (code === Code.Percent) {
        position++;
        while (position < end && source.charCodeAt(position) !== Code.LineFeed) {
          position++;
        }
        if (position < end) position++;
        continue;
      }
      if (code === Code.Backslash) {
        position++;
        if (position >= end) return { kind: "other" };
        let name: string;
        let controlWord = false;
        if (isControlWordLetter(source.charCodeAt(position))) {
          controlWord = true;
          const nameStart = position;
          do {
            position++;
          } while (position < end && isControlWordLetter(source.charCodeAt(position)));
          name = source.slice(nameStart, position);
          while (position < end && isSpace(source.charCodeAt(position))) position++;
        } else {
          const nameStart = position;
          const point = source.codePointAt(position)!;
          position += point > 0xffff ? 2 : 1;
          name = source.slice(nameStart, position);
        }
        if (controlWord && name === "relax") continue;
        if (controlWord && textFonts[name] !== undefined) return { kind: "other" };
        const value = textControls[name];
        if (value === undefined || value === "&#160;" || value === "\u0000" ||
          name === "textcopyright" || name === "textregistered") {
          return { kind: "other" };
        }
        return { kind: "textord", char: value.charAt(0) };
      }
      if (code === Code.OpenBrace || code === 36 ||
        code === Code.Superscript || code === Code.Subscript || code === 126) {
        return { kind: "other" };
      }
      const point = source.codePointAt(position)!;
      const character = String.fromCodePoint(point);
      position += character.length;
      if ((position < end && isCombiningAccent(source.charCodeAt(position))) ||
        decomposeUnicodeAccents(character) !== undefined) {
        return { kind: "other" };
      }
      return { kind: "textord", char: character };
    }
    return { kind: "none" };
  }

  private readGenfracStyle(depth: number): MathStyle | undefined {
    this.checkDepth(depth);
    this.skipSpace();
    const start = this.position;
    if (start >= this.source.length || this.source.charCodeAt(start) === Code.CloseBrace) {
      throw new Failure("Expected a text group", start);
    }
    const braced = this.source.charCodeAt(start) === Code.OpenBrace;
    const previous = this.genfracStyleParsing;
    this.genfracStyleParsing = true;
    try {
      this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
    } finally {
      this.genfracStyleParsing = previous;
    }
    const end = this.position;
    const contentStart = braced ? start + 1 : start;
    const contentEnd = braced ? end - 1 : end;
    const first = this.genfracStyleFirstNode(contentStart, contentEnd);
    if (first.kind === "none") return undefined;
    if (first.kind === "textord") {
      const char = first.char;
      if (char.length === 1) {
        const code = char.charCodeAt(0);
        if (code >= 48 && code <= 51) return (code - 48) as MathStyle;
      }
      return undefined;
    }
    throw new Failure("Expected a textord in \\genfrac style", start);
  }

  private sizeToken(position: number): { text: string; end: number } | undefined {
    const { source } = this;
    const length = source.length;
    let p = position;
    for (;;) {
      if (p >= length) return undefined;
      const code = source.charCodeAt(p);
      if (code === Code.Percent) {
        p++;
        while (p < length && source.charCodeAt(p) !== Code.LineFeed) p++;
        if (p < length) p++;
        continue;
      }
      if (isSpace(code)) {
        do {
          p++;
        } while (p < length && isSpace(source.charCodeAt(p)));
        return { text: " ", end: p };
      }
      if (code === Code.Backslash) {
        let end = p + 1;
        if (end >= length) return { text: "\\", end };
        const next = source.charCodeAt(end);
        if (isControlWordLetter(next)) {
          while (end < length && isControlWordLetter(source.charCodeAt(end))) end++;
          const textEnd = end;
          while (end < length && isSpace(source.charCodeAt(end))) end++;
          return { text: source.slice(p, textEnd), end };
        }
        if (isSpace(next)) {
          do {
            end++;
          } while (end < length && isSpace(source.charCodeAt(end)));
          return { text: "\\ ", end };
        }
        const point = source.codePointAt(end)!;
        end += point > 0xffff ? 2 : 1;
        return { text: source.slice(p, end), end };
      }
      const point = source.codePointAt(p)!;
      let end = p + (point > 0xffff ? 2 : 1);
      while (end < length) {
        const mark = source.charCodeAt(end);
        if (mark < 0x0300 || mark > 0x036f) break;
        end++;
      }
      return { text: source.slice(p, end), end };
    }
  }

  private collectUnbracedSize(): { text: string; cached: { text: string; start: number; end: number } | undefined; end: number } {
    const collect = /^[-+]? *(?:$|\d+|\d+\.\d*|\.\d*) *[a-z]{0,2} *$/;
    const start = this.position;
    let p = start;
    let text = "";
    let first: string | undefined;
    for (;;) {
      const token = this.sizeToken(p);
      if (token === undefined) break;
      if (first === undefined) first = token.text;
      if (!collect.test(text + token.text)) {
        if (text === "") throw new Failure("Invalid size: '" + token.text + "'", start);
        return { text, cached: { text: token.text, start: p, end: token.end }, end: p };
      }
      text += token.text;
      p = token.end;
    }
    if (text === "") throw new Failure("Invalid size: '" + (first ?? "") + "'", start);
    return { text, cached: undefined, end: p };
  }

  private readSizeText(requireBraces: boolean): { text: string; blank: boolean } {
    const { source } = this;
    this.skipSpace();
    const start = this.position;
    if (source.charCodeAt(this.position) === Code.OpenBrace) {
      const macroBrace = this.macroBraceStartAt(this.position);
      if (macroBrace !== undefined) throw new Failure("Invalid size: '{'", macroBrace);
      let p = this.position + 1;
      let depth = 1;
      let text = "";
      while (depth > 0) {
        const token = this.sizeToken(p);
        if (token === undefined) throw new Failure("Expected } after a size", source.length);
        p = token.end;
        if (token.text === "{") {
          depth++;
          text += token.text;
        } else if (token.text === "}") {
          depth--;
          if (depth > 0) text += token.text;
        } else {
          text += token.text;
          if (token.text.charCodeAt(0) === Code.Backslash && token.text.length > 1 &&
            isControlWordLetter(token.text.charCodeAt(1))) text += " ";
        }
      }
      this.position = p;
      return { text, blank: text === "" };
    }
    if (requireBraces) {
      throw new Failure("Expected a braced rule thickness for \\genfrac", start);
    }
    const collected = this.collectUnbracedSize();
    this.position = collected.end;
    return { text: collected.text, blank: false };
  }

  private ruleFromSize(text: string, blank: boolean, command: "above" | "genfrac"): FractionRule {
    if (blank) return command === "above" ? "none" : "default";
    const expanded = this.expandSizeText(text, this.position);
    const match = /([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/.exec(expanded);
    if (!match) throw new Failure("Invalid size: '" + expanded + "'", this.position);
    const unit = match[3]!;
    const scale = rulePointsPerUnit.get(unit);
    if (scale === undefined) throw new Failure("Invalid unit: '" + unit + "'", this.position);
    const number = Number((match[1] ?? "") + match[2]!);
    if (!(number > 0)) return "none";
    return { em: (number * scale) / 10, mu: unit === "mu" };
  }

  private readRuleThickness(command: "above" | "genfrac"): FractionRule {
    const { text, blank } = this.readSizeText(command === "genfrac");
    this.rememberSizeSpace();
    return this.ruleFromSize(text, blank, command);
  }

  private scanRawBraceGroup(start: number): { inner: string; end: number } {
    const { source } = this;
    let p = start + 1;
    let depth = 1;
    let closeStart = -1;
    while (depth > 0) {
      const tokenStart = p;
      const token = this.sizeToken(p);
      if (token === undefined) throw new Failure("Expected }", source.length);
      p = token.end;
      if (token.text === "{") depth++;
      else if (token.text === "}") {
        depth--;
        if (depth === 0) closeStart = tokenStart;
      }
    }
    return { inner: source.slice(start + 1, closeStart), end: p };
  }

  private readGenfracSizeAndStyle(depth: number): { rule: FractionRule; style: MathStyle | undefined } {
    const { source } = this;
    this.skipSpace();
    if (source.charCodeAt(this.position) === Code.OpenBrace) {
      return {
        rule: this.readRuleThickness("genfrac"),
        style: this.readGenfracStyle(depth),
      };
    }
    const collected = this.collectUnbracedSize();
    const rule = this.ruleFromSize(collected.text, false, "genfrac");
    this.rememberSizeSpace();
    const cached = collected.cached;
    if (cached === undefined) throw new Failure("Expected a text group", this.position);
    if (cached.text === "}" || cached.text === "\\endgroup" ||
      cached.text === "\\end" || cached.text === "\\right" || cached.text === "&") {
      throw new Failure("Expected 'EOF', got '" + cached.text + "'", cached.start);
    }
    this.position = cached.end;
    this.skipSpace();
    const q = this.position;
    if (q >= source.length || source.charCodeAt(q) === Code.CloseBrace) {
      throw new Failure("Expected a text group", q);
    }
    let inner: string;
    let end: number;
    if (source.charCodeAt(q) === Code.OpenBrace) {
      const group = this.scanRawBraceGroup(q);
      inner = group.inner;
      end = group.end;
    } else {
      const token = this.sizeToken(q);
      if (token === undefined) throw new Failure("Expected a text group", q);
      inner = token.text;
      end = token.end;
    }
    const separator = /^\\[A-Za-z@]+$/.test(cached.text) && /^[A-Za-z@]/.test(inner) ? " " : "";
    const combined = cached.text + separator + inner;
    let style: MathStyle | undefined;
    try {
      style = new Parser("{" + combined + "}", undefined, this.displayMode, this.trust, true).readGenfracStyle(0);
    } catch (error) {
      if (isFailure(error)) {
        throw new Failure(error.message, cached.start + Math.max(0, error.position - 1));
      }
      throw error;
    }
    this.position = end;
    return { rule, style };
  }

  private skipCommentsOnly(): void {
    const { source } = this;
    while (source.charCodeAt(this.position) === Code.Percent) {
      const newline = source.indexOf("\n", this.position + 1);
      this.position = newline < 0 ? source.length : newline + 1;
    }
  }

  private readPrimitiveArgument(depth: number, font: MathFont, style: MathStyle): string {
    this.checkDepth(depth);
    const { source } = this;
    const code = source.charCodeAt(this.position);
    if (this.position >= source.length || code === Code.CloseBrace ||
      code === Code.Ampersand || code === SHOW_SPACE_MARKER_CODE ||
      isSpace(code) || isScript(code)) {
      throw new Failure("Expected a group for \\mathchoice", this.position);
    }
    if (code === Code.OpenBrace) {
      this.position++;
      return this.readList(End.Group, depth, font, style);
    }
    if (code === Code.Backslash) {
      const start = this.position;
      this.position++;
      const command = this.readKnownCommand();
      if (command === undefined) {
        throw new Failure("Unsupported command \\" +
          shortName(source.slice(start + 1, this.position)), start);
      }
      if (command.name === "expandafter" || command.name === "noexpand" || command.name === "show") {
        throw NEEDS_EXPANSION;
      }
      if (command.kind === CommandKind.Relax) return EMPTY_ROW;
      if (command.kind === CommandKind.Not) return NOT_SLASH;
      if ((typeof command.atom !== "string" && !primitiveArgumentCommands.has(command.name)) ||
        primitiveArgumentRejectCommands.has(command.name)) {
        throw new Failure("Expected a group for \\mathchoice", start);
      }
      const atom = this.readCommand(command, start, depth, font, style, AtomContext.Argument);
      if (typeof atom !== "string" &&
        ("infix" in atom || "declaration" in atom || "prefix" in atom)) {
        throw new Failure("Expected a group for \\mathchoice", start);
      }
      return argumentMarkup(atom);
    }
    return this.readArgument(depth, font, style, AtomContext.SimpleArgument);
  }

  private readMathChoice(depth: number, font: MathFont, style: MathStyle): string {
    this.lastStyleChoice = this.position;
    const { source } = this;
    let position = this.position;
    if (source.startsWith("{\\mkern", position)) {
      for (const [text, widths] of builtinChoices) {
        if (!source.startsWith(text, position)) continue;
        this.checkDepth(depth + 1);
        this.position = position + text.length;
        const width = widths[style]!;
        return width === 0 ? EMPTY_ROW : this.muSpaceMarkup(width, style);
      }
    }
    while (position < source.length && isSpace(source.charCodeAt(position))) position++;
    this.position = position;
    let selected = "";
    let selectedInternalPosition: number | undefined;
    for (let branch = MathStyle.Display; branch <= MathStyle.ScriptScript; branch++) {
      this.skipCommentsOnly();
      const argumentStart = this.position;
      const body = this.readPrimitiveArgument(depth + 1, font, branch);
      const raw = source.slice(argumentStart, this.position);
      if (/^\\[a-zA-Z@]+$/.test(raw)) {
        if (branch === style && raw === "\\relax") selectedInternalPosition = argumentStart;
        position = this.position;
        while (position < source.length && isSpace(source.charCodeAt(position))) position++;
        this.position = position;
      }
      if (branch === style) selected = body;
    }
    if (selectedInternalPosition !== undefined) {
      throw new Failure("Got group of unknown type: 'internal'", selectedInternalPosition);
    }

    let result = selected || EMPTY_ROW;
    if (!isOperatorFragment(result) && topLevelCount(result) > 1) result = row(result);
    return result;
  }

  private appendScriptsOnEmptyBase(body: string, depth: number, font: MathFont, style: MathStyle): string {
    const code = this.skipSpace();
    return isScript(code) ? body + this.readScripts(EMPTY_ROW, code, depth, font, style) : body;
  }

  private readSmashDimensions(textMode = false): string {
    if (this.skipSpace() !== Code.OpenBracket) return ZERO_HEIGHT_AND_DEPTH;

    const { source } = this;
    const start = this.position;
    this.position++;
    let depth = 0;
    let content = "";
    let closed = false;
    while (this.position < source.length) {
      const code = source.charCodeAt(this.position);
      if (code === Code.Percent) {
        this.position++;
        const commentStart = this.position;
        while (this.position < source.length) {
          const current = source.charCodeAt(this.position);
          if (current === Code.LineFeed) break;
          this.position++;
        }
        content += source.slice(commentStart, this.position);
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
        content += "{";
        this.position++;
      } else if (code === Code.CloseBrace) {
        if (depth === 0) throw new Failure("Expected ] after \\smash option", this.position);
        depth--;
        content += "}";
        this.position++;
      } else if (code === Code.CloseBracket && depth === 0) {
        this.position++;
        closed = true;
        break;
      } else {
        content += source[this.position]!;
        this.position++;
      }
    }
    if (!closed) throw new Failure("Expected ] after \\smash option", source.length);
    if (content === "" || (textMode && /[ \t\r\n]/.test(content))) return "";
    const letters = textMode ? content : content.replace(/[ \t\r\n]+/g, "");
    let height = false;
    let depthFlag = false;
    for (const letter of letters) {
      if (letter === "t") height = true;
      else if (letter === "b") depthFlag = true;
      else {
        height = false;
        depthFlag = false;
        break;
      }
    }
    if (height && depthFlag) return ZERO_HEIGHT_AND_DEPTH;
    if (height) return ' height="0"';
    if (depthFlag) return ' depth="0"';
    return "";
  }

  private scanBracketedLength(start: number): { raw: string; end: number } | undefined {
    const { source } = this;
    let p = start;
    let depth = 0;
    let raw = "";
    while (p < source.length) {
      const code = source.charCodeAt(p);
      if (code === Code.Percent) {
        p++;
        while (p < source.length) {
          const next = source.charCodeAt(p);
          p++;
          if (next === Code.LineFeed) break;
        }
        continue;
      }
      if (isSpace(code) || code === TEXT_SPACE_MARKER_CODE) {
        do {
          p++;
        } while (p < source.length && (isSpace(source.charCodeAt(p)) ||
          source.charCodeAt(p) === TEXT_SPACE_MARKER_CODE));
        raw += " ";
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
        raw += "{";
        p++;
        continue;
      }
      if (code === Code.CloseBrace) {
        if (depth === 0) return undefined;
        depth--;
        raw += "}";
        p++;
        continue;
      }
      if (code === Code.CloseBracket && depth === 0) return { raw, end: p + 1 };
      const point = source.codePointAt(p)!;
      const character = String.fromCodePoint(point);
      raw += character;
      p += character.length;
    }
    return undefined;
  }

  private tokensToSource(tokens: readonly KaTeXToken[]): { source: string; positions: number[] } {
    let source = "";
    const positions: number[] = [];
    for (let i = 0; i < tokens.length; i++) {
      const token = tokens[i]!;
      if (i > 0) {
        const previous = tokens[i - 1]!;
        if (/^\\[A-Za-z@]+$/.test(previous.text) && /^[A-Za-z@]/.test(token.text)) {
          source += " ";
          positions.push(previous.start + previous.text.length);
        }
      }
      source += token.text;
      for (let j = 0; j < token.text.length; j++) positions.push(token.start + j);
    }
    return { source, positions };
  }

  private parseTextTokenBody(
    tokens: readonly KaTeXToken[], depth: number, state: TextState,
  ): TextParseResult {
    const { source, positions } = this.tokensToSource(tokens);
    const synthetic = "{" + source + "}";
    const parser = new Parser(synthetic, undefined, this.displayMode, this.trust, this.preExpanded);
    try {
      return parser.readTextArgumentItems(depth + 1, state, true);
    } catch (error) {
      if (!isFailure(error)) throw error;
      const position = error.position;
      const fallback = tokens.length > 0
        ? tokens[tokens.length - 1]!.start
        : this.position;
      let mapped: number;
      if (position <= 0) mapped = tokens[0]?.start ?? fallback;
      else if (position > source.length) mapped = fallback;
      else mapped = positions[position - 1] ?? fallback;
      throw new Failure(error.message, mapped);
    }
  }

  private readRaiseBoxArguments(depth: number, textMode = false): { size: MathLength; arg: TextParseResult } {
    const lookahead = this.skipSpace();
    if (lookahead !== Code.OpenBrace && this.position < this.source.length) {
      const stream = new KaTeXArgumentStream(this.source, this.position, textMode);
      const size = stream.parseSizeGroup(false);
      if (size === null) throw new Failure("Expected a length with a unit", this.position);
      const tokens = stream.takeArgumentTokens();
      if (tokens === null) throw new Failure("Expected a text group", stream.position);
      const arg = this.parseTextTokenBody(tokens, depth, DEFAULT_TEXT_STATE);
      this.position = stream.remainingPosition();
      return { size: { number: size.number, unit: size.unit }, arg };
    }
    const size = this.readLength(true, textMode);
    const arg = this.readTextArgumentItems(depth + 1, DEFAULT_TEXT_STATE, true);
    return { size, arg };
  }

  private readRuleMarkup(style: MathStyle, textMode = false): string {
    let shift: MathLength | undefined;
    const first = this.skipSpace();
    if (first === Code.Backslash) {
      const boundary = this.atControl("show") ? "show" :
        this.atControl("expandafter") ? "expandafter" :
        this.atControl("noexpand") ? "noexpand" : undefined;
      if (boundary !== undefined) {
        if (!this.preExpanded) throw NEEDS_EXPANSION;
        return this.readRuleAfterBoundary(boundary, style);
      }
    }
    if (first === Code.OpenBracket) {
      this.position++;
      const startPosition = this.position;
      const scan = this.scanBracketedLength(startPosition);
      if (scan === undefined) throw new Failure("Expected ] after a rule shift", this.source.length);
      shift = this.lengthFromBracedText(scan.raw, startPosition);
      this.position = scan.end;
    }
    const code = this.skipSpace();
    if (code !== Code.OpenBrace && this.position < this.source.length) {
      const stream = new KaTeXArgumentStream(this.source, this.position, textMode);
      const width = stream.parseSizeGroup(false);
      if (width === null) throw new Failure("Expected a length with a unit", this.position);
      const height = stream.parseSizeGroup(false);
      if (height === null) throw new Failure("Expected a length with a unit", stream.position);
      this.position = stream.remainingPosition();
      if (!textMode) this.rememberSizeSpace();
      return this.ruleMarkup(style, shift,
        { number: width.number, unit: width.unit },
        { number: height.number, unit: height.unit });
    }
    const width = this.readLength(true);
    const height = this.readLength(true);
    if (!textMode) this.rememberSizeSpace();
    return this.ruleMarkup(style, shift, width, height);
  }

  private ruleMarkup(
    style: MathStyle, shift: MathLength | undefined, width: MathLength, height: MathLength,
  ): string {
    const widthEm = this.lengthEm(width, style);
    const heightEm = this.lengthEm(height, style);
    const offset = shift ? this.lengthEm(shift, style) : 0;
    const rule = '<mspace mathbackground="black" width="' + formatEm(widthEm) +
      '" height="' + formatEm(heightEm) + '"></mspace>';
    let wrapper = "<mpadded";
    if (offset >= 0) {
      wrapper += ' height="' + formatEm(offset) + '"';
    } else {
      wrapper += ' height="' + formatEm(offset) + '" depth="' + formatEm(-offset) + '"';
    }
    return wrapper + ' voffset="' + formatEm(offset) + '">' + rule + "</mpadded>";
  }

  private readRuleAfterBoundary(boundary: "show" | "expandafter" | "noexpand", style: MathStyle): string {
    this.position++;
    this.readControlName();
    this.skipSpace();
    return boundary === "show"
      ? this.readRuleAfterShow(style)
      : this.readRuleAfterUnaryBoundary(style);
  }

  private readRuleUnbracedSize(): MathLength {
    const start = this.position;
    const match = /^[ \t\r\n\uE008]*([-+]?)[ \t\r\n\uE008]*(\d+(?:\.\d*)?|\.\d+)[ \t\r\n\uE008]*([a-z]{2})/
      .exec(this.source.slice(start));
    if (!match) {
      const character = this.source[this.position] ?? " ";
      throw new Failure("Invalid size: " + JSON.stringify(character), start);
    }
    const unit = match[3]!;
    if (lengthUnits[unit] === undefined && unit !== "mu") {
      throw new Failure("Invalid unit: " + JSON.stringify(unit), start);
    }
    this.position = start + match[0].length;
    while (this.position < this.source.length) {
      const code = this.source.charCodeAt(this.position);
      if (code === Code.Space || code === Code.Tab || code === Code.LineFeed ||
        code === Code.CarriageReturn || code === TEXT_SPACE_MARKER_CODE) {
        this.position++;
      } else {
        break;
      }
    }
    return { number: Number((match[1] ?? "") + match[2]!), unit };
  }

  private readBracedRuleSize(): MathLength {
    if (this.source.charCodeAt(this.position) !== Code.OpenBrace) {
      const character = this.source[this.position] ?? " ";
      throw new Failure("Invalid size: " + JSON.stringify(character), this.position);
    }
    const start = this.position;
    this.position++;
    const contentStart = this.position;
    const end = this.source.indexOf("}", contentStart);
    if (end < 0) throw new Failure("Expected } after a length", this.source.length);
    const raw = this.source.slice(contentStart, end);
    if (raw === "") throw new Failure("Invalid size: '}'", contentStart);
    const length = this.lengthFromLiteral(raw, start);
    this.position = end + 1;
    return length;
  }

  private readRuleAfterShow(style: MathStyle): string {
    const { source } = this;
    this.skipSpace();
    if (this.position >= source.length) throw new Failure("Invalid size: ' '", this.position);
    const code = source.charCodeAt(this.position);
    if (code === Code.OpenBrace) {
      this.position++;
      const contentStart = this.position;
      const end = source.indexOf("}", contentStart);
      if (end < 0) throw new Failure("Expected } after a length", source.length);
      const raw = source.slice(contentStart, end);
      if (raw === "") throw new Failure("Invalid size: '}'", contentStart);
      const width = this.lengthFromLiteral(raw, contentStart);
      this.position = end + 1;
      this.skipSpace();
      if (source.charCodeAt(this.position) !== Code.OpenBrace) {
        throw new Failure("Invalid size: '}'", end);
      }
      const height = this.readBracedRuleSize();
      return this.ruleMarkup(style, undefined, width, height);
    }
    if (code === Code.OpenBracket) {
      this.position++;
      const contentStart = this.position;
      const end = source.indexOf("]", contentStart);
      if (end < 0) throw new Failure("Expected ] after a rule size", source.length);
      const raw = source.slice(contentStart, end);
      if (raw === "") throw new Failure("Invalid size: ']'", contentStart);
      const width = this.lengthFromLiteral(raw, contentStart);
      this.position = end + 1;
      this.skipSpace();
      if (source.charCodeAt(this.position) !== Code.OpenBrace) {
        throw new Failure("Invalid size: ']'", end);
      }
      const height = this.readBracedRuleSize();
      return this.ruleMarkup(style, undefined, width, height);
    }
    if (code === Code.Backslash) {
      this.position++;
      this.readControlName();
    } else {
      const point = source.codePointAt(this.position)!;
      this.position += point > 0xffff ? 2 : 1;
    }
    const width = this.readRuleUnbracedSize();
    if (source.charCodeAt(this.position) === Code.OpenBrace) {
      throw new Failure("Invalid size: '{'", this.position);
    }
    const height = this.readRuleUnbracedSize();
    return this.ruleMarkup(style, undefined, width, height);
  }

  private readRuleAfterUnaryBoundary(style: MathStyle): string {
    const code = this.source.charCodeAt(this.position);
    if (code === Code.OpenBrace || code === Code.OpenBracket || code === Code.CloseBrace ||
      code === Code.CloseBracket || this.position >= this.source.length) {
      const character = this.source[this.position] ?? " ";
      throw new Failure("Invalid size: " + JSON.stringify(character), this.position);
    }
    const width = this.readRuleUnbracedSize();
    if (this.source.charCodeAt(this.position) === Code.OpenBrace) {
      throw new Failure("Invalid size: '{'", this.position);
    }
    const height = this.readRuleUnbracedSize();
    return this.ruleMarkup(style, undefined, width, height);
  }

  private readDelimiter(allowed: Delimiters): string {
    const code = this.skipSpace();
    const start = this.position;
    if (code === End.Source) throw new Failure("Expected a delimiter", start);
    this.position++;
    if (code === Code.Backslash && allowed === delimiters) {
      const known = this.readKnownCommand()?.delimiter;
      if (known !== undefined) return known;
      this.position = start + 1;
    }
    const name = code === Code.Backslash ? "\\" + this.readControlName() : this.source[start]!;
    const delimiter = allowed[name];
    if (delimiter === undefined) throw new Failure("Invalid delimiter " + shortName(name), start);
    return delimiter;
  }

  private readEnvironmentName(expected?: string): string {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new Failure("Expected a braced environment name", this.position);
    }
    this.position++;
    const { source } = this;
    const length = source.length;
    let position = this.position;
    if (expected && source.startsWith(expected, position) &&
      source.charCodeAt(position + expected.length) === Code.CloseBrace) {
      this.position = position + expected.length + 1;
      return expected;
    }
    let name = "";
    let segment = position;
    while (position < length) {
      const code = source.charCodeAt(position);
      if (code === Code.CloseBrace) {
        this.position = position + 1;
        return name + source.slice(segment, position);
      }
      if (code === Code.OpenBrace || code === Code.Backslash) {
        throw new Failure("Invalid environment name", position);
      }
      if (code === Code.Percent) {
        name += source.slice(segment, position);
        this.position = position + 1;
        this.skipComment();
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
        position = this.position;
        segment = position;
        continue;
      }
      position++;
    }
    this.position = position;
    throw new Failure("Expected } after the environment name", this.position);
  }

  private readTableEnvironment(start: number): TableEnvironment {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new Failure("Expected a braced environment name", this.position);
    }
    if (envStates === undefined) ensureTableEnvironments();
    const states = envStates!;
    const { source } = this;
    const saved = this.position;
    let pos = saved + 1;
    let state = 1;
    let code = source.charCodeAt(pos);
    while (isLetter(code) || code === Code.Star) {
      state = states[state * 64 + (code === Code.Star ? 0 : (code & 63))]!;
      code = source.charCodeAt(++pos);
    }
    if (code === Code.CloseBrace) {
      const env = envWords![state];
      if (env !== undefined) {
        this.position = pos + 1;
        return env;
      }
    }
    this.position = saved;
    const name = this.readEnvironmentName();
    const environment = tableEnvironments!.get(name);
    if (!environment) throw new Failure("Unsupported environment " + JSON.stringify(shortName(name)), start);
    return environment;
  }

  private readSubarrayColumn(): string[] | undefined {
    const start = this.position;
    const code = this.skipSpace();
    if (code !== Code.OpenBrace) {
      if (code === End.Source) throw new Failure("Expected a subarray column", start);
      const position = this.position;
      const symbol = this.source[position]!;
      this.position++;
      if (symbol === "l" || symbol === "c") return [alignmentStyles[symbol]];
      throw new Failure("Unknown column alignment: " + symbol, position);
    }
    this.position++;
    let alignment: Alignment | undefined;
    while (this.skipSpace() !== Code.CloseBrace) {
      const position = this.position;
      const symbol = this.source[position];
      if (!symbol) throw new Failure("Expected } after the subarray column", position);
      this.position++;
      if (symbol === "l" || symbol === "c") {
        if (alignment !== undefined) {
          throw new Failure("{subarray} can contain only one column", start);
        }
        alignment = symbol;
      } else {
        throw new Failure("Unknown column alignment: " + symbol, position);
      }
    }
    this.position++;
    return alignment === undefined ? undefined : [alignmentStyles[alignment]];
  }

  private readTable(start: number, depth: number, font: MathFont): string {
    this.checkDepth(depth);
    const environment = this.readTableEnvironment(start);
    const { name, layout, cellStyle } = environment;
    const { source } = this;
    if (environment.requiresDisplay && !this.displayMode) {
      throw new Failure("{" + name + "} can be used only in display mode.", start);
    }
    if (layout === TableLayout.CD) return this.readCD(start, depth);
    const alignedAt = layout === TableLayout.AlignedAt;
    const array = layout === TableLayout.Array;
    const subarray = layout === TableLayout.Subarray;
    const matrix = layout === TableLayout.Matrix;
    const small = layout === TableLayout.SmallMatrix;
    const tagContext: RowTagState | undefined = environment.tagMode === "none" ? undefined : {
      auto: environment.tagMode === "auto",
      manual: false,
      notag: false,
    };
    if (tagContext !== undefined) this.tagContexts.push(tagContext);
    const previousSingleRow = this.singleRowCell;
    this.singleRowCell = environment.singleRow;
    let matrixStyle = "";
    if (environment.matrixStar) {
      let alignment: Alignment = "c";
      if (this.skipSpace() === Code.OpenBracket) {
        const letter = source[this.position + 1];
        if ((letter !== "l" && letter !== "c" && letter !== "r") || source[this.position + 2] !== "]") {
          throw new Failure("Expected [l], [c], or [r] for matrix alignment", this.position);
        }
        alignment = letter;
        this.position += 3;
      }
      matrixStyle = alignmentStyles[alignment];
    } else if (environment.optionalPosition && this.skipSpace() === Code.OpenBracket) {
      if (source.startsWith("[c]", this.position)) {
        this.position += 3;
      } else if (environment.preamble === "array" ||
        source.startsWith("[t]", this.position) || source.startsWith("[b]", this.position)) {
        throw new Failure("Only centered " + name + " environments are supported", this.position);
      }
    }
    if (small) matrixStyle += (matrixStyle ? ";" : "") + "padding:0 0.19em;height:0.7em";
    const stretch = array || matrix ? this.expansion?.tableStretches?.get(start) ?? 1 : 1;
    const strut = stretch !== 1 ? rowStrut(stretch) : array || alignedAt ? TABLE_ROW_STRUT : "";
    if (matrix && strut) matrixStyle += (matrixStyle ? ";" : "") + "padding-block:0";

    let columns: string[] | undefined;
    let leadingColumnRule = false;
    let trailingColumnRule = false;
    let maxColumns: number;
    if (environment.preamble === "array") {
      const columnsInfo = this.readArrayColumns(depth);
      columns = columnsInfo.styles;
      leadingColumnRule = columnsInfo.leadingRule;
      trailingColumnRule = columnsInfo.trailingRule;
      maxColumns = columns.length;
    } else if (environment.preamble === "pairs") {
      maxColumns = 2 * this.readPairColumnCount(1_073_741_823);
    } else if (environment.preamble === "subarray") {
      columns = this.readSubarrayColumn();
      maxColumns = 1;
    } else {
      maxColumns = environment.maxColumns ?? MAX_COLUMNS;
    }
    const rows: TableRow[] = [];
    let hasMulticolumn = false;
    let rowCount = 0;
    let width = 0;
    const cells: TableCell[] | undefined = source.indexOf("[", this.position) !== -1 ? [] : undefined;
    const columnLimit = array ? MAX_COLUMNS : maxColumns;
    let column = 0;
    let cellCount = 0;
    let rowMarkup = "";
    const cellFont = !array && !subarray ? font : "";
    const simpleMtd = !matrixStyle && !strut && !columns &&
      (layout === TableLayout.Matrix || layout === TableLayout.Gathered ||
        layout === TableLayout.Cases || layout === TableLayout.Subarray);
    const mtdOpen = layout === TableLayout.Cases ? '<mtd style="text-align:left">' : "<mtd>";
    for (;;) {
      let spanning = false;
      if (column === 0) {
        let nextCode = source.charCodeAt(this.position);
        if (!(nextCode > Code.Percent)) nextCode = this.skipSpace();
        if (nextCode === Code.Backslash) {
          const c1 = source.charCodeAt(this.position + 1);
          if (c1 === 104 || (c1 === 99 && source.charCodeAt(this.position + 2) === 108)) {
            const prevLen = rows.length;
            this.readTableRules(rows);
            rowCount += rows.length - prevLen;
          }
        }
      }
      if (array || matrix) {
        spanning = source.charCodeAt(this.position) === Code.Backslash &&
          source.charCodeAt(this.position + 1) === 109 && this.atControl("multicolumn");
      }
      let body: string;
      let style: string;
      let span: number;
      if (spanning) {
        hasMulticolumn = true;
        const spanned = this.readSpanningCell(maxColumns - column, depth, cellStyle);
        body = matrix && !strut ? TABLE_ROW_STRUT + row(spanned.body) : spanned.body;
        style = spanned.style;
        span = spanned.span;
        rowMarkup += tableCell(layout, cellCount, body, style, span, strut, "");
      } else {
        body = this.readList(End.Cell, depth, cellFont, cellStyle);
        style = columns?.[column] ?? matrixStyle;
        span = 1;
        rowMarkup += simpleMtd
          ? mtdOpen + body + "</mtd>"
          : tableCell(layout, cellCount, body, style, 1, strut, "");
      }
      const separator = this.position;
      const code = source.charCodeAt(separator);
      if (separator >= source.length) throw new Failure("Expected \\end{" + name + "}", separator);
      const nextColumn = column + span;
      const hasCell = column > 0 || body !== "" || spanning;
      if (cells !== undefined) {
        const slot = cells[cellCount];
        if (slot !== undefined) {
          slot.body = body;
          slot.style = style;
          slot.span = span;
        } else {
          cells[cellCount] = { body, style, span };
        }
      }
      cellCount++;
      if (code === Code.Ampersand) {
        if (nextColumn >= columnLimit) {
          const message = layout === TableLayout.Subarray
            ? "A subarray row can have only one column"
            : "Too many columns in " + name + " row";
          throw new Failure(message, separator);
        }
        column = nextColumn;
        this.position++;
        continue;
      }

      const sepNext = source.charCodeAt(separator + 1);
      const rowBreak = sepNext === Code.Backslash;
      const closesTable = !rowBreak && sepNext === 101 && this.atControl("end");
      let spacing = "";
      if (rowBreak) {
        if (this.readRowBreak() === Code.OpenBracket) spacing = this.readTableSpacing();
      } else {
        this.position += closesTable ? 4 : 3;
      }
      let tagged = false;
      if (tagContext !== undefined) {
        tagged = tagContext.manual || (tagContext.auto && !tagContext.notag);
        tagContext.manual = false;
        tagContext.notag = false;
      }
      if (!closesTable || hasCell ||
        (rows.every((entry) => typeof entry !== "string") && environment.emptySingleRow) ||
        (closesTable && tagged)) {
        const trOpen = alignedAt && rowCount > 0 ? '<mtr style="border-top:0.3em solid transparent">' : "<mtr>";
        const open = trOpen + (tagged ? TAG_GLUE : "");
        const close = (tagged ? TAG_GLUE + TAG_NUMBER : "") + "</mtr>";
        let finalRow: string;
        if (!spacing) {
          finalRow = open + rowMarkup + close;
        } else {
          let markup = open;
          for (let i = 0; i < cellCount; i++) {
            const cell = cells![i]!;
            markup += tableCell(layout, i, cell.body, cell.style, cell.span, strut, spacing);
          }
          finalRow = markup + close;
        }
        rows.push(finalRow);
        rowCount++;
        width = Math.max(width, nextColumn);
      }
      if (closesTable) {
        const closingName = this.readEnvironmentName(name);
        if (closingName !== name) {
          throw new Failure("Expected \\end{" + name + "}, got \\end{" +
            shortName(closingName) + "}", separator);
        }
        break;
      }
      cellCount = 0;
      column = 0;
      rowMarkup = "";
    }

    if (tagContext !== undefined) this.tagContexts.pop();
    this.singleRowCell = previousSingleRow;
    const ruleWidth = Math.max(1, width, columns?.length ?? 0);
    this.remainingTableSlots -= ruleWidth * rowCount;
    if (this.remainingTableSlots < 0) throw new Failure("Table layout exceeds " + MAX_TABLE_SLOTS + " slots", start);
    const hasPartialRule = rows.some((entry) => typeof entry !== "string" && entry.kind === "partial");
    if (hasMulticolumn || hasPartialRule) {
      let tableBody = "";
      for (const entry of rows) {
        tableBody += typeof entry === "string" ? entry : ruleRow(entry, ruleWidth);
      }
      return environment.prefix + tableBody + environment.suffix;
    }
    let firstRowIndex = -1;
    let lastRowIndex = -1;
    for (let i = 0; i < rows.length; i++) {
      if (typeof rows[i] === "string") {
        if (firstRowIndex < 0) firstRowIndex = i;
        lastRowIndex = i;
      }
    }
    let topRule = false;
    let bottomRule = false;
    let internalRule: HorizontalRule | undefined;
    let body = "";
    for (let i = 0; i < rows.length; i++) {
      const entry = rows[i]!;
      if (typeof entry === "string") {
        body += entry;
        continue;
      }
      if (firstRowIndex < 0 || i < firstRowIndex) topRule = true;
      else if (i > lastRowIndex) bottomRule = true;
      else internalRule ??= entry;
    }
    const tableStart = environment.prefix.indexOf("<mtable");
    const beforeTable = environment.prefix.slice(0, tableStart);
    let tableOpen = environment.prefix.slice(tableStart);
    const tableCloseEnd = environment.suffix.indexOf("</mtable>") + "</mtable>".length;
    const tableClose = environment.suffix.slice(0, tableCloseEnd);
    const afterTable = environment.suffix.slice(tableCloseEnd);
    if (internalRule !== undefined) {
      const rowLines = internalRule.kind === "full" && internalRule.dashed ? "dashed" : "solid";
      const openEnd = tableOpen.indexOf(">");
      tableOpen = tableOpen.slice(0, openEnd) + ' rowlines="' + rowLines + '"' + tableOpen.slice(openEnd);
    }
    const notation = (leadingColumnRule ? "top " : "") + (trailingColumnRule ? "bottom " : "") +
      (topRule ? "left " : "") + (bottomRule ? "right " : "");
    let table = tableOpen + body + tableClose;
    if (notation) {
      table = '<menclose notation="' + notation.trim() + '">' + table + "</menclose>";
    }
    return beforeTable + table + afterTable;
  }

  private cdSkipWhitespace(position: number): number {
    const { source } = this;
    const length = source.length;
    let pos = position;
    while (pos < length) {
      const code = source.charCodeAt(pos);
      if (isSpace(code)) {
        pos++;
      } else if (code === Code.Percent) {
        pos++;
        while (pos < length && source.charCodeAt(pos) !== Code.LineFeed) pos++;
      } else {
        break;
      }
    }
    return pos;
  }

  private cdSkipVerb(start: number, afterName: number): number | undefined {
    const { source } = this;
    const length = source.length;
    let position = afterName;
    let starred = false;
    if (source.charCodeAt(position) === Code.Star) {
      starred = true;
      position++;
    }
    const delimiterCode = source.charCodeAt(position);
    if (delimiterCode !== delimiterCode) return undefined;
    if (starred || (!isLetter(delimiterCode) && delimiterCode !== Code.Star)) {
      const delimiter = String.fromCodePoint(source.codePointAt(position)!);
      for (let i = position + delimiter.length; i < length; i++) {
        const c = source.charCodeAt(i);
        if (c === Code.LineFeed || c === Code.CarriageReturn) break;
        if (source.startsWith(delimiter, i)) return i + delimiter.length;
      }
    }
    return undefined;
  }

  private cdSkipGroup(position: number): number {
    const { source } = this;
    const length = source.length;
    let pos = position;
    let depth = 0;
    while (pos < length) {
      const code = source.charCodeAt(pos);
      if (code === Code.Percent) {
        pos++;
        while (pos < length && source.charCodeAt(pos) !== Code.LineFeed) pos++;
        continue;
      }
      if (code === Code.Backslash) {
        const start = pos++;
        if (pos >= length) return length;
        const next = source.charCodeAt(pos);
        if (isLetter(next)) {
          while (isLetter(source.charCodeAt(pos))) pos++;
          if (source.slice(start + 1, pos) === "verb") {
            const end = this.cdSkipVerb(start, pos);
            if (end !== undefined) {
              pos = end;
              continue;
            }
          }
        } else if (next === Code.Backslash) {
          pos++;
        } else {
          const point = source.codePointAt(pos)!;
          pos += point > 0xffff ? 2 : 1;
        }
        continue;
      }
      if (code === Code.OpenBrace) {
        depth++;
      } else if (code === Code.CloseBrace) {
        depth--;
        if (depth === 0) return pos + 1;
      }
      const point = source.codePointAt(pos)!;
      pos += point > 0xffff ? 2 : 1;
    }
    return length;
  }

  private cdEnvironmentName(position: number): { name: string; end: number } | undefined {
    const { source } = this;
    const length = source.length;
    let pos = this.cdSkipWhitespace(position);
    if (source.charCodeAt(pos) !== Code.OpenBrace) return undefined;
    pos++;
    let name = "";
    let segment = pos;
    while (pos < length) {
      const code = source.charCodeAt(pos);
      if (code === Code.CloseBrace) {
        name += source.slice(segment, pos);
        return { name, end: pos + 1 };
      }
      if (code === Code.OpenBrace || code === Code.Backslash) return undefined;
      if (code === Code.Percent) {
        name += source.slice(segment, pos);
        pos++;
        while (pos < length && source.charCodeAt(pos) !== Code.LineFeed) pos++;
        if (source.charCodeAt(pos) === Code.LineFeed) pos++;
        segment = pos;
        continue;
      }
      pos++;
    }
    return undefined;
  }

  private cdSkipEnvironment(position: number): number {
    const { source } = this;
    const length = source.length;
    const opening = this.cdEnvironmentName(position + 6);
    if (!opening) return Math.min(length, position + 6);
    const stack = [opening.name];
    let pos = opening.end;
    while (pos < length && stack.length > 0) {
      const code = source.charCodeAt(pos);
      if (code === Code.Percent) {
        pos++;
        while (pos < length && source.charCodeAt(pos) !== Code.LineFeed) pos++;
        continue;
      }
      if (code === Code.Backslash) {
        const start = pos++;
        if (pos >= length) return length;
        const next = source.charCodeAt(pos);
        if (isLetter(next)) {
          while (isLetter(source.charCodeAt(pos))) pos++;
          const name = source.slice(start + 1, pos);
          if (name === "begin") {
            const env = this.cdEnvironmentName(pos);
            if (!env) return length;
            stack.push(env.name);
            pos = env.end;
            continue;
          }
          if (name === "end") {
            const env = this.cdEnvironmentName(pos);
            if (!env) return length;
            if (stack[stack.length - 1] !== env.name) return env.end;
            stack.pop();
            pos = env.end;
            if (stack.length === 0) return pos;
            continue;
          }
          if (name === "verb") {
            const end = this.cdSkipVerb(start, pos);
            if (end !== undefined) {
              pos = end;
              continue;
            }
          }
        } else if (next === Code.Backslash) {
          pos++;
        } else {
          const point = source.codePointAt(pos)!;
          pos += point > 0xffff ? 2 : 1;
        }
        continue;
      }
      if (code === Code.OpenBrace) {
        pos = this.cdSkipGroup(pos);
        continue;
      }
      const point = source.codePointAt(pos)!;
      pos += point > 0xffff ? 2 : 1;
    }
    return length;
  }

  private nextCDToken(position: number): CDToken | undefined {
    const { source } = this;
    const length = source.length;
    let pos = this.cdSkipWhitespace(position);
    if (pos >= length) return undefined;
    const start = pos;
    const code = source.charCodeAt(pos);
    if (code === Code.OpenBrace) {
      return { kind: "group", start, end: this.cdSkipGroup(pos) };
    }
    if (code === Code.Ampersand) {
      return { kind: "amp", start, end: pos + 1 };
    }
    if (code === Code.Backslash) {
      pos++;
      if (pos >= length) return { kind: "command", start, end: length };
      const next = source.charCodeAt(pos);
      if (isLetter(next)) {
        const nameStart = pos;
        do {
          pos++;
        } while (isLetter(source.charCodeAt(pos)));
        const name = source.slice(nameStart, pos);
        if (name === "verb") {
          const end = this.cdSkipVerb(start, pos);
          if (end !== undefined) return { kind: "command", start, end };
        }
        if (name === "begin") return { kind: "group", start, end: this.cdSkipEnvironment(start) };
        if (name === "end") return { kind: "end", start, end: pos };
        if (name === "cr") return { kind: "row", start, end: pos };
        return { kind: "command", start, end: pos };
      }
      if (next === Code.Backslash) return { kind: "row", start, end: pos + 1 };
      const point = source.codePointAt(pos)!;
      pos += point > 0xffff ? 2 : 1;
      return { kind: "command", start, end: pos };
    }
    const point = source.codePointAt(pos)!;
    const end = pos + (point > 0xffff ? 2 : 1);
    return { kind: "char", char: String.fromCodePoint(point), start, end };
  }

  private cdLabelMarkup(body: string, left: boolean): string {
    const attributes = ' width="0"' + (left ? ' lspace="-1width"' : "") + ' voffset="0.7em"';
    return "<mstyle" + fractionAttributes[MathStyle.Script] + "><mpadded" + attributes + "><mrow>" +
      body + "</mrow></mpadded></mstyle>";
  }

  private cdArrowMarkup(arrowChar: string, first: string, second: string): string {
    if (arrowChar === "=") {
      return '<mover><mo stretchy="true" minsize="3.0em">=</mo>' +
        '<mpadded width="+0.6em" lspace="0.3em"></mpadded></mover>';
    }
    if (arrowChar === "|") {
      return token("mo", "∥", ' fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em"');
    }
    if (arrowChar === ".") return '<mi mathvariant="normal"> </mi>';
    if (arrowChar === ">" || arrowChar === "<") {
      const glyph = arrowChar === ">" ? "→" : "←";
      return "<munderover>" + token("mo", glyph, ' stretchy="true" minsize="3.0em"') +
        arrowLabel(row(second)) + arrowLabel(row(first)) + "</munderover>";
    }
    const glyph = arrowChar === "A" ? "↑" : "↓";
    return this.cdLabelMarkup(first, true) +
      token("mo", glyph, ' fence="false" stretchy="true" minsize="1.8em" maxsize="1.8em"') +
      this.cdLabelMarkup(second, false);
  }

  private readCD(start: number, depth: number): string {
    const parsedRows: CDToken[][] = [];
    for (;;) {
      const row: CDToken[] = [];
      let terminator: CDToken | undefined;
      for (;;) {
        const token = this.nextCDToken(this.position);
        if (!token) throw new Failure("Expected \\\\ or \\cr or \\end", this.source.length);
        this.position = token.end;
        if (token.kind === "row" || token.kind === "amp" || token.kind === "end") {
          terminator = token;
          break;
        }
        row.push(token);
      }
      parsedRows.push(row);
      if (terminator.kind === "row" || terminator.kind === "amp") continue;
      const closingName = this.readEnvironmentName("CD");
      if (closingName !== "CD") {
        throw new Failure("Expected \\end{CD}, got \\end{" + shortName(closingName) + "}",
          terminator.start);
      }
      if (row.length === 0) parsedRows.pop();
      break;
    }

    const rows: string[][] = [];
    let maxColumns = 0;
    for (let i = 0; i < parsedRows.length; i++) {
      const tokens = parsedRows[i]!;
      const row: string[] = [];
      let cellStart = -1;
      let cellEnd = -1;
      const flushCell = (): void => {
        row.push(cellStart >= 0 ? this.parseRange(cellStart, cellEnd, depth, MathStyle.Display) : "");
        cellStart = -1;
        cellEnd = -1;
      };
      for (let j = 0; j < tokens.length;) {
        const token = tokens[j++]!;
        if (!(token.kind === "char" && token.char === "@")) {
          if (cellStart < 0) cellStart = token.start;
          cellEnd = token.end;
          continue;
        }
        flushCell();
        if (j >= tokens.length) {
          throw new Failure('Expected one of "<>AV=|." after @', token.start);
        }
        const arrowToken = tokens[j]!;
        if (arrowToken.kind !== "char" || arrowToken.char === undefined ||
          !"<>AV=|.".includes(arrowToken.char)) {
          throw new Failure('Expected one of "<>AV=|." after @', arrowToken.start);
        }
        const arrowChar = arrowToken.char;
        j++;
        if (arrowChar === "=" || arrowChar === "|" || arrowChar === ".") {
          row.push(this.cdArrowMarkup(arrowChar, "", ""));
          continue;
        }
        const labels: string[] = [];
        for (let labelIndex = 0; labelIndex < 2; labelIndex++) {
          let labelStart = -1;
          let labelEnd = -1;
          let found = false;
          while (j < tokens.length) {
            const labelToken = tokens[j]!;
            if (labelToken.kind === "char" && labelToken.char === arrowChar) {
              j++;
              found = true;
              break;
            }
            if (labelToken.kind === "char" && labelToken.char === "@") {
              throw new Failure("Missing a " + arrowChar + " character to complete a CD arrow.",
                labelToken.start);
            }
            if (labelStart < 0) labelStart = labelToken.start;
            labelEnd = labelToken.end;
            j++;
          }
          if (!found) {
            throw new Failure("Missing a " + arrowChar + " character to complete a CD arrow.",
              tokens[tokens.length - 1]?.end ?? arrowToken.end);
          }
          labels.push(labelStart >= 0 ? this.parseRange(labelStart, labelEnd, depth, MathStyle.Display) : "");
        }
        row.push(this.cdArrowMarkup(arrowChar, labels[0]!, labels[1]!));
      }
      if (i % 2 === 0) {
        row.push(cellStart >= 0 ? this.parseRange(cellStart, cellEnd, depth, MathStyle.Display) : "");
      } else if (row.length > 0) {
        row.shift();
      }
      maxColumns = Math.max(maxColumns, row.length);
      rows.push(row);
    }
    rows.push([]);
    if (maxColumns > MAX_COLUMNS) throw new Failure("Too many columns in CD row", start);
    this.remainingTableSlots -= Math.max(1, maxColumns) * rows.length;
    if (this.remainingTableSlots < 0) {
      throw new Failure("Table layout exceeds " + MAX_TABLE_SLOTS + " slots", start);
    }
    let markup = '<mtable scriptlevel="0" displaystyle="true" rowspacing="0.25em" columnspacing="0.5em">';
    for (const row of rows) {
      markup += "<mtr>";
      for (const cell of row) markup += "<mtd>" + cell + "</mtd>";
      markup += "</mtr>";
    }
    return markup + "</mtable>";
  }

  private readSpanningCell(available: number, depth: number, cellStyle: MathStyle): TableCell {
    const start = this.position;
    this.position += "\\multicolumn".length;
    const span = this.readColumnCount();
    if (span > available) throw new Failure("Cell spans too many columns", start);
    const format = this.readArrayColumns(depth).styles;
    if (format.length !== 1) throw new Failure("Expected one column format for \\multicolumn", start);
    if (this.skipSpace() !== Code.OpenBrace) throw new Failure("Expected a spanning cell", this.position);
    this.position++;
    const body = this.readList(End.Group, depth + 1, "", cellStyle);
    const next = this.skipSpace();
    if (next !== Code.Ampersand && (next !== Code.Backslash ||
      !(this.source[this.position + 1] === "\\" || this.atControl("end") ||
        this.atControl("cr")))) {
      throw new Failure("Expected a cell separator after \\multicolumn", this.position);
    }
    return { body, style: format[0]!, span };
  }

  private readTableRules(rows: TableRow[]): void {
    while (this.skipSpace() === Code.Backslash) {
      const previous = rows.at(-1);
      const dashed = this.atControl("hdashline");
      if (dashed || this.atControl("hline")) {
        this.position += dashed ? "\\hdashline".length : "\\hline".length;
        rows.push({ kind: "full", dashed, repeated: typeof previous === "object" && previous.kind === "full" });
      } else if (this.atControl("cline")) {
        const position = this.position;
        this.position += "\\cline".length;
        if (this.skipSpace() !== Code.OpenBrace) throw new Failure("Expected a \\cline range", this.position);
        this.position++;
        const first = this.readColumnNumber();
        if (this.skipSpace() !== Code.Minus) throw new Failure("Expected - in \\cline", this.position);
        this.position++;
        const last = this.readColumnNumber();
        if (this.skipSpace() !== Code.CloseBrace) throw new Failure("Expected } after \\cline", this.position);
        this.position++;
        if (last < first) throw new Failure("Reversed \\cline range", position);
        const range = { first, last, position };
        if (typeof previous === "object" && previous.kind === "partial") previous.ranges.push(range);
        else rows.push({ kind: "partial", ranges: [range] });
      } else {
        break;
      }
    }
  }

  private readColumnNumber(limit = MAX_COLUMNS): number {
    let code = this.skipSpace();
    if (code === Code.Plus) {
      this.position++;
      code = this.skipSpace();
    }
    const start = this.position;
    let number = 0;
    while (isDigit(code)) {
      number = number * 10 + code - 48;
      if (number > limit) throw new Failure("Column number exceeds " + limit, start);
      code = this.source.charCodeAt(++this.position);
      while (code === Code.Percent) {
        this.skipComment();
        if (this.source.charCodeAt(this.position) === Code.LineFeed) this.position++;
        code = this.source.charCodeAt(this.position);
      }
    }
    if (number === 0) throw new Failure("Expected a positive column number", start);
    return number;
  }

  private readColumnCount(limit = MAX_COLUMNS): number {
    if (this.skipSpace() !== Code.OpenBrace) throw new Failure("Expected a braced column count", this.position);
    this.position++;
    const count = this.readColumnNumber(limit);
    if (this.skipSpace() !== Code.CloseBrace) throw new Failure("Expected } after column count", this.position);
    this.position++;
    return count;
  }

  private readPairColumnCount(limit = 1_073_741_823): number {
    const start = this.position;
    const first = this.skipSpace();
    if (first !== Code.OpenBrace) {
      const position = this.position;
      if (first === Code.Backslash) {
        if (!this.preExpanded) throw NEEDS_EXPANSION;
        throw new Failure("Expected a positive column number", position);
      }
      if (first >= 48 && first <= 57) {
        this.position++;
        const value = first - 48;
        if (value === 0) throw new Failure("Expected a positive column number", position);
        return value;
      }
      throw new Failure("Expected a braced column count", start);
    }
    this.position++;
    let value = 0;
    let digits = 0;
    for (;;) {
      const code = this.skipSpace();
      if (code === Code.CloseBrace) {
        this.position++;
        break;
      }
      if (code === Code.Backslash) {
        if (!this.preExpanded) throw NEEDS_EXPANSION;
        const position = this.position;
        this.position++;
        const name = this.readControlName();
        if (name === "relax") continue;
        throw new Failure("Expected a positive column number", position);
      }
      if (code === End.Source) throw new Failure("Expected } after column count", this.position);
      if (code < 48 || code > 57) throw new Failure("Expected a positive column number", this.position);
      value = value * 10 + code - 48;
      if (value > limit) throw new Failure("Column number exceeds " + limit, start);
      this.position++;
      digits++;
    }
    if (digits === 0 || value === 0) throw new Failure("Expected a positive column number", start);
    return value;
  }

  private readArrayColumns(depth: number): { styles: string[]; leadingRule: boolean; trailingRule: boolean } {
    const start = this.position;
    const tokens = this.readPreamble(depth);
    const styles = arrayColumnStyles(tokens);
    if (styles.length > MAX_COLUMNS) throw new Failure("Too many array columns", start);
    let firstAlignment = -1;
    let lastAlignment = -1;
    for (let i = 0; i < tokens.length; i++) {
      const symbol = tokens[i]!.symbol;
      if (symbol === "l" || symbol === "c" || symbol === "r") {
        if (firstAlignment < 0) firstAlignment = i;
        lastAlignment = i;
      }
    }
    const isRule = (token: ColumnToken | undefined): boolean =>
      token !== undefined && (token.symbol === "|" || token.symbol === ":");
    const leadingRule = isRule(tokens[0]) ||
      (firstAlignment > 0 && tokens.slice(0, firstAlignment).some(isRule));
    const trailingRule = isRule(tokens.at(-1)) ||
      (lastAlignment >= 0 && tokens.slice(lastAlignment + 1).some(isRule));
    return { styles, leadingRule, trailingRule };
  }

  private readPreamble(depth: number): ColumnToken[] {
    this.checkDepth(depth);
    const first = this.skipSpace();
    if (first !== Code.OpenBrace) {
      const position = this.position;
      if (first === Code.Backslash) {
        if (!this.preExpanded) throw NEEDS_EXPANSION;
        this.position++;
        const name = this.readControlName();
        if (name === "relax") return [];
        if (name === "@char") {
          const symbol = String.fromCodePoint(this.readAttCharCode());
          if (symbol === "l" || symbol === "c" || symbol === "r" || symbol === "|" || symbol === ":") {
            return [{ symbol, position }];
          }
          throw new Failure("Unsupported array column " + JSON.stringify(symbol), position);
        }
        throw new Failure("Unsupported array column \\" + name, position);
      }
      const symbol = this.source[position];
      if (symbol === "l" || symbol === "c" || symbol === "r" || symbol === "|" || symbol === ":") {
        this.position++;
        return [{ symbol, position }];
      }
      throw new Failure("Expected a braced array column preamble", position);
    }
    this.position++;
    const tokens: ColumnToken[] = [];
    while (this.skipSpace() !== Code.CloseBrace) {
      const position = this.position;
      if (this.source.charCodeAt(position) === Code.Backslash) {
        if (!this.preExpanded) throw NEEDS_EXPANSION;
        this.position++;
        const name = this.readControlName();
        if (name === "relax") continue;
        if (name === "@char") {
          const character = String.fromCodePoint(this.readAttCharCode());
          if (character === "l" || character === "c" || character === "r" || character === "|" || character === ":") {
            tokens.push({ symbol: character, position });
            continue;
          }
          throw new Failure("Unsupported array column " + JSON.stringify(character), position);
        }
        throw new Failure("Unsupported array column \\" + name, position);
      }
      const symbol = this.source[position];
      if (!symbol) throw new Failure("Expected } after the array column preamble", position);
      this.position++;
      if (symbol === "*") {
        const count = this.readColumnCount();
        const repeated = this.readPreamble(depth + 1);
        if (tokens.length + count * repeated.length > 4 * MAX_COLUMNS) {
          throw new Failure("Array preamble too long", position);
        }
        for (let i = 0; i < count; i++) tokens.push(...repeated);
      } else if (symbol === "l" || symbol === "c" || symbol === "r" ||
        symbol === "|" || symbol === ":" || symbol === "@") {
        if (symbol === "@") {
          if (this.skipSpace() !== Code.OpenBrace) throw new Failure("Expected @{} in the array preamble", position);
          this.position++;
          if (this.skipSpace() !== Code.CloseBrace) throw new Failure("Only empty @{} is supported", position);
          this.position++;
        }
        tokens.push({ symbol, position });
      } else {
        throw new Failure("Unsupported array column " + JSON.stringify(symbol), position);
      }
    }
    this.position++;
    return tokens;
  }

  private readTableSpacing(): string {
    const option = /^\[[ \t\r\n]*\+?(\d+(?:\.\d*)?|\.\d+)[ \t\r\n]*([a-z]{2})[ \t\r\n]*\]/
      .exec(this.source.slice(this.position));
    const unit = option?.[2];
    const scale = unit && pointsPerUnit.get(unit);
    if (!option || !scale) throw new Failure("Expected nonnegative row spacing with a unit", this.position);
    const value = Number(option[1]);
    const points = value * scale;
    if (points > 16_383) throw new Failure("Row spacing exceeds TeX's dimension limit", this.position);
    this.position += option[0].length;
    if (value === 0) return "";
    return unit === "em" || unit === "ex" ? value + unit : points * 96 / 72.27 + "px";
  }

  private readSubstack(depth: number, font: MathFont): string {
    const table = '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">';
    if (this.skipSpace() !== Code.OpenBrace) {
      const body = this.readArgument(depth, font, MathStyle.Script, AtomContext.SimpleArgument);
      return table + (body === EMPTY_ROW ? "" : stackRow(body)) + "</mtable>";
    }
    this.position++;

    const { source } = this;
    let rows = "";
    for (;;) {
      this.skipSpace();
      const body = this.readList(End.Stack, depth, font, MathStyle.Script);
      if (source.charCodeAt(this.position) === Code.CloseBrace) {
        if (body !== "") rows += stackRow(body);
        this.position++;
        return table + rows + "</mtable>";
      }
      const rowBreak = source.charCodeAt(this.position + 1) === Code.Backslash;
      if (rowBreak) {
        const spacing = this.readRowBreak() === Code.OpenBracket ? this.readStackSpacing() : 0;
        rows += stackRow(body, spacing);
      } else {
        rows += stackRow(body);
        this.position += 3;
      }
    }
  }

  private readStackSpacing(): number {
    const option = /^\[[ \t\r\n]*\+?([0-9]+)[ \t\r\n]*pt[ \t\r\n]*\]/.exec(this.source.slice(this.position));
    if (!option || option[1] === undefined) {
      throw new Failure("Expected nonnegative whole-point row spacing", this.position);
    }
    const points = Number(option[1]);
    if (points > 16_383) throw new Failure("Row spacing exceeds TeX's dimension limit", this.position);
    this.position += option[0].length;
    return points * 96 / 72.27;
  }

  private readRowBreak(): number {
    this.position += 2;
    const { source } = this;
    let option = source.charCodeAt(this.position);
    while (option === Code.Percent) {
      this.position++;
      this.skipComment();
      if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
      option = source.charCodeAt(this.position);
    }
    return option;
  }

  private readTagText(depth: number): TextParseResult {
    const codeAfterSpace = this.skipSpace();
    if (codeAfterSpace === End.Source) {
      throw new Failure("Expected a text group", this.position);
    }
    if (codeAfterSpace === Code.OpenBrace) {
      this.position++;
      return this.readTextItems(depth, DEFAULT_TEXT_STATE);
    }
    const { source, position: start } = this;
    const code = source.charCodeAt(start);
    if (code === Code.Backslash) {
      this.position++;
      const name = this.readControlName();
      if (name === "\\") {
        return {
          items: [{ kind: "markup", markup: this.readLineBreak(MathStyle.Text) }],
          legacy: "", complex: true,
        };
      }
      if (name === "relax") return { items: [], legacy: "", complex: true };
      const value = textControls[name];
      if (value === undefined) {
        throw new Failure("Unsupported text command \\" + shortName(name), start);
      }
      return { items: [], legacy: value, complex: false };
    }
    if (code === End.Source || code === Code.CloseBrace || code === Code.Ampersand ||
      code === 36 || code === 35 || code === 94 || code === 95) {
      throw new Failure("Expected a text group", start);
    }
    this.position++;
    if (code === 126) return { items: [], legacy: "&#160;", complex: false };
    if (code === TEXT_SPACE_MARKER_CODE) {
      return { items: [], legacy: "&#160;", complex: false };
    }
    const point = source.codePointAt(start)!;
    if (point > 0xffff) this.position++;
    if (point < 32 || (point >= 0xd800 && point <= 0xdfff) || point === 0xfffe || point === 0xffff) {
      throw new Failure("Invalid text character", start);
    }
    const text = source.slice(start, this.position);
    return {
      items: [],
      legacy: point === 60 ? "&lt;" : point === 62 ? "&gt;" : text,
      complex: false,
    };
  }

  private parseRange(start: number, end: number, depth: number, style: MathStyle): string {
    if (end <= start) return "";
    const sub = new Parser(this.source.slice(start, end), undefined, this.displayMode, this.trust, this.preExpanded);
    sub.fenceDepth = this.fenceDepth;
    sub.scannedArgumentDepth = this.scannedArgumentDepth;
    const macroBraces = this.expansion?.macroBraceStarts;
    if (macroBraces !== undefined) {
      const shifted = new Map<number, number>();
      for (const [key, value] of macroBraces) {
        if (key >= start && key <= end) shifted.set(key - start, value - start);
      }
      sub.localMacroBraceStarts = shifted;
    }
    try {
      return sub.readList(End.Source, depth, "", style);
    } catch (error) {
      if (isFailure(error)) {
        throw new Failure(error.message, start + error.position);
      }
      throw error;
    }
  }

  private topLevelTextMarkup(arg: TextParseResult, literalPlainSpaces: boolean): string {
    if (!arg.complex && arg.legacy === "") return EMPTY_ROW;
    return arg.complex
      ? renderTextExpression(mergeTextItems(arg.items), literalPlainSpaces)
      : textGroupMarkup(arg.legacy, "");
  }

  private appendTextGroupItems(items: TextItem[], innerItems: readonly TextItem[], literalPlainSpaces: boolean): void {
    const merged = mergeTextItems(innerItems);
    if (merged.length === 0) {
      items.push({ kind: "markup", markup: EMPTY_ROW });
    } else if (merged.length === 1) {
      items.push(merged[0]!);
    } else {
      items.push({
        kind: "markup",
        markup: "<mrow>" + serializeTextNodes(merged, literalPlainSpaces) + "</mrow>",
      });
    }
  }

  // Read a braced run of characters that text mode copies literally, with spaces made unbreakable.
  private readPlainText(depth: number): string | undefined {
    if (depth > MAX_DEPTH || this.skipSpace() !== Code.OpenBrace) return undefined;
    const { source } = this;
    let p = this.position + 1;
    let start = p;
    let text = "";
    for (;;) {
      const code = source.charCodeAt(p);
      if (isLetter(code) || isDigit(code) || plainTextCodes[code] === true ||
        (code === Code.Minus && source.charCodeAt(p + 1) !== Code.Minus)) {
        p++;
      } else if (code === Code.Space || code === TEXT_SPACE_MARKER_CODE) {
        text += source.slice(start, p) + "&#160;";
        p++;
        if (code === Code.Space) while (isSpace(source.charCodeAt(p))) p++;
        start = p;
      } else if (code === Code.CloseBrace) {
        text += source.slice(start, p);
        if (text === "") return undefined;
        this.position = p + 1;
        return text;
      } else {
        return undefined;
      }
    }
  }

  private readTextArgumentItems(depth: number, state: TextState, nested: boolean): TextParseResult {
    this.checkDepth(depth);
    const code = this.skipSpace();
    if (code === Code.OpenBrace) {
      const open = this.position;
      this.position++;
      this.scannedArgumentDepth++;
      let result: TextParseResult;
      try {
        result = this.readTextItems(depth, state);
      } finally {
        this.scannedArgumentDepth--;
      }
      if (this.expansion?.emptyTextGroups?.has(open)) {
        const items = mergeTextItems(result.items);
        if (result.legacy === "" && items.length === 0) {
          return {
            items: [{ kind: "markup", markup: EMPTY_ROW }],
            legacy: "",
            complex: true,
          };
        }
      }
      return result;
    }
    if (!nested && code === Code.Backslash && this.atControl("relax")) {
      this.position++;
      this.readControlName();
      return { items: [], legacy: "", complex: true };
    }
    if (code === End.Source || code === Code.CloseBrace) {
      throw new Failure("Expected a text group", this.position);
    }
    return this.readTextSingleToken(depth, state);
  }

  private skipTextComment(): void {
    const { source } = this;
    this.skipComment();
    if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
  }

  private readTextAccentItems(depth: number, state: TextState, name: string): TextParseResult {
    this.checkDepth(depth);
    const { source } = this;
    if (isControlWordLetter(name.charCodeAt(0))) {
      this.skipSpace();
    } else {
      while (source.charCodeAt(this.position) === Code.Percent) this.skipTextComment();
    }
    let code = source.charCodeAt(this.position);
    if (code === End.Source || code === Code.CloseBrace) {
      throw new Failure("Expected a text argument", this.position);
    }
    if (code === Code.OpenBrace) {
      this.position++;
      return this.readTextItems(depth + 1, state);
    }
    if (isSpace(code)) {
      do {
        this.position++;
        code = source.charCodeAt(this.position);
      } while (isSpace(code));
      return {
        items: [{ kind: "text", text: "&#160;", variant: "" }],
        legacy: "&#160;",
        complex: false,
      };
    }
    if (code === Code.Backslash) {
      const saved = this.position;
      this.position++;
      const innerName = this.readControlName();
      if (innerName === "relax") {
        throw new Failure("Got group of unknown type: 'internal'", saved);
      }
      if (Object.prototype.hasOwnProperty.call(fontDeclarations, innerName) ||
        mathStyles[innerName] !== undefined || mathSizes[innerName] !== undefined) {
        throw new Failure("Expected a text argument", saved);
      }
      if (innerName !== "hbox" && Object.prototype.hasOwnProperty.call(textFonts, innerName)) {
        const derived = applyTextFontState(state, innerName);
        return this.readTextArgumentItems(depth + 1, derived, true);
      }
      this.position = saved;
    }
    return this.readTextSingleToken(depth, state);
  }

  private textAccentBaseMarkup(base: string, state: TextState): string {
    const normalizedBase = base === "i" ? "ı" : base === "j" ? "ȷ" : base;
    const variant = textStateVariant(state);
    return variant
      ? '<mtext mathvariant="' + variant + '">' + escapeText(normalizedBase) + "</mtext>"
      : "<mtext>" + escapeText(normalizedBase) + "</mtext>";
  }

  private readTextAccentedChar(
    base: string, state: TextState, decomposedMarks: readonly string[],
  ): string {
    const marks = [...decomposedMarks, ...this.readTrailingAccentMarks()];
    return applyUnicodeAccents(this.textAccentBaseMarkup(base, state), marks, "text");
  }

  private readTextAccentedRawChar(character: string, state: TextState): string {
    const rawMarkup = textUnicodeRawMarkup(character, state);
    const base = rawMarkup ?? this.textAccentBaseMarkup(
      textUnicodeReplacements[character] ?? character, state);
    return applyUnicodeAccents(base, this.readTrailingAccentMarks(), "text");
  }

  private readTextSingleToken(depth: number, state: TextState): TextParseResult {
    this.checkDepth(depth);
    const { source } = this;
    const start = this.position;
    const code = source.charCodeAt(start);
    if (code === TEXT_SPACE_MARKER_CODE) {
      this.position = start + 1;
      return {
        items: [{ kind: "text", text: "&#160;", variant: "" }],
        legacy: "&#160;",
        complex: false,
      };
    }
    if (code === Code.Backslash) {
      this.position++;
      const name = this.readControlName();
      if (name === "\\") {
        return {
          items: [{ kind: "markup", markup: this.readLineBreak(MathStyle.Text) }],
          legacy: "", complex: true,
        };
      }
      if (name === "relax") return { items: [], legacy: "", complex: true };
      if ((name === "nonumber" || name === "notag") && !this.preExpanded) {
        throw NEEDS_EXPANSION;
      }
      if (name === "verb") {
        return {
          items: [{ kind: "markup", markup: this.readVerb(start) }],
          legacy: "", complex: true,
        };
      }
      if (Object.prototype.hasOwnProperty.call(fontDeclarations, name)) {
        return { items: [{ kind: "markup", markup: EMPTY_ROW }], legacy: "", complex: true };
      }
      if (mathStyles[name] !== undefined) {
        return {
          items: [{ kind: "markup", markup: "<mstyle" + fractionAttributes[mathStyles[name]!] + "></mstyle>" }],
          legacy: "", complex: true,
        };
      }
      if (mathSizes[name] !== undefined) {
        return {
          items: [{ kind: "markup", markup: '<mstyle mathsize="' + mathSizes[name] + '"></mstyle>' }],
          legacy: "", complex: true,
        };
      }
      const spacingWidth = name === "," || name === "thinspace" ? 3 / 18 :
        name === ":" || name === "medspace" || name === ">" ? 4 / 18 :
        name === ";" || name === "thickspace" ? 5 / 18 :
        name === "!" || name === "negthinspace" ? -3 / 18 :
        name === "quad" ? 1 : name === "qquad" ? 2 :
        name === "enskip" || name === "enspace" ? 0.5 :
        name === "negmedspace" ? -4 / 18 :
        name === "negthickspace" ? -0.277 : undefined;
      if (spacingWidth !== undefined) {
        return {
          items: [{ kind: "markup", markup: spaceMarkup(spacingWidth) }],
          legacy: "", complex: true,
        };
      }
      if (name === "vdots") {
        return { items: [{ kind: "markup", markup: textVdotsMarkup }], legacy: "", complex: true };
      }
      if (builtinMacro("\\" + name) !== undefined || specialMacroNames.has("\\" + name) ||
        definitionNames.has(name) || name === "expandafter") {
        throw NEEDS_EXPANSION;
      }
      const value = textControls[name];
      if (value === undefined) {
        throw new Failure("Unsupported text command \\" + shortName(name), start);
      }
      if (isLetter(name.charCodeAt(0))) {
        while (isSpace(source.charCodeAt(this.position))) this.position++;
      }
      const items: TextItem[] = [];
      if (value === "\u0000") items.push({ kind: "markup", markup: "<mo>…</mo>" });
      else if (value === "&#160;") items.push({ kind: "text", text: value, variant: "" });
      else items.push({ kind: "text", text: value, variant: textStateVariant(state) });
      return { items, legacy: value, complex: false };
    }
    const point = source.codePointAt(start)!;
    if (point < 32 || (point >= 0xd800 && point <= 0xdfff)) {
      throw new Failure("Invalid text character", start);
    }
    const character = String.fromCodePoint(point);
    if (isExcludedUnicodeCharacter(point) || isCombiningAccent(point)) {
      throw new Failure("Unexpected character " + JSON.stringify(character), start);
    }
    this.position = start + character.length;
    if (code === 36 || code === 38 || code === 35 || code === 94 || code === 95) {
      throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
    }
    if (code === 126) {
      return { items: [{ kind: "text", text: "&#160;", variant: "" }], legacy: "&#160;", complex: false };
    }
    const raw = character;
    const hasMark = this.position < source.length &&
      isCombiningAccent(source.charCodeAt(this.position));
    if (rawUnicodeTextRejected.has(raw) && !hasMark) {
      throw new Failure("Unsupported text character " + JSON.stringify(raw), start);
    }
    if (rawMathUnicodeOperators.has(raw) && !hasMark) {
      throw new Failure("Can't use function '" + raw + "' in text mode", start);
    }
    if (raw === "⋮" && !hasMark) {
      return { items: [{ kind: "markup", markup: textVdotsMarkup }], legacy: "", complex: true };
    }
    if ((raw === "`" || raw === "'") && !hasMark) {
      const quote = raw === "`" ? "‘" : "’";
      return { items: [{ kind: "text", text: quote, variant: textStateVariant(state) }], legacy: quote, complex: false };
    }
    const decomposed = raw.length === 1 ? decomposeUnicodeAccents(raw) : undefined;
    if (decomposed !== undefined) {
      return {
        items: [{ kind: "markup", markup: this.readTextAccentedChar(decomposed.base, state, decomposed.marks) }],
        legacy: "", complex: true,
      };
    }
    if (hasMark) {
      return {
        items: [{ kind: "markup", markup: this.readTextAccentedRawChar(raw, state) }],
        legacy: "", complex: true,
      };
    }
    const rawMarkup = textUnicodeRawMarkup(raw, state);
    if (rawMarkup !== undefined) {
      return { items: [{ kind: "markup", markup: rawMarkup }], legacy: "", complex: true };
    }
    const replacement = textUnicodeReplacements[raw] ?? raw;
    const text = point === 60 ? "&lt;" : point === 62 ? "&gt;" : replacement;
    return {
      items: [{ kind: "text", text, variant: textStateVariant(state) }],
      legacy: text,
      complex: false,
    };
  }

  private readTextItems(depth: number, state: TextState): TextParseResult {
    this.checkDepth(depth);
    const { source } = this;
    const items: TextItem[] = [];
    let legacy = "";
    let complex = false;
    const variant = textStateVariant(state);
    const monospace = variant === "monospace";
    let direct = "";
    let emptyGroup = false;
    const finish = (): TextParseResult => {
      if (!complex && emptyGroup) {
        const merged = mergeTextItems(items);
        if (merged.length > 1 || merged.some((item) =>
          item.kind === "text" ? item.text !== "" : item.markup !== EMPTY_ROW)) {
          complex = true;
        }
      }
      return { items, legacy, complex };
    };
    const flushDirect = (): void => {
      if (direct === "") return;
      const text = ligateText(direct, monospace);
      direct = "";
      legacy += text;
      items.push({ kind: "text", text, variant });
    };
    while (this.position < source.length) {
      const start = this.position++;
      const code = source.charCodeAt(start);
      if (code === TEXT_SPACE_MARKER_CODE) {
        flushDirect();
        legacy += "&#160;";
        items.push({ kind: "text", text: "&#160;", variant: "" });
        continue;
      }
      if (code >= 128) {
        flushDirect();
        const point = source.codePointAt(start)!;
        if (point >= 0xd800 && point <= 0xdfff) {
          throw new Failure("Invalid text character", start);
        }
        const character = String.fromCodePoint(point);
        if (isExcludedUnicodeCharacter(point) || isCombiningAccent(point)) {
          throw new Failure("Unexpected character " + JSON.stringify(character), start);
        }
        const end = start + character.length;
        this.position = end;
        const hasMark = this.position < source.length &&
          isCombiningAccent(source.charCodeAt(this.position));
        if (rawUnicodeTextRejected.has(character) && !hasMark) {
          throw new Failure("Unsupported text character " + JSON.stringify(character), start);
        }
        if (rawMathUnicodeOperators.has(character) && !hasMark) {
          throw new Failure("Can't use function '" + character + "' in text mode", start);
        }
        if (character === "⋮" && !hasMark) {
          complex = true;
          items.push({ kind: "markup", markup: textVdotsMarkup });
          continue;
        }
        const decomposed = decomposeUnicodeAccents(character);
        if (decomposed !== undefined) {
          complex = true;
          items.push({
            kind: "markup",
            markup: this.readTextAccentedChar(decomposed.base, state, decomposed.marks),
          });
          continue;
        }
        if (hasMark) {
          complex = true;
          items.push({
            kind: "markup",
            markup: this.readTextAccentedRawChar(character, state),
          });
          continue;
        }
        const rawMarkup = textUnicodeRawMarkup(character, state);
        if (rawMarkup !== undefined) {
          complex = true;
          items.push({ kind: "markup", markup: rawMarkup });
          continue;
        }
        const replacement = textUnicodeReplacements[character] ?? character;
        legacy += replacement;
        items.push({ kind: "text", text: replacement, variant });
        continue;
      }
      if (isLetter(code)) {
        if (isCombiningAccent(source.charCodeAt(this.position))) {
          flushDirect();
          complex = true;
          items.push({
            kind: "markup",
            markup: this.readTextAccentedChar(source[start]!, state, []),
          });
          continue;
        }
        while (isLetter(source.charCodeAt(this.position))) {
          if (isCombiningAccent(source.charCodeAt(this.position + 1))) break;
          this.position++;
        }
        direct += source.slice(start, this.position);
      } else if (code === Code.CloseBrace) {
        flushDirect();
        return finish();
      } else if (code === Code.OpenBrace) {
        flushDirect();
        const inner = this.readTextItems(depth + 1, state);
        const innerMerged = mergeTextItems(inner.items);
        const innerEmpty = inner.legacy === "" &&
          innerMerged.every((item) => item.kind === "markup" && item.markup === EMPTY_ROW);
        if (innerEmpty) emptyGroup = true;
        if (inner.complex || innerMerged.length > 1) complex = true;
        else if (!innerEmpty) legacy += inner.legacy;
        this.appendTextGroupItems(items, inner.items, variant !== "");
      } else if (isSpace(code)) {
        flushDirect();
        while (isSpace(source.charCodeAt(this.position))) this.position++;
        legacy += "&#160;";
        items.push({ kind: "text", text: "&#160;", variant: "" });
      } else if (code === Code.Percent) {
        this.skipComment();
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
      } else if (code === Code.Backslash) {
        const name = this.readControlName();
        if (name === "relax" && (this.genfracStyleParsing || this.preExpanded)) {
          while (isSpace(source.charCodeAt(this.position))) this.position++;
          continue;
        }
      if (name === "verb") {
        flushDirect();
        if (variant === "monospace") {
          const verb = this.readVerbBody(start);
          items.push({ kind: "text", text: escapeText(verb), variant });
        } else {
          items.push({ kind: "markup", markup: this.readVerb(start) });
        }
        complex = true;
        continue;
      }
        if (name === "@char") {
          const character = String.fromCodePoint(this.readAttCharCode());
          complex = true;
          if (character === " ") {
            flushDirect();
            items.push({ kind: "text", text: "\u00a0", variant });
          } else {
            direct += character;
          }
          continue;
        }
        flushDirect();
        if (name === "nonumber" || name === "notag") {
          const target = this.tagContexts.at(-1);
          if (target !== undefined) target.notag = true;
          while (isSpace(source.charCodeAt(this.position))) this.position++;
          continue;
        }
        if (this.readTextTrustCommand(name, start, depth, state, items)) {
          complex = true;
          continue;
        }
        const handled = this.parseTextControl(name, start, depth, state, items);
        if (handled !== undefined) {
          complex = true;
          if (handled.stop) return finish();
          continue;
        }
        if (builtinMacro("\\" + name) !== undefined || specialMacroNames.has("\\" + name) ||
          definitionNames.has(name) || name === "expandafter") {
          throw NEEDS_EXPANSION;
        }
        const value = textControls[name];
        if (value === undefined) {
          throw new Failure("Unsupported text command \\" + shortName(name), start);
        }
        legacy += value;
        if (value === "\u0000") items.push({ kind: "markup", markup: "<mo>…</mo>" });
        else if (value === "&#160;") items.push({ kind: "text", text: value, variant: "" });
        else items.push({ kind: "text", text: value, variant });
        if (isControlWordLetter(name.charCodeAt(0))) {
          while (isSpace(source.charCodeAt(this.position))) this.position++;
        }
      } else if (code === 126) {
        flushDirect();
        legacy += "&#160;";
        items.push({ kind: "text", text: "&#160;", variant: "" });
      } else if (code === 96 || code === 39) {
        direct += source[start]!;
      } else if (code === 36) {
        flushDirect();
        complex = true;
        this.readTextMathDollar(depth, items);
      } else if (code === 38 || code === 35 || code === 94 || code === 95) {
        throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
      } else {
        const point = source.codePointAt(start)!;
        if (point < 32 || (point >= 0xd800 && point <= 0xdfff)) {
          throw new Failure("Invalid text character", start);
        }
        if (isExcludedUnicodeCharacter(point)) {
          throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
        }
        const raw = source.slice(start, this.position);
        if (isCombiningAccent(source.charCodeAt(this.position))) {
          flushDirect();
          complex = true;
          items.push({
            kind: "markup",
            markup: this.readTextAccentedChar(raw, state, []),
          });
          continue;
        }
        direct += raw;
      }
    }
    throw new Failure("Expected }", this.position);
  }

  private parseTextControl(
    name: string, start: number, depth: number, state: TextState, items: TextItem[],
  ): { stop: boolean } | undefined {
    const literal = textStateVariant(state) !== "";
    if (name === "\\") {
      items.push({ kind: "markup", markup: this.readLineBreak(MathStyle.Text) });
      return { stop: false };
    }
    if (name === "(") {
      this.readTextMathParen(depth, items);
      return { stop: false };
    }
    if (name === ")" || name === "]") {
      throw new Failure("Unexpected \\" + name, start);
    }
    if (name === "html@mathml") {
      this.readTextArgumentItems(depth + 1, state, true);
      const arg = this.readTextArgumentItems(depth + 1, state, true);
      this.appendTextGroupItems(items, arg.items, textStateVariant(state) !== "");
      return { stop: false };
    }
    if (Object.prototype.hasOwnProperty.call(textFontDeclarations, name)) {
      const nextState: TextState = { ...state, mathFont: textFontDeclarations[name]! };
      this.skipSpace();
      const rest = this.readTextItems(depth + 1, nextState);
      this.appendTextGroupItems(items, rest.items, textStateVariant(nextState) !== "");
      return { stop: true };
    }
    if (Object.prototype.hasOwnProperty.call(mathSizes, name)) {
      this.skipSpace();
      const rest = this.readTextItems(depth + 1, state);
      items.push({
        kind: "markup",
        markup: '<mstyle mathsize="' + mathSizes[name] + '">' +
          serializeTextNodes(mergeTextItems(rest.items), literal) + "</mstyle>",
      });
      return { stop: true };
    }
    if (Object.prototype.hasOwnProperty.call(mathStyles, name)) {
      this.skipSpace();
      const rest = this.readTextItems(depth + 1, state);
      items.push({
        kind: "markup",
        markup: "<mstyle" + fractionAttributes[mathStyles[name]!] + ">" +
          serializeTextNodes(mergeTextItems(rest.items), literal) + "</mstyle>",
      });
      return { stop: true };
    }
    if (Object.prototype.hasOwnProperty.call(textFonts, name)) {
      if (name === "hbox") {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const merged = mergeTextItems(arg.items);
        items.push({
          kind: "markup",
          markup: "<mrow>" + serializeTextNodes(merged, textStateVariant(state) !== "") + "</mrow>",
        });
      } else {
        const derived = applyTextFontState(state, name);
        const arg = this.readTextArgumentItems(depth + 1, derived, true);
        this.appendTextGroupItems(items, arg.items, textStateVariant(derived) !== "");
      }
      return { stop: false };
    }
    const accentGlyph = textAccentGlyphs[name];
    if (accentGlyph !== undefined) {
      const arg = this.readTextAccentItems(depth, state, name);
      const base = renderTextExpression(mergeTextItems(arg.items), textStateVariant(state) !== "");
      items.push({
        kind: "markup",
        markup: '<mover accent="true">' + base + "<mo>" + accentGlyph + "</mo></mover>",
      });
      return { stop: false };
    }
    if (name === "kern" || name === "mkern" || name === "hskip" || name === "mskip") {
      const braced = this.skipSpace() === Code.OpenBrace;
      const length = this.readLength(true, true);
      if (!braced) this.skipSpace();
      items.push({ kind: "markup", markup: spaceMarkup(this.lengthEm(length, MathStyle.Text)) });
      return { stop: false };
    }
    switch (name) {
      case "ldots": {
        while (isSpace(this.source.charCodeAt(this.position))) this.position++;
        items.push({ kind: "markup", markup: "<mo>…</mo>" });
        return { stop: false };
      }
      case ",":
      case "thinspace":
      case ":":
      case "medspace":
      case ">":
      case ";":
      case "thickspace":
      case "!":
      case "negthinspace":
      case "quad":
      case "qquad":
      case "enspace": {
        if (isControlWordLetter(name.charCodeAt(0))) {
          while (isSpace(this.source.charCodeAt(this.position))) this.position++;
        }
        const width = name === "," || name === "thinspace" ? 3 / 18 :
          name === ":" || name === "medspace" || name === ">" ? 4 / 18 :
          name === ";" || name === "thickspace" ? 5 / 18 :
          name === "!" || name === "negthinspace" ? -3 / 18 :
          name === "quad" ? 1 : name === "qquad" ? 2 : 0.5;
        items.push({ kind: "markup", markup: spaceMarkup(width) });
        return { stop: false };
      }
      case "textcolor": {
        const color = this.readColor();
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        items.push({
          kind: "markup",
          markup: '<mstyle mathcolor="' + color + '">' +
            serializeTextNodes(mergeTextItems(arg.items), literal) + "</mstyle>",
        });
        return { stop: false };
      }
      case "color": {
        const color = this.readColor();
        const rest = this.readTextItems(depth + 1, state);
        items.push({
          kind: "markup",
          markup: '<mstyle mathcolor="' + color + '">' +
            serializeTextNodes(mergeTextItems(rest.items), literal) + "</mstyle>",
        });
        return { stop: true };
      }
      case "colorbox": {
        const color = this.readColor();
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" mathbackground="' +
            color + '"><mstyle' + fractionAttributes[MathStyle.Text] + ">" + inner +
            "</mstyle></mpadded>",
        });
        return { stop: false };
      }
      case "fcolorbox": {
        const border = this.readColor();
        const background = this.readColor();
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" style="border: 0.04em solid ' +
            border + '" mathbackground="' + background + '"><mstyle' + fractionAttributes[MathStyle.Text] +
            ">" + inner + "</mstyle></mpadded>",
        });
        return { stop: false };
      }
      case "fbox": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<menclose notation="box"><mstyle' + fractionAttributes[MathStyle.Text] + ">" +
            inner + "</mstyle></menclose>",
        });
        return { stop: false };
      }
      case "raisebox": {
        const { size, arg } = this.readRaiseBoxArguments(depth, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<mpadded voffset="' + size.number + size.unit + '"><mstyle' +
            fractionAttributes[MathStyle.Text] + ">" + inner + "</mstyle></mpadded>",
        });
        return { stop: false };
      }
      case "reflectbox": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: "<mstyle" + fractionAttributes[MathStyle.Text] + ">" + inner + "</mstyle>",
        });
        return { stop: false };
      }
      case "sout": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({ kind: "markup", markup: '<menclose notation="horizontalstrike">' + inner + "</menclose>" });
        return { stop: false };
      }
      case "textcircled": {
        const arg = this.readTextAccentItems(depth, state, name);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({ kind: "markup", markup: '<mover accent="true">' + inner + "<mo>◯</mo></mover>" });
        return { stop: false };
      }
      case "rule":
        items.push({ kind: "markup", markup: this.readRuleMarkup(MathStyle.Text, true) });
        return { stop: false };
      case "boxed": {
        let body: string;
        if (this.skipSpace() === Code.OpenBrace) {
          const open = this.position;
          const close = this.findGroupEnd(open);
          if (close < 0) throw new Failure("Expected }", this.source.length);
          this.position = close + 1;
          body = this.parseRange(open + 1, close, depth + 1, MathStyle.Display);
        } else {
          const start = this.position;
          const code = this.source.charCodeAt(start);
          if (start >= this.source.length || code === Code.CloseBrace) {
            throw new Failure("Expected a math argument", start);
          }
          if (code === Code.Backslash) {
            this.position++;
            this.readControlName();
            if (isControlWordLetter(this.source.charCodeAt(start + 1))) {
              while (this.position < this.source.length &&
                isSpace(this.source.charCodeAt(this.position))) {
                this.position++;
              }
            }
          } else {
            const point = this.source.codePointAt(start)!;
            this.position = start + (point > 0xffff ? 2 : 1);
            while (this.position < this.source.length &&
              isCombiningAccent(this.source.charCodeAt(this.position))) {
              this.position++;
            }
          }
          body = this.parseRange(start, this.position, depth + 1, MathStyle.Display);
        }
        items.push({
          kind: "markup",
          markup: '<menclose notation="box"><mstyle' + fractionAttributes[MathStyle.Text] +
            "><mstyle" + fractionAttributes[MathStyle.Display] + ">" + body +
            "</mstyle></mstyle></menclose>",
        });
        return { stop: false };
      }
      case "phantom":
      case "vphantom":
      case "hphantom": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const body = serializeTextNodes(mergeTextItems(arg.items), literal);
        const phantom = "<mphantom>" + body + "</mphantom>";
        const markup = name === "phantom" ? phantom :
          name === "vphantom" ? '<mpadded width="0px">' + phantom + "</mpadded>" :
            '<mpadded height="0px" depth="0px">' + phantom + "</mpadded>";
        items.push({ kind: "markup", markup });
        return { stop: false };
      }
      case "smash": {
        const dimensions = this.readSmashDimensions(true);
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const body = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({ kind: "markup", markup: "<mpadded" + dimensions + ">" + body + "</mpadded>" });
        return { stop: false };
      }
      case "mathllap":
      case "mathrlap":
      case "mathclap": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const body = renderTextExpression(mergeTextItems(arg.items), literal);
        const offset = name === "mathllap" ? ' lspace="-1width"' :
          name === "mathclap" ? ' lspace="-0.5width"' : "";
        items.push({ kind: "markup", markup: '<mpadded' + offset + ' width="0px">' + body + "</mpadded>" });
        return { stop: false };
      }
      case "pmb": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const body = serializeTextNodes(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<mstyle style="text-shadow: 0.02em 0.01em 0.04px">' + body + "</mstyle>",
        });
        return { stop: false };
      }
      case "underline": {
        const arg = this.readTextArgumentItems(depth + 1, state, true);
        const inner = renderTextExpression(mergeTextItems(arg.items), literal);
        items.push({
          kind: "markup",
          markup: '<munder accentunder="true">' + inner + '<mo stretchy="true">‾</mo></munder>',
        });
        return { stop: false };
      }
      case "enskip":
      case "negmedspace":
      case "negthickspace":
      case "vdots": {
        while (isSpace(this.source.charCodeAt(this.position))) this.position++;
        const markup = name === "enskip" ? '<mspace width="0.5em"></mspace>' :
          name === "negmedspace" ? spaceMarkup(-4 / 18) :
          name === "negthickspace" ? spaceMarkup(-0.277) : textVdotsMarkup;
        items.push({ kind: "markup", markup });
        return { stop: false };
      }
      default:
        return undefined;
    }
  }

  private readTextMathDollar(depth: number, items: TextItem[]): void {
    const { source } = this;
    const start = this.position;
    let position = start;
    let close = -1;
    while (position < source.length) {
      const code = source.charCodeAt(position);
      if (code === Code.Percent) {
        while (position < source.length) {
          const c = source.charCodeAt(position);
          if (c === Code.LineFeed) break;
          position++;
        }
        continue;
      }
      if (code === Code.Backslash) {
        position++;
        const next = source.charCodeAt(position);
        if (isControlWordLetter(next)) {
          while (isControlWordLetter(source.charCodeAt(position))) position++;
        } else {
          const low = source.charCodeAt(position + 1);
          position += next >= 0xd800 && next <= 0xdbff && low >= 0xdc00 && low <= 0xdfff ? 2 : 1;
        }
        continue;
      }
      if (code === 36) {
        close = position;
        break;
      }
      position++;
    }
    if (close < 0) throw new Failure("Expected $", source.length);
    const body = this.parseRange(start, close, depth + 1, MathStyle.Text);
    this.position = close + 1;
    items.push({
      kind: "markup",
      markup: "<mstyle" + fractionAttributes[MathStyle.Text] + ">" + body + "</mstyle>",
    });
  }

  private readTextMathParen(depth: number, items: TextItem[]): void {
    const { source } = this;
    const start = this.position;
    let position = start;
    let braceDepth = 0;
    let close = -1;
    while (position < source.length) {
      const code = source.charCodeAt(position);
      if (code === Code.Percent) {
        while (position < source.length) {
          const c = source.charCodeAt(position);
          if (c === Code.LineFeed) break;
          position++;
        }
        continue;
      }
      if (code === Code.Backslash) {
        if (braceDepth === 0 && source.charCodeAt(position + 1) === 41) {
          close = position;
          break;
        }
        position++;
        const next = source.charCodeAt(position);
        if (isControlWordLetter(next)) {
          while (isControlWordLetter(source.charCodeAt(position))) position++;
        } else {
          const low = source.charCodeAt(position + 1);
          position += next >= 0xd800 && next <= 0xdbff && low >= 0xdc00 && low <= 0xdfff ? 2 : 1;
        }
        continue;
      }
      if (code === Code.OpenBrace) braceDepth++;
      else if (code === Code.CloseBrace && braceDepth > 0) braceDepth--;
      position++;
    }
    if (close < 0) throw new Failure("Expected \\)", source.length);
    const body = this.parseRange(start, close, depth + 1, MathStyle.Text);
    this.position = close + 2;
    items.push({
      kind: "markup",
      markup: "<mstyle" + fractionAttributes[MathStyle.Text] + ">" + body + "</mstyle>",
    });
  }

  private readAttCharCode(): number {
    const { source } = this;
    const first = this.skipSpace();
    if (first !== Code.OpenBrace) {
      if (first === End.Source || first === Code.CloseBrace || first === Code.Ampersand ||
        isScript(first)) {
        throw new Failure("Expected a braced number for \\@char", this.position);
      }
      if (first === Code.Backslash) {
        this.position++;
        this.readControlName();
        throw new Failure("\\@char has non-numeric argument", this.position);
      }
      const start = this.position;
      const point = source.codePointAt(start)!;
      const character = String.fromCodePoint(point);
      this.position = start + character.length;
      if (this.position < source.length &&
        isCombiningAccent(source.charCodeAt(this.position))) {
        this.position++;
        while (this.position < source.length &&
          isCombiningAccent(source.charCodeAt(this.position))) {
          this.position++;
        }
        throw new Failure("\\@char has non-numeric argument", this.position);
      }
      if (character.length === 1 && isDigit(first)) return first - 48;
      throw new Failure("\\@char has non-numeric argument", this.position);
    }
    this.position++;
    const length = source.length;
    let number = "";
    while (this.position < length) {
      const code = source.charCodeAt(this.position);
      if (code === Code.CloseBrace) {
        this.position++;
        if (number === "") throw new Failure("\\@char has non-numeric argument", this.position);
        const value = Number(number);
        if (value > 0x10ffff) {
          throw new Failure("\\@char with invalid code point " + number, this.position);
        }
        return value;
      }
      if (code === Code.Percent) {
        this.position++;
        this.skipComment();
        continue;
      }
      if (isSpace(code)) {
        this.position++;
        continue;
      }
      if (!isDigit(code)) throw new Failure("\\@char has non-numeric argument", this.position);
      number += source[this.position++]!;
    }
    throw new Failure("Expected }", this.position);
  }

  private isTrusted(context: TrustContext): boolean {
    if (context.url !== undefined && context.url && context.protocol === undefined) {
      const protocol = protocolFromUrl(context.url);
      if (protocol === null) return false;
      context.protocol = protocol;
    }
    const trust = typeof this.trust === "function" ? this.trust(context) : this.trust;
    return Boolean(trust);
  }

  private unsupportedCommand(command: string): string {
    return '<mstyle mathcolor="#cc0000"><mtext>' + escapeMarkup(command) + "</mtext></mstyle>";
  }

  private urlMarkup(href: string): string {
    if (!href) return '<mrow href=""></mrow>';
    let body = "";
    for (const character of href) {
      const code = character.codePointAt(0)!;
      if (code === 32 || code === 9 || code === 10 || code === 13) body += "\u00a0";
      else if (character === "'") body += "’";
      else if (character === "`") body += "‘";
      else body += escapeMarkup(character);
    }
    return '<mtext mathvariant="monospace" href="' + escapeMarkup(href) + '">' + body + "</mtext>";
  }

  private htmlTrustContext(name: string, value: string, position: number): TrustContext {
    if (name === "htmlClass") return { command: "\\htmlClass", class: value };
    if (name === "htmlId") return { command: "\\htmlId", id: value };
    if (name === "htmlStyle") return { command: "\\htmlStyle", style: value };
    const attributes: Record<string, string> = {};
    const data: string[] = [];
    let current = "";
    for (let i = 0; i < value.length; i++) {
      if (value.startsWith("{,}", i)) {
        current += ",";
        i += 2;
      } else if (value[i] === ",") {
        data.push(current);
        current = "";
      } else {
        current += value[i]!;
      }
    }
    data.push(current);
    for (const item of data) {
      const equals = item.indexOf("=");
      if (equals < 0) {
        throw new Failure("\\htmlData key/value '" + item + "' missing equals sign", position);
      }
      attributes["data-" + item.slice(0, equals).trim()] = item.slice(equals + 1);
    }
    return { command: "\\htmlData", attributes };
  }

  private readTextTrustCommand(
    name: string, start: number, depth: number, state: TextState, items: TextItem[],
  ): boolean {
    if (name === "href") {
      const href = this.readUrlArgument(true);
      const body = this.readTextArgumentItems(depth + 1, state, true);
      if (!this.isTrusted({ command: "\\href", url: href })) {
        items.push({ kind: "markup", markup: this.unsupportedCommand("\\href") });
      } else if (textStateVariant(state) !== "") {
        this.appendTextGroupItems(items, body.items, true);
      } else {
        const merged = mergeTextItems(body.items);
        if (merged.length === 0) items.push({ kind: "markup", markup: EMPTY_ROW });
        else for (const item of merged) items.push(item);
      }
      return true;
    }
    if (name === "url") {
      const href = this.readUrlArgument(true);
      items.push({
        kind: "markup",
        markup: this.isTrusted({ command: "\\url", url: href })
          ? this.urlMarkup(href) : this.unsupportedCommand("\\url"),
      });
      return true;
    }
    if (name !== "htmlClass" && name !== "htmlId" && name !== "htmlStyle" && name !== "htmlData") {
      return false;
    }
    const value = this.readRawArgument();
    const body = this.readTextArgumentItems(depth + 1, state, true);
    if (!this.isTrusted(this.htmlTrustContext(name, value, start))) {
      items.push({ kind: "markup", markup: this.unsupportedCommand("\\" + name) });
    } else if (textStateVariant(state) !== "") {
      this.appendTextGroupItems(items, body.items, true);
    } else {
      const merged = mergeTextItems(body.items);
      if (merged.length === 0) items.push({ kind: "markup", markup: EMPTY_ROW });
      else for (const item of merged) items.push(item);
    }
    return true;
  }

  private rawUrlContainsControl(code: number): boolean {
    if (code === Code.Backslash) return true;
    if (code !== Code.OpenBrace) return false;
    const { source } = this;
    let depth = 0;
    let position = this.position;
    while (position < source.length) {
      const current = source.charCodeAt(position);
      if (current === Code.Backslash) return true;
      if (current === Code.OpenBrace) depth++;
      else if (current === Code.CloseBrace) {
        depth--;
        if (depth === 0) return false;
      }
      position++;
    }
    return false;
  }

  private readUrlArgument(textContext = false): string {
    const { source } = this;
    const comments = textContext || this.scannedArgumentDepth > 0;
    let code = comments ? this.skipSpace() : this.skipUrlSpace();
    if (!this.preExpanded && this.rawUrlContainsControl(code)) throw NEEDS_EXPANSION;
    if (code !== Code.OpenBrace) {
      if (code === End.Source || code === Code.CloseBrace) {
        throw new Failure("Expected a URL", this.position);
      }
      const start = this.position;
      if (code === Code.Backslash) {
        const controlWord = isControlWordLetter(source.charCodeAt(start + 1));
        this.position++;
        this.readControlName();
        const control = source.slice(start, this.position);
        // Control words consume their trailing whitespace; preserved spaces after
        // a comment newline use TEXT_SPACE_MARKER and stay visible in text.
        if (controlWord) {
          while (source.charCodeAt(this.position) === Code.Space) this.position++;
        }
        if (sizeSpacingMacros.has(control)) {
          const expanded = this.expandSizeText(control, start, textContext);
          return textContext ? expanded.replaceAll(TEXT_SPACE_MARKER, " ") : expanded;
        }
        return control;
      }
      const point = this.source.codePointAt(start)!;
      this.position = start + (point > 0xffff ? 2 : 1);
      return this.source.slice(start, this.position);
    }
    this.position++;
    const length = source.length;
    let value = "";
    let depth = 0;
    while (this.position < length) {
      code = source.charCodeAt(this.position);
      if (code === Code.Backslash) {
        const next = this.position + 1 < length ? String.fromCodePoint(source.codePointAt(this.position + 1)!) : "";
        if (next !== "" && "#$%&~_^{}".includes(next)) {
          value += next;
          this.position += 1 + next.length;
          continue;
        }
        value += "\\";
        this.position++;
        continue;
      }
      if (comments && code === Code.Percent) {
        this.skipComment();
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
        continue;
      }
      if (code === TEXT_SPACE_MARKER_CODE) {
        value += " ";
        this.position++;
      } else if (code === Code.OpenBrace) {
        depth++;
        value += "{";
        this.position++;
      } else if (code === Code.CloseBrace) {
        if (depth === 0) {
          this.position++;
          return value;
        }
        depth--;
        value += "}";
        this.position++;
      } else if (isSpace(code)) {
        do {
          this.position++;
        } while (this.position < length && isSpace(source.charCodeAt(this.position)));
        value += " ";
      } else {
        const point = source.codePointAt(this.position)!;
        const step = point > 0xffff ? 2 : 1;
        value += source.slice(this.position, this.position + step);
        this.position += step;
      }
    }
    throw new Failure("Expected } after a URL", this.position);
  }

  private expandRawSlice(slice: string): string {
    return this.preExpanded ? slice : new MacroExpander(slice, true).resolveRawArgument();
  }

  private rawSliceHasBoundaryControl(slice: string): boolean {
    if (this.preExpanded) return false;
    for (const token of rawMacroTokens(slice)) {
      if (token.text === "\\show" || token.text === "\\expandafter" || token.text === "\\noexpand") {
        return true;
      }
    }
    return false;
  }

  private readRawArgument(): string {
    const code = this.skipSpace();
    if (code !== Code.OpenBrace) {
      if (code === End.Source || code === Code.CloseBrace) {
        throw new Failure("Expected a braced group", this.position);
      }
      const start = this.position;
      const first = rawMacroTokens(this.source.slice(start), start, 1)[0];
      if (first === undefined) throw new Failure("Expected a braced group", start);
      const end = first.end!;
      if (this.rawSliceHasBoundaryControl(this.source.slice(start, end))) throw NEEDS_EXPANSION;
      this.position = end;
      return this.expandRawSlice(this.source.slice(start, end));
    }
    this.position++;
    const contentStart = this.position;
    const { source } = this;
    const scanned = rawMacroTokens(source.slice(contentStart), contentStart);
    let depth = 0;
    let closeStart = -1;
    for (const token of scanned) {
      if (token.text === "{") {
        depth++;
      } else if (token.text === "}") {
        if (depth === 0) {
          closeStart = token.position;
          break;
        }
        depth--;
      }
    }
    if (closeStart < 0) throw new Failure("Expected }", source.length);
    if (this.rawSliceHasBoundaryControl(source.slice(contentStart, closeStart))) throw NEEDS_EXPANSION;
    this.position = closeStart + 1;
    return this.expandRawSlice(source.slice(contentStart, closeStart));
  }

  private readRawBracketArgument(): string {
    const contentStart = this.position + 1;
    const { source } = this;
    const scanned = rawMacroTokens(source.slice(contentStart), contentStart);
    let depth = 0;
    let closeStart = -1;
    for (const token of scanned) {
      if (token.text === "{") {
        depth++;
      } else if (token.text === "}") {
        if (depth > 0) depth--;
      } else if (token.text === "]" && depth === 0) {
        closeStart = token.position;
        break;
      }
    }
    if (closeStart < 0) {
      throw new Failure("Expected ] after \\includegraphics options", source.length);
    }
    if (this.rawSliceHasBoundaryControl(source.slice(contentStart, closeStart))) throw NEEDS_EXPANSION;
    this.position = closeStart + 1;
    return this.expandRawSlice(source.slice(contentStart, closeStart));
  }

  private parseGraphicSize(value: string): MathLength {
    if (/^[-+]? *(\d+(\.\d*)?|\.\d+)$/.test(value)) {
      return { number: +value, unit: "bp" };
    }
    const match = /([-+]?) *(\d+(?:\.\d*)?|\.\d+) *([a-z]{2})/.exec(value);
    if (!match) {
      throw new Failure("Invalid size: '" + value + "' in \\includegraphics", this.position);
    }
    const unit = match[3]!;
    if (GRAPHIC_PT_PER_UNIT[unit] === undefined && unit !== "mu" && unit !== "em" && unit !== "ex") {
      throw new Failure("Invalid unit: '" + unit + "' in \\includegraphics.", this.position);
    }
    return { number: +((match[1] ?? "") + match[2]!), unit };
  }

  private readText(depth: number, mode: "text" | "operator"): string {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new Failure("Expected a text group", this.position);
    }
    this.checkDepth(depth);
    this.position++;
    const { source } = this;
    const controls = mode === "text" ? textControls : operatorControls;
    let groupDepth = depth;
    let body = "";
    while (this.position < source.length) {
      const start = this.position++;
      const code = source.charCodeAt(start);
      if (code === TEXT_SPACE_MARKER_CODE) {
        if (mode === "text") body += "&#160;";
      } else if (isLetter(code)) {
        while (isLetter(source.charCodeAt(this.position))) this.position++;
        body += source.slice(start, this.position);
      } else if (code === Code.CloseBrace) {
        if (groupDepth === depth) return body;
        groupDepth--;
      } else if (code === Code.OpenBrace) {
        this.checkDepth(++groupDepth);
      } else if (isSpace(code)) {
        while (isSpace(source.charCodeAt(this.position))) this.position++;
        if (mode === "text") body += "&#160;";
      } else if (code === Code.Percent) {
        this.skipComment();
        while (isSpace(source.charCodeAt(this.position))) this.position++;
      } else if (code === Code.Backslash) {
        const name = this.readControlName();
        if (mode === "operator" && !isMathTextControl(name)) {
          throw new Failure("Unsupported text command \\" + shortName(name), start);
        }
        const value = controls[name];
        if (value === undefined) {
          throw new Failure("Unsupported text command \\" + shortName(name), start);
        }
        body += value;
        if (isControlWordLetter(name.charCodeAt(0))) {
          while (isSpace(source.charCodeAt(this.position))) this.position++;
        }
      } else if (code === 126) {
        body += "&#160;";
      } else if (code === 36 || code === 38 || code === 35 || code === 94 || code === 95) {
        throw new Failure("Unexpected character " + JSON.stringify(source[start]), start);
      } else {
        const point = source.codePointAt(start)!;
        if (point < 32 || (point >= 0xd800 && point <= 0xdfff)) {
          throw new Failure("Invalid text character", start);
        }
        if (isExcludedUnicodeCharacter(point) || isCombiningAccent(point)) {
          throw new Failure("Unexpected character " + JSON.stringify(String.fromCodePoint(point)), start);
        }
        if (point > 0xffff) this.position++;
        body += point === 60 ? "&lt;" : point === 62 ? "&gt;" : source.slice(start, this.position);
      }
    }
    throw new Failure("Expected }", this.position);
  }
}

function isBinRelMarkup(body: string): boolean {
  let current = body;
  for (;;) {
    if (binRelMarkups.has(current)) return true;
    if (current.startsWith("<mrow>") && current.endsWith("</mrow>")) {
      const inner = current.slice(6, -7);
      if (!inner) return false;
      current = inner;
      continue;
    }
    return false;
  }
}

function startsWithNonCharacterFunction(rawSource: string): boolean {
  const length = rawSource.length;
  let index = 0;
  while (index < length) {
    const code = rawSource.charCodeAt(index);
    if (code === 32 || code === 9 || code === 10 || code === 13) {
      index++;
      continue;
    }
    if (code === Code.Percent) {
      index++;
      while (index < length) {
        const next = rawSource.charCodeAt(index);
        if (next === Code.LineFeed) break;
        index++;
      }
      continue;
    }
    break;
  }
  if (index >= length || rawSource.charCodeAt(index) !== Code.Backslash) return false;
  let end = index + 1;
  if (end >= length) return false;
  const next = rawSource.charCodeAt(end);
  if (isControlWordLetter(next)) {
    end++;
    while (end < length && isControlWordLetter(rawSource.charCodeAt(end))) end++;
  } else {
    const point = rawSource.codePointAt(end)!;
    end += point > 0xffff ? 2 : 1;
  }
  const kind = commandKind(rawSource.slice(index + 1, end));
  return kind === CommandKind.BinRel || kind === CommandKind.HtmlMathml ||
    kind === CommandKind.Not || kind === CommandKind.MathOp;
}

function classifyBinRelArgument(rawSource: string, markup: string): "bin" | "rel" | null {
  const length = rawSource.length;
  let index = 0;
  while (index < length) {
    const code = rawSource.charCodeAt(index);
    if (code === 32 || code === 9 || code === 10 || code === 13) {
      index++;
      continue;
    }
    if (code === Code.Percent) {
      index++;
      while (index < length) {
        const next = rawSource.charCodeAt(index);
        if (next === Code.LineFeed) break;
        index++;
      }
      continue;
    }
    break;
  }
  if (index >= length) return null;
  const firstCode = rawSource.charCodeAt(index);
  if (firstCode === Code.OpenBrace) return null;
  if (firstCode === Code.Backslash) {
    let end = index + 1;
    if (end < length) {
      const next = rawSource.charCodeAt(end);
      if (isControlWordLetter(next)) {
        end++;
        while (end < length && isControlWordLetter(rawSource.charCodeAt(end))) end++;
      } else {
        const point = rawSource.codePointAt(end)!;
        end += point > 0xffff ? 2 : 1;
      }
      const name = rawSource.slice(index + 1, end);
      if (commandKind(name) !== undefined || macroBackedAtomCommands.has(name)) return null;
      if (Object.prototype.hasOwnProperty.call(builtinMacroSources, name) ||
        specialMacroNames.has("\\" + name)) return null;
    }
  } else if (firstCode >= 128) {
    const character = String.fromCodePoint(rawSource.codePointAt(index)!);
    if (Object.prototype.hasOwnProperty.call(rawUnicodeAliases, character)) return null;
  }
  if (firstCode === Code.Backslash) {
    let end = index + 1;
    if (end < length) {
      const next = rawSource.charCodeAt(end);
      if (isControlWordLetter(next)) {
        end++;
        while (end < length && isControlWordLetter(rawSource.charCodeAt(end))) end++;
      } else {
        const point = rawSource.codePointAt(end)!;
        end += point > 0xffff ? 2 : 1;
      }
      if (ordOnlyAtomCommands.has(rawSource.slice(index + 1, end))) return null;
    }
  }
  const first = topLevelElements(markup)[0];
  if (first === undefined) return null;
  if (binSymbolMarkups.has(first)) return "bin";
  if (isRelSymbolMarkup(first)) return "rel";
  return null;
}

function unwrapSingleRow(markup: string): string {
  let current = markup;
  while (current.startsWith("<mrow>") && current.endsWith("</mrow>")) {
    const inner = current.slice(6, -7);
    if (topLevelCount(inner) !== 1) break;
    current = inner;
  }
  return current;
}

function unwrapOuterRow(markup: string): string {
  if (!markup.startsWith("<mrow>") || !markup.endsWith("</mrow>")) return markup;
  const spans = topLevelElementSpans(markup);
  if (spans.length !== 1 || spans[0]!.text !== markup) return markup;
  return markup.slice(6, -7);
}

function setMarkupAttribute(attributes: string, name: string, value: string): string {
  const attribute = " " + name + '="' + value + '"';
  const match = new RegExp(" " + name + '="[^"]*"');
  return match.test(attributes) ? attributes.replace(match, attribute) : attributes + attribute;
}

const mathClassMarkups = new Map<string, string>();

function mathClassMarkup(name: string, body: string, forceNonCharacter: boolean, preExpanded: boolean): string {
  if (body.length > 64) return buildMathClass(name, body, forceNonCharacter, preExpanded);
  const key = name + (forceNonCharacter ? "!" : ":") + (preExpanded ? "!" : ":") + body;
  let markup = mathClassMarkups.get(key);
  if (markup === undefined) {
    markup = buildMathClass(name, body, forceNonCharacter, preExpanded);
    if (mathClassMarkups.size < 256) mathClassMarkups.set(key, markup);
  }
  return markup;
}

function buildMathClass(
  name: string, body: string, forceNonCharacter: boolean, preExpanded: boolean,
): string {
  const className = name.slice(4);
  if (className === "inner") return "<mpadded>" + body + "</mpadded>";
  const elements = topLevelElements(unwrapSingleRow(body));
  let character: RegExpExecArray | undefined;
  if (!forceNonCharacter && elements.length === 1) {
    const match = /^<(mi|mn|mo)([^>]*)>([^<]*)<\/\1>$/.exec(elements[0]!);
    if (match && !/largeop="true"/.test(match[2]!) && !match[2]!.includes("bold-italic")) {
      character = match;
    }
  }
  if (character) {
    let tag = className === "ord" ? "mi" : "mo";
    let attributes = character[2]!;
    if (preExpanded && character[3] === ",") {
      attributes = setMarkupAttribute(attributes, "separator", "true");
    }
    if (className === "bin") {
      attributes = setMarkupAttribute(attributes, "lspace", "0.22em");
      attributes = setMarkupAttribute(attributes, "rspace", "0.22em");
    } else if (className === "punct") {
      attributes = setMarkupAttribute(attributes, "lspace", "0em");
      attributes = setMarkupAttribute(attributes, "rspace", "0.17em");
    } else if (className === "open" || className === "close") {
      attributes = setMarkupAttribute(attributes, "lspace", "0em");
      attributes = setMarkupAttribute(attributes, "rspace", "0em");
    }
    return "<" + tag + attributes + ">" + character[3] + "</" + tag + ">";
  }
  if (className === "ord") return "<mi>" + body + "</mi>";
  let attributes = "";
  if (className === "bin") attributes = ' lspace="0.22em" rspace="0.22em"';
  else if (className === "punct") attributes = ' lspace="0em" rspace="0.17em"';
  else if (className === "open" || className === "close") attributes = ' lspace="0em" rspace="0em"';
  return "<mo" + attributes + ">" + body + "</mo>";
}

type MarkupElement = { text: string; start: number };

function topLevelElementSpans(markup: string): MarkupElement[] {
  const elements: MarkupElement[] = [];
  let depth = 0;
  let start = 0;
  let i = 0;
  while (i < markup.length) {
    const open = markup.indexOf("<", i);
    if (open < 0) break;
    const close = markup.indexOf(">", open);
    if (close < 0) break;
    if (markup.charCodeAt(open + 1) === 47) {
      depth--;
      if (depth === 0) elements.push({ text: markup.slice(start, close + 1), start });
    } else {
      if (depth === 0) start = open;
      depth++;
    }
    i = close + 1;
  }
  return elements;
}

function topLevelElements(markup: string): string[] {
  return topLevelElementSpans(markup).map((element) => element.text);
}

type NumberElement = { digits: string; opening: string };
type NumberPunctuation = { text: "." | "," };

function numberElement(element: string, allowDots = false): NumberElement | undefined {
  let current = element;
  for (;;) {
    const number = allowDots
      ? /^<mn([^>]*)>([0-9.,\u0338]+)<\/mn>$/.exec(current)
      : /^<mn([^>]*)>([0-9]+\.?|[0-9]+\.[0-9]+\.)<\/mn>$/.exec(current);
    if (number) return { digits: number[2]!, opening: "<mn" + number[1] + ">" };
    if (!current.startsWith("<mrow>") || !current.endsWith("</mrow>")) return undefined;
    const children = topLevelElements(current.slice(6, -7));
    if (children.length !== 1) return undefined;
    current = children[0]!;
  }
}

function directNumberPunctuationElement(element: string): NumberPunctuation | undefined {
  let current = element;
  for (;;) {
    if (/^<mo(?:\s[^>]*)?>\.<\/mo>$/.test(current)) return { text: "." };
    if (/^<mo(?:\s[^>]*)?>,<\/mo>$/.test(current)) return { text: "," };
    if (!current.startsWith("<mrow>") || !current.endsWith("</mrow>")) return undefined;
    const children = topLevelElements(current.slice(6, -7));
    if (children.length !== 1) return undefined;
    current = children[0]!;
  }
}

function numberPunctuationElement(element: string): NumberPunctuation | undefined {
  let current = element;
  for (;;) {
    if (/^<mi(?:\s[^>]*)?>\.<\/mi>$/.test(current)) return { text: "." };
    const comma = /^<mo(\s[^>]*)>,<\/mo>$/.exec(current);
    if (comma) {
      const attributes = comma[1]!;
      return /\bseparator="true"/.test(attributes) && /\blspace="0em"/.test(attributes) &&
        /\brspace="0em"/.test(attributes) ? { text: "," } : undefined;
    }
    if (!current.startsWith("<mrow>") || !current.endsWith("</mrow>")) return undefined;
    const children = topLevelElements(current.slice(6, -7));
    if (children.length !== 1) return undefined;
    current = children[0]!;
  }
}

function numberMarkup(number: NumberElement): string {
  return number.opening + number.digits + "</mn>";
}

function mergeNumberIntoScript(
  number: NumberElement, element: string, allowDots = false,
): string | undefined {
  const opening = /^<(msup|msub)([^>]*)>/.exec(element);
  if (!opening) return undefined;
  const tag = opening[1]!;
  const closing = "</" + tag + ">";
  if (!element.endsWith(closing)) return undefined;
  const inner = element.slice(opening[0].length, -closing.length);
  const children = topLevelElements(inner);
  if (children.length !== 2) return undefined;
  const base = numberElement(children[0]!, allowDots);
  if (!base) return undefined;
  const merged = numberMarkup({
    digits: number.digits + base.digits,
    opening: base.opening,
  });
  return "<" + tag + opening[2] + ">" + merged + children[1]! + closing;
}

type TextElement = { attributes: string; variant: string | undefined; content: string };

function textElement(element: string): TextElement | undefined {
  const pattern = /^<mtext([^>]*)>([^<]*)<\/mtext>$/;
  let current = element;
  for (;;) {
    const match = pattern.exec(current);
    if (match) {
      const content = match[2]!;
      if (spaceNodeCharacters.has(content)) return undefined;
      const attributes = match[1]!;
      return {
        attributes,
        variant: /\bmathvariant="([^"]*)"/.exec(attributes)?.[1],
        content,
      };
    }
    if (!current.startsWith("<mrow>") || !current.endsWith("</mrow>")) return undefined;
    const inner = current.slice(6, -7);
    const children = topLevelElementSpans(inner);
    if (children.length !== 1 || children[0]!.text !== inner) return undefined;
    current = inner;
  }
}

type NumberMergeState =
  | { kind: "number"; number: NumberElement; index: number; trailingDot?: boolean }
  | { kind: "punctuation"; text: "." | ","; index: number };

function mergeAdjacentNodes(
  body: string, blocked?: ReadonlySet<number>, mergePunctuation = false,
  isolated?: ReadonlySet<number>, leadingDotNumbers?: ReadonlySet<number>,
): string {
  if (body.length < 2) return body;
  const spans = topLevelElementSpans(body);
  if (spans.length < 2 || spans.map((element) => element.text).join("") !== body) return body;
  const merged: string[] = [];
  let previous: NumberMergeState | undefined;
  let previousText: { index: number; attributes: string; variant: string | undefined; content: string } | undefined;
  for (const span of spans) {
    const element = span.text;
    if (element === "<mtext></mtext>") {
      merged.push(EMPTY_ROW);
      previous = undefined;
      previousText = undefined;
      continue;
    }
    const text = textElement(element);
    if (text) {
      if (previousText && !blocked?.has(span.start) && previousText.variant === text.variant) {
        previousText.content += text.content;
        merged[previousText.index] = "<mtext" + previousText.attributes + ">" + previousText.content + "</mtext>";
      } else {
        merged.push(element);
        previousText = {
          index: merged.length - 1,
          attributes: text.attributes,
          variant: text.variant,
          content: text.content,
        };
      }
      previous = undefined;
      continue;
    }
    previousText = undefined;
    if (merged.length && !blocked?.has(span.start)) {
      const previousElement = merged[merged.length - 1]!;
      if (previousElement === NOT_SLASH || /^<mi[^>]*>\u0338<\/mi>$/.test(previousElement)) {
        const overlaid = /^<mo[^>]*>\u2061<\/mo>$/.test(element) ? undefined : overlayNot(element);
        if (overlaid !== undefined) {
          merged[merged.length - 1] = overlaid;
          previous = undefined;
          continue;
        }
      }
    }
    const trailingDotMerge = !mergePunctuation && previous?.kind === "number" &&
      previous.trailingDot === true;
    const number = numberElement(element, mergePunctuation || trailingDotMerge);
    if (number) {
      const spanBlocked = blocked?.has(span.start) ?? false;
      const spanIsolated = isolated?.has(span.start) ?? false;
      const spanDisabled = spanBlocked || spanIsolated;
      if (!spanDisabled && mergePunctuation && previous?.kind === "punctuation" &&
        !leadingDotNumbers?.has(span.start)) {
        merged.pop();
        const combined: NumberElement = {
          digits: previous.text + number.digits,
          opening: number.opening,
        };
        merged.push(numberMarkup(combined));
        previous = { kind: "number", number: combined, index: merged.length - 1 };
        continue;
      }
      if (!spanDisabled && previous?.kind === "number") {
        const combined: NumberElement = {
          digits: previous.number.digits + number.digits,
          opening: previous.number.opening,
        };
        merged[previous.index] = numberMarkup(combined);
        const trailingDot = previous.trailingDot === true ||
          (!mergePunctuation && number.digits.endsWith("."));
        previous = {
          kind: "number", number: combined, index: previous.index,
          ...(trailingDot ? { trailingDot: true } : {}),
        };
        continue;
      }
      merged.push(element);
      previous = spanBlocked ? undefined : {
        kind: "number", number, index: merged.length - 1,
        ...(!mergePunctuation && number.digits.endsWith(".") ? { trailingDot: true } : {}),
      };
      continue;
    }
    if (!mergePunctuation && previous?.kind === "number" && previous.trailingDot === true &&
      !blocked?.has(span.start)) {
      const punctuation = directNumberPunctuationElement(element);
      if (punctuation) {
        const combined: NumberElement = {
          digits: previous.number.digits + punctuation.text,
          opening: previous.number.opening,
        };
        merged[previous.index] = numberMarkup(combined);
        previous = { kind: "number", number: combined, index: previous.index, trailingDot: true };
        continue;
      }
    }
    if (mergePunctuation) {
      const punctuation = numberPunctuationElement(element);
      if (punctuation) {
        const spanBlocked = blocked?.has(span.start) ?? false;
        if (!spanBlocked && previous?.kind === "number") {
          const combined: NumberElement = {
            digits: previous.number.digits + punctuation.text,
            opening: previous.number.opening,
          };
          merged[previous.index] = numberMarkup(combined);
          previous = { kind: "number", number: combined, index: previous.index };
          continue;
        }
        merged.push(element);
        previous = spanBlocked ? undefined : {
          kind: "punctuation", text: punctuation.text, index: merged.length - 1,
        };
        continue;
      }
    }
    if (previous && !blocked?.has(span.start)) {
      const script = previous.kind === "number"
        ? mergeNumberIntoScript(previous.number, element, mergePunctuation || previous.trailingDot === true)
        : (isolated?.has(span.start) || leadingDotNumbers?.has(span.start)
          ? undefined
          : mergeNumberIntoScript({ digits: previous.text, opening: "" }, element, true));
      if (script !== undefined) {
        merged[previous.index] = script;
        previous = undefined;
        continue;
      }
    }
    merged.push(element);
    previous = undefined;
  }
  return merged.join("");
}

function isOperatorFragment(markup: string): boolean {
  if (!markup.endsWith(FUNCTION_CALL)) return false;
  const first = elementEnd(markup, 0);
  return first > 0 && first === markup.length - FUNCTION_CALL.length;
}

function shortName(name: string): string {
  return name.length > 40 ? name.slice(0, 40) + "…" : name;
}

function isMathTextControl(name: string): boolean {
  const control = "\\" + name;
  return commandAtom(name) !== undefined || commandKind(name) !== undefined ||
    builtinMacro(control) !== undefined || specialMacroNames.has(control) ||
    expansionArity(control) !== undefined || isReservedName(name) ||
    delimiters[control] !== undefined;
}

/** Render a bare TeX math expression to standalone MathML. */
export function renderToString(source: string, options?: RenderOptions): string {
  if (typeof source !== "string") throw new TypeError("Expected a TeX expression string");
  if (source.length > MAX_SOURCE_LENGTH) {
    throw new ParseError("Expression exceeds " + MAX_SOURCE_LENGTH + " UTF-16 code units",
      MAX_SOURCE_LENGTH);
  }
  const display = options?.displayMode === true;
  const trust = options?.trust ?? false;
  const root = display ? DISPLAY_MATH : INLINE_MATH;
  try {
    return root + new Parser(source, undefined, display, trust)
      .parse(display ? MathStyle.Display : MathStyle.Text) + "</math>";
  } catch (error) {
    throw error instanceof Failure ? new ParseError(error.message, error.position) : error;
  }
}

/** Render into an existing HTML element. A parse error leaves the element untouched. */
export function render(source: string, element: HTMLElement, options?: RenderOptions): void {
  element.innerHTML = renderToString(source, options);
}

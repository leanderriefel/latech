export interface RenderOptions {
  displayMode?: boolean;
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

const INLINE_MATH = '<math xmlns="http://www.w3.org/1998/Math/MathML">';
const DISPLAY_MATH = '<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">';
const EMPTY_ROW = "<mrow></mrow>";
const TABLE_ROW_STRUT = '<mspace width="0" height="0.84em" depth="0.36em" aria-hidden="true"></mspace>';
const ZERO_HEIGHT_AND_DEPTH = ' height="0" depth="0"';
const PRIME = '<mo lspace="0" rspace="0">′</mo>';
const MAX_SOURCE_LENGTH = 32_768;
const MAX_DEPTH = 64;

const enum Code {
  Tab = 9,
  LineFeed = 10,
  CarriageReturn = 13,
  Space = 32,
  Percent = 37,
  Ampersand = 38,
  Prime = 39,
  Star = 42,
  Plus = 43,
  Dot = 46,
  OpenBracket = 91,
  Backslash = 92,
  CloseBracket = 93,
  Superscript = 94,
  Subscript = 95,
  OpenBrace = 123,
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
  Cases,
  Aligned,
  AlignedAt,
  Array,
}

type TableEnvironment = readonly [layout: TableLayout, opening?: string, closing?: string];

const tableEnvironments: Record<string, TableEnvironment | undefined> =
  Object.assign(Object.create(null), {
    matrix: [TableLayout.Matrix],
    pmatrix: [TableLayout.Matrix, "(", ")"],
    bmatrix: [TableLayout.Matrix, "[", "]"],
    Bmatrix: [TableLayout.Matrix, "{", "}"],
    vmatrix: [TableLayout.Matrix, "∣", "∣"],
    Vmatrix: [TableLayout.Matrix, "∥", "∥"],
    cases: [TableLayout.Cases, "{"],
    aligned: [TableLayout.Aligned],
    alignedat: [TableLayout.AlignedAt],
    array: [TableLayout.Array],
  });

const arrayCellStarts = {
  l: '<mtd style="text-align:left;padding:0 0.5em">',
  c: '<mtd style="text-align:center;text-align:-webkit-center;padding:0 0.5em">',
  r: '<mtd style="text-align:right;text-align:-webkit-right;padding:0 0.5em">',
};

type LimitPlacement = "side" | "movable" | "fixed";

type Operator = { markup: string } & (
  | { defaultLimits: "fixed" }
  | { defaultLimits: "side" | "movable"; fixedLimitsMarkup: string }
);

type Atom = string | Operator;

const ascii: (string | undefined)[] = new Array(128).fill(undefined);
const upright: string[] = new Array(128).fill("");
const commands: Record<string, Atom | undefined> = Object.create(null);
const unicode: Record<string, Atom | undefined> = Object.create(null);

function isLetter(code: number): boolean {
  return ((code | 32) - 97) >>> 0 < 26;
}

function isDigit(code: number): boolean {
  return code >= 48 && code <= 57;
}

function isSpace(code: number): boolean {
  return code === Code.Space || code === Code.Tab ||
    code === Code.LineFeed || code === Code.CarriageReturn;
}

function isScript(code: number): boolean {
  return code === Code.Superscript || code === Code.Subscript || code === Code.Prime;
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

function row(body: string): string {
  return "<mrow>" + body + "</mrow>";
}

function fence(delimiter: string, form: "prefix" | "postfix"): string {
  if (!delimiter) return "";
  return token("mo", delimiter,
    ' fence="true" stretchy="true" symmetric="true" form="' + form + '" lspace="0" rspace="0"');
}

function tableCell(layout: TableLayout, column: number, body: string, arrayStart?: string): string {
  if (arrayStart !== undefined) {
    const content = column === 0 ? TABLE_ROW_STRUT + row(body) : body;
    return arrayStart + content + "</mtd>";
  }
  if (layout === TableLayout.Aligned || layout === TableLayout.AlignedAt) {
    const spaced = layout === TableLayout.Aligned;
    if (column % 2 !== 0) {
      const start = spaced
        ? '<mtd style="text-align:left;padding-inline:0 0.5em">'
        : '<mtd style="text-align:left;padding:0">';
      return start + (body ? EMPTY_ROW + body : "") + "</mtd>";
    }
    if (spaced) {
      return '<mtd style="text-align:right;text-align:-webkit-right;padding-inline:0.5em 0">' +
        body + "</mtd>";
    }
    const content = column === 0 ? TABLE_ROW_STRUT + row(body) : body;
    return '<mtd style="text-align:right;text-align:-webkit-right;padding:0">' +
      content + "</mtd>";
  }
  const start = layout === TableLayout.Cases ? '<mtd style="text-align:left">' : "<mtd>";
  return start + body + "</mtd>";
}

function stackRow(body: string, spacing = 0): string {
  const padding = spacing ? "padding:0 0 " + spacing + "px;" : "padding:0;";
  return '<mtr><mtd style="' + padding + 'height:0.7em">' + body + "</mtd></mtr>";
}

function escapeText(text: string): string {
  return text.replace(/[&<>]/g, (character) =>
    character === "&" ? "&amp;" : character === "<" ? "&lt;" : "&gt;");
}

for (let code = 48; code <= 122; code++) {
  const character = String.fromCharCode(code);
  if (isLetter(code)) {
    ascii[code] = token("mi", character);
    upright[code] = token("mi", character, ' mathvariant="normal"');
  } else if (isDigit(code)) {
    ascii[code] = token("mn", character);
  }
}

for (const character of "+=<>!,;:") {
  ascii[character.charCodeAt(0)] = token("mo", escapeText(character));
}
ascii[42] = "<mo>∗</mo>";
ascii[45] = "<mo>−</mo>";
ascii[46] = '<mo lspace="0" rspace="0">.</mo>';
for (const character of "()[]|/") {
  ascii[character.charCodeAt(0)] = token(
    "mo", character, ' stretchy="false" lspace="0" rspace="0"',
  );
}

function registerSymbols(
  tag: string,
  symbols: Record<string, string>,
  attributes = "",
): void {
  for (const [command, character] of Object.entries(symbols)) {
    const markup = token(tag, escapeText(character), attributes);
    commands[command] = markup;
    unicode[character] = markup;
  }
}

registerSymbols("mi", {
  alpha: "α", beta: "β", gamma: "γ", delta: "δ", epsilon: "ϵ", varepsilon: "ε",
  zeta: "ζ", eta: "η", theta: "θ", vartheta: "ϑ", iota: "ι", kappa: "κ",
  varkappa: "ϰ", lambda: "λ", mu: "μ", nu: "ν", xi: "ξ", omicron: "ο",
  pi: "π", varpi: "ϖ", rho: "ρ", varrho: "ϱ", sigma: "σ", varsigma: "ς",
  tau: "τ", upsilon: "υ", phi: "ϕ", varphi: "φ", chi: "χ", psi: "ψ", omega: "ω",
  infty: "∞", partial: "∂", nabla: "∇", ell: "ℓ", hbar: "ℏ", imath: "ı", jmath: "ȷ",
  Re: "ℜ", Im: "ℑ", emptyset: "∅", varnothing: "∅", aleph: "ℵ",
});

registerSymbols("mi", {
  Gamma: "Γ", Delta: "Δ", Theta: "Θ", Lambda: "Λ", Xi: "Ξ", Pi: "Π",
  Sigma: "Σ", Upsilon: "Υ", Phi: "Φ", Psi: "Ψ", Omega: "Ω",
}, ' mathvariant="normal"');

registerSymbols("mo", {
  times: "×", cdot: "⋅", div: "÷", pm: "±", mp: "∓", ast: "∗", star: "⋆",
  circ: "∘", bullet: "∙", oplus: "⊕", ominus: "⊖", otimes: "⊗", oslash: "⊘",
  cap: "∩", cup: "∪", setminus: "∖", land: "∧", wedge: "∧", lor: "∨", vee: "∨",
  le: "≤", leq: "≤", ge: "≥", geq: "≥", ne: "≠", neq: "≠", approx: "≈",
  sim: "∼", simeq: "≃", cong: "≅", equiv: "≡", propto: "∝",
  in: "∈", notin: "∉", ni: "∋", subset: "⊂", subseteq: "⊆", supset: "⊃", supseteq: "⊇",
  prec: "≺", preceq: "⪯", succ: "≻", succeq: "⪰", mid: "∣", parallel: "∥", perp: "⊥",
  to: "→", rightarrow: "→", gets: "←", leftarrow: "←", leftrightarrow: "↔",
  Rightarrow: "⇒", Leftarrow: "⇐", Leftrightarrow: "⇔", mapsto: "↦",
  uparrow: "↑", downarrow: "↓", updownarrow: "↕",
  Uparrow: "⇑", Downarrow: "⇓", Updownarrow: "⇕",
  forall: "∀", exists: "∃", nexists: "∄", neg: "¬", lnot: "¬", top: "⊤", bot: "⊥",
  longrightarrow: "⟶", longleftarrow: "⟵", longleftrightarrow: "⟷", longmapsto: "⟼",
  Longrightarrow: "⟹", Longleftarrow: "⟸", Longleftrightarrow: "⟺",
  hookrightarrow: "↪", hookleftarrow: "↩", rightleftharpoons: "⇌", leftrightharpoons: "⇋",
  ll: "≪", gg: "≫", asymp: "≍", doteq: "≐", models: "⊨", vdash: "⊢", dashv: "⊣",
  sqcup: "⊔", sqcap: "⊓", uplus: "⊎", odot: "⊙", circledast: "⊛", diamond: "⋄",
  ldots: "…", cdots: "⋯", ddots: "⋱",
  "%": "%", "#": "#", "&": "&", "$": "$", _: "_", backslash: "\\",
}, ' stretchy="false"');
registerSymbols("mi", { vdots: "⋮" }, ' mathvariant="normal"');
unicode["−"] = ascii[45];

const delimiters: Record<string, string | undefined> = Object.assign(Object.create(null), {
  "(": "(", ")": ")", "[": "[", "]": "]", "/": "/", "|": "∣", ".": "",
  "<": "⟨", ">": "⟩", "⟨": "⟨", "⟩": "⟩", "∣": "∣", "∥": "∥",
  "⌊": "⌊", "⌋": "⌋", "⌈": "⌈", "⌉": "⌉",
  "\\{": "{", "\\}": "}", "\\lbrace": "{", "\\rbrace": "}",
  "\\langle": "⟨", "\\rangle": "⟩", "\\lfloor": "⌊", "\\rfloor": "⌋",
  "\\lceil": "⌈", "\\rceil": "⌉", "\\vert": "∣", "\\lvert": "∣", "\\rvert": "∣",
  "\\|": "∥", "\\Vert": "∥", "\\lVert": "∥", "\\rVert": "∥", "\\backslash": "\\",
  "\\uparrow": "↑", "\\downarrow": "↓", "\\updownarrow": "↕",
  "\\Uparrow": "⇑", "\\Downarrow": "⇓", "\\Updownarrow": "⇕",
});
for (const [command, character] of Object.entries(delimiters)) {
  if (command[0] === "\\" && commands[command.slice(1)] === undefined) {
    const markup = token("mo", character!, ' stretchy="false" lspace="0" rspace="0"');
    commands[command.slice(1)] = markup;
    unicode[character!] ??= markup;
  }
}

function brace(body: string, above: boolean): Operator {
  const displayBody = '<mstyle scriptlevel="0" displaystyle="true">' + body + "</mstyle>";
  const symbol = '<mo stretchy="true">' +
    (above ? "⏞" : "⏟") + "</mo>";
  const markup = above
    ? '<mover accent="true">' + displayBody + symbol + "</mover>"
    : '<munder accentunder="true">' + displayBody + symbol + "</munder>";
  return { markup, defaultLimits: "fixed" };
}

function operator(text: string, movableLimits: boolean, large = false): Operator {
  const attributes = large
    ? ' form="prefix" largeop="true"'
    : ' form="prefix" lspace="0.166667em" rspace="0.166667em"';
  return {
    markup: token("mo", text, attributes + (movableLimits ? ' movablelimits="true"' : "")),
    fixedLimitsMarkup: token("mo", text, attributes + ' movablelimits="false"'),
    defaultLimits: movableLimits ? "movable" : "side",
  };
}

for (const [command, character] of Object.entries({
  sum: "∑", prod: "∏", coprod: "∐", bigcup: "⋃", bigcap: "⋂", bigvee: "⋁",
  bigwedge: "⋀", bigoplus: "⨁", bigotimes: "⨂", bigodot: "⨀",
})) {
  unicode[character] = commands[command] = operator(character, true, true);
}

for (const [command, character] of Object.entries({ int: "∫", iint: "∬", iiint: "∭", oint: "∮" })) {
  unicode[character] = commands[command] = operator(character, false, true);
}

for (const name of [
  "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan",
  "sinh", "cosh", "tanh", "coth", "exp", "log", "ln", "lg", "arg", "deg", "dim",
  "hom", "ker",
]) {
  commands[name] = operator(name, false);
}

for (const name of ["lim", "sup", "inf", "max", "min", "det", "gcd", "Pr"]) {
  commands[name] = operator(name, true);
}
commands.liminf = operator("lim inf", true);
commands.limsup = operator("lim sup", true);

for (const [name, width] of Object.entries({
  ",": "0.166667em", ":": "0.222222em", ";": "0.277778em", "!": "-0.166667em",
  ">": "0.222222em", " ": "0.333333em", quad: "1em", qquad: "2em",
  enspace: "0.5em", thinspace: "0.166667em", medspace: "0.222222em",
  thickspace: "0.277778em", negthinspace: "-0.166667em",
})) {
  commands[name] = width.startsWith("-")
    ? '<mspace style="margin-inline-end:' + width + '"></mspace>'
    : '<mspace width="' + width + '"></mspace>';
}

const accents: Record<string, string | undefined> = Object.assign(Object.create(null), {
  hat: '<mo stretchy="false">^</mo>',
  widehat: '<mo stretchy="true">^</mo>',
  tilde: '<mo stretchy="false">~</mo>',
  widetilde: '<mo stretchy="true">~</mo>',
  bar: '<mo stretchy="false">ˉ</mo>',
  overline: '<mo stretchy="true">‾</mo>',
  vec: '<mo stretchy="false">⃗</mo>',
  dot: '<mo stretchy="false">˙</mo>',
  ddot: '<mo stretchy="false">¨</mo>',
});

const textControls: Record<string, string | undefined> = Object.assign(Object.create(null), {
  "{": "{", "}": "}", "%": "%", "#": "#", "&": "&amp;", "$": "$", _: "_",
  " ": "&#160;", textbackslash: "\\", textasciicircum: "^", textasciitilde: "~",
});

function markup(atom: Atom): string {
  return typeof atom === "string" ? atom : atom.markup;
}

type MacroToken = { text: string; position: number };

type Macro = {
  prefix: MacroToken[];
  delimiters: MacroToken[][];
  firstDefault: MacroToken[] | undefined;
  body: (MacroToken | number)[];
};

const definitionNames = new Set(["def", "newcommand", "renewcommand", "providecommand"]);
const twoArguments = new Set(["frac", "dfrac", "tfrac", "binom", "dbinom", "tbinom"]);
const oneArgument = new Set([
  "phantom", "hphantom", "vphantom", "smash", "sqrt", "substack", "mathrm", "text",
  "operatorname", "overbrace", "underbrace", "underline",
]);
const syntaxNames = new Set([
  ...twoArguments, ...oneArgument,
  "begingroup", "endgroup", "left", "right", "begin", "end", "cr", "crcr",
  "limits", "nolimits", "displaylimits", "mathchoice",
]);
const NEEDS_EXPANSION = Symbol();
const MAX_EXPANSIONS = 4096;

function macroTokens(source: string): MacroToken[] {
  const tokens: MacroToken[] = [];
  let skipSpace = false;
  const pattern = /\\(?:[a-zA-Z]+|\r\n|.)|%[^\r\n]*(?:\r\n?|\n)?[ \t]*|[ \t\r\n]+|./gsu;
  for (const match of source.matchAll(pattern)) {
    let text = match[0];
    if (text === "\\") throw new ParseError("Expected a control sequence", match.index!);
    if (text[0] === "%") continue;
    if (isSpace(text.charCodeAt(0))) {
      if (skipSpace) continue;
      text = " ";
    }
    skipSpace = text[0] === "\\" && isLetter(text.charCodeAt(1));
    tokens.push({ text, position: match.index! });
  }
  return tokens.reverse();
}

class MacroExpander {
  private readonly pending: MacroToken[];
  private readonly scopes: { end: string; names: Map<string, Macro> }[] = [
    { end: "", names: new Map() },
  ];
  private remaining = 8 * MAX_SOURCE_LENGTH;
  private expansions = 0;

  constructor(private readonly source: string) {
    this.pending = macroTokens(source);
  }

  private take(): MacroToken {
    const token = this.pending.pop();
    if (!token) throw new ParseError("Incomplete macro or argument", this.source.length);
    return token;
  }

  private peek(): string | undefined {
    return this.pending.at(-1)?.text;
  }

  private skipSpaces(): void {
    while (this.peek() === " ") this.pending.pop();
  }

  private group(): MacroToken[] {
    const opening = this.take();
    if (opening.text !== "{") throw new ParseError("Expected a group", opening.position);
    return this.delimited([{ text: "}", position: opening.position }], false);
  }

  private argument(): MacroToken[] {
    this.skipSpaces();
    if (this.peek() === "{") return this.group();
    const token = this.take();
    if (token.text === "}") throw new ParseError("Expected a macro argument", token.position);
    return [token];
  }

  private matches(delimiter: MacroToken[]): boolean {
    for (let i = 0; i < delimiter.length; i++) {
      const next = this.pending.at(-1 - i);
      if (!next) return false;
      this.charge(next.text.length, next.position);
      if (next.text !== delimiter[i]!.text) return false;
    }
    this.pending.length -= delimiter.length;
    return true;
  }

  private delimited(delimiter: MacroToken[], stripGroup = true): MacroToken[] {
    const argument: MacroToken[] = [];
    let depth = 0;
    let units = 0;
    while (depth || !this.matches(delimiter)) {
      const token = this.take();
      if (depth === 0) units++;
      if (token.text === "{") {
        if (++depth > MAX_DEPTH) {
          throw new ParseError("Macro argument nesting exceeds " + MAX_DEPTH, token.position);
        }
      } else if (token.text === "}" && --depth < 0) {
        throw new ParseError("Missing macro delimiter", token.position);
      }
      argument.push(token);
    }
    return stripGroup && units === 1 && argument[0]?.text === "{" ? argument.slice(1, -1) : argument;
  }

  private option(): MacroToken[] | undefined {
    this.skipSpaces();
    if (this.peek() !== "[") return undefined;
    const opening = this.take();
    return this.delimited([{ text: "]", position: opening.position }]);
  }

  private lookup(name: string): Macro | undefined {
    for (let i = this.scopes.length - 1; i >= 0; i--) {
      const macro = this.scopes[i]!.names.get(name);
      if (macro) return macro;
    }
    return undefined;
  }

  private define(command: string): void {
    this.skipSpaces();
    const primitive = command === "def";
    if (!primitive && this.peek() === "*") {
      this.take();
      this.skipSpaces();
    }
    const grouped = !primitive && this.peek() === "{";
    if (grouped) this.take();
    const target = this.take();
    if (!/^\\[a-zA-Z]+$/.test(target.text)) {
      throw new ParseError("Expected a control word for \\" + command, target.position);
    }
    if (grouped) {
      const closing = this.take();
      if (closing.text !== "}") throw new ParseError("Expected one macro name", closing.position);
    }
    const name = target.text.slice(1);
    const reserved = definitionNames.has(name) || syntaxNames.has(name);
    const defined = reserved || commands[name] !== undefined || accents[name] !== undefined ||
      this.lookup(name) !== undefined;
    if (command === "newcommand" && defined) {
      throw new ParseError("Already defined " + shortName(target.text), target.position);
    }
    if (command === "renewcommand" && !defined) {
      throw new ParseError("Undefined " + shortName(target.text), target.position);
    }
    if (reserved && command !== "providecommand") {
      throw new ParseError("Cannot redefine " + shortName(target.text), target.position);
    }

    const prefix: MacroToken[] = [];
    const delimiters: MacroToken[][] = [];
    let firstDefault: MacroToken[] | undefined;
    if (primitive) {
      let delimiter = prefix;
      while (this.peek() !== "{") {
        const token = this.take();
        if (token.text === "#") {
          const index = this.take();
          if (delimiters.length === 9 || index.text !== String(delimiters.length + 1)) {
            throw new ParseError("Expected consecutive macro parameters #1 to #9", index.position);
          }
          delimiter = [];
          delimiters.push(delimiter);
        } else {
          if (token.text === "}") throw new ParseError("Expected a macro body", token.position);
          delimiter.push(token);
        }
      }
    } else {
      const count = this.option();
      if (count) {
        if (count.length !== 1 || !isDigit(count[0]!.text.charCodeAt(0))) {
          throw new ParseError("Expected a parameter count from 0 to 9", count[0]?.position ?? target.position);
        }
        for (let i = 0; i < Number(count[0]!.text); i++) delimiters.push([]);
        if (delimiters.length) firstDefault = this.option();
      }
      this.skipSpaces();
    }
    const replacement = this.group();
    const body: Macro["body"] = [];
    for (let i = 0; i < replacement.length; i++) {
      const token = replacement[i]!;
      if (token.text !== "#") {
        body.push(token);
        continue;
      }
      const parameter = replacement[++i];
      if (parameter?.text === "#") {
        body.push(token);
      } else if (parameter && /^[1-9]$/.test(parameter.text) && Number(parameter.text) <= delimiters.length) {
        body.push(Number(parameter.text) - 1);
      } else {
        throw new ParseError("Invalid macro parameter", token.position);
      }
    }
    if (command !== "providecommand" || !defined) {
      this.scopes.at(-1)!.names.set(name, { prefix, delimiters, firstDefault, body });
    }
  }

  private charge(units: number, position: number): void {
    this.remaining -= units;
    if (this.remaining < 0) throw new ParseError("Macro work limit exceeded", position);
  }

  private expand(macro: Macro, call: MacroToken): void {
    if (++this.expansions > MAX_EXPANSIONS) {
      throw new ParseError("Macro expansion exceeds " + MAX_EXPANSIONS + " calls", call.position);
    }
    if (!this.matches(macro.prefix)) {
      throw new ParseError("Expected macro parameter prefix", call.position);
    }
    const args = macro.delimiters.map((delimiter, index) => {
      if (index === 0 && macro.firstDefault) return this.option() ?? macro.firstDefault;
      return delimiter.length ? this.delimited(delimiter) : this.argument();
    });
    for (let i = macro.body.length - 1; i >= 0; i--) {
      const part = macro.body[i]!;
      if (typeof part === "number") {
        this.charge(1, call.position);
        const arg = args[part]!;
        for (let j = arg.length - 1; j >= 0; j--) {
          this.charge(arg[j]!.text.length, call.position);
          this.pending.push(arg[j]!);
        }
      } else {
        this.charge(part.text.length, call.position);
        this.pending.push(part);
      }
    }
  }

  private copyGroup(tokens: MacroToken[], end: "]" | "}"): void {
    tokens.push(this.take());
    let depth = 0;
    for (;;) {
      const token = this.take();
      this.charge(token.text.length, token.position);
      tokens.push(token);
      if (!depth && token.text === end) return;
      if (token.text === "{") depth++;
      if (token.text === "}" && --depth < 0) throw new ParseError("Expected " + end, token.position);
    }
  }

  private protectArguments(name: string, count: 1 | 2): void {
    // LaTeX collects arguments before expansion. An unindexed radical scans a math field instead.
    const tokens: MacroToken[] = [];
    this.skipSpaces();
    if (name === "operatorname" && this.peek() === "*") {
      tokens.push(this.take());
    } else if ((name === "sqrt" || name === "smash") && this.peek() === "[") {
      this.copyGroup(tokens, "]");
    } else if (name === "sqrt") {
      return;
    }
    for (let i = 0; i < count; i++) {
      this.skipSpaces();
      if (this.peek() === "{") {
        if (i + 1 === count) break;
        this.copyGroup(tokens, "}");
        continue;
      }
      const start = this.take();
      if (start.text[0] === "\\" && this.lookup(start.text.slice(1))) {
        tokens.push({ text: "{", position: start.position }, start, { text: "}", position: start.position });
      } else {
        tokens.push(start);
      }
    }
    for (let i = tokens.length - 1; i >= 0; i--) this.pending.push(tokens[i]!);
  }

  resolve(): { text: string; positions: number[] } {
    let text = "";
    const positions: number[] = [];
    let afterWord = false;
    while (this.pending.length) {
      const token = this.take();
      const value = token.text;
      if (value[0] === "\\") {
        const name = value.slice(1);
        if (definitionNames.has(name)) {
          this.define(name);
          continue;
        }
        const macro = this.lookup(name);
        if (macro) {
          this.expand(macro, token);
          continue;
        }
        if (twoArguments.has(name)) this.protectArguments(name, 2);
        else if (oneArgument.has(name) || accents[name] !== undefined) this.protectArguments(name, 1);
      }

      const scope = this.scopes.at(-1)!;
      if (scope.end === "delimiter") {
        if (value === " ") continue;
        this.scopes.pop();
      } else if (value === "{" || value === "\\left" || value === "\\begin" || value === "\\begingroup") {
        if (this.scopes.length > MAX_DEPTH) {
          throw new ParseError("Macro scope nesting exceeds " + MAX_DEPTH, token.position);
        }
        const end = value === "{" ? "}" : value === "\\left" ? "\\right" :
          value === "\\begin" ? "\\end" : "\\endgroup";
        this.scopes.push({ end, names: new Map() });
        if (value === "\\begingroup") continue;
      } else if (value === scope.end) {
        if (value === "\\right") scope.end = "delimiter";
        else this.scopes.pop();
        if (value === "\\endgroup") continue;
      } else if (value === "}" || value === "\\endgroup" || value === "\\right" || value === "\\end") {
        throw new ParseError("Unexpected " + value, token.position);
      } else if (value === "&" || value === "\\\\" || value === "\\cr" || value === "\\crcr") {
        scope.names.clear();
      }

      if (afterWord && isLetter(value.charCodeAt(0))) {
        text += " ";
        positions.push(token.position);
      }
      if (text.length + value.length > MAX_SOURCE_LENGTH) {
        throw new ParseError("Expanded expression exceeds " + MAX_SOURCE_LENGTH + " UTF-16 code units",
          token.position);
      }
      text += value;
      for (let i = 0; i < value.length; i++) positions.push(token.position + i);
      afterWord = value[0] === "\\" && isLetter(value.charCodeAt(1));
    }
    if (this.scopes.length !== 1) {
      throw new ParseError("Expected " + this.scopes.at(-1)!.end, this.source.length);
    }
    positions.push(this.source.length);
    return { text, positions };
  }
}

class Parser {
  private position = 0;

  constructor(private readonly source: string) {}

  parse(style: MathStyle): string {
    try {
      return this.readList(End.Source, 0, false, style);
    } catch (error) {
      if (error !== NEEDS_EXPANSION) throw error;
    }
    const { text, positions } = new MacroExpander(this.source).resolve();
    try {
      return new Parser(text).readList(End.Source, 0, false, style);
    } catch (error) {
      if (error instanceof ParseError) throw new ParseError(error.message, positions[error.position]!);
      throw error;
    }
  }

  private skipComment(): void {
    const { source } = this;
    while (this.position < source.length) {
      const code = source.charCodeAt(this.position);
      if (code === Code.LineFeed || code === Code.CarriageReturn) break;
      this.position++;
    }
  }

  private skipSpace(): number {
    const { source } = this;
    let code = source.charCodeAt(this.position);
    while (isSpace(code) || code === Code.Percent) {
      this.position++;
      if (code === Code.Percent) this.skipComment();
      code = source.charCodeAt(this.position);
    }
    return code;
  }

  private readControlName(): string {
    const { source, position: start } = this;
    let code = source.charCodeAt(start);
    if (Number.isNaN(code)) throw new ParseError("Expected a control sequence", start - 1);
    let end = start + 1;
    if (isLetter(code)) {
      code = source.charCodeAt(end);
      while (isLetter(code)) code = source.charCodeAt(++end);
    } else if (isSpace(code)) {
      this.position = code === Code.CarriageReturn && source.charCodeAt(end) === Code.LineFeed
        ? end + 1
        : end;
      return " ";
    }
    this.position = end;
    return source.slice(start, end);
  }

  private atControl(name: string): boolean {
    return this.source.startsWith(name, this.position + 1) &&
      !isLetter(this.source.charCodeAt(this.position + 1 + name.length));
  }

  private checkDepth(depth: number): void {
    if (depth > MAX_DEPTH) {
      throw new ParseError("Expression nesting exceeds " + MAX_DEPTH, this.position);
    }
  }

  private readList(end: End, depth: number, roman: boolean, style: MathStyle): string {
    this.checkDepth(depth);
    const { source } = this;
    const closing = end === End.Stack ? Code.CloseBrace : end;
    const stopAtControl = end <= End.Cell;
    let body = "";
    let code = this.skipSpace();
    while (this.position < source.length) {
      if (code === closing) {
        if (!stopAtControl) this.position++;
        return body;
      }
      if (stopAtControl && code === Code.Backslash) {
        if (end === End.Fence) {
          if (this.atControl("right")) {
            this.position += 6;
            return body;
          }
        } else if (source.charCodeAt(this.position + 1) === Code.Backslash ||
          this.atControl(end === End.Cell ? "end" : "crcr") || this.atControl("cr")) {
          return body;
        }
      }

      let atom: Atom;
      if (isDigit(code) || (code === Code.Dot && isDigit(source.charCodeAt(this.position + 1)))) {
        atom = this.readNumber(code);
      } else if (isScript(code)) {
        atom = EMPTY_ROW;
      } else {
        atom = this.readAtom(code, depth, roman, style, AtomContext.List);
      }

      code = this.skipSpace();
      if (isScript(code) || (code === Code.Backslash && typeof atom !== "string")) {
        body += this.readScripts(atom, code, depth, roman, style);
        code = source.charCodeAt(this.position);
      } else {
        body += markup(atom);
      }
    }

    if (end === End.Source || end === End.Cell) return body;
    const token = closing === Code.CloseBrace ? "}" : end === End.Index ? "]" : "\\right";
    throw new ParseError("Expected " + token, this.position);
  }

  private readNumber(code: number): string {
    const { source, position: start } = this;
    let end = start + 1;
    while (isDigit(source.charCodeAt(end))) end++;
    if (code !== Code.Dot && source.charCodeAt(end) === Code.Dot &&
      isDigit(source.charCodeAt(end + 1))) {
      end += 2;
      while (isDigit(source.charCodeAt(end))) end++;
    }
    this.position = end;
    return end === start + 1 ? ascii[code]! : "<mn>" + source.slice(start, end) + "</mn>";
  }

  private readAtom(
    code: number, depth: number, roman: boolean, style: MathStyle, context: AtomContext,
  ): Atom {
    const { source, position: start } = this;
    this.position++;
    const asciiMarkup = ascii[code];
    if (asciiMarkup !== undefined) {
      return roman && isLetter(code) ? upright[code]! : asciiMarkup;
    }
    switch (code) {
      case Code.OpenBrace:
        return row(this.readList(End.Group, depth + 1, roman, style));
      case Code.CloseBrace:
        throw new ParseError("Unexpected }", start);
      case Code.Backslash:
        return this.readCommand(this.readControlName(), start, depth, roman, style, context);
    }
    if (code >= 128) {
      const value = unicode[source[start]!];
      if (value !== undefined) return value;
    }
    const character = String.fromCodePoint(source.codePointAt(start)!);
    throw new ParseError("Unexpected character " + JSON.stringify(character), start);
  }

  private readArgument(
    depth: number, roman: boolean, style: MathStyle, context = AtomContext.Argument,
  ): string {
    this.checkDepth(depth);
    const code = this.skipSpace();
    if (Number.isNaN(code) || code === Code.CloseBrace || isScript(code)) {
      throw new ParseError("Expected a math argument", this.position);
    }
    return markup(this.readAtom(code, depth, roman, style, context));
  }

  private readScripts(
    atom: Atom, code: number, depth: number, roman: boolean, style: MathStyle,
  ): string {
    const argumentStyle = scriptStyle(style);
    const op = typeof atom === "string" ? undefined : atom;
    let placement: LimitPlacement = op?.defaultLimits ?? "side";
    let sub: string | undefined;
    let sup: string | undefined;
    for (;;) {
      const position = this.position;
      if (code === Code.Subscript) {
        if (sub !== undefined) throw new ParseError("Double subscript", position);
        this.position++;
        sub = this.readArgument(depth + 1, roman, argumentStyle);
      } else if (code === Code.Superscript) {
        if (sup !== undefined) throw new ParseError("Double superscript", position);
        this.position++;
        sup = this.readArgument(depth + 1, roman, argumentStyle);
      } else if (code === Code.Prime) {
        if (sup !== undefined) throw new ParseError("Double superscript", position);
        let count = 0;
        do {
          count++;
          this.position++;
          code = this.skipSpace();
        } while (code === Code.Prime);
        const primes = PRIME.repeat(count);
        if (code === Code.Superscript) {
          this.position++;
          sup = row(primes + this.readArgument(depth + 1, roman, argumentStyle));
        } else {
          sup = count === 1 ? PRIME : row(primes);
        }
      } else if (op && code === Code.Backslash && this.atControl("limits")) {
        placement = "fixed";
        this.position += 7;
      } else if (op && code === Code.Backslash && this.atControl("nolimits")) {
        placement = "side";
        this.position += 9;
      } else if (op && code === Code.Backslash && this.atControl("displaylimits")) {
        placement = "movable";
        this.position += 14;
      } else {
        break;
      }
      code = this.skipSpace();
    }

    const braceOperator = op?.defaultLimits === "fixed";
    let base = markup(atom);
    if (braceOperator) {
      if (placement === "movable") placement = style === MathStyle.Display ? "fixed" : "side";
    } else if (op) {
      if (placement === "fixed") {
        base = op.fixedLimitsMarkup;
      } else if (placement === "movable" && op.defaultLimits === "side") {
        base = base.replace(' form="prefix"', ' form="prefix" movablelimits="true"');
      }
    }
    if (sub === undefined && sup === undefined) return base;
    if (placement === "side") {
      if (sub === undefined) return "<msup>" + base + sup + "</msup>";
      if (sup === undefined) return "<msub>" + base + sub + "</msub>";
      return "<msubsup>" + base + sub + sup + "</msubsup>";
    }
    if (sub === undefined) {
      return (braceOperator ? '<mover accent="false">' : "<mover>") + base + sup + "</mover>";
    }
    if (sup === undefined) {
      return (braceOperator ? '<munder accentunder="false">' : "<munder>") + base + sub + "</munder>";
    }
    const opening = braceOperator ? '<munderover accent="false" accentunder="false">' : "<munderover>";
    return opening + base + sub + sup + "</munderover>";
  }

  private readCommand(
    name: string, start: number, depth: number, roman: boolean, style: MathStyle, context: AtomContext,
  ): Atom {
    const registered = commands[name];
    if (registered !== undefined) return registered;

    if (context === AtomContext.SimpleArgument) {
      throw new ParseError("Expected a grouped argument for \\" + shortName(name), start);
    }
    switch (name) {
      case "frac":
      case "dfrac":
      case "tfrac":
      case "binom":
      case "dbinom":
      case "tbinom": {
        const baseStyle = name[0] === "d" ? MathStyle.Display : name[0] === "t" ? MathStyle.Text : style;
        const argumentStyle = fractionStyle(baseStyle);
        const numerator = this.readArgument(depth + 1, roman, argumentStyle, AtomContext.SimpleArgument);
        const denominator = this.readArgument(depth + 1, roman, argumentStyle, AtomContext.SimpleArgument);
        if (name.endsWith("binom")) {
          const fraction = '<mfrac linethickness="0">' + numerator + denominator + "</mfrac>";
          const binomial = row(fence("(", "prefix") + fraction + fence(")", "postfix"));
          return name === "binom" ? binomial :
            token("mstyle", binomial, ' scriptlevel="0" displaystyle="' + (name === "dbinom") + '"');
        }
        const attributes = name === "frac" ? "" :
          ' scriptlevel="0" displaystyle="' + (name === "dfrac" ? "true" : "false") + '"';
        return "<mfrac" + attributes + ">" + numerator + denominator + "</mfrac>";
      }
      case "sqrt": {
        if (this.skipSpace() !== Code.OpenBracket) {
          return "<msqrt>" + this.readArgument(depth + 1, roman, style) + "</msqrt>";
        }
        this.position++;
        const index = row(this.readList(End.Index, depth + 1, roman, MathStyle.ScriptScript));
        const radicand = this.readArgument(depth + 1, roman, style);
        return "<mroot>" + radicand + index + "</mroot>";
      }
      case "left": {
        const opening = this.readDelimiter("prefix");
        const body = this.readList(End.Fence, depth + 1, roman, style);
        const closing = this.readDelimiter("postfix");
        return row(opening + body + closing);
      }
      case "right":
        throw new ParseError("Unexpected \\right", start);
      case "begin":
        return this.readTable(start, depth + 1, roman);
      case "limits":
      case "nolimits":
      case "displaylimits":
        throw new ParseError("\\" + name + " requires an operator", start);
      case "phantom":
      case "hphantom":
      case "vphantom":
      case "smash": {
        if (context !== AtomContext.List) {
          throw new ParseError("Expected a grouped argument for \\" + name, start);
        }
        const dimensions = name === "smash" ? this.readSmashDimensions() :
          name === "hphantom" ? ZERO_HEIGHT_AND_DEPTH : name === "vphantom" ? ' width="0"' : "";
        const argument = this.readArgument(depth + 1, roman, style, AtomContext.SimpleArgument);
        // Keep operator spacing inside the box and start its scripts uncramped.
        let box = token("mrow", argument, ' style="display:inline-flex;math-shift:normal"');
        if (name !== "smash") box = token("mphantom", box, ' aria-hidden="true"');
        if (dimensions) box = token("mpadded", box, dimensions);
        return this.appendScriptsOnEmptyBase(box, depth, roman, style);
      }
      case "substack":
        if (context !== AtomContext.List) {
          throw new ParseError("Expected a grouped argument for \\substack", start);
        }
        return this.readSubstack(depth + 1, roman);
      case "mathchoice":
        if (context !== AtomContext.List) {
          throw new ParseError("Expected a grouped argument for \\mathchoice", start);
        }
        return this.readMathChoice(depth, roman, style);
      case "mathrm":
        return this.readArgument(depth + 1, true, style, AtomContext.SimpleArgument);
      case "text":
        return "<mtext>" + this.readText(depth + 1) + "</mtext>";
      case "operatorname": {
        const movable = this.skipSpace() === Code.Star;
        if (movable) this.position++;
        return operator(this.readText(depth + 1), movable);
      }
      case "overbrace":
      case "underbrace": {
        if (context !== AtomContext.List) {
          throw new ParseError("Expected a grouped argument for \\" + name, start);
        }
        const body = this.readArgument(depth + 1, roman, MathStyle.Display, AtomContext.SimpleArgument);
        return brace(body, name === "overbrace");
      }
      case "underline":
        return '<munder accentunder="true">' + this.readArgument(depth + 1, roman, style) +
          '<mo stretchy="true">‾</mo></munder>';
    }

    const accent = accents[name];
    if (accent !== undefined) {
      return '<mover accent="true">' + this.readArgument(depth + 1, roman, style) + accent + "</mover>";
    }
    if (definitionNames.has(name) || name === "begingroup") throw NEEDS_EXPANSION;
    throw new ParseError("Unsupported command \\" + shortName(name), start);
  }

  private readMathChoice(depth: number, roman: boolean, style: MathStyle): string {
    let selected = "";
    for (let branch = MathStyle.Display; branch <= MathStyle.ScriptScript; branch++) {
      if (this.skipSpace() !== Code.OpenBrace) {
        throw new ParseError("Expected a group for \\mathchoice", this.position);
      }
      this.position++;
      const body = this.readList(End.Group, depth + 1, roman, branch);
      if (branch === style) selected = body;
    }

    return this.appendScriptsOnEmptyBase(selected, depth, roman, style);
  }

  private appendScriptsOnEmptyBase(body: string, depth: number, roman: boolean, style: MathStyle): string {
    const code = this.skipSpace();
    return isScript(code) ? body + this.readScripts(EMPTY_ROW, code, depth, roman, style) : body;
  }

  private readSmashDimensions(): string {
    if (this.skipSpace() !== Code.OpenBracket) return ZERO_HEIGHT_AND_DEPTH;

    const { source, position: start } = this;
    if (source.startsWith("[t]", start)) {
      this.position += 3;
      return ' height="0"';
    }
    if (source.startsWith("[b]", start)) {
      this.position += 3;
      return ' depth="0"';
    }
    if (source.startsWith("[tb]", start)) {
      this.position += 4;
      return ZERO_HEIGHT_AND_DEPTH;
    }
    throw new ParseError("Expected [t], [b], or [tb] after \\smash", start);
  }

  private readDelimiter(form: "prefix" | "postfix"): string {
    const code = this.skipSpace();
    const start = this.position;
    if (Number.isNaN(code)) throw new ParseError("Expected a delimiter", start);
    this.position++;
    const name = code === Code.Backslash ? "\\" + this.readControlName() : this.source[start]!;
    const delimiter = delimiters[name];
    if (delimiter === undefined) throw new ParseError("Invalid delimiter " + shortName(name), start);
    return fence(delimiter, form);
  }

  private readEnvironmentName(): string {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new ParseError("Expected a braced environment name", this.position);
    }
    this.position++;
    const { source } = this;
    let name = "";
    while (this.position < source.length) {
      const start = this.position++;
      const code = source.charCodeAt(start);
      if (code === Code.CloseBrace) return name;
      if (code === Code.OpenBrace || code === Code.Backslash) {
        throw new ParseError("Invalid environment name", start);
      }
      if (code === Code.Percent) {
        this.skipComment();
        if (source.charCodeAt(this.position) === Code.CarriageReturn) this.position++;
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
      } else {
        name += source[start]!;
      }
    }
    throw new ParseError("Expected } after the environment name", this.position);
  }

  private readTable(start: number, depth: number, roman: boolean): string {
    this.checkDepth(depth);
    const name = this.readEnvironmentName();
    const environment = tableEnvironments[name];
    if (environment === undefined) {
      throw new ParseError("Unsupported environment " + JSON.stringify(shortName(name)), start);
    }
    const [layout, opening = "", closing = ""] = environment;
    const { source } = this;
    const alignedAt = layout === TableLayout.AlignedAt;
    const aligned = layout === TableLayout.Aligned || alignedAt;
    const array = layout === TableLayout.Array;
    if ((aligned || array) && this.skipSpace() === Code.OpenBracket) {
      if (source.startsWith("[c]", this.position)) {
        this.position += 3;
      } else if (array) {
        throw new ParseError("Only centered array environments are supported", this.position);
      } else if (source.startsWith("[t]", this.position) || source.startsWith("[b]", this.position)) {
        throw new ParseError("Only centered aligned environments are supported", this.position);
      }
    }

    const arrayColumns = array ? this.readArrayColumns() : undefined;
    const maxColumns = arrayColumns?.length ??
      (alignedAt ? this.readAlignedAtColumns() : layout === TableLayout.Cases ? 2 : Infinity);
    const cellStyle = aligned ? MathStyle.Display : MathStyle.Text;
    const cellRoman = !array && roman;
    let rows = "";
    let cells = "";
    let column = 0;
    for (;;) {
      const body = this.readList(End.Cell, depth, cellRoman, cellStyle);
      const separator = this.position;
      const code = source.charCodeAt(separator);
      if (Number.isNaN(code)) throw new ParseError("Expected \\end{" + name + "}", separator);
      if (code === Code.Ampersand) {
        if (column + 1 === maxColumns) {
          const message = layout === TableLayout.Cases
            ? "A cases row can have at most two columns"
            : "Too many columns in " + name + " row";
          throw new ParseError(message, separator);
        }
        cells += tableCell(layout, column, body, arrayColumns?.[column]);
        column++;
        this.position++;
        continue;
      }
      const rowBreak = source.charCodeAt(separator + 1) === Code.Backslash;
      const closesTable = !rowBreak && !this.atControl("cr");
      if (!closesTable || cells || body || (!rows && layout === TableLayout.Aligned)) {
        const rowStart = alignedAt && rows
          ? '<mtr style="border-top:0.3em solid transparent">'
          : "<mtr>";
        rows += rowStart + cells + tableCell(layout, column, body, arrayColumns?.[column]) + "</mtr>";
      }
      if (closesTable) {
        this.position += 4;
        const closingName = this.readEnvironmentName();
        if (closingName !== name) {
          throw new ParseError("Expected \\end{" + name + "}, got \\end{" +
            shortName(closingName) + "}", separator);
        }
        break;
      }
      if (rowBreak) {
        if (this.readRowBreak(alignedAt || array) === Code.OpenBracket) {
          throw new ParseError("Optional row spacing is unsupported", this.position);
        }
      } else {
        this.position += 3;
      }
      cells = "";
      column = 0;
    }

    const tableStart = alignedAt
      ? '<mtable scriptlevel="0" displaystyle="true" style="border-collapse:collapse">'
      : array
        ? '<mtable scriptlevel="0" displaystyle="false" style="border-spacing:0">'
        : '<mtable scriptlevel="0" displaystyle="' + (aligned ? "true" : "false") + '">';
    const table = tableStart + rows + "</mtable>";
    return opening ? row(fence(opening, "prefix") + table + fence(closing, "postfix")) : table;
  }

  private readArrayColumns(): string[] {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new ParseError("Expected a braced array column preamble", this.position);
    }
    this.position++;
    const { source } = this;
    const columns: string[] = [];
    while (this.skipSpace() !== Code.CloseBrace) {
      const symbol = source[this.position];
      if (symbol === undefined) {
        throw new ParseError("Expected } after the array column preamble", this.position);
      }
      if (symbol !== "l" && symbol !== "c" && symbol !== "r") {
        throw new ParseError("Unsupported array column " + JSON.stringify(symbol), this.position);
      }
      columns.push(arrayCellStarts[symbol]);
      this.position++;
    }
    if (columns.length === 0) {
      throw new ParseError("Expected at least one array column", this.position);
    }
    this.position++;
    return columns;
  }

  private readAlignedAtColumns(): number {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new ParseError("Expected a braced column pair count for alignedat", this.position);
    }
    this.position++;
    const { source } = this;
    let code = this.skipSpace();
    if (code === Code.Plus) {
      this.position++;
      code = this.skipSpace();
    }
    const start = this.position;
    let pairs = 0;
    while (isDigit(code)) {
      pairs = pairs * 10 + (code - 48);
      if (pairs > 1_073_741_823) {
        throw new ParseError("Alignedat column pair count exceeds TeX's integer limit", start);
      }
      code = source.charCodeAt(++this.position);
      while (code === Code.Percent) {
        this.skipComment();
        if (source.charCodeAt(this.position) === Code.CarriageReturn) this.position++;
        if (source.charCodeAt(this.position) === Code.LineFeed) this.position++;
        code = source.charCodeAt(this.position);
      }
    }
    if (pairs === 0 || this.skipSpace() !== Code.CloseBrace) {
      throw new ParseError("Expected a positive decimal column pair count for alignedat",
        pairs === 0 ? start : this.position);
    }
    this.position++;
    return pairs * 2;
  }

  private readSubstack(depth: number, roman: boolean): string {
    const table = '<mtable scriptlevel="1" displaystyle="false" style="border-spacing:0 0.1em">';
    if (this.skipSpace() !== Code.OpenBrace) {
      const body = this.readArgument(depth, roman, MathStyle.Script, AtomContext.SimpleArgument);
      return table + stackRow(body) + "</mtable>";
    }
    this.position++;

    const { source } = this;
    let rows = "";
    for (;;) {
      this.skipSpace();
      const start = this.position;
      const body = this.readList(End.Stack, depth, roman, MathStyle.Script);
      if (source.charCodeAt(this.position) === Code.CloseBrace) {
        if (this.position !== start) rows += stackRow(body);
        this.position++;
        return table + rows + "</mtable>";
      }
      const rowBreak = source.charCodeAt(this.position + 1) === Code.Backslash;
      const crcr = !rowBreak && this.atControl("crcr");
      if (rowBreak) {
        const spacing = this.readRowBreak() === Code.OpenBracket ? this.readStackSpacing() : 0;
        rows += stackRow(body, spacing);
      } else {
        if (!crcr || this.position !== start) rows += stackRow(body);
        this.position += crcr ? 5 : 3;
      }
    }
  }

  private readStackSpacing(): number {
    const option = /^\[[ \t\r\n]*\+?([0-9]+)[ \t\r\n]*pt[ \t\r\n]*\]/.exec(this.source.slice(this.position));
    if (!option || option[1] === undefined) {
      throw new ParseError("Expected nonnegative whole-point row spacing", this.position);
    }
    const points = Number(option[1]);
    if (points > 16_383) throw new ParseError("Row spacing exceeds TeX's dimension limit", this.position);
    this.position += option[0].length;
    return points * 96 / 72.27;
  }

  private readRowBreak(allowSpaces = false): number {
    this.position += 2;
    const { source } = this;
    let option = source.charCodeAt(this.position);
    if (allowSpaces || option === Code.Percent) option = this.skipSpace();
    if (option === Code.Star) {
      this.position++;
      option = source.charCodeAt(this.position);
      if (allowSpaces || option === Code.Percent) option = this.skipSpace();
    }
    return option;
  }

  private readText(depth: number): string {
    if (this.skipSpace() !== Code.OpenBrace) {
      throw new ParseError("Expected a text group", this.position);
    }
    this.checkDepth(depth);
    this.position++;
    const { source } = this;
    let groupDepth = depth;
    let body = "";
    while (this.position < source.length) {
      const start = this.position++;
      const code = source.charCodeAt(start);
      if (code === Code.CloseBrace) {
        if (groupDepth === depth) return body;
        groupDepth--;
      } else if (code === Code.OpenBrace) {
        this.checkDepth(++groupDepth);
      } else if (isSpace(code)) {
        while (isSpace(source.charCodeAt(this.position))) this.position++;
        body += "&#160;";
      } else if (code === Code.Percent) {
        this.skipComment();
        while (isSpace(source.charCodeAt(this.position))) this.position++;
      } else if (code === Code.Backslash) {
        const name = this.readControlName();
        const value = textControls[name];
        if (value === undefined) {
          throw new ParseError("Unsupported text command \\" + shortName(name), start);
        }
        body += value;
        if (isLetter(name.charCodeAt(0))) {
          while (isSpace(source.charCodeAt(this.position))) this.position++;
        }
      } else if (code === 126) {
        body += "&#160;";
      } else if (code === 36 || code === 38 || code === 35 || code === 94 || code === 95) {
        throw new ParseError("Unexpected character " + JSON.stringify(source[start]), start);
      } else {
        const point = source.codePointAt(start)!;
        if (point < 32 || (point >= 0xd800 && point <= 0xdfff) ||
          point === 0xfffe || point === 0xffff) {
          throw new ParseError("Invalid text character", start);
        }
        if (point > 0xffff) this.position++;
        body += point === 60 ? "&lt;" : point === 62 ? "&gt;" : source.slice(start, this.position);
      }
    }
    throw new ParseError("Expected }", this.position);
  }
}

function shortName(name: string): string {
  return name.length > 40 ? name.slice(0, 40) + "…" : name;
}

/** Render a bare TeX math expression to standalone MathML. */
export function renderToString(source: string, options?: RenderOptions): string {
  if (typeof source !== "string") throw new TypeError("Expected a TeX expression string");
  if (source.length > MAX_SOURCE_LENGTH) {
    throw new ParseError("Expression exceeds " + MAX_SOURCE_LENGTH + " UTF-16 code units",
      MAX_SOURCE_LENGTH);
  }
  const display = options?.displayMode === true;
  const root = display ? DISPLAY_MATH : INLINE_MATH;
  return root + new Parser(source).parse(display ? MathStyle.Display : MathStyle.Text) + "</math>";
}

/** Render into an existing HTML element. A parse error leaves the element untouched. */
export function render(source: string, element: HTMLElement, options?: RenderOptions): void {
  element.innerHTML = renderToString(source, options);
}

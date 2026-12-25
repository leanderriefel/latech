/** Half-open UTF-8 byte offsets. Editor ranges use zero-based UTF-16 positions. */
export interface Span { start: number; end: number }
export interface Position { line: number; character: number }
export interface Range { start: Position; end: Position }
export interface Origin { span: Span; expansion: number | null; path?: string; localSpan?: Span; range?: Range | null }
export interface ExpansionTrace { call: Origin; definition: Origin; name: number }
export interface SourceFile {
  path: string; span: Span; includedFrom: Origin | null;
  /** Generated snapshots execute staged output. Pseudo snapshots come from `\scantokens`. */
  role: "executed" | "stream" | "generated" | "pseudo";
  /** An older immutable snapshot of an explicitly declared replaceable job artifact. */
  managed: boolean;
}
export interface BinarySource {
  path: string; byteLength: number; loadedFrom: Origin;
  /** A size or existence dependency. Byte-loaded resources are protected inputs. */
  metadataOnly: boolean;
  /** Explicitly declared replaceable job metadata. */
  managed: boolean;
}
export interface GeneratedFile { path: string; text: string; origin: Origin }
export interface SourceMap {
  names: string[];
  expansions: ExpansionTrace[];
  sources: SourceFile[];
  /** Current job's input index; saved format sources keep their original spans. */
  mainSource: number;
  /** Number of immutable binary/metadata dependencies inherited from a saved format. */
  binaryMain: number;
  /** Loaded binary resources and metadata dependencies with their source origins. */
  binarySources: BinarySource[];
  /** Staged immediate TeX text outputs; WASM performs no filesystem writes. */
  generatedFiles: GeneratedFile[];
  /** Nonfatal compiler diagnostics and terminal notices. */
  warnings: CompilerMessage[];
  /** Recovered TeX errors from a single-pass job or format capture that selected an interaction mode. */
  recoveredErrors?: CompilerMessage[];
  /** TeX log-only writes with the same source locations and notes as warnings. */
  logMessages?: CompilerMessage[];
  /** Bytes added before the supplied expression by the macros option. */
  inputOffset?: number;
  macroDefinitions?: { name: string; span: Span; body: Span }[];
}
export interface ErrorNote { message: string; span?: Span; range?: Range | null; path?: string; localSpan?: Span }
export interface CompilerMessage extends ErrorNote { notes: ErrorNote[] }
export interface EngineError extends ErrorNote { code: string; notes: ErrorNote[]; inputOffset?: number; sourceMap?: SourceMap }

/** A native engine failure, with source spans and macro expansion notes. */
export class ParseError extends Error {
  readonly code: string;
  readonly span: Span | undefined;
  readonly range: Range | null | undefined;
  readonly path: string | undefined;
  readonly localSpan: Span | undefined;
  readonly notes: readonly ErrorNote[];
  readonly inputOffset: number;
  readonly sourceMap: SourceMap | undefined;

  constructor(error: EngineError) {
    super(error.message);
    this.name = "ParseError";
    this.code = error.code;
    this.span = error.span;
    this.range = error.range;
    this.path = error.path;
    this.localSpan = error.localSpan;
    this.notes = error.notes;
    this.inputOffset = error.inputOffset ?? 0;
    this.sourceMap = error.sourceMap;
  }

  /** Map a math error in the supplied expression back from its macro preamble. */
  get inputSpan(): Span | undefined {
    if (!this.span || this.span.start < this.inputOffset) return undefined;
    return { start: this.span.start - this.inputOffset, end: this.span.end - this.inputOffset };
  }
}

export interface MathOptions {
  displayMode?: boolean;
  /** String definitions, with #1 through #9 for positional arguments. */
  macros?: Readonly<Record<string, string>>;
  /** Optional immutable face loaded by this engine. Defaults to bundled Libertinus. */
  font?: LoadedFont;
}
export interface RenderOptions extends MathOptions {
  throwOnError?: boolean;
  /** html aliases preserve the familiar API; the visual renderer uses SVG. */
  output?: "svgAndMathml" | "svg" | "mathml" | "htmlAndMathml" | "html";
}
export interface RenderedMath {
  svg: string;
  mathml: string;
  /** Logical TeX box dimensions in ems. SVG ink protection can increase its physical size. */
  width: number;
  height: number;
  depth: number;
  sourceMap: SourceMap;
}
export interface CompileOptions {
  path?: string;
  /** Virtual project files. No filesystem or network access occurs in WASM. */
  files?: Readonly<Record<string, string>>;
  /** Virtual binary font inputs. The complete JSON request must fit the 1 MiB bridge limit. */
  binaryFiles?: Readonly<Record<string, Uint8Array>>;
  /** Job date and minutes after midnight; defaults to one local Date snapshot. */
  clock?: JobClock;
  includeLayout?: boolean;
  /** Face loaded by this engine for layout and PDF embedding. Defaults to bundled Libertinus. */
  font?: LoadedFont;
}
export interface JobClock {
  year: number;
  month: number;
  day: number;
  /** Minutes since local midnight. */
  time: number;
  /** Supply together with utcOffsetMinutes for a full PDF creation date. */
  second?: number;
  /** Minutes east of UTC, negative for locations to the west. */
  utcOffsetMinutes?: number;
}
export interface SourceRun { output: Span; origin: Origin; linear: boolean }
export type RgbColor = readonly [red: number, green: number, blue: number];
export interface Rule { x: number; y: number; width: number; height: number; color?: RgbColor }
export interface TextRun {
  range: Span; x: number; y: number; size: number; bold: boolean; italic: boolean;
  /** Horizontal/vertical glyph scaling, including stretched delimiters. */
  xScale: number; yScale: number;
  color?: RgbColor;
  /** Physical glyph in the selected font when it differs from the character mapping. */
  glyphId?: number;
}
export interface LayoutLine {
  x: number; y: number; text: string; height: number; depth: number; extraSpace: number;
  /** Explicit runs/rules are authoritative, including an intentionally empty line. */
  positioned: boolean;
  sources: SourceRun[]; runs: TextRun[]; rules: Rule[];
}
export interface LayoutPage { lines: LayoutLine[]; rules: Rule[] }
export interface CompiledPdf {
  /** An independent copy, preserved across subsequent engine calls. */
  pdf: Uint8Array;
  pageCount: number; pageWidth: number; pageHeight: number; fontSize: number;
  sourceMap: SourceMap;
  pages?: LayoutPage[];
}
export interface SourcePdfPaper {
  /** Paper dimensions and driver origin offsets, in TeX scaled points. */
  widthSp?: number;
  heightSp?: number;
  offsetXSp?: number;
  offsetYSp?: number;
}
export type SourceCodeLimits = "native" | "tex82" | "etex";
export interface SourcePdfRequest {
  /** Main TeX source as Unicode text or the original input bytes. */
  source: string | Uint8Array;
  /** Virtual input path. Defaults to main.tex for jobs and init.tex for format capture. */
  path?: string;
  /** Saved Latech snapshot for this core revision, with its virtual file identity. */
  format: { path: string; bytes: Uint8Array };
  /** Virtual TeX inputs, including classes and packages. */
  files?: Readonly<Record<string, string | Uint8Array>>;
  /** Virtual TFM, VF, PFB, encoding, Unicode map, and PostScript resource bytes. */
  binaryFiles?: Readonly<Record<string, Uint8Array>>;
  /** Ordered virtual directories searched after the requesting file's directory. */
  searchRoots?: readonly string[];
  /** Maps a TeX font name, metric path, or @fontId to an explicit virtual PFB path. */
  fontMap?: Readonly<Record<string, string>>;
  /** Maps a TeX font binding to its virtual dvips encoding file path. */
  encodings?: Readonly<Record<string, string>>;
  /** Maps a TeX font binding to its virtual UTF-8 glyph-name-to-Unicode map. */
  unicodeMap?: Readonly<Record<string, string>>;
  backend?: "native" | "dvips";
  /** Maps PostScript header names to virtual resource paths for the dvips backend. */
  psHeaders?: Readonly<Record<string, string>>;
  /** Maps dvips PSfile names to exact virtual EPS resources. Supply graphicx EPS files in files so TeX can read the BoundingBox. */
  eps?: Readonly<Record<string, string>>;
  /** Ordered explicit dvips map files as exact virtual project paths, up to 16. */
  dvipsMaps?: readonly string[];
  /** Virtual text output paths explicitly allowed to replace a prior job artifact. */
  managedOutputs?: readonly string[];
  /** Repeat TeX passes until the generated files stabilize. Defaults to one pass. */
  rerun?: boolean;
  /** Enable reruns with a pass limit of 2 through 16. The default limit is 6. */
  maxPasses?: number;
  /** Run native BibTeX with virtual .bib and .bst inputs and enable reruns. */
  bibtex?: boolean;
  /** Run native BibLaTeX/Biber on the generated BCF and enable reruns. */
  biber?: boolean;
  /** Enable TeX error recovery for a source job or format initialization, matching the native --interaction driver option. */
  interaction?: "nonstopmode" | "scrollmode";
  maxTokens?: number;
  /** Numeric character/register bounds. Capture selects them; a saved-format job asserts the saved value. */
  codeLimits?: SourceCodeLimits;
  /** Capture selects the input mode; a saved-format job asserts the format's saved value. */
  inputMode?: "unicode" | "classic-bytes";
  clock?: JobClock;
  paper?: SourcePdfPaper;
}
export type SourcePdfJob = Omit<SourcePdfRequest, "format">;
export type SourceDviRequest = Pick<SourcePdfRequest, typeof sourceJobFields[number] | "format">;
export type SourceDviJob = Omit<SourceDviRequest, "format">;
export type SourceFormatRequest = Pick<SourcePdfRequest, typeof sourceProjectFields[number] | "interaction"> & {
  /** Virtual snapshot path. Defaults to the input path with a .ltf extension. */
  outputPath?: string;
} & (
  | { inputMode?: "unicode"; pdftexCompat?: false }
  | { inputMode?: "classic-bytes"; pdftexCompat?: boolean }
);
export type CompiledSourceFormat = SourcePdfRequest["format"] & {
  inputMode: CompiledSourcePdf["inputMode"];
  codeLimits: SourceCodeLimits;
  tokenCount: number;
  /** Recovered initialization errors reported during capture. Zero under strict capture. */
  diagnostics: number;
  sourceMap: SourceMap;
};
export interface LoadedSourceFormat {
  readonly path: string;
  readonly byteLength: number;
  readonly disposed: boolean;
  /** Execute a fresh source-format job against this snapshot. */
  compileSourcePdf(request: SourcePdfJob): CompiledSourcePdf;
  compileSourceDvi(request: SourceDviJob): CompiledSourceDvi;
  /** Release the native format. Repeated disposal is harmless. */
  dispose(): void;
}
export interface SourcePage {
  /** Shipped TeX box dimensions and captured TeX offsets, in scaled points. */
  widthSp: number; heightSp: number; depthSp: number; hOffsetSp: number; vOffsetSp: number;
  nodeCount: number;
  origin: Origin;
}
export type SourcePdfPage = SourcePage;
interface CompiledSource extends Pick<CompiledPdf, "pageCount" | "sourceMap"> {
  /** The source input mode saved in the selected format. */
  inputMode: "unicode" | "classic-bytes";
  diagnostics: number;
  /** Number of TeX passes for automatic builds. */
  passCount?: number;
  bibliography?: {
    bbl: Pick<GeneratedFile, "path" | "text">;
    blg: Pick<GeneratedFile, "path" | "text">;
    warnings: string[];
    messages: string[];
  };
  /** Captured semantic shipouts, in output order. */
  pages: SourcePage[];
}
export interface CompiledSourcePdf extends CompiledSource, Pick<CompiledPdf, "pdf" | "pageWidth" | "pageHeight"> {}
export interface CompiledSourceDvi extends CompiledSource {
  /** An independent copy of the classic DVI file. */
  dvi: Uint8Array;
}
export interface Diagnostic { span: Span; range: Range | null; severity: "error" | "warning"; code: string; message: string }
export interface SyntaxNode {
  kind: string; name?: string; span: Span; parent: number | null; children: number[];
  /** Half-open indices into the raw token array, rather than UTF-8 source bytes. */
  tokenRange: { start: number; end: number };
}
export interface SymbolOccurrence {
  kind: string; name: string; span: Span; range: Range | null;
  scope: number; target: number | null; level: number;
  /** Kind of the enclosing node, for an analysis without nodes. */
  scopeKind?: string;
}
export interface Analysis {
  /** Raw editor syntax follows ordinary LaTeX categories; it does not execute TeX. */
  mode: "raw-source";
  /** Native command names without the backslash. Glyph coverage depends on the font. */
  mathCommands: string[];
  root: number; nodes: SyntaxNode[]; symbols: SymbolOccurrence[]; diagnostics: Diagnostic[];
  tokens?: { kind: string; span: Span }[];
}
export interface AnalyzeOptions {
  includeTokens?: boolean;
  /** Set to false to return no nodes and add scopeKind to each symbol. */
  includeNodes?: boolean;
  /** Set to false to return no symbols. Lint still resolves definitions and references. */
  includeSymbols?: boolean;
  lint?: Partial<Record<
    "L0003" | "L0010" | "L0011" | "L0012" | "L0015" | "L0016" | "L0017",
    "off" | "warning" | "error"
  >>;
}
export interface LoadedFont {
  readonly byteLength: number;
  readonly postscriptName: string;
  readonly glyphCount: number;
  readonly unitsPerEm: number;
  readonly outlineFormat: "truetype" | "cff1";
  readonly disposed: boolean;
  /** Release retained native bytes. Repeated disposal is harmless. */
  dispose(): void;
}
export interface RasterGlyphOptions { pixelsPerEm?: number; color?: readonly [number, number, number, number]; subpixelRows?: number; font?: LoadedFont }
export interface RasterizedGlyph { width: number; height: number; left: number; top: number; advance: number; rgba: Uint8Array }
export interface RasterMathOptions extends MathOptions, RasterGlyphOptions {}
export interface RasterizedMath {
  width: number; height: number;
  /** Pixel coordinates of the logical origin/baseline within the bitmap. */
  originX: number; baseline: number;
  /** Logical layout dimensions in em units. */
  logicalWidth: number; logicalHeight: number; logicalDepth: number;
  mathml: string; sourceMap: SourceMap;
  /** Independent copy of top-down straight-alpha RGBA pixels. */
  rgba: Uint8Array;
}
export type WasmSource = URL | string | Response | ArrayBuffer | Uint8Array | WebAssembly.Module;

type CompactNode = [kind: string, start: number, end: number, parent: number | null, children: number[],
  tokenStart: number, tokenEnd: number, name?: string];
type CompactToken = [kind: string, start: number, end: number];
type CompactOrigin = [expansion: number | null, start: number, end: number]
  | [expansion: number | null, start: number, end: number, path: string, localStart: number, localEnd: number];
type CompactExpansion = [call: CompactOrigin, definition: CompactOrigin, name: number]
  | [number | null, number, number, number | null, number, number, number];
type CompactSource = [string, number, number, SourceFile["role"], boolean, CompactOrigin | null];
type CompactMap = Omit<SourceMap, "sources" | "expansions"> & {
  sources: (SourceFile | CompactSource)[];
  expansions: (CompactExpansion | number)[];
};

type CompactPosition = [line: number, character: number];
type CompactRange = [start: CompactPosition, end: CompactPosition] | null;
type PackedSyntax = {
  nodes: (string | [kind: string, name: string])[];
  tokens?: string[];
};
type PackedAnalysisV1 = PackedSyntax & {
  diagnostics: [number, number, CompactRange, Diagnostic["severity"], string, string][];
  symbols: [string, string, number, number, CompactRange, number, number | null, number][];
};
type PackedAnalysisV2 = PackedSyntax & {
  diagnostics: [Diagnostic["severity"], string, string][];
  mathCommands: string[];
  symbols: string[];
};

function expandRange(range: CompactRange): Range | null {
  if (!range) return null;
  const [start, end] = range;
  return { end: { character: end[1], line: end[0] }, start: { character: start[1], line: start[0] } };
}

interface AnalysisTables { mathCommands: string[]; nodes: string[]; symbols: string[]; tokens: string[] }
interface AnalysisExports extends NativeExports {
  latech_analysis_input(length: number): number;
  latech_analysis_nodes_ptr(): number;
  latech_execute_analysis_v3(
    length: number, flags: number, requestBytes: number, namesEpoch: number, namesCount: number,
  ): number;
  latech_analysis_words_ptr(): number;
  latech_analysis_words_len(): number;
  latech_analysis_tables(): number;
}
const analysisExportedFunctions = [
  "latech_analysis_input", "latech_analysis_nodes_ptr", "latech_execute_analysis_v3", "latech_analysis_words_ptr",
  "latech_analysis_words_len", "latech_analysis_tables",
] as const;
/** Rule order and levels follow LintPolicy in the native engine. */
const lintCodes = ["L0003", "L0010", "L0011", "L0012", "L0015", "L0016", "L0017"];
const lintLevels = ["off", "warning", "error"];
const ABSENT = 0xffffffff;
const NAMED_LABEL = 0x80000000;

function supportsPackedAnalysis(native: NativeExports): native is AnalysisExports {
  // Typed arrays use the host byte order, while WASM memory is little-endian.
  return new Uint8Array(new Uint32Array([1]).buffer)[0] === 1
    && analysisExportedFunctions.every(name => typeof (native as unknown as Record<string, unknown>)[name] === "function");
}

/** Two bits per rule, or undefined for a setting that needs a native error. */
function packedLint(lint: Record<string, string> | undefined): number | undefined {
  let levels = 0;
  for (const code in lint) {
    const rule = lintCodes.indexOf(code), level = lintLevels.indexOf(lint[code]!) + 1;
    if (rule < 0 || level === 0) return undefined;
    levels |= level << 2 * rule;
  }
  return levels;
}

function isWellFormed(text: string): boolean {
  const { isWellFormed } = text as { isWellFormed?: () => boolean };
  return isWellFormed ? isWellFormed.call(text) : !/[\ud800-\udfff]/u.test(text);
}

function decodeRange(words: Uint32Array, at: number): Range | null {
  const line = words[at]!;
  if (line === ABSENT) return null;
  return {
    end: { character: words[at + 3]!, line: words[at + 2]! },
    start: { character: words[at + 1]!, line },
  };
}

const NODE_WORDS = 7;

function decodeNodes(words: Uint32Array, kinds: string[], names: string[]): SyntaxNode[] {
  const count = words.length / NODE_WORDS;
  const nodes = new Array<SyntaxNode>(count);
  // Nodes are in source order, so each parent comes before its children.
  let parentId = ABSENT, siblings: number[] = [];
  for (let i = 0, at = 0; i < count; i++, at += NODE_WORDS) {
    const label = words[at]!, id = words[at + 3]!;
    if (id !== parentId) {
      if (id >= i) throw new RangeError("Invalid Latech node parent");
      parentId = id;
      siblings = nodes[id]!.children;
    }
    siblings.push(i);
    const parent = id === ABSENT ? null : id;
    const span = { end: words[at + 2]!, start: words[at + 1]! };
    const tokenRange = { end: words[at + 5]!, start: words[at + 4]! };
    nodes[i] = label < NAMED_LABEL
      ? { children: [], kind: kinds[label]!, parent, span, tokenRange }
      : { children: [], kind: "Environment", name: names[label - NAMED_LABEL]!, parent, span, tokenRange };
  }
  return nodes;
}

const SYMBOL_WORDS = 12;

function decodeSymbols(words: Uint32Array, tables: AnalysisTables, names: string[], withScopeKind: boolean): SymbolOccurrence[] {
  const symbols = new Array<SymbolOccurrence>(words.length / SYMBOL_WORDS);
  for (let i = 0, at = 0; i < symbols.length; i++, at += SYMBOL_WORDS) {
    const kind = tables.symbols[words[at + 6]!]!, name = names[words[at + 7]!]!, level = words[at + 10]!;
    const range = decodeRange(words, at + 2), scope = words[at + 8]!, span = { end: words[at + 1]!, start: words[at]! };
    const targetId = words[at + 9]!, target = targetId === ABSENT ? null : targetId;
    if (!withScopeKind) {
      symbols[i] = { kind, level, name, range, scope, span, target };
      continue;
    }
    const label = words[at + 11]!, scopeKind = label < NAMED_LABEL ? tables.nodes[label]! : "Environment";
    symbols[i] = { kind, level, name, range, scope, scopeKind, span, target };
  }
  return symbols;
}

function decodeTokens(words: Uint32Array, kinds: string[]): NonNullable<Analysis["tokens"]> {
  const tokens: NonNullable<Analysis["tokens"]> = new Array(words.length);
  for (let i = 0, start = 0; i < tokens.length; i++) {
    const word = words[i]!, end = word >>> 4;
    tokens[i] = { kind: kinds[word & 15]!, span: { end, start } };
    start = end;
  }
  return tokens;
}

type DeferredKey = "nodes" | "symbols" | "tokens";
type Arrays = Pick<Analysis, DeferredKey>;
interface Deferred {
  owner: Analysis;
  /** Arrays that have not been read. */
  pending: { [K in DeferredKey]?: (() => Arrays[K]) | undefined };
  /** Decoded arrays of a frozen result, which keeps its accessors. */
  frozen: Partial<Arrays>;
}

const DEFERRED = Symbol("deferred");

function settle<K extends DeferredKey>(owner: Analysis, key: K, value: Arrays[K]): boolean {
  return Reflect.defineProperty(owner, key, { configurable: true, enumerable: true, value, writable: true });
}

// All results share these functions. With closures for each result, V8 would
// also keep a hidden class for each one, and that would hold the decoded
// arrays of a dropped result until a full collection.
function accessor<K extends DeferredKey>(key: K): PropertyDescriptor & ThisType<{ [DEFERRED]: Deferred }> {
  return {
    configurable: true, enumerable: true,
    get() {
      // The receiver can be a proxy or can inherit from the result.
      const { owner, pending, frozen } = this[DEFERRED];
      const decode = pending[key];
      if (!decode) return key in frozen ? frozen[key] : owner[key];
      const value = decode() as Arrays[K];
      pending[key] = undefined;
      if (!settle(owner, key, value)) frozen[key] = value;
      return value;
    },
    set(value: Arrays[K]) {
      const { owner, pending } = this[DEFERRED];
      if (!settle(owner, key, value)) throw new TypeError(`Cannot assign to read only property '${key}'`);
      pending[key] = undefined;
    },
  };
}
const ACCESSORS = { nodes: accessor("nodes"), symbols: accessor("symbols"), tokens: accessor("tokens") };

/** Decode large arrays when they are first read, then keep them as plain properties. */
function defer(owner: Analysis, pending: Deferred["pending"]): void {
  const value: Deferred = { owner, pending, frozen: {} };
  Object.defineProperty(owner, DEFERRED, { value });
  for (const key in pending) Object.defineProperty(owner, key, ACCESSORS[key as DeferredKey]);
}

/** Spellings that the engine has sent, by their index in one epoch. */
interface NameTable { epoch: number; names: string[] }

interface PackedRows {
  words: Uint32Array;
  /** Reads the nodes of this result, or is absent when the caller wants none. */
  nodes: ((count: number) => Uint32Array) | undefined;
  text: string;
  includeTokens: boolean;
}

function decodeAnalysis({ words, nodes, text, includeTokens }: PackedRows, tables: AnalysisTables, table: NameTable): Analysis {
  const HEADER = 9, DIAGNOSTIC = 9;
  const [
    root, nodeCount, tokenCount, diagnosticCount, symbolCount, stringCount, epoch, firstName, nameCount,
  ] = words as unknown as [number, number, number, number, number, number, number, number, number];
  const stringsAt = words.length - stringCount;
  const symbolsAt = stringsAt - SYMBOL_WORDS * symbolCount;
  const diagnosticsAt = symbolsAt - DIAGNOSTIC * diagnosticCount;
  const tokensAt = diagnosticsAt - tokenCount;
  if (tokensAt !== HEADER || nameCount > stringCount) throw new RangeError("Invalid Latech analysis row count");

  if (firstName === 0) {
    // Earlier results can still read the previous names.
    table.names = [];
    table.epoch = epoch;
  } else if (epoch !== table.epoch || firstName !== table.names.length) {
    throw new RangeError("Invalid Latech analysis names");
  }
  const { names } = table;
  const strings = new Array<string>(stringCount - nameCount);
  for (let i = 0, start = 0; i < stringCount; i++) {
    const end = start + words[stringsAt + i]!;
    const value = text.slice(start, end);
    if (i < nameCount) names.push(value);
    else strings[i - nameCount] = value;
    start = end;
  }
  const diagnostics = new Array<Diagnostic>(diagnosticCount);
  for (let i = 0, at = diagnosticsAt; i < diagnosticCount; i++, at += DIAGNOSTIC) {
    diagnostics[i] = {
      code: strings[words[at + 7]! - nameCount]!, message: strings[words[at + 8]! - nameCount]!, range: decodeRange(words, at + 2),
      severity: words[at + 6] === 1 ? "error" : "warning", span: { end: words[at + 1]!, start: words[at]! },
    };
  }
  const analysis: Analysis = { diagnostics, mathCommands: tables.mathCommands.slice(), mode: "raw-source", nodes: [], root, symbols: [] };
  // Later requests overwrite native memory, so deferred rows need their own copy.
  const pending: Deferred["pending"] = {};
  if (nodes) {
    const rows = nodes(nodeCount);
    pending.nodes = () => decodeNodes(rows, tables.nodes, names);
  }
  if (symbolCount > 0) {
    const rows = words.slice(symbolsAt, stringsAt);
    pending.symbols = () => decodeSymbols(rows, tables, names, nodes === undefined);
  }
  if (includeTokens) {
    const rows = words.slice(tokensAt, diagnosticsAt);
    pending.tokens = () => decodeTokens(rows, tables.tokens);
  }
  defer(analysis, pending);
  return analysis;
}

function unpackAnalysis<T extends PackedAnalysisV2>(result: T, binary: Uint8Array) {
  const view = new DataView(binary.buffer, binary.byteOffset, binary.byteLength);
  const count = view.getUint32(view.byteLength - 4, true);
  const diagnosticBytes = 6 * 4, symbolBytes = 11 * 4;
  const syntaxBytes = view.byteLength - 4 - symbolBytes * count - diagnosticBytes * result.diagnostics.length;
  if (syntaxBytes < 4) throw new RangeError("Invalid Latech analysis row count");
  const range = (offset: number): Range | null => {
    const line = view.getUint32(offset + 8, true);
    if (line === 0xffffffff) return null;
    return {
      end: { character: view.getUint32(offset + 20, true), line: view.getUint32(offset + 16, true) },
      start: { character: view.getUint32(offset + 12, true), line },
    };
  };
  let offset = syntaxBytes;
  const diagnostics = new Array<Diagnostic>(result.diagnostics.length);
  for (let i = 0; i < diagnostics.length; i++, offset += diagnosticBytes) {
    const row = result.diagnostics[i]!;
    const start = view.getUint32(offset, true), end = view.getUint32(offset + 4, true);
    diagnostics[i] = { code: row[1], message: row[2], range: range(offset), severity: row[0], span: { end, start } };
  }
  const symbols = new Array<SymbolOccurrence>(count);
  for (let i = 0; i < count; i++, offset += symbolBytes) {
    const start = view.getUint32(offset, true), end = view.getUint32(offset + 4, true);
    const kind = result.symbols[view.getUint32(offset + 24, true)]!, name = result.symbols[view.getUint32(offset + 28, true)]!;
    const scope = view.getUint32(offset + 32, true), target = view.getUint32(offset + 36, true);
    const level = view.getUint32(offset + 40, true);
    symbols[i] = {
      kind, level, name, range: range(offset), scope, span: { end, start }, target: target === 0xffffffff ? null : target,
    };
  }
  return unpackSyntax(result, binary.subarray(0, syntaxBytes), diagnostics, symbols);
}

function unpackSyntax<T extends PackedSyntax>(
  result: T, binary: Uint8Array, diagnostics: Diagnostic[], symbols: SymbolOccurrence[],
) {
  const view = new DataView(binary.buffer, binary.byteOffset, binary.byteLength);
  const count = view.getUint32(0, true);
  const nodeBytes = 7 * 4, tokenBytes = 3 * 4;
  let offset = 4;
  if (count > (view.byteLength - offset) / nodeBytes) throw new RangeError("Invalid Latech node count");
  const nodes = new Array<SyntaxNode>(count);
  for (let i = 0; i < count; i++) {
    const label = result.nodes[view.getUint32(offset, true)]!;
    const span = { end: view.getUint32(offset + 8, true), start: view.getUint32(offset + 4, true) };
    const parentId = view.getUint32(offset + 12, true);
    const parent = parentId === 0xffffffff ? null : parentId;
    const tokenRange = { end: view.getUint32(offset + 20, true), start: view.getUint32(offset + 16, true) };
    const childCount = view.getUint32(offset + 24, true);
    offset += nodeBytes;
    if (childCount > (view.byteLength - offset) / 4) throw new RangeError("Invalid Latech child count");
    const children = new Array<number>(childCount);
    for (let j = 0; j < childCount; j++, offset += 4) children[j] = view.getUint32(offset, true);
    nodes[i] = typeof label === "string"
      ? { children, kind: label, parent, span, tokenRange }
      : { children, kind: label[0], name: label[1], parent, span, tokenRange };
  }
  if (!result.tokens) return { ...result, nodes, diagnostics, symbols };
  const tokens: NonNullable<Analysis["tokens"]> = new Array((view.byteLength - offset) / tokenBytes);
  for (let i = 0; i < tokens.length; i++, offset += tokenBytes) {
    const kind = result.tokens[view.getUint32(offset, true)]!;
    const start = view.getUint32(offset + 4, true), end = view.getUint32(offset + 8, true);
    tokens[i] = { kind, span: { end, start } };
  }
  return { ...result, nodes, tokens, diagnostics, symbols };
}

function expandNode([kind, start, end, parent, children, tokenStart, tokenEnd, name]: CompactNode): SyntaxNode {
  const span = { end, start };
  const tokenRange = { end: tokenEnd, start: tokenStart };
  return name === undefined
    ? { children, kind, parent, span, tokenRange }
    : { children, kind, name, parent, span, tokenRange };
}

function expandOrigin(point: CompactOrigin): Origin {
  const span = { end: point[2], start: point[1] };
  return point.length === 3
    ? { expansion: point[0], span }
    : { expansion: point[0], localSpan: { end: point[5], start: point[4] }, path: point[3], span };
}

function mainOrigin(path: string, expansion: number | null, start: number, end: number): Origin {
  return { expansion, localSpan: { end, start }, path, span: { end, start } };
}

type MessageList = "warnings" | "recoveredErrors" | "logMessages";
/** Lists hold flat rows of indices if the map has message tables. */
type PackedJobMap = Omit<SourceMap, MessageList> & Record<MessageList, CompilerMessage[] | number[]>
  & { messageTables?: { places: number[]; texts: string[] } };

const PLACE_COLUMNS = 10;

/** Replace the tables and rows by the objects of the full response. */
function unpackMessages(map: PackedJobMap): void {
  const tables = map.messageTables;
  if (!tables) return;
  delete map.messageTables;
  const { places, texts } = tables;
  const note = (place: number, message: string, notes?: ErrorNote[]): ErrorNote => {
    const at = place * PLACE_COLUMNS;
    const span = { end: places[at + 1]!, start: places[at]! };
    const source = places[at + 2]!;
    const state = places[at + 5]!;
    if (source === 0) return notes ? { message, notes, span } as CompilerMessage : { message, span };
    const localSpan = { end: places[at + 4]!, start: places[at + 3]! };
    const { path } = map.sources[source - 1]!;
    if (state === 0) return notes ? { localSpan, message, notes, path, span } as CompilerMessage : { localSpan, message, path, span };
    const range = state === 1 ? null : {
      end: { character: places[at + 9]!, line: places[at + 8]! },
      start: { character: places[at + 7]!, line: places[at + 6]! },
    };
    return notes ? { localSpan, message, notes, path, range, span } as CompilerMessage : { localSpan, message, path, range, span };
  };
  for (const list of ["warnings", "recoveredErrors", "logMessages"] as const) {
    const rows = map[list] as number[];
    const messages: CompilerMessage[] = [];
    for (let at = 0; at < rows.length;) {
      const place = rows[at]!, text = rows[at + 1]!;
      let count = rows[at + 2]!;
      const notes: ErrorNote[] = [];
      at += 3;
      for (; count > 0; count--, at += 2) notes.push(note(rows[at]!, texts[rows[at + 1]!]!));
      messages.push(note(place, texts[text]!, notes) as CompilerMessage);
    }
    map[list] = messages;
  }
}

function expandSource(source: SourceFile | CompactSource): SourceFile {
  if (!Array.isArray(source)) return source;
  const [path, start, end, role, managed, origin] = source;
  return { includedFrom: origin ? expandOrigin(origin) : null, managed, path, role, span: { end, start } };
}

function expandTrace(trace: CompactExpansion, main: SourceFile): ExpansionTrace {
  if (trace.length === 3) return { call: expandOrigin(trace[0]), definition: expandOrigin(trace[1]), name: trace[2] };
  const { path } = main;
  return {
    call: mainOrigin(path, trace[0], trace[1], trace[2]),
    definition: mainOrigin(path, trace[3], trace[4], trace[5]),
    name: trace[6],
  };
}

function expandTraces(rows: CompactMap["expansions"], main: SourceFile): ExpansionTrace[] {
  const traces = new Array<ExpansionTrace>(rows.length);
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i]!;
    if (typeof row !== "number") {
      traces[i] = expandTrace(row, main);
      continue;
    }
    const { call, definition, name } = traces[i - 1]!;
    traces[i] = {
      call: mainOrigin(main.path, call.expansion, row, row + (call.span.end - call.span.start)),
      definition: mainOrigin(main.path, definition.expansion, definition.span.start, definition.span.end),
      name,
    };
  }
  return traces;
}

interface NativeExports {
  memory: WebAssembly.Memory;
  latech_abi_version(): number;
  latech_max_input_len(): number;
  latech_input_begin(length: number): number;
  latech_input_ptr(): number;
  latech_execute(): number;
  latech_execute_math_v1?(knownNames: number): number;
  latech_execute_math_v2?(knownNames: number): number;
  latech_render_math_text?(font: number, flags: number, macroBytes: number): number;
  latech_execute_source_v1?(knownNames: number): number;
  latech_execute_analysis_v1?(): number;
  latech_execute_analysis_v2?(knownCommands: number): number;
  latech_execute_pdf_v1?(knownNames: number): number;
  latech_execute_pdf_v2?(knownNames: number): number;
  latech_execute_source_job_v1?(): number;
  latech_output_ptr(): number;
  latech_output_len(): number;
  latech_binary_ptr(): number;
  latech_binary_len(): number;
  latech_reset(): void;
  latech_compile_pdf_font_abi_version?(): number;
  latech_compile_pdf_source_abi_version?(): number;
}
interface FontExports extends NativeExports {
  latech_font_abi_version(): number;
  latech_max_font_bytes(): number;
  latech_font_begin(length: number): number;
  latech_font_input_ptr(): number;
  latech_font_commit(): number;
  latech_font_release(id: number): number;
}
interface SourcePdfExports extends NativeExports {
  latech_source_abi_version(): number;
  latech_max_source_input_len(): number;
  latech_source_input_begin(length: number): number;
  latech_source_input_ptr(): number;
  latech_source_code_limits_abi_version?(): number;
  latech_source_input_mode_abi_version?(): number;
  latech_source_biber_abi_version?(): number;
  latech_source_interaction_abi_version?(): number;
  latech_source_capture_interaction_abi_version?(): number;
  latech_source_dvips_maps_abi_version?(): number;
}
interface SourceFormatExports extends SourcePdfExports {
  latech_source_format_abi_version(): number;
  latech_source_format_release(id: number): number;
}
interface SourceFormatUploadExports extends SourceFormatExports {
  latech_source_format_upload_abi_version(): number;
  latech_max_source_format_input_len(): number;
  latech_source_format_input_begin(length: number): number;
}
type SourceUploadPlan =
  | { kind: "job"; native: SourcePdfExports; retainedBytes?: number }
  | { kind: "largeFormat"; native: SourceFormatUploadExports };
interface SourceByteRange { offset: number; byteLength: number }
interface SourceInputPart extends SourceByteRange { label: string; data: string | Uint8Array }
interface SourceInput {
  begin(length: number): number;
  pointer(): number;
  maxBytes: number;
  byteLength: number;
  parts: SourceInputPart[];
}
type LoadedFontResult = Omit<LoadedFont, "disposed" | "dispose"> & { id: number };
/** A number is the byte length of a text at the end of the binary buffer. */
type DetachedMath = { sourceMap: SourceMap; svg?: string | number; mathml: string | number };
type Envelope<T> = { ok: true; result: T } | { ok: false; error: EngineError };
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });
/** Keeps a byte order mark, which can start a name in the middle of a source. */
const tableDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
const MAX_OUTPUT = 33_554_432;
const MAX_FORMAT_OUTPUT = 96 * 1024 * 1024;
const MAX_SOURCE_FILES = 1024;
const MAX_SOURCE_ROOTS = 64;
const MAX_SOURCE_DVIPS_MAPS = 16;
const MAX_RESOURCE_BINDINGS = 256;
const MAX_MANAGED_OUTPUTS = 256;
const MAX_SOURCE_TOKENS = 160_000_000;
const MAX_FORMAT_TOKENS = 512_000_000;
const DEFAULT_WASM = new URL("../latech_wasm.wasm", import.meta.url);
const MATH_WASM = new URL("../latech_math.wasm", import.meta.url);
const ANALYSIS_WASM = new URL("../latech_analysis.wasm", import.meta.url);
const exportedFunctions = [
  "latech_abi_version", "latech_max_input_len", "latech_input_begin", "latech_input_ptr",
  "latech_execute", "latech_output_ptr", "latech_output_len", "latech_binary_ptr",
  "latech_binary_len", "latech_reset",
] as const;
const fontExportedFunctions = [
  "latech_font_abi_version", "latech_max_font_bytes", "latech_font_begin",
  "latech_font_input_ptr", "latech_font_commit", "latech_font_release",
] as const;
const sourcePdfExportedFunctions = [
  "latech_source_abi_version", "latech_max_source_input_len",
  "latech_source_input_begin", "latech_source_input_ptr",
] as const;
const sourceProjectFields = [
  "source", "path", "files", "binaryFiles", "searchRoots", "managedOutputs", "maxTokens", "codeLimits", "clock",
] as const;
const sourceFormatRequestFields = [...sourceProjectFields, "inputMode", "pdftexCompat", "outputPath", "interaction"] as const;
const sourceJobFields = [...sourceProjectFields, "inputMode", "rerun", "maxPasses", "bibtex", "biber", "interaction"] as const;
const sourcePdfJobFields = [...sourceJobFields, "fontMap", "encodings", "unicodeMap", "backend", "psHeaders", "eps", "dvipsMaps", "paper"] as const;
const sourcePaperFields = ["widthSp", "heightSp", "offsetXSp", "offsetYSp"] as const;

function objectOptions(value: unknown, fields: readonly string[]): Record<string, unknown> {
  if (value === undefined) return {};
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new TypeError("Options must be an object");
  }
  const object = value as Record<string, unknown>;
  for (const key of Object.keys(object)) {
    if (!fields.includes(key)) throw new TypeError(`Unsupported option ${JSON.stringify(key)}`);
  }
  return object;
}
function optionalBoolean(options: Record<string, unknown>, key: string): boolean | undefined {
  const value = options[key];
  if (value !== undefined && typeof value !== "boolean") throw new TypeError(`${key} must be a boolean`);
  return value;
}
function stringRecord(value: unknown, label: string, maxEntries = Infinity): Record<string, string> | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new TypeError(`${label} must be an object of strings`);
  }
  const entries = Object.entries(value);
  if (entries.length > maxEntries) {
    throw new ParseError({ code: "inputLimit", message: `${label} exceeds the ${maxEntries} binding limit`, notes: [] });
  }
  for (const [key, item] of entries) {
    if (typeof item !== "string") throw new TypeError(`${label}[${JSON.stringify(key)}] must be a string`);
  }
  return Object.fromEntries(entries) as Record<string, string>;
}
type BinaryFileEntry = [string, Uint8Array];
function binaryEntries(value: unknown): BinaryFileEntry[] | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new TypeError("binaryFiles must be an object of Uint8Array values");
  }
  const entries = Object.entries(value).sort(([left], [right]) => virtualKeyOrder(left, right));
  if (entries.length > 1024) throw new TypeError("binaryFiles exceeds the 1024 file limit");
  for (const [key, item] of entries) {
    virtualPath(key);
    if (!(item instanceof Uint8Array)) throw new TypeError(`binaryFiles[${JSON.stringify(key)}] must be a Uint8Array`);
  }
  return entries as BinaryFileEntry[];
}
function binaryRecord(entries: BinaryFileEntry[] | undefined): Record<string, number[]> | undefined {
  if (entries === undefined) return undefined;
  let remaining = 1_048_576;
  for (const [, item] of entries) {
    if (item.byteLength > remaining) throw new ParseError({ code: "inputLimit", message: "Binary files exceed the 1 MiB decoded input limit", notes: [] });
    remaining -= item.byteLength;
  }
  return Object.fromEntries(entries.map(([key, item]) => [key, Array.from(item)]));
}
function compilePdfUploadNative(native: NativeExports): SourcePdfExports | undefined {
  if (typeof native.latech_compile_pdf_source_abi_version !== "function"
      || native.latech_compile_pdf_source_abi_version() !== 1
      || !sourcePdfExportedFunctions.every(name => typeof (native as unknown as Record<string, unknown>)[name] === "function")) return undefined;
  const source = native as SourcePdfExports;
  return source.latech_source_abi_version() === 1 ? source : undefined;
}
function jobClock(value: unknown): JobClock {
  if (value === undefined) {
    const now = new Date();
    return { year: now.getFullYear(), month: now.getMonth() + 1, day: now.getDate(), time: now.getHours() * 60 + now.getMinutes(),
      second: now.getSeconds(), utcOffsetMinutes: -now.getTimezoneOffset() };
  }
  const clock = objectOptions(value, ["year", "month", "day", "time", "second", "utcOffsetMinutes"]);
  for (const key of ["year", "month", "day", "time"]) {
    if (typeof clock[key] !== "number" || !Number.isSafeInteger(clock[key])) throw new TypeError(`clock.${key} must be an integer`);
  }
  const { year, month, day, time } = clock as unknown as JobClock;
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const days = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
  if (year < 1 || year > 9999 || month < 1 || month > 12 || day < 1 || day > days[month - 1]! || time < 0 || time > 1439) {
    throw new TypeError("clock must contain a valid Gregorian date and time in 0..1439");
  }
  if ("second" in clock || "utcOffsetMinutes" in clock) {
    const { second, utcOffsetMinutes } = clock;
    if (typeof second !== "number" || !Number.isInteger(second) || second < 0 || second > 59 ||
        typeof utcOffsetMinutes !== "number" || !Number.isInteger(utcOffsetMinutes) || Math.abs(utcOffsetMinutes) > 1439) {
      throw new TypeError("clock requires second in 0..59 and utcOffsetMinutes in -1439..1439 together");
    }
    return { year, month, day, time, second, utcOffsetMinutes };
  }
  return { year, month, day, time };
}
function requestLimit(maxInput: number): ParseError {
  return new ParseError({ code: "inputLimit", message: `Request exceeds the ${maxInput} byte bridge limit`, notes: [] });
}
function checkSourceMetadata(request: Record<string, unknown>, maxInput: number): void {
  // A lower bound before stringify. Escaping and UTF-8 are checked after serialization.
  let size = 0;
  const count = (value: unknown) => {
    if (typeof value === "string") size += value.length + 2;
    else if (Array.isArray(value)) {
      size += value.length + 1;
      if (size > maxInput) throw requestLimit(maxInput);
      for (const item of value) count(item);
    } else if (value !== null && typeof value === "object") {
      for (const [key, item] of Object.entries(value)) {
        if (item === undefined) continue;
        size += key.length + 3;
        count(item);
      }
    } else size += 1;
    if (size > maxInput) throw requestLimit(maxInput);
  };
  count(request);
}
function sourceUtf8Length(value: string, label: string, available: number): number {
  let length = value.length;
  // Every UTF-16 code unit contributes at least one UTF-8 byte.
  if (length > available) return length;
  const first = value.search(/[^\x00-\x7f]/);
  if (first < 0) return length;
  for (let index = first; index < value.length && length <= available; index++) {
    const code = value.charCodeAt(index);
    if (code < 0x80) continue;
    if (code < 0x800) length++;
    else if (code < 0xd800 || code > 0xdfff) length += 2;
    else {
      const next = value.charCodeAt(index + 1);
      if (code > 0xdbff || !(next >= 0xdc00 && next <= 0xdfff)) {
        throw new TypeError(`${label} must contain valid Unicode text`);
      }
      length += 2;
      index++;
    }
  }
  return length;
}
function sourceStringList(value: unknown, label: string, maxItems: number): string[] | undefined {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) throw new TypeError(`${label} must be an array of strings`);
  const length = value.length;
  if (length > maxItems) throw new ParseError({ code: "inputLimit", message: `${label} exceeds the ${maxItems} item limit`, notes: [] });
  const strings: string[] = [];
  for (let index = 0; index < length; index++) {
    const item: unknown = value[index];
    if (typeof item !== "string") throw new TypeError(`${label}[${index}] must be a string`);
    strings.push(item);
  }
  return strings;
}
function sourceFileRecord(value: unknown, label: string): Record<string, unknown> {
  if (value === undefined) return {};
  if (value === null || typeof value !== "object" || Array.isArray(value)) throw new TypeError(`${label} must be an object`);
  return value as Record<string, unknown>;
}
function sourcePaper(value: unknown): SourcePdfPaper | undefined {
  if (value === undefined) return undefined;
  const checked = objectOptions(value, sourcePaperFields);
  const paper: SourcePdfPaper = {};
  for (const name of sourcePaperFields) {
    const setting = checked[name];
    if (setting === undefined) continue;
    if (typeof setting !== "number" || !Number.isSafeInteger(setting)) throw new TypeError(`paper.${name} must be an integer`);
    paper[name] = setting;
  }
  return paper;
}
function supportsSourceFormat(native: SourcePdfExports): native is SourceFormatExports {
  return "latech_source_format_abi_version" in native && typeof native.latech_source_format_abi_version === "function"
    && "latech_source_format_release" in native && typeof native.latech_source_format_release === "function"
    && native.latech_source_format_abi_version() === 1;
}

function supportsSourceFormatUpload(native: SourceFormatExports): native is SourceFormatUploadExports {
  return "latech_source_format_upload_abi_version" in native && typeof native.latech_source_format_upload_abi_version === "function"
    && "latech_max_source_format_input_len" in native && typeof native.latech_max_source_format_input_len === "function"
    && "latech_source_format_input_begin" in native && typeof native.latech_source_format_input_begin === "function"
    && native.latech_source_format_upload_abi_version() === 1;
}

function supportsSourceCodeLimits(native: SourcePdfExports): boolean {
  return typeof native.latech_source_code_limits_abi_version === "function"
    && native.latech_source_code_limits_abi_version() === 1;
}

function supportsSourceInputMode(native: SourcePdfExports): boolean {
  return typeof native.latech_source_input_mode_abi_version === "function"
    && native.latech_source_input_mode_abi_version() === 1;
}

function supportsSourceBiber(native: SourcePdfExports): boolean {
  return typeof native.latech_source_biber_abi_version === "function"
    && native.latech_source_biber_abi_version() === 1;
}

function supportsSourceInteraction(native: SourcePdfExports): boolean {
  return typeof native.latech_source_interaction_abi_version === "function"
    && native.latech_source_interaction_abi_version() === 1;
}

function supportsSourceCaptureInteraction(native: SourcePdfExports): boolean {
  return typeof native.latech_source_capture_interaction_abi_version === "function"
    && native.latech_source_capture_interaction_abi_version() === 1;
}

function supportsSourceDvipsMaps(native: SourcePdfExports): boolean {
  return typeof native.latech_source_dvips_maps_abi_version === "function"
    && native.latech_source_dvips_maps_abi_version() === 1;
}

function sourceUpload(plan: SourceUploadPlan) {
  const native = plan.native;
  const maxBytes = plan.kind === "job" ? native.latech_max_source_input_len() : plan.native.latech_max_source_format_input_len();
  if (!Number.isInteger(maxBytes) || maxBytes <= 0) throw new Error("Invalid Latech source input limit");
  const retainedBytes = plan.kind === "job" ? plan.retainedBytes ?? 0 : 0;
  const input: SourceInput = {
    begin: plan.kind === "job" ? native.latech_source_input_begin : plan.native.latech_source_format_input_begin,
    pointer: native.latech_source_input_ptr,
    maxBytes, byteLength: 0, parts: [],
  };
  function add(value: unknown, label: string, allowText = false): SourceByteRange {
    const remaining = maxBytes - retainedBytes - input.byteLength;
    let data: string | Uint8Array;
    let byteLength: number;
    if (allowText && typeof value === "string") {
      data = value;
      byteLength = sourceUtf8Length(value, label, remaining);
    } else if (value instanceof Uint8Array) {
      // Capture the exact view, including subarray offsets and Node Buffer views.
      data = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      byteLength = data.byteLength;
    } else {
      throw new TypeError(`${label} must be ${allowText ? "a string or a Uint8Array" : "a Uint8Array"}`);
    }
    if (byteLength > remaining) {
      const kind = plan.kind === "job" ? "job" : "retained format";
      throw new ParseError({ code: "inputLimit", message: `Source inputs exceed the ${maxBytes} byte ${kind} limit at ${label}`, notes: [] });
    }
    const offset = input.byteLength;
    input.byteLength += byteLength;
    if (byteLength > 0) input.parts.push({ offset, byteLength, label, data });
    return { offset, byteLength };
  }
  function finish(manifest: Record<string, unknown>) {
    checkSourceMetadata(manifest, native.latech_max_input_len());
    // Both native begin calls can grow memory or invalidate an earlier range.
    const memory = native.memory.buffer;
    for (const part of input.parts) {
      if (typeof part.data === "string") continue;
      if (part.data.byteLength !== part.byteLength) throw new TypeError(`${part.label} became detached or resized`);
      if (part.data.buffer === memory) part.data = new Uint8Array(part.data);
    }
    return { manifest, input };
  }
  return { add, finish };
}

function virtualPath(value: string): string {
  if (value.includes("\0") || value.length === 0) {
    throw new ParseError({ code: "files", message: "input path must be nonempty and contain no NUL", notes: [] });
  }
  const parts: string[] = [];
  for (const part of value.replaceAll("\\", "/").split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (parts.length === 0) {
        throw new ParseError({ code: "files", message: "input path escapes the virtual project root", notes: [] });
      }
      parts.pop();
      continue;
    }
    parts.push(part);
  }
  if (parts.length === 0) throw new ParseError({ code: "files", message: "input path has no filename", notes: [] });
  return parts.join("/");
}
function quotedPath(path: string): string {
  let result = '"';
  for (const character of path) {
    const code = character.codePointAt(0)!;
    if (character === '"') result += '\\"';
    else if (character === "\\") result += "\\\\";
    else if (character === "\t") result += "\\t";
    else if (character === "\r") result += "\\r";
    else if (character === "\n") result += "\\n";
    else if (character === "\0") result += "\\0";
    else if (code < 0x20 || (code >= 0x7f && code <= 0xa0)) result += `\\u{${code.toString(16)}}`;
    else result += character;
  }
  return result + '"';
}
function virtualKeyOrder(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}
function registerVirtualInput(supplied: Map<string, boolean>, name: string, canManage: boolean): string {
  const path = virtualPath(name);
  if (supplied.has(path)) {
    throw new ParseError({ code: "files", message: `Duplicate virtual input path ${quotedPath(path)}`, notes: [] });
  }
  supplied.set(path, canManage);
  return path;
}
function checkedMainPath(value: unknown, fallback: string): string {
  if (value !== undefined && typeof value !== "string") throw new TypeError("path must be a string");
  return virtualPath(value ?? fallback);
}
function checkedTokenBudget(value: unknown, limit: number): number | undefined {
  if (value !== undefined && (typeof value !== "number" || !Number.isSafeInteger(value) || value < 1 || value > limit)) {
    throw new TypeError(`maxTokens must be an integer in 1..${limit}`);
  }
  return value as number | undefined;
}
function checkedCodeLimits(value: unknown): SourceCodeLimits | undefined {
  if (value === undefined) return undefined;
  if (value !== "native" && value !== "tex82" && value !== "etex") {
    throw new TypeError('codeLimits must be "native", "tex82", or "etex"');
  }
  return value;
}
function checkedSourceInputMode(value: unknown): "unicode" | "classic-bytes" | undefined {
  if (value === undefined) return undefined;
  if (value !== "unicode" && value !== "classic-bytes") {
    throw new TypeError('inputMode must be "unicode" or "classic-bytes"');
  }
  return value;
}
function checkedInteraction(value: unknown): "nonstopmode" | "scrollmode" | undefined {
  if (value === undefined) return undefined;
  if (value !== "nonstopmode" && value !== "scrollmode") {
    throw new TypeError('interaction must be "nonstopmode" or "scrollmode"');
  }
  return value;
}
function withLtfExtension(path: string): string {
  const slash = path.lastIndexOf("/");
  const file = path.slice(slash + 1);
  if (!file || file === "." || file === "..") return path;
  let prefix = path;
  const extensionDot = file.lastIndexOf(".");
  if (extensionDot > 0) {
    prefix = path.slice(0, path.length - (file.length - extensionDot - 1));
  }
  const prefixSlash = prefix.lastIndexOf("/");
  const prefixDirectory = prefixSlash < 0 ? "" : prefix.slice(0, prefixSlash + 1);
  const prefixFile = prefix.slice(prefixSlash + 1);
  if (!prefixFile || prefixFile === "." || prefixFile === "..") return prefix;
  const stemDot = prefixFile.lastIndexOf(".");
  const stem = stemDot > 0 ? prefixFile.slice(0, stemDot) : prefixFile;
  return `${prefixDirectory}${stem}.ltf`;
}
function checkedSearchRoots(value: unknown): string[] | undefined {
  const roots = sourceStringList(value, "searchRoots", MAX_SOURCE_ROOTS);
  if (roots === undefined) return undefined;
  for (const root of roots) {
    if (root !== "." && root !== "/") virtualPath(root);
  }
  return roots;
}
function checkedManagedOutputs(value: unknown, supplied: Map<string, boolean>): string[] | undefined {
  const outputs = sourceStringList(value, "managedOutputs", MAX_MANAGED_OUTPUTS);
  if (outputs === undefined) return undefined;
  for (const output of outputs) {
    const path = virtualPath(output);
    if (supplied.get(path) === false) {
      throw new ParseError({ code: "files", message: `Managed output ${quotedPath(path)} refers to a protected input`, notes: [] });
    }
  }
  return outputs;
}
type SourceProjectMetadata = {
  path: unknown;
  source: unknown;
  files: Record<string, unknown>;
  binaryFiles: Record<string, unknown>;
  textPaths: string[];
  binaryPaths: string[];
  searchRoots: string[] | undefined;
  managedOutputs: string[] | undefined;
  maxTokens: number | undefined;
  clock: JobClock;
};
function sourceProjectMetadata(
  checked: Record<string, unknown>,
  formatPath: string,
  mainPath: string,
  maxTokens: number | undefined,
): SourceProjectMetadata {
  const files = sourceFileRecord(checked.files, "files");
  const binaryFiles = sourceFileRecord(checked.binaryFiles, "binaryFiles");
  const textPaths = Object.keys(files).sort(virtualKeyOrder);
  const binaryPaths = Object.keys(binaryFiles).sort(virtualKeyOrder);
  if (textPaths.length + binaryPaths.length > MAX_SOURCE_FILES) {
    throw new ParseError({ code: "inputLimit", message: `Source projects are limited to ${MAX_SOURCE_FILES} virtual input files`, notes: [] });
  }
  const clock = jobClock(checked.clock);
  const supplied = new Map<string, boolean>();
  registerVirtualInput(supplied, formatPath, false);
  registerVirtualInput(supplied, mainPath, false);
  for (const name of textPaths) registerVirtualInput(supplied, name, true);
  for (const name of binaryPaths) registerVirtualInput(supplied, name, false);
  const searchRoots = checkedSearchRoots(checked.searchRoots);
  const managedOutputs = checkedManagedOutputs(checked.managedOutputs, supplied);
  return {
    path: checked.path,
    source: checked.source,
    files,
    binaryFiles,
    textPaths,
    binaryPaths,
    searchRoots,
    managedOutputs,
    maxTokens,
    clock,
  };
}
function addSourceProject(project: SourceProjectMetadata, add: ReturnType<typeof sourceUpload>["add"]) {
  return {
    path: project.path,
    source: add(project.source, "source", true),
    files: Object.fromEntries(project.textPaths.map(name => [name, add(project.files[name], name, true)])),
    binaryFiles: Object.fromEntries(project.binaryPaths.map(name => [name, add(project.binaryFiles[name], name)])),
    searchRoots: project.searchRoots,
    managedOutputs: project.managedOutputs,
    maxTokens: project.maxTokens,
    clock: project.clock,
  };
}
function sourceFormatOptions(value: unknown) {
  const compiled = typeof value === "object" && value !== null
    && "inputMode" in value && "tokenCount" in value && "sourceMap" in value;
  const format = objectOptions(value, compiled ? ["path", "bytes", "inputMode", "codeLimits", "tokenCount", "diagnostics", "sourceMap"] : ["path", "bytes"]);
  const path = format.path;
  if (typeof path !== "string") throw new TypeError("format.path must be a string");
  return { path: virtualPath(path), bytes: format.bytes };
}

function sourceFormatPlan(request: unknown, native: SourcePdfExports) {
  const checked = objectOptions(request, sourceFormatRequestFields);
  const { outputPath } = checked;
  const inputMode = checkedSourceInputMode(checked.inputMode);
  const pdftexCompat = optionalBoolean(checked, "pdftexCompat");
  if (pdftexCompat && inputMode === "unicode") throw new TypeError('pdftexCompat requires "classic-bytes" input');
  const codeLimits = checkedCodeLimits(checked.codeLimits);
  if (codeLimits !== undefined && !supportsSourceCodeLimits(native)) {
    throw new ParseError({ code: "sourceCodeLimitsUnavailable", message: "This Latech WASM module cannot select source code limits", notes: [] });
  }
  const maxTokens = checkedTokenBudget(checked.maxTokens, MAX_FORMAT_TOKENS);
  const mainPath = checkedMainPath(checked.path, "init.tex");
  if (outputPath !== undefined && typeof outputPath !== "string") throw new TypeError("outputPath must be a string");
  const formatPath = virtualPath(outputPath === undefined ? withLtfExtension(mainPath) : outputPath);
  const project = sourceProjectMetadata(checked, formatPath, mainPath, maxTokens);
  const interaction = checkedInteraction(checked.interaction);
  if (interaction !== undefined && !supportsSourceCaptureInteraction(native)) {
    throw new ParseError({ code: "sourceCaptureInteractionUnavailable", message: "This Latech WASM module cannot enable TeX error recovery during format capture", notes: [] });
  }
  const { add, finish } = sourceUpload({ kind: "job", native });
  return finish({
    operation: "makeSourceFormat",
    ...addSourceProject(project, add),
    inputMode, pdftexCompat, outputPath, codeLimits, interaction,
  });
}

function resourceTargets(value: unknown, label: string): Record<string, string> | undefined {
  const bindings = stringRecord(value, label, MAX_RESOURCE_BINDINGS);
  if (bindings === undefined) return undefined;
  const names = Object.keys(bindings).sort(virtualKeyOrder);
  for (const name of names) {
    if (name.length === 0) {
      throw new ParseError({ code: "options", message: `${label} binding names must be nonempty`, notes: [] });
    }
  }
  for (const name of names) virtualPath(bindings[name]!);
  return bindings;
}
function checkedDvipsMaps(value: unknown): string[] | undefined {
  const maps = sourceStringList(value, "dvipsMaps", MAX_SOURCE_DVIPS_MAPS);
  if (maps === undefined) return undefined;
  for (const map of maps) virtualPath(map);
  return maps;
}
function sourcePaintOptions(checked: Record<string, unknown>) {
  const paper = sourcePaper(checked.paper);
  const fontMap = resourceTargets(checked.fontMap, "fontMap");
  const encodings = resourceTargets(checked.encodings, "encodings");
  const unicodeMap = resourceTargets(checked.unicodeMap, "unicodeMap");
  const psHeaders = resourceTargets(checked.psHeaders, "psHeaders");
  const eps = resourceTargets(checked.eps, "eps");
  const dvipsMaps = checkedDvipsMaps(checked.dvipsMaps);
  const backend = checked.backend;
  if (backend !== undefined && backend !== "native" && backend !== "dvips") throw new TypeError('backend must be "native" or "dvips"');
  if (backend !== "dvips") {
    for (const name of ["psHeaders", "eps"]) {
      if (checked[name] !== undefined) {
        throw new ParseError({ code: "options", message: `${name} requires the dvips backend`, notes: [] });
      }
    }
  }
  return { fontMap, encodings, unicodeMap, backend, psHeaders, eps, dvipsMaps, paper };
}
type SourceOperation = "compileSourcePdf" | "compileSourceDvi";
interface RetainedFormat { id: number; jobBytes: number; path: string }
function sourceJobPlan(operation: SourceOperation, request: unknown, native: SourcePdfExports, retained?: RetainedFormat) {
  const fields = operation === "compileSourceDvi" ? sourceJobFields : sourcePdfJobFields;
  const checked = objectOptions(request, retained ? fields : [...fields, "format"]);
  const mainPath = checkedMainPath(checked.path, "main.tex");
  const format = retained?.id ?? sourceFormatOptions(checked.format);
  const formatPath = typeof format === "number" ? retained!.path : format.path;
  const maxPasses = checked.maxPasses;
  if (maxPasses !== undefined && (typeof maxPasses !== "number" || !Number.isInteger(maxPasses) || maxPasses < 2 || maxPasses > 16)) {
    throw new TypeError("maxPasses must be an integer in 2..16");
  }
  const maxTokens = checkedTokenBudget(checked.maxTokens, MAX_SOURCE_TOKENS);
  const codeLimits = checkedCodeLimits(checked.codeLimits);
  if (codeLimits !== undefined && !supportsSourceCodeLimits(native)) {
    throw new ParseError({ code: "sourceCodeLimitsUnavailable", message: "This Latech WASM module cannot select source code limits", notes: [] });
  }
  const inputMode = checkedSourceInputMode(checked.inputMode);
  if (inputMode !== undefined && !supportsSourceInputMode(native)) {
    throw new ParseError({ code: "sourceInputModeUnavailable", message: "This Latech WASM module cannot assert the saved source input mode", notes: [] });
  }
  const paint = operation === "compileSourcePdf" ? sourcePaintOptions(checked) : undefined;
  if (paint?.dvipsMaps !== undefined && !supportsSourceDvipsMaps(native)) {
    throw new ParseError({ code: "sourceDvipsMapsUnavailable", message: "This Latech WASM module cannot load explicit dvips map files", notes: [] });
  }
  const project = sourceProjectMetadata(checked, formatPath, mainPath, maxTokens);
  const rerun = optionalBoolean(checked, "rerun");
  const bibtex = optionalBoolean(checked, "bibtex");
  const biber = optionalBoolean(checked, "biber");
  if (bibtex && biber) {
    throw new ParseError({ code: "options", message: "bibtex and biber are mutually exclusive", notes: [] });
  }
  if (biber && !supportsSourceBiber(native)) {
    throw new ParseError({ code: "sourceBiberUnavailable", message: "This Latech WASM module cannot run BibLaTeX/Biber source passes", notes: [] });
  }
  const interaction = checkedInteraction(checked.interaction);
  if (interaction !== undefined && !supportsSourceInteraction(native)) {
    throw new ParseError({ code: "sourceInteractionUnavailable", message: "This Latech WASM module cannot enable TeX source error recovery", notes: [] });
  }
  const { add, finish } = sourceUpload({kind: "job", native, retainedBytes: retained?.jobBytes ?? 0});
  return finish({
    operation,
    format: typeof format === "number" ? format : { path: format.path, ...add(format.bytes, "format.bytes") },
    ...addSourceProject(project, add),
    ...(paint ?? {}),
    rerun,
    maxPasses,
    bibtex,
    biber,
    interaction,
    codeLimits,
    inputMode,
  });
}
function mathOptions(options: Record<string, unknown>): MathOptions {
  const result: MathOptions = {};
  const displayMode = optionalBoolean(options, "displayMode");
  const macros = stringRecord(options.macros, "macros");
  if (displayMode !== undefined) result.displayMode = displayMode;
  if (macros !== undefined) result.macros = macros;
  return result;
}
function rasterOptions(options: Record<string, unknown>): RasterGlyphOptions {
  if (options.pixelsPerEm !== undefined && (typeof options.pixelsPerEm !== "number" || !Number.isFinite(options.pixelsPerEm))) throw new TypeError("pixelsPerEm must be a finite number");
  if (options.subpixelRows !== undefined && (typeof options.subpixelRows !== "number" || !Number.isInteger(options.subpixelRows))) throw new TypeError("subpixelRows must be an integer");
  if (options.color !== undefined && (!Array.isArray(options.color) || options.color.length !== 4 || !options.color.every(c => typeof c === "number" && Number.isInteger(c) && c >= 0 && c <= 255))) throw new TypeError("color must contain four byte channels");
  const result: RasterGlyphOptions = {};
  if (options.pixelsPerEm !== undefined) result.pixelsPerEm = options.pixelsPerEm as number;
  if (options.color !== undefined) {
    const color = options.color as number[];
    result.color = [color[0]!, color[1]!, color[2]!, color[3]!];
  }
  if (options.subpixelRows !== undefined) result.subpixelRows = options.subpixelRows as number;
  return result;
}
function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[character]!);
}

/** Strings by request, in two generations. A full generation replaces the
 * older one, so recently used strings stay and size has a fixed bound. */
class StringCache {
  static readonly maxKey = 4096;
  static readonly #maxGeneration = 2 * 1024 * 1024;
  #recent = new Map<string, string>();
  #older = new Map<string, string>();
  #size = 0;

  get(key: string): string | undefined {
    const recent = this.#recent.get(key);
    if (recent !== undefined) return recent;
    const older = this.#older.get(key);
    if (older !== undefined) this.set(key, older);
    return older;
  }

  set(key: string, value: string): void {
    const size = key.length + value.length;
    if (key.length > StringCache.maxKey || size > StringCache.#maxGeneration / 8) return;
    if (this.#size + size > StringCache.#maxGeneration) {
      this.#older = this.#recent;
      this.#recent = new Map();
      this.#size = 0;
    }
    this.#recent.set(key, value);
    this.#size += size;
  }

  clear(): void {
    this.#recent.clear();
    this.#older.clear();
    this.#size = 0;
  }
}

const TEXT_DISPLAY = 1;
const TEXT_SVG = 2;
const TEXT_MATHML = 4;
const loneSurrogate = /\p{Surrogate}/u;

/** One isolated, synchronous native engine. Create another instance for another worker. */
export class LatechMath {
  private readonly native: NativeExports;
  private readonly sourceNative: SourcePdfExports | undefined;
  private readonly sourceDviNative: SourcePdfExports | undefined;
  private readonly sourceCaptureNative: SourcePdfExports | undefined;
  private readonly sourceFormatNative: SourceFormatExports | undefined;
  private readonly sourceFormatUpload: SourceFormatUploadExports | undefined;
  #bootstrapNames: string[] = [];
  #mathCommands: string[] = [];
  readonly #analysisNative: AnalysisExports | undefined;
  #analysisTables: AnalysisTables | undefined;
  readonly #analysisNames: NameTable = { epoch: 0, names: [] };
  readonly #rendered = new StringCache();
  private busy = false;
  private disposed = false;
  private readonly fonts = new WeakMap<LoadedFont, { id: number }>();

  constructor(instance: WebAssembly.Instance) {
    const exports = instance.exports;
    if (!(exports.memory instanceof WebAssembly.Memory) || exportedFunctions.some((name) => typeof exports[name] !== "function")) {
      throw new TypeError("WASM module does not expose the Latech ABI");
    }
    this.native = exports as unknown as NativeExports;
    if (this.native.latech_abi_version() !== 1) throw new Error("Unsupported Latech WASM ABI version");
    if (supportsPackedAnalysis(this.native)) this.#analysisNative = this.native;
    const sourceNative = this.native as SourcePdfExports;
    if (sourcePdfExportedFunctions.every(name => typeof sourceNative[name] === "function") && sourceNative.latech_source_abi_version() === 1) {
      this.sourceNative = sourceNative;
      if (typeof exports.latech_source_dvi_abi_version === "function" && exports.latech_source_dvi_abi_version() === 1) {
        this.sourceDviNative = sourceNative;
      }
      if (typeof exports.latech_source_capture_abi_version === "function" && exports.latech_source_capture_abi_version() === 1) {
        this.sourceCaptureNative = sourceNative;
      }
      if (supportsSourceFormat(sourceNative)) {
        this.sourceFormatNative = sourceNative;
        if (supportsSourceFormatUpload(sourceNative)) this.sourceFormatUpload = sourceNative;
      }
    }
  }

  /** Whether this WASM module supports the optional source-format PDF ABI. */
  get supportsSourcePdf(): boolean { return this.sourceNative !== undefined; }
  get supportsSourceDvi(): boolean { return this.sourceDviNative !== undefined; }
  get supportsSourceFormatCapture(): boolean { return this.sourceCaptureNative !== undefined; }
  get supportsSourceFormatHandles(): boolean { return this.sourceFormatNative !== undefined; }
  get supportsSourceCodeLimits(): boolean { return this.sourceNative !== undefined && supportsSourceCodeLimits(this.sourceNative); }
  get supportsSourceInputMode(): boolean { return this.sourceNative !== undefined && supportsSourceInputMode(this.sourceNative); }
  get supportsSourceBiber(): boolean { return this.sourceNative !== undefined && supportsSourceBiber(this.sourceNative); }
  get supportsSourceInteraction(): boolean { return this.sourceNative !== undefined && supportsSourceInteraction(this.sourceNative); }
  get supportsSourceCaptureInteraction(): boolean { return this.sourceCaptureNative !== undefined && supportsSourceCaptureInteraction(this.sourceCaptureNative); }
  get supportsSourceDvipsMaps(): boolean { return this.sourceNative !== undefined && supportsSourceDvipsMaps(this.sourceNative); }
  get supportsCompilePdfSourceUpload(): boolean { return compilePdfUploadNative(this.native) !== undefined; }

  private bytes(pointer: number, length: number, limit: number): Uint8Array {
    const buffer = this.native.memory.buffer;
    // wasm32 pointers may appear as signed i32 in JavaScript.
    const offset = pointer >>> 0;
    if (!Number.isInteger(length) || length < 0 || length > limit || offset + length > buffer.byteLength) {
      throw new Error("Invalid Latech WASM memory range");
    }
    return new Uint8Array(buffer, offset, length);
  }

  private run<T>(operation: () => T): T {
    if (this.disposed) throw new Error("This Latech engine has been disposed");
    if (this.busy) throw new Error("A Latech instance cannot execute overlapping requests");
    this.busy = true;
    try {
      return operation();
    } catch (error) {
      if (error instanceof WebAssembly.RuntimeError) {
        this.disposed = true;
        throw new Error("The native Latech engine trapped; create a new instance before continuing", { cause: error });
      }
      throw error;
    } finally {
      this.busy = false;
    }
  }

  #readResponse<T>(binaryLimit = MAX_OUTPUT): { result: T; binary: Uint8Array } {
    const output = this.bytes(this.native.latech_output_ptr(), this.native.latech_output_len(), MAX_OUTPUT);
    const envelope = JSON.parse(decoder.decode(output)) as Envelope<T>;
    if (envelope.ok === false) throw new ParseError(envelope.error);
    if (envelope.ok !== true || !("result" in envelope)) throw new Error("Invalid Latech WASM response");
    const binary = this.bytes(this.native.latech_binary_ptr(), this.native.latech_binary_len(), binaryLimit);
    return { result: envelope.result, binary };
  }

  private response<T>(binaryLimit = MAX_OUTPUT): { result: T; binary: Uint8Array } {
    const { result, binary } = this.#readResponse<T>(binaryLimit);
    return { result, binary: binary.slice() };
  }

  private executeRequest<T>(request: Record<string, unknown>, sourceInput?: SourceInput): { result: T; binary: Uint8Array } {
    const maxInput = this.native.latech_max_input_len();
    const json = JSON.stringify(request);
    if (json.length > maxInput) throw requestLimit(maxInput);
    const encoded = encoder.encode(json);
    if (encoded.byteLength > maxInput) throw requestLimit(maxInput);
    if (this.native.latech_input_begin(encoded.byteLength) !== 1) throw new Error("Could not allocate the Latech request buffer");
    if (sourceInput) {
      const { begin, pointer, byteLength, maxBytes, parts } = sourceInput;
      if (begin(byteLength) !== 1) return this.response<T>();
      const upload = this.bytes(pointer(), byteLength, maxBytes);
      for (const part of parts) {
        if (typeof part.data === "string") {
          encoder.encodeInto(part.data, upload.subarray(part.offset, part.offset + part.byteLength));
        } else {
          upload.set(part.data, part.offset);
        }
      }
    }
    this.bytes(this.native.latech_input_ptr(), encoded.byteLength, maxInput).set(encoded);
    if (request.operation === "analyze" && typeof this.native.latech_execute_analysis_v2 === "function") {
      this.native.latech_execute_analysis_v2(this.#mathCommands.length);
      const { result, binary } = this.#readResponse<T & PackedAnalysisV2>();
      if (result.mathCommands.length) this.#mathCommands = result.mathCommands.slice();
      else result.mathCommands = this.#mathCommands.slice();
      return { result: unpackAnalysis(result, binary), binary: new Uint8Array() };
    }
    if (request.operation === "analyze" && typeof this.native.latech_execute_analysis_v1 === "function") {
      this.native.latech_execute_analysis_v1();
      const { result, binary } = this.#readResponse<T & PackedAnalysisV1>();
      const diagnostics = result.diagnostics.map(([start, end, range, severity, code, message]) =>
        ({ code, message, range: expandRange(range), severity, span: { end, start } }));
      const symbols = result.symbols.map(([kind, name, start, end, range, scope, target, level]) =>
        ({ kind, level, name, range: expandRange(range), scope, span: { end, start }, target }));
      return { result: unpackSyntax(result, binary, diagnostics, symbols), binary: new Uint8Array() };
    }
    const executeSource = this.native.latech_execute_source_v1;
    if (request.operation === "analyze" && typeof executeSource === "function") {
      executeSource(0);
      const { result, binary } = this.response<T & { nodes: CompactNode[]; tokens?: CompactToken[] }>();
      const nodes = result.nodes.map(expandNode);
      if (!result.tokens) return { result: { ...result, nodes }, binary };
      const tokens = result.tokens.map(([kind, start, end]) => ({ kind, span: { end, start } }));
      return { result: { ...result, nodes, tokens }, binary };
    }
    const executePdf = this.native.latech_execute_pdf_v2 ?? this.native.latech_execute_pdf_v1 ?? executeSource;
    if (request.operation === "compilePdf" && typeof executePdf === "function") {
      const shared = executePdf(this.#bootstrapNames.length);
      const { result, binary } = this.response<T & { sourceMap: CompactMap }>();
      const map = result.sourceMap;
      this.#restoreNames(map, shared);
      const sources = map.sources.map(expandSource);
      const sourceMap = { ...map, sources, expansions: expandTraces(map.expansions, sources[map.mainSource]!) };
      return { result: { ...result, sourceMap }, binary };
    }
    if ((request.operation === "renderMath" || request.operation === "rasterizeMath")
        && typeof this.native.latech_execute_math_v2 === "function") {
      const shared = this.native.latech_execute_math_v2(this.#bootstrapNames.length);
      const { result, binary } = this.#readResponse<T & DetachedMath>();
      this.#restoreNames(result.sourceMap, shared);
      let end = binary.length;
      if (typeof result.mathml === "number") {
        const start = end - result.mathml;
        result.mathml = decoder.decode(binary.subarray(start, end));
        end = start;
      }
      if (typeof result.svg === "number") {
        const start = end - result.svg;
        result.svg = decoder.decode(binary.subarray(start, end));
        end = start;
      }
      return { result, binary: binary.slice(0, end) };
    }
    if ((request.operation === "renderMath" || request.operation === "rasterizeMath")
        && typeof this.native.latech_execute_math_v1 === "function") {
      const shared = this.native.latech_execute_math_v1(this.#bootstrapNames.length);
      const response = this.response<T & { sourceMap: SourceMap }>();
      this.#restoreNames(response.result.sourceMap, shared);
      return response;
    }
    const executeSourceJob = this.native.latech_execute_source_job_v1;
    if ((request.operation === "compileSourcePdf" || request.operation === "compileSourceDvi")
        && typeof executeSourceJob === "function") {
      executeSourceJob();
      const response = this.response<T & { sourceMap: PackedJobMap }>();
      unpackMessages(response.result.sourceMap);
      return response;
    }
    this.native.latech_execute();
    return this.response<T>(request.operation === "makeSourceFormat" ? MAX_FORMAT_OUTPUT : MAX_OUTPUT);
  }

  #restoreNames(map: Pick<SourceMap, "names">, shared: number): void {
    if (shared === 0) return;
    if (shared === this.#bootstrapNames.length) {
      map.names = this.#bootstrapNames.concat(map.names);
    } else {
      this.#bootstrapNames = map.names.slice(0, shared);
    }
  }

  private request<T>(request: Record<string, unknown>): { result: T; binary: Uint8Array } {
    return this.run(() => this.executeRequest<T>(request));
  }

  private fontId(font: unknown): number | undefined {
    if (font === undefined) return undefined;
    const stored = font !== null && typeof font === "object" ? this.fonts.get(font as LoadedFont) : undefined;
    if (!stored || (font as LoadedFont).disposed) throw new TypeError("font must be a live font loaded by this Latech engine");
    return stored.id;
  }

  private renderingOptions(options: Record<string, unknown>): Record<string, unknown> {
    const result: Record<string, unknown> = { ...mathOptions(options) };
    const font = this.fontId(options.font);
    if (font !== undefined) result.font = font;
    return result;
  }

  /** Upload a static TrueType/CFF1 font once, outside JSON. Retains an immutable
   * native copy; caller bytes may be changed afterward. At most eight fonts and
   * 16 MiB of font bytes may be retained by one engine. Static fonts are
   * parsed once here; later requests share the tables and decoded glyphs. */
  loadFont(bytes: Uint8Array): LoadedFont {
    if (!(bytes instanceof Uint8Array)) throw new TypeError("font bytes must be a Uint8Array");
    if (bytes.buffer === this.native.memory.buffer) bytes = bytes.slice();
    const native = this.native as FontExports;
    if (fontExportedFunctions.some(name => typeof native[name] !== "function") || native.latech_font_abi_version() !== 1) {
      throw new Error("This Latech WASM module does not support supplied fonts");
    }
    const { result } = this.run(() => {
      const maxBytes = native.latech_max_font_bytes();
      if (bytes.byteLength > maxBytes) throw new ParseError({ code: "fontLimit", message: `Font exceeds the ${maxBytes} byte font limit`, notes: [] });
      if (native.latech_font_begin(bytes.byteLength) !== 1) return this.response<LoadedFontResult>();
      this.bytes(native.latech_font_input_ptr(), bytes.byteLength, maxBytes).set(bytes);
      native.latech_font_commit();
      return this.response<LoadedFontResult>();
    });
    let released = false;
    const engine = this;
    const font: LoadedFont = Object.freeze({
      byteLength: result.byteLength, postscriptName: result.postscriptName,
      glyphCount: result.glyphCount, unitsPerEm: result.unitsPerEm, outlineFormat: result.outlineFormat,
      get disposed() { return released || engine.disposed; },
      dispose() {
        if (released) return;
        if (!engine.disposed) engine.run(() => { native.latech_font_release(result.id); engine.response<null>(); });
        released = true;
      },
    });
    this.fonts.set(font, { id: result.id });
    return font;
  }

  renderMath(source: string, options?: MathOptions): RenderedMath {
    if (typeof source !== "string") throw new TypeError("source must be a string");
    const checked = objectOptions(options, ["displayMode", "macros", "font"]);
    return this.request<RenderedMath>({ operation: "renderMath", source, options: this.renderingOptions(checked) }).result;
  }

  /** SVG and MathML without a JSON envelope or source map. Undefined when the
   * request needs the JSON interface, which reports every limit. */
  #renderText(source: string, macros: string, font: number, flags: number): { svg: string; mathml: string } | undefined {
    const { native } = this;
    if (typeof native.latech_render_math_text !== "function") return undefined;
    const maxInput = native.latech_max_input_len();
    // A UTF-16 unit takes at most six bytes in a JSON request.
    if (6 * (source.length + macros.length) + 256 > maxInput || loneSurrogate.test(source)) return undefined;
    const text = encoder.encode(source);
    const definitions = macros && encoder.encode(macros);
    const length = definitions.length + text.length;
    if (native.latech_input_begin(length) !== 1) throw new Error("Could not allocate the Latech request buffer");
    const input = this.bytes(native.latech_input_ptr(), length, maxInput);
    if (definitions) input.set(definitions);
    input.set(text, definitions.length);
    const status = native.latech_render_math_text(font, flags, definitions.length);
    if (status === 2) return undefined;
    if (status !== 1) this.response<null>();
    return {
      svg: decoder.decode(this.bytes(native.latech_output_ptr(), native.latech_output_len(), MAX_OUTPUT)),
      mathml: decoder.decode(this.bytes(native.latech_binary_ptr(), native.latech_binary_len(), MAX_OUTPUT)),
    };
  }

  /** Repeated short expressions return the string of the first call. */
  renderToString(source: string, options?: RenderOptions): string {
    if (typeof source !== "string") throw new TypeError("source must be a string");
    const checked = objectOptions(options, ["displayMode", "macros", "font", "throwOnError", "output"]);
    const throwOnError = optionalBoolean(checked, "throwOnError") ?? true;
    const output = checked.output ?? "svgAndMathml";
    if (!["svgAndMathml", "svg", "mathml", "htmlAndMathml", "html"].includes(output as string)) {
      throw new TypeError("Unsupported output format");
    }
    const nativeOptions = mathOptions(checked);
    const assemble = (rendered: { svg: string; mathml: string }): string => {
      if (output === "mathml") return rendered.mathml;
      const mathml = output === "svgAndMathml" || output === "htmlAndMathml"
        ? `<span class="latech-mathml" style="position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap">${rendered.mathml}</span>`
        : "";
      const style = nativeOptions.displayMode ? "display:block;text-align:center" : "display:inline-block";
      return `<span class="latech-math${nativeOptions.displayMode ? " latech-display" : ""}" style="${style}">${mathml}<span class="latech-svg"${mathml ? ' aria-hidden="true"' : ""}>${rendered.svg}</span></span>`;
    };
    const font = this.fontId(checked.font) ?? 0;
    const macros = nativeOptions.macros && Object.keys(nativeOptions.macros).length ? JSON.stringify(nativeOptions.macros) : "";
    const wantsMathml = output !== "svg" && output !== "html";
    const flags = (nativeOptions.displayMode ? TEXT_DISPLAY : 0) | (output === "mathml" ? 0 : TEXT_SVG) | (wantsMathml ? TEXT_MATHML : 0);
    try {
      return this.run(() => {
        const key = source.length + macros.length <= StringCache.maxKey ? `${flags} ${font} ${macros.length} ${macros}${source}` : undefined;
        const known = key === undefined ? undefined : this.#rendered.get(key);
        if (known !== undefined) return known;
        const rendered = this.#renderText(source, macros, font, flags)
          ?? this.executeRequest<RenderedMath>({ operation: "renderMath", source, options: this.renderingOptions(checked) }).result;
        const text = assemble(rendered);
        if (key !== undefined) this.#rendered.set(key, text);
        return text;
      });
    } catch (error) {
      if (!throwOnError && error instanceof ParseError && error.code === "compile") {
        return `<span class="latech-error" role="alert" title="${escapeHtml(error.message)}" style="color:#b91c1c;white-space:pre-wrap">${escapeHtml(source)}</span>`;
      }
      throw error;
    }
  }

  render(source: string, element: Element, options?: RenderOptions): void {
    if (!element || typeof element !== "object" || !("innerHTML" in element)) throw new TypeError("element must be a DOM element");
    element.innerHTML = this.renderToString(source, options);
  }

  compilePdf(source: string, options?: CompileOptions): CompiledPdf {
    if (typeof source !== "string") throw new TypeError("source must be a string");
    const checked = objectOptions(options, ["path", "files", "binaryFiles", "clock", "includeLayout", "font"]);
    if (checked.path !== undefined && typeof checked.path !== "string") throw new TypeError("path must be a string");
    if (checked.path !== undefined) virtualPath(checked.path);
    const files = stringRecord(checked.files, "files");
    if (files !== undefined) {
      for (const name of Object.keys(files).sort(virtualKeyOrder)) virtualPath(name);
    }
    const binaryFiles = binaryEntries(checked.binaryFiles);
    const clock = jobClock(checked.clock);
    const includeLayout = optionalBoolean(checked, "includeLayout");
    const font = this.fontId(checked.font);
    if (font !== undefined && (
      typeof this.native.latech_compile_pdf_font_abi_version !== "function" ||
      this.native.latech_compile_pdf_font_abi_version() !== 1
    )) {
      throw new Error("This Latech WASM module does not support supplied fonts for PDF compilation");
    }
    const uploadNative = compilePdfUploadNative(this.native);
    if (uploadNative !== undefined && binaryFiles !== undefined && binaryFiles.length > 0) {
      const { add, finish } = sourceUpload({ kind: "job", native: uploadNative });
      const ranges = Object.fromEntries(binaryFiles.map(([name, bytes]) => [name, add(bytes, name)]));
      const { manifest, input } = finish({
        operation: "compilePdf", source, path: checked.path, files, binaryFiles: ranges,
        clock, includeLayout, font,
      });
      const { result, binary: pdf } = this.run(() => this.executeRequest<Omit<CompiledPdf, "pdf">>(manifest, input));
      return { ...result, pdf };
    }
    const { result, binary: pdf } = this.request<Omit<CompiledPdf, "pdf">>({
      operation: "compilePdf", source, path: checked.path,
      files, binaryFiles: binaryRecord(binaryFiles),
      clock, includeLayout, font,
    });
    return { ...result, pdf };
  }

  /** Run initialization through \dump and copy the resulting .ltf snapshot. */
  makeSourceFormat(request: SourceFormatRequest): CompiledSourceFormat {
    return this.run(() => {
      const native = this.sourceCaptureNative;
      if (!native) {
        throw new ParseError({ code: "sourceFormatCaptureUnavailable", message: "This Latech WASM module cannot capture source formats", notes: [] });
      }
      const { manifest, input } = sourceFormatPlan(request, native);
      const { result, binary } = this.executeRequest<Omit<CompiledSourceFormat, "bytes" | "codeLimits" | "diagnostics"> & { codeLimits?: SourceCodeLimits; diagnostics?: number }>(manifest, input);
      return { ...result, diagnostics: result.diagnostics ?? 0, codeLimits: result.codeLimits ?? "native", bytes: binary };
    });
  }

  /** Execute a saved source format with the virtual inputs for this job. */
  compileSourcePdf(request: SourcePdfRequest): CompiledSourcePdf {
    return this.compileSourcePdfJob(request);
  }

  compileSourceDvi(request: SourceDviRequest): CompiledSourceDvi {
    return this.compileSourceDviJob(request);
  }

  private compileSourceDviJob(request: SourceDviJob, retained?: RetainedFormat): CompiledSourceDvi {
    return this.run(() => {
      const native = this.sourceDviNative;
      if (!native) {
        throw new ParseError({ code: "sourceDviUnavailable", message: "This Latech WASM module does not support source-format DVI compilation", notes: [] });
      }
      const { manifest, input } = sourceJobPlan("compileSourceDvi", request, native, retained);
      const { result, binary } = this.executeRequest<CompiledSource>(manifest, input);
      return { ...result, dvi: binary };
    });
  }

  private compileSourcePdfJob(request: SourcePdfJob, retained?: RetainedFormat): CompiledSourcePdf {
    return this.run(() => {
      const native = this.sourceNative;
      if (!native) {
        throw new ParseError({ code: "sourcePdfUnavailable", message: "This Latech WASM module does not support source-format PDF compilation", notes: [] });
      }
      const { manifest, input } = sourceJobPlan("compileSourcePdf", request, native, retained);
      const { result, binary } = this.executeRequest<Omit<CompiledSourcePdf, "pdf">>(manifest, input);
      return { ...result, pdf: binary };
    });
  }

  /** Decode and retain an immutable source format. Release it before loading another. */
  loadSourceFormat(format: SourcePdfRequest["format"]): LoadedSourceFormat {
    const native = this.sourceFormatNative;
    if (!native) {
      throw new ParseError({ code: "sourceFormatUnavailable", message: "This Latech WASM module does not support retained source formats", notes: [] });
    }
    const { path, byteLength, id, jobBytes } = this.run(() => {
      const { path, bytes } = sourceFormatOptions(format);
      const large = bytes instanceof Uint8Array && bytes.byteLength > native.latech_max_source_input_len()
        ? this.sourceFormatUpload : undefined;
      const { add, finish } = sourceUpload(large ? {kind: "largeFormat", native: large} : {kind: "job", native});
      const descriptor = { path, ...add(bytes, "format.bytes") };
      const { manifest, input } = finish({ operation: "loadSourceFormat", format: descriptor });
      const { result } = this.executeRequest<{ id: number }>(manifest, input);
      return { path, byteLength: descriptor.byteLength, id: result.id, jobBytes: large ? 0 : descriptor.byteLength };
    });
    let released = false;
    const engine = this;
    function retained() {
      if (released) throw new ParseError({ code: "formatHandle", message: "This source format has been released", notes: [] });
      return { id, jobBytes, path };
    }
    return Object.freeze({
      path, byteLength,
      get disposed() { return released || engine.disposed; },
      compileSourcePdf(request: SourcePdfJob) {
        return engine.compileSourcePdfJob(request, retained());
      },
      compileSourceDvi(request: SourceDviJob) {
        return engine.compileSourceDviJob(request, retained());
      },
      dispose() {
        if (released) return;
        if (!engine.disposed) engine.run(() => { native.latech_source_format_release(id); engine.response<null>(); });
        released = true;
      },
    });
  }

  /** A view of native memory until the next request. */
  #words(pointer: number, length: number): Uint32Array {
    const { buffer, byteOffset } = this.bytes(pointer, 4 * length, MAX_OUTPUT);
    return new Uint32Array(buffer, byteOffset, length);
  }

  /** Upload the source without JSON and read packed rows. Returns undefined when
   * the request needs the JSON path for a native error or its exact output limit. */
  #analyzePacked(source: string, request: Record<string, unknown>, includeNodes: boolean, includeSymbols: boolean): Analysis | undefined {
    const native = this.#analysisNative;
    const lint = packedLint(request.lint as Record<string, string> | undefined);
    if (!native || lint === undefined || !isWellFormed(source)) return undefined;
    if (!this.#analysisTables) {
      native.latech_analysis_tables();
      this.#analysisTables = this.#readResponse<AnalysisTables>().result;
    }
    const maxInput = native.latech_max_input_len();
    // A UTF-16 unit takes at most three UTF-8 bytes. JSON never shortens a source.
    const capacity = Math.min(3 * source.length, maxInput);
    const pointer = native.latech_analysis_input(capacity);
    if (pointer === 0) return undefined;
    const { read, written } = encoder.encodeInto(source, this.bytes(pointer, capacity, maxInput));
    if (read! < source.length) throw requestLimit(maxInput);
    const includeTokens = request.includeTokens === true;
    const flags = Number(includeTokens) | Number(!includeNodes) << 1 | lint << 2 | Number(!includeSymbols) << 31;
    const requestBytes = JSON.stringify({ ...request, source: "" }).length;
    const { epoch, names } = this.#analysisNames;
    const status = native.latech_execute_analysis_v3(written!, flags, requestBytes, epoch, names.length);
    if (status === 2) throw requestLimit(maxInput);
    if (status !== 1) return undefined;
    const text = tableDecoder.decode(this.bytes(native.latech_output_ptr(), native.latech_output_len(), MAX_OUTPUT));
    return decodeAnalysis({
      words: this.#words(native.latech_analysis_words_ptr(), native.latech_analysis_words_len()),
      nodes: includeNodes ? count => this.#words(native.latech_analysis_nodes_ptr(), NODE_WORDS * count).slice() : undefined,
      text, includeTokens,
    }, this.#analysisTables, this.#analysisNames);
  }

  analyze(source: string, options?: AnalyzeOptions): Analysis {
    if (typeof source !== "string") throw new TypeError("source must be a string");
    const checked = objectOptions(options, ["includeTokens", "includeNodes", "includeSymbols", "lint"]);
    const request = {
      operation: "analyze", source, includeTokens: optionalBoolean(checked, "includeTokens"),
      lint: stringRecord(checked.lint, "lint"),
    };
    const includeNodes = optionalBoolean(checked, "includeNodes") ?? true;
    const includeSymbols = optionalBoolean(checked, "includeSymbols") ?? true;
    return this.run(() => {
      const packed = this.#analyzePacked(source, request, includeNodes, includeSymbols);
      if (packed) return packed;
      const { result } = this.executeRequest<Analysis>(request);
      if (!includeSymbols) result.symbols = [];
      if (includeNodes) return result;
      const symbols = result.symbols.map(({ kind, level, name, range, scope, span, target }) =>
        ({ kind, level, name, range, scope, scopeKind: result.nodes[scope]!.kind, span, target }));
      return { ...result, nodes: [], symbols };
    });
  }

  /** Native, unhinted TrueType/CFF1 rasterization. Pixels are top-down straight-alpha RGBA. */
  rasterizeGlyph(character: string, options?: RasterGlyphOptions): RasterizedGlyph {
    if (typeof character !== "string" || [...character].length !== 1 || (character.charCodeAt(0) >= 0xd800 && character.charCodeAt(0) <= 0xdfff && character.length === 1)) {
      throw new TypeError("character must contain one Unicode scalar");
    }
    const checked = objectOptions(options, ["pixelsPerEm", "color", "subpixelRows", "font"]);
    const {result, binary} = this.request<Omit<RasterizedGlyph, "rgba">>({operation:"rasterizeGlyph", source:character, ...rasterOptions(checked), font:this.fontId(checked.font)});
    return {...result, rgba:binary};
  }

  /** Whole-expression software rendering in Rust, including transformed glyphs and rules. */
  rasterizeMath(source: string, options?: RasterMathOptions): RasterizedMath {
    if (typeof source !== "string") throw new TypeError("source must be a string");
    const checked = objectOptions(options, ["displayMode", "macros", "pixelsPerEm", "color", "subpixelRows", "font"]);
    const {result, binary} = this.request<Omit<RasterizedMath, "rgba">>({operation:"rasterizeMath", source, options:{...this.renderingOptions(checked), ...rasterOptions(checked)}});
    return {...result, rgba:binary};
  }

  /** Release retained native buffers. Recreate the engine to use it again. */
  dispose(): void {
    if (this.busy) throw new Error("Cannot dispose an executing Latech instance");
    if (!this.disposed) this.native.latech_reset();
    this.#rendered.clear();
    this.disposed = true;
  }
}

async function responseModule(response: Response): Promise<WebAssembly.Module> {
  if (!response.ok) throw new Error(`Could not load Latech WASM: HTTP ${response.status}`);
  // Streaming compiles during the download and lets browsers cache native code. It requires the WASM MIME type.
  const type = response.headers.get("content-type")?.split(";", 1)[0]!.trim().toLowerCase();
  if (type === "application/wasm" && typeof WebAssembly.compileStreaming === "function") return WebAssembly.compileStreaming(response);
  return WebAssembly.compile(await response.arrayBuffer());
}

async function loadModule(source: unknown): Promise<WebAssembly.Module> {
  if (source instanceof WebAssembly.Module) return source;
  if (source instanceof Uint8Array || source instanceof ArrayBuffer) return WebAssembly.compile(source);
  if (typeof Response !== "undefined" && source instanceof Response) return responseModule(source);
  if (!(source instanceof URL) && typeof source !== "string") throw new TypeError("Unsupported WASM source");
  const url = source instanceof URL ? source : new URL(source, DEFAULT_WASM);
  if (url.protocol === "file:") {
    // Variable import keeps the browser bundle independent of Node typings/runtime.
    const moduleName = "node:fs/promises";
    const fs = await import(moduleName) as { readFile(path: URL): Promise<Uint8Array> };
    return WebAssembly.compile(await fs.readFile(url));
  }
  return responseModule(await fetch(url));
}

/** Load in browsers or Node without wasm-bindgen, bundler plugins, or runtime dependencies. */
export async function createLatechMath(source: WasmSource = DEFAULT_WASM): Promise<LatechMath> {
  return new LatechMath(await WebAssembly.instantiate(await loadModule(source), {}));
}

export type LatechRenderer = Pick<LatechMath,
  "render" | "renderMath" | "renderToString" | "rasterizeMath" | "rasterizeGlyph" | "loadFont" | "dispose">;

/** Load just the renderer and font support for pages that display formulas. */
export async function createLatechRenderer(source: WasmSource = MATH_WASM): Promise<LatechRenderer> {
  return createLatechMath(source);
}

export type LatechAnalyzer = Pick<LatechMath, "analyze" | "dispose">;
/** Load only source analysis. Its module is a fraction of the engine's size, so
 * an editor can show diagnostics while the engine still loads. */
export async function createLatechAnalyzer(source: WasmSource = ANALYSIS_WASM): Promise<LatechAnalyzer> {
  return createLatechMath(source);
}

let defaultEngine: LatechMath | undefined;
/** Initialize the optional module-level synchronous API. Keep the returned instance for disposal. */
export async function init(source?: WasmSource): Promise<LatechMath> {
  const engine = await createLatechMath(source);
  defaultEngine?.dispose();
  defaultEngine = engine;
  return engine;
}
function initialized(): LatechMath {
  if (!defaultEngine) throw new Error("Call await init() before using the module-level Latech API");
  return defaultEngine;
}
export function renderMath(source: string, options?: MathOptions): RenderedMath { return initialized().renderMath(source, options); }
export function renderToString(source: string, options?: RenderOptions): string { return initialized().renderToString(source, options); }
export function render(source: string, element: Element, options?: RenderOptions): void { initialized().render(source, element, options); }
export function compilePdf(source: string, options?: CompileOptions): CompiledPdf { return initialized().compilePdf(source, options); }
export function makeSourceFormat(request: SourceFormatRequest): CompiledSourceFormat { return initialized().makeSourceFormat(request); }
export function compileSourcePdf(request: SourcePdfRequest): CompiledSourcePdf { return initialized().compileSourcePdf(request); }
export function compileSourceDvi(request: SourceDviRequest): CompiledSourceDvi { return initialized().compileSourceDvi(request); }
export function loadSourceFormat(format: SourcePdfRequest["format"]): LoadedSourceFormat { return initialized().loadSourceFormat(format); }
export function analyze(source: string, options?: AnalyzeOptions): Analysis { return initialized().analyze(source, options); }
export function rasterizeGlyph(character: string, options?: RasterGlyphOptions): RasterizedGlyph { return initialized().rasterizeGlyph(character, options); }
export function rasterizeMath(source: string, options?: RasterMathOptions): RasterizedMath { return initialized().rasterizeMath(source, options); }
export function loadFont(bytes: Uint8Array): LoadedFont { return initialized().loadFont(bytes); }

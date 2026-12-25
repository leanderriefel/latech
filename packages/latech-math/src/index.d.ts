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

  constructor(error: EngineError);
  get inputSpan(): Span | undefined;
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
export type SourceDviRequest = Pick<SourcePdfRequest, SourceProjectField | "inputMode" | "rerun" | "maxPasses" | "bibtex" | "biber" | "interaction" | "format">;
export type SourceDviJob = Omit<SourceDviRequest, "format">;
export type SourceFormatRequest = Pick<SourcePdfRequest, SourceProjectField | "interaction"> & {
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
type SourceProjectField = "source" | "path" | "files" | "binaryFiles" | "searchRoots" | "managedOutputs" | "maxTokens" | "codeLimits" | "clock";
export class LatechMath {
  constructor(instance: WebAssembly.Instance);
  get supportsSourcePdf(): boolean;
  get supportsSourceDvi(): boolean;
  get supportsSourceFormatCapture(): boolean;
  get supportsSourceFormatHandles(): boolean;
  get supportsSourceCodeLimits(): boolean;
  get supportsSourceInputMode(): boolean;
  get supportsSourceBiber(): boolean;
  get supportsSourceInteraction(): boolean;
  get supportsSourceCaptureInteraction(): boolean;
  get supportsSourceDvipsMaps(): boolean;
  get supportsCompilePdfSourceUpload(): boolean;
  loadFont(bytes: Uint8Array): LoadedFont;
  renderMath(source: string, options?: MathOptions): RenderedMath;
  renderToString(source: string, options?: RenderOptions): string;
  render(source: string, element: Element, options?: RenderOptions): void;
  compilePdf(source: string, options?: CompileOptions): CompiledPdf;
  makeSourceFormat(request: SourceFormatRequest): CompiledSourceFormat;
  compileSourcePdf(request: SourcePdfRequest): CompiledSourcePdf;
  compileSourceDvi(request: SourceDviRequest): CompiledSourceDvi;
  loadSourceFormat(format: SourcePdfRequest["format"]): LoadedSourceFormat;
  analyze(source: string, options?: AnalyzeOptions): Analysis;
  rasterizeGlyph(character: string, options?: RasterGlyphOptions): RasterizedGlyph;
  rasterizeMath(source: string, options?: RasterMathOptions): RasterizedMath;
  dispose(): void;
}
export type LatechRenderer = Pick<LatechMath,
  "render" | "renderMath" | "renderToString" | "rasterizeMath" | "rasterizeGlyph" | "loadFont" | "dispose">;
export type LatechAnalyzer = Pick<LatechMath, "analyze" | "dispose">;
export function createLatechMath(source?: WasmSource): Promise<LatechMath>;
export function createLatechRenderer(source?: WasmSource): Promise<LatechRenderer>;
export function createLatechAnalyzer(source?: WasmSource): Promise<LatechAnalyzer>;
export function init(source?: WasmSource): Promise<LatechMath>;
export function renderMath(source: string, options?: MathOptions): RenderedMath;
export function renderToString(source: string, options?: RenderOptions): string;
export function render(source: string, element: Element, options?: RenderOptions): void;
export function compilePdf(source: string, options?: CompileOptions): CompiledPdf;
export function makeSourceFormat(request: SourceFormatRequest): CompiledSourceFormat;
export function compileSourcePdf(request: SourcePdfRequest): CompiledSourcePdf;
export function compileSourceDvi(request: SourceDviRequest): CompiledSourceDvi;
export function loadSourceFormat(format: SourcePdfRequest["format"]): LoadedSourceFormat;
export function analyze(source: string, options?: AnalyzeOptions): Analysis;
export function rasterizeGlyph(character: string, options?: RasterGlyphOptions): RasterizedGlyph;
export function rasterizeMath(source: string, options?: RasterMathOptions): RasterizedMath;
export function loadFont(bytes: Uint8Array): LoadedFont;

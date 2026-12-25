import type {
  Analysis,
  CompiledPdf,
  CompiledSourceFormat,
  CompiledSourcePdf,
  Diagnostic,
  ErrorNote,
  RenderedMath,
  SourceFormatRequest,
  SourceMap,
  SourcePdfJob,
  SourcePdfRequest,
  SymbolOccurrence,
  SyntaxNode,
} from "../../latech-math/dist/index.js";

export type { SourcePdfRequest } from "../../latech-math/dist/index.js";

export interface EngineBackend {
  id: "latech-wasm";
  label: "Latech WASM";
  state: "ready" | "unavailable";
}

export interface EngineDiagnostic extends ErrorNote {
  code: string;
  severity: Diagnostic["severity"];
  path: string;
  notes?: readonly ErrorNote[];
  inputOffset?: number;
}

export interface EngineProbe {
  backend: EngineBackend;
  supportsSourcePdf: boolean;
  supportsSourceFormatHandles: boolean;
  supportsSourceFormatCapture: boolean;
}

interface LocatedResult {
  backend: EngineBackend;
  diagnostics: EngineDiagnostic[];
  path: string;
}

interface EditorInput {
  source: string;
  path?: string;
}

export type AnalysisResult = Omit<Analysis, "diagnostics"> & LocatedResult;
export interface SymbolAnalysisResult extends Omit<AnalysisResult, "nodes" | "symbols"> {
  symbols: (SymbolOccurrence & { scopeKind: SyntaxNode["kind"] | undefined })[];
}
export interface ReferenceSummary {
  labels: string[];
  inputs: string[];
}

export type Diagnosis = LocatedResult & (
  | { references?: undefined; summary?: undefined }
  | { references: { name: string; start: number }[]; summary: ReferenceSummary }
);

export type CompileResult = CompiledPdf & LocatedResult;
export type MathResult = RenderedMath & LocatedResult;

export interface SourceCompileResult extends Omit<CompiledSourcePdf, "diagnostics">, LocatedResult {
  diagnosticCount: number;
  profile: {
    mode: "source-format";
    formatPath: string;
    backend: NonNullable<SourcePdfRequest["backend"]>;
  };
}

interface EngineErrorDetails {
  message: string;
  code: string;
  diagnostics?: EngineDiagnostic[];
  sourceMap?: SourceMap;
  backend?: EngineBackend;
}

export class EngineRequestError extends Error {
  constructor(details: EngineErrorDetails, options?: ErrorOptions);
  readonly code: string;
  readonly diagnostics: EngineDiagnostic[];
  readonly sourceMap: SourceMap | undefined;
  readonly backend: EngineBackend | undefined;
}

export interface EngineClient {
  request(type: "diagnose", input: EditorInput): Promise<Diagnosis>;
  request(type: "references", input: { files: Readonly<Record<string, string>> }): Promise<{
    summaries: Record<string, ReferenceSummary>;
    backend: EngineBackend;
  }>;
  request(type: "probe"): Promise<EngineProbe>;
  request(type: "analyze", input: EditorInput & { includeNodes: false }): Promise<SymbolAnalysisResult>;
  request(type: "analyze", input: EditorInput & { includeNodes?: true }): Promise<AnalysisResult>;
  request(type: "compile", input: EditorInput & { files?: Readonly<Record<string, string>> }): Promise<CompileResult>;
  request(type: "compile-source", input: SourcePdfRequest): Promise<SourceCompileResult>;
  request(type: "make-source-format", input: SourceFormatRequest): Promise<CompiledSourceFormat>;
  request(type: "math", input: EditorInput & { displayMode?: boolean }): Promise<MathResult>;
  loadSourceFormat(format: SourcePdfRequest["format"] | { path: string; file: Blob }): Promise<EngineSourceFormat>;
  dispose(): void;
}

export interface EngineSourceFormat {
  readonly path: string;
  readonly byteLength: number;
  readonly disposed: boolean;
  compileSourcePdf(input: SourcePdfJob): Promise<SourceCompileResult>;
  dispose(): Promise<void>;
}

export function createEngineClient(): EngineClient;

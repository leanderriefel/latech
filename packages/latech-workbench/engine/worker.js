import { MAX_PROJECT_BYTES, REFERENCE_BATCH, checkSourceCapture, checkSourceFormat, checkSourcePayload, isRecord, RequestError } from "./source-request.js";

const MAX_FILES = 1024;
const encoder = new TextEncoder();
const ready = { id: "latech-wasm", label: "Latech WASM", state: "ready" };
const unavailable = { ...ready, state: "unavailable" };
const adapterUrl = "../../latech-math/dist/index.js";
const engineModule = {
  create: "createLatechMath",
  url: new URL("../../latech-math/latech_wasm.wasm", import.meta.url),
};
// Analysis has its own small module, so that the first diagnostics do not wait
// for the typesetting engine. Without it, the engine answers.
const analysisModule = {
  create: "createLatechAnalyzer",
  url: new URL("../../latech-math/latech_analysis.wasm", import.meta.url),
};

let lastFormatId = 0;

function startModule(module) {
  module.loading ??= (async () => {
    const adapter = await import(adapterUrl).catch((error) => {
      throw new Error(`Could not load the Latech WASM adapter: ${error.message}`, { cause: error });
    });
    return { engine: await adapter[module.create](module.url), ParseError: adapter.ParseError };
  })().catch((error) => {
    module.loading = undefined;
    throw error;
  });
  return module.loading;
}

async function loadModule(module) {
  let loading;
  let loaded;
  // A previous waiter may have invalidated this instance after a native trap.
  do {
    loading = startModule(module);
    loaded = await loading;
  } while (loading !== module.loading);
  return loaded;
}

function isRequestId(id) {
  return Number.isSafeInteger(id) || (typeof id === "string" && id.length > 0 && id.length <= 128);
}

function remainingBytes(text, budget) {
  const size = text.length <= budget ? encoder.encode(text).byteLength : budget + 1;
  if (size > budget) {
    throw new RequestError("inputLimit", "Virtual project text exceeds the 1 MiB input limit");
  }
  return budget - size;
}

function checkPath(path, budget) {
  if (typeof path !== "string") {
    throw new RequestError("request", "Virtual project paths must be strings");
  }
  const left = remainingBytes(path, budget);
  if (/[\\\0]/.test(path) || /^[a-z]:/i.test(path) ||
      path.split("/").some((part) => part === "" || part === "." || part === "..")) {
    throw new RequestError("request", "Use a project-relative path with forward slashes and a filename");
  }
  return left;
}

function readJob(message) {
  if (!isRecord(message) || !isRequestId(message.id)) {
    throw new RequestError("request", "Every engine request needs a numeric or string id");
  }
  if (message.type === "probe") return { type: message.type };
  if (message.type === "references") {
    const { files } = message;
    if (!isRecord(files) || Object.keys(files).length > REFERENCE_BATCH) {
      throw new RequestError("request", `Reference checks accept up to ${REFERENCE_BATCH} files`);
    }
    for (const text of Object.values(files)) {
      if (typeof text !== "string") throw new RequestError("request", "Project files must contain text");
    }
    return { type: message.type, files };
  }
  if (message.type === "make-source-format") {
    const request = message.request;
    checkSourceCapture(request);
    const path = request.path === undefined ? "init.tex" : request.path;
    const remaining = checkPath(path, MAX_PROJECT_BYTES);
    if (request.outputPath !== undefined) checkPath(request.outputPath, remaining);
    return { type: message.type, path, request };
  }
  if (message.type === "load-source-format") {
    const format = message.format;
    checkSourceFormat(format);
    checkPath(format.path, MAX_PROJECT_BYTES);
    return { type: message.type, format, path: format.path };
  }
  if (message.type === "release-source-format" || message.type === "compile-source-with-format") {
    const { type, formatId, request } = message;
    if (!Number.isSafeInteger(formatId) || formatId < 1) {
      throw new RequestError("formatHandle", "A retained source format needs a positive integer handle");
    }
    if (type === "release-source-format") return { type, formatId };
    if (!isRecord(request)) throw new RequestError("request", "Source-format jobs must be objects");
    const path = request.path === undefined ? "main.tex" : request.path;
    checkPath(path, MAX_PROJECT_BYTES);
    return { type, formatId, request, path };
  }
  if (message.type === "compile-source") {
    const request = message.request;
    checkSourcePayload(request);
    const path = request.path === undefined ? "main.tex" : request.path;
    checkPath(request.format.path, checkPath(path, MAX_PROJECT_BYTES));
    return { type: message.type, path, request };
  }
  const { type, source, path = "main.tex", files, displayMode, includeNodes } = message;
  if (!["analyze", "diagnose", "compile", "math"].includes(type)) {
    throw new RequestError("request", "Unknown engine request type");
  }
  if (typeof source !== "string") {
    throw new RequestError("request", "source must be a string");
  }
  if (displayMode !== undefined && typeof displayMode !== "boolean") {
    throw new RequestError("request", "displayMode must be a boolean");
  }
  if (includeNodes !== undefined && typeof includeNodes !== "boolean") {
    throw new RequestError("request", "includeNodes must be a boolean");
  }
  let remaining = checkPath(path, remainingBytes(source, MAX_PROJECT_BYTES));
  if (files !== undefined) {
    if (!isRecord(files)) {
      throw new RequestError("request", "files must be an object with virtual paths and text contents");
    }
    const paths = Object.keys(files);
    if (paths.length > MAX_FILES) {
      throw new RequestError("inputLimit", `Virtual project exceeds the ${MAX_FILES} auxiliary file limit`);
    }
    for (const filePath of paths) {
      if (typeof files[filePath] !== "string") {
        throw new RequestError("request", "Virtual project files must contain text");
      }
      remaining = remainingBytes(files[filePath], checkPath(filePath, remaining));
    }
  }
  return { type, source, path, files, displayMode, includeNodes };
}

function warnings(sourceMap, path) {
  return (sourceMap?.warnings ?? []).map((warning) => ({
    ...warning,
    path: warning.path ?? path,
    code: "compileWarning",
    severity: "warning",
  }));
}

function supportsSourcePdf(engine) {
  return engine.supportsSourcePdf === true && typeof engine.compileSourcePdf === "function";
}

function referenceSummary(source, symbols) {
  const labels = [];
  const inputs = [];
  let lines;
  for (const symbol of symbols) {
    const scope = symbol.scopeKind;
    if (scope !== "Document" && scope !== "Environment") continue;
    if (symbol.kind === "MacroReference" && /^\\(?:if\w*|includeonly|endinput)$/.test(symbol.name)) {
      return {labels: [], inputs: []};
    }
    if (symbol.kind === "LabelDefinition" && !symbol.name.includes("\\")) labels.push(symbol.name);
    if (symbol.kind !== "MacroReference" || !symbol.range || symbol.target !== null ||
        (symbol.name !== "\\input" && symbol.name !== "\\include")) continue;
    lines ??= source.split(/\r\n?|\n/);
    const {line, character} = symbol.range.end;
    const match = /^\s*\{([a-zA-Z0-9._/-]+)\}/.exec(lines[line]?.slice(character));
    if (match) inputs.push(match[1].replace(/^\.\//, ""));
  }
  return {labels, inputs};
}

async function runJob(loaded, { type, source, path, files, displayMode, includeNodes, request, format, formatId }) {
  const { engine, retained } = loaded;
  if (type === "probe") {
    return {
      backend: ready,
      supportsSourcePdf: supportsSourcePdf(engine),
      supportsSourceFormatHandles: engine.supportsSourceFormatHandles === true,
      supportsSourceFormatCapture: engine.supportsSourceFormatCapture === true,
    };
  }
  if (type === "make-source-format") {
    if (engine.supportsSourceFormatCapture !== true || typeof engine.makeSourceFormat !== "function") {
      throw new RequestError("sourceFormatCaptureUnavailable", "This Latech WASM module cannot build source formats");
    }
    return engine.makeSourceFormat(request);
  }
  if (type === "load-source-format") {
    if (engine.supportsSourceFormatHandles !== true || typeof engine.loadSourceFormat !== "function") {
      throw new RequestError("sourceFormatUnavailable", "This Latech WASM module does not support retained source formats");
    }
    if (lastFormatId === Number.MAX_SAFE_INTEGER) {
      throw new RequestError("formatLimit", "The source format handle limit was reached");
    }
    if (loaded.retained || loaded.readingFormat) {
      throw new RequestError("formatLimit", "Only one source format can be retained");
    }
    const active = engineModule.loading;
    loaded.readingFormat = true;
    try {
      if (Object.hasOwn(format, "file")) {
        let bytes;
        try {
          bytes = new Uint8Array(await format.file.arrayBuffer());
        } catch {
          throw new RequestError("allocation", "Could not read the selected source format");
        }
        if (engineModule.loading !== active) {
          throw new RequestError("formatHandle", "The source format belongs to a stopped worker");
        }
        format = { path: format.path, bytes };
      }
      const snapshot = engine.loadSourceFormat(format);
      loaded.retained = { id: ++lastFormatId, snapshot };
      return { formatId: lastFormatId, path: snapshot.path, byteLength: snapshot.byteLength };
    } finally {
      loaded.readingFormat = false;
    }
  }
  const useRetained = type === "compile-source-with-format";
  if (useRetained || type === "release-source-format") {
    if (retained?.id !== formatId) {
      throw new RequestError("formatHandle", "Unknown or released source format handle");
    }
    if (type === "release-source-format") {
      retained.snapshot.dispose();
      loaded.retained = undefined;
      return null;
    }
    checkSourcePayload(request, retained.snapshot.byteLength);
  }
  if (type === "compile-source" || useRetained) {
    if (!supportsSourcePdf(engine)) {
      throw new RequestError("sourcePdfUnavailable", "This Latech WASM module does not support source-format PDF compilation");
    }
    const compiler = useRetained ? retained.snapshot : engine;
    const formatPath = useRetained ? retained.snapshot.path : request.format.path;
    const { diagnostics: diagnosticCount, ...result } = compiler.compileSourcePdf(request);
    const diagnostics = warnings(result.sourceMap, path);
    if (result.bibliography) {
      for (const message of result.bibliography.warnings) {
        diagnostics.push({ message, path: result.bibliography.blg.path, code: "bibtexWarning", severity: "warning" });
      }
    }
    return {
      ...result,
      path,
      diagnostics,
      diagnosticCount,
      backend: ready,
      profile: { mode: "source-format", formatPath, backend: request.backend ?? "native" },
    };
  }
  if (type === "references") {
    const summaries = Object.create(null);
    for (const [name, text] of Object.entries(files)) {
      try {
        remainingBytes(text, checkPath(name, MAX_PROJECT_BYTES));
        const { symbols } = engine.analyze(text, { includeNodes: false });
        summaries[name] = referenceSummary(text, symbols);
      } catch (error) {
        if (!(error instanceof loaded.ParseError || error instanceof RequestError)) throw error;
      }
    }
    return { summaries, backend: ready };
  }
  if (type === "diagnose") {
    const result = engine.analyze(source, { includeNodes: false });
    const diagnostics = result.diagnostics.map((item) => ({ ...item, path }));
    if (!diagnostics.some((item) => item.code === "L0011")) return { path, diagnostics, backend: ready };
    const { symbols } = result;
    const references = symbols.filter((item) => item.kind === "LabelReference")
      .map((item) => ({ name: item.name, start: item.span.start }));
    return { path, diagnostics, references, summary: referenceSummary(source, symbols), backend: ready };
  }
  if (type === "analyze") {
    const { nodes, ...result } = engine.analyze(source, { includeNodes });
    const diagnostics = result.diagnostics.map((diagnostic) => ({ ...diagnostic, path }));
    return { ...result, ...(includeNodes !== false && { nodes }), path, diagnostics, backend: ready };
  }
  const result = type === "compile"
    ? engine.compilePdf(source, { path, files })
    : engine.renderMath(source, { displayMode });
  return { ...result, path, diagnostics: warnings(result.sourceMap, path), backend: ready };
}

function replyError(id, code, message, details) {
  self.postMessage({ id, ok: false, error: { code, message, ...details } });
}

async function respond(message) {
  const id = isRequestId(message?.id) ? message.id : null;
  let job;
  try {
    job = readJob(message);
  } catch (error) {
    replyError(id, error.code, error.message);
    return;
  }

  const analysis = ["analyze", "diagnose", "references"].includes(job.type);
  let module = analysis && !analysisModule.failed ? analysisModule : engineModule;
  let loaded;
  try {
    loaded = await loadModule(module).catch((error) => {
      if (module === engineModule) throw error;
      module.failed = true;
      module = engineModule;
      return loadModule(module);
    });
  } catch (error) {
    replyError(id, "wasmUnavailable", error.message, { backend: unavailable });
    return;
  }

  try {
    const result = await runJob(loaded, job);
    const data = result?.pdf ?? result?.bytes;
    const transfer = data ? [data.buffer] : [];
    self.postMessage({ id, ok: true, result }, transfer);
  } catch (error) {
    if (error instanceof loaded.ParseError) {
      const { code, message, span, localSpan, range, notes, sourceMap, inputOffset } = error;
      const path = job.type === "compile-source" && code === "format" ? job.request.format.path : job.path;
      const diagnostics = [
        { code, message, severity: "error", path: error.path ?? path, span, localSpan, range, notes, inputOffset },
        ...warnings(sourceMap, job.path),
      ];
      replyError(id, code, message, { diagnostics, sourceMap, backend: ready });
      return;
    }
    const sourceRequest = ["compile-source", "compile-source-with-format", "load-source-format", "make-source-format"].includes(job.type);
    if (error instanceof RequestError || (sourceRequest && error instanceof TypeError)) {
      replyError(id, error.code ?? "request", error.message, { backend: ready });
      return;
    }
    module.loading = undefined;
    replyError(id, "wasmExecution", error.message, { backend: unavailable });
  }
}

self.addEventListener("message", ({ data }) => respond(data));
self.addEventListener("messageerror", () => {
  replyError(null, "workerProtocol", "The engine worker could not read the request");
});

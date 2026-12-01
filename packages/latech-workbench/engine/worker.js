const MAX_PROJECT_BYTES = 1_048_576;
const MAX_FILES = 1024;
const encoder = new TextEncoder();
const ready = { id: "latech-wasm", label: "Latech WASM", state: "ready" };
const unavailable = { ...ready, state: "unavailable" };
const wasmUrl = new URL("../../latech-math/latech_wasm.wasm", import.meta.url);

let enginePromise;

function getEngine() {
  enginePromise ??= (async () => {
    const { createLatechMath, ParseError } = await import("../../latech-math/dist/index.js").catch((error) => {
      throw new Error(`Could not load the Latech WASM adapter: ${error.message}`, { cause: error });
    });
    const engine = await createLatechMath(wasmUrl);
    return { engine, ParseError };
  })().catch((error) => {
    enginePromise = undefined;
    throw error;
  });
  return enginePromise;
}

class RequestError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

function isRecord(value) {
  if (value === null || typeof value !== "object") return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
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
  const { type, source, path = "main.tex", files, displayMode } = message;
  if (!["analyze", "compile", "math"].includes(type)) {
    throw new RequestError("request", "Unknown engine request type");
  }
  if (typeof source !== "string") {
    throw new RequestError("request", "source must be a string");
  }
  if (displayMode !== undefined && typeof displayMode !== "boolean") {
    throw new RequestError("request", "displayMode must be a boolean");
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
  return { type, source, path, files, displayMode };
}

function warnings(sourceMap, path) {
  return (sourceMap?.warnings ?? []).map((warning) => ({
    ...warning,
    path: warning.path ?? path,
    code: "compileWarning",
    severity: "warning",
  }));
}

function runJob(engine, { type, source, path, files, displayMode }) {
  if (type === "analyze") {
    const result = engine.analyze(source);
    const diagnostics = result.diagnostics.map((diagnostic) => ({ ...diagnostic, path }));
    return { ...result, path, diagnostics, backend: ready };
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

  let loaded;
  try {
    let loading;
    // A previous waiter may have invalidated this instance after a native trap.
    do {
      loading = getEngine();
      loaded = await loading;
    } while (loading !== enginePromise);
  } catch (error) {
    replyError(id, "wasmUnavailable", error.message, { backend: unavailable });
    return;
  }

  try {
    const result = runJob(loaded.engine, job);
    const transfer = job.type === "compile" ? [result.pdf.buffer] : [];
    self.postMessage({ id, ok: true, result }, transfer);
  } catch (error) {
    if (error instanceof loaded.ParseError) {
      const { code, message, span, localSpan, range, notes, sourceMap, inputOffset } = error;
      const diagnostics = [
        { code, message, severity: "error", path: error.path ?? job.path, span, localSpan, range, notes, inputOffset },
        ...warnings(sourceMap, job.path),
      ];
      replyError(id, code, message, { diagnostics, sourceMap, backend: ready });
      return;
    }
    enginePromise = undefined;
    replyError(id, "wasmExecution", error.message, { backend: unavailable });
  }
}

self.addEventListener("message", ({ data }) => respond(data));
self.addEventListener("messageerror", () => {
  replyError(null, "workerProtocol", "The engine worker could not read the request");
});

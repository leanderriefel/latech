export const MAX_PROJECT_BYTES = 1_048_576;
export const REFERENCE_BATCH = 64;
export const MAX_SOURCE_BYTES = 64 * 1024 * 1024;
export const MAX_RETAINED_FORMAT_BYTES = 96 * 1024 * 1024;

export function retainedFormatCharge(byteLength) {
  return byteLength <= MAX_SOURCE_BYTES ? byteLength : 0;
}
const MAX_SOURCE_FILES = 1024;
const captureFields = new Set([
  "source", "path", "outputPath", "files", "binaryFiles", "searchRoots", "managedOutputs",
  "inputMode", "pdftexCompat", "maxTokens", "clock",
]);

export class RequestError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

export function isRecord(value) {
  if (value === null || typeof value !== "object") return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

function pathsIn(files, label) {
  if (files === undefined) return [];
  if (!isRecord(files)) throw new RequestError("request", `${label} must be a virtual file record`);
  return Object.keys(files);
}

function checkFormatPath(format) {
  if (!isRecord(format) || typeof format.path !== "string") {
    throw new RequestError("request", "format.path must be a virtual path string");
  }
}

function sourceBudget(retainedBytes = 0) {
  const buffers = new Set();
  let viewBytes = retainedBytes;
  let cloneBytes = retainedBytes;
  return function count(value, label, allowText = false) {
    if (allowText && typeof value === "string") {
      viewBytes += value.length;
      cloneBytes += value.length;
    } else if (value instanceof Uint8Array && value.buffer instanceof ArrayBuffer) {
      viewBytes += value.byteLength;
      // The structured clone includes the whole backing buffer of any view.
      if (!buffers.has(value.buffer)) {
        buffers.add(value.buffer);
        cloneBytes += value.buffer.byteLength;
      }
    } else {
      const expected = allowText ? "a string or an unshared Uint8Array" : "an unshared Uint8Array";
      throw new RequestError("request", `${label} must be ${expected}`);
    }
    if (viewBytes > MAX_SOURCE_BYTES || cloneBytes > MAX_SOURCE_BYTES) {
      throw new RequestError("inputLimit", "Source-format job inputs or backing buffers exceed the 64 MiB limit");
    }
  };
}

export function checkSourceFormat(format) {
  checkFormatPath(format);
  if (Object.hasOwn(format, "file")) {
    if (Object.keys(format).some(key => key !== "path" && key !== "file") || !(format.file instanceof Blob)) {
      throw new RequestError("request", "A source format file must be a Blob with a virtual path");
    }
    if (format.file.size > MAX_RETAINED_FORMAT_BYTES) {
      throw new RequestError("inputLimit", "Retained format exceeds the 96 MiB upload limit");
    }
    return;
  }
  if (Object.keys(format).some(key => key !== "path" && key !== "bytes")) {
    throw new RequestError("request", "A source format can only contain path and bytes");
  }
  const bytes = format.bytes;
  if (bytes instanceof Uint8Array && bytes.buffer instanceof ArrayBuffer && bytes.byteLength > MAX_SOURCE_BYTES) {
    if (bytes.byteLength > MAX_RETAINED_FORMAT_BYTES || bytes.buffer.byteLength > MAX_RETAINED_FORMAT_BYTES) {
      throw new RequestError("inputLimit", "Retained format or its backing buffer exceeds the 96 MiB upload limit");
    }
    return;
  }
  sourceBudget()(bytes, "format.bytes");
}

export function checkSourcePasses({rerun, maxPasses, bibtex}) {
  if (rerun !== undefined && typeof rerun !== "boolean") {
    throw new RequestError("request", "rerun must be a boolean.");
  }
  if (bibtex !== undefined && typeof bibtex !== "boolean") {
    throw new RequestError("request", "bibtex must be a boolean.");
  }
  if (maxPasses !== undefined && (!Number.isInteger(maxPasses) || maxPasses < 2 || maxPasses > 16)) {
    throw new RequestError("request", "maxPasses must be an integer from 2 to 16.");
  }
}

// Bound the source data before structured cloning. The adapter checks exact
// UTF-8 sizes and validates the virtual project manifest before staging it.
export function checkSourcePayload(request, retainedBytes) {
  if (!isRecord(request) || (retainedBytes === undefined && !isRecord(request.format))) {
    throw new RequestError("request", "Source-format compilation requires a format with a path and bytes");
  }
  checkSourcePasses(request);
  const { format } = request;
  if (retainedBytes === undefined) {
    checkFormatPath(format);
  } else if (Object.hasOwn(request, "format")) {
    throw new RequestError("request", "A retained-format job must omit format bytes");
  }
  const count = sourceBudget(retainedFormatCharge(retainedBytes ?? 0));
  if (retainedBytes === undefined) count(format.bytes, "format.bytes");
  checkInputs(request, count);
}

export function checkCaptureFields(request) {
  if (!isRecord(request)) throw new RequestError("request", "initialization must describe a virtual TeX project.");
  for (const key of Object.keys(request)) {
    if (!captureFields.has(key)) throw new RequestError("request", "Unknown initialization field " + key + ".");
  }
}

export function checkSourceCapture(request) {
  checkCaptureFields(request);
  checkInputs(request, sourceBudget());
}

function checkInputs({ source, files, binaryFiles }, count) {
  const sources = pathsIn(files, "files");
  const binaries = pathsIn(binaryFiles, "binaryFiles");
  if (sources.length + binaries.length > MAX_SOURCE_FILES) {
    throw new RequestError("inputLimit", `Source-format projects are limited to ${MAX_SOURCE_FILES} virtual input files`);
  }

  count(source, "source", true);
  for (const path of sources) count(files[path], `Source file ${JSON.stringify(path)}`, true);
  for (const path of binaries) count(binaryFiles[path], `Binary file ${JSON.stringify(path)}`);
}

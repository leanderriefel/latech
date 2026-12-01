const MAX_SOURCE_BYTES = 64 * 1024 * 1024;
const MAX_SOURCE_FILES = 1024;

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
  if (Object.keys(format).some(key => key !== "path" && key !== "bytes")) {
    throw new RequestError("request", "A source format can only contain path and bytes");
  }
  sourceBudget()(format.bytes, "format.bytes");
}

// Bound the source data before structured cloning. The adapter checks exact
// UTF-8 sizes and validates the virtual project manifest before staging it.
export function checkSourcePayload(request, retainedBytes) {
  if (!isRecord(request) || (retainedBytes === undefined && !isRecord(request.format))) {
    throw new RequestError("request", "Source-format compilation requires a format with a path and bytes");
  }
  const { source, format, files, binaryFiles } = request;
  if (retainedBytes === undefined) {
    checkFormatPath(format);
  } else if (Object.hasOwn(request, "format")) {
    throw new RequestError("request", "A retained-format job must omit format bytes");
  }
  const sources = pathsIn(files, "files");
  const binaries = pathsIn(binaryFiles, "binaryFiles");
  if (sources.length + binaries.length > MAX_SOURCE_FILES) {
    throw new RequestError("inputLimit", `Source-format projects are limited to ${MAX_SOURCE_FILES} virtual input files`);
  }

  const count = sourceBudget(retainedBytes);
  if (retainedBytes === undefined) count(format.bytes, "format.bytes");
  count(source, "source", true);
  for (const path of sources) count(files[path], `Source file ${JSON.stringify(path)}`, true);
  for (const path of binaries) count(binaryFiles[path], `Binary file ${JSON.stringify(path)}`);
}

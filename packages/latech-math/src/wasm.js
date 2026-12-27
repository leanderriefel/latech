const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", {fatal:true});
const MAX_OUTPUT = 32 * 1024 * 1024;
const typedArrayPrototype = Object.getPrototypeOf(Uint8Array.prototype);
const typedArrayBuffer = Object.getOwnPropertyDescriptor(typedArrayPrototype, "buffer").get;
const typedArrayByteLength = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteLength").get;
const typedArrayByteOffset = Object.getOwnPropertyDescriptor(typedArrayPrototype, "byteOffset").get;

export function attachedLength(view, allowShared = false) {
  try {
    const buffer = typedArrayBuffer.call(view);
    const shared = typeof SharedArrayBuffer !== "undefined" && buffer instanceof SharedArrayBuffer;
    if (!(buffer instanceof ArrayBuffer) && !(allowShared && shared)) return -1;
    new Uint8Array(buffer, 0, 0);
    return typedArrayByteLength.call(view);
  } catch {
    return -1;
  }
}

export function viewOf(view, length) {
  const buffer = typedArrayBuffer.call(view);
  return new Uint8Array(buffer, typedArrayByteOffset.call(view), length);
}

export async function compile(source) {
  if (typeof source === "string") source = new URL(source, new URL("../", import.meta.url));
  if (source instanceof URL) {
    source = source.protocol === "file:"
      ? await (await import("node:fs/promises")).readFile(source)
      : await fetch(source);
  }
  if (typeof Response !== "undefined" && source instanceof Response) {
    if (!source.ok) throw new Error("Could not load Latech WASM: HTTP " + source.status);
    source = source.headers.get("content-type")?.split(";")[0] === "application/wasm" && WebAssembly.compileStreaming
      ? await WebAssembly.compileStreaming(source)
      : await source.arrayBuffer();
  }
  return source instanceof WebAssembly.Module ? source : WebAssembly.compile(source);
}

export async function instantiate(source) {
  return WebAssembly.instantiate(await compile(source), {});
}

function bytes(e, pointer, size, limit) {
  const offset = pointer >>> 0;
  if (!Number.isInteger(size) || size < 0 || size > limit || offset + size > e.memory.buffer.byteLength) {
    throw new Error("Invalid Latech WASM memory range");
  }
  return new Uint8Array(e.memory.buffer, offset, size);
}

export function withInput(e, input, run) {
  const size = Math.max(input.length, 1);
  const p = e.blood_alloc(size, 16) >>> 0;
  if (!p) throw new Error("Could not allocate the request buffer");
  try {
    bytes(e, p, input.length, input.length).set(input);
    return run(p, input.length);
  } finally {
    e.blood_free(p, size);
  }
}

export function slices(e, fn, request, limit = MAX_OUTPUT) {
  const input = request instanceof Uint8Array ? request : encoder.encode(JSON.stringify(request));
  return withInput(e, input, p => {
    // Even empty documents carry the native command list. Cover a typical diagnostics
    // response on the first pass, without rerunning the parser after sizing.
    let capacity = Math.min(limit, Math.max(16384, input.length));
    for (let attempt = 0; attempt < 2; ++attempt) {
      const out = e.blood_alloc(capacity, 16) >>> 0;
      if (!out) throw new Error("Could not allocate the output buffer");
      let length;
      try {
        length = fn(p, input.length, out, capacity) >>> 0;
        if (!length || length > limit) throw new Error("Invalid Latech WASM output length");
        if (length <= capacity) return JSON.parse(decoder.decode(bytes(e, out, length, limit)));
      } finally {
        e.blood_free(out, capacity);
      }
      capacity = length;
    }
    throw new Error("Unstable Latech WASM output length");
  });
}

export function legacyResponse(e) {
  return JSON.parse(decoder.decode(bytes(e, e.latech_output_ptr(), e.latech_output_len(), MAX_OUTPUT)));
}

export function binary(e, envelope, key) {
  const value = envelope.binary ?? envelope.result[key];
  const limit = key === "bytes" ? 96 * 1024 * 1024 : MAX_OUTPUT;
  if (Array.isArray(value)) {
    if (value.length > limit || value.some(n => !Number.isInteger(n) || n < 0 || n > 255)) {
      throw new Error("Invalid binary data in WASM response");
    }
    return Uint8Array.from(value);
  }
  if (!e.latech_binary_ptr || !e.latech_binary_len) throw new Error("Missing binary data in WASM response");
  return bytes(e, e.latech_binary_ptr(), e.latech_binary_len(), limit).slice();
}

export function execute(e, plan, data) {
  const {request, byteLength, parts} = plan;
  const maxInput = e.latech_max_input_len?.() ?? 1048576;
  for (let i = 0; i < data.bytes.length; ++i) {
    const length = attachedLength(data.bytes[i]);
    if (length < 0 || length !== data.sizes[i]) {
      throw new TypeError("Input bytes became detached or changed during the call");
    }
  }
  if (parts?.length && request.operation === "compilePdf" && e.latech_compile_pdf_source_abi_version?.() !== 1) {
    if (byteLength > maxInput) return {ok:false,error:{code:"inputLimit",message:"Binary files exceed input limit"}};
    for (const [path, part] of data.binaries) {
      const view = viewOf(data.bytes[part], data.sizes[part]);
      request.binaryFiles[path] = Array.from(view);
    }
  }
  const raw = encoder.encode(JSON.stringify(request));
  if (raw.length > maxInput) return {ok:false,error:{code:"inputLimit",message:"Request exceeds the " + maxInput + " byte input limit"}};
  if (!e.latech_dispatch && e.latech_input_begin(raw.length) !== 1) throw new Error("Could not allocate the Latech request buffer");
  if (parts && !(request.operation === "compilePdf" && e.latech_compile_pdf_source_abi_version?.() !== 1)) {
    const large = request.operation === "loadSourceFormat" && byteLength > e.latech_max_source_input_len();
    const begin = large ? e.latech_source_format_input_begin : e.latech_source_input_begin;
    const max = large ? e.latech_max_source_format_input_len?.() : e.latech_max_source_input_len?.();
    if (!max || byteLength > max) return {ok:false,error:{code:"inputLimit",message:"Source upload exceeds the engine limit"}};
    if (e.latech_dispatch && e.latech_input_begin(raw.length) !== 1) throw new Error("Could not allocate the Latech request buffer");
    if (begin(byteLength) !== 1) return legacyResponse(e);
    const target = bytes(e, e.latech_source_input_ptr(), byteLength, max);
    let at = 0;
    for (const index of parts) {
      const view = viewOf(data.bytes[index], data.sizes[index]);
      target.set(view, at);
      at += data.sizes[index];
    }
    if (at !== byteLength) throw new Error("Source bytes changed during upload");
  }
  if (e.latech_dispatch) return slices(e, e.latech_dispatch, raw);
  bytes(e, e.latech_input_ptr(), raw.length, maxInput).set(raw);
  e.latech_execute();
  return legacyResponse(e);
}

export function uploadFont(e, data) {
  if (!(data instanceof Uint8Array)) throw new TypeError("font bytes must be a Uint8Array");
  if (e.latech_font_abi_version?.() !== 1) throw new Error("This Latech WASM module does not support supplied fonts");
  const length = attachedLength(data, true);
  if (length < 0) throw new TypeError("font bytes must be a Uint8Array");
  const max = e.latech_max_font_bytes();
  if (length > max) return {ok:false,error:{code:"fontLimit",message:"Font exceeds the " + max + " byte font limit"}};
  const view = viewOf(data, length);
  const buffer = typedArrayBuffer.call(data);
  const copy = buffer === e.memory.buffer || !(buffer instanceof ArrayBuffer) ? view.slice() : view;
  if (e.latech_font_begin(length) === 1) {
    bytes(e, e.latech_font_input_ptr(), length, max).set(copy);
    e.latech_font_commit();
  }
  return legacyResponse(e);
}

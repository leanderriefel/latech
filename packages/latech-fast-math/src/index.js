const url = new URL("./fast-math.wasm", import.meta.url);
const bytes = url.protocol === "file:"
  ? await (await import("node:fs/promises")).readFile(url)
  : await (await fetch(url)).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes);
const wasm = instance.exports;
wasm.__wasm_call_ctors?.();
const encoder = new TextEncoder();
const decoder = new TextDecoder();

export class ParseError extends Error {
  constructor(message, position) {
    super(message);
    this.name = "ParseError";
    this.position = position;
  }
}

function allocate(size) {
  const pointer = wasm.blood_alloc(size, 16) >>> 0;
  if (!pointer) throw new RangeError("Fast Math allocation failed");
  return pointer;
}

// The dense corpus fits in 1 KiB of input but needs more than 1 KiB of MathML.
// Reserve one reusable block. Nested renders from trust callbacks and
// larger requests use temporary allocations.
const inputSize = 1024;
const outputSize = 2048;
let workspace = 0;
let inUse = false;

export function renderToString(source, options) {
  if (typeof source !== "string") throw new TypeError("Expected a TeX expression string");
  // TextEncoder replaces lone surrogates. Pass those strings losslessly to
  // Blood so it can diagnose the original code unit at its source position.
  const utf16 = /[\uD800-\uDFFF]/u.test(source);
  const trust = options?.trust;
  const callback = typeof trust === "function";
  const flags = Number(options?.displayMode === true) | (trust === true ? 2 : 0) |
    (callback ? 4 : 0) | (utf16 ? 8 : 0);
  const decisions = [];
  // Each UTF-16 code unit needs at most three UTF-8 bytes.
  const size = Math.max(source.length * (utf16 ? 2 : 3), 1);
  const reuse = !inUse && size <= inputSize;
  const ptr = reuse ? (workspace ||= allocate(inputSize + outputSize)) : allocate(size);
  if (reuse) inUse = true;
  try {
    let written;
    if (utf16) {
      const view = new DataView(wasm.memory.buffer, ptr, size);
      for (let i = 0; i < source.length; i++) view.setUint16(2 * i, source.charCodeAt(i), true);
      written = source.length * 2;
    } else {
      const input = new Uint8Array(wasm.memory.buffer, ptr, size);
      written = encoder.encodeInto(source, input).written;
    }
    let capacity = outputSize;
    for (;;) {
      const sizeOut = capacity + decisions.length;
      const shared = reuse && sizeOut <= outputSize;
      const out = shared ? ptr + inputSize : allocate(sizeOut);
      let length;
      try {
        if (decisions.length) {
          new Uint8Array(wasm.memory.buffer, out + capacity, decisions.length).set(decisions);
        }
        length = wasm.latech_render(ptr, written, flags, out + capacity, decisions.length, out, capacity) >>> 0;
        if (length === 0) throw new Error("Fast Math rendering failed");
        if (length <= capacity) {
          const result = decoder.decode(new Uint8Array(wasm.memory.buffer, out, length));
          if (result.startsWith("<")) return result;
          const { message, position, trust: context } = JSON.parse(result);
          if (context) {
            decisions.push(trust(context) ? 1 : 0);
            continue;
          }
          throw new ParseError(message, position);
        }
      } finally {
        if (!shared) wasm.blood_free(out, sizeOut);
      }
      capacity = length;
    }
  } finally {
    if (reuse) inUse = false;
    else wasm.blood_free(ptr, size);
  }
}

export function render(source, element, options) {
  element.innerHTML = renderToString(source, options);
}

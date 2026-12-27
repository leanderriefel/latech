// The generated browser page embeds this same bridge and benchmark module.
// Neither renderer calls the controller inside a timed interval.
export async function controller(bytes) {
  bytes ??= await (await import("node:fs/promises")).readFile(
    new URL("../../../target/latech-fast-math-benchmark/bench.wasm", import.meta.url),
  );
  const {instance} = await WebAssembly.instantiate(bytes);
  const wasm = instance.exports;
  wasm.__wasm_call_ctors?.();
  const encode = new TextEncoder();
  const decode = new TextDecoder("utf-8", {fatal:true});
  function allocate(length) {
    const ptr = wasm.blood_alloc(length, 16) >>> 0;
    if (!ptr) throw new RangeError("Cannot allocate benchmark transfer buffer");
    return ptr;
  }
  function call(task, body = null) {
    const input = encode.encode(JSON.stringify(body));
    const ptr = allocate(input.length);
    try {
      new Uint8Array(wasm.memory.buffer, ptr, input.length).set(input);
      for (let capacity = task === 3 ? 2 ** 21 : task === 0 ? 65536 : 256; capacity <= 2 ** 24;) {
        const out = allocate(capacity);
        let length;
        try {
          length = wasm.latech_benchmark(task, ptr, input.length, out, capacity) >>> 0;
          if (!length) throw new Error("Invalid benchmark request");
          if (length <= capacity) {
            return JSON.parse(decode.decode(new Uint8Array(wasm.memory.buffer, out, length)));
          }
        } finally {
          wasm.blood_free(out, capacity);
        }
        capacity = length;
      }
      throw new RangeError("Oversized benchmark response");
    } finally {
      wasm.blood_free(ptr, input.length);
    }
  }
  return {
    plan:call(0),
    calibrate(measure, browser) {
      let passes = 1;
      for (;;) {
        const next = call(1, {browser, passes, ms:measure(passes)});
        if (!next.passes) throw new Error("Cannot calibrate the timer");
        if (next.ready) return next.passes;
        passes = next.passes;
      }
    },
    stats:(values, calls = 0) => call(2, {values, calls}),
    expressions:() => call(3),
  };
}

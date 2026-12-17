#!/usr/bin/env node
import assert from "node:assert/strict";
import { access, readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const wasmPath = resolve(process.argv[2] ?? resolve(packageRoot, "latech_wasm.wasm"));
const bridgePath = resolve(process.argv[3] ?? resolve(packageRoot, "dist/index.js"));
const {
  createLatechMath, init, makeSourceFormat, loadSourceFormat,
  compileSourcePdf, compileSourceDvi, ParseError,
} = await import(pathToFileURL(bridgePath).href);

const MINIMAL_INIT = String.raw`\catcode123=1 \catcode125=2 \dump`;
const SHIPOUT = String.raw`\shipout\vbox{\hrule width 20pt height 2pt}\end`;
const results = [];

async function check(name, action) {
  try {
    results.push({ name, status: "PASS", observations: await action() });
  } catch (error) {
    results.push({ name, status: "FAIL", reason: error.stack ?? String(error) });
  }
}

async function failure(action) {
  try {
    await action();
  } catch (error) {
    return error;
  }
  throw new Error("expected the operation to fail");
}

await check("wasm-loading-modes", async () => {
  const bytes = new Uint8Array(await readFile(wasmPath));
  const padded = new Uint8Array(bytes.byteLength + 16);
  padded.set(bytes, 16);
  const sources = [
    ["file-url", pathToFileURL(wasmPath)],
    ["file-url-string", pathToFileURL(wasmPath).href],
    ["uint8array", bytes],
    ["offset-view", new Uint8Array(padded.buffer, 16, bytes.byteLength)],
    ["arraybuffer", bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)],
    ["response", new Response(bytes, { status: 200 })],
    ["module", await WebAssembly.compile(bytes)],
  ];
  for (const [label, source] of sources) {
    const engine = await createLatechMath(source);
    assert.equal(engine.renderMath("x^2").width > 0, true, `${label} did not render`);
    assert.equal(engine.supportsSourcePdf, true, `${label} lost source support`);
    engine.dispose();
  }
  try {
    await access(resolve(packageRoot, "latech_wasm.wasm"));
    if (resolve(packageRoot, "latech_wasm.wasm") === wasmPath) {
      const engine = await createLatechMath();
      assert.equal(engine.renderMath("x").width > 0, true, "default loader did not render");
      engine.dispose();
    }
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  const missing = await failure(() => createLatechMath(new Response("missing", { status: 404 })));
  assert.match(missing.message, /HTTP 404/);
  return { sources: sources.map(([label]) => label), missingResponse: missing.message };
});

await check("module-level-source-format-handle", async () => {
  const engine = await init(wasmPath);
  try {
    assert.equal(typeof loadSourceFormat, "function", "module-level loadSourceFormat is missing");
    const snapshot = makeSourceFormat({ source: MINIMAL_INIT });
    assert.equal(snapshot.bytes instanceof Uint8Array, true);
    assert.equal(snapshot.bytes.byteLength > 0, true);
    const handle = loadSourceFormat({ path: "./formats/../kernel.ltf", bytes: snapshot.bytes });
    assert.equal(handle.path, "kernel.ltf");
    assert.equal(handle.byteLength, snapshot.bytes.byteLength);
    assert.equal(handle.disposed, false);
    const page = handle.compileSourcePdf({ source: SHIPOUT });
    assert.equal(page.pageCount, 1);
    assert.equal(Buffer.from(page.pdf.subarray(0, 5)).toString(), "%PDF-");
    const modulePdf = compileSourcePdf({
      format: { path: "kernel.ltf", bytes: snapshot.bytes }, source: SHIPOUT,
    });
    assert.equal(modulePdf.pageCount, 1);
    const dvi = compileSourceDvi({
      format: { path: "kernel.ltf", bytes: snapshot.bytes }, source: SHIPOUT,
    });
    assert.equal(dvi.pageCount, 1);
    assert.equal(dvi.dvi.byteLength > 0, true);
    assert.equal(Buffer.from(compileSourceDvi({
      format: { path: "kernel.ltf", bytes: snapshot.bytes }, source: SHIPOUT,
    }).dvi).equals(Buffer.from(dvi.dvi)), true);
    handle.dispose();
    assert.equal(handle.disposed, true);
    const released = await failure(() => handle.compileSourcePdf({ source: SHIPOUT }));
    assert.equal(released instanceof ParseError, true);
    assert.equal(released.code, "formatHandle");
    handle.dispose();
    return { formatBytes: snapshot.bytes.byteLength, dviBytes: dvi.dvi.byteLength };
  } finally {
    engine.dispose();
  }
});

await check("format-handle-canonical-path", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const cases = [
      ["kernel.ltf", "kernel.ltf"],
      ["./kernel.ltf", "kernel.ltf"],
      ["formats/../kernel.ltf", "kernel.ltf"],
      ["dir\\..\\kernel.ltf", "kernel.ltf"],
      ["nested//kernel.ltf", "nested/kernel.ltf"],
      ["dir/", "dir"],
      ["dir\\sub\\.\\x.ltf", "dir/sub/x.ltf"],
    ];
    for (const [input, expected] of cases) {
      const handle = engine.loadSourceFormat({ path: input, bytes: snapshot.bytes });
      assert.equal(handle.path, expected, `handle path for ${JSON.stringify(input)}`);
      const page = handle.compileSourcePdf({ source: SHIPOUT });
      assert.equal(page.sourceMap.binarySources[0]?.path, expected);
      handle.dispose();
    }
    const inline = engine.compileSourcePdf({
      format: { path: "formats/../inline.ltf", bytes: snapshot.bytes }, source: SHIPOUT,
    });
    assert.equal(inline.sourceMap.binarySources[0]?.path, "inline.ltf");
    return { cases: cases.length };
  } finally {
    engine.dispose();
  }
});

await check("invalid-format-path-errors", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const cases = [
      ["", "input path must be nonempty and contain no NUL"],
      [".", "input path has no filename"],
      ["/", "input path has no filename"],
      ["../x.ltf", "input path escapes the virtual project root"],
      ["a/../../x.ltf", "input path escapes the virtual project root"],
      ["a\0b.ltf", "input path must be nonempty and contain no NUL"],
    ];
    for (const [path, message] of cases) {
      const error = await failure(() => engine.loadSourceFormat({ path, bytes: snapshot.bytes }));
      assert.equal(error instanceof ParseError, true);
      assert.equal(error.code, "files");
      assert.equal(error.message, message);
      const inline = await failure(() => engine.compileSourcePdf({
        format: { path, bytes: snapshot.bytes }, source: SHIPOUT,
      }));
      assert.equal(inline instanceof ParseError, true);
      assert.equal(inline.code, "files");
      assert.equal(inline.message, message);
    }
    return { cases: cases.length };
  } finally {
    engine.dispose();
  }
});

await check("source-project-resource-limits", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const files = count => Object.fromEntries(Array.from({ length: count }, (_, index) => [`dir/f${index}.tex`, ""]));
    const roots = count => Array(count).fill(".");
    const outputs = count => Array.from({ length: count }, (_, index) => `out${index}.aux`);
    for (const request of [
      { format: snapshot, source: SHIPOUT, searchRoots: roots(64) },
      { format: snapshot, source: SHIPOUT, files: files(1024) },
      { format: snapshot, source: SHIPOUT, managedOutputs: outputs(1024) },
    ]) assert.equal(engine.compileSourcePdf(request).pageCount, 1);
    const cases = [
      [{ format: snapshot, source: SHIPOUT, searchRoots: roots(65) }, "searchRoots exceeds the 64 item limit"],
      [{ format: snapshot, source: SHIPOUT, files: files(1025) }, "Source projects are limited to 1024 virtual input files"],
      [{ format: snapshot, source: SHIPOUT, managedOutputs: outputs(1025) }, "managedOutputs exceeds the 1024 item limit"],
      [{ format: snapshot, source: SHIPOUT, maxTokens: 0 }, "maxTokens"],
      [{ format: snapshot, source: SHIPOUT, maxTokens: 160_000_001 }, "maxTokens"],
    ];
    for (const [request, message] of cases) {
      const error = await failure(() => engine.compileSourcePdf(request));
      if (message.startsWith("maxTokens")) {
        assert.equal(error instanceof TypeError, true);
        assert.match(error.message, /maxTokens must be an integer/);
      } else {
        assert.equal(error instanceof ParseError, true);
        assert.equal(error.code, "inputLimit");
        assert.match(error.message, new RegExp(message.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
      }
    }
    const captureTooLarge = await failure(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, maxTokens: 512_000_001,
    }));
    assert.equal(captureTooLarge instanceof TypeError, true);
    assert.match(captureTooLarge.message, /512000000/);
    return { accepted: 3, rejected: cases.length + 1 };
  } finally {
    engine.dispose();
  }
});

await check("clock-and-error-validation", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const source = String.raw`\documentclass{article}\begin{document}Clock.\end{document}`;
    const valid = engine.compilePdf(source, {
      clock: { year: 2026, month: 12, day: 12, time: 1046, second: 36, utcOffsetMinutes: 0 },
    });
    assert.equal(Buffer.from(valid.pdf.subarray(0, 5)).toString(), "%PDF-");
    for (const clock of [
      { year: 2026, month: 2, day: 29, time: 0 },
      { year: 2026, month: 12, day: 12, time: 1046, second: 0 },
      { year: 2026, month: 12, day: 12, time: 1440 },
    ]) {
      const error = await failure(() => engine.compilePdf(source, { clock }));
      assert.equal(error instanceof TypeError, true);
    }
    const unicode = await failure(() => engine.makeSourceFormat({ source: "ascii\ud800" }));
    assert.equal(unicode instanceof TypeError, true);
    assert.match(unicode.message, /valid Unicode/);
    return { pages: valid.pageCount, invalidClocks: 3 };
  } finally {
    engine.dispose();
  }
});

if (process.env.LATECH_PARITY_LARGE === "1") {
  await check("large-source-format-upload-path", async () => {
    const engine = await createLatechMath(wasmPath);
    try {
      const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
      const big = new Uint8Array(64 * 1024 * 1024 + 1);
      const badPath = await failure(() => engine.loadSourceFormat({ path: "../bad.ltf", bytes: big }));
      assert.equal(badPath instanceof ParseError, true);
      assert.equal(badPath.code, "files");
      const decoded = await failure(() => engine.loadSourceFormat({ path: "big.ltf", bytes: big }));
      assert.equal(decoded instanceof ParseError, true);
      assert.equal(decoded.code, "format");
      const handle = engine.loadSourceFormat({ path: "./kernel.ltf", bytes: snapshot.bytes });
      const retained = await failure(() => engine.loadSourceFormat({ path: "big.ltf", bytes: big }));
      assert.equal(retained instanceof ParseError, true);
      assert.equal(retained.code, "formatLimit");
      assert.equal(handle.compileSourcePdf({ source: SHIPOUT }).pageCount, 1);
      handle.dispose();
      const huge = new Uint8Array(96 * 1024 * 1024 + 1);
      const tooLarge = await failure(() => engine.loadSourceFormat({ path: "huge.ltf", bytes: huge }));
      assert.equal(tooLarge instanceof ParseError, true);
      assert.equal(tooLarge.code, "inputLimit");
      assert.match(tooLarge.message, /100663296/);
      return { largeBytes: big.byteLength, retainedHandlePreserved: true };
    } finally {
      engine.dispose();
    }
  });
}

const passed = results.filter(result => result.status === "PASS").length;
console.log(JSON.stringify({ passed, total: results.length, results }, null, 2));
process.exitCode = passed === results.length ? 0 : 1;

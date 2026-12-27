#!/usr/bin/env node
import assert from "node:assert/strict";
import { isDeepStrictEqual } from "node:util";
import { access, readFile, stat } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const compareAnalysis = process.argv[2] === "--compare-analysis";
const compareRenderer = process.argv[2] === "--compare-renderer";
const compareOnly = compareAnalysis || compareRenderer;
const bridgeOnly = process.argv[2] === "--bridge-only";
const rendererOnly = process.argv[2] === "--renderer-only";
const wasmPath = resolve((bridgeOnly || compareOnly || rendererOnly ? undefined : process.argv[2]) ?? resolve(packageRoot, "latech_wasm.wasm"));
const bridgePath = resolve((compareOnly || rendererOnly ? undefined : process.argv[3]) ?? resolve(packageRoot, "dist/index.js"));
const {
  createLatechAnalyzer, createLatechMath, createLatechRenderer, init, makeSourceFormat, loadSourceFormat,
  compileSourcePdf, compileSourceDvi, ParseError, LatechMath,
} = await import(pathToFileURL(bridgePath).href);

const MINIMAL_INIT = String.raw`\catcode123=1 \catcode125=2 \dump`;
const SHIPOUT = String.raw`\shipout\vbox{\hrule width 20pt height 2pt}\end`;
const BIBER_BCF = `<?xml version="1.0" encoding="UTF-8"?>
<bcf:controlfile version="3.11" bltxversion="3.21">
  <bcf:datamodel>
    <bcf:entrytypes>
      <bcf:entrytype>book</bcf:entrytype>
    </bcf:entrytypes>
    <bcf:fields>
      <bcf:field fieldtype="list" datatype="name">author</bcf:field>
      <bcf:field fieldtype="field" datatype="literal">title</bcf:field>
      <bcf:field fieldtype="field" datatype="datepart">year</bcf:field>
    </bcf:fields>
  </bcf:datamodel>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
  </bcf:bibdata>
  <bcf:section number="0">
    <bcf:citekey order="1" intorder="1">tiny</bcf:citekey>
  </bcf:section>
  <bcf:sortingtemplate name="nty">
    <bcf:sort order="1">
      <bcf:sortitem order="1">title</bcf:sortitem>
    </bcf:sort>
  </bcf:sortingtemplate>
  <bcf:datalist section="0" name="nty/global//global/global/global"
    type="entry" sortingtemplatename="nty"></bcf:datalist>
</bcf:controlfile>`;
const BIBER_BIB = `@book{tiny,
  author = {Ada Lovelace},
  title = {Notes on the Analytical Engine},
  year = {1843}
}`;
function biberSource(bcf) {
  const lines = [
    String.raw`\immediate\openout1=main.bcf`,
    ...bcf.split("\n").map((line) => `\\immediate\\write1{${line}}`),
    String.raw`\immediate\closeout1`,
    String.raw`\openin3=main.aux`,
    String.raw`\ifeof3`,
    String.raw`\immediate\openout3=main.aux`,
    String.raw`\immediate\write3{seen}`,
    String.raw`\immediate\closeout3`,
    String.raw`\else`,
    String.raw`\closein3`,
    String.raw`\openin2=main.bbl`,
    String.raw`\ifeof2`,
    String.raw`\errmessage{missing staged BBL}`,
    String.raw`\else`,
    String.raw`\closein2`,
    String.raw`\fi`,
    String.raw`\fi`,
    String.raw`\shipout\vbox{\hrule width 20pt height 2pt}`,
    String.raw`\end`,
  ];
  return lines.join("\n");
}
const results = [];

async function check(name, action, group = "engine") {
  if (compareOnly || (bridgeOnly && group !== "bridge")) return;
  if (rendererOnly ? group !== "renderer" : group === "renderer") return;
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

async function expectParseError(action, code, message) {
  const error = await failure(action);
  assert.equal(error instanceof ParseError, true, `expected ParseError, got ${error?.constructor?.name}: ${error?.message}`);
  assert.equal(error.code, code);
  if (message !== undefined) assert.equal(error.message, message);
  return error;
}

// Exercise the real Blood adapter and its heap even without a typesetting module.
await check("blood-adapter-slices", async () => {
  const {instantiate, slices} = await import(new URL("../dist/wasm.js", import.meta.url));
  const e = (await instantiate(new URL("../dist/adapter.wasm", import.meta.url))).exports;
  e.__wasm_call_ctors?.();
  const live = new Map();
  let allocations = 0, calls = 0;
  const host = {
    memory:e.memory,
    blood_alloc(size, alignment) {
      assert.equal(alignment, 16);
      const pointer = e.blood_alloc(size, alignment) >>> 0;
      assert.ok(pointer && !live.has(pointer));
      live.set(pointer, size);
      allocations++;
      return pointer;
    },
    blood_free(pointer, size) {
      assert.equal(live.get(pointer), size);
      live.delete(pointer);
      e.blood_free(pointer, size);
    },
  };
  const rendered = slices(host, (...args) => {
    calls++;
    const length = e.latech_adapter(...args);
    e.memory.grow(1); // Simulate an allocator invalidating the host's views.
    return length;
  }, {method:"markup", source:"α" + "&".repeat(9000), error:{message:"<bad>"}});
  assert.equal(rendered.ok, true);
  assert.ok(rendered.result.includes("α" + "&amp;".repeat(9000)));
  assert.equal(calls, 2);
  assert.throws(() => slices(host, () => 0, {}), /output length/);
  assert.throws(() => slices(host, () => 0xffffffff, {}), /output length/);
  assert.throws(() => slices(host, (p,n,out,capacity) => capacity + 1, {}), /Unstable/);
  assert.throws(() => slices(host, () => { throw new Error("dispatch failed"); }, {}), /dispatch failed/);
  assert.equal(live.size, 0);
  return {calls, allocations, outstanding:live.size};
}, "bridge");

await check("blood-dispatch-envelopes", async () => {
  const {instantiate} = await import(new URL("../dist/wasm.js", import.meta.url));
  const e = (await instantiate(new URL("../dist/adapter.wasm", import.meta.url))).exports;
  const requests = [];
  let envelope;
  const exports = {
    ...e,
    latech_dispatch(p, n, out, capacity) {
      const request = new TextDecoder().decode(new Uint8Array(e.memory.buffer, p, n));
      requests.push(JSON.parse(request));
      const data = new TextEncoder().encode(JSON.stringify(envelope));
      if (data.length <= capacity) new Uint8Array(e.memory.buffer, out, capacity).set(data);
      return data.length;
    },
  };
  const api = new LatechMath({exports});
  api.circular = api;
  try {
    envelope = {ok:true, result:{}, binary:[0, 127, 255]};
    assert.deepEqual(api.compilePdf("α").pdf, Uint8Array.of(0, 127, 255));
    assert.equal(requests[0].operation, "compilePdf");
    assert.equal(requests[0].source, "α");
    envelope = {ok:true, result:{rgba:[256]}};
    assert.throws(() => api.rasterizeGlyph("a"), /Invalid binary data/);
    envelope = {ok:false, error:{code:"compile", message:"<bad>"}};
    await expectParseError(() => api.renderMath("x"), "compile", "<bad>");
    assert.match(api.renderToString("x", {throwOnError:false}), /&lt;bad&gt;/);
    assert.throws(() => new LatechMath({exports:{...exports, __wasm_call_ctors:undefined, latech_abi_version:() => 2}}), /Unsupported/);
  } finally { api.dispose(); }
  assert.throws(() => api.analyze("x"), /disposed/);
  return {requests:requests.length};
}, "bridge");

await check("blood-editor-analysis", async () => {
  const analyzer = await createLatechAnalyzer();
  try {
    const text = "\\begin{test}😀\r\nα\\label{a}\\ref{missing}\\end{test}";
    const all = analyzer.analyze(text, {includeTokens:true});
    assert.equal(all.mode, "raw-source");
    assert.equal(all.nodes[all.root].kind, "Document");
    assert.ok(all.nodes.some(node => node.kind === "Environment" && node.name === "test"));
    assert.ok(all.mathCommands.includes("alpha"));
    assert.ok(all.tokens.some(token => token.kind === "Command"));
    const reference = all.symbols.find(symbol => symbol.kind === "LabelReference");
    assert.equal(reference.name, "missing");
    assert.deepEqual(reference.range.start, {line:1, character:15});
    assert.equal(all.diagnostics.find(d => d.code === "L0011").severity, "warning");
    const projected = analyzer.analyze(text, {includeNodes:false, lint:{L0011:"error"}});
    assert.deepEqual(projected.nodes, []);
    assert.deepEqual(projected.symbols, all.symbols.map(s => ({...s, scopeKind:all.nodes[s.scope].kind})));
    assert.equal(projected.diagnostics.find(d => d.code === "L0011").severity, "error");
    const compact = analyzer.analyze(text, {includeSymbols:false, includeNodes:false, lint:{L0011:"off"}});
    assert.deepEqual(compact.symbols, []);
    assert.deepEqual(compact.diagnostics, []);
    await expectParseError(() => analyzer.analyze("x", {lint:{bad:"off"}}), "options");
    return {nodes:all.nodes.length, symbols:all.symbols.length, commands:all.mathCommands.length};
  } finally { analyzer.dispose(); }
}, "bridge");

await check("blood-renderer", async () => {
  const renderer = await createLatechRenderer();
  try {
    const source = String.raw`\half{x}`;
    const options = {macros:{"\\half":"\\frac{1}{2}#1"},displayMode:true};
    const {svg,mathml,sourceMap:map} = renderer.renderMath(source, options);
    assert.match(svg, /<path/);
    assert.match(mathml, /<mfrac>/);
    assert.equal(map.inputOffset, 27);
    assert.deepEqual(map.macroDefinitions, [{name:"\\half",span:{start:0,end:27},body:{start:12,end:25}}]);
    const [expansion] = map.expansions;
    assert.equal(map.names[expansion.name], "half");
    assert.equal(expansion.call.path, "<memory>");
    assert.deepEqual(expansion.call.localSpan, {start:27,end:32});
    assert.equal(renderer.renderToString(source,{...options,output:"mathml"}), mathml);
    assert.equal(renderer.renderToString(source,{...options,output:"svg"}).includes("<math"), false);
    assert.match(renderer.renderToString(source, options), /aria-hidden="true"/);
    const long = renderer.renderMath("x+".repeat(30) + "y");
    assert.ok(long.svg.length > 16384);
    return {svgBytes:long.svg.length, names:map.names.length, inputOffset:map.inputOffset};
  } finally { renderer.dispose(); }
}, "renderer");

await check("blood-renderer-pixels", async () => {
  const renderer = await createLatechRenderer();
  try {
    const options = {pixelsPerEm:27.5, color:[35,80,89,201], subpixelRows:3};
    const source = "\\frac{a}{b}";
    const image = renderer.rasterizeMath(source, options);
    const saved = image.rgba.slice();
    assert.ok(image.rgba instanceof Uint8Array);
    assert.equal(image.rgba.length, image.width * image.height * 4);
    assert.ok(image.rgba.some((n,i) => i % 4 === 3 && n > 0));
    assert.deepEqual(image.mathml, renderer.renderMath(source).mathml);
    const glyph = renderer.rasterizeGlyph("α", options);
    assert.equal(glyph.rgba.length, glyph.width * glyph.height * 4);
    assert.ok(glyph.advance > 0);
    assert.deepEqual(image.rgba, saved);
    await expectParseError(() => renderer.rasterizeGlyph("αβ"), "options");
    await expectParseError(() => renderer.rasterizeGlyph("a", {subpixelRows:0}), "raster");
    return {bitmapBytes:saved.length, glyphBytes:glyph.rgba.length};
  } finally { renderer.dispose(); }
}, "renderer");

await check("blood-renderer-errors", async () => {
  const renderer = await createLatechRenderer();
  try {
    const error = await expectParseError(() => renderer.renderMath("\\foo", {macros:{"\\foo":"\\badcommand"}}), "compile");
    assert.deepEqual(error.inputSpan, {start:0,end:4});
    assert.deepEqual(error.notes[0].span, {start:9,end:20});
    await expectParseError(() => renderer.renderMath("x",{macros:{bad:"x"}}), "options");
    await expectParseError(() => renderer.analyze("x"), "operation");
    assert.match(renderer.renderToString("\\badcommand<&", {throwOnError:false}), /&lt;&amp;/);
    assert.ok(renderer.renderMath("y").width > 0);
    return {code:error.code, inputSpan:error.inputSpan, notes:error.notes.length};
  } finally { renderer.dispose(); }
}, "renderer");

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
    ["streamed-response", new Response(bytes, { headers: { "content-type": "application/wasm" } })],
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

await check("analysis-only-module", async () => {
  const path = resolve(dirname(bridgePath), "adapter.wasm");
  const [size, engineSize] = await Promise.all([path, wasmPath].map(async (file) => (await stat(file)).size));
  assert.ok(size * 10 < engineSize, `analysis module has ${size} bytes`);
  const analyzer = await createLatechAnalyzer(path);
  const engine = await createLatechMath(wasmPath);
  const sources = [
    "", "\ufeff\\section{\u{1f600}}\\label{a}\r\n\\ref{b}", "\\begin{a}{\\end{b}",
    "\\newcommand\\x{y}\\x\n".repeat(2_000), "{".repeat(20_000),
  ];
  try {
    for (const source of sources) {
      for (const options of [undefined, { includeTokens: true }, { includeNodes: false, lint: { L0003: "error" } }]) {
        assert.deepEqual(analyzer.analyze(source, options), engine.analyze(source, options));
      }
    }
    for (const api of [analyzer, engine]) {
      const source = "\\begin{test}😀\r\n\\label{a}\\ref{missing}\\end{test}";
      const compact = api.analyze(source, { includeNodes: false, includeSymbols: false });
      const tokens = api.analyze(source, { includeTokens: true, includeSymbols: false });
      const complete = api.analyze(source);
      assert.deepEqual(compact, { ...complete, symbols: [], nodes: [] });
      assert.deepEqual(tokens, { ...api.analyze(source, { includeTokens: true }), symbols: [] });
      assert.ok(complete.symbols.some(s => s.name === "missing"));
      assert.ok(compact.diagnostics.some(d => d.code === "L0011"));
      assert.throws(() => api.analyze(source, { includeSymbols: 0 }), TypeError);
    }
    for (const [source, code] of [["$x$\ud800", "json"], ["a".repeat(1_048_576), undefined]]) {
      const [actual, expected] = await Promise.all([analyzer, engine].map((it) => failure(() => it.analyze(source))));
      assert.equal(actual.message, expected.message);
      assert.equal(actual.code, expected.code);
      if (code) assert.equal(actual.code, code);
    }
    const unsupported = await failure(() => analyzer.renderMath("x"));
    assert.equal(unsupported.code, "operation");
    assert.throws(() => analyzer.loadFont(new Uint8Array(4)));
  } finally {
    analyzer.dispose();
    engine.dispose();
  }
  return { bytes: size };
});

await check("deferred-analysis-arrays", async () => {
  const engine = await createLatechMath(wasmPath);
  const read = (source = "\\section{a}\\label{b}\\ref{b}") => engine.analyze(source, { includeTokens: true });
  const keys = ["nodes", "symbols", "tokens"];
  const getter = (analysis, key) => Object.getOwnPropertyDescriptor(analysis, key).get;
  try {
    const expected = JSON.parse(JSON.stringify(read()));
    for (const key of keys) {
      assert.equal(expected[key].length > 0, true);
      // Accessors of their own would keep dropped results alive for longer.
      assert.equal(getter(read(), key), getter(read(), key));

      const plain = read();
      const later = read("\\begin{x}");
      assert.deepEqual(plain[key], expected[key], "a later request changed an unread result");
      assert.notDeepEqual(later[key], expected[key]);
      assert.equal(plain[key], plain[key]);
      assert.deepEqual(Object.getOwnPropertyDescriptor(plain, key), {
        configurable: true, enumerable: true, value: plain[key], writable: true,
      });

      const target = read();
      const proxy = new Proxy(target, {});
      assert.deepEqual(proxy[key], expected[key]);
      assert.equal(proxy[key], target[key]);
      const base = read();
      const derived = Object.create(base);
      assert.deepEqual(derived[key], expected[key]);
      assert.equal(derived[key], base[key]);

      const frozen = Object.freeze(read());
      assert.deepEqual(frozen[key], expected[key]);
      assert.equal(frozen[key], frozen[key]);
      assert.throws(() => { frozen[key] = []; }, TypeError);
      assert.deepEqual(frozen[key], expected[key]);

      const assigned = read();
      assigned[key] = [];
      assert.deepEqual(assigned, { ...expected, [key]: [] });
    }
    assert.deepEqual(Object.keys(read()).sort(), Object.keys(expected).sort());
    assert.deepEqual({ ...read() }, expected);
    assert.deepEqual(structuredClone(read()), expected);
  } finally {
    engine.dispose();
  }
  return { keys };
});

await check("module-level-source-format-handle", async () => {
  const engine = await init(wasmPath);
  try {
    assert.equal(typeof loadSourceFormat, "function", "module-level loadSourceFormat is missing");
    const snapshot = makeSourceFormat({ source: MINIMAL_INIT });
    assert.equal(snapshot.bytes instanceof Uint8Array, true);
    assert.equal(snapshot.bytes.byteLength > 0, true);
    if (engine.supportsSourceCodeLimits) {
      const limited = makeSourceFormat({ source: MINIMAL_INIT, codeLimits: "tex82" });
      assert.equal(limited.codeLimits, "tex82");
      const conflict = await failure(() => compileSourcePdf({
        format: limited, source: SHIPOUT, codeLimits: "native",
      }));
      assert.equal(conflict instanceof ParseError, true);
      assert.equal(conflict.code, "options");
    }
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

await check("source-project-early-path-validation", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    let cases = 0;
    const filesError = async (action, message) => {
      await expectParseError(action, "files", message);
      cases++;
    };
    const badPaths = [
      ["", "input path must be nonempty and contain no NUL"],
      [".", "input path has no filename"],
      ["/", "input path has no filename"],
      ["../x.tex", "input path escapes the virtual project root"],
      ["a/../../x.tex", "input path escapes the virtual project root"],
      ["a\0b.tex", "input path must be nonempty and contain no NUL"],
    ];
    for (const [path, message] of badPaths) {
      await filesError(() => engine.compileSourcePdf({ format: snapshot, source: SHIPOUT, path }), message);
      await filesError(() => engine.compileSourceDvi({ format: snapshot, source: SHIPOUT, path }), message);
      await filesError(() => engine.makeSourceFormat({ source: MINIMAL_INIT, path }), message);
    }
    // Main path, source encoding and metadata failures precede upload work and match native ordering.
    await filesError(() => engine.compileSourcePdf({
      format: { path: "../f.ltf", bytes: snapshot.bytes }, source: SHIPOUT, path: ".",
    }), "input path has no filename");
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, path: "../m.tex", maxTokens: 0,
    }), "input path escapes the virtual project root");
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: "bad\ud800", path: "../m.tex",
    }), "input path escapes the virtual project root");
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: ".", outputPath: "../out.ltf",
    }), "input path has no filename");
    for (const [key, message] of [
      ["", "input path must be nonempty and contain no NUL"],
      ["/", "input path has no filename"],
      ["../x.tex", "input path escapes the virtual project root"],
      ["a\0b.tex", "input path must be nonempty and contain no NUL"],
    ]) {
      await filesError(() => engine.compileSourcePdf({ format: snapshot, source: SHIPOUT, files: { [key]: "x" } }), message);
      await filesError(() => engine.compileSourcePdf({
        format: snapshot, source: SHIPOUT, binaryFiles: { [key]: new Uint8Array(1) },
      }), message);
      await filesError(() => engine.makeSourceFormat({ source: MINIMAL_INIT, files: { [key]: "x" } }), message);
    }
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, files: { "a/../b.tex": "1", "b.tex": "2" },
    }), 'Duplicate virtual input path "b.tex"');
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, files: { "./main.tex": "x" },
    }), 'Duplicate virtual input path "main.tex"');
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, binaryFiles: { "./main.tex": new Uint8Array(1) },
    }), 'Duplicate virtual input path "main.tex"');
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT,
      files: { "a/../x.tex": "1" }, binaryFiles: { "x.tex": new Uint8Array(1) },
    }), 'Duplicate virtual input path "x.tex"');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", outputPath: "./x.tex",
    }), 'Duplicate virtual input path "x.tex"');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", files: { "x.ltf": "x" },
    }), 'Duplicate virtual input path "x.ltf"');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", outputPath: "y.ltf", files: { "./y.ltf": "x" },
    }), 'Duplicate virtual input path "y.ltf"');
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, files: { "../x.tex": "bad\ud800" },
    }), "input path escapes the virtual project root");
    await filesError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, binaryFiles: { "../x.tfm": "not bytes" },
    }), "input path escapes the virtual project root");
    for (const [roots, message] of [
      [[""], "input path must be nonempty and contain no NUL"],
      [["./"], "input path has no filename"],
      [["../root"], "input path escapes the virtual project root"],
      [["a/.."], "input path has no filename"],
      [["a\0b"], "input path must be nonempty and contain no NUL"],
    ]) {
      await filesError(() => engine.compileSourcePdf({ format: snapshot, source: SHIPOUT, searchRoots: roots }), message);
      await filesError(() => engine.makeSourceFormat({ source: MINIMAL_INIT, searchRoots: roots }), message);
    }
    assert.equal(engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, searchRoots: [".", "/", "dir/", "dir\\sub"],
    }).pageCount, 1);
    for (const [outputs, message] of [
      [[""], "input path must be nonempty and contain no NUL"],
      [["../out.aux"], "input path escapes the virtual project root"],
      [["a/.."], "input path has no filename"],
      [["./main.tex"], 'Managed output "main.tex" refers to a protected input'],
      [["./k.ltf"], 'Managed output "k.ltf" refers to a protected input'],
      [["font.tfm"], 'Managed output "font.tfm" refers to a protected input'],
    ]) {
      await filesError(() => engine.compileSourcePdf({
        format: { path: "./k.ltf", bytes: snapshot.bytes }, source: SHIPOUT,
        files: { "notes.tex": "hi" }, binaryFiles: { "font.tfm": new Uint8Array(1) }, managedOutputs: outputs,
      }), message);
    }
    const handle = engine.loadSourceFormat({ path: "./retained.ltf", bytes: snapshot.bytes });
    try {
      await filesError(() => handle.compileSourcePdf({
        source: SHIPOUT, managedOutputs: ["./retained.ltf"],
      }), 'Managed output "retained.ltf" refers to a protected input');
    } finally {
      handle.dispose();
    }
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", managedOutputs: ["./x.tex"],
    }), 'Managed output "x.tex" refers to a protected input');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", managedOutputs: ["./x.ltf"],
    }), 'Managed output "x.ltf" refers to a protected input');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", outputPath: "y.ltf", managedOutputs: ["./y.ltf"],
    }), 'Managed output "y.ltf" refers to a protected input');
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "x.tex", outputPath: "y.ltf",
      binaryFiles: { "f.tfm": new Uint8Array(1) }, managedOutputs: ["f.tfm"],
    }), 'Managed output "f.tfm" refers to a protected input');
    assert.equal(engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, files: { "notes.tex": "hi" }, managedOutputs: ["notes.tex"],
    }).pageCount, 1);
    assert.equal(engine.makeSourceFormat({
      source: MINIMAL_INIT, files: { "notes.tex": "hi" }, managedOutputs: ["notes.tex"],
    }).inputMode, "unicode");
    for (const [outputPath, message] of [
      ["", "input path must be nonempty and contain no NUL"],
      ["/", "input path has no filename"],
      ["../out.ltf", "input path escapes the virtual project root"],
      ["a\0b.ltf", "input path must be nonempty and contain no NUL"],
    ]) {
      await filesError(() => engine.makeSourceFormat({ source: MINIMAL_INIT, outputPath }), message);
    }
    await filesError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, path: "a/..hidden",
    }), "input path has no filename");
    for (const [path, expected] of [
      ["dir/foo.tex", "dir/foo.ltf"],
      ["foo.", "foo.ltf"],
      [".hidden", ".hidden.ltf"],
      ["a/b.tar.gz", "a/b.tar.ltf"],
    ]) {
      assert.equal(engine.makeSourceFormat({ source: MINIMAL_INIT, path }).path, expected);
      cases++;
    }
    for (const field of ["fontMap", "encodings", "unicodeMap", "psHeaders", "eps"]) {
      const backend = field === "psHeaders" || field === "eps" ? { backend: "dvips" } : {};
      for (const [target, message] of [
        ["", "input path must be nonempty and contain no NUL"],
        ["../x.resource", "input path escapes the virtual project root"],
        ["a/..", "input path has no filename"],
        ["a\0b.resource", "input path must be nonempty and contain no NUL"],
      ]) {
        await filesError(() => engine.compileSourcePdf({
          format: snapshot, source: SHIPOUT, ...backend, [field]: { binding: target },
        }), message);
      }
    }
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, psHeaders: { "tex.pro": "missing" },
    }), "options", "psHeaders requires the dvips backend");
    cases++;
    assert.equal(engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, fontMap: { binding: "dir\\sub\\x.pfb" },
    }).pageCount, 1);
    return { cases };
  } finally {
    engine.dispose();
  }
});

await check("source-resource-map-binding-limits", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const bindings = count => Object.fromEntries(Array.from(
      { length: count }, (_, index) => [`binding${index}`, "fonts/unused.pfb"],
    ));
    const dvipsShipout = String.raw`\pdfoutput=0 \shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const texPro = [
      "/TeXDict 300 dict def TeXDict begin",
      "/@start { pop pop pop pop pop pop } def",
      "/bop { pop pop } def",
      "/eop { showpage } def",
      "/a { pop pop } def",
      "/v { pop pop pop pop } def",
      "/p {} def",
      "end",
      "",
    ].join("\n");
    const files = { "dvips/tex.pro": texPro };
    for (const field of ["fontMap", "encodings", "unicodeMap", "psHeaders", "eps"]) {
      const dvips = field === "psHeaders" || field === "eps";
      const backend = dvips ? { backend: "dvips", files } : {};
      const source = dvips ? dvipsShipout : SHIPOUT;
      const acceptedBindings = field === "psHeaders"
        ? { "tex.pro": "dvips/tex.pro", ...bindings(255) }
        : bindings(256);
      const acceptedOptions = field === "eps"
        ? { ...backend, psHeaders: { "tex.pro": "dvips/tex.pro" } }
        : backend;
      const accepted = engine.compileSourcePdf({
        format: snapshot, source, ...acceptedOptions, [field]: acceptedBindings,
      });
      assert.equal(accepted.pageCount, 1);
      assert.equal(Buffer.from(accepted.pdf.subarray(0, 5)).toString(), "%PDF-");
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source, ...backend, [field]: bindings(257),
      }), "inputLimit", `${field} exceeds the 256 binding limit`);
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source, ...backend, [field]: { "": "fonts/unused.pfb" },
      }), "options", `${field} binding names must be nonempty`);
    }
    const PFB_PATH = "fonts/type1/cmr10.pfb";
    const JOB = String.raw`\font\f=test \f\shipout\hbox{A}\end`;
    const tfm = new Uint8Array(56);
    const view = new DataView(tfm.buffer);
    for (const [index, value] of [14, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 0].entries()) {
      view.setUint16(index * 2, value, false);
    }
    for (const [index, value] of [0, 10 << 20, 1 << 24, 0, 1 << 19, 0, 0, 0].entries()) {
      view.setUint32(24 + index * 4, value, false);
    }
    const pfb = new Uint8Array(await readFile(resolve(packageRoot, "../../conformance/fixtures/type1/cmr10.pfb")));
    const binaryFiles = { "test.tfm": tfm, [PFB_PATH]: pfb };
    const single = engine.compileSourcePdf({
      format: snapshot, source: JOB, binaryFiles, fontMap: { test: PFB_PATH },
    });
    const full = {
      test: PFB_PATH,
      ...Object.fromEntries(Array.from({ length: 255 }, (_, index) => [`extra${index}`, PFB_PATH])),
    };
    assert.equal(Object.keys(full).length, 256);
    const limited = engine.compileSourcePdf({
      format: snapshot, source: JOB, binaryFiles, fontMap: full,
    });
    assert.equal(Buffer.from(limited.pdf).equals(Buffer.from(single.pdf)), true);
    return {
      maps: 5,
      acceptedBindings: 256,
      rejectedBindings: 257,
      pdfBytes: single.pdf.byteLength,
    };
  } finally {
    engine.dispose();
  }
});

await check("compile-pdf-paths-and-binary-upload", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const source = String.raw`\documentclass{article}\begin{document}Binary upload.\end{document}`;
    for (const [path, message] of [
      ["", "input path must be nonempty and contain no NUL"],
      [".", "input path has no filename"],
      ["../x.tex", "input path escapes the virtual project root"],
    ]) {
      await expectParseError(() => engine.compilePdf(source, { path }), "files", message);
    }
    await expectParseError(() => engine.compilePdf(source, {
      path: ".", files: { "../x.tex": "x" },
    }), "files", "input path has no filename");
    await expectParseError(() => engine.compilePdf(source, {
      files: { "../x.tex": "x" },
    }), "files", "input path escapes the virtual project root");
    await expectParseError(() => engine.compilePdf(source, {
      binaryFiles: { "../x.tfm": new Uint8Array(1) },
    }), "files", "input path escapes the virtual project root");
    const normalized = engine.compilePdf(source, { path: "dir\\sub\\.\\x.tex" });
    assert.equal(normalized.sourceMap.sources[0]?.path, "dir/sub/x.tex");
    const duplicate = engine.compilePdf(source, {
      files: { "a/../b.tex": "\\section{A}", "b.tex": "\\section{B}" },
    });
    assert.equal(duplicate.pageCount, 1);
    const tfm = new Uint8Array(36 * 4);
    const view = new DataView(tfm.buffer);
    for (const [index, value] of [36, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 22].entries()) {
      view.setUint16(index * 2, value, false);
    }
    for (const [index, value] of [0, 10 << 20, 1 << 24, 0, 1 << 19].entries()) {
      view.setUint32(24 + index * 4, value, false);
    }
    const fontSource = String.raw`\documentclass{article}
\begin{document}
\font\face=single at 10pt
{\face A}
\end{document}`;
    const fontError = await expectParseError(() => engine.compilePdf(fontSource, {
      binaryFiles: { "dir/../single.tfm": tfm },
    }), "compile");
    const loaded = fontError.sourceMap?.binarySources.find(source => source.path === "single.tfm");
    assert.equal(loaded?.byteLength, tfm.byteLength);
    assert.equal(loaded?.loadedFrom.path, "main.tex");
    const large = new Uint8Array(1024 * 1024 + 1);
    if (engine.supportsCompilePdfSourceUpload) {
      const document = engine.compilePdf(source, { binaryFiles: { "large.tfm": large } });
      assert.equal(document.pageCount, 1);
      assert.equal(Buffer.from(document.pdf.subarray(0, 5)).toString(), "%PDF-");
    } else {
      await expectParseError(() => engine.compilePdf(source, {
        binaryFiles: { "large.tfm": large },
      }), "inputLimit", "Binary files exceed the 1 MiB decoded input limit");
    }
    return {
      upload: engine.supportsCompilePdfSourceUpload,
      largeInput: engine.supportsCompilePdfSourceUpload ? "accepted" : "rejected",
      fontMetricBytes: tfm.byteLength,
    };
  } finally {
    engine.dispose();
  }
});

await check("source-managed-output-limit", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const grants = count => Array.from(
      { length: count }, (_, index) => index === 0 ? "main.aux" : `extra${index}.aux`,
    );
    const source = String.raw`\immediate\openout1=main.aux\immediate\write1{managed}\immediate\closeout1\shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const files = { "main.aux": "old" };
    const rejectedGrant = await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source, files,
    }), "compile");
    assert.match(rejectedGrant.message, /Generated output "main\.aux" refers to an input dependency/);
    const single = engine.compileSourcePdf({
      format: snapshot, source, files, managedOutputs: ["main.aux"],
    });
    assert.equal(single.pageCount, 1);
    assert.equal(single.sourceMap.generatedFiles.find(file => file.path === "main.aux")?.text, "managed\n");
    const full = engine.compileSourcePdf({
      format: snapshot, source, files, managedOutputs: grants(256),
    });
    assert.equal(full.pageCount, 1);
    assert.equal(Buffer.from(full.pdf).equals(Buffer.from(single.pdf)), true);
    assert.deepEqual(full.sourceMap.generatedFiles, single.sourceMap.generatedFiles);
    const limits = [
      ["compileSourcePdf", request => engine.compileSourcePdf(request), SHIPOUT],
      ["compileSourceDvi", request => engine.compileSourceDvi(request), SHIPOUT],
    ];
    for (const [label, compile, jobSource] of limits) {
      const request = managedOutputs => ({ format: snapshot, source: jobSource, managedOutputs });
      const accepted = compile(request(grants(256)));
      assert.equal(accepted.pageCount, 1, label + " should accept 256 managed outputs");
      await expectParseError(() => compile(request(grants(257))), "inputLimit",
        "managedOutputs exceeds the 256 item limit");
    }
    const captured = engine.makeSourceFormat({ source: MINIMAL_INIT, managedOutputs: grants(256) });
    assert.equal(captured.bytes.byteLength > 0, true);
    await expectParseError(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, managedOutputs: grants(257),
    }), "inputLimit", "managedOutputs exceeds the 256 item limit");
    return {
      singlePdfBytes: single.pdf.byteLength,
      fullPdfBytes: full.pdf.byteLength,
      accepted: 256,
      rejected: 257,
    };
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
      { format: snapshot, source: SHIPOUT, managedOutputs: outputs(256) },
    ]) assert.equal(engine.compileSourcePdf(request).pageCount, 1);
    const cases = [
      [{ format: snapshot, source: SHIPOUT, searchRoots: roots(65) }, "searchRoots exceeds the 64 item limit"],
      [{ format: snapshot, source: SHIPOUT, files: files(1025) }, "Source projects are limited to 1024 virtual input files"],
      [{ format: snapshot, source: SHIPOUT, managedOutputs: outputs(257) }, "managedOutputs exceeds the 256 item limit"],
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

await check("source-code-limits", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    if (!engine.supportsSourceCodeLimits) {
      const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
      assert.equal(snapshot.codeLimits, "native");
      await expectParseError(
        () => engine.makeSourceFormat({ source: MINIMAL_INIT, codeLimits: "tex82" }),
        "sourceCodeLimitsUnavailable",
      );
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source: SHIPOUT, codeLimits: "tex82",
      }), "sourceCodeLimitsUnavailable");
      return { supported: false };
    }
    const countInit = String.raw`\catcode123=1 \catcode125=2 \count300=7 \dump`;
    const charInit = String.raw`\catcode123=1 \catcode125=2 \catcode256=11 \dump`;
    const countJob = String.raw`\count300=5 \shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const charJob = String.raw`\catcode256=11 \shipout\vbox{\hrule width 20pt height 2pt}\end`;
    assert.equal(engine.makeSourceFormat({ source: MINIMAL_INIT }).codeLimits, "native");
    const formats = {};
    for (const mode of ["native", "tex82", "etex"]) {
      const minimal = engine.makeSourceFormat({ source: MINIMAL_INIT, codeLimits: mode });
      assert.equal(minimal.codeLimits, mode);
      formats[mode] = minimal;
      const countCapture = () => engine.makeSourceFormat({ source: countInit, codeLimits: mode });
      if (mode === "tex82") {
        const error = await expectParseError(countCapture, "compile");
        assert.match(error.message, /\\count register index must be 0\.\.255/);
      } else {
        assert.equal(countCapture().codeLimits, mode);
      }
      const charCapture = () => engine.makeSourceFormat({ source: charInit, codeLimits: mode });
      if (mode === "native") {
        assert.equal(charCapture().codeLimits, mode);
      } else {
        const error = await expectParseError(charCapture, "compile");
        assert.match(error.message, /Bad character code \(256\): character code must be 0\.\.255/);
      }
    }
    const compilePdf = (mode, source, codeLimits = mode) => engine.compileSourcePdf({
      format: formats[mode], source, codeLimits,
    });
    const compileDvi = (mode, source, codeLimits = mode) => engine.compileSourceDvi({
      format: formats[mode], source, codeLimits,
    });
    assert.equal(compilePdf("native", countJob).pageCount, 1);
    assert.equal(compilePdf("etex", countJob).pageCount, 1);
    assert.equal(compileDvi("native", countJob).pageCount, 1);
    assert.equal(compileDvi("etex", countJob).pageCount, 1);
    const tex82Count = await expectParseError(() => compilePdf("tex82", countJob), "compile");
    assert.match(tex82Count.message, /\\count register index must be 0\.\.255/);
    const tex82Dvi = await expectParseError(() => compileDvi("tex82", countJob), "compile");
    assert.match(tex82Dvi.message, /\\count register index must be 0\.\.255/);
    assert.equal(compilePdf("native", charJob).pageCount, 1);
    for (const mode of ["tex82", "etex"]) {
      const error = await expectParseError(() => compilePdf(mode, charJob), "compile");
      assert.match(error.message, /Bad character code \(256\): character code must be 0\.\.255/);
      const dviError = await expectParseError(() => compileDvi(mode, charJob), "compile");
      assert.match(dviError.message, /Bad character code \(256\): character code must be 0\.\.255/);
    }
    assert.equal(engine.compileSourcePdf({ format: formats.native, source: countJob }).pageCount, 1);
    const inherited = await expectParseError(
      () => engine.compileSourcePdf({ format: formats.tex82, source: countJob }),
      "compile",
    );
    assert.match(inherited.message, /\\count register index must be 0\.\.255/);
    assert.equal(compilePdf("tex82", SHIPOUT, "tex82").pageCount, 1);
    assert.equal(compileDvi("tex82", SHIPOUT, "tex82").pageCount, 1);
    for (const action of [
      () => compilePdf("tex82", SHIPOUT, "native"),
      () => compileDvi("tex82", SHIPOUT, "etex"),
    ]) {
      await expectParseError(action, "options", "codeLimits conflicts with the native format's saved code limits");
    }
    const handle = engine.loadSourceFormat({ path: "./limits.ltf", bytes: formats.etex.bytes });
    try {
      assert.equal(handle.compileSourcePdf({ source: SHIPOUT, codeLimits: "etex" }).pageCount, 1);
      assert.equal(handle.compileSourceDvi({ source: SHIPOUT, codeLimits: "etex" }).pageCount, 1);
      await expectParseError(() => handle.compileSourcePdf({
        source: SHIPOUT, codeLimits: "tex82",
      }), "options", "codeLimits conflicts with the native format's saved code limits");
    } finally {
      handle.dispose();
    }
    for (const action of [
      () => engine.makeSourceFormat({ source: MINIMAL_INIT, codeLimits: "tex82x" }),
      () => engine.compileSourcePdf({ format: formats.native, source: SHIPOUT, codeLimits: "tex82x" }),
      () => engine.compileSourceDvi({ format: formats.native, source: SHIPOUT, codeLimits: "tex82x" }),
    ]) {
      const error = await failure(action);
      assert.equal(error instanceof TypeError, true);
      assert.match(error.message, /codeLimits/);
    }
    return { supported: true, profiles: ["native", "tex82", "etex"], jobCases: 14 };
  } finally {
    engine.dispose();
  }
});

await check("source-input-mode-assertion", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const unicode = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const classic = engine.makeSourceFormat({ source: MINIMAL_INIT, inputMode: "classic-bytes" });
    assert.equal(unicode.inputMode, "unicode");
    assert.equal(classic.inputMode, "classic-bytes");
    assert.equal(engine.supportsSourceInputMode, true);
    const compilePdf = (format, inputMode) => engine.compileSourcePdf({
      format, source: SHIPOUT, ...(inputMode === undefined ? {} : { inputMode }),
    });
    const compileDvi = (format, inputMode) => engine.compileSourceDvi({
      format, source: SHIPOUT, ...(inputMode === undefined ? {} : { inputMode }),
    });
    for (const [format, mode, other] of [
      [unicode, "unicode", "classic-bytes"],
      [classic, "classic-bytes", "unicode"],
    ]) {
      const baselinePdf = compilePdf(format);
      assert.equal(baselinePdf.pageCount, 1);
      assert.equal(Buffer.from(baselinePdf.pdf.subarray(0, 5)).toString(), "%PDF-");
      const matchedPdf = compilePdf(format, mode);
      assert.equal(Buffer.from(matchedPdf.pdf).equals(Buffer.from(baselinePdf.pdf)), true);
      assert.equal(matchedPdf.pageCount, baselinePdf.pageCount);
      await expectParseError(
        () => compilePdf(format, other), "options",
        "inputMode conflicts with the native format's saved input mode",
      );
      const baselineDvi = compileDvi(format);
      assert.equal(baselineDvi.pageCount, 1);
      assert.deepEqual(Array.from(baselineDvi.dvi.subarray(0, 2)), [0xf7, 0x02]);
      const matchedDvi = compileDvi(format, mode);
      assert.equal(Buffer.from(matchedDvi.dvi).equals(Buffer.from(baselineDvi.dvi)), true);
      await expectParseError(
        () => compileDvi(format, other), "options",
        "inputMode conflicts with the native format's saved input mode",
      );
    }
    const handle = engine.loadSourceFormat({ path: "./unicode.ltf", bytes: unicode.bytes });
    try {
      const retained = handle.compileSourcePdf({ source: SHIPOUT, inputMode: "unicode" });
      assert.equal(Buffer.from(retained.pdf).equals(Buffer.from(compilePdf(unicode, "unicode").pdf)), true);
      await expectParseError(
        () => handle.compileSourcePdf({ source: SHIPOUT, inputMode: "classic-bytes" }), "options",
        "inputMode conflicts with the native format's saved input mode",
      );
      await expectParseError(
        () => handle.compileSourceDvi({ source: SHIPOUT, inputMode: "classic-bytes" }), "options",
        "inputMode conflicts with the native format's saved input mode",
      );
    } finally {
      handle.dispose();
    }
    for (const inputMode of ["", "utf8", 1, true, null]) {
      for (const action of [
        () => engine.compileSourcePdf({ format: unicode, source: SHIPOUT, inputMode }),
        () => engine.compileSourceDvi({ format: unicode, source: SHIPOUT, inputMode }),
        () => engine.makeSourceFormat({ source: MINIMAL_INIT, inputMode }),
      ]) {
        const error = await failure(action);
        assert.equal(error instanceof TypeError, true);
        assert.match(error.message, /inputMode must be "unicode" or "classic-bytes"/);
      }
    }
    const module = await WebAssembly.compile(await readFile(wasmPath));
    const legacyExports = { ...new WebAssembly.Instance(module, {}).exports };
    delete legacyExports.latech_source_input_mode_abi_version;
    const legacy = new LatechMath({ exports: legacyExports });
    try {
      assert.equal(legacy.supportsSourceInputMode, false);
      for (const action of [
        () => legacy.compileSourcePdf({
          format: { path: "kernel.ltf", bytes: unicode.bytes }, source: SHIPOUT, inputMode: "unicode",
        }),
        () => legacy.compileSourceDvi({
          format: { path: "kernel.ltf", bytes: unicode.bytes }, source: SHIPOUT, inputMode: "unicode",
        }),
      ]) {
        await expectParseError(
          action, "sourceInputModeUnavailable",
          "This Latech WASM module cannot assert the saved source input mode",
        );
      }
      assert.equal(legacy.compileSourcePdf({
        format: { path: "kernel.ltf", bytes: unicode.bytes }, source: SHIPOUT,
      }).pageCount, 1);
    } finally {
      legacy.dispose();
    }
    return {
      supported: true,
      modes: ["unicode", "classic-bytes"],
      invalidValues: 5,
      legacyFallback: true,
    };
  } finally {
    engine.dispose();
  }
});

await check("math-text-interfaces", async () => {
  const module = await WebAssembly.compile(await readFile(wasmPath));
  const variant = (...removed) => {
    const exports = { ...new WebAssembly.Instance(module, {}).exports };
    for (const name of removed) delete exports[name];
    return new LatechMath({ exports });
  };
  // The first engine uses the text and detached interfaces, the last full JSON.
  const engines = [
    variant(),
    variant("latech_render_math_text"),
    variant("latech_render_math_text", "latech_execute_math_v2"),
    variant("latech_render_math_text", "latech_execute_math_v2", "latech_execute_math_v1"),
  ];
  const attempt = (action) => {
    try {
      return { value: action() };
    } catch (error) {
      return { name: error.constructor.name, code: error.code, message: error.message, inputOffset: error.inputOffset };
    }
  };
  const sources = [
    "x", String.raw`\frac{\alpha}{\sqrt{x}}`, "\\text{caf\u00e9 \ud835\udc65}", "\ud800", "", String.raw`\frac{1`,
    String.raw`\half{x}\in\R`, `${"x+".repeat(3000)}x`, "x".repeat(1024 * 1024),
  ];
  const macros = { "\\half": String.raw`\frac{1}{2}#1`, "\\R": String.raw`\mathbb{R}` };
  let compared = 0;
  try {
    for (const source of sources) {
      for (const base of [{}, { displayMode: true }, { macros }, { macros: {} }, { macros: { bad: "x" } }]) {
        const requests = [
          ...["svgAndMathml", "svg", "mathml", "html"].flatMap((output) => [
            (engine) => engine.renderToString(source, { ...base, output }),
            (engine) => engine.renderToString(source, { ...base, output, throwOnError: false }),
          ]),
          (engine) => engine.renderMath(source, base),
          (engine) => engine.rasterizeMath(source, { ...base, pixelsPerEm: 12 }),
        ];
        // Long inputs take the same path with every option.
        for (const request of source.length > 4096 ? requests.slice(-3) : requests) {
          const [first, ...others] = engines.map((engine) => attempt(() => request(engine)));
          for (const other of others) assert.deepEqual(first, other);
          assert.deepEqual(attempt(() => request(engines[0])), first);
          compared += 1;
        }
      }
    }
    engines[0].dispose();
    assert.throws(() => engines[0].renderToString("x"), /disposed/);
    return { compared };
  } finally {
    for (const engine of engines) engine.dispose();
  }
});

await check("math-only-module", async () => {
  const path = resolve(dirname(wasmPath), "latech_math.wasm");
  const [full, math] = [await createLatechMath(wasmPath), await createLatechRenderer(path)];
  try {
    const attempt = (action) => {
      try {
        return { value: action() };
      } catch (error) {
        return { name: error.constructor.name, code: error.code, message: error.message };
      }
    };
    const sources = [
      "x", String.raw`\frac{\alpha}{\sqrt{x}}`, String.raw`\begin{pmatrix}a&b\\c&d\end{pmatrix}`,
      String.raw`\half{x}\in\R`, String.raw`\def\q#1{#1^2}\q{y}`, String.raw`\frac{1`, String.raw`\nosuchcommand`,
    ];
    const macros = { "\\half": String.raw`\frac{1}{2}#1`, "\\R": String.raw`\mathbb{R}` };
    for (const source of sources) {
      for (const request of [
        (engine) => engine.renderToString(source, { macros }),
        (engine) => engine.renderMath(source, { macros, displayMode: true }),
        (engine) => engine.rasterizeMath(source, { macros, pixelsPerEm: 12 }),
      ]) assert.deepEqual(attempt(() => request(math)), attempt(() => request(full)));
    }
    assert.deepEqual(math.rasterizeGlyph("g"), full.rasterizeGlyph("g"));
    assert.equal(math.supportsSourcePdf, false);
    assert.equal(math.supportsCompilePdfSourceUpload, false);
    for (const action of [
      () => math.compilePdf(String.raw`\documentclass{article}\begin{document}x\end{document}`),
      () => math.analyze("x"),
    ]) assert.match((await failure(action)).message, /math module does not support operation/);
    return { compared: sources.length * 3 };
  } finally {
    full.dispose();
    math.dispose();
  }
});

await check("biber-source-passes", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const source = biberSource(BIBER_BCF);
    if (!engine.supportsSourceBiber) {
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source, path: "main.tex", biber: true,
      }), "sourceBiberUnavailable", "This Latech WASM module cannot run BibLaTeX/Biber source passes");
      return { supported: false };
    }
    const document = engine.compileSourcePdf({
      format: snapshot, source, path: "main.tex",
      files: { "refs.bib": BIBER_BIB }, biber: true,
    });
    assert.equal(document.pageCount, 1);
    assert.equal(document.passCount, 2);
    assert.equal(Buffer.from(document.pdf.subarray(0, 5)).toString(), "%PDF-");
    assert.equal(document.bibliography?.bbl?.path, "main.bbl");
    assert.equal(document.bibliography?.blg?.path, "main.blg");
    assert.match(document.bibliography.bbl.text, /\\entry\{tiny\}\{book\}\{\}\{\}/);
    assert.match(document.bibliography.bbl.text, /\\field\{title\}\{Notes on the Analytical Engine\}/);
    assert.match(document.bibliography.blg.text, /Reading 'main\.bcf'/);
    assert.match(document.bibliography.blg.text, /Found BibTeX data source 'refs\.bib'/);
    const dvi = engine.compileSourceDvi({
      format: snapshot, source, path: "main.tex",
      files: { "refs.bib": BIBER_BIB }, biber: true,
    });
    assert.equal(dvi.pageCount, 1);
    assert.equal(dvi.passCount, 2);
    assert.match(dvi.bibliography.bbl.text, /\\entry\{tiny\}/);
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source, path: "main.tex",
      files: { "refs.bib": BIBER_BIB, "main.bbl": "stale" }, biber: true,
    }), "files", 'Bibliography output "main.bbl" refers to an unmanaged input');
    const managed = engine.compileSourcePdf({
      format: snapshot, source, path: "main.tex",
      files: { "refs.bib": BIBER_BIB, "main.bbl": "stale" },
      managedOutputs: ["main.bbl"], biber: true,
    });
    assert.match(managed.bibliography.bbl.text, /\\entry\{tiny\}/);
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source, path: "main.tex", biber: true,
    }), "biber");
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, path: "main.tex", biber: true,
    }), "biber", "Biber needs the generated BCF file main.bcf");
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, bibtex: true, biber: true,
    }), "options", "bibtex and biber are mutually exclusive");
    const badType = await failure(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, biber: "yes",
    }));
    assert.equal(badType instanceof TypeError, true);
    assert.match(badType.message, /biber must be a boolean/);
    return {
      supported: true,
      passes: document.passCount,
      bblBytes: document.bibliography.bbl.text.length,
      blgBytes: document.bibliography.blg.text.length,
      dviPages: dvi.pageCount,
    };
  } finally {
    engine.dispose();
  }
});

await check("source-interaction-error-recovery", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const recovered = String.raw`\errmessage{recovered source error}\shipout\vbox{\hrule width 20pt height 2pt}\end`;
    if (!engine.supportsSourceInteraction) {
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source: recovered, interaction: "nonstopmode",
      }), "sourceInteractionUnavailable", "This Latech WASM module cannot enable TeX source error recovery");
      return { supported: false };
    }
    const strict = await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: recovered,
    }), "compile");
    assert.match(strict.message, /TeX error: recovered source error/);
    const nonstop = engine.compileSourcePdf({
      format: snapshot, source: recovered, interaction: "nonstopmode",
    });
    assert.equal(nonstop.pageCount, 1);
    assert.equal(Buffer.from(nonstop.pdf.subarray(0, 5)).toString(), "%PDF-");
    assert.equal(nonstop.diagnostics >= 1, true);
    assert.equal(nonstop.sourceMap.recoveredErrors?.length, nonstop.diagnostics);
    assert.equal(nonstop.sourceMap.recoveredErrors?.[0]?.path, "main.tex");
    assert.match(nonstop.sourceMap.recoveredErrors?.[0]?.message ?? "", /recovered source error/);
    const scroll = engine.compileSourcePdf({
      format: snapshot, source: recovered, interaction: "scrollmode",
    });
    assert.equal(Buffer.from(scroll.pdf).equals(Buffer.from(nonstop.pdf)), true);
    assert.equal(scroll.diagnostics, nonstop.diagnostics);
    const dvi = engine.compileSourceDvi({
      format: snapshot, source: recovered, interaction: "nonstopmode",
    });
    assert.equal(dvi.pageCount, 1);
    assert.equal(dvi.diagnostics, nonstop.diagnostics);
    assert.deepEqual(Array.from(dvi.dvi.subarray(0, 2)), [0xf7, 0x02]);
    const scrollDvi = engine.compileSourceDvi({
      format: snapshot, source: recovered, interaction: "scrollmode",
    });
    assert.equal(Buffer.from(scrollDvi.dvi).equals(Buffer.from(dvi.dvi)), true);
    const modeSource = String.raw`\immediate\openout1=mode.txt\immediate\write1{\the\interactionmode}\immediate\closeout1\shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const modeText = (interaction) => engine.compileSourcePdf({
      format: snapshot, source: modeSource, interaction,
    }).sourceMap.generatedFiles.find(file => file.path === "mode.txt")?.text.trim();
    assert.equal(modeText("nonstopmode"), "1");
    assert.equal(modeText("scrollmode"), "2");
    const handle = engine.loadSourceFormat({ path: "./interaction.ltf", bytes: snapshot.bytes });
    try {
      const retained = handle.compileSourcePdf({ source: recovered, interaction: "scrollmode" });
      assert.equal(Buffer.from(retained.pdf).equals(Buffer.from(nonstop.pdf)), true);
    } finally {
      handle.dispose();
    }
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: recovered, interaction: "nonstopmode", rerun: true,
    }), "compile", "Pass 1 reported TeX errors");
    for (const interaction of ["batchmode", "", 1, true]) {
      const error = await failure(() => engine.compileSourcePdf({
        format: snapshot, source: SHIPOUT, interaction,
      }));
      assert.equal(error instanceof TypeError, true);
      assert.match(error.message, /interaction must be "nonstopmode" or "scrollmode"/);
    }
    const module = await WebAssembly.compile(await readFile(wasmPath));
    const legacyExports = { ...new WebAssembly.Instance(module, {}).exports };
    delete legacyExports.latech_source_interaction_abi_version;
    const legacy = new LatechMath({ exports: legacyExports });
    try {
      assert.equal(legacy.supportsSourceInteraction, false);
      await expectParseError(() => legacy.compileSourcePdf({
        format: snapshot, source: recovered, interaction: "nonstopmode",
      }), "sourceInteractionUnavailable", "This Latech WASM module cannot enable TeX source error recovery");
    } finally {
      legacy.dispose();
    }
    return {
      supported: true,
      diagnostics: nonstop.diagnostics,
      recoveredErrors: nonstop.sourceMap.recoveredErrors.length,
      pdfBytes: nonstop.pdf.byteLength,
      dviBytes: dvi.dvi.byteLength,
      legacyFallback: true,
    };
  } finally {
    engine.dispose();
  }
});

await check("source-format-capture-interaction", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const recoveredInit = String.raw`\catcode123=1 \catcode125=2 \errmessage{recovered initialization error}\dump`;
    const recoveredJob = String.raw`\errmessage{recovered job error}\shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const modeSource = String.raw`\immediate\openout1=mode.txt\immediate\write1{\the\interactionmode}\immediate\closeout1\shipout\vbox{\hrule width 20pt height 2pt}\end`;
    const minimal = engine.makeSourceFormat({ source: MINIMAL_INIT });
    assert.equal(minimal.diagnostics, 0);
    if (!engine.supportsSourceCaptureInteraction) {
      await expectParseError(() => engine.makeSourceFormat({
        source: recoveredInit, interaction: "nonstopmode",
      }), "sourceCaptureInteractionUnavailable",
      "This Latech WASM module cannot enable TeX error recovery during format capture");
      return { supported: false };
    }
    const strict = await expectParseError(
      () => engine.makeSourceFormat({ source: recoveredInit }), "compile");
    assert.match(strict.message, /TeX error: recovered initialization error/);
    const nonstop = engine.makeSourceFormat({
      source: recoveredInit, interaction: "nonstopmode",
    });
    assert.equal(nonstop.bytes instanceof Uint8Array, true);
    assert.equal(nonstop.bytes.byteLength > 0, true);
    assert.equal(nonstop.diagnostics >= 1, true);
    assert.equal(nonstop.sourceMap.recoveredErrors?.length, nonstop.diagnostics);
    assert.equal(nonstop.sourceMap.recoveredErrors?.[0]?.path, "init.tex");
    assert.match(nonstop.sourceMap.recoveredErrors?.[0]?.message ?? "", /recovered initialization error/);
    const nonstopAgain = engine.makeSourceFormat({
      source: recoveredInit, interaction: "nonstopmode",
    });
    assert.equal(Buffer.from(nonstopAgain.bytes).equals(Buffer.from(nonstop.bytes)), true);
    const scroll = engine.makeSourceFormat({
      source: recoveredInit, interaction: "scrollmode",
    });
    assert.equal(scroll.diagnostics, nonstop.diagnostics);
    assert.equal(scroll.sourceMap.recoveredErrors?.length, scroll.diagnostics);
    const modeText = format => engine.compileSourcePdf({
      format, source: modeSource,
    }).sourceMap.generatedFiles.find(file => file.path === "mode.txt")?.text.trim();
    assert.equal(modeText(nonstop), "1");
    assert.equal(modeText(scroll), "2");
    const nonstopPdf = engine.compileSourcePdf({ format: nonstop, source: SHIPOUT });
    const scrollPdf = engine.compileSourcePdf({ format: scroll, source: SHIPOUT });
    assert.equal(Buffer.from(nonstopPdf.pdf).equals(Buffer.from(scrollPdf.pdf)), true);
    const strictJob = await expectParseError(
      () => engine.compileSourcePdf({ format: nonstop, source: recoveredJob }), "compile");
    assert.match(strictJob.message, /TeX error: recovered job error/);
    const recoveredFromCaptured = engine.compileSourcePdf({
      format: nonstop, source: recoveredJob, interaction: "nonstopmode",
    });
    assert.equal(recoveredFromCaptured.pageCount, 1);
    assert.equal(recoveredFromCaptured.sourceMap.recoveredErrors?.length, recoveredFromCaptured.diagnostics);
    const handle = engine.loadSourceFormat(nonstop);
    try {
      assert.equal(handle.compileSourcePdf({ source: SHIPOUT }).pageCount, 1);
      assert.equal(handle.compileSourceDvi({ source: SHIPOUT }).pageCount, 1);
    } finally {
      handle.dispose();
    }
    for (const interaction of ["batchmode", "", 1, true]) {
      const error = await failure(() => engine.makeSourceFormat({
        source: MINIMAL_INIT, interaction,
      }));
      assert.equal(error instanceof TypeError, true);
      assert.match(error.message, /interaction must be "nonstopmode" or "scrollmode"/);
    }
    const module = await WebAssembly.compile(await readFile(wasmPath));
    const legacyExports = { ...new WebAssembly.Instance(module, {}).exports };
    delete legacyExports.latech_source_capture_interaction_abi_version;
    const legacy = new LatechMath({ exports: legacyExports });
    try {
      assert.equal(legacy.supportsSourceFormatCapture, true);
      assert.equal(legacy.supportsSourceCaptureInteraction, false);
      await expectParseError(() => legacy.makeSourceFormat({
        source: MINIMAL_INIT, interaction: "scrollmode",
      }), "sourceCaptureInteractionUnavailable",
      "This Latech WASM module cannot enable TeX error recovery during format capture");
      assert.equal(legacy.makeSourceFormat({ source: MINIMAL_INIT }).diagnostics, 0);
    } finally {
      legacy.dispose();
    }
    return {
      supported: true,
      diagnostics: nonstop.diagnostics,
      recoveredErrors: nonstop.sourceMap.recoveredErrors.length,
      formatBytes: nonstop.bytes.byteLength,
      legacyFallback: true,
    };
  } finally {
    engine.dispose();
  }
});

await check("source-dvips-map-resources", async () => {
  const engine = await createLatechMath(wasmPath);
  try {
    const snapshot = engine.makeSourceFormat({ source: MINIMAL_INIT });
    const MAP = "test CMR10 <fonts/type1/cmr10.pfb\n";
    const MAP_PATH = "fonts/test.map";
    const PFB_PATH = "fonts/type1/cmr10.pfb";
    const JOB = String.raw`\font\f=test \f\shipout\hbox{A}\end`;
    const tfm = new Uint8Array(56);
    const view = new DataView(tfm.buffer);
    for (const [index, value] of [14, 2, 65, 65, 2, 1, 1, 1, 0, 0, 0, 0].entries()) {
      view.setUint16(index * 2, value, false);
    }
    for (const [index, value] of [0, 10 << 20, 1 << 24, 0, 1 << 19, 0, 0, 0].entries()) {
      view.setUint32(24 + index * 4, value, false);
    }
    const pfb = new Uint8Array(await readFile(resolve(packageRoot, "../../conformance/fixtures/type1/cmr10.pfb")));
    const files = { [MAP_PATH]: MAP };
    const binaryFiles = { "test.tfm": tfm, [PFB_PATH]: pfb };
    assert.equal(engine.supportsSourceDvipsMaps, true);
    const noMap = await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: JOB, files, binaryFiles,
    }), "font");
    assert.match(noMap.message, /no explicit visual program binding/);
    const mapped = engine.compileSourcePdf({
      format: snapshot, source: JOB, files, binaryFiles, dvipsMaps: [MAP_PATH],
    });
    assert.equal(mapped.pageCount, 1);
    assert.equal(Buffer.from(mapped.pdf.subarray(0, 5)).toString(), "%PDF-");
    const explicit = engine.compileSourcePdf({
      format: snapshot, source: JOB, binaryFiles, fontMap: { test: PFB_PATH },
    });
    assert.equal(Buffer.from(mapped.pdf).equals(Buffer.from(explicit.pdf)), true);
    const canonical = engine.compileSourcePdf({
      format: snapshot, source: JOB, files, binaryFiles,
      dvipsMaps: [".\\fonts\\..\\fonts\\test.map"],
    });
    assert.equal(Buffer.from(canonical.pdf).equals(Buffer.from(mapped.pdf)), true);
    const binaryMap = engine.compileSourcePdf({
      format: snapshot, source: JOB,
      binaryFiles: { ...binaryFiles, [MAP_PATH]: new TextEncoder().encode(MAP) },
      dvipsMaps: [MAP_PATH],
    });
    assert.equal(Buffer.from(binaryMap.pdf).equals(Buffer.from(mapped.pdf)), true);
    const sixteen = engine.compileSourcePdf({
      format: snapshot, source: JOB, files, binaryFiles,
      dvipsMaps: Array(16).fill(MAP_PATH),
    });
    assert.equal(Buffer.from(sixteen.pdf).equals(Buffer.from(mapped.pdf)), true);
    await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: JOB, files, binaryFiles,
      dvipsMaps: Array(17).fill(MAP_PATH),
    }), "inputLimit", "dvipsMaps exceeds the 16 item limit");
    for (const [value, message] of [
      ["fonts/test.map", /dvipsMaps must be an array of strings/],
      [[1], /dvipsMaps\[0\] must be a string/],
      [{} , /dvipsMaps must be an array of strings/],
    ]) {
      const error = await failure(() => engine.compileSourcePdf({
        format: snapshot, source: JOB, dvipsMaps: value,
      }));
      assert.equal(error instanceof TypeError, true);
      assert.match(error.message, message);
    }
    for (const [path, message] of [
      ["", "input path must be nonempty and contain no NUL"],
      ["../test.map", "input path escapes the virtual project root"],
      ["a/..", "input path has no filename"],
      ["a\0b.map", "input path must be nonempty and contain no NUL"],
    ]) {
      await expectParseError(() => engine.compileSourcePdf({
        format: snapshot, source: JOB, files, binaryFiles, dvipsMaps: [path],
      }), "files", message);
    }
    const missing = await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: JOB, binaryFiles, dvipsMaps: [MAP_PATH],
    }), "font");
    assert.match(missing.message, /fonts\/test\.map/);
    const malformed = await expectParseError(() => engine.compileSourcePdf({
      format: snapshot, source: JOB, binaryFiles,
      files: { [MAP_PATH]: "test CMR10 <other.ttf\n" }, dvipsMaps: [MAP_PATH],
    }), "font");
    assert.match(malformed.message, /only PFB fonts and literal encoding vectors are supported/);
    const dviError = await failure(() => engine.compileSourceDvi({
      format: snapshot, source: JOB, dvipsMaps: [MAP_PATH],
    }));
    assert.equal(dviError instanceof TypeError, true);
    assert.match(dviError.message, /Unsupported option "dvipsMaps"/);
    const captureError = await failure(() => engine.makeSourceFormat({
      source: MINIMAL_INIT, dvipsMaps: [MAP_PATH],
    }));
    assert.equal(captureError instanceof TypeError, true);
    assert.match(captureError.message, /Unsupported option "dvipsMaps"/);
    const module = await WebAssembly.compile(await readFile(wasmPath));
    const legacyExports = { ...new WebAssembly.Instance(module, {}).exports };
    delete legacyExports.latech_source_dvips_maps_abi_version;
    const legacy = new LatechMath({ exports: legacyExports });
    try {
      assert.equal(legacy.supportsSourceDvipsMaps, false);
      await expectParseError(() => legacy.compileSourcePdf({
        format: snapshot, source: JOB, files, binaryFiles, dvipsMaps: [MAP_PATH],
      }), "sourceDvipsMapsUnavailable",
      "This Latech WASM module cannot load explicit dvips map files");
      assert.equal(legacy.compileSourcePdf({ format: snapshot, source: SHIPOUT }).pageCount, 1);
    } finally {
      legacy.dispose();
    }
    return {
      supported: true,
      pdfBytes: mapped.pdf.byteLength,
      tfmBytes: tfm.byteLength,
      pfbBytes: pfb.byteLength,
      legacyFallback: true,
    };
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

await check("malformed-input-and-resource-guards", async () => {
  const engine = await createLatechMath(wasmPath);
  const article = String.raw`\documentclass{article}\begin{document}Guard.\end{document}`;
  const detach = view => {
    const copy = view.slice();
    structuredClone(copy.buffer, {transfer:[copy.buffer]});
    return copy;
  };
  let checked = 0;
  const rejected = async (action, type, code, message) => {
    const error = await failure(action);
    assert.equal(error instanceof type, true, `${error?.constructor?.name}: ${error?.message}`);
    if (code !== undefined) assert.equal(error.code, code);
    if (message !== undefined) assert.equal(error.message, message);
    checked++;
  };
  try {
    const snapshot = engine.makeSourceFormat({source: MINIMAL_INIT});
    for (const files of [[], "files", 42, null]) {
      await rejected(() => engine.makeSourceFormat({source: MINIMAL_INIT, files}), TypeError, undefined, "files must be an object");
      await rejected(() => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, files}), TypeError, undefined, "files must be an object");
    }
    for (const binaryFiles of [[new Uint8Array(1)], "bytes", 42, null]) {
      const message = "binaryFiles must be an object of Uint8Array values";
      await rejected(() => engine.makeSourceFormat({source: MINIMAL_INIT, binaryFiles}),
        TypeError, undefined, message);
      await rejected(() => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, binaryFiles}),
        TypeError, undefined, message);
      await rejected(() => engine.compilePdf(article, {binaryFiles}), TypeError, undefined, message);
    }
    for (const format of [null, [], "format", 42]) {
      await rejected(() => engine.loadSourceFormat(format), TypeError, undefined, "format must be an object");
      await rejected(() => engine.compileSourcePdf({format, source: SHIPOUT}), TypeError, undefined, "format must be an object");
    }
    await rejected(() => engine.loadSourceFormat({path: 1, bytes: snapshot.bytes}),
      TypeError, undefined, "path must be a string");
    await rejected(() => engine.loadSourceFormat({path: "x.ltf", bytes: detach(snapshot.bytes)}),
      TypeError, undefined, "Expected a Uint8Array");

    // Detached views are rejected before the native upload begins and cannot poison later calls.
    const detached = new Uint8Array([1, 2, 3]);
    await rejected(() => engine.loadFont(detach(detached)), TypeError, undefined,
      "font bytes must be a Uint8Array");
    await rejected(() => engine.compileSourcePdf({format: snapshot, source: detach(new Uint8Array([1]))}),
      TypeError);
    await rejected(() => engine.compileSourcePdf({
      format: snapshot, source: SHIPOUT, binaryFiles: {"x.tfm": detach(new Uint8Array([1]))},
    }), TypeError);
    await rejected(() => engine.compilePdf(article, {
      binaryFiles: {"x.tfm": detach(new Uint8Array([1]))},
    }), TypeError);
    assert.ok(engine.renderMath("x").width > 0);
    assert.equal(engine.compileSourcePdf({format: snapshot, source: SHIPOUT}).pageCount, 1);
    assert.equal(engine.compilePdf(article).pageCount, 1);
    const lateSource = new TextEncoder().encode(SHIPOUT);
    const lateFiles = {
      get extra() {
        structuredClone(lateSource.buffer, {transfer:[lateSource.buffer]});
        return "x";
      },
    };
    await rejected(() => engine.compileSourcePdf({
      format: snapshot, source: lateSource, files: lateFiles,
    }), TypeError, undefined, "Input bytes became detached or changed during the call");
    assert.ok(engine.renderMath("x").width > 0);
    const shadowed = new Uint8Array(4);
    Object.defineProperty(shadowed, "byteLength", {value:1});
    Object.defineProperty(shadowed, "buffer", {value:new ArrayBuffer(0)});
    await rejected(() => engine.loadSourceFormat({path: "shadow.ltf", bytes: shadowed}), ParseError, "format");
    assert.equal(engine.compileSourcePdf({format: snapshot, source: SHIPOUT}).pageCount, 1);

    // Format getters are read once and post-load detachment cannot corrupt handle metadata.
    let pathReads = 0;
    const changingPath = {
      get path() { pathReads++; return pathReads === 1 ? "first.ltf" : "../bad.ltf"; },
      bytes: snapshot.bytes,
    };
    const first = engine.loadSourceFormat(changingPath);
    assert.equal(pathReads, 1);
    assert.equal(first.path, "first.ltf");
    assert.equal(first.byteLength, snapshot.bytes.byteLength);
    assert.equal(first.compileSourcePdf({source: SHIPOUT}).pageCount, 1);
    first.dispose();
    const mutable = snapshot.bytes.slice();
    let byteReads = 0;
    const detaching = {
      get path() {
        byteReads++;
        if (byteReads > 1) structuredClone(mutable.buffer, {transfer:[mutable.buffer]});
        return "detach.ltf";
      },
      get bytes() { return mutable; },
    };
    const stable = engine.loadSourceFormat(detaching);
    assert.equal(byteReads, 1);
    assert.equal(stable.byteLength, snapshot.bytes.byteLength);
    assert.equal(stable.compileSourcePdf({source: SHIPOUT}).pageCount, 1);
    stable.dispose();

    // Capturing another format requires releasing the retained handle first.
    const held = engine.loadSourceFormat({path: "held.ltf", bytes: snapshot.bytes});
    await expectParseError(() => engine.makeSourceFormat({source: MINIMAL_INIT}), "formatLimit",
      "Release the retained format before capturing another");
    assert.equal(held.compileSourcePdf({source: SHIPOUT}).pageCount, 1);
    held.dispose();
    assert.equal(engine.makeSourceFormat({source: MINIMAL_INIT}).inputMode, "unicode");

    // Unpaired surrogates are rejected in option strings and keys, including the renderer.
    const renderer = await createLatechRenderer();
    try {
      for (const action of [
        () => engine.renderMath("\\foo", {macros: {"\\foo": "a\ud800b"}}),
        () => engine.renderMath("x", {macros: {"\\f\ud800oo": "x"}}),
        () => engine.renderToString("\\foo", {macros: {"\\foo": "a\ud800b"}}),
        () => engine.rasterizeMath("x", {macros: {"\\foo": "a\ud800b"}}),
        () => engine.analyze("x", {lint: {"L\ud8000011": "off"}}),
        () => engine.compilePdf(article, {files: {"a\ud800.tex": "x"}}),
        () => engine.compilePdf(article, {files: {"a.tex": "x\ud800"}}),
        () => engine.compilePdf(article, {path: "m\ud800.tex"}),
        () => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, files: {"a\ud800.tex": "x"}}),
        () => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, searchRoots: ["d\ud800"]}),
        () => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, managedOutputs: ["a\ud800.aux"]}),
        () => engine.compileSourcePdf({format: snapshot, source: SHIPOUT, fontMap: {"f\ud800": "x"}}),
        () => engine.makeSourceFormat({source: MINIMAL_INIT, path: "m\ud800.tex"}),
        () => renderer.renderMath("\\foo", {macros: {"\\foo": "a\ud800b"}}),
      ]) {
        await rejected(action, ParseError, "json");
      }
    } finally {
      renderer.dispose();
    }
    assert.ok(engine.renderMath("x").width > 0);
    assert.equal(engine.compileSourcePdf({format: snapshot, source: SHIPOUT}).pageCount, 1);

    // Direct ABI enforces the documented upload sequence and retained-format limit.
    const direct = new WebAssembly.Instance(
      await WebAssembly.compile(await readFile(wasmPath)), {},
    ).exports;
    direct.__wasm_call_ctors?.();
    const directOutput = () => Buffer.from(
      direct.memory.buffer, direct.latech_output_ptr(), direct.latech_output_len(),
    ).toString("utf8");
    const directError = () => JSON.parse(directOutput()).error;
    assert.equal(direct.latech_source_input_begin(4), 0);
    assert.equal(directError().code, "protocol");
    assert.equal(directError().message, "Call latech_input_begin before source input begin");
    assert.equal(direct.latech_source_format_input_begin(4), 0);
    assert.equal(directError().code, "protocol");
    assert.equal(directError().message, "Call latech_input_begin before source input begin");
    direct.latech_reset();
    assert.equal(direct.latech_input_begin(0), 1);
    assert.equal(direct.latech_source_format_input_begin(4), 0);
    assert.equal(directError().code, "protocol");
    assert.equal(directError().message, "Use the job upload for formats up to 64 MiB");
    direct.latech_reset();
    const request = Buffer.from(JSON.stringify({
      operation: "loadSourceFormat",
      format: {path: "direct.ltf", offset: 0, byteLength: snapshot.bytes.byteLength},
    }));
    assert.equal(direct.latech_input_begin(request.length), 1);
    new Uint8Array(direct.memory.buffer, direct.latech_input_ptr(), request.length).set(request);
    assert.equal(direct.latech_source_input_begin(snapshot.bytes.byteLength), 1);
    new Uint8Array(direct.memory.buffer, direct.latech_source_input_ptr(), snapshot.bytes.byteLength)
      .set(snapshot.bytes);
    assert.equal(direct.latech_execute(), 1);
    assert.equal(JSON.parse(directOutput()).result.id, 1);
    assert.equal(direct.latech_input_begin(0), 1);
    assert.equal(direct.latech_source_format_input_begin(direct.latech_max_source_input_len() + 1), 0);
    assert.equal(directError().code, "formatLimit");
    assert.equal(directError().message, "Only one source format can be retained");
    assert.equal(direct.latech_source_format_release(1), 1);
    assert.equal(JSON.parse(directOutput()).ok, true);
    direct.latech_reset();
    return {checked};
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

if (compareRenderer) {
  assert.ok(process.argv[3], "Use --compare-renderer REFERENCE_WASM");
  const reference = await createLatechRenderer(pathToFileURL(resolve(process.argv[3])));
  const current = await createLatechRenderer();
  // Command IDs are local to an engine. Compare the names used in actual expansions.
  function run(engine, method, source, options) {
    try {
      const result = engine[method](source, options);
      if (!result.sourceMap) return result;
      const {names, expansions, ...map} = result.sourceMap;
      map.expansions = expansions.map(trace => ({...trace, name:names[trace.name]}));
      return {...result, sourceMap:map};
    } catch (error) {
      if (!(error instanceof ParseError)) throw error;
      return {...error, message:error.message};
    }
  }
  function compare(method, source, options) {
    const expected = run(reference, method, source, options);
    const actual = run(current, method, source, options);
    const fields = new Set([...Object.keys(expected), ...Object.keys(actual)]);
    const differences = [...fields].filter(key => !isDeepStrictEqual(actual[key], expected[key]));
    const name = method + " " + JSON.stringify({source,options});
    results.push(differences.length ? {name, status:"FAIL", differences} : {name, status:"PASS"});
  }
  try {
    const expressions = [
      "x","x^2","x+y","\\frac{a}{b}","\\sqrt{a^2+b^2}","\\frac{\\alpha}{\\sqrt{x}}",
      "\\sum_{n=1}^{\\infty} \\frac{1}{n^2} = \\frac{\\pi^2}{6}","\\int_0^1 x^2\\,dx = \\frac{1}{3}",
      "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}","\\def\\q#1{#1^2}\\q{y}",
      "\\alpha+\\beta=\\gamma","\\frac{1","\\nosuchcommand",["\\half{x}",{"\\half":"\\frac{1}{2}#1"}],
      ["\\squareof{x} + \\squareof{y} = \\squareof{z}",{"\\squareof":"#1^2"}],["\\foo",{foo:"x"}],
      ["\\foo",{"\\foo":"\\badcommand"}],["\\foo",{"\\foo":"{"}],["\\foo",{"\\foo":"}"}],["\\foo",{"\\foo":"#2"}],
      "\\begin{pmatrix}a&b\\\\c&d\\end{pmatrix}","\\begin{aligned}(a+b)^2 &= a^2 + 2ab + b^2 \\\\ (a-b)^2 &= a^2 - 2ab + b^2\\end{aligned}"
    ];
    for (const expression of expressions) {
      const [source,macros] = Array.isArray(expression) ? expression : [expression,{}];
      for (const displayMode of [false,true]) {
        compare("renderMath", source, {displayMode,macros});
        compare("rasterizeMath", source, {displayMode,macros,pixelsPerEm:12,color:[13,33,124,201]});
      }
    }
    for (const char of ["x","z","a","A","g","α","∑","𝑥"," ","","xy","😀"]) {
      for (const options of [{}, {pixelsPerEm:12.5,color:[17,41,129,161],subpixelRows:3},
        {pixelsPerEm:0.2}, {subpixelRows:0}, {subpixelRows:-1}]) compare("rasterizeGlyph", char, options);
    }
  } finally {
    current.dispose();
    reference.dispose();
  }
}

if (compareAnalysis) {
  const [referencePath, ...files] = process.argv.slice(3);
  assert.ok(referencePath && files.length, "Use --compare-analysis REFERENCE_WASM FILE.tex ...");
  const reference = await createLatechAnalyzer(pathToFileURL(resolve(referencePath)));
  const current = await createLatechAnalyzer();
  try {
    for (const file of files) {
      const source = await readFile(file, "utf8");
      for (const options of [{includeTokens:true}, {includeNodes:false}]) {
        const name = file + (options.includeTokens ? " tokens" : " projected");
        try {
          const expected = reference.analyze(source, options);
          const actual = current.analyze(source, options);
          const differences = [];
          for (const field of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
            const a = actual[field], b = expected[field];
            if (isDeepStrictEqual(a, b)) continue;
            if (Array.isArray(a) && Array.isArray(b)) {
              let index = 0;
              while (index < a.length && index < b.length && isDeepStrictEqual(a[index], b[index])) index++;
              differences.push({field, index, expected:b[index], actual:a[index]});
            } else differences.push({field, expected:b, actual:a});
          }
          results.push(differences.length ? {name, status:"FAIL", differences} : {name, status:"PASS"});
        } catch (error) {
          results.push({name, status:"FAIL", reason:error.message});
        }
      }
    }
  } finally {
    current.dispose();
    reference.dispose();
  }
}

const passed = results.filter(result => result.status === "PASS").length;
const report = compareOnly ? results.filter(result => result.status !== "PASS") : results;
console.log(JSON.stringify({ passed, total: results.length, results:report }, null, 2));
process.exitCode = passed === results.length ? 0 : 1;

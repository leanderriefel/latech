#!/usr/bin/env node
// Portable checks over the public bridge and direct WASM exports, using Node built-ins only.
import { deepStrictEqual } from 'node:assert';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { resolve, join, basename } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createHash } from 'node:crypto';

const args = process.argv.slice(2);
if (args.length !== 5) {
  console.error('Usage: node conformance/check-wasm.mjs <wasm> <bridge.js> <fixtures> <native.pdf> <artifacts>');
  process.exit(2);
}
const [wasmPath, bridgePath, fixtures, nativePath, artifacts] = args.map(value => resolve(value));
const hash = value => createHash('sha256').update(value).digest('hex');
const cases = [];
const check = (condition, message) => { if (!condition) throw new Error(message); };
const record = async (id, action) => {
  try { cases.push({ id, status: 'PASS', observations: await action() }); }
  catch (error) { cases.push({ id, status: 'FAIL', reason: error.stack ?? String(error) }); }
};
const expectedJournal = '\\def\\Generated{second snapshot DiskProbe}\n';
const snapshotText = ['\\def\\Generated{first snapshot}\n', expectedJournal];

// The npm bridge uses JSON dispatch. Exercise the packed exports on a
// separate instance so a bridge fallback cannot pass these comparisons.
function direct(module, entry, run) {
  const abi = new WebAssembly.Instance(module).exports;
  check(typeof abi[entry] === 'function', 'missing WASM export ' + entry);
  abi.__wasm_call_ctors?.();
  try { return run(abi); }
  finally { abi.latech_reset(); }
}

function bytes(abi, ptr, length) {
  check(ptr || !length, 'null WASM pointer for nonempty buffer');
  return Buffer.from(abi.memory.buffer, ptr >>> 0, length);
}

function output(abi) {
  // A leading U+FEFF can be part of an interned spelling.
  return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
    .decode(bytes(abi, abi.latech_output_ptr(), abi.latech_output_len()));
}

function packedAnalysis(abi, engine) {
  check(abi.latech_analysis_tables() === 1, 'cannot read packed analysis tables');
  const tables = JSON.parse(output(abi)).result;
  const absent = 0xffffffff, named = 0x80000000;
  let epoch = 0, names = [];
  function analyze(source, flags, options) {
    const expected = engine.analyze(source, options);
    const input = Buffer.from(source);
    const ptr = abi.latech_analysis_input(input.length);
    bytes(abi, ptr, input.length).set(input);
    const overhead = Buffer.byteLength(JSON.stringify({ operation: 'analyze', source: '', ...options }));
    check(abi.latech_execute_analysis_v3(input.length, flags, overhead, epoch, names.length) === 1,
      'packed analysis unexpectedly requested JSON fallback');
    const readWords = (ptr, count) => {
      const data = bytes(abi, ptr, 4 * count);
      return Array.from({ length: count }, (_, i) => data.readUInt32LE(4 * i));
    };
    const words = readWords(abi.latech_analysis_words_ptr(), abi.latech_analysis_words_len());
    const [root, nodes, tokens, diagnostics, symbols, strings, generation, first, added] = words;
    const end = 9 + tokens + diagnostics * 9 + symbols * 12;
    check(end + strings === words.length && added <= strings, 'invalid packed analysis header');
    check(generation > 0 && (first === 0 || (generation === epoch && first === names.length)),
      'invalid name table prefix');
    const blob = output(abi);
    let offset = 0;
    const text = words.slice(end).map(length => {
      const value = blob.slice(offset, offset + length);
      offset += length;
      return value;
    });
    check(offset === blob.length, 'string lengths do not cover the UTF-16 text');
    names = names.slice(0, first).concat(text.slice(0, added));
    epoch = generation;

    const rows = readWords(abi.latech_analysis_nodes_ptr(), nodes * 7);
    const kind = label => label >= named ? 'Environment' : tables.nodes[label];
    const tree = [];
    for (let i = 0; i < nodes; i++) {
      const [label, start, end, parent, from, to, after] = rows.slice(i * 7, i * 7 + 7);
      const node = {
        kind: kind(label), span: { start, end }, parent: parent === absent ? null : parent,
        children: [], tokenRange: { start: from, end: to },
      };
      if (label >= named) node.name = names[label - named];
      if (parent !== absent) tree[parent].children.push(i);
      check(after > i && after <= nodes, 'invalid subtree boundary');
      tree.push(node);
    }
    for (const [i, node] of tree.entries()) {
      const last = node.children.at(-1);
      check(rows[7 * i + 6] === (last === undefined ? i + 1 : rows[last * 7 + 6]), 'wrong subtree end');
    }
    const result = { mode: 'raw-source', root, mathCommands: tables.mathCommands, nodes: tree, diagnostics: [], symbols: [] };
    let at = 9, start = 0;
    if (options.includeTokens) result.tokens = [];
    for (let i = 0; i < tokens; i++) {
      const value = words[at++], end = value >>> 4;
      result.tokens.push({ kind: tables.tokens[value & 15], span: { start, end } });
      start = end;
    }
    const location = () => {
      const span = { start: words[at++], end: words[at++] };
      const point = () => ({ line: words[at++], character: words[at++] });
      const start = point(), end = point();
      return { span, range: start.line === absent ? null : { start, end } };
    };
    for (let i = 0; i < diagnostics; i++) {
      result.diagnostics.push({
        ...location(), severity: ['warning', 'error'][words[at++]], code: text[words[at++]], message: text[words[at++]],
      });
    }
    for (let i = 0; i < symbols; i++) {
      const symbol = { ...location(), kind: tables.symbols[words[at++]], name: names[words[at++]], scope: words[at++] };
      const target = words[at++];
      symbol.target = target === absent ? null : target;
      symbol.level = words[at++];
      const scopeKind = kind(words[at++]);
      if (nodes) check(scopeKind === tree[symbol.scope].kind, 'symbol scope disagrees with tree');
      else symbol.scopeKind = scopeKind;
      result.symbols.push(symbol);
    }
    deepStrictEqual(result, expected);
    return { nodes, tokens, diagnostics, symbols, first, added };
  }

  const source = 'é😀}\r\n\\begin{α}\\label{a}\\ref{a}\\ref{missing}\\end{α}';
  const initial = analyze(source, 1, { includeTokens: true });
  check(initial.added && initial.nodes && initial.tokens && initial.diagnostics && initial.symbols,
    'packed analysis fixture did not exercise every row type');
  const moved = analyze('😀' + source, 1, { includeTokens: true });
  check(moved.first === initial.added && moved.added === 0, 'unchanged names were not reused');
  const edited = source.replaceAll('α', '\ufeffβ😀');
  const renamed = analyze(edited, 0, {});
  check(renamed.first === initial.added && renamed.added > 0, 'renamed environment lost the names prefix');
  // Two bits per lint rule follow the token and node flags. L0011 is rule 2.
  analyze(edited, 2 | (3 << 6), { includeNodes: false, lint: { L0011: 'error' } });
  analyze(edited, 0x80000001, { includeTokens: true, includeSymbols: false });
  // Keep the advertised count but invalidate its epoch. A new client must
  // receive the complete table even if the previous source is unchanged.
  epoch = 0;
  const refreshed = analyze(edited, 1, { includeTokens: true });
  check(refreshed.first === 0 && refreshed.added === initial.added + renamed.added, 'stale names were reused');
  return { ...initial, reusedNames: moved.first, newNames: renamed.added };
}

function packedSourceJob(abi, engine, clock) {
  const format = engine.makeSourceFormat({
    path: 'base.ini', clock,
    source: '\\catcode123=1 \\catcode125=2 \\def\\bad{\\errmessage{recovered}}\\dump',
  });
  const source = '\\message{café 😀}\\message{café 😀}\r\n\\bad\\shipout\\vbox{\\hrule width20pt height2pt}\\end';
  const options = { path: 'main.tex', clock, interaction: 'nonstopmode' };
  const { pdf, ...expected } = engine.compileSourcePdf({ ...options, source, format });
  const upload = Buffer.concat([format.bytes, Buffer.from(source)]);
  const request = Buffer.from(JSON.stringify({
    operation: 'compileSourcePdf', ...options,
    format: { path: format.path, offset: 0, byteLength: format.bytes.length },
    source: { offset: format.bytes.length, byteLength: Buffer.byteLength(source) },
  }));
  check(abi.latech_input_begin(request.length) === 1 && abi.latech_source_input_begin(upload.length) === 1,
    'source job allocation failed');
  bytes(abi, abi.latech_input_ptr(), request.length).set(request);
  bytes(abi, abi.latech_source_input_ptr(), upload.length).set(upload);
  check(abi.latech_execute_source_job_v1() === 1, 'source job failed');
  const { ok, result } = JSON.parse(output(abi));
  check(ok && result.pageCount === 1, 'missing source job page');
  const binary = bytes(abi, abi.latech_binary_ptr(), abi.latech_binary_len());
  check(binary.subarray(0, 5).toString() === '%PDF-' && binary.equals(pdf), 'packed source job changed PDF bytes');
  const map = result.sourceMap;
  check(map.messageTables, 'source job did not pack repeated messages');
  const { places, texts } = map.messageTables;
  delete map.messageTables;
  check(places.length % 10 === 0 && new Set(texts).size === texts.length, 'invalid message tables');
  const note = (place, text) => {
    const [start, end, file, localStart, localEnd, state, line, character, endLine, endCharacter] =
      places.slice(10 * place, 10 * place + 10);
    check(state === 2 && file > 0, 'expected a physical file and a known range');
    return {
      message: texts[text], path: map.sources[file - 1].path, span: { start, end },
      localSpan: { start: localStart, end: localEnd },
      range: { start: { line, character }, end: { line: endLine, character: endCharacter } },
    };
  };
  for (const key of ['warnings', 'recoveredErrors', 'logMessages']) {
    const rows = map[key];
    map[key] = [];
    for (let i = 0; i < rows.length;) {
      const item = note(rows[i++], rows[i++]);
      const count = rows[i++];
      check(Number.isInteger(count) && count >= 0 && i + 2 * count <= rows.length, 'invalid note count');
      item.notes = Array.from({ length: count }, () => note(rows[i++], rows[i++]));
      map[key].push(item);
    }
  }
  deepStrictEqual(result, expected);
  const notes = map.recoveredErrors[0]?.notes.length;
  check(notes > 0 && map.warnings.length === 2 && map.warnings[0].message === 'TeX message: café 😀' &&
    map.warnings[1].localSpan.start === 20 && map.warnings[1].range.start.character === 17,
    'missing macro notes or incorrect UTF-8/UTF-16 message locations');
  check(abi.latech_execute_source_job_v1() === 0 && JSON.parse(output(abi)).error.code === 'protocol' &&
    abi.latech_binary_len() === 0, 'source job reused a consumed upload');
  return { sha256: hash(pdf), places: places.length / 10, texts: texts.length, notes };
}

let engine;
try {
  await mkdir(artifacts, { recursive: true });
  const wasm = await readFile(wasmPath);
  const module = await WebAssembly.compile(wasm);
  const { createLatechMath, LatechMath, ParseError } = await import(pathToFileURL(bridgePath).href);
  engine = await createLatechMath(module);
  const names = ['main.tex', 'probe.sty', 'generated.tex'];
  const originals = Object.fromEntries(await Promise.all(names.map(async name => [name, await readFile(join(fixtures, name), 'utf8')])));
  const files = { 'probe.sty': originals['probe.sty'], 'generated.tex': originals['generated.tex'] };
  const options = { path: 'main.tex', files, includeLayout: true, clock: { year: 2026, month: 10, day: 15, time: 600 } };
  let document;
  const native = await readFile(nativePath);
  await record('wasm-pdf-and-journal-parity', async () => {
    document = engine.compilePdf(originals['main.tex'], options);
    await writeFile(join(artifacts, 'wasm.pdf'), document.pdf);
    await writeFile(join(artifacts, 'wasm-source-map.json'), JSON.stringify(document.sourceMap, null, 2));
    check(hash(native) === hash(document.pdf), 'native and WASM PDF bytes differ');
    check(document.pageCount === 1 && document.pages?.length === 1, 'expected a real single-page article');
    const bytes = Buffer.from(document.pdf);
    check(bytes.subarray(0, 5).toString() === '%PDF-', 'missing PDF header');
    check(bytes.includes(Buffer.from('/FontFile2')) && bytes.includes(Buffer.from('/ToUnicode')), 'PDF must embed its text font and Unicode map');
    const text = document.pages.flatMap(page => page.lines.map(line => line.text)).join('\n').replace(/\s+/g, ' ');
    for (const phrase of ['Portable café', 'DiskProbe', 'first snapshot', 'second snapshot DiskProbe']) {
      check(text.includes(phrase), `missing expected laid-out text: ${phrase}`);
    }
    check(document.sourceMap.generatedFiles.length === 1 && document.sourceMap.generatedFiles[0].text === expectedJournal, 'WASM journal does not contain the final staged rewrite');
    check(WebAssembly.Module.imports(module).length === 0, 'WASM unexpectedly requires host imports');
    const packed = direct(module, 'latech_execute_source_job_v1', abi => packedSourceJob(abi, engine, options.clock));
    return { sha256: hash(document.pdf), bytes: document.pdf.length, pages: document.pageCount, journal: expectedJournal, imports: [], packed };
  });
  await record('wasm-physical-origins-and-snapshots', async () => {
    check(document, 'PDF setup failed');
    const map = document.sourceMap;
    check(map.mainSource === 0 && map.sources[map.mainSource]?.path === 'main.tex', 'wrong mainSource identity');
    check(map.sources.every(source => source.managed === false), 'ordinary compiler inputs were declared managed');
    const generated = map.sources.filter(source => source.role === 'generated');
    check(generated.length === 2 && generated.every(source => basename(source.path) === 'generated.tex'), 'expected two immutable generated snapshots');
    const known = new Map(map.sources.map(source => [source, source.role === 'generated' ? snapshotText[generated.indexOf(source)] : originals[basename(source.path)]]));
    const validate = origin => {
      check(origin?.span && Number.isInteger(origin.span.start) && Number.isInteger(origin.span.end), 'origin lacks integral byte offsets');
      const source = map.sources.find(file => origin.span.start >= file.span.start && origin.span.end <= file.span.end);
      check(source && origin.span.start <= origin.span.end, 'origin leaves every immutable source snapshot');
      check(origin.expansion === null || (Number.isInteger(origin.expansion) && origin.expansion >= 0 && origin.expansion < map.expansions.length), 'origin expansion index is invalid');
      if (origin.localSpan) {
        check(origin.localSpan.start === origin.span.start - source.span.start && origin.localSpan.end === origin.span.end - source.span.start, 'localSpan disagrees with global source bytes');
      }
      return source;
    };
    for (const entry of map.expansions) {
      check(Number.isInteger(entry.name) && typeof map.names[entry.name] === 'string', 'macro trace has no interned name');
      validate(entry.call); validate(entry.definition);
    }
    let literalRuns = 0, unicodeRun = false;
    const seenSnapshots = new Set();
    for (const page of document.pages) for (const line of page.lines) for (const run of line.sources) {
      const source = validate(run.origin);
      if (source.role === 'generated') seenSnapshots.add(generated.indexOf(source));
      const text = known.get(source);
      if (!run.linear || text === undefined) continue;
      const local = { start: run.origin.span.start - source.span.start, end: run.origin.span.end - source.span.start };
      const physical = Buffer.from(text).subarray(local.start, local.end);
      const output = Buffer.from(line.text).subarray(run.output.start, run.output.end);
      check(physical.equals(output), 'linear layout run differs from its physical UTF-8 bytes');
      if (physical.length > 1) literalRuns++;
      if (physical.includes(Buffer.from('café'))) unicodeRun = true;
    }
    check(literalRuns >= 5 && unicodeRun, 'did not verify substantial literal runs including multibyte UTF-8');
    check(seenSnapshots.has(0) && seenSnapshots.has(1), 'saved and current macro output did not retain distinct generated snapshots');
    return { mainSource: map.mainSource, sourceCount: map.sources.length, generatedSnapshots: generated.length, literalRuns, unicodeRun, snapshotIndices: [...seenSnapshots].sort() };
  });
  await record('wasm-errors-and-buffer-ownership', async () => {
    check(document, 'PDF setup failed');
    const before = hash(document.pdf);
    const failingSource = originals['main.tex'].replace('\\begin{document}', '\\errmessage{Frontend intentional failure}\n\\begin{document}');
    let failure;
    try { engine.compilePdf(failingSource, options); }
    catch (error) { failure = error; }
    check(failure?.code && failure.message.includes('Frontend intentional failure'), 'compiler did not return a structured execution error');
    check(failure.path === 'main.tex' && failure.localSpan && failure.sourceMap?.mainSource === 0, 'failure lost the actual main source span');
    const physicalStart = Buffer.byteLength(failingSource.slice(0, failingSource.indexOf('\\errmessage')));
    check(failure.localSpan.start === physicalStart, 'execution error does not start at its physical command bytes');
    check(failure.sourceMap.generatedFiles[0]?.text === expectedJournal, 'failed WASM job lost its staged journal evidence');
    const second = engine.compilePdf(originals['main.tex'].replace('Portable café', 'A different article'), options);
    check(hash(second.pdf) !== before && hash(document.pdf) === before, 'a later engine call mutated an earlier returned PDF');
    check(Object.keys(files).every(name => files[name] === originals[name]), 'WASM mutated a supplied virtual input');
    if (engine.supportsSourceFormatCapture) {
      for (const text of ['ASCII', 'café 😀']) {
        const source = String.raw`\catcode123=1 \catcode125=2 \def\test{${text}}\dump`;
        const format = engine.makeSourceFormat({ source, clock: options.clock });
        check(format.sourceMap.sources[0].span.end === Buffer.byteLength(source), 'format upload lost UTF-8 bytes');
      }
      for (const source of ['ascii\ud800', 'ascii\udc00']) {
        let invalid;
        try { engine.makeSourceFormat({ source }); } catch (error) { invalid = error; }
        check(invalid instanceof TypeError && /valid Unicode/.test(invalid.message), 'accepted an unpaired surrogate');
      }
    }
    if (WebAssembly.Module.exports(module).some(item => item.name === 'latech_execute_source_v1')) {
      const without = (...names) => {
        const exports = { ...new WebAssembly.Instance(module).exports };
        for (const name of names) delete exports[name];
        return new LatechMath({ exports });
      };
      const v3 = 'latech_execute_analysis_v3';
      const v2 = [v3, 'latech_execute_analysis_v2', 'latech_execute_pdf_v2'];
      const binary = [...v2, 'latech_execute_analysis_v1', 'latech_execute_pdf_v1'];
      const rows = without(v3);
      const packed = without(...v2);
      const tuples = without(...binary);
      const legacy = without(...binary, 'latech_execute_source_v1');
      const fresh = without();
      try {
        const unicode = 'é😀}\r\n\\label{α}';
        const first = fresh.analyze(unicode);
        const expectedAnalysis = JSON.stringify(legacy.analyze(unicode));
        check(JSON.stringify(first) === expectedAnalysis && first.diagnostics[0]?.range.start.character === 3,
          'first analysis lost the UTF-16 diagnostic or differs from the original ABI');
        first.mathCommands.fill('changed by caller');
        check(JSON.stringify(fresh.analyze(unicode)) === expectedAnalysis, 'second analysis lost the original command list');
        const limit = 1 << 20;
        const prefix = '%é😀';
        const exact = prefix + 'a'.repeat(limit - Buffer.byteLength(JSON.stringify({ operation: 'analyze', source: prefix })));
        check(fresh.analyze(exact).mode === 'raw-source', 'exact 1 MiB UTF-8 request failed');
        let overflow;
        try { fresh.analyze(exact + 'a'); } catch (error) { overflow = error; }
        check(overflow instanceof ParseError && overflow.code === 'inputLimit', 'accepted one extra input byte');
        check(JSON.stringify(fresh.analyze(unicode)) === expectedAnalysis, 'input limit corrupted subsequent analysis');
        const original = JSON.stringify(legacy.compilePdf(originals['main.tex'], options));
        for (let i = 0; i < 2; i++) {
          check(JSON.stringify(fresh.compilePdf(originals['main.tex'], options)) === original,
            'first or second PDF after analysis differs from the original ABI');
        }
        check(JSON.stringify(tuples.compilePdf(originals['main.tex'], options)) === original, 'source tuples changed PDF');
        check(JSON.stringify(document) === original, 'first compact PDF differs from the original ABI');
        const copy = engine.compilePdf(originals['main.tex'], options);
        check(JSON.stringify(copy) === original, 'reused names or expansion traces changed the PDF response');
        copy.sourceMap.names.fill('changed by caller');
        copy.sourceMap.expansions[0].call.span.start = -1;
        copy.pdf.fill(0);
        check(JSON.stringify(document) === original && JSON.stringify(engine.compilePdf(originals['main.tex'], options)) === original,
          'caller mutation leaked across PDF responses');
        let fullError;
        try { legacy.compilePdf(failingSource, options); } catch (error) { fullError = error; }
        check(failure.message === fullError.message && JSON.stringify(failure) === JSON.stringify(fullError),
          'compact execution changed error provenance');
        const macros = '\\documentclass{article}\\begin{document}\\def\\a{abc}\\def\\b{\\a}\\b\\b\\a\\a\\a\\end{document}';
        const named = { ...options, path: 'café.tex' };
        const compiled = engine.compilePdf(macros, named);
        const fullMacros = JSON.stringify(legacy.compilePdf(macros, named));
        check(JSON.stringify(packed.compilePdf(macros, named)) === fullMacros, 'v1 PDF expansion origins changed');
        check(JSON.stringify(compiled) === fullMacros, 'nested or repeated macro origins changed');
        const trace = compiled.sourceMap.expansions.at(-1);
        const previous = compiled.sourceMap.expansions.at(-2);
        const originalDefinition = previous.definition.span.start;
        trace.definition.span.start = -1;
        check(previous.definition.span.start === originalDefinition, 'repeated expansions share a mutable definition');
        const start = trace.call.span.start;
        trace.call.localSpan.start = -1;
        check(trace.call.span.start === start, 'local span aliases global span');
        for (const source of [
          '', '😀\\def\\foo{é}\r\n\\foo\\label{a}\\ref{a}}', '\\begin{test}😀é\\label{a}\\ref{a}\\cite{b,c}\\end{test}\r\n{',
          '\\section{α} \\begin{x} $x_i^2$ \\end{x}% text\n'.repeat(32),
          '% no locations 😀\r\nplain text',
          '\\def\\f#1{#1}~\\f{é} & $$a_i^2$$ % comment\r\n\\verb|$|\\section[short]{long}',
          '\\begin{α}😀\\label{x}\\ref{x}\\end{α}}\\begin{β}\\cite{a,b}\\end{β}}\r\n'.repeat(12),
        ]) {
          for (const includeTokens of [false, true]) {
            const expected = JSON.stringify(legacy.analyze(source, { includeTokens }));
            check(JSON.stringify(tuples.analyze(source, { includeTokens })) === expected, 'source tuples changed analysis');
            check(JSON.stringify(packed.analyze(source, { includeTokens })) === expected, 'v1 binary analysis changed');
            check(JSON.stringify(rows.analyze(source, { includeTokens })) === expected, 'v2 binary analysis changed');
            const actual = engine.analyze(source, { includeTokens });
            engine.analyze('different input');
            check(JSON.stringify(actual) === expected, 'compact analysis changed field order, ranges or symbols');
            actual.mathCommands.fill('changed by caller');
            if (actual.symbols[0]?.range) actual.symbols[0].range.end.character = -1;
            if (actual.diagnostics[0]?.range) actual.diagnostics[0].range.start.line = -1;
            actual.nodes[0].children.length = 0;
            actual.nodes[0].span.start = -1;
            if (actual.tokens?.length) actual.tokens[0].span.end = -1;
            check(JSON.stringify(engine.analyze(source, { includeTokens })) === expected, 'analysis arrays alias earlier results');
          }
        }
        let edited = '\\section{α}\r\nSome words here.\n\\label{a} \\ref{a}';
        for (const [from, to] of [
          ['words', 'longer words'], ['here', 'hér😀'], ['. ', '.\n\n'], ['{a} ', '{b} '], ['Some', '\\begin{x}Some'],
          ['longer', '% longer\n'], ['\\ref{a}', '\\ref{b}\\end{x}'], ['\\section', '\\verb|}|\\section'], ['', '}'], ['}', ''],
          ['\\label{a}', '\\label{\ufeffa}\\begin{\ufeffb}'],
        ]) {
          edited = edited.replace(from, to);
          const fullAnalysis = legacy.analyze(edited, { includeTokens: true });
          for (const bridge of [rows, engine]) {
            check(JSON.stringify(bridge.analyze(edited, { includeTokens: true })) === JSON.stringify(fullAnalysis), 'analysis after an edit differs from a fresh parse');
            const { nodes, symbols, ...summary } = JSON.parse(JSON.stringify(bridge.analyze(edited, { includeTokens: true, includeNodes: false })));
            check(nodes.length === 0 && JSON.stringify(symbols) === JSON.stringify(fullAnalysis.symbols.map(
              ({ span, target, ...symbol }) => ({ ...symbol, scopeKind: fullAnalysis.nodes[symbol.scope].kind, span, target }),
            )), 'analysis without nodes changed symbols');
            check(Object.keys(summary).every(name => JSON.stringify(summary[name]) === JSON.stringify(fullAnalysis[name])), 'analysis without nodes changed another field');
          }
        }
        const unnamed = engine.analyze('\\begin{first}');
        for (let i = 0; i < 40; i++) {
          const source = Array.from({ length: 60 }, (_, j) => `\\begin{e${i}-${j}}\\label{l${i}-${j}}\\ref{l${i}-${j}}`).join('\n');
          check(JSON.stringify(engine.analyze(source)) === JSON.stringify(rows.analyze(source)), 'replaced names changed analysis');
        }
        check(unnamed.nodes[1].name === 'first', 'a later call changed the names of deferred nodes');
        const deferred = engine.analyze(edited);
        const plain = { ...deferred };
        engine.analyze('another source');
        check(JSON.stringify(deferred) === JSON.stringify(legacy.analyze(edited)) && deferred.nodes === deferred.nodes, 'a later call changed deferred nodes');
        check(JSON.stringify(plain) === JSON.stringify(structuredClone(deferred)), 'copied analysis lost its nodes');
        const frozen = Object.freeze(engine.analyze(edited, { includeTokens: true }));
        let readOnly;
        try { frozen.tokens = []; } catch (error) { readOnly = error; }
        check(readOnly instanceof TypeError && frozen.nodes === frozen.nodes && JSON.stringify(frozen) === JSON.stringify(legacy.analyze(edited, { includeTokens: true })), 'a frozen analysis lost its nodes or tokens');
        for (const lint of [{ L0011: 'error' }, { L0011: 'off', L0010: 'warning' }]) {
          check(JSON.stringify(engine.analyze('\\ref{x}', { lint })) === JSON.stringify(legacy.analyze('\\ref{x}', { lint })), 'lint levels changed');
        }
        for (const lint of [{ L0011: 'loud' }, { L0000: 'off' }]) {
          const messages = [engine, legacy].map(bridge => {
            try { bridge.analyze('x', { lint }); } catch (error) { return JSON.stringify([error.message, error]); }
          });
          check(messages[0] && messages[0] === messages[1], 'invalid lint options changed their error');
        }
        for (const bridge of [rows, packed, fresh]) {
          let tooLarge;
          try { bridge.analyze('a '.repeat(90000), { includeTokens: true }); } catch (error) { tooLarge = error; }
          check(tooLarge instanceof ParseError && tooLarge.code === 'outputLimit', 'analysis missed its logical output limit');
          for (const source of ['% ok', '😀}\\label{x}\\ref{x}']) {
            const recovered = bridge.analyze(source, { includeTokens: true });
            check(JSON.stringify(recovered) === JSON.stringify(legacy.analyze(source, { includeTokens: true })),
              'analysis did not recover after rejection');
          }
        }
      } finally {
        fresh.dispose();
        rows.dispose();
        packed.dispose();
        tuples.dispose();
        legacy.dispose();
      }
    }
    return { code: failure.code, errorPath: failure.path, localSpan: failure.localSpan, previousPdfPreserved: true };
  });
  await record('wasm-native-special-boundary', async () => {
    let failure;
    try { engine.compilePdf(originals['main.tex'].replace('\\begin{document}', '\\special{unsupported-backend}\n\\begin{document}'), options); }
    catch (error) { failure = error; }
    check(failure?.code && /special/i.test(failure.message), 'native PDF compilation silently accepted an uninterpreted backend special');
    return { code: failure.code, message: failure.message };
  });
  await record('wasm-math-and-raw-editor-analysis', async () => {
    const math = engine.renderMath('\\frac{a_1+b^2}{\\sqrt{x}}');
    check(math.width > 0 && math.height > 0 && /<path\b/.test(math.svg), 'math renderer returned no painted paths');
    check(math.mathml.includes('<mfrac>') && math.mathml.includes('<msqrt>'), 'accessible math structure lost its fraction or radical');
    const options = { macros: { '\\word': '\\text{é λ}' } };
    const source = '\\word + x';
    const original = JSON.stringify(math);
    math.sourceMap.names.fill('changed by caller');
    const raster = engine.rasterizeMath(source, { ...options, pixelsPerEm: 48, subpixelRows: 8 });
    const map = raster.sourceMap;
    const trace = map.expansions.find(trace => map.names[trace.name] === 'word');
    check(trace && trace.call.span.start === map.inputOffset && map.inputOffset === Buffer.byteLength('\\def\\word{\\text{é λ}}\n'), 'wrong UTF-8 macro origin');
    check(map.names.includes('def') && !map.names.includes('changed by caller'), 'source map mutation leaked across calls');
    check(JSON.stringify(map) === JSON.stringify(engine.renderMath(source, options).sourceMap), 'SVG and raster expansion maps differ');
    let missing;
    try { engine.renderMath('é+🌕'); } catch (error) { missing = error; }
    check(missing instanceof ParseError && missing.code === 'compile' && missing.span.start === 3 && missing.span.end === 7
      && missing.range.start.character === 2 && missing.range.end.character === 4, 'missing glyph lost its byte or UTF-16 range');
    check(JSON.stringify(engine.renderMath('\\frac{a_1+b^2}{\\sqrt{x}}')) === original, 'later math output depends on earlier macros or errors');
    const abi = new WebAssembly.Instance(module).exports;
    if (typeof abi.latech_execute_math_v1 === 'function') {
      const request = Buffer.from(JSON.stringify({ operation: 'renderMath', source, options }));
      const execute = count => {
        check(abi.latech_input_begin(request.length) === 1, 'math request allocation failed');
        new Uint8Array(abi.memory.buffer, abi.latech_input_ptr(), request.length).set(request);
        const shared = count === undefined ? abi.latech_execute() : abi.latech_execute_math_v1(count);
        const json = Buffer.from(abi.memory.buffer, abi.latech_output_ptr(), abi.latech_output_len()).toString();
        return { shared, json };
      };
      const full = execute();
      const first = execute(0);
      check(first.shared > 0 && first.json === full.json && execute(first.shared + 1).json === full.json, 'invalid math prefix negotiation');
      const compact = execute(first.shared);
      const suffix = JSON.parse(compact.json).result.sourceMap.names;
      check(compact.shared === first.shared && JSON.stringify(suffix) === JSON.stringify(map.names.slice(first.shared)), 'compact response lost user-defined names');
    }
    const raw = engine.analyze('\\documentclass{article}\\def\\Saved{\\special{literal}}\\begin{document}Valid.\\end{document}', { includeTokens: true });
    check(raw.mode === 'raw-source' && raw.tokens?.length > 0 && !raw.diagnostics.some(diagnostic => diagnostic.severity === 'error'), 'raw editor analysis failed for a dormant macro body');
    const packed = direct(module, 'latech_execute_analysis_v3', abi => packedAnalysis(abi, engine));
    return { width: math.width, height: math.height, rawMode: raw.mode, rawTokens: raw.tokens.length, packed };
  });
} catch (error) {
  cases.push({ id: 'wasm-availability-or-setup', status: 'ERROR', reason: error.stack ?? String(error) });
} finally {
  engine?.dispose();
}
const report = { version: 1, complete: true, wasm: wasmPath, bridge: bridgePath, cases, passed: cases.length === 5 && cases.every(item => item.status === 'PASS') };
await writeFile(join(artifacts, 'report.json'), JSON.stringify(report, null, 2) + '\n');
console.log(JSON.stringify(report));
process.exitCode = report.passed ? 0 : 1;

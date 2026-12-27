const { modules, controllerBytes, ...report } = JSON.parse(document.querySelector("#inputs").textContent);
const { corpus, startupSource, baselineVersion } = report;
const status = document.querySelector("#status");
const results = document.querySelector("#results");
const target = document.querySelector("#target");
const names = Object.keys(modules);
const bench = await controller(Uint8Array.from(atob(controllerBytes), ch => ch.charCodeAt(0)));
const {browserOrder} = bench.plan;
const pairs = browserOrder.at(-1).round + 1;
const samples = [];
const first = { source: startupSource, displayMode: true };
const sources = Object.fromEntries(
  names.map((name) => [
    name,
    new Blob([Uint8Array.from(atob(modules[name]), (c) => c.charCodeAt(0))], {
      type: "text/javascript",
    }),
  ]),
);

async function load(name) {
  const url = URL.createObjectURL(sources[name]);
  try {
    const start = performance.now();
    const module = await import(url);
    const importMs = performance.now() - start;
    const api = name === "KaTeX" ? module.default : module;
    if (name === "KaTeX" && api.version !== baselineVersion) {
      throw new Error("Unexpected KaTeX version " + api.version);
    }
    const options = [false, true].map((displayMode) =>
      name === "KaTeX" ? { displayMode, output: "mathml", throwOnError: true } : { displayMode },
    );
    return { name, api, options, importMs };
  } finally {
    URL.revokeObjectURL(url);
  }
}

function tree(node) {
  // KaTeX emits a bare thin space in the DOM and an mtext in the string API.
  if (node.nodeType === Node.TEXT_NODE) return [node.data === "\u2009" ? "mtext" : "#text", node.data];
  const tag = node.localName === "mstyle" ? "mrow" : node.localName;
  if (tag === "semantics") return tree(node.firstElementChild);
  if (!node.children.length) return [tag, node.textContent];
  const children = Array.from(node.childNodes)
    .filter((child) => !(tag === "mtd" && child.matches?.('mspace[width="0"][aria-hidden="true"]')))
    .map(tree);
  if (tag === "mrow" && children.length === 1) return children[0];
  if ((tag === "math" || tag === "mtd") && children.length === 1 && children[0][0] === "mrow") {
    return [tag, ...children[0].slice(1)];
  }
  return [tag, ...children];
}

function signature(slot, item) {
  const math = slot.querySelector("math");
  if (
    slot.querySelectorAll("math").length !== 1 ||
    slot.querySelector("merror,.katex-error") ||
    math.namespaceURI !== "http://www.w3.org/1998/Math/MathML" ||
    (math.getAttribute("display") === "block") !== item.displayMode
  ) {
    throw new Error("Invalid MathML for " + item.source);
  }
  const { width, height } = math.getBoundingClientRect();
  if (!(width > 0 && height > 0)) throw new Error("Missing layout for " + item.source);
  return JSON.stringify(tree(math));
}

function validate(engines, item, slot) {
  let expected;
  for (const { name, api, options } of engines) {
    const settings = options[Number(item.displayMode)];
    slot.innerHTML = api.renderToString(item.source, settings);
    const stringTree = signature(slot, item);
    api.render(item.source, slot, settings);
    const domTree = signature(slot, item);
    if (stringTree !== domTree || (expected && domTree !== expected)) {
      throw new Error(
        name +
          " differs for " +
          item.source +
          "\n" +
          (expected ?? stringTree) +
          "\n" +
          stringTree +
          "\n" +
          domTree,
      );
    }
    expected = domTree;
  }
  return expected;
}

function strings({ api, options }, items, passes) {
  let checksum = 0;
  const start = performance.now();
  for (let pass = 0; pass < passes; pass++) {
    for (const { source, displayMode } of items) {
      const text = api.renderToString(source, options[Number(displayMode)]);
      checksum += text.length + text.charCodeAt(text.length >> 1);
    }
  }
  const ms = performance.now() - start;
  if (!(checksum > 0)) throw new Error("Empty string result");
  return { ms, calls: items.length * passes, checksum };
}

function layout({ api, options }, items, slots, expected) {
  for (const slot of slots) slot.replaceChildren();
  target.getBoundingClientRect();
  let checksum = 0;
  const start = performance.now();
  for (let i = 0; i < items.length; i++) {
    const { source, displayMode } = items[i];
    api.render(source, slots[i], options[Number(displayMode)]);
    const box = slots[i].getBoundingClientRect();
    checksum += box.height;
  }
  const ms = performance.now() - start;
  for (let i = 0; i < items.length; i++) {
    if (signature(slots[i], items[i]) !== expected[i]) {
      throw new Error("Layout changed for " + items[i].source);
    }
  }
  return { ms, calls: items.length, checksum };
}

async function measure() {
  report.started = new Date().toISOString();
  report.browser = navigator.userAgent;
  report.threads = navigator.hardwareConcurrency;
  report.viewport = { width: innerWidth, height: innerHeight, scale: devicePixelRatio };
  const engines = [];
  for (const name of names) engines.push(await load(name));
  const preview = target.appendChild(document.createElement("div"));
  const firstTree = validate(engines, first, preview);
  const fraction = preview.querySelector("mfrac");
  if (
    !(
      fraction.firstElementChild.getBoundingClientRect().bottom <=
      fraction.lastElementChild.getBoundingClientRect().top
    )
  ) {
    throw new Error("This browser did not stack the quadratic formula fraction.");
  }
  const slots = corpus.map(() => target.appendChild(document.createElement("div")));
  const expected = corpus.map((item, index) => validate(engines, item, slots[index]));
  report.normalizedMathML = expected;
  await document.fonts.ready;

  for (const engine of engines) {
    engine.passes = bench.calibrate(count => strings(engine, corpus, count).ms, true);
    engine.checksum = strings(engine, corpus, engine.passes).checksum;
    engine.firstChecksum = strings(engine, [first], 1).checksum;
    layout(engine, corpus, slots, expected);
  }
  const operations = {
    firstString: renderer => strings(renderer, [first], 1),
    firstLayout: renderer => layout(renderer, [first], [preview], [firstTree]),
    warmString: renderer => strings(renderer, corpus, renderer.passes),
    warmLayout: renderer => layout(renderer, corpus, slots, expected),
  };
  let shown;
  for (const {round, engine:index, operation, cold} of browserOrder) {
    if (round !== shown) {
      status.textContent = "Measuring pair " + (round + 1) + " of " + pairs;
      await new Promise(requestAnimationFrame);
      shown = round;
    }
    const engine = engines[index];
    const {name} = engine;
    const renderer = cold ? await load(name) : engine;
    const sample = operations[operation](renderer);
    if (operation.endsWith("String") && sample.checksum !== (cold ? engine.firstChecksum : engine.checksum)) {
      throw new Error(name + " string checksum changed");
    }
    samples.push({round, name, operation, importMs:cold ? renderer.importMs : undefined, ...sample});
  }
}

function summarize() {
  const lines = ["Operation               Renderer  Median us/call   Range"];
  for (const operation of new Set(samples.map((row) => row.operation))) {
    for (const name of names) {
      const group = samples.filter(row => row.operation === operation && row.name === name);
      const {median, min, max} = bench.stats(group.map(row => row.ms), group[0].calls);
      lines.push(
        operation.padEnd(24) +
          name.padEnd(10) +
          median.toFixed(2).padStart(14) +
          "   " +
          min.toFixed(2) +
          " to " +
          max.toFixed(2),
      );
    }
  }
  return lines.join("\n");
}

try {
  await measure();
  report.summary = summarize();
  results.textContent = report.summary;
  status.textContent =
    "Finished " +
    pairs +
    " pairs on " +
    corpus.length +
    " expressions. Excluded " +
    report.excluded.length +
    ". Zero means below timer resolution.";
} catch (error) {
  report.error = String(error);
  status.textContent = "Comparison failed";
  results.textContent = report.error;
}
report.finished = new Date().toISOString();
report.samples = samples;
const save = document.querySelector("a");
save.href = URL.createObjectURL(
  new Blob([JSON.stringify(report, null, 2)], { type: "application/json" }),
);
save.hidden = false;

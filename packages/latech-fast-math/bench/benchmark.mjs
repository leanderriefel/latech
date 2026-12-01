import { spawnSync } from "node:child_process";
import { availableParallelism, cpus, release } from "node:os";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { startupSource, workloads } from "./corpus.mjs";

const katexVersion = "0.19.1";
const sampleCount = 21;
const sampleTargetMs = 80;
const latechUrl = new URL("../dist/index.js", import.meta.url);
const katexUrl = process.argv[2]
  ? pathToFileURL(resolve(process.argv[2]))
  : new URL(
      "../../../target/latech-fast-math-benchmark/node_modules/katex/dist/katex.mjs",
      import.meta.url,
    );

const latech = await import(latechUrl).catch((cause) => {
  throw new Error("Build the LaTech fast math package before benchmarking.", { cause });
});
const { default: katex } = await import(katexUrl).catch((cause) => {
  throw new Error(
    "Expected KaTeX " + katexVersion + " at " + katexUrl.href + ".\n"
      + "Install it from the repository root with:\n"
      + "npm install --prefix target/latech-fast-math-benchmark --ignore-scripts "
      + "--no-save --package-lock=false --no-audit --no-fund katex@" + katexVersion + "\n"
      + "Or pass the path to the release's dist/katex.mjs as the first argument.",
    { cause },
  );
});
if (katex?.version !== katexVersion) {
  throw new Error("Expected KaTeX " + katexVersion + ", found " + katex?.version);
}

const engines = [
  {
    name: "LaTech",
    url: latechUrl,
    render: latech.renderToString,
    options: [{ displayMode: false }, { displayMode: true }],
  },
  {
    name: "KaTeX",
    url: katexUrl,
    render: katex.renderToString,
    options: [
      { displayMode: false, output: "mathml", throwOnError: true },
      { displayMode: true, output: "mathml", throwOnError: true },
    ],
  },
];

function percentile(values, fraction) {
  const sorted = values.slice().sort((left, right) => left - right);
  return sorted[Math.ceil(sorted.length * fraction) - 1];
}

function validateCorpus(engine, corpus) {
  const sizes = [];
  for (const { source, displayMode } of corpus) {
    const markup = engine.render(source, engine.options[Number(displayMode)]);
    const math = /<math(?:\s[^>]*)?>/.exec(markup);
    if (!math || !markup.includes("</math>") || /<merror\b/.test(markup)
        || /\bdisplay="block"/.test(math[0]) !== displayMode) {
      throw new Error(engine.name + " returned unexpected MathML for " + source);
    }
    sizes.push(Buffer.byteLength(markup));
  }
  return percentile(sizes, 0.5);
}

let checksum = 0;
function measureBatch(engine, corpus, passes) {
  const { render, options } = engine;
  let result = 0;
  const start = performance.now();
  for (let pass = 0; pass < passes; pass++) {
    for (let index = 0; index < corpus.length; index++) {
      const { source, displayMode } = corpus[index];
      const markup = render(source, options[Number(displayMode)]);
      // Reading a character also consumes the result when a renderer uses rope strings.
      result += markup.length + markup.charCodeAt((index + pass) % markup.length);
    }
  }
  const elapsed = performance.now() - start;
  checksum += result;
  return elapsed;
}

function calibrate(engine, corpus) {
  let passes = 1;
  let elapsed = measureBatch(engine, corpus, passes);
  while (elapsed < sampleTargetMs) {
    passes *= 2;
    elapsed = measureBatch(engine, corpus, passes);
  }
  return Math.max(1, Math.round(passes * sampleTargetMs / elapsed));
}

function measureWarm(corpus) {
  const passes = engines.map((engine) => calibrate(engine, corpus));
  const measurements = engines.map(() => []);
  for (let sample = 0; sample < sampleCount; sample++) {
    const order = sample % 2 === 0 ? [0, 1] : [1, 0];
    for (const index of order) {
      const duration = measureBatch(engines[index], corpus, passes[index]);
      measurements[index].push(duration * 1_000 / (passes[index] * corpus.length));
    }
  }
  return measurements;
}

const coldScript = [
  "const [url, rawOptions, source] = process.argv.slice(1);",
  "const options = JSON.parse(rawOptions);",
  "const start = performance.now();",
  "const imported = await import(url);",
  "const loaded = performance.now();",
  "const renderer = imported.default ?? imported;",
  "const firstStart = performance.now();",
  "const markup = renderer.renderToString(source, options);",
  "const result = markup.length + markup.charCodeAt(markup.length >> 1);",
  "const completed = performance.now();",
  "console.log(JSON.stringify({ importMs: loaded - start, firstMs: completed - firstStart, result }));",
].join("\n");

function measureCold(engine) {
  const args = [
    "--input-type=module", "--eval", coldScript,
    engine.url.href, JSON.stringify(engine.options[1]), startupSource,
  ];
  const started = performance.now();
  const child = spawnSync(process.execPath, args, {
    encoding: "utf8",
    env: { ...process.env, NODE_DISABLE_COMPILE_CACHE: "1" },
  });
  const totalMs = performance.now() - started;
  if (child.status !== 0) {
    throw child.error ?? new Error(engine.name + " startup failed:\n" + child.stderr);
  }
  const { importMs, firstMs, result } = JSON.parse(child.stdout);
  checksum += result;
  return { importMs, firstMs, totalMs };
}

const fixed = (number) => number.toFixed(2);
console.log(
  "Node " + process.version + " (V8 " + process.versions.v8 + "), "
    + process.platform + " " + release() + " " + process.arch + ", "
    + cpus()[0].model + ", available threads " + availableParallelism(),
);
console.log("Comparing LaTech with KaTeX " + katexVersion + " in MathML-only mode.");

const warm = [];
for (const [workload, corpus] of Object.entries(workloads)) {
  const sizes = engines.map((engine) => validateCorpus(engine, corpus));
  const [ours, theirs] = measureWarm(corpus);
  const candidateMedian = percentile(ours, 0.5);
  const baselineMedian = percentile(theirs, 0.5);
  warm.push({
    workload,
    expressions: corpus.length,
    "LaTech p50 µs": fixed(candidateMedian),
    "LaTech p95 µs": fixed(percentile(ours, 0.95)),
    "KaTeX p50 µs": fixed(baselineMedian),
    "KaTeX p95 µs": fixed(percentile(theirs, 0.95)),
    "p50 ratio": fixed(baselineMedian / candidateMedian) + "x",
    "LaTech p50 bytes": sizes[0],
    "KaTeX p50 bytes": sizes[1],
  });
}
console.log("\nWarm parse and serialization, " + sampleCount + " batches per workload and renderer");
console.table(warm);

const cold = engines.map(() => []);
for (let sample = 0; sample < sampleCount; sample++) {
  const order = sample % 2 === 0 ? [0, 1] : [1, 0];
  for (const index of order) {
    cold[index].push(measureCold(engines[index]));
  }
}

console.log(
  "\nFresh Node processes with a warm filesystem, "
    + sampleCount + " runs per renderer"
    + "\nFirst expression (display): " + startupSource,
);
const coldMetrics = [
  ["Import", "importMs"],
  ["First render", "firstMs"],
  ["Whole process", "totalMs"],
];
console.table(engines.map((engine, index) => {
  const row = { renderer: engine.name };
  for (const [label, key] of coldMetrics) {
    const values = cold[index].map((run) => run[key]);
    row[label + " p50 ms"] = fixed(percentile(values, 0.5));
    row[label + " p95 ms"] = fixed(percentile(values, 0.95));
  }
  return row;
}));
console.log("Output checksum: " + checksum);

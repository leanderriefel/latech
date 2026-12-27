import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { cpus, release } from "node:os";
import { join } from "node:path";
import { controller } from "./controller.mjs";

const [, , baseline, output] = process.argv;
if (!baseline || !output?.endsWith(".html")) {
  throw new Error("Usage: node bench/browser.mjs <local-katex-directory> <new-report.html>");
}
const binary = await readFile(new URL("../../../target/latech-fast-math-benchmark/bench.wasm", import.meta.url));
const {plan:{startupSource, corpus, baselineVersion}} = await controller(binary);
const pkg = JSON.parse(await readFile(join(baseline, "package.json"), "utf8"));
if (pkg.name !== "katex" || pkg.version !== baselineVersion) {
  throw new Error("Expected a local KaTeX " + baselineVersion + " package.");
}

// A module loaded from a blob URL has no sibling directory for the WASM file.
const loader = await readFile(new URL("../dist/index.js", import.meta.url), "utf8");
const wasm = await readFile(new URL("../dist/fast-math.wasm", import.meta.url));
const wasmPath = '"./fast-math.wasm"';
if (!loader.includes(wasmPath)) throw new Error("Missing Fast Math WASM path in loader");
const latech = Buffer.from(loader.replace(wasmPath, `"data:application/wasm;base64,${wasm.toString("base64")}"`));
const katex = await readFile(join(baseline, "dist/katex.mjs"));
const script = (await readFile(new URL("./controller.mjs", import.meta.url), "utf8")) + "\n" +
  await readFile(new URL("./measure.js", import.meta.url), "utf8");
const hash = (data) => createHash("sha256").update(data).digest("hex");
const inputs = {
  buildHost: {
    node: process.version,
    os: process.platform,
    release: release(),
    cpu: cpus()[0].model.trim(),
  },
  sha256: {
    LaTech: hash(latech),
    KaTeX: hash(katex),
    corpus: hash(JSON.stringify(corpus)),
    script: hash(script),
    controller: hash(binary),
  },
  baselineVersion: pkg.version,
  startupSource,
  corpus,
  excluded: [],
  controllerBytes: binary.toString("base64"),
  modules: { LaTech: latech.toString("base64"), KaTeX: katex.toString("base64") },
};
await writeFile(
  output,
  `<!doctype html>
<meta charset="utf-8">
<title>Fast Math browser comparison</title>
<h1>Fast Math and KaTeX ${pkg.version}</h1>
<p id="status">Checking MathML. Keep this tab in the foreground.</p>
<pre id="results"></pre>
<a hidden download="fast-math.json">Save measurements and sources</a>
<div id="target" style="width: 960px; font-size: 20px;"></div>
<script id="inputs" type="application/json">${JSON.stringify(inputs).replaceAll(
    "<",
    "\\u003c",
  )}</script>
<script type="module">${script}</script>
`,
  { flag: "wx" },
);
console.log("Open " + output + " in each browser on this host.");

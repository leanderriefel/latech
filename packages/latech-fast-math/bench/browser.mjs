import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { cpus, release } from "node:os";
import { join } from "node:path";
import { startupSource, workloads } from "./corpus.mjs";

const [, , baseline, output] = process.argv;
if (!baseline || !output?.endsWith(".html")) {
  throw new Error("Usage: node bench/browser.mjs <local-katex-directory> <new-report.html>");
}
const pkg = JSON.parse(await readFile(join(baseline, "package.json"), "utf8"));
if (pkg.name !== "katex" || pkg.version !== "0.19.1") {
  throw new Error("Expected a local KaTeX 0.19.1 package.");
}

const extra = [
  "\\int_0^1 x^2 dx=\\frac13",
  "\\prod_{k=1}^n k=n!",
  "\\def\\sq#1{#1^2}\\sq{x}+\\sq{y}",
  "\\newcommand{\\samplefrac}[2]{\\frac{#1}{#2}}\\samplefrac{x}{y}",
  "\\begin{pmatrix}1&2\\\\3&4\\end{pmatrix}",
  "\\begin{bmatrix}\\frac{a}{b}&\\sqrt{c}\\\\x_i&y^2\\end{bmatrix}",
  "\\begin{array}{cc}x&y\\\\a&b\\end{array}",
  "\\begin{aligned}ax+by&=c\\\\d&=e\\end{aligned}",
];

function exclusion({ source, displayMode }) {
  if (/\\(sin|cos|log|lim)(?![A-Za-z])/.test(source)) return "Named operator and invisible application";
  if (source.includes("\\,")) return "Thin space as text or mspace";
  if (!displayMode && /\\(sum|prod)(?![A-Za-z])/.test(source))
    return "Inline movable limits or side scripts";
}

const corpus = [];
const excluded = [];
for (const [group, items] of Object.entries({
  ...workloads,
  extra: extra.flatMap((source) => [false, true].map((displayMode) => ({ source, displayMode }))),
})) {
  for (const item of items) {
    const reason = exclusion(item);
    if (reason) excluded.push({ group, ...item, reason });
    else corpus.push({ group, ...item });
  }
}

const latech = await readFile(new URL("../dist/index.js", import.meta.url));
const katex = await readFile(join(baseline, "dist/katex.mjs"));
const script = await readFile(new URL("./measure.js", import.meta.url), "utf8");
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
  },
  baselineVersion: pkg.version,
  startupSource,
  corpus,
  excluded,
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

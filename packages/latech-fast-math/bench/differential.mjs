import { deepStrictEqual, ok, throws } from "node:assert/strict";
import { createHash } from "node:crypto";
import { pathToFileURL } from "node:url";
import * as candidate from "../dist/index.js";
import { workloads } from "./corpus.mjs";

if (!process.argv[2]) throw new Error("Usage: node bench/differential.mjs <frozen-renderer.mjs>");
const baseline = await import(pathToFileURL(process.argv[2]));
ok(baseline.renderToString !== candidate.renderToString, "Supply a separate baseline build");

const target = { innerHTML: "previous" };
for (const source of ["x_i%c\n_j", "\\def\\f#1{#1}\\f{\\unknown}", "\\def\\f{x}\\f{", "\\left.π\\right?"]) {
  throws(() => candidate.render(source, target), candidate.ParseError);
  deepStrictEqual(target.innerHTML, "previous");
}
candidate.render("x_i", target);
deepStrictEqual(target.innerHTML, baseline.renderToString("x_i"));

function result(api, source, displayMode) {
  try {
    return { mathml: api.renderToString(source, { displayMode }) };
  } catch (error) {
    if (!(error instanceof api.ParseError)) throw error;
    return { name: error.name, message: error.message, position: error.position };
  }
}

function* expressions() {
  for (const { source } of Object.values(workloads).flat()) yield source;
  for (const size of [32767, 32768, 32769]) {
    yield "x".padEnd(size);
    yield "\\text{😀}".padStart(size);
    yield "\\def\\a{" + "x".repeat(size >> 1) + "}\\a\\a" + (size % 2 ? "+" : "");
  }
  for (const depth of [62, 63, 64, 65, 66]) {
    const group = "{".repeat(depth) + "x" + "}".repeat(depth);
    yield group;
    yield "\\def\\a#1{#1}\\a{" + group + "}";
    yield "\\def\\a#1{#1}\\a x+\\a{" + group + "}";
    yield "\\left.".repeat(depth) + ".25" + "\\right|".repeat(depth);
    yield "x^" + group;
    yield "{".repeat(depth) + "x^2" + "}".repeat(depth);
  }
  const recursive = "\\" + "f".repeat(57);
  for (const [padding, exhaustedAt] of [["y", recursive + "{#1}"], ["yy", "}}"], ["yyy", "x"]]) {
    const source = "\\def\\g{" + padding + "}\\def" + recursive + "#1{" + recursive + "{#1}}" +
      recursive + "{x}";
    deepStrictEqual(result(candidate, source, false), {
      name: "ParseError", message: "Macro work limit exceeded", position: source.indexOf(exhaustedAt),
    });
    yield source;
  }
  for (const calls of [4095, 4096, 4097]) yield "\\def\\a{}" + "\\a".repeat(calls);
  for (const size of [28, 29]) yield "\\def\\f#1{\\f{#1}}\\f{" + "x".repeat(size) + "}";
  for (const columns of [999, 1000, 1001]) {
    yield "\\begin{matrix}" + "x&".repeat(columns - 1) + "x\\end{matrix}";
  }
  for (const rows of [511, 512, 513]) {
    yield "\\begin{array}{*{512}{c}}" + "x\\\\".repeat(rows) + "\\end{array}";
  }
  yield "\\begin{array}{|l|r|c|}\\multicolumn{2}{c}{x}&y\\\\a&b&c\\\\d\\\\e&f\\end{array}";
  yield "\\renewcommand{\\arraystretch}{1.5}\\begin{pmatrix}a&b\\\\[2pt]c&d\\end{pmatrix}";
  for (const end of ["matrix", "matrix*", "mat%comment\r\nrix", "matrix%comment\n", "matrix{", ""]) {
    yield "\\begin{matrix}x\\end {" + end + "}";
  }
  for (const op of ["\\sin", "\\lim", "\\sum", "\\overbrace{x}", "\\underbracket{x}"]) {
    for (const script of ["_i", "^2", "_i^2", "\\limits_i^2", "\\nolimits_i"]) yield op + script;
  }
  yield "\\def\\a:#1;{#1}\\a:{x;y};";
  yield "\\def\\a#1\\stop{#1}\\a{a\\stop b}\\stop";
  yield "\\def\\a#1ab#2;{#2+#1}\\a{ab}ab{c;};";
  yield "\\def\\a#1,#2;{#2+#1}\\a{x,y},z;";
  yield "\\def\\a#1{#1}\\a{\\unknown}";
  yield "\\newcommand{\\pair}[2][n]{#1+#2}\\pair[{a]b}]{x}";
  yield "\\def\\f#1{#1}\\def\\g#1#2{#2+#1}\\g{\\f{y}}{\\f{x}}";
  for (const arg of ["", "x", "{x}", "{}", "\\}", "π", "😀", "\ud800", "\udc00", "%c\r\n x", "\\unknown"]) {
    yield "\\def\\f#1{\\text{#1}}\\f{" + arg + "}";
    yield "\\def\\f#1{#1}\\f{" + arg + "}}";
    yield "\\def\\f#1;{#1}\\f{" + arg + "};";
  }
  for (const base of ["x", "\\sum", "\\sin", "\\mathrm{x_i}", "{a+b}", "π"]) {
    for (const tail of ["", "+1", "_i", "%c\n_i", " ^3", "'", "\\limits", "\\right)", "}", "]"]) {
      yield base + "^2" + tail;
      yield "\\left(" + base + "_i" + tail;
      yield "\\sqrt[" + base + "^2" + tail + "{x}";
    }
  }
  yield "\\def\\f{x}{\\def\\f{y}\\f}\\f";
  yield "\\def\\def{x}";
  yield "\\def\\f#1{\\left(#1\\right)}\\f{{x_i}}";
  for (const value of [".", ".0", "..2", "1.2.3", "12.", "x_i", "π", "∑", "😀", "\\text{A & β}"]) {
    yield "a+" + value + "% gap\r\n^2";
    yield "\\mathrm{" + value + "}";
    yield "\\frac " + value + "12";
    yield "\\sqrt[" + value + "]{x}";
    yield "\\begin{matrix}" + value + "&.5\\\\.1&2\\end{matrix}";
  }
  for (const opening of [".", "(", "\\rangle", "\\{", "∥", "\\lVert", "\\unknown", "😀"]) {
    for (const closing of [".", "]", "\\lfloor", "\\}", "\\Vert", "⟩", "\\right", ""]) {
      yield "\\left" + opening + " {x+\\left.π\\right|}\\right" + closing;
    }
  }
  for (const arg of ["x", "{y}", "{{a+b}}", "{}", "\\alpha", "\\text{β😀}", "{\\unknown}", "{", "}"]) {
    yield "\\def\\f#1#2{#2+#1+#2}\\f{ab}c+\\f " + arg + "{de}+\\f{}x";
    yield "\\def\\f#1{#1#1}\\def\\g#1#2{\\f{#1}+#2}\\g{" + arg + "}{\\f x}";
    yield "\\newcommand{\\f}[2][n]{#1+#2}\\f[a]{b}+\\f " + arg + "+\\f[cd]e";
    yield "\\def\\f#1,#2;{#2+#1}\\f{x,y},z;+\\f{" + arg + "},q;";
  }
  yield "\\def\\f#1#2#3#4#5#6#7#8#9{#9+#1}\\def\\g#1{#1#1}\\f abcdefghi+\\g{x}+\\f 12345678{yz}";
  for (const name of ["alpha", "sin", "sum", "le", "frac", "dfrac", "binom", "sqrt", "left", "right", "begin",
    "end", "limits", "phantom", "substack", "mathchoice", "mathrm", "text", "operatorname", "overbrace",
    "underline", "over", "xrightarrow", "hat", "overrightarrow", "def", "begingroup", "arraystretch",
    "constructor", "__proto__", ",", "|", "{", "}", "@", "1", "~", " ", "\t", "\r\n", "\r", "\n", "π", "😀", "\ud800"]) {
    const changed = [name.slice(0, -1), name.slice(1), name + "a", name + "Z", name + name,
      name[0].toUpperCase() + name.slice(1), [...name].reverse().join("")];
    for (const command of [name, ...changed]) {
      for (const tail of ["", "x", " {x}{y}", "{x}_i^2", "1", "%c\r\n{x}", "[3]{x}", "(x)"]) {
        yield "\\" + command + tail;
        yield "\\frac\\" + command + tail;
        yield "\\left(a^\\" + command + tail + "\\right)";
      }
    }
  }
  const longList = "a+.1-".repeat(6553) + "x_i";
  yield longList;
  yield longList + "2";

  let state = 0x243f6a88;
  function pick(items) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return items[Math.floor(state * items.length / 2 ** 32)];
  }
  const terms = ["x", "1.25", "π", "∞", "\\sum_{k=1}^n", "x_i^2", "a''", "\\text{A \\& β😀}",
    "\\sqrt{a}", "\\sin^2 x", "\\frac12", "\\text{\ud800}", "\\unknown", "x^^", "}", "{", ""];
  for (let i = 0; i < 2048; i++) {
    const a = pick(terms);
    const b = pick(terms);
    const gap = pick(["", " ", "%c\r\n", "\t"]);
    const environment = pick(["pmatrix", "matrix*", "smallmatrix", "aligned", "cases", "gathered"]);
    yield "\\begin{" + environment + "}" + a + "&" + b + "\\\\" + gap + "c\\end{" + environment + "}";
    yield "\\def\\a#1{#1^2}\\a" + gap + "{" + a + "}+\\a{" + b + "}";
    yield "\\newcommand{\\f}[2][x]{#1+#2}\\f[" + a + "]" + gap + "{" + b + "}";
    yield a + gap + pick(["^", "_", "'", "\\over ", "\\", "\\limits", "+"]) + b;
    yield "\\def\\id#1{#1}\\id{" + a + "}_i" + gap + b;
  }
}

const outputs = createHash("sha256");
const errors = createHash("sha256");
const addedOutputs = createHash("sha256");
let rendered = 0;
let rejected = 0;
let newlyRendered = 0;
for (const source of expressions()) {
  for (const displayMode of [false, true]) {
    const expected = result(baseline, source, displayMode);
    const actual = result(candidate, source, displayMode);
    if ("mathml" in expected) {
      deepStrictEqual(actual, expected, JSON.stringify({
        source: source.slice(0, 160), length: source.length, displayMode,
      }));
      outputs.update(JSON.stringify(actual.mathml) + "\n");
      rendered++;
    } else if ("mathml" in actual) {
      addedOutputs.update(JSON.stringify(actual.mathml) + "\n");
      newlyRendered++;
    } else {
      errors.update(JSON.stringify(actual) + "\n");
      rejected++;
    }
  }
}
console.log({
  rendered, rejected, newlyRendered,
  mathml: outputs.digest("hex"), errors: errors.digest("hex"),
  newMathml: addedOutputs.digest("hex"),
});

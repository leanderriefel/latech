import { deepStrictEqual, ok, throws } from "node:assert/strict";
import { createHash } from "node:crypto";
import { pathToFileURL } from "node:url";
import * as candidate from "../dist/index.js";
import { controller } from "./controller.mjs";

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

const recursive = "\\" + "f".repeat(57);
for (const [padding, exhaustedAt] of [["y", recursive + "{#1}"], ["yy", "}}"], ["yyy", "x"]]) {
  const source = "\\def\\g{" + padding + "}\\def" + recursive + "#1{" + recursive + "{#1}}" +
    recursive + "{x}";
  deepStrictEqual(result(candidate, source, false), {
    name: "ParseError", message: "Macro work limit exceeded", position: source.indexOf(exhaustedAt),
  });
}

const {expressions} = await controller();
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

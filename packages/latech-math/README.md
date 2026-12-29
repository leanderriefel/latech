# Latech math for TypeScript

Math rendering, article-to-PDF compilation and editor analysis share the Blood compiler core through WebAssembly. The package has no third-party runtime dependencies. KaTeX and LaTeX compatibility is partial. Unsupported compiler commands produce explicit errors.

## Installation and packaging

`@latech/math` is an ES module. Use a local build or packed tarball until the [package release steps](https://github.com/leanderriefel/latech/blob/main/docs/PACKAGES.md#release-blockers-and-operator-steps) are complete. The runtime files are `dist/index.js`, `dist/index.d.ts`, `dist/wasm.js`, `dist/adapter.wasm`, `latech_wasm.wasm` and `latech_math.wasm`.

Build and serve the local demo with Blood from the repository root.

```sh
blood run latech.scripts.web.main -- build workbench
blood run latech.scripts.web.main -- serve
```

Open [the math demo](http://127.0.0.1:4173/latech-math/demo/). The server reports its PID. Stop it with Ctrl+C when finished. Git ignores the generated JavaScript, declarations and WebAssembly. After building, run `npm test` in this package for the Node parity checks.

Run `blood run latech.scripts.packages.main -- --only math` from the repository root to pack the math package, inspect its tarball and verify fresh Node imports without network access. To check both packages, build with `build all` and omit `--only math`.

```typescript
import { createLatechMath } from "@latech/math";

const math = await createLatechMath();
math.render(String.raw`\frac{a^2+b^2}{c}`, document.querySelector("#equation")!, {
  displayMode: true,
});
const html = math.renderToString(String.raw`\squareof{x}`, {
  macros: { "\\squareof": "#1^2" },
});
const { svg, mathml, width, height, depth, sourceMap } = math.renderMath("x_1^2");
math.dispose();
```

`renderToString` and `render` default to an SVG visual equation with visually hidden accessible MathML. Options include `displayMode`, `throwOnError` (default `true`), string `macros`, and `output` (`svgAndMathml`, `svg`, or `mathml`). The `htmlAndMathml` and `html` output aliases use the SVG renderer. `throwOnError: false` returns escaped source markup when compilation fails. Malformed API options and resource limits still throw. Unknown options are rejected rather than silently ignored. The Blood renderer embeds glyph paths in the SVG. Displaying it needs no extra stylesheet or font request. Used glyphs are cached as paths once per expression. Each engine keeps recent `renderToString` results for short expressions, with the same font and options, in two generations of up to two million UTF-16 units each. `dispose()` clears them. This is not a claim of renderer performance parity with KaTeX.

The API is synchronous after its asynchronous initialization. `renderMath` dimensions describe the logical TeX box in ems; `height + depth` is its total height. The SVG's physical size also protects italic overhang and rule edges with a small ink margin, while preserving native glyph scale. For the module-level API, use `await init()` first, then call the same rendering, compilation, analysis, source-format, and font functions (`render`, `renderToString`, `renderMath`, `compilePdf`, `analyze`, `makeSourceFormat`, `loadSourceFormat`, `compileSourcePdf`, `compileSourceDvi`, `rasterizeGlyph`, `rasterizeMath`, or `loadFont`). For independent workers or documents, use separate `createLatechMath()` instances. Pass a `URL`, HTTP URL string, `Response`, `Uint8Array`, `ArrayBuffer`, or precompiled `WebAssembly.Module` to load another WASM location. Node automatically reads `file:` URLs using its standard library. Windows paths should be passed as file URLs or file bytes.

```typescript
import { writeFile } from "node:fs/promises";
import { createLatechMath, ParseError } from "@latech/math";

const engine = await createLatechMath();
try {
  const document = engine.compilePdf(
    String.raw`\documentclass{article}\begin{document}\input{chapter}\end{document}`,
    { path: "main.tex", files: { "chapter.tex": "Hello from a virtual project." }, includeLayout: true },
  );
  await writeFile("article.pdf", document.pdf);
  console.log(document.pageCount, document.sourceMap, document.pages);
  console.log(engine.analyze(String.raw`\section{Title}\label{intro}\label{intro}\ref{other}`, {
    lint: { L0010: "error", L0011: "off" },
  }));
} catch (error) {
  if (error instanceof ParseError) console.error(error.message, error.path, error.range, error.notes);
  else throw error;
} finally {
  engine.dispose();
}
```

For a page that only displays formulas, use `createLatechRenderer()` to load
`latech_math.wasm`. The renderer supports SVG, MathML, rasterization, source
maps and supplied fonts. Choose `createLatechMath()` for document compilation
or to combine rendering with source analysis. Bundlers can resolve
`@latech/math/math-wasm` and pass the URL, bytes or compiled module directly.

```typescript
import { createLatechRenderer } from "@latech/math";

const renderer = await createLatechRenderer();
try {
  const expression = String.raw`\frac{a}{\sqrt{b}}`;
  renderer.render(expression, document.querySelector("#equation")!);
} finally {
  renderer.dispose();
}
```

An editor that needs diagnostics before anything else can load source analysis
alone. `createLatechAnalyzer` reuses the compiled `dist/adapter.wasm` module
and exposes the same `analyze` method.

```typescript
import { createLatechAnalyzer } from "@latech/math";

const analyzer = await createLatechAnalyzer();
const { diagnostics } = analyzer.analyze(source, { includeNodes: false, includeSymbols: false });
analyzer.dispose();
```

Bundlers can find the module as `@latech/math/analysis-wasm`. Pass its URL,
bytes or compiled module to load it from another place.

For diagnostics alone, set both `includeNodes` and `includeSymbols` to `false`.
This leaves both arrays empty and keeps the same lint checks, including references
to missing labels. Both options default to `true`.

To list [literal Beamer titles](https://github.com/leanderriefel/latech/blob/main/docs/EDITOR.md#beamer-frame-titles),
filter `analyze(source).symbols` for `kind === "Section"` and `level === 8`.
Each title's range selects its text inside the frame. With
`includeNodes: false`, its `scopeKind` is `"Environment"`.

The optional `lint` object applies to one `analyze` call. The example reports
duplicate labels as errors and hides unresolved references. Each
[raw-source rule](https://github.com/leanderriefel/latech/blob/main/docs/EDITOR.md#configure-raw-source-warnings) accepts
`off`, `warning` (default), or `error`. Syntax errors stay visible.

PDF bytes are returned as an independent `Uint8Array` copy. With `includeLayout`, positioned runs include `xScale` and `yScale` so clients can reproduce stretched glyph geometry. A run's optional `glyphId` selects a physical glyph in the supplied font, while its range identifies the original text. Positioned runs and rules with explicit paint include a three-byte RGB color. When a line's `positioned` flag is true, its explicit runs/rules are authoritative even when its run array is empty; invisible phantom content must not fall back to drawing the plain text. Virtual main-file paths and dependency paths normalize separators and `.`/`..` segments to a common identity; paths escaping the project root fail. Source-format jobs and format capture validate the main path, capture output path, virtual file keys (including canonical duplicates), search roots, managed output grants, and PDF resource-map targets in the TypeScript bridge before uploading job bytes, using the native `ParseError` code `files` and messages. Managed outputs that name the format, main input, or a binary input fail before upload as protected inputs. Virtual files are explicitly supplied; the WASM module cannot read files, make network requests, execute shell commands, or load installed TeX packages. `analyze` returns the recoverable raw-source syntax tree, symbols, lint diagnostics, and the native `mathCommands` registry under ordinary LaTeX category assumptions. Its `mathCommands` array exposes the native command registry without leading backslashes for completion tooling; glyph coverage still depends on the bundled font. It does not replace TeX's category-aware execution tokenizer or promise semantic compiler diagnostics; `compilePdf` runs that compiler separately.

All spans use half-open UTF-8 byte offsets. Editor ranges use zero-based UTF-16 positions. Project source maps include file paths, global byte ranges, and `includedFrom` origins; origins also provide a file-local span. The renderer prepends the `macros` option to the expression as native `\def` declarations. SVG `data-source-*` attributes and expansion traces refer to that effective source. `sourceMap.inputOffset` is the preamble's UTF-8 byte length, and `macroDefinitions` describes its ranges. Subtract `inputOffset` for spans within the supplied expression. `ParseError.inputSpan` performs that conversion for a math error. Macro definitions are local to each request and do not mutate the options object.

The native ABI accepts up to 1 MiB of request JSON and returns up to 32 MiB of JSON. Binary results have a separate 32 MiB limit, except for `makeSourceFormat`, which can return up to 96 MiB of format bytes. The core applies its own parsing/expansion limits. A trapped native instance is retired and must be recreated. `dispose()` releases retained request/result buffers and supplied fonts, and makes further calls fail explicitly. One validated immutable bundled font is shared by requests for the lifetime of each WASM instance.

`compilePdf` executes the same independent source bootstrap, native article class,
and supplied `.cls`/`.sty` files as the CLI. Custom class inheritance, package options,
version metadata, nested loads, and document/resource hooks are available in virtual
projects. Include class/package text in `files`; no installed packages are read.
Supply binary font inputs through `binaryFiles`, whose values are `Uint8Array`
objects. TeX font filenames resolve relative to the requesting source file;
extensionless names request `.tfm`. Loaded inputs appear in
`sourceMap.binarySources` with their byte lengths and requesting command origins.
Text and binary files share a 1,024-file limit. When the WASM module exports
`latech_compile_pdf_source_abi_version() === 1`, nonempty `binaryFiles` use the
64 MiB source upload buffer instead of JSON number arrays;
`engine.supportsCompilePdfSourceUpload` reports that capability. Older WASM
modules keep the JSON fallback with its 1 MiB binary input limit. TFM data
supplies font metrics and ligature/kern programs; it does not supply glyph
outlines or enable painting a font whose visual face is unavailable.
`sourceMap.sources[].role` is `executed`, `stream`, or `generated`. Generated
sources execute closed staged output and retain distinct immutable snapshots
when the same destination is rewritten. Stream snapshots are read data.
Immediate TeX text output is returned through
`sourceMap.generatedFiles` as `{path, text, origin}`; the WASM engine writes no
files. Deferred stream output still requires the unfinished shipout path.
Scoped EOF hooks, case tables, expanded token lists, string comparison, and
file-size queries use the same Blood execution code as the CLI. Size queries count
raw UTF-8/binary bytes, include already captured source snapshots, and track file
metadata dependencies. This remains the native article profile; it does not expose
a completed upstream LaTeX format or unrestricted TeX output routines.
Native CLI compilation/expansion and explicit LSP compilation persist staged
text only after successful execution and PDF serialization where applicable;
background editor diagnostics remain read-only. Destinations are checked for
input and primary PDF collisions before replacement. Each file replacement is
atomic, but a later filesystem error can leave earlier replacements in place.
`compilePdf` captures one local JavaScript `Date` for TeX's `year`, `month`, `day`,
and `time` parameters and for the seconds and UTC offset in `\pdfcreationdate`.
For a reproducible timestamp, pass
`clock: {year: 2026, month: 12, day: 12, time: 1046, second: 36, utcOffsetMinutes: 0}`.
`time` counts minutes after midnight. The offset counts minutes east of UTC.
Omit both `second` and `utcOffsetMinutes` for minute precision with no zone.
Invalid dates, times and incomplete offset pairs fail explicitly.
The native CLI/LSP clock starts in UTC. Direct WASM ABI requests without `clock`
use 1970-01-01 at minute zero because the module has no clock imports. TeX source
can still assign these scoped integer parameters during execution.
`sourceMap.warnings` contains nonfatal compiler messages with physical paths,
file-local UTF-16 ranges, and expansion/include notes, including on a `ParseError`
from a later fatal operation. `sourceMap.recoveredErrors` lists recovered TeX
errors from an opted-in interaction-mode source job or format capture with the
same location shape. See [kernel coverage](https://github.com/leanderriefel/latech/blob/main/docs/KERNEL.md) for the
explicit upstream-compatibility boundary.

For direct ABI consumers, call `latech_input_begin(length)` (1 = allocated), copy exactly that many bytes into `memory` at `latech_input_ptr()`, call `latech_execute()`, then read UTF-8 JSON at `latech_output_ptr()/latech_output_len()`. Successful responses are `{ok:true,result:...}`; errors are `{ok:false,error:...}`. PDF/RGBA bytes occupy `latech_binary_ptr()/latech_binary_len()`. Copy results before the next request, font mutation, or `latech_reset`, which invalidate pointers. Do not retain a linear-memory view across a call that can grow memory. Each call to `latech_execute()` consumes the request. Call `latech_input_begin` again before writing the next one.

For repeated `renderMath` and `rasterizeMath` requests, the TypeScript bridge
uses the optional `latech_execute_math_v1(knownNames)` export. Pass zero on the
first call. The return value is the number of initial `sourceMap.names` entries
you can reuse within this instance. If the returned count equals the nonzero
count you passed, prepend those saved names to the returned array. Otherwise
the response contains the full array on success. Check the JSON envelope for
errors. The 32 MiB JSON limit applies to the complete result before the bridge
omits any names. The original `latech_execute()` always returns full responses.

`latech_execute_math_v2(knownNames)` does the same and moves `svg` and `mathml`
texts of up to 1 MiB to the end of the binary buffer, SVG first. Each moved text
leaves its UTF-8 byte length as a number in the JSON. The JSON limit still
counts the strings.

`latech_render_math_text(font, flags, macroBytes)` needs no JSON request. Write
an optional JSON object of macros followed by the TeX source to the input buffer
and pass the length of the macros. `font` is a loaded handle or zero. Add 1 for
display mode, 2 for SVG and 4 for MathML in `flags`. A return value of 1 leaves
the SVG in the output buffer and the MathML in the binary buffer. A value of 0
leaves error JSON in the output buffer. Repeat the request through
`latech_execute()` when it returns 2. The bridge uses this export for
`renderToString` and `render`, and falls back to the JSON interfaces with older
modules.

The bundled Libertinus font is licensed under the SIL Open Font License; see `FONT-LICENSE.txt` in this package, copied from [assets/fonts/OFL.txt](https://github.com/leanderriefel/latech/blob/main/assets/fonts/OFL.txt) in the repository. Keep that license when redistributing the generated WASM or SVGs containing its glyph outlines.

## Cross-browser qualification

The same package and WASM binary ran on Windows in Node 24.19.0 and in
pages and workers in Chromium 145.0.7632.6, Firefox 146.0.1 and WebKit 26.0.
All seven runs returned identical serialized results, including the bytes
of PDFs, DVI files, raster images and a captured format.

The projects exercised an article, a two-page virtual project, inline and
retained formats, and automatic BibTeX passes. The comparison also covered
a supplied font, MathML and SVG, Unicode diagnostic positions and nine
error cases. The page checks included inserting math into the DOM and
escaping the fallback text.

For the Firefox worker, the offline runner bundled the module with its
caller and passed WASM bytes directly. The Firefox page used the default
module and WASM URLs. These checks cover desktop engines on Windows.
Safari, mobile devices and the built-in PDF viewers remain untested here.

## Commands in expressions

Both `createLatechMath()` and `createLatechRenderer()` accept command declarations
inside a formula. This example renders x² + y³. The first argument defaults to
`2`, and `[3]` overrides it for the second call.

```typescript
import { createLatechRenderer } from "@latech/math";

const engine = await createLatechRenderer();
try {
	const source = String.raw`\newcommand{\pow}[2][2]{#2^{#1}}\pow{x}+\pow[3]{y}`;
	const { svg, mathml, sourceMap } = engine.renderMath(source);
	console.log(svg, mathml, sourceMap.expansions);
} finally {
	engine.dispose();
}
```

`\newcommand` requires a new name. `\renewcommand` replaces an existing command.
`\providecommand` defines a command only if the name is available. These rules
also apply to built-in math commands and names supplied through `macros`.
Definitions last until the enclosing group or the render request ends.
The renderer accepts up to nine arguments. The first can be optional.
It runs these declarations without loading a document class or packages.

A name assigned to `\relax` counts as undefined. You can define it with
`\newcommand` or `\providecommand`. LaTeX reserves `\relax` itself and new
names beginning with `end`. When `\providecommand` keeps an existing definition,
it still checks the argument numbers in the unused replacement text.

## Primes and exponents

An exponent immediately after one or more primes shares their
superscript. For example, `x'^2` renders like `x^{\prime 2}`, and
`x_i'^{n+1}` keeps the subscript below both the prime and exponent.
This works in inline and display math, including inside fractions
and square roots.

Write the caret directly after the last prime. A second exponent
such as `x'^2^3` still raises a parse error.

## Labels above and below relations

Use `X_n\overset{d}{\to}X` or `a\underset{!}{=}b` to label a relation.
With a single relation as the base, braces keep the same spacing as
the unbraced form. For example, `a\overset{!}{=}b` renders like
`a\overset{!}=b`. A subscript or superscript on the relation can
stay inside its braces. An explicit `\scriptstyle` or
`\scriptscriptstyle` on the base can suppress those spaces.

An extra group such as `a\overset{!}{{=}}b` makes the base an ordinary
atom. A multi-atom base such as `{x=y}` also keeps ordinary outer spacing.
Use `\mathrel` around the expression to request relation spacing explicitly.

## Matrices and aligned equations

Pass a bare expression to `renderMath`. For a compact matrix with parentheses,
`psmallmatrix*` uses one alignment option for all columns. Here `[r]`
aligns the numbers on the right, and `alignedat` keeps the equals signs in
one column.

```typescript
import { createLatechMath } from "@latech/math";

const engine = await createLatechMath();
try {
	const source = String.raw`\begin{alignedat}{1}
A &= \begin{psmallmatrix*}[r]1&2\\100&30\end{psmallmatrix*} \\
B &= A^2
\end{alignedat}`;
	const { svg, mathml } = engine.renderMath(source, { displayMode: true });
	console.log(svg, mathml);
} finally {
	engine.dispose();
}
```

The [math reference](https://github.com/leanderriefel/latech/blob/main/docs/MATH.md#matrices-and-aligned-equations)
lists matrix delimiters, right-braced cases, display-style arrays, and
column limits. A row with too many cells raises a `ParseError`.

## Labeled arrows and accents

Pass `A \xrightarrow[b]{f} B` to `renderMath` as a raw string for an arrow
with an upper label and an optional lower label. The renderer measures
both labels before stretching the shaft. The 19 commands include left and
right arrows, double arrows, hooks, harpoons, two-headed arrows, mapsto,
`\xlongequal` and `\xtofrom`.

Horizontal accents include `\widecheck`, `\mathring`, `\utilde`,
`\overgroup`, `\undergroup`, `\overbracket`, `\underbracket`,
`\Overrightarrow`, `\overleftharpoon` and `\overrightharpoon`.
For `\overlinesegment` and `\underlinesegment`, SVG and raster output draw
the end caps. MathML uses `⊢⊣` for the segment and depends on the viewer's
font and layout.

## Create and save a TeX format

`engine.makeSourceFormat(request)` runs TeX initialization through `\dump` in
WASM. It returns a [Latech snapshot](https://github.com/leanderriefel/latech/blob/main/docs/NATIVE-FORMAT.md) in memory.
Pass the result directly to `engine.loadSourceFormat` or save its `bytes` for a
later session. The engine never writes to the host filesystem.

This Node example saves `init.ltf` and uses its macro to draw a rule on one page.
The [browser example](https://github.com/leanderriefel/latech/blob/main/docs/WEB.md#create-a-format-in-the-browser) downloads a snapshot.

```typescript
import { writeFile } from "node:fs/promises";
import { createLatechMath } from "@latech/math";

const engine = await createLatechMath();
try {
	if (!engine.supportsSourceFormatCapture) throw new Error("Rebuild the WASM module");
	const snapshot = engine.makeSourceFormat({
		source: String.raw`\catcode123=1 \catcode125=2
\def\bar{\hrule width 20pt height 2pt depth 0pt}
\dump`,
	});
	await writeFile(snapshot.path, snapshot.bytes);
	const format = engine.loadSourceFormat(snapshot);
	try {
		const page = format.compileSourcePdf({ source: String.raw`\shipout\vbox{\bar}\end` });
		await writeFile("rule.pdf", page.pdf);
	} finally {
		format.dispose();
	}
} finally {
	engine.dispose();
}
```

`SourceFormatRequest` requires `source`. The virtual input `path` defaults to
`init.tex`. The optional `outputPath` defaults to the input path with a `.ltf`
extension. Both paths and every virtual input key normalize and validate before
upload. Supply dependencies through `files`, `binaryFiles`, and `searchRoots`.
Initialization shares the source PDF job's `clock` and `managedOutputs` options.
The upload allows 64 MiB total, up to 1,024 virtual files in addition to
the main input, up to 256 `managedOutputs`, and up to 64 search roots. Set
`maxTokens` to an integer between 1 and 512,000,000. Set `codeLimits` to
`"native"`, `"tex82"`, or `"etex"` to select numeric character and register
bounds like the native driver's `--code-limits` option. The default is
`"native"`, and the saved format retains the choice. Set `interaction` to
`"nonstopmode"` or
`"scrollmode"` to enable the same initialization error recovery as the native
`--interaction=nonstopmode|scrollmode` option on `make-format`. The default
remains strict. A recovered initialization returns the snapshot with a nonzero
`diagnostics` count and the recovered errors in `sourceMap.recoveredErrors`;
the recovered diagnostics are not stored in the snapshot itself, and later
jobs need their own recovery opt-in. Invalid interaction values throw a
`TypeError` before upload. Modules without
`latech_source_capture_interaction_abi_version() === 1` report
`supportsSourceCaptureInteraction === false` and throw a `ParseError` with code
`sourceCaptureInteractionUnavailable` when capture selects an interaction mode.

The default `inputMode` is `"unicode"`. For `"classic-bytes"`, supply the original
`Uint8Array` values for `source` and text files to preserve non-UTF-8 bytes.
JavaScript strings always encode as UTF-8. Setting `pdftexCompat: true` selects
`"classic-bytes"` and conflicts with an explicit `"unicode"` mode.

`CompiledSourceFormat` contains the virtual output `path`, an independent
`Uint8Array` of `bytes`, the effective `inputMode` and `codeLimits`, the
initialization `tokenCount`, the initialization `diagnostics` count, and the
initialization `sourceMap`. Release any
retained format with `format.dispose()` before capturing another one. The
module-level `makeSourceFormat` uses the engine returned by `await init()`. On
older WASM modules, `supportsSourceFormatCapture` is false and capture throws a
`ParseError` with code `sourceFormatCaptureUnavailable`. Modules without
`latech_source_code_limits_abi_version() === 1` report
`supportsSourceCodeLimits` as false and reject an explicit `codeLimits` with a
`ParseError` code `sourceCodeLimitsUnavailable`; omitting it keeps the default
native limits.

## Source-format DVI

`compileSourceDvi(request)` writes classic DVI from the final TeX shipouts.
Use a saved format with the same virtual inputs, pass controls, `codeLimits`
and `inputMode` assertions, and upload limits as
[source-format PDFs](#source-format-pdfs). Set
`\pdfoutput` to zero or leave it unset. A positive value at shipout fails.
If TeX ships no pages, the call succeeds with an empty `dvi` byte array,
`pageCount` set to zero, and an empty `pages` array. The source map still
includes any generated files.

```typescript
const format = engine.makeSourceFormat({ source: String.raw`\catcode123=1 \catcode125=2 \dump` });
const source = String.raw`\shipout\vbox{\hrule width 20pt height 2pt}\end`;
const { dvi, pageCount } = engine.compileSourceDvi({ format, source });
```

For repeated jobs, call `handle.compileSourceDvi({ source })` on the handle
from `engine.loadSourceFormat(format)`. Release it with `handle.dispose()`.
The module-level `compileSourceDvi` uses the engine from `await init()`.
Check `supportsSourceDvi` before using this API. The full Blood module
supports classic DVI. Earlier modules without this capability throw a
`ParseError` with code `sourceDviUnavailable`.

The result includes an independent `dvi` byte array, `pageCount`, `pages`,
`inputMode`, `diagnostics`, and `sourceMap`. Automatic builds also return
`passCount` and, with BibTeX enabled, `bibliography`. Supply TeX font metrics
in `binaryFiles` as needed. DVI preserves special bytes for the driver.
The API rejects PDF options such as `paper`, `backend`, and `fontMap`.
The `interaction` option works for DVI jobs like source-format PDFs.

## Source-format PDFs

`compileSourcePdf(request)` runs a TeX job from a saved Latech format and paints
its actual shipouts. Create the `.ltf` with `makeSourceFormat` or `latech make-format` at the matching
core revision. The format supplies its saved input mode and initialization state.
The caller supplies the job's source, packages, font resources, and optional
dvips headers and vector EPS figures through a virtual project. The format
setup and supported operations are documented in the [source PDF guide](https://github.com/leanderriefel/latech/blob/main/docs/SOURCE-PDF.md).

The following example assumes the caller has loaded a matching LaTeX snapshot,
the article's class and package inputs in `texFiles`, and the TFM, PFB and header
bytes in `resourceFiles`, keyed by their virtual paths.

```typescript
const engine = await createLatechMath();
try {
  if (!engine.supportsSourcePdf) throw new Error("Load a WASM build with source-format PDF support");
  const document = engine.compileSourcePdf({
    path: "main.tex",
    source: String.raw`\documentclass{article}\begin{document}Hello from Latech.\end{document}`,
    format: { path: "formats/latex.ltf", bytes: formatBytes },
    files: texFiles,
    binaryFiles: resourceFiles,
    searchRoots: ["latex/base", "latex/l3backend", "fonts/tfm"],
    fontMap: { cmr10: "fonts/type1/cmr10.pfb" },
    backend: "dvips",
    psHeaders: {
      "tex.pro": "dvips/tex.pro",
      "l3backend-dvips.pro": "dvips/l3backend-dvips.pro",
    },
    managedOutputs: ["main.aux"],
  });
  console.log(document.pdf, document.pageCount, document.sourceMap.generatedFiles);
} finally {
  engine.dispose();
}
```

`source` and `files` accept JavaScript strings or `Uint8Array` views.
Unicode formats require UTF-8. Classic-byte formats read each input byte
directly, including non-UTF-8 bytes in the main file and included sources.
`format.bytes` and `binaryFiles` values are `Uint8Array` views. TeX searches
relative to the requesting file and then through up to 64 ordered `searchRoots`.
The targets in `fontMap`, `encodings`, `unicodeMap`, `psHeaders`, and `eps`
name exact resources relative to the virtual project root. Invalid or
root-escaping targets, file keys, search roots, and managed outputs fail with
`ParseError` code `files` before the job upload starts, matching the native
driver's normalization messages and duplicate/protected-input checks. Each
binding map accepts at most 256 entries and rejects an empty binding name before
upload: the bridge uses `ParseError` code `inputLimit` above 256 entries and code
`options` for an empty name, while direct ABI requests use code `options` for
both. `managedOutputs` accepts at most 256 virtual paths, matching the native
CLI's `--managed-output` cap: the bridge rejects larger arrays with `ParseError`
code `inputLimit` and message `managedOutputs exceeds the 256 item limit`, while
direct ABI requests use code `options` and message `managedOutputs must be an
array of at most 256 paths`. For Type 1 fonts, supply a PFB binding and an
encoding file where the slots require one.

Set `dvipsMaps` to an ordered array of up to 16 explicit dvips map paths to
match the native repeatable `--dvips-map` option. Each entry names an exact
virtual map file relative to the project root, supplied in `files` (UTF-8) or
`binaryFiles` (raw bytes). Entries normalize and validate before upload; more
than 16 entries fail with `ParseError` code `inputLimit`. Explicit `fontMap`
bindings take precedence, then matching records from `dvipsMaps`, then the
indexed aggregate map. Selected records use the same bounded PFB and literal
encoding grammar as the native driver; missing or malformed selected map files
or downloads fail with `ParseError` code `font`. `dvipsMaps` applies only to
`compileSourcePdf` (both backends), and is rejected on DVI jobs and format
capture. Older modules report `supportsSourceDvipsMaps === false` and throw
`ParseError` code `sourceDvipsMapsUnavailable` when it is supplied.

The native PDF backend also accepts [PK bitmap fonts](https://github.com/leanderriefel/latech/blob/main/docs/SOURCE-PDF.md#pk-bitmap-fonts).
For example, include `lhr10.tfm` and `lhr10.600pk` in `binaryFiles`.
If there is no program binding, the driver looks for `lhr10.600pk` at 600 dpi
and then `lhr10.pk`. To specify a different path, use
`fontMap: { lhr10: "bitmap/test.600pk" }`. A missing explicit binding
or malformed bitmap fails the build.

For [virtual fonts](https://github.com/leanderriefel/latech/blob/main/docs/SOURCE-PDF.md#tex-virtual-fonts), supply the
outer TFM, VF and local TFM bytes in `binaryFiles`. For example, `ptmr8t`
uses `ptmr8t.tfm`, `ptmr8t.vf` and `ptmr8r.tfm`. The driver searches the
main file's directory and then `searchRoots` for the VF and local metrics.
Bind `ptmr8r` to its PFB and `8r.enc` using exact virtual paths. Use
`unicodeMap` to bind a font to a UTF-8 glyph list, such as
`{ cmex10: "fonts/cmex-symbols.txt" }`. Its bytes use the same format as the
[CLI `--unicode-map` option](https://github.com/leanderriefel/latech/blob/main/docs/SOURCE-PDF.md#font-bindings-and-text).
The caller supplies every input and decides which outputs to persist.
`sourceMap.generatedFiles` contains only the TeX text outputs.

Both inline and retained source formats run one TeX pass by default. Set
`rerun: true` to repeat passes until the generated files stabilize. Setting
`maxPasses` also enables reruns. The limit defaults to 6 and accepts integers
from 2 to 16. Automatic builds return the number of TeX passes in `passCount`.
A clean project can reuse files created during the request, such as
`main.aux` and `main.out`, without listing them in `managedOutputs`.
Source jobs inherit the format's numeric code limits. Pass `codeLimits` equal
to the saved value to assert it explicitly, or omit it. A different value
fails before TeX execution with a `ParseError` code `options`, matching the
native driver's saved-limit check.
Source PDF and DVI jobs also inherit the format's saved input mode. Pass
`inputMode` as `"unicode"` or `"classic-bytes"` to assert it explicitly, or
omit it. A different value fails before TeX execution with a `ParseError` code
`options` and message `inputMode conflicts with the native format's saved input
mode`. Modules exporting `latech_source_input_mode_abi_version() === 1` report
`supportsSourceInputMode === true`; older modules reject the option with a
`ParseError` code `sourceInputModeUnavailable`. Invalid values throw a
`TypeError` before upload in every module.

Set `bibtex: true` to run BibTeX and enable automatic passes. Supply the
`.bib` database and `.bst` style in `files` or `binaryFiles`. Include their
directories in `searchRoots` if needed. The result adds `bibliography` with
`bbl` and `blg` files, each a `{path, text}` object, plus `warnings` and
`messages` arrays of strings. Both outputs must be valid UTF-8. To replace a
prior text artifact supplied in `files`, list its exact virtual path in
`managedOutputs`. This includes existing `.bbl` and `.blg` files. Binary inputs
remain protected.

Set `biber: true` instead of `bibtex: true` to run the native BibLaTeX/Biber
backend on the generated `.bcf` and enable automatic passes. Supply `.bib`
databases in `files` or `binaryFiles` relative to the `.bcf` directory, or
include their directories in `searchRoots`. The result returns the same
`bibliography` object with generated `bbl` and `blg` entries, warnings and
messages. `bibtex` and `biber` are mutually exclusive and fail with a
`ParseError` code `options` before upload if combined. Biber processing errors
use code `biber`; unmanaged `.bbl` or `.blg` inputs remain protected unless
listed in `managedOutputs`. Modules with
`latech_source_biber_abi_version() === 1` report `supportsSourceBiber` as true;
older modules reject the option with a `ParseError` code
`sourceBiberUnavailable`. The bounded BibLaTeX/Biber feature set follows the
[native source PDF guide](https://github.com/leanderriefel/latech/blob/main/docs/SOURCE-PDF.md#resolve-references-and-bibliographies).

In the dvips backend, `eps` grants exact `PSfile` names, such as
`{ "figure.eps": "figure.eps" }`. Put an EPS used by stock `graphicx` in
`files` as a `Uint8Array`. TeX reads its bounding box as text, and the renderer
paints the same original bytes. Supply `special.pro` in `psHeaders`. Direct
`PSfile` specials can also use an EPS in `binaryFiles`.

Set `interaction` to `"nonstopmode"` or `"scrollmode"` to enable the same
headless TeX error recovery as the native `--interaction=nonstopmode|scrollmode`
driver option for `compileSourcePdf` and `compileSourceDvi`. The default remains
strict and throws a `ParseError` on the first fatal TeX error. A recovered
single-pass job returns its pages and binary output plus a nonzero `diagnostics`
count and the recovered diagnostics in `sourceMap.recoveredErrors`. The native
CLI writes the recovered output and exits nonzero. Automatic builds (`rerun`,
`bibtex`, or `biber`) still require an error-free stable pass and throw a
`ParseError` with code `compile` when a pass reports TeX errors. Invalid
interaction values throw a `TypeError` before upload. Modules without
`latech_source_interaction_abi_version() === 1` report
`supportsSourceInteraction === false` and throw a `ParseError` with code
`sourceInteractionUnavailable`. The same option works for format capture; see
[Create and save a TeX format](#create-and-save-a-tex-format).

Source PDF and DVI jobs share the 1 MiB JSON control and 32 MiB result limits with
the other APIs. Inline jobs and retained formats up to 64 MiB share a 64 MiB
budget for the format, source and resources. `compilePdf` binary uploads use
the same 64 MiB job budget on modules with the compile-PDF source upload ABI.
The project can supply up to 1,024 virtual files in addition to the main input and format.

Call `loadSourceFormat({ path, bytes })` to reuse a decoded format. It also
accepts a `CompiledSourceFormat` directly. The handle reports the canonical
virtual format path: separators normalize to forward slashes and `.`/`..`
segments resolve before uploading the format, matching the path used by later
source maps. Invalid or root-escaping format paths fail with a `ParseError`
before any snapshot bytes are uploaded. With the large-format ABI it also
accepts snapshots over 64 MiB and up to 96 MiB under a 128 MiB decoded
allocation budget. Jobs using a large retained handle have a separate 64 MiB
budget for source and resources. Release the handle before loading another
format or compiling an inline format. Run large workloads in a dedicated worker
and terminate it when finished to release its WASM memory. The module-level
`loadSourceFormat` uses the engine from `await init()`.

A retained format also keeps the engine state at a few places in the last
document: after the preamble, before recent edits and between larger parts. The
next job continues at the last place before the first change, so typing near the
end of a long document takes a small part of a full build. A job only continues
if it starts with the same source bytes and all files that TeX read or looked
for before that place give the same answers. Its result is the same as that of
a full job. Jobs with an `interaction` mode always start from the format. The
saved states and up to 16 MiB of compressed streams are released with the handle.

The clock can advance between edits. When a saved state depends on a changed
clock value, the engine tries an earlier point or restarts from the format.
For an unused LaTeX startup timestamp, it checks that the two format startups
agree after updating the clock constants. A resumed build still uses the new
job time for the document and its PDF metadata.

The token budget defaults to 2,000,000 per TeX pass. For larger projects,
set `maxTokens` up to 160,000,000 to match the native `latech build` budget.
This does not change the memory limits. `clock` defaults to one local Date
snapshot. Optional `paper` fields use TeX scaled points. Each supplied paper
dimension overrides that axis. Native shipouts use their active `\pdfpagewidth` and `\pdfpageheight`
parameters. Positive `\pdfoutput` derives unset paper dimensions from the
shipout and offsets. A native job with no source paper settings or explicit
output mode uses A4.

The result includes an independent PDF byte array, the first MediaBox's width
and height in PDF points, the saved `inputMode`, a diagnostic count, and `pages`
with shipped box dimensions and origins. The compact `sourceMap` retains file locations from
the saved format and current virtual project, warnings and generated files.
Its `names` and `expansions` arrays are empty.
Native failures throw `ParseError` with available path, span, editor range and
notes. Older WASM modules report `supportsSourcePdf === false`. Calling the
method on them throws a `ParseError` with code `sourcePdfUnavailable`. The
module-level `compileSourcePdf` uses the engine loaded with `await init()`.

## Stock classes and packages

The [PGFPlots paper](https://github.com/leanderriefel/latech/blob/main/examples/charging-curve/main.tex) and
[Beamer presentation](https://github.com/leanderriefel/latech/blob/main/examples/charging-slides/main.tex) both ran
with a retained `pdflatex.ltf`, `rerun: true` and `maxTokens: 160000000`.
Both converged in two passes. The one-page paper and five-page slide deck
matched the corresponding native PDFs byte for byte. A Chromium worker
also produced the same slide deck with 299 virtual files, including fonts,
graphics and package sources.

The caller supplies the installed class and package sources, font metrics,
font programs, map entries and graphics in the virtual project. Include
`charging.csv` for the paper. Beamer probes its PDF icons through TeX input
streams. Put the original bytes of the `beamericon*.pdf` files in `files` as
`Uint8Array` entries so TeX can both find the files and use them as images.

WASM shares the native engine's compact representation of macro calls and
definitions. Its expansion trace storage limit remains 36,000,000 bytes.
Decoded formats have a separate allocation budget. The amount charged
depends on the internal representation, so a format close to that budget
can fail to load even when the file itself fits the upload limit.

## Direct WASM source requests

Direct WASM callers can detect `latech_source_abi_version() === 1` and read the
byte limit from `latech_max_source_input_len()`. Start the existing JSON request
with `latech_input_begin(jsonLength)`, then call
`latech_source_input_begin(jobByteLength)`. Both calls return 1 on success.
After both allocations, write JSON at `latech_input_ptr()` and job bytes at
`latech_source_input_ptr()`. Use operation `compileSourcePdf` or, when
`latech_source_dvi_abi_version() === 1`, `compileSourceDvi`. Represent
`format` as `{path, offset, byteLength}` and each binary file as
`{offset, byteLength}` within the job bytes. The main and virtual text inputs
take those ranges or JSON strings. Call `latech_execute()` once, then read the
ordinary JSON envelope and binary result. The upload belongs to that request.
Set the optional JSON `interaction` field to `nonstopmode` or `scrollmode` for
these jobs when `latech_source_interaction_abi_version() === 1`. When
`latech_source_input_mode_abi_version() === 1`, a JSON `inputMode` field
(`unicode` or `classic-bytes`) asserts the format's saved input mode; a
conflicting value returns error code `options` before TeX execution, and
invalid values return `options` with message `inputMode must be unicode or
classic-bytes`.

For capture, check `latech_source_capture_abi_version() === 1` in addition
to the source ABI. Use the same job upload with operation `makeSourceFormat`
and omit `format`. The JSON result contains `path`, `inputMode`, `codeLimits`,
`tokenCount`, `diagnostics`, and `sourceMap`. When
`latech_source_capture_interaction_abi_version() === 1`, capture also accepts
the optional JSON `interaction` field (`nonstopmode` or `scrollmode`). Copy the
snapshot from `latech_binary_ptr()` using `latech_binary_len()` before the next
request.

When `latech_source_code_limits_abi_version() === 1`, `makeSourceFormat`,
`compileSourcePdf`, and `compileSourceDvi` accept a JSON `codeLimits` string
(`native`, `tex82`, or `etex`). Capture selects the saved limits. Source jobs
compare the value with the format's saved limits and reject a mismatch with
error code `options`. Older modules reject the field.

When `latech_source_dvips_maps_abi_version() === 1`, `compileSourcePdf` accepts
a JSON `dvipsMaps` array of up to 16 normalized virtual map paths. The map
files and their PFB or encoding downloads are resolved from the virtual
`files` and `binaryFiles` inputs only. Older modules reject the field with
`sourceDvipsMapsUnavailable` through the TypeScript bridge. Direct ABI requests
also enforce the 256-entry limit and nonempty binding names for `fontMap`,
`encodings`, `unicodeMap`, `psHeaders`, and `eps` with error code `options`, and
cap `managedOutputs` at 256 paths with error code `options`.

For `compilePdf` binary inputs, check
`latech_compile_pdf_source_abi_version() === 1` in addition to the source ABI.
Use the same job upload with operation `compilePdf`, keep `source` as a JSON
string, and describe each `binaryFiles` value as `{offset, byteLength}` within
the upload. The upload size shares `latech_max_source_input_len()`. Older
modules omit this export and accept only JSON byte arrays up to 1 MiB.

For large retained formats, detect
`latech_source_format_upload_abi_version() === 1` and get the format byte limit
from `latech_max_source_format_input_len()`. After `latech_input_begin`, stage
only the format with `latech_source_format_input_begin(length)`. Write the
format at `latech_source_input_ptr()` and execute `loadSourceFormat` with a
descriptor covering the whole upload. The response supplies an ID. Send that
ID as `format` in subsequent `compileSourcePdf` or `compileSourceDvi` jobs and release it with
`latech_source_format_release(id)`.

For source jobs, detect `latech_execute_source_job_v1` and call it instead of
`latech_execute`. A successful response can then hold `messageTables` in its
source map. Each of `warnings`, `recoveredErrors` and `logMessages` is in that
case a flat array with, for each message, a place, a text, the number of notes
and a place and a text for each note. A place selects a row of ten numbers in
`places`: the span, the index of the source plus one or zero without a source,
the local span, a range state (0 absent, 1 unknown, 2 known), and the line and
character of the start and end. A text is an index into `texts`. Without
`messageTables` the response has the full form. The 32 MiB limit applies to the
size of the full form in both cases.

## Native pixels

`rasterizeGlyph(character, options)` returns an unhinted native TrueType/CFF1 glyph
bitmap with `width`, `height`, pen-relative `left`, baseline-relative upward
`top`, `advance`, and independent RGBA bytes. Options are `pixelsPerEm`
(default 32), `color` (four byte channels, default opaque black), and
`subpixelRows` (1–16, default 8). Empty glyphs return a zero-size bitmap and
retain their advance.

`rasterizeMath(source, options)` additionally accepts `displayMode` and `macros`.
It returns whole-expression `width`/`height` pixels, `originX`/`baseline` pixels,
`logicalWidth`/`logicalHeight`/`logicalDepth` in ems, MathML, source maps and RGBA.
Blood transforms the actual contours before antialiasing and paints fraction,
radical and box rules; Canvas only uploads the finished pixels. Rasterization
is unhinted, and synthetic bold/italic and stretched glyphs remain approximations
to complete font selection and OpenType MATH typography. See
[rendering bounds](https://github.com/leanderriefel/latech/blob/main/docs/MATH.md).

```typescript
const pixels = engine.rasterizeMath(String.raw`\frac{a}{b}`, {
  displayMode: true, pixelsPerEm: 48, color: [24, 38, 34, 255],
});
canvas.width = pixels.width; canvas.height = pixels.height;
canvas.getContext("2d")!.putImageData(
  new ImageData(new Uint8ClampedArray(pixels.rgba), pixels.width, pixels.height), 0, 0,
);
```

The same functions are available through the module-level API after `init()`.
Returned byte arrays remain valid across later requests. The local demo's
renderer selector exposes vector and native pixel paths with accessible MathML.

## Supplied fonts

Upload a TrueType (`glyf`, static or variable at its default instance) or
OpenType CFF1 font once, then pass its handle as `font` to `compilePdf`,
`renderMath`, `renderToString`, `render`, `rasterizeGlyph`, or
`rasterizeMath`. Omit `font` to use bundled Libertinus.
Each engine rejects disposed handles and handles from other engines.
`compilePdf` uses one face for document layout and PDF embedding.

```typescript
const response = await fetch("/fonts/my-static-face.otf");
if (!response.ok) throw new Error(`Font HTTP ${response.status}`);
const font = engine.loadFont(new Uint8Array(await response.arrayBuffer()));
try {
  console.log(font.postscriptName, font.outlineFormat, font.glyphCount);
  const vector = engine.renderMath(String.raw`\frac{a^2+b}{c}`, { font });
  const pixels = engine.rasterizeMath(String.raw`\frac{a^2+b}{c}`, { font, pixelsPerEm: 48 });
  const letter = engine.rasterizeGlyph("a", { font, pixelsPerEm: 48 });
  const document = engine.compilePdf(String.raw`\begin{document}$x_1^2$\end{document}`, { font });
} finally {
  font.dispose();
}
```

`loadFont` copies the supplied `Uint8Array` through a binary upload buffer; the
font bytes never become JSON number arrays. Caller bytes may be changed after
loading. An instance retains at most eight supplied fonts and 16 MiB of stored
font bytes plus any pending upload. A failed upload leaves existing handles
usable. `font.dispose()` releases that font's native bytes and is idempotent;
`engine.dispose()` releases all handles. The module-level `loadFont` function
uses the current engine created by `init()`.

The engine validates each uploaded font and keeps its parsed tables with
the immutable bytes. Repeated requests share decoded glyphs and bounded
raster coverage for the same handle. Coverage and embedding-permission checks
match the native `Font` API: unsupported/missing glyphs and malformed
outlines fail explicitly. CFF2, variable-font axis selection, shaping, hint
execution, and OpenType MATH typography remain unsupported.

Direct ABI 1 consumers can detect the optional extension with
`latech_font_abi_version() === 1`. Call `latech_font_begin(length)`, copy the raw
bytes at `latech_font_input_ptr()` (or use `latech_font_input_byte(index, byte)`),
then call `latech_font_commit()`. Both mutation calls return 1 for success or
0 with error JSON in the ordinary output buffer. Successful commit JSON is
`{ok:true,result:{id,byteLength,postscriptName,glyphCount,unitsPerEm,outlineFormat}}`.
Use the positive integer `id` as `font` at the top level of `rasterizeGlyph`, or
inside `options` for `renderMath`/`rasterizeMath`. Call
`latech_font_release(id)` to release it; unknown IDs fail with `fontHandle`.
`latech_max_font_bytes()` reports the 16 MiB aggregate budget; exhausting bytes
or the eight handles fails with `fontLimit`. IDs are not reused after release
or `latech_reset`. Reset frees pending/stored fonts. A new request cancels a
pending font upload, and a new font upload cancels a pending JSON request.
For `compilePdf` with a supplied font, check that
`latech_compile_pdf_font_abi_version() === 1` and send the handle ID in the
top-level `font` field. Older modules can still compile with the bundled font.

# Local web demos

Run these commands from the repository root with Blood `0.0.23` installed.
The native Blood command builds the `wasm32` modules, copies JavaScript
bindings and TypeScript declarations, and serves the demos on loopback.

```sh
blood run latech.scripts.web.main -- build all
blood run latech.scripts.web.main -- serve 4173
```

- Edit a virtual project in Workbench, compile it with the shared Blood/WASM
  engine, and inspect diagnostics and PDF output. Include project dependencies
  in the workspace so the browser worker can read them.
  [Open Workbench](http://127.0.0.1:4173/workbench/).
- Enter an expression such as `\frac{a^2+b^2}{c}` in Fast Math to see its
  MathML rendering. The synchronous Blood renderer supports a subset of TeX
  math. [Open Fast Math](http://127.0.0.1:4173/fast/).
- Open the [Mathematics demo](http://127.0.0.1:4173/latech-math/demo/) for SVG,
  native RGBA, source inspection and article PDF workflows.

Workbench checks a file as soon as you open it. After typing, it waits 260 ms
for another edit before checking. These checks use a separate worker, so you
can review diagnostics while a PDF builds. When a reference is unresolved,
Workbench follows literal `\input` and `\include` paths from the root and
checks labels in the included files. Dynamic paths and ambiguous matches
still need a full build.

On Linux, Chromium 159 and Firefox 159 compiled Reading notes, opened
a new file, rejected a duplicate filename, renamed the file and restored
its text and root selection after reload. Deleting the selected root made
`main.tex` the root again. Both browsers saved and reopened a captured
`kernel.ltf` in IndexedDB and compiled a rule with the retained format.

Earlier project checks in Chrome 158, Firefox 155 and Windows Playwright WebKit 26
covered format initialization, saved bundles and repeat PDF builds.
Firefox and WebKit produced identical downloaded PDFs for eight project
states. The Windows WebKit build reported PDF support but left the embedded
preview blank. Use the PDF download in that environment. Its private session
also rejected saved bundles in IndexedDB. A persistent profile worked.
Safari has not been verified.

`blood run latech.scripts.web.main -- build workbench` builds the existing
`packages/latech-math` and Workbench Blood/WASM artifacts.
`blood run latech.scripts.web.main -- build fast` builds the standalone Fast
Math package.
Package tarball contents, offline verification, and publish blockers are
documented in [package builds and releases](PACKAGES.md).

The preview serves the app files and their generated runtime modules on
`127.0.0.1`. Its default port is 4173. Use
`blood run latech.scripts.web.main -- serve 4174` to choose a different port,
or use `0` to let the OS choose one. The server prints both URLs and its
process ID. Press Ctrl+C when finished.

## Open an existing paper

1. Choose **Projects** and **Open project folder**. Select the folder that
   contains your paper. Workbench saves the current project before switching.
2. Check **Root file**. Workbench looks for a `.tex` or `.ltx` file with
   `\documentclass` or `\begin{document}`. It prefers shallower paths, then
   a file named `main`. A `main.tex` that uses `\input` or `\include` also qualifies.
   Change the root if your folder contains several papers.
3. For figures or BibTeX, choose **Source format** and
   [load a matching bundle](#source-format-workbench-projects). Choose
   **Auto + BibTeX** for a bibliography. Select **Compile PDF**.

The editor checks references against labels in files reachable from the root
through literal `\input{...}` and `\include{...}` commands. It skips ambiguous
paths and can still warn about labels behind conditionals or macros.
Compiling the project runs the actual TeX commands.

The browser copy keeps subfolders, UTF-8 TeX sources, local packages,
`.bib` databases, `.bst` styles, and PNG, JPEG, and PDF figures.
Workbench skips hidden paths and the PDF beside the root with the same base name.
Select a figure in the tree to download it. Source format searches the project
folder when the bundle omits `searchRoots`. If you specify search roots, include
`"."` for references relative to the project folder.

Use **Projects** to return to a saved copy. Selecting the original folder
again creates a separate copy. To remove an inactive copy, choose its trash
icon and confirm. Keep your originals and download edited sources with
**File actions** and **Download active file**. Browser storage has limited
space and can expire. Workbench never writes to the original folder.
If the browser loses its copy of the figures, the saved sources remain
editable. Download your edits before opening another copy of the folder.

To add text files to the current project, use **File actions** and
**Import folder**. This keeps the enclosing folder and the current root.

## Create a format in the browser

Workbench can build a format from local TeX files. To try it, put a copy of
[`init.tex`](../examples/format/init.tex) and this `latech-source.json` in a folder.

```json
{
	"version": 1,
	"name": "Two rule pages",
	"initialization": {
		"source": "init.tex",
		"outputPath": "kernel.ltf"
	}
}
```

1. In **File actions**, import [`pages.tex`](../examples/format/pages.tex) and select it as the root.
2. Select **Source format**, then **Load bundle**. Choose the folder or select both files with **Select flat bundle files**.
3. Wait for the worker to build `kernel.ltf`. Choose **Compile PDF** to preview the two pages.
4. Open **Change bundle**. Choose **Download .ltf** to keep the snapshot or **Save current bundle** to reopen it in this browser.

Choose **Cancel build** or close the picker to stop initialization.
Cancellation and initialization errors leave the current bundle and PDF in place.
Saving a built bundle stores the snapshot, a manifest that names it in `format`,
and the PDF resources. Reopening it skips initialization. Select the original files again to rebuild.

Use either `initialization` or `format` in a version 1 manifest.
`initialization.source` names a file relative to the bundle. Its contents must run
through `\dump`. The virtual input `path` defaults to that filename. The virtual
`outputPath` defaults to `kernel.ltf`. Use relative paths for both. The
TypeScript bridge validates both paths, virtual file keys, search roots, and
managed outputs before uploading job bytes; escaping or invalid paths and
protected managed outputs fail with the native `files` error before a native
request starts.
List initialization dependencies under `initialization.files` and
`initialization.binaryFiles`. Each maps virtual paths to bundle files, preserving
the original bytes. The top-level mappings supply PDF jobs separately.
Each job accepts up to 1,024 dependencies and at most 256 `managedOutputs`
paths, matching the native `--managed-output` limit. Initialization also accepts
`inputMode`, `pdftexCompat`, `searchRoots`, `managedOutputs`, `clock`, `maxTokens`,
and `codeLimits`.
Initialization and saved-format jobs accept `codeLimits` (`native`, `tex82`,
or `etex`) when the module exports `latech_source_code_limits_abi_version() === 1`.
Captured formats retain the choice; a job that passes a different value fails
with the native `options` error before TeX execution.
Saved-format PDF and DVI jobs also accept `inputMode` (`unicode` or
`classic-bytes`) when the module exports
`latech_source_input_mode_abi_version() === 1`. A job that passes a different
value from the format's saved mode fails with the native `options` error before
TeX execution. The Workbench manifest does not expose that assertion field.

### Select PDF or DVI output

`engine.compileSourceDvi({ format, source })` writes classic DVI. A retained
format offers the same method with just `{ source }`. Check
`engine.supportsSourceDvi` when loading a module from an earlier release.
PDF and DVI jobs share the virtual files, bibliography passes, diagnostics
and page metrics. Only PDF accepts paper dimensions, font bindings and
driver settings. A positive `\pdfoutput` at shipout rules out DVI. Zero or a
negative value requires the dvips backend for PDF.

For PDF jobs, use `engine.supportsSourceDvipsMaps` to check whether the
module accepts explicit map files. Paths in `dvipsMaps` and the binding
maps resolve from the project root. `searchRoots` can locate companion
metrics, virtual fonts and bitmap fonts. It cannot grant access to font
programs, map files or PostScript headers outside their named bindings.
The final source map records loaded binary resources. A job that tries to
overwrite one of those dependencies fails before it returns the PDF.

### Create a format from JavaScript

To call the [TypeScript API](../packages/latech-math/README.md#create-and-save-a-tex-format)
directly, run this code in a JavaScript module on the preview origin.

```javascript
import { createLatechMath } from "/latech-math/dist/index.js";

const engine = await createLatechMath();
try {
	if (!engine.supportsSourceFormatCapture) throw new Error("Rebuild the WASM module");
	const snapshot = engine.makeSourceFormat({
		source: String.raw`\catcode123=1 \catcode125=2 \catcode35=6 \dump`,
		outputPath: "kernel.ltf",
	});
	const link = document.createElement("a");
	link.download = snapshot.path;
	link.href = URL.createObjectURL(new Blob([snapshot.bytes]));
	link.click();
	setTimeout(() => URL.revokeObjectURL(link.href), 1000);
} finally {
	engine.dispose();
}
```

This minimal format sets the category codes for braces and macro parameters.
To reuse the snapshot in memory, call `engine.loadSourceFormat(snapshot)`
before disposing the engine. Supply any initialization files as virtual inputs.
For long jobs, run the synchronous capture in a dedicated worker.

### Build a stock LaTeX format

The same call can initialize an unmodified TeX Live `pdflatex.ini`. Supply the
installation's [initialization inputs](NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
as virtual files. Preserve the original bytes of patterns and encodings. Some
hyphenation files contain non-UTF-8 text. Put font metrics in `binaryFiles`.
The browser reads only the inputs you provide.

In Workbench, set `source` to `"pdflatex.ini"`, `pdftexCompat` to `true`, and
`maxTokens` to `512000000` inside `initialization`. Include the initialization
dependencies there. Supply the document class, packages, font programs, and
`fontMap` at the top level. The equivalent JavaScript call follows.

```javascript
// files and binaryFiles are records of virtual paths to Uint8Array views.
const { "pdflatex.ini": source, ...dependencies } = files;
const snapshot = engine.makeSourceFormat({
	path: "pdflatex.ini",
	source,
	files: dependencies,
	binaryFiles,
	pdftexCompat: true,
	maxTokens: 512_000_000,
});
const format = engine.loadSourceFormat(snapshot);
try {
	// Supply the document's class, packages, font programs and fontMap here.
	const result = format.compileSourcePdf(documentJob);
	console.log(result.pageCount);
} finally {
	format.dispose();
}
```

Initialization has a default budget of 64 million tokens. The full TeX Live
2026 example needed about 511 million. Its roughly 81 MB snapshot exceeds the
inline job limit. Use `loadSourceFormat` to retain it separately or save the
bytes and load them in another session. Capture accepts up to 64 MiB of
inputs and returns up to 96 MiB of snapshot data. Ordinary PDF and JSON
responses retain their separate 32 MiB limits.

## Source-format Workbench projects

The Workbench's **Source format** profile takes a local resource bundle with a
saved [native `.ltf`](NATIVE-FORMAT.md) or [initialization files](#create-a-format-in-the-browser).
In that profile the worker
executes the saved kernel and paints its shipouts with the Blood PDF backend.
Its build details identify the format and the chosen renderer.

For [TikZ and PGF](SOURCE-PDF.md#draw-with-tikz-and-pgf), use a fresh
pdfTeX-compatible format and include the package sources, drivers, font
metrics and font programs in the bundle. Browsers cannot search your TeX
Live installation. In a local check, Chrome and Node produced the same
PDF bytes for two labeled nodes joined by an arrow. The labels remained
selectable and the paths remained vector graphics. Ten Node examples
matched pdfLaTeX at 144 dpi, including patterns and transparency groups.

By default, the bundle lasts until you reload or close the page. To keep a
copy, choose **Change bundle** and **Save current bundle**. Workbench copies
the manifest, format, and referenced resources into IndexedDB. Other files in
the folder, generated files, and the PDF stay out of the copy. The editor
saves your project separately.

Anyone using the same browser profile on this site can reopen saved bundles.
Use the same address and port each time. After a reload, choose **Source format**,
open **Load bundle**, select a saved copy, and choose **Reopen**. Workbench
checks the manifest and resources again. Changes to the original files do
not update a saved copy. To remove it, choose **Forget** and confirm. The
current session keeps its loaded bundle.

Keep the originals. Browsers can evict site data or limit storage in private
windows. If storage fills up, forget an older copy or keep using local files.

The [tagged article](SOURCE-PDF.md#tag-a-pdf) produced the same structure
and page pixels in Node, Chromium and the native CLI. The generated
private namespace identifier can vary between runs. This changes PDF
bytes even when the structure and rendered page agree.

The current WASM reader accepts version 5 and 6 snapshots with replay
profile 3. To use the faster checksum,
[migrate the snapshot](NATIVE-FORMAT.md#migrate-a-version-5-snapshot)
and load the updated bundle. Save it again to keep a copy in IndexedDB.

To reuse a replay profile 2 bundle, upgrade its snapshot with `latech upgrade-format`
and replace the `.ltf` file before selecting the bundle in Workbench. See
[the saved-format upgrade instructions](NATIVE-FORMAT.md#reuse-a-profile-2-snapshot).

When the WASM engine supports format handles, the worker decodes the selected
format once and reuses it across compile requests. Each request starts a fresh
TeX job with the current project files and output grants. A retained handle
reports the canonical virtual format path, with forward slashes and `.`/`..`
segments resolved; the TypeScript package rejects invalid or root-escaping
format paths before uploading snapshot bytes. Source-format jobs apply the same
pre-upload validation to the main path, virtual file keys and canonical
duplicates, search roots, managed output grants, and resource-map targets.
When the module exports `latech_compile_pdf_source_abi_version() === 1`,
`compilePdf` also sends nonempty `binaryFiles` through the 64 MiB source upload
buffer instead of the 1 MiB JSON byte arrays; older modules keep the JSON
fallback. Replacing the bundle
releases the previous handle. A format that fails to load produces a diagnostic
and leaves the PDF panel empty for the new bundle.

After loading a bundle, choose **Passes** in the source-format toolbar.
**Single pass** is the default. **Automatic** repeats TeX passes until the
generated files stabilize. **Auto + BibTeX** also runs BibTeX. Supply the
`.bib` database and `.bst` style as project files or bundle resources in
`files` or `binaryFiles`. Include their directories in `searchRoots` if needed.
The generated `.bbl` and `.blg` must be valid UTF-8.

To select a default in `latech-source.json`, use `"rerun": true` for automatic
passes or `"bibtex": true` for automatic passes with BibTeX. Setting
`"maxPasses": 4`, for example, enables reruns and caps the job at four TeX
passes. The limit defaults to six and accepts integers from 2 to 16. The
toolbar overrides the manifest until you reload the bundle.

The Workbench toolbar runs BibTeX passes. The TypeScript/Node source-format
API also accepts `biber: true` in place of `bibtex: true`; it runs the native
BibLaTeX/Biber backend on the generated BCF, stages the `.bbl` and `.blg`, and
returns them in `bibliography`. Supply `.bib` databases in the virtual project;
the two options cannot be combined. Check `supportsSourceBiber` before using
the option with older WASM modules. See the
[package API](../packages/latech-math/README.md#source-format-pdfs).

Declare exact virtual paths in `managedOutputs` to carry TeX outputs and a
generated `.bbl` into the next compile. For a root named `job.tex` using
Hyperref and BibTeX, list `job.aux`, `job.out`, and `job.bbl`. Replacing a
supplied text artifact, including `job.bbl` or `job.blg`, requires an explicit
grant. A manifest accepts at most 256 managed output paths, matching the native
`--managed-output` limit; larger lists or lists containing an escaping path fail
before compilation. Only single-pass builds show **Compile again** when retained
files change. Choose **Compile PDF** to apply them.

Check **Problems** for TeX and BibTeX warnings. **Build details** shows the
automatic pass count, the number of retained files and the **BibTeX log**.

Open **TeX log** in **Build details** to inspect log-only writes with their
source locations. The TypeScript compiler result exposes these entries as
`sourceMap.logMessages` and identifies `\scantokens` snapshots with the `pseudo`
source role. The editor keeps its Problems list for warnings and errors.

The Workbench keeps retained files in page memory for the selected project,
root, profile, pass mode, and bundle. Editing source files preserves them.
Changing the selection or reloading the page clears them. Project files and uploaded bundle
resources take precedence over retained files at the same path. A failed
build or a build that finishes after the source has changed leaves the
previous retained files available. Retained files count toward the source job's
file and byte limits.

In Chrome 158, an installed-kernel article with `amsmath` and a 37.8 MB
snapshot had a median warm worker round trip of 1,548 ms with a retained
format and 1,752 ms with one-shot format loading. Each arm ran six interleaved
samples. Every result matched the native PDF and AUX bytes. The one-shot arm
ran in the same worker while the decoded format was resident. The retained
format took 428 ms to attach in one cold run.

Try a two-page job that uses rules and an output routine:

```powershell
# Use a native latech executable built from the current Blood CLI.
New-Item -ItemType Directory -Force target/workbench-example
/path/to/latech make-format examples/format/init.tex -o target/workbench-example/kernel.ltf
'{"version":1,"name":"Two rule pages","format":"kernel.ltf"}' |
  Set-Content -Encoding utf8 target/workbench-example/latech-source.json
blood run latech.scripts.web.main -- build workbench
blood run latech.scripts.web.main -- serve 4173
```

In Workbench, open **File actions**, import `examples/format/pages.tex`, and
select it as the root. Choose **Source format** and **Load bundle**, then
use **Select flat bundle files** to select both files in
`target/workbench-example`. Choose **Compile PDF**.

For installed LaTeX projects, the bundle manifest can map virtual path names to
relative bundle files in `files` and `binaryFiles`. Supply TeX resources in
`files`, and font metrics, Type1 programs, encodings, Unicode maps, and dvips
headers in `binaryFiles`. Set `searchRoots`, `fontMap`, `encodings`, `unicodeMap`,
`backend`, `psHeaders`, and `eps` as required by the job. Each binding map
(`fontMap`, `encodings`, `unicodeMap`, `psHeaders`, and `eps`) accepts at most
256 entries with nonempty names; larger or empty-name maps are rejected before
compilation. List up to 16 explicit
dvips maps in order with `dvipsMaps`, each naming a bundle resource in `files`
or `binaryFiles`. The source job inherits the input mode of the format. Read
the [source-format API](../packages/latech-math/README.md) for the available
options and resource limits. The TypeScript API also accepts
`interaction: "nonstopmode"` or `"scrollmode"` on source-format PDF and DVI jobs
and on format capture for native TeX error recovery. The Workbench manifest and
controls do not expose that option yet.

For `graphicx` with the dvips driver, list each ASCII EPS under `files`, then
grant its exact `PSfile` name with `"eps": {"figure.eps": "figure.eps"}` and
include `special.pro` in `psHeaders`. Both TeX's bounding-box read and the
vector renderer use the same uploaded file bytes. A direct `PSfile` special
can also use a mapped `binaryFiles` entry when TeX does not read it as text.

## Fast Math benchmark

Build the [Blood benchmark controller](../packages/latech-fast-math/README.md#build-the-local-benchmark-controller)
before running the Node or browser comparison. The Node workload has 144
expressions. The standalone HTML report adds 16 inline and display cases,
checks normalized MathML and layout, and records 10 alternating pairs.
The page embeds the same benchmark module as the Node host.

### Historical measurements

The local benchmark compares the same 144 supported expressions against
KaTeX 0.19.1 in MathML output mode. The corpus produces equivalent normalized
MathML structures. Named-function spacing can differ in the browser.
See the [KaTeX output options](https://katex.org/docs/options.html) and run the
comparison with the [local benchmark](../packages/latech-fast-math/README.md).

| Warm Node operation | Fast Math median | KaTeX median | Ratio |
| --- | ---: | ---: | ---: |
| Compact expressions | 0.54 µs | 11.58 µs | 21.35× |
| Mixed expressions | 2.07 µs | 30.04 µs | 14.49× |
| Dense expressions | 8.39 µs | 115.36 µs | 13.75× |

These are parsing and serialization measurements on Windows x64 with
Node 24.19.0. Fresh-process import medians were 5.61 ms and 24.37 ms. In Chrome
158, the mixed workload plus DOM insertion and synchronous layout measured
236.36 µs and 330.30 µs at the median, a 1.40× ratio. The Chrome timer ends
when layout finishes. The build used a Ryzen 9 3900X desktop.

Fast Math also supports six matrix environments, `cases`, and centered
`aligned`. On 70 table expressions, Fast Math and KaTeX 0.19.1 had warm Node
medians of 2.22 µs and 44.97 µs per formula. With DOM insertion and synchronous
layout in Chrome, the medians were 207.71 µs and 353.57 µs. Each renderer had
21 alternating measured batches. The earlier 144 expressions still produce
byte-identical Fast Math output and have overlapping timing ranges across
the two Fast Math versions.

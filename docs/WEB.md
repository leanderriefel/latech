# Local web demos

Run these commands from the repository root with Node.js and TypeScript's
`tsc` available. Building the Workbench also requires PowerShell, the
repository's Rust toolchain, and its `wasm32-unknown-unknown` target. You can
use a TypeScript compiler already installed in each package's `node_modules`.

```powershell
node scripts/web.mjs build
node scripts/web.mjs serve
```

- Edit a virtual project in Workbench, compile it with the shared Rust/WASM
  engine, and inspect diagnostics and PDF output. Include project dependencies
  in the workspace so the browser worker can read them.
  [Open Workbench](http://127.0.0.1:4173/workbench/).
- Enter an expression such as `\frac{a^2+b^2}{c}` in Fast Math to see its
  MathML rendering. The synchronous TypeScript renderer supports a subset of
  TeX math. [Open Fast Math](http://127.0.0.1:4173/fast/).

`node scripts/web.mjs build workbench` builds the existing
`packages/latech-math` WASM and TypeScript artifacts.
`node scripts/web.mjs build fast` builds the standalone Fast Math package.
The build uses installed tools and Cargo's local cache.

The preview serves the app files and their generated runtime modules on
`127.0.0.1`. Its default port is 4173. Use `node scripts/web.mjs serve 4174`
to choose a different port, or use `0` to let the OS choose one. The server
prints both URLs and its process ID. Press Ctrl+C when finished.

## Create a format in the browser

The [TypeScript API](../packages/latech-math/README.md#create-and-save-a-tex-format)
can run TeX initialization and return a `.ltf` file in the browser. The
Workbench interface loads existing snapshots. To create one with the local
preview, run this code in a JavaScript module on the preview origin.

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

The Workbench's **Source format** profile takes a saved [native `.ltf`](NATIVE-FORMAT.md)
with supported execution profiles and a local resource bundle. In that profile the worker
executes the saved kernel and paints its shipouts with the Rust PDF backend.
Its build details identify the format and the chosen renderer.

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

To reuse a profile 2 bundle, upgrade its snapshot with `latech upgrade-format`
and replace the `.ltf` file before selecting the bundle in Workbench. See
[the saved-format upgrade instructions](NATIVE-FORMAT.md#reuse-a-profile-2-snapshot).

When the WASM engine supports format handles, the worker decodes the selected
format once and reuses it across compile requests. Each request starts a fresh
TeX job with the current project files and output grants. Replacing the bundle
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

Declare exact virtual paths in `managedOutputs` to carry TeX outputs and a
generated `.bbl` into the next compile. For a root named `job.tex` using
Hyperref and BibTeX, list `job.aux`, `job.out`, and `job.bbl`. Replacing a
supplied text artifact, including `job.bbl` or `job.blg`, requires an explicit
grant. Only single-pass builds show **Compile again** when retained files
change. Choose **Compile PDF** to apply them.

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
cargo build --release --locked -p latech-cli
New-Item -ItemType Directory -Force target/workbench-example
./target/release/latech make-format examples/format/init.tex -o target/workbench-example/kernel.ltf
'{"version":1,"name":"Two rule pages","format":"kernel.ltf"}' |
  Set-Content -Encoding utf8 target/workbench-example/latech-source.json
node scripts/web.mjs build workbench
node scripts/web.mjs serve
```

In Workbench, open **File actions**, import `examples/format/pages.tex`, and
select it as the root. Choose **Source format** and **Load bundle**, then
use **Select flat bundle files** to select both files in
`target/workbench-example`. Choose **Compile PDF**.

For installed LaTeX projects, the bundle manifest can map virtual path names to
relative bundle files in `files` and `binaryFiles`. Supply TeX resources in
`files`, and font metrics, Type1 programs, encodings, Unicode maps, and dvips
headers in `binaryFiles`. Set `searchRoots`, `fontMap`, `encodings`, `unicodeMap`,
`backend`, and `psHeaders` as required by the job. The source job inherits the input mode of
the format. Read the [source-format API](../packages/latech-math/README.md)
for the available options and resource limits.

For `graphicx` with the dvips driver, list each ASCII EPS under `files`, then
grant its exact `PSfile` name with `"eps": {"figure.eps": "figure.eps"}` and
include `special.pro` in `psHeaders`. Both TeX's bounding-box read and the
vector renderer use the same uploaded file bytes. A direct `PSfile` special
can also use a mapped `binaryFiles` entry when TeX does not read it as text.

## Fast Math benchmark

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

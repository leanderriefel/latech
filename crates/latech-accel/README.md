# Latech native kernels

Blood links the C23 sources on Linux. On x86-64, the C functions use AVX2 and
BMI instructions. The Blood wrappers check CPU support before calling them.
The portable parser, packed token operations and standard Flate encoder run
without an FFI service, including on WebAssembly.

## Calling from a Blood program

Add `Dep { name: "latech-accel", allow_ffi: true }` to the root package.
Use `provide { latech.accel.Accel }` at the program or test entry point and
declare `needs { latech.accel.Accel }` on intermediate functions. The service
takes borrowed slices. No C function retains pointers after returning.

```blood
provide { latech.accel.Accel } {
    let end = latech.accel.scan_group_native(tokens, open, close, par, delimiter)
    let written = latech.accel.copy_tokens_native(tokens[..end], mut dst, parameter, value)
    assert written == end
}
```

Pass a slice starting immediately after the opening token. The four marker
values are exact packed words. The returned offset points at the first
unmatched close, top-level delimiter or paragraph token at any depth.
An offset equal to the slice length means no stop token was found.
Inspect the word at the offset before consuming it. The caller handles
missing delimiters and paragraph errors.

The copy operation replaces every occurrence of one word with another.
Use the same word for both arguments for a plain copy. Source and destination
must be disjoint. A short destination returns zero and remains unchanged.
For a multi-token parameter, copy the literal runs and insert each argument
slice separately. The portable APIs are `scan_group` and `copy_tokens`.

## Editor and PDF entry points

- `latech.core.syntax.parse_native(source)` batches up to 256 raw tokens
  per call. Verbatim handling, node construction and diagnostics share the
  ordinary parser. Execution-time category codes are separate.
- `latech.pdf.Pdf.generated_stream_native` has the same arguments as
  `generated_stream`. The latter retains Blood's standard encoder.
- `latech.accel.encode_zlib(bytes, level)` returns an RFC 1950 stream.
  Level zero uses stored blocks. Levels 1 through 6 use one hash candidate.
  Levels 7 through 9 search up to 4, 12 or 32 candidates respectively.
  The encoder can switch from fixed Huffman codes to stored blocks for
  expensive runs of literals in the same stream. It accounts for block
  headers, padding and lengths before switching and keeps the match history.
  Output can be larger than Blood's dynamic Huffman output. Allocation
  failure in the C matcher falls back to Blood's encoder.

Blood 0.0.23 accepts `-std=c23` and `-O3` in the manifest. It sets
`x86-64-v3` for standard x86-64 releases. Its flag allowlist excludes
`-march`, `-mavx2`, `-mbmi` and `-funroll-loops`. The C functions declare
their ISA requirements with Clang's target attribute.

## Experimental TeX VM

The Linux VM has two in-memory Blood entry points. Both use the execution
tokenizer and read only the files supplied by the caller.

- `run_cvm` runs macros, measures boxes and saves formats. It executes writes
  immediately and sends messages and nonspace text to the output buffer.
- `run_cvm_shipped` runs layout and returns `(CvmResult, PageStream)`.
  It keeps diagnostics separate from the pages. A box carries its deferred
  writes until shipout. Each shipped copy runs the writes again, except
  inside leaders. Prefix a write with `\immediate` to execute it during input.

Pass the source bytes, a virtual file table, disjoint writable output and
image slices, the previous dump length and a token budget. Read only the
first `written` output bytes. Check `status` even when the page list is empty.
A failed job discards its pages. Both wrappers return 9 outside Linux.
Callers must arrange any retry with the ordinary Blood engine using the
original inputs and a fresh image.

| Status | Meaning |
| --- | --- |
| 0 | Completed |
| 1 | Malformed input or invalid invocation |
| 2 | Token budget exhausted |
| 3 | Stack or recursion limit reached |
| 4 | Insufficient output, image or arena space |
| 5 | Undefined command |
| 6 | Arithmetic error |
| 7 | Invalid format |
| 8 | Missing file, malformed data or stream error |
| 9 | Unsupported operation or target |

An empty image selects a transient arena. To save a format, pass a fresh
four-byte-aligned buffer and set `load` to zero. Execute `\dump` with
`run_cvm` and save the first `dump_len` bytes. The CVM2 image includes a
header, a compact pool, the used fonts and symbols, nonzero register bindings
and the name bytes.
Dumping walks live bindings and preserves shared lists. A format can hold
65,536 symbols, 2 MiB of names and up to 67,108,864 pool words. The VM
reserves virtual address space for the pool at entry and touches pages on
demand. A small project can use a much smaller output buffer.

Resume from a writable private map or an owned copy. Pass the original dump
length and leave space for definitions made during the job. The VM validates
the image, rebuilds lookup tables and borrows macro bodies and font metrics
directly from the mapped pool. It reuses the trailing metadata space for
new pool entries. Always reload a fresh copy for a second job. A CVM2 dump
is specific to this native ABI. Rebuild older CVM images from source.

The VM packs each category and byte into a 32-bit word. Interned commands
index a binding table. Macro frames borrow immutable pool spans and refer
to arguments by stack offsets. A group trail restores bindings and queues
deferred tokens. Checked scalar paths handle dynamic scanning and expansion
when a vector scan or integer fast path cannot proceed. The engine limits
frames, groups, conditionals and delayed expansions to 16,384 each and
nested expression or expansion calls to 96.

### Supply files and read pages

For text files, repeat `name NUL contents NUL`. To include binary files,
start the [file table](native/cvm_files.h) with `LCVF` and a `u32` version of 1.
All integers are little-endian. Repeat this record for each file without
padding or terminators. Lengths count bytes.

```text
u32 name_length | u32 data_length | name bytes | data bytes
```

Names must be nonempty and contain no NUL bytes. Include the TFM files
used for ligatures and kerning, even when the format has glyph dimensions.
If shaping needs a missing TFM file, the VM returns status 8. The C launchers
use host file callbacks. Only the host can create output files.

`PageStream.parse` decodes the [LCVP stream](native/cvm_pages.h) and reports
a `PageError` with a byte offset on malformed records. If the VM ships no
pages, the stream is empty. Otherwise it starts with `LCVP` and a `u32`
version of 1. Each record starts with a one-byte tag. All multibyte
integers are little-endian. Lengths count bytes.

| Tag | Record | Fields in order |
| --- | --- | --- |
| 1 | Begin page | `i32 width`, `i32 height` |
| 2 | Glyph | `u16 name_length`, TFM name bytes, `i32 font_size`, `u8 slot`, `i32 x`, `i32 y` |
| 3 | Rule | `i32 x`, `i32 y`, `i32 width`, `i32 height` |
| 4 | End page | None |
| 5 | Special or PDF control | `u8 kind`, `i32 x`, `i32 y`, `u32 length`, raw bytes |

Dimensions and coordinates use TeX scaled points. Coordinates include the
page offsets and start at the page's top left. Glyphs use the baseline.
Rules use the top left corner. Tag 5 uses kind 0 for `\special`, 1 for
`\pdfliteral`, 2 for `\pdfliteral direct` and 3 for `\pdfliteral page`.

The remaining kinds carry PDF controls. The Blood reader exposes their
names through `SpecialKind`. The two signed fields normally hold the pen
position. For document records and expansion they carry the values below.
The writer reads explicit object reservations before it assigns page and
font numbers. Document controls appear at the start of the first page.

| Kind | Meaning | Fields and payload |
| --- | --- | --- |
| 4 | Link | Top left, then three 32-bit words for right, bottom and object number, then annotation fields |
| 5, 21 | Destination | Pen and name for XYZ or Fit |
| 6–11 | Catalog, info, names, page attributes, pages attributes, resources | PDF dictionary entries |
| 12 | Object | Object number and attribute byte count, then attributes and stream data. Counts −1, −2 and −4 mean raw object, link reservation and form reservation |
| 13 | Outline | Signed child count and bookmark fields |
| 14 | Open page | One-based page number and view operands |
| 15, 20 | Image or form reference | Bottom left and three 32-bit words for object number, width and total height |
| 16 | Font attributes | Name length and concatenated font name and dictionary entries |
| 17 | Expansion | Signed adjustment in thousandths for the immediately following glyph |
| 18, 19 | Form begin and end | Width and total height, then a 32-bit attribute length, attributes and resources. Drawing records follow until the end record supplies the object number |

In C, pass a zero-initialized `CvmPageStream` to
[`latech_accel_cvm_pages_host`](native/cvm_host.h). Read the stream only
on success. Call `cvm_pages_free` after each job, including failed jobs.

### Build a two-pass article PDF

Run this example in Bash from `crates/latech-accel` on Linux with Clang 21,
TeX Live, Computer Modern Type 1 fonts and Poppler. Use a fresh directory
because initialization creates `texsys.aux`. The pdfTeX recorder supplies
search directories. The native launchers build the CVM format and PDF.

```bash
work=$(mktemp -d)
clang -std=c23 -O3 bench/initex.c native/tex_cvm.c native/tex_scan_avx2.c -o "$work/initex"
clang -std=c23 -O3 bench/compile.c native/tex_cvm.c native/tex_scan_avx2.c \
	native/flate_avx2.c -o "$work/compile"
(
	set -e
	cd "$work"
	mkdir recorder
	cp "$(kpsewhich pdflatex.ini)" .
	pdftex -ini -etex -interaction=nonstopmode -halt-on-error -no-shell-escape \
		-recorder -output-directory=recorder pdflatex.ini > recorder/stdout
	awk '/^INPUT \// && !/^INPUT \/dev\// {
		sub(/^INPUT /, ""); sub(/\/[^/]*$/, ""); if (!seen[$0]++) print
	}' recorder/pdflatex.fls > paths.txt
	includes=()
	while IFS= read -r dir; do includes+=(-I "$dir"); done < paths.txt
	./initex "${includes[@]}" pdflatex.ini save pdflatex.cvm > initex.log
	printf '%s\n' '\documentclass{article}' '\begin{document}' \
		'\section{Example}\label{sec:example}See Section~\ref{sec:example}.' '\end{document}' > sample.tex
	for pass in 1 2; do
		./compile "${includes[@]}" pdflatex.cvm sample.tex sample.pdf > "pass-$pass.log"
	done
	pdftotext sample.pdf -
)
```

The second pass reads `sample.aux`. The text extracted from `$work/sample.pdf`
includes "See Section 1." The launcher looks for project inputs relative to
the main source. Use repeated `-I` options for extra directories. The launcher
stages one file each for AUX, TOC, OUT, NAV and SNM in the working
directory. Start with a clean output directory. External bibliography
processing must supply the BBL before the resolving passes.
For macro replay alone, use `./initex job.tex load pdflatex.cvm` in
the scratch directory. Supply the same `-I` options before `job.tex`
when the source needs other files.

The launcher supports the research paper, ACM sample, charging curve and
charging slides in the examples directory. Include directories containing
the classes, packages, TFM files and PFB files used by each project. For a
local comparison, add the directories from the reference document's recorder
file to the format search path above. Run from each project's directory with
`main.tex` and `main.pdf`. Repeat the pass to resolve references. For the
research paper, run BibTeX on `main` after the first two passes and run a
third CVM pass. The launcher never runs an external engine.

The PDF writer subsets Type 1 fonts with supported binary CharStrings.
It keeps all subroutines and falls back to the full font for unfamiliar
programs or possible composite glyphs. PDF sizes and font reports can
differ from pdfLaTeX. Use the default magnification. Base formats store
only box dimensions. Define boxes with visible contents in the document.

### Reuse a preamble

Continue in the same Bash session. The first compilation keeps a private
checkpoint in memory for the second pass. The next two commands save
and reuse a checkpoint across processes.

```bash
cd "$work"
includes=()
while IFS= read -r dir; do includes+=(-I "$dir"); done < paths.txt
./compile --passes 2 "${includes[@]}" pdflatex.cvm sample.tex sample.pdf
cache=$(mktemp -d)
./compile --cache-dir "$cache" "${includes[@]}" pdflatex.cvm sample.tex sample.pdf
sed -i 's/See Section/Read Section/' sample.tex
./compile --cache-dir "$cache" "${includes[@]}" pdflatex.cvm sample.tex sample.pdf
```

Look for `preamble=hit` on stderr. The launcher maps the saved token pool
and registers privately. It resumes at the literal `\begin{document}` and
rereads the body and auxiliary files. Each pass publishes its own results.
The checkpoint preserves the TeX job clock, including `\time` and the PDF
creation date. Omit `--cache-dir` to start a new job with the current clock.

Use a separate, trusted directory per project, owned by the current user
with mode 0700. Keep it outside the source tree. The native `.cvmpre` file
contains source data and executable-specific state. Its checksum detects
accidental damage. Never load a third-party checkpoint.

The launcher compares the source prefix byte for byte, checks the executable
and base format, and repeats all preamble file lookups, including misses.
File identity uses the device, inode, size and nanosecond modification and
change times. Use a local filesystem with reliable timestamps. Open streams,
active groups, unsupported layout state or unavailable cache storage can
prevent capture. The launcher then runs the full preamble.

### Compile from Blood

Provide `latech.accel.CvmDriver` on Linux and call the filesystem driver
in [cvm.blood](src/cvm.blood).

```blood
pub fn cvm_compile_document(format: str, input: str, pdf: str, dirs: [str], passes: u32, cache_dir: str)
    -> u32 needs { CvmDriver } fails { std.Malformed }
```

Use one to three passes. Pass an empty cache directory string to disable
disk reuse. The driver searches the input directory first, then `dirs` in
order. It writes auxiliary files in the current directory and reports errors
on stderr. Use a separate working directory for concurrent jobs. Paths with
embedded NUL bytes are invalid. The driver returns VM status codes or
10 for invalid options, 11 for input errors, 12 for buffer or file errors,
13 for format access, 20 for PDF serialization and 21 for output publication.

The layout engine handles inline and display math, scripts, fractions,
math accents, radicals, TFM next-larger delimiters, and horizontal and
vertical alignment templates. It handles the font expansion and margin
protrusion used by the ACM sample. Extensible delimiters assembled from
pieces, general operator limits and some combinations of decorated fields
remain unsupported. Check unusual equations and spanning cells visually.

PDF controls include named destinations, single-line links, outlines,
literal drawing commands, color stacks, PDF objects and reusable forms.
Images support 8-bit grayscale and RGB JPEG and non-interlaced opaque PNG.
The VM can register an unused PDF image with explicit dimensions. Drawing
an imported PDF page returns status 9. Multiline links, additional image
formats and package-specific output streams still need work.

The launcher has no automatic fallback. Check the rendered pages and
generated files before relying on a successful run.

### Compare two-pass builds

On Linux x86-64-v3, build a standalone launcher with Clang 21. Add a format
and training sources to enable ThinLTO and profile-guided optimization.
Include the TeX Live directories needed by every training project in
`paths.txt`, one absolute path per line. Training runs two passes in a
temporary output directory per source.

```bash
python3 bench/compile.py build "$work/compile-o3"
python3 bench/compile.py build "$work/compile-pgo" --format "$work/pdflatex.cvm" \
	--paths-file "$work/paths.txt" --train ../../examples/research-paper/main.tex \
	--train ../../examples/lost-sample/main.tex --train ../../examples/charging-curve/main.tex \
	--train ../../examples/charging-slides/main.tex
```

Set `LATECH` to a release CLI, `LTF` to a matching
[Latech pdflatex format](../../docs/NATIVE-FORMAT.md#build-the-tex-live-pdflatex-format)
and `TEXLIVE_ROOT` to its TeX Live installation. Run from the same shell
with Python 3.9 or newer, libpng 1.6 and the Poppler tools on PATH.

```bash
python3 bench/compile.py "$LATECH" "$work/pdflatex.cvm" \
	--cvm-cli "$work/compile" --ltf "$LTF" --texlive-root "$TEXLIVE_ROOT" \
	--paths-file "$work/paths.txt" --rounds 1
```

This runs one warm-up and one measured trial per document and engine.
Add `--reuse-preamble` to time both CVM passes in one process and require a
checkpoint hit. Omit `--rounds 1` for five trials. If CPU 2 is unavailable, select an
allowed CPU with `--cpu`. The script rotates CVM, Latech and pdfLaTeX,
times each process and retains the AUX between passes. It compares page
counts, font reports, extracted text, AUX bytes and rendered pixels at
144 dpi. Any failed trial or difference returns exit code 1, even if only
the `pdffonts` reports differ.

[formats.py](bench/formats.py) measures format creation and replay.
[compare.py](bench/compare.py) checks marked macro output through the Blood
benchmark export. Neither measures PDF compilation.

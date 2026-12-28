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
  The encoder uses fixed Huffman codes and stores incompressible data.
  Output can be larger than Blood's dynamic Huffman output. Allocation
  failure in the C matcher falls back to Blood's encoder.

Blood 0.0.23 accepts `-std=c23` and `-O3` in the manifest. It sets
`x86-64-v3` for standard x86-64 releases. Its flag allowlist excludes
`-march`, `-mavx2`, `-mbmi` and `-funroll-loops`. The C functions declare
their ISA requirements with Clang's target attribute.

## Experimental execution VM

Use `run_cvm` for byte-oriented macro and register jobs on Linux. It has its own
execution tokenizer and never reads the filesystem. The compiler, editor,
layout and PDF paths still use their existing engines. On other targets the
wrapper returns status 9 so callers can select the existing Blood engine.

The native entry takes source bytes, a virtual file table, writable output
and image slices, the length of a previous dump and a raw-token budget.
Use disjoint slices. Each virtual file consists of a name, a zero byte, its
contents and another zero byte. A lookup can omit the `.tex` suffix.
The returned fields describe the status, output length, dump length and
charged token reads. Read output only up to `written`. Discard partial state
on error. No pointer survives the call.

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
four-byte-aligned buffer, set `load` to zero, execute `\dump` and persist the
first `dump_len` bytes. The CVM2 image includes a header, a compact pool,
the used fonts and symbols, nonzero register bindings and the name bytes.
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

### Run TeX Live initialization

Build the native launcher from this directory on Linux. Use a fresh scratch
directory for each job that writes files. The launcher creates new local
files exclusively and refuses to overwrite an existing AUX file.

```sh
clang -std=c23 -O3 bench/initex.c native/tex_cvm.c native/tex_scan_avx2.c -o /tmp/cvm-initex
python3 bench/formats.py /tmp/cvm-initex /path/to/latech
```

The comparison uses the installed `kpsewhich` and pdfTeX recorder to discover
input directories before timing. Each engine then reads its own inputs.
The harness runs one warm-up and five rounds on CPU 2, rotates engine order,
removes old images and checks every fresh dump in a separate process.
Plain replay checks the version, a measured glyph and the strut dimensions.
LaTeX replay runs a 1,000-step expl3 integer sum and a string conversion.
Times include process startup, file I/O and format writing or mapping.
The inner CVM timer starts after opening the main source and stops before
printing the diagnostic stream.

To run the launcher independently, pass each TeX or TFM directory with
`-I`. Search starts in the working directory. Only basenames and an optional
leading `./` are accepted. For example, from a fresh directory run

```sh
printf '%s\n' '\input plain \dump' > plain-init.tex
/tmp/cvm-initex -I "$(dirname "$(kpsewhich plain.tex)")" \
  -I "$(dirname "$(kpsewhich hyphen.tex)")" \
  -I "$(dirname "$(kpsewhich cmr10.tfm)")" \
  -I "$(dirname "$(kpsewhich manfnt.tfm)")" plain-init.tex save plain.cvm
printf '%s\n' '\message{\fmtversion: \fontname\tenrm}\end' > job.tex
/tmp/cvm-initex job.tex load plain.cvm
```

The launcher supplies file callbacks and starts with INITEX category codes.
The Blood entry keeps its original brace and parameter categories and
virtual file table. It cannot open disk files. The NUL-delimited table
cannot represent binary TFM data. Use the launcher for real TeX Live jobs.

### Execution limits

The diagnostic stream concatenates messages and nonspace text. Writes
execute immediately. Numbered host streams can create files. No command
launches a shell. The VM implements initialization-time box dimensions,
TFM glyph metrics, register arithmetic and expansion. It retains patterns,
exceptions and glyph mappings for later use. It does not break paragraphs,
apply hyphenation, typeset math, build pages or serialize a PDF. A successful
article replay proves only macro execution. Some layout commands can be
bound in definitions but return status 9 when executed. Regex matching uses
the system POSIX extended syntax and reports only match status.

For shipout, send glyph, glue, kern, rule, box, penalty and deferred-write
events to the layout engine. Connect the resulting pages to the existing
PDF writer. Compare page geometry, text and generated files before enabling
this path in the compiler. Keep original inputs available for whole-job
retry when a primitive is unsupported.

### Compare native execution

Build the `latech-accel` release cdylib and the `latech.cli.main` release
executable. Run `python3 bench/compare.py /path/to/libcvm.so /path/to/latech`
from this directory. The script compiles a file launcher with Clang. Each
native call crosses the exported Blood benchmark entry and the same Blood
wrapper used in tests. It starts all engines on Linux CPU 2, rotates their
order and reports the median of six process wall times after one warm-up.
The timed interval includes startup and file I/O. It excludes compilation.

The comparison requires the complete marked message bytes to match an
independent expected value on every run. The hash covers that payload,
including its marker. Logs, engine banners and binary formats differ.
Throughput uses the same CVM token count divided by each engine's elapsed
time. These are normalized rates. An engine's own token accounting can
differ, especially for lookahead and expansion. The final column times just
the CVM call and any format mapping or saving inside the launcher. The seed
has an empty message stream. Its replay checks a restored parameterized macro,
count and token list. These workloads measure macro execution only.

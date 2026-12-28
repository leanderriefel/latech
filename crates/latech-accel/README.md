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
| 8 | Missing or malformed virtual file |
| 9 | Unsupported operation or target |

An empty image selects a transient arena. To save a format, pass a fresh
four-byte-aligned buffer, set `load` to zero, execute `\dump` and persist the
first `dump_len` bytes. A 2 MiB buffer fits a small initialization. The image
contains fixed symbol and register tables followed by an append-only pool
of up to 4,194,304 words. Names share 256 KiB. There are 16,384 symbol
slots including active characters and primitives. Repeated definitions
consume pool space even after their bindings expire.

Resume from a writable private map or an owned copy. Pass the original
dump length and leave additional capacity for new token lists. Resume
validates references, then reads and mutates the mapped tables directly.
A dump is specific to the native ABI and CVM version. It cannot replace a
Latech or pdfTeX format. Treat it as a local build artifact.

The VM packs each category and byte into a 32-bit word. Interned commands
index a binding table. Macro frames borrow immutable pool spans and refer
to arguments by stack offsets. A group trail restores bindings and queues
deferred tokens. Checked scalar paths handle dynamic scanning and expansion
when a vector scan or integer fast path cannot proceed. The engine reserves
scratch storage at entry. It limits frames, groups, conditionals and delayed
expansions to 16,384 each and nested expression or expansion calls to 96.

The output is a diagnostic byte stream. It concatenates message payloads,
adds a newline for writes to streams 16 and -1, and emits ordinary nonspace
characters outside messages. Both writes execute immediately. There is no
shipout queue, paragraph builder, source provenance or TeX error recovery.
The initial categories include braces and parameter characters. Dimension
units cover pt, sp, pc, in, cm, mm and bp. The subset has no font-dependent
units, glue, code-page conversion or full TeX line and transcript formatting.

For compiler integration, first compare token traces, bindings and diagnostics
on identical virtual projects. Add source spans and an event interface for
unexpandable commands before sending results to the existing layout engine.
Keep the original input and format available for a whole-job retry when a
feature is unsupported. Never resume the full compiler from partially
executed CVM state.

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

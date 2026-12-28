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

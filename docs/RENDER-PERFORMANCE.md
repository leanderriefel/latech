# Native math and glyph rendering measurements

These measurements concern the complete math-rendering APIs and their glyph
rendering components. They do not measure overall compiler speed or establish
performance relative to other engines. The baseline is commit
`0ae6290a9619223730233d86150a071380fb07a6`; the measured runtime candidate is
`87521e3`. Both versions retain the same native
feature surface, geometry, output, and resource limits.

The changes avoid a temporary string for each TrueType SVG coordinate, select
possible crossing edges once per raster row, and retain one validated immutable
bundled font per process/WASM instance. The row filter includes both row
boundaries, since floating-point interval midpoints can round onto them. It
preserves edge order, crossing calculations, sorting, coverage accumulation,
and the original conservative full-edge work charges. CFF cubic paths keep
their separate full-precision formatter. Caller-supplied fonts are not cached.

## Measurement scope

The release probes use Rust 1.92.0, thin LTO, one code-generation unit, and the
pinned bundled Libertinus Serif/CMR10 inputs. Each operation returns its complete
ordinary result; native results pass through `black_box`, and browser-package
measurements call the actual compiled TypeScript bridge in Node. No reduced
renderer or approximate raster is substituted.

The native probe cycles six expressions: scripts/Pythagoras, the quadratic
formula, an infinite sum, a matrix/vector product, a user macro with bold/italic
glyphs, and accents/phantoms/boxing. SVG returns MathML, dimensions, source maps,
and complete path definitions. Raster returns the complete straight-alpha RGBA
image, dimensions/baseline, MathML, and source map at 48 pixels/em and eight
subpixel rows. Glyph probes cycle 18 TrueType characters and 12 Type 1 names at
96 pixels/em. Individual font parsing, Type 1 program decoding, outline decoding,
and path formatting are timed separately.

Each timed probe performs up to 30 warmups and seven batches. Native batches
contain 600 full SVG expressions, 200 full raster expressions, 1,000 glyph
rasters, 3,000 font/path operations, or 10,000 TrueType outline decodes as
appropriate. WASM uses the same six expressions, 600 SVG calls, 200 raster calls,
and 1,000 glyph calls per batch. A small PDF call is retained as a parity/control
operation, without drawing compiler-performance conclusions from it.

WASM compilation, instance creation, and the first math/glyph requests are
recorded separately from warmed throughput. A direct ABI probe also separates
request encoding, copying into linear memory, native execution, decoding the
response, JavaScript JSON parsing, and an additional isolated source-map JSON
serialization. Native execution includes native source-map and JSON production;
it must not be described as pure rendering time.

## Results

The final sequential baseline/candidate window ran on 2026-10-23 from
09:19:02.451 through 09:20:23.018 UTC on an AMD Ryzen 9 3900X (12 cores/24 logical
processors), Windows build 26200, and Node 24.19.0. Other performance workers
held their builds and probes throughout the window. All operations were
single-threaded; these results do not describe saturation or concurrent-client
throughput. Values below are median microseconds per complete operation over
seven batches.

| Operation | Baseline, µs | Candidate, µs | Lower elapsed time |
| --- | ---: | ---: | ---: |
| Native complete math SVG | 1,007.537 | 814.815 | 19.1% |
| Native complete math RGBA, 48 px/em | 3,665.026 | 1,627.689 | 55.6% |
| Native complete math SVG, explicit reused font | 916.274 | 796.157 | 13.1% |
| Native complete math RGBA, explicit reused font | 3,623.732 | 1,624.832 | 55.2% |
| Native TrueType glyph SVG path formatting | 42.807 | 29.187 | 31.8% |
| Native TrueType glyph RGBA, 96 px/em | 309.476 | 98.556 | 68.2% |
| Native Type 1 glyph RGBA, 96 px/em | 211.517 | 85.720 | 59.5% |
| Public JS/WASM complete math SVG | 1,391.541 | 1,218.247 | 12.5% |
| Public JS/WASM complete math RGBA, 48 px/em | 3,824.564 | 2,074.801 | 45.8% |
| Public JS/WASM complete glyph RGBA, 96 px/em | 390.611 | 140.580 | 64.0% |

The native SVG batch ranges were 998.241–1,051.431 µs versus
804.910–863.584 µs; native math RGBA ranges were 3,622.095–3,805.597 µs versus
1,593.382–1,664.410 µs. Public JS/WASM SVG ranges were
1,363.402–1,402.906 µs versus 1,196.783–1,316.438 µs, and JS/WASM math RGBA
ranges were 3,733.180–4,111.714 µs versus 2,045.981–2,142.194 µs.

Unchanged controls help separate actual work from load variation: native Type 1
program decoding measured 211.295 versus 211.429 µs and native TrueType outline
decoding measured 1.527 versus 1.540 µs. The small complete JS/WASM PDF control
measured 2,435.189 versus 2,507.238 µs, with overlapping batch ranges. No PDF or
overall compiler speedup is claimed.

Cold setup remains separate. The candidate's first public WASM SVG request took
17.082 ms, module compilation 2.812 ms, and instance creation 0.386 ms; these
are individual cold observations including WASM initialization/tiering, not
warmed throughput improvements. A separate thin-LTO font-only probe observed
a 446.7 µs first cached lookup, 53.703 µs median repeated full parsing, and a
warmed cached lookup below 0.01 µs. The tiny lookup loop is optimizer-sensitive;
the complete-operation measurements above establish the practical impact.

The isolated candidate direct-ABI stage medians were request encoding 4.2 µs,
input allocation/copy 1.3 µs, native execution including native JSON/source-map
production 1,156.7 µs, response decoding 11.0 µs, JavaScript JSON parsing 92.0 µs,
and additional source-map JSON serialization 34.3 µs. The selected last response
contained 20,626 JSON bytes, of which 11,927 were its source map. Per-stage
medians come from individual calls on a separate instance and must not be summed
or substituted for the public API batch results.

Exploratory timings taken while other agents built or profiled are excluded
from these final before/after results. Results are scoped to these inputs,
options, binary pins, and host; no market-wide or other-engine comparison is
implied.

## Exact output controls

The baseline and candidate deep snapshots match byte for byte:

- 2,731 TrueType glyph outlines and SVG paths from the bundled face.
- 132 Type 1 named outlines and SVG paths from pinned `cmr10.pfb`.
- Sampled TrueType and all Type 1 rasters at 16/48/96/4096 pixels/em,
  subpixel rows 1/8/16, and varied color/alpha, including resource rejections.
- Inline/display math, complete source maps and dimensions, fractional sizes,
  invalid options, NaN, unsupported/malformed input, and budget errors.

The framed binary snapshot is 559,364,483 bytes with SHA-256
`ddf91e9b0adb8eda633f7a830047e0f44285e0760744690c71f1b076e4a3fa40`.
Additional complete native snapshots and public TypeScript bridge results retain
the same SVG/MathML, pixels, source maps, geometry, and PDF bytes. The sample
608,543-byte WASM PDF has SHA-256
`267ee1443b481e0e7c69ca8a7762348a841286ad8d8fab59e1010bc300dae41e`.

Manual release CLI math SVG/PNG, TrueType `é` PNG, and Type 1 CMR10 `A` PNG
commands succeeded. The representative math PNG is 974×243 pixels with baseline
148.806 px. Existing core checks, strict workspace Clippy, workspace release
builds, and formatting checks ran locally; no new tests or Actions were added.

## Local artifacts

Ignored local artifacts live in `target/render-perf/` in the
`perf-font-math-render` managed worktree. `native/` contains the standalone
release probe; `deep/` contains the manual full-output snapshot probe;
`wasm.mjs` executes the public bridge and direct ABI phase measurements.
`run.py` launches every build/probe through `scripts/conformance.py::run_process`,
which records PIDs and terminates only its owned process trees.

`baseline-binaries/` and `candidate-binaries/` retain frozen binaries, and
`processes/` retains command lines, timestamps, ownership/cleanup records, and
stdout/stderr. The source archive under `reference/` is pinned to the baseline
commit. A build that failed because a still-running old executable held its
output path, and the associated `candidate-native` exploratory run of that old
binary, are excluded from all candidate evidence. The final candidate artifacts
carry `-final` in their filenames.

The measured candidate native probe SHA-256 is
`44841421e00f0d5a781e5bf8eb6d15cb4b342c1d6f67cc549f21e81507809962`.
The baseline WASM SHA-256 is
`81f403c672118999294424d79cb74c4d3d74450a5d3fafeae7743c5cf82e004c`,
and the measured candidate WASM SHA-256 is
`7b87285de6abb56c54fbed157b522fc0b445a8e202b145d3dc297fb41b27f206`.
`frozen-manifest.json` binds complete source/font/artifact hashes;
`frozen-commit-binding.json` verifies all 71 frozen runtime inputs against the
measured commit, allowing only checkout newline differences, and separately
binds the formatting-only source change;
`final-window.json` binds command lines, timestamps, output hashes, and all ten
owned command PIDs with zero remaining processes after cleanup. A later
formatting-only change wraps `row_edges.extend` and removes its optional
trailing argument comma; the measured runtime source remains pinned to
`87521e3`. Executed timing-driver/helper sources are preserved separately from
the additional thin-LTO setup helper.

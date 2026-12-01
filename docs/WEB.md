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

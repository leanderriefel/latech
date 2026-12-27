# Package builds and releases

`@latech/fast-math` and `@latech/math` are the repository's two JavaScript
packages intended for public registry release. Both are version `0.1.0`, both
manifests still set `"private": true`, and the repository has no selected code
license. **No public registry release has been performed.**

This page records the package contents, local build and offline verification
commands, and the exact operator steps that remain before publishing.

## Packed package contents

Both packages are ES modules with no third-party runtime dependencies. Their
`files` lists keep repository-only demos, sources, and benchmarks out of the
tarballs. `dist/` and the two `.wasm` modules are ignored by Git and must be built
from the checked-out revision before packing.

| Package | Public exports | Required tarball files |
| --- | --- | --- |
| `@latech/math` | `.` (`types`, `import`), `./wasm`, `./math-wasm`, `./analysis-wasm`, `./package.json` | `package.json`, `README.md`, `FONT-LICENSE.txt`, `dist/index.js`, `dist/index.d.ts`, `dist/wasm.js`, `dist/adapter.wasm`, `latech_wasm.wasm`, `latech_math.wasm` |
| `@latech/fast-math` | `.` (`types`, `import`), `./package.json` | `package.json`, `README.md`, `dist/index.js`, `dist/index.d.ts`, `dist/fast-math.wasm` |

`@latech/math` embeds the Libertinus font in its WASM module. Keep
`FONT-LICENSE.txt`, which reproduces the SIL Open Font License, with the WASM
and with redistributed SVGs that contain its glyph outlines.

Package README links use absolute repository URLs for documents and examples
that are not shipped in the tarball.

## Build from a checkout

Run from the repository root with Blood `0.0.23` installed and the
`wasm32-unknown-unknown` target available:

```sh
blood run latech.scripts.web.main -- build all
```

This builds the `packages/latech-math` adapter (`dist/adapter.wasm`,
`dist/index.js`, `dist/index.d.ts`, `dist/wasm.js`), the standalone math
renderer (`latech_math.wasm`), the full engine bridge (`latech_wasm.wasm`),
Workbench, and the Fast Math package (`dist/fast-math.wasm`, `dist/index.js`,
`dist/index.d.ts`). Use `blood run latech.scripts.web.main -- build workbench`
or `build fast` for one side. The built artifacts are ignored by Git. Rebuild
both `dist/` directories and WASM modules from the exact release revision; do
not reuse a stale WASM artifact from another commit.

## Verify packed tarballs offline

Run the dependency-free packaging check from the repository root after
building both packages:

```sh
blood run latech.scripts.packages.main
```

The check requires `blood`, `node` and `npm` on `PATH` (or `--node`/`--npm`
paths) and fails with build instructions when required output is missing. It
never installs packages or accesses the network. The default check verifies
both consumers, including PDF and DVI compilation in `@latech/math`. Pass
`--only fast-math` to check just the standalone renderer.

For each package, the check:

- runs `npm pack --ignore-scripts --offline --json --pack-destination ...` and
  requires exactly one tarball;
- inspects the tarball without following links, rejects unsafe paths and
  repository-only files such as `src/`, `demo/`, `bench/`, `tsconfig.json`, and
  `node_modules/`, and requires the runtime files in the table above;
- verifies the packed `package.json` matches the source name and version,
  declares module exports, and resolves every export and top-level `types`
  entry to a file inside the tarball;
- checks declarations, README links staying inside the package, the WASM magic
  header, and `FONT-LICENSE.txt` contents;
- extracts the tarball into an isolated temporary consumer `node_modules` and
  runs a fresh Node process importing the bare package specifier. For
  `@latech/math` it exercises `createLatechMath`, `renderMath`, `analyze`,
  `compilePdf`, typed `ParseError`, `makeSourceFormat`, `loadSourceFormat`,
  `compileSourceDvi`, and the `./wasm` export. For `@latech/fast-math` it
  exercises `renderToString`, `render`, and `ParseError`.

Useful options:

```sh
blood run latech.scripts.packages.main -- --only math
blood run latech.scripts.packages.main -- --only fast-math
blood run latech.scripts.packages.main -- --artifacts target/package-check
blood run latech.scripts.packages.main -- --strict-release
```

`--artifacts` must name an empty or new directory; it keeps the tarballs,
extracted consumer packages, and `report.json`. Keep machine-specific evidence
outside Git. `--strict-release` exits nonzero while any release blocker below
remains, so the default command can verify packaging during development while
publication readiness stays explicit.

## Release blockers and operator steps

1. **Choose and add a code license.** The repository root and both package
   directories have no code `LICENSE`, and both `package.json` files omit
   `"license"`. The project owner must select the code license, add the
   matching `LICENSE` (and any required notice) to each package, and add the
   matching `"license"` field. Do not infer a code license from
   `FONT-LICENSE.txt`, which covers only the bundled Libertinus font. The
   packaging check reports a blocker until the license field and a root
   `LICENSE` file are present in each tarball.

2. **Remove the deliberate private flags.** Both manifests still set
   `"private": true`, which makes `npm publish` refuse to publish. The flags
   were kept during local verification to prevent accidental publication
   before the license and release decision. After steps 1 and 3 are ready, the
   operator removes `"private": true` from both `package.json` files and reruns
   `blood run latech.scripts.packages.main -- --strict-release`.

3. **Confirm registry access and scope ownership.** No package has been
   published, and the npm registry returns `E404` for unscoped `latech`.
   Local npm authentication was verified, but an attempt to publish a
   placeholder `latech@0.0.0` was rejected with HTTP 403 because npm considers
   the name too similar to existing packages `batch` and `watch`. Reserving
   that exact unscoped name requires an npm support decision. An operator
   with access to the `@latech` package scope must still confirm the scope can
   be published publicly. Both manifests set
   `"publishConfig": { "access": "public" }` for the first scoped publish;
   `npm publish --access public` remains a safe explicit form.

4. **Prepare the release revision and artifacts.** Rebuild `dist/` and the
   WASM modules from the exact release commit with Blood `0.0.23`. Confirm
   version `0.1.0` is unused or bump both package versions consistently. Run
   `blood run latech.scripts.packages.main -- --strict-release` and keep its tarballs
   or `report.json` as release evidence. There is no automatic GitHub Actions
   publishing workflow or scheduled job; this project publishes from a local
   verified checkout with the operator's credentials.

5. **Publish and verify from the registry.** After the checks pass, the
   operator publishes each package from its directory, for example:

   ```sh
   (cd packages/latech-math && npm publish)
   (cd packages/latech-fast-math && npm publish)
   ```

   Then verify the public registry metadata and perform clean install/import
   checks from the registry in a fresh environment. Those post-publish steps
   require network access and credentials and are intentionally outside the
   offline local check.

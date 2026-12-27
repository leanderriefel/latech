# Release packaging

`blood run latech.scripts.release.main` packages an already-built `latech`
executable into a deterministic, self-verifying archive. It is the Blood
port of the removed `scripts/package-release.py` and uses only the Blood
workspace. It does not build the compiler, download tools, sign archives or
upload releases.

## Requirements and targets

Provide an existing binary for the requested target, a semantic version such as
`0.1.0`, a target triple and an explicit output archive path. The binary header
and architecture must match the target.

The packager extracts the archive and runs the packaged executable for
verification. Run it on the target operating system. Cross-OS packaging is
rejected because the packaged binary cannot be executed on the packaging host.

| Target triple | Platform | Archive | Executable |
| --- | --- | --- | --- |
| `x86_64-unknown-linux-gnu` | Linux x86-64 | `.tar.gz` | `latech` |
| `aarch64-unknown-linux-gnu` | Linux ARM64 | `.tar.gz` | `latech` |
| `x86_64-unknown-linux-musl` | Linux x86-64 musl | `.tar.gz` | `latech` |
| `aarch64-unknown-linux-musl` | Linux ARM64 musl | `.tar.gz` | `latech` |
| `x86_64-pc-windows-msvc` | Windows x86-64 | `.zip` | `latech.exe` |
| `aarch64-pc-windows-msvc` | Windows ARM64 | `.zip` | `latech.exe` |
| `x86_64-pc-windows-gnu` | Windows x86-64 GNU | `.zip` | `latech.exe` |
| `x86_64-apple-darwin` | macOS Intel | `.tar.gz` | `latech` |
| `aarch64-apple-darwin` | macOS Apple silicon | `.tar.gz` | `latech` |

## Package a release

Run from the repository root so the packager can compile
[`examples/project/main.tex`](../examples/project/main.tex). Build the
release CLI for the current platform or pass an existing executable to
`--binary`.

### Linux

```sh
mkdir -p target/release
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.release.main -- \
  --binary target/release/latech \
  --version 0.1.0 \
  --target x86_64-unknown-linux-gnu \
  --output dist/latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz
```

Use the matching `aarch64-unknown-linux-gnu` target on ARM64 hosts.

The archive contains the CLI, manifest and checksums. To verify the
companion language server against the extracted CLI, return to the
repository root after [manual extraction](#extract-and-check-manually)
and run the following commands at the same revision.

```sh
blood build --release latech.lsp.main -o target/release/latech-lsp
blood run latech.scripts.check_frontends.main -- --only lsp \
  --cli /tmp/latech-release/latech --lsp target/release/latech-lsp
```

### macOS

```sh
mkdir -p target/release
blood build --release latech.cli.main -o target/release/latech
blood run latech.scripts.release.main -- \
  --binary target/release/latech \
  --version 0.1.0 \
  --target aarch64-apple-darwin \
  --output dist/latech-0.1.0-aarch64-apple-darwin.tar.gz
```

Use `x86_64-apple-darwin` on Intel Macs.

### Windows PowerShell

```powershell
New-Item -ItemType Directory -Force target\release | Out-Null
blood build --release latech.cli.main -o target\release\latech.exe
blood build --release latech.scripts.release.main -o target\release\package-release.exe
.\target\release\package-release.exe `
  --binary target\release\latech.exe `
  --version 0.1.0 `
  --target x86_64-pc-windows-msvc `
  --output dist\latech-0.1.0-x86_64-pc-windows-msvc.zip
```

The ZIP contains the CLI, manifest and checksums. Build the companion
language server separately from the same revision. The following check
exercises a framed session and compares the language server's PDF to the
native CLI output.

```powershell
blood build --release latech.lsp.main -o target\release\latech-lsp.exe
blood run latech.scripts.check_frontends.main -- --only lsp `
  --cli target\release\latech.exe --lsp target\release\latech-lsp.exe
```

### Packager output

The packager prints the absolute archive path, its SHA-256 and the verified
compile output hash.

```text
packaged: /path/to/latech/dist/latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz
archive sha256: ...
verified: --help, --version 0.1.0, compile sha256: ...
```

The packager exits with status 0 after writing the verified archive. A
verification failure returns status 1 and prints the error on stderr.
Use a regular file path distinct from the binary and the project fixture.
The packager creates missing parent directories.

## Build a faster executable

The Blood port in `latech.scripts.optimized.main` preserves profile-guided
optimization for the native compiler. It builds an instrumented CLI, runs it
on example documents, merges the recorded counts, then rebuilds
`latech.cli.main` with that profile.

```sh
blood run latech.scripts.optimized.main -- \
  --texlive-root /path/to/texlive \
  --output dist/latech
```

Pass `dist/latech` to the packager as `--binary`. The command needs an LLVM
profile-data tool matching the active Clang (or pass `--llvm-profdata`) and a
TeX Live tree with the packages of its training documents. It targets the host
only. An ordinary Blood build does not use a profile. Historical measurements
are in [PERFORMANCE.md](PERFORMANCE.md).

## Archive contents

Every archive contains exactly three regular files at its root:

- `latech` or `latech.exe`, mode `0755`
- `manifest.json`, mode `0644`
- `SHA256SUMS`, mode `0644`

`manifest.json` is sorted, UTF-8 JSON:

```json
{
  "archiveFormat": "tar.gz",
  "executable": {
    "mode": "0755",
    "path": "latech",
    "sha256": "<binary sha256>",
    "size": 9753096
  },
  "name": "latech",
  "os": "linux",
  "schemaVersion": 1,
  "target": "x86_64-unknown-linux-gnu",
  "version": "0.1.0"
}
```

`SHA256SUMS` uses the standard two-space format and lists the executable and
manifest:

```text
<binary sha256>  latech
<manifest sha256>  manifest.json
```

## Determinism and atomic publication

Packaging the same binary, version and target twice with the same Blood
packager produces byte-identical archives. Manifest keys are sorted, entry
order is fixed, JSON and checksum text are UTF-8 with a final newline, tar
entries use USTAR with mode `0755`/`0644`, owner and group `0` and mtime `0`.
The gzip wrapper uses mtime `0`, OS byte `3` and compression level 9. ZIP
entries use the fixed timestamp 1980-01-01 00:00:00, Unix create system and
fixed external modes. No host paths, build timestamps or random values enter
the archive.

The packager verifies the in-memory archive and its extracted executable
before calling Blood's `std.sys.Fs.write_durable`. This writes a sibling
temporary file, flushes and closes it, then renames it over the output.
Validation and verification failures leave the existing archive untouched.

## Validation and verification

The packager checks the version string, target triple and host operating
system. It verifies the architecture in the executable's ELF, PE or 64-bit
Mach-O header and checks the binary's `--version` output against the requested
version. It rejects output paths that name a directory or alias either input.

Archive extraction refuses absolute paths, `..`, backslashes, drive prefixes,
empty or dot path components, NUL bytes, duplicate or unexpected entries,
directories, symbolic links, hard links, other non-regular entries, encrypted
zip entries and CRC errors. It writes only the expected regular files by name.

The packager verifies `SHA256SUMS` and the manifest fields, extracts the files
and checks their bytes and (on POSIX) modes. It runs the extracted binary
with `--help` and `--version`, then compiles `examples/project/main.tex`
with both the input binary and the packaged binary. Both PDFs must have the
same SHA-256 hash. Verification runs in a temporary directory that is removed
on completion.

## Extract and check manually

Linux:

```sh
mkdir -p /tmp/latech-release
tar -xzf dist/latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz -C /tmp/latech-release
cd /tmp/latech-release
sha256sum -c SHA256SUMS
./latech --version
./latech compile /path/to/document/main.tex -o /tmp/document.pdf
```

macOS:

```sh
mkdir -p /tmp/latech-release
tar -xzf dist/latech-0.1.0-aarch64-apple-darwin.tar.gz -C /tmp/latech-release
cd /tmp/latech-release
shasum -a 256 -c SHA256SUMS
./latech --version
```

Windows PowerShell:

```powershell
Expand-Archive dist\latech-0.1.0-x86_64-pc-windows-msvc.zip -DestinationPath $env:TEMP\latech-release
Set-Location $env:TEMP\latech-release
Get-Content SHA256SUMS | ForEach-Object {
  $digest, $name = $_ -split '\s+', 2
  $actual = (Get-FileHash -Algorithm SHA256 $name).Hash.ToLowerInvariant()
  if ($actual -ne $digest) { throw "Checksum mismatch: $name" }
  Write-Output "$name OK"
}
.\latech.exe --version
```

## Self-tests

`blood test scripts/src/release_tests.blood --engine native` verifies
deterministic archive round trips for all nine targets, canonical manifests,
malformed version/architecture/truncated-binary rejection, independent checksum
and manifest verification, unsafe archive entries, and preservation of existing
outputs on missing inputs, binary aliases or hard links to the fixture.
Tests cover both POSIX and Windows output paths. Default packaging also verifies an
extracted real executable with `--help`, `--version` and a compile job; that
end-to-end check requires a native release binary.

## Platform verification status

### Windows x86-64

On 2026-12-26, a native Windows build of `bcf6196f` used Blood 0.0.23
and Clang 23.1.7 for `x86_64-pc-windows-msvc`. The table records the
local verification artifacts. Rebuilding the executable can change its hash.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `latech-0.1.0-x86_64-pc-windows-msvc.zip` | 5,026,718 | `4fe8a7e261eaecb5673784736e4b26433b41f32e86013bd628bc989960e806c2` |
| `latech.exe` | 10,722,304 | `f9947d2309cba83e47ef7d0eb64fbfa44633de55b8dffdc933e3967aebdeac44` |
| Separate `latech-lsp.exe` | 7,533,056 | `79ff64e337653cf96c693108c6920a962283342ca53dec8be018f3184b4e46e3` |
| Two-page project PDF | 133,261 | `867dbc32ff8f97312571da2fb23202e9ff3e4b849e6518f4c61cafa21128e77e` |

Two invocations produced the same ZIP, one in a new relative directory and
one in an absolute directory with spaces. PowerShell extracted the ZIP into
a fresh directory. The three names, both checksums and the executable's size
and digest matched the manifest and original build. The extracted CLI
reported `latech 0.1.0`, printed help and compiled the sample to the same
PDF as the original CLI. Linux `unzip -t` independently verified the ZIP.
The packager also refused a case-only alias of a test executable and a
version mismatch. The previous executable and archive stayed intact.

The companion language server passed all seven frontend cases with the
extracted CLI, including an unsaved dependency, UTF-16 diagnostics and
clean shutdown. A separate pipe client verified both framed responses to
initialize and shutdown. Closing the client's read end while leaving its
write end open caused the server to report `BrokenPipe` and exit with
status 1 without waiting for stdin to close.

The extracted CLI passed the strict smoke suite's four compile cases
and one expected rejection. A fresh format captured from TeX Live 2026
also ran [hello](../examples/hello.tex), the [kernel article](../conformance/fixtures/kernel/article.tex),
the [research paper](../examples/research-paper/main.tex) and the
[ACM sample](../examples/lost-sample/main.tex). All five pages matched
the same-input pdfLaTeX references in Poppler layout text, MuPDF text,
page boxes, rotation and RGB at both 72 and 144 dpi. The 14 links and
nine bookmarks matched after ignoring internal IDs and rounding coordinates
to three decimals. The ACM sample's XMP parsed with `dc:source` equal to
`main.tex`. It warned that shell escape was disabled.

The [memory checker](PERFORMANCE.md#native-cli-memory-and-allocation-budgets)
ran each job five times with default limits and a stable PDF digest per job.
These peaks cover the checker's fixtures only.

| Windows profile | Passed | Peak working set (bytes) | Peak private commit (bytes) |
| --- | ---: | ---: | ---: |
| `compile` | 35/35 | 11,542,528 | 9,498,624 |
| `build --format` | 10/10 | 391,970,816 | 441,917,440 |

### Linux x86-64

On 2026-12-27, Blood 0.0.23 built the release CLI and companion language
server at [`a0778e51`](https://github.com/leanderriefel/latech/commit/a0778e51bbafc831c9961260b2d7d85052ba4df8)
for `x86_64-unknown-linux-gnu`. The [gallery and paper benchmarks](BENCHMARKS.md)
used this CLI. The archive contains only `latech`, `manifest.json` and
`SHA256SUMS`. The language server is a separate executable. The
[web runtime checks](BLOOD-SCRIPTS.md#web-build-and-package-checks) cover
the same source revision.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | 5,047,363 | `225ad0ac393c897654fe62ca49f4db2631f0c88fcd14415514bb9e7e9656939d` |
| `latech` | 10,409,168 | `b9a20c7b9fbd54087f1e375bc8550881a76a825e803ade951926b792974c3cba` |
| Separate `latech-lsp` | 7,255,128 | `6beb3bd1b48c0c62d89df147647639bd5fd45fde7f85153487abd1eea7350136` |
| Two-page project PDF | 133,261 | `867dbc32ff8f97312571da2fb23202e9ff3e4b849e6518f4c61cafa21128e77e` |

Two packaging runs produced byte-identical archives. One used a relative
path and the other used an absolute path with spaces. After extraction
with `tar`, both checksums passed. The CLI retained its recorded size,
digest and mode (0755). It printed help, reported `latech 0.1.0` and
compiled the [sample project](../examples/project/main.tex) to the same
two-page A4 PDF as the original CLI.

`blood check` passed and `blood lint` reported no findings. All 1,656
runnable native tests passed. Linux skipped five Windows tests
for format storage, framed standard I/O and Job Objects. All seven
framed language server checks passed. They covered read-only background
analysis, unsaved dependencies, output preservation on failure, UTF-16
diagnostics, completion and hover, closing an overlay and clean shutdown.
Closing the overlay restored the native CLI's PDF and journal byte for byte.

A separate session sent 13 framed messages. The server returned
`-32601` for four requests with an unknown method and `-32602` for
three requests with invalid parameters. It returned `null` for a
symbol query on an unopened document and shut down cleanly.

#### Earlier Linux runs

The previous Linux run on 2026-12-27 used Blood 0.0.23 at
[`098148b1`](https://github.com/leanderriefel/latech/commit/098148b1f8da284113a209087c99134b9063e386).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | 5,045,693 | `1870610af492da16c472f442edfe264139dbb4ef5e6866a521bc18e9583d9e96` |
| `latech` | 10,407,312 | `9471fbfb6368e173d69381b0fa7f2061c548a8df5a1c67d0093563a80ef0b334` |
| Separate `latech-lsp` | 7,253,976 | `b9c9947a7889e1ceaf5ae2b504a03ea7bee0f53ef55487d74ac30d9782eb0514` |
| Two-page project PDF | 133,261 | `867dbc32ff8f97312571da2fb23202e9ff3e4b849e6518f4c61cafa21128e77e` |

Two packaging runs produced byte-identical archives. The extracted CLI
reproduced the two-page project PDF. All 1,650 runnable native tests and
seven framed language server checks passed. Linux skipped five Windows
tests. The [paper run](../benchmarks/compiler-098148b1.md) and
[gallery](https://github.com/leanderriefel/latech/tree/5a3e97c863b051ce229d34c15bf224cac88c63a9/docs/showcase)
used that CLI.

An earlier Linux run on 2026-12-27 used Blood 0.0.23 at
[`d14ed7c3`](https://github.com/leanderriefel/latech/commit/d14ed7c3b0f77cf3d6e89851c8e366a24f24450b).

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | 5,032,841 | `c922f86eb785fa4da50a341c77b6778a115b643dd12de34068d8922ff8e8d0e6` |
| `latech` | 10,381,896 | `99b7cb70d87facbcb6a4b199b150a7b2056b8e1c301fe0498153ef540f099ca0` |
| Separate `latech-lsp` | 7,251,928 | `bfe74df1c9cb770f2106c370a4cef2137721414364b7b33f949a96a230f27ac6` |
| Two-page project PDF | 133,261 | `867dbc32ff8f97312571da2fb23202e9ff3e4b849e6518f4c61cafa21128e77e` |

Packaging to a relative path and an absolute path with spaces produced
byte-identical archives. After fresh extraction with `tar`, both checksums
passed and the CLI matched its recorded size, digest and mode (0755).
It printed help, reported `latech 0.1.0` and compiled the
[sample project](../examples/project/main.tex) to the same two-page A4
PDF as the original CLI.

All 92 runnable native tests passed across the CLI (41), language server
(38), packager (7) and frontend checks (6). Linux skipped one Windows
format storage test. All seven framed language server checks also passed.
They covered background reads, unsaved dependencies, output preservation
on failure, UTF-16 diagnostics, completion and hover, closing an overlay
and clean shutdown. Closing the overlay restored the PDF and journal
produced by the native CLI.

On 2026-12-27, Blood 0.0.23 built the release CLI and companion language
server at [`2825ac8a`](https://github.com/leanderriefel/latech/commit/2825ac8ac01330d8aabeeb46bbe2be2be2f98ea4)
for `x86_64-unknown-linux-gnu`. These hashes identify the local artifacts.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` | 5,028,451 | `4b38cbf8a2f44ec9b006aa3e5842a4ebea1b4a50fec5cf89b563213e26b514d7` |
| `latech` | 10,366,280 | `a767940513f41102fbccb0cb81fec6788e41a14b9a392b8a0b06144be73dc16f` |
| Separate `latech-lsp` | 7,233,560 | `65aae2e88b14889a473c88218818074adf23243b859029f3e3d206fcc2ffab65` |
| Two-page project PDF | 133,261 | `867dbc32ff8f97312571da2fb23202e9ff3e4b849e6518f4c61cafa21128e77e` |

Two invocations packaged the same executable to a relative path and an
absolute path with spaces. The archives matched byte for byte. Fresh
extraction with `tar` yielded only `latech`, `manifest.json` and
`SHA256SUMS`. Both checksums, the executable's mode (0755), size and
digest matched. The extracted CLI printed help, reported `latech 0.1.0`
and compiled the [sample project](../examples/project/main.tex) to
the same two-page A4 PDF as the input CLI.

All seven packager tests and all seven framed language server checks
passed. The server compiled an unsaved dependency without overwriting
it, preserved previous outputs on failure, reported UTF-16 diagnostic
positions and shut down cleanly. Once the editor closed the unsaved file,
the server produced the same PDF and journal as the extracted CLI.

On 2026-12-26 the Blood packager at `9e292311` packaged the release CLI
from `9e0a16ac` twice, once to a relative path and once to an absolute path
with spaces. Both tarballs had SHA-256
`f1ae98433100d67a7466be12751ef3aaa3ca72577c57464ead6fe68d6e6c0362`.
Fresh extraction, `sha256sum -c SHA256SUMS`, `--version` and the packager's
two-executable PDF comparison passed.

On 2026-12-25 the
release binary at `180081c820d28eba798f169f7342c1f6a0d4682cda95104c3b37a4daab4f701d`
passed all four pre-migration package-release self-tests (the packager now
lives in `latech.scripts.release.main` and has Blood tests) and produced the
deterministic archive `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` with SHA-256
`c47f7ac43a419522cbdfbd8624cad78f6443abf81b9e768b63172e48a6e88d3a`.
Extraction, `sha256sum -c SHA256SUMS`, `--version` and `--help` all succeeded.

### Remaining targets

Header validation and archive round trips cover all nine targets. Native
execution still needs verification on macOS and the other untested targets.

Public package release remains blocked on an owner-selected code license for
`@latech/math` and `@latech/fast-math`, removal of their private flags, registry
credentials, and post-publication clean-install verification; see
[PACKAGES.md](PACKAGES.md#release-blockers-and-operator-steps).

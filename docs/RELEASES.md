# Release packaging

`scripts/package-release.py` packages an already-built `latech` executable into
a deterministic, self-verifying archive. It uses only the Python 3 standard
library. It does not build the compiler, download tools, sign archives or upload
releases.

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

Build the release CLI for the current platform, then run the packager.

Linux:

```sh
cargo build -p latech-cli --release --locked
python3 scripts/package-release.py \
  --binary target/release/latech \
  --version 0.1.0 \
  --target x86_64-unknown-linux-gnu \
  --output dist/latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz
```

Use the matching `aarch64-unknown-linux-gnu` target on ARM64 hosts.

macOS:

```sh
cargo build -p latech-cli --release --locked
python3 scripts/package-release.py \
  --binary target/release/latech \
  --version 0.1.0 \
  --target aarch64-apple-darwin \
  --output dist/latech-0.1.0-aarch64-apple-darwin.tar.gz
```

Use `x86_64-apple-darwin` on Intel Macs.

Windows PowerShell:

```powershell
cargo build -p latech-cli --release --locked
python scripts\package-release.py `
  --binary target\release\latech.exe `
  --version 0.1.0 `
  --target x86_64-pc-windows-msvc `
  --output dist\latech-0.1.0-x86_64-pc-windows-msvc.zip
```

The command prints the archive path, its SHA-256 and the verified compile output
hash:

```text
packaged: dist/latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz
archive sha256: ...
verified: --help, --version 0.1.0, compile sha256: ...
```

It exits with status 0 after publishing the verified archive and status 1 with
an error on stderr otherwise. The output path must differ from the input binary
and must not be an existing directory.

## Build a faster executable

`scripts/build-optimized.py` builds the CLI with profile-guided optimization. It
builds an instrumented CLI, runs it on example documents, then builds again with
the recorded counts. It takes about eight minutes with one Cargo job.

```sh
rustup component add llvm-tools
python3 scripts/build-optimized.py \
  --texlive-root /path/to/texlive \
  --output dist/latech
```

Pass `dist/latech` to the packager as `--binary`. The script needs a TeX Live
tree with the packages of its training documents, and stops if one of them does
not build. It targets the host only. An ordinary `cargo build --release` does not
use a profile. Measurements are in [PERFORMANCE.md](PERFORMANCE.md).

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

For the same binary, version and target on the same Python and zlib versions,
the packager produces byte-identical archives. Manifest keys are sorted, entry
order is fixed, JSON and checksum text are UTF-8 with a final newline, tar
entries use USTAR with mode `0755`/`0644`, owner and group `0` and mtime `0`.
The gzip wrapper uses mtime `0`, OS byte `255` and compression level 9. Zip
entries use the fixed timestamp 1980-01-01 00:00:00, Unix create system and
fixed external modes. No host paths, build timestamps or random values enter
the archive.

The packager writes a sibling temporary file, flushes it, verifies the
extracted release, then replaces the output path atomically with `os.replace`.
If validation or verification fails, the temporary file is removed and an
existing output archive remains untouched.

## Validation and verification

Before creating the archive, the packager validates:

- the version is a semantic version string without path separators;
- the target is one of the supported triples;
- the input binary exists, is non-empty and has a matching ELF, PE or 64-bit
  Mach-O header for the target operating system and architecture;
- the target operating system matches the host;
- the input binary's `--version` output matches the requested version;
- the output path does not overwrite the input binary or target a directory.

Archive extraction refuses absolute paths, `..`, backslashes, drive prefixes,
empty or dot path components, NUL bytes, duplicate or unexpected entries,
directories, symbolic links, hard links, other non-regular entries, encrypted
zip entries and CRC errors. It writes only the expected regular files by name
instead of using `extractall`.

After extraction, the packager verifies `SHA256SUMS`, the manifest fields and
the executable mode. It then runs the extracted binary for `--help` and
`--version`, and compiles the repository fixture `examples/project/main.tex`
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

`scripts/test_package_release.py` uses temporary directories and a release
binary read-only. It tests deterministic archive bytes, manifest and checksum
contents, platform archive layout, PE/Mach-O header validation, unsafe archive
entries, tampered checksums and manifests, missing inputs, existing-output
preservation, and real help, version and compile verification.

Linux and macOS:

```sh
LATECH_RELEASE_BINARY=/path/to/latech python3 scripts/test_package_release.py -v
```

Windows PowerShell:

```powershell
$env:LATECH_RELEASE_BINARY = 'C:\path\to\latech.exe'
python scripts\test_package_release.py -v
```

Without `LATECH_RELEASE_BINARY`, the tests use
`target/release/latech` or `target/release/latech.exe` relative to the
repository root. A missing binary is an error, not a skipped test.

## Platform verification status

The Linux x86-64 archive path was packaged, extracted, checksum-verified and
executed with the existing release binary on this Linux host. On 2026-12-25 the
release binary at `180081c820d28eba798f169f7342c1f6a0d4682cda95104c3b37a4daab4f701d`
passed all four `scripts/test_package_release.py` tests and produced the
deterministic archive `latech-0.1.0-x86_64-unknown-linux-gnu.tar.gz` with SHA-256
`c47f7ac43a419522cbdfbd8624cad78f6443abf81b9e768b63172e48a6e88d3a`; extraction,
`sha256sum -c SHA256SUMS`, `--version` and `--help` all succeeded. Windows and
macOS binaries themselves were not built, packaged, extracted or executed on
this host. The tests cover Windows PE and macOS Mach-O header validation and
the zip and tar.gz archive layouts, but those checks do not establish runtime
behavior of Windows or macOS builds. Native Windows and macOS builds still
need to be packaged and verified on their respective platforms.

Public package release remains blocked on an owner-selected code license for
`@latech/math` and `@latech/fast-math`, removal of their private flags, registry
credentials, and post-publication clean-install verification; see
[PACKAGES.md](PACKAGES.md#release-blockers-and-operator-steps).

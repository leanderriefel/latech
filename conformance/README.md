# Local conformance execution

Build once, then run the quick offline contracts:

```powershell
blood build --dev latech.cli.main -o target/debug/latech
blood run latech.scripts.conformance.main -- --suite smoke --strict
blood test scripts/src/conformance/verify_conformance_tests.blood --engine native
```

No GitHub Actions job, downloads, reference TeX process or PDF renderer starts
implicitly. `--reference` explicitly enables installed oracle adapters. For
example, `--reference --reference-bin D:/texlive/2026/bin/windows` enables the
declared source execution comparisons. `--renderer <pdftoppm executable>` enables
contracts requiring rasterization. Missing required tools produce `SKIP`.

`--suite full` selects all local cases and the upstream catalog;
`--suite upstream` selects only that catalog. Both require an existing catalog
and fail before execution if it is missing. Smoke can run without a catalog or
upstream cache. Reports distinguish inventory, suite-eligible, filtered and
selected counts, including local/upstream totals and explicit scope flags.
Use `--filter <id substring>`,
`--limit <count>`, `--timeout <seconds>` and `--quiet` for bounded local runs.
`--binary` selects a prebuilt native compiler. The runner never builds silently.
Actual kernel initialization can require a larger timeout than the default
30 seconds; its resource budget remains a case-specific `max_tokens` value.

Each run owns `target/conformance/runs/<timestamp-pid>/`. Cases execute copied
workspaces, with compiler/oracle stdout, stderr, commands, PIDs, exit codes and
wall times retained. Timeouts terminate only the owned process tree. Logs are
bounded at 32 MiB per stream. `results.jsonl` preserves incremental results;
`report.json` and `summary.txt` record the final result. These wall times are
observations of named cases, not performance comparisons between engines.

## What a result proves

- `PASS` means the declared profile's semantic observations matched. A native
  PDF contract reads the actual PDF xref, embedded-font reference, CID ToUnicode
  text and page contents. Its extractor intentionally supports the native
  writer's uncompressed format, not arbitrary external PDF files.
- `REJECTED` verifies an explicit invalid-input or preservation contract and
  counts separately as robustness, never as successful compilation.
- `UNSUPPORTED` records a known or observed capability gap. Source-format
  inspection leaving character or control tokens other than spaces, groups and
  `par` is unsupported even if its CLI exits successfully. Source-format semantic
  page inspection does not prove PDF painting.
- `UNADAPTED` means an upstream file is inventoried without a reviewed executable
  contract. Inventory size is never a compatibility-pass count.
- `FAIL`, `ERROR`, `TIMEOUT` and `LIMIT` fail the command. `--strict` additionally
  fails for `UNSUPPORTED`, `UNADAPTED` and `SKIP`.

An offline pass does not claim oracle parity. Only cases with a `reference`
adapter run an oracle when `--reference` is supplied; the report retains each
actual comparison. Reference events and generated file bytes compare exactly.
The reference engine is isolated in a separate copied workspace and runs with
shell escape and automatic font generation disabled.

## Manifest version 1

`cases.json` contains `{ "version": 1, "cases": [...] }`. Paths are repository
relative. Each case declares `id`, `suite` (an array), `profile`, `path`,
`workspace` and `expect`. `id` permits only letters, digits, periods, hyphens and
underscores. Workspaces must contain the input and initialization files and
must not contain symlinks. `include_dirs` adds input roots; `managed_outputs`
declares exact source-format job artifacts. There are no arbitrary shell hooks.
`extra_files` maps repository-relative assets to new contained workspace files;
it cannot replace the case source or any other file already in that workspace.

Profiles are `native-pdf`, `source-initex` and `source-format`. The latter also
requires `init`. Optional `purpose` is `compatibility` (default), `reject`, or
`unsupported`. Contracts support:

```json
{
  "exit": 0,
  "messages": ["literal executed event"],
  "patterns": ["explicit regular expression"],
  "files": {
    "generated.aux": "exact UTF-8 output\n",
    "binary.bin": {"hex": "0001ff"},
    "unchanged.aux": {"same_as": "conformance/fixtures/state.aux"}
  },
  "pdf": {"pages": 1, "embedded_font": true, "text": ["required text"]},
  "semantic_pages": [{"width_sp": 65536, "height_sp": 65536, "depth_sp": 0, "nodes": 1}],
  "render": {"dpi": 72, "min_nonwhite_pixels": 100}
}
```

Exit is `0` or `"nonzero"`. File contracts also support `sha256`, PDF contracts
support `rules` and `sha256`, and render contracts support exact decoded
`pixel_sha256` snapshots. PDF text is required for native compatibility passes;
source execution requires actual messages, file bytes, transcripts or page
observations. Exit zero alone is insufficient.

`expect.transcript` accepts `path`, `channel: "tex-events"`, optional exact
`start`/`end` marker lines, and explicit `ignore_lines` full-line regexes. It
compares native TeX message/write event frames with the pinned transcript after
line-ending normalization. Other normalization is not implicit; full engine
banners, `show` diagnostics or l3build `.tlg` conventions require a reviewed
adapter before they can count as compatible.

An optional `reference` object declares `engine: "pdftex"` or `"pdflatex"`,
`events` (regex captures whose ordered matches must agree and be nonempty), and
`files` (byte-for-byte output comparisons). Source-format references first build
their own real format from `init`, with e-TeX enabled, then execute the job.

The optional `upstream.json` catalog uses the same envelope. Entries additionally
retain upstream/revision/license/configuration metadata. Only an explicit
`adapter` object supplies executable profile/expectation fields. Adapted source
SHA-256 values are checked before execution; `expectedSha256` is checked when
provided with `expectedfile`. A full upstream suite with no adapters is an
inventory report, not a compilation result.

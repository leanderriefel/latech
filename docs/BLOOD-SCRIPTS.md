# Local verification tools

Run these commands from the workspace root with Blood. The compiler and
editor operate independently of the verification tools. The flags
`--reference` and `--renderer` select local comparison programs for isolated
fixtures. The paired comparison command also requires an explicit
TeX Live binary directory. Only the corpus `fetch` command needs network
access.

```sh
blood build --dev latech.cli.main -o target/debug/latech
blood build --dev latech.lsp.main -o target/debug/latech-lsp
blood run latech.scripts.conformance.main -- --suite smoke --strict
blood run latech.scripts.check_frontends.main -- --only lsp
blood test scripts/src/conformance --engine native
```

For Windows, append `.exe` to executable output paths. Each table lists a
command name for `blood run latech.scripts.<name>.main -- --help` or a path
for `blood test scripts/src/conformance/<file> --engine native`.

## Commands moved to Blood

| Former script | Blood command or test | Purpose |
| --- | --- | --- |
| `inspect_dvi.py` | `inspect_dvi`, `dvi_exact_pdf` | DVI positions and a separate comparison PDF |
| `inspect_source_pdf.py` | `inspect_source_pdf` | Native source PDF structure and paint checks |
| `check-packages.py` | `packages` | Local packaging and import probes |
| `check-frontends.py` | `check_frontends` | Framed LSP sessions and Node checks of a supplied WASM build |
| `check-kernel.py` | `check_kernel` | Kernel contracts using a supplied TeX tree |
| `conformance-corpus.py` | `conformance_corpus` | Explicit fetch, offline verification and catalog generation from pinned checkouts |
| `compare-engines.py` | `compare` | [Paired warm builds](PERFORMANCE.md#reproduce-the-comparison) of pinned local examples and offline archive replay |
| `compare_oracle.py` | `compare` | Blood PDF structure, Poppler layout and full-page RGB fingerprints at 72 and 144 dpi |
| `check-allocations.py` | `check_allocations` | Measure restored-build allocation requests and bytes |
| `test_check_allocations.py` | `budgets_tests.blood -k allocation` | Allocation report and budget contracts |
| `test_check_memory.py` | `budgets_tests.blood -k memory` | Peak memory accounting and limit checks |
| `check-cross-platform.py` | `check_cross_platform` | Run the [15 local host checks](CONFORMANCE.md#cross-platform-regression-checks) |
| `test_check_cross_platform.py` | `cross_platform_tests.blood` | Host plans, report accounting and executable validation |
| `check-trip.py` | `check_trip`, `trip_filters.blood` | TRIP and e-TRIP protocol evidence, filters and transcript comparison |
| `verify_document_matrix.py` | `verify_document_matrix_tests.blood` | Check the [matrix](DOCUMENT-MATRIX.md) inventory, manifest validation, PDF comparisons, summaries, selection and strict exits |

## Checks still in transition

The Python files in this table remain available for the missing coverage.
A skipped or unsupported case cannot establish compatibility.

| Script or helper | Blood command or test | Coverage still requiring the older implementation |
| --- | --- | --- |
| `conformance.py` | `conformance` | The older process tests import this module. Blood covers local contracts, reference comparisons, PNG signatures, plain l3build and [one- to four-pass format suites](CONFORMANCE.md#running-the-format-suites-in-blood). |
| `verify_conformance.py` | `verify_conformance_tests.blood`, `l3build_tests.blood`, `raster_tests.blood` | Native process ownership tests including failed Windows Job Object assignment |
| `check-document-matrix.py` | `check_document_matrix` | Original PyMuPDF extraction and pixel baseline. Blood runs [reference jobs and full-page comparisons](DOCUMENT-MATRIX.md) with explicit local tools. |
| `showcase.py` | `showcase` | New four-engine timing runs. Use `--verify-run` for a stored run. |
| `showcase_pdf.py` | `showcase` | Live measurement with PyMuPDF. Blood can replay full structure, text layout and RGB checks with `--renderer` and `--pdftotext` and generate previews with `--preview-dir`. |
| `publish-showcase.py` | `showcase` | Independent verification of historic PyMuPDF hashes. Blood can verify and publish archived repetitions with byte changes after matching fresh observations to each recorded warmup. |
| `check-memory.py` | `check_memory` | Windows-only fallback for peak working set and private commit counters. Use Blood for Linux and macOS memory measurements. |

See [conformance](CONFORMANCE.md), [pinned corpus inputs](../conformance/UPSTREAMS.md),
[gallery refresh](showcase/README.md#refresh-locally) and [package checks](PACKAGES.md)
for tool-specific setup and evidence requirements.

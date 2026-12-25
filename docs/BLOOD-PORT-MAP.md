# Blood port map

The first shared result is a job that reads immutable inputs, emits located
diagnostics, and stages exact output bytes. The editor can use the same source
snapshots before the job can paint a page. Keep three paths distinct.

- Raw analysis returns a lossless syntax tree, symbols, and lint diagnostics.
- The article compiler consumes executed tokens and a visual font. Its
  `Document` goes to `latech.pdf.render`.
- Source execution consumes lazy TeX tokens and font metrics. It produces
  semantic shipouts. PDF painting and classic DVI serialization follow separately.

## Scope and path convention

This map compares the [Blood workspace](../workspace.blood) at `0e119c55`
with the last Rust tree at `3f0caf69`. At the Blood baseline, the package
sources contained only namespace declarations. The boundaries and assignments
are proposals for the [migration](BLOOD-MIGRATION.md). The reference defines
observable behavior. No compiler path invokes Rust or an external TeX engine.

Each file stem is relative to `crates/latech-<package>/src/`. Append `.rs` in
the reference and `.blood` in the port. Braces group siblings. For example,
`tex/{mod,boxes}` maps to `tex/mod.blood` and `tex/boxes.blood` in core.
Test stems below use the package root. Inspect the archive from Git.

```sh
git ls-tree -r --name-only 3f0caf69 -- crates/latech-{core,pdf,host,cli,lsp,wasm}/src
git show 3f0caf69:crates/latech-core/src/lib.rs
git show 3f0caf69:crates/latech-pdf/tests/fixtures/pageboxes.pdf | wc -c
```

## Package boundaries

The table gives workspace dependencies for the port. Each member
declares its own `deps` in `package.blood`. A workspace edge uses
`Dep { name: "latech-core" }`. First-party packages use
`Dep { name: "pdf", source: .Blood }`. The integrator owns shared manifests,
the lockfile, workspace grants, and core's `lib.blood`. Add dependencies only
when a consumer uses them.

| Package and namespace | Depends on | Public contract |
| --- | --- | --- |
| `latech-json` • `latech.json` | None | Bounded `parse` and `serialize`, exact number text, limits and byte offsets. |
| `latech-lsp-wire` • `latech.lsp.wire` | JSON | Frame reader and writer, envelopes, lifecycle, queue admission. |
| `latech-core` • `latech.core` | None | Shared source, font, and job types. Subnamespaces `.tex`, `.math`, `.pdf_input`, `.bibtex`, `.biblatex`, and `.article` own their operations. |
| `latech-pdf` • `latech.pdf` | Core | Article renderer, source execution and rerun policy, resource requests, PDF bytes and DVI entry point. |
| `latech-host` • `latech.host` | Core, PDF | Local provider, indexed resource lookup, observed inputs, and validated publication. |
| `latech-cli` • `latech.cli` | Core, PDF, host | Native argument parsing, drivers, exit status, stdout and stderr. |
| `latech-lsp` • `latech.lsp` | Core, PDF, host, JSON, wire | Versioned documents, requests, cancellation, and publication order. |
| `latech-wasm` • `latech.wasm` | Core, JSON, PDF for rendering | Bounded exports over a virtual project. The analysis-only entry needs no painter. |

Blood uses qualified names without imports. Use explicit `pub` for shared
types, fields, and operations. Same-namespace files can share free `priv fn`
helpers by short name. Private companion methods are file-local. Keep the
external `pdf` and `math.tex` packages behind adapters. `latech.math` is the
browser library. `latech.fast_math` remains a separate renderer.

Keep `caps: []` for core, PDF, JSON, wire and WASM. Use the generic
`P: latech.core.project.InputProvider` contract from `a7eb2da1`. Its
operations take `mut files: Self` and return owned results. Keep filesystem
effects inside the native provider.

- Use `try_load`, `try_load_source` and `try_load_read_stream` for UTF-8,
  physical and numbered reads. Return an empty option for a miss and a
  typed failure for an I/O error.
- Separate `try_load_binary` from `try_load_file_bytes` and `file_size`.
  A checksum or size query on a managed output can precede a replacement.
  Protect main, format and ordinary binary inputs from replacement.
- Resolve `managed_output_path` through the provider. Compare aliases via
  `same_output_identity`. Pass the job clock and cancellation check into
  execution. Only native drivers publish files. WASM returns staged bytes.

## Wave 1. Shared inputs and independent readers

| Core stems | Deliverable and consumers |
| --- | --- |
| `source`, `source_text`, `source/{names,expansions}`, `source/expansions/interned` | `Span`, `Origin`, `SourceMap`, `SourceRun`, `LineIndex`, traces, errors, and generated files. Preserve physical byte offsets and file-local lookup. Invalid bytes display as `^^hh`. Classic execution reads the original bytes. |
| `project`, `input_journal` | `InputSnapshot`, `MemoryFiles`, `JobClock`, and ordered request recording. Preserve misses, aliases, overlays, and prefix replay for later cache validation. |
| `lexer`, `syntax`, `syntax/{tokens,names,packages,citations,incremental}`, `lint` | `parse`, `SyntaxSnapshot`, `LintPolicy`, and `lint_with_provider`. Keep token coverage and recovery on broken input. Convert to UTF-16 at editor boundaries. |
| `tfm`, `font`, `bundled_font`, `glyph_names`, `font_math`, `variation`, `cff`, `type1`, `type1_program` | Separate `Tfm` and `ScaledTfm` byte slots from `Font`, `OwnedFont`, Type 1 programs and Unicode mapping. Expose optional MATH data, embedding permissions, glyph IDs, and metrics. |
| `font_outline`, `shaping`, `glyph_cache`, `glyph_raster`, `cover_cache` | Resolve outlines and variable instances before shaping and rasterization. Preserve GSUB clusters, GPOS offsets, coverage, and original source ranges. |

At `a7eb2da1` these wave 1 APIs are available on the integration branch.

- Use `latech.core.source.SourceText.from_bytes` for physical snapshots
  up to 16 MiB. Use `SourceMap.locate` for raw locations and
  `locate_display` for rendered diagnostics. Severity and diagnostics
  live in `latech.core.lint`.
- Use `latech.core.lexer.Lexer.new` for raw scanning and
  `latech.core.input_journal.InputJournal.record` to wrap a provider.
  `PrefixInputs.replay` validates the observed prefix.
- Reuse `latech.core.stream_memo.Memo.compress` with a bounded encoder
  supplied by the compression owner. The memo checks the raw bytes on a hit.

JSON and wire can proceed in parallel with core. Validate decoded duplicate keys with
last-value semantics, sorted emission, number lexemes, and a hard depth of 128.
Charge duplicate members before consolidation. Wire then adds `frame`,
`envelope`, `lifecycle`, and `transport`. A default frame allows 64 headers,
32 KiB total header bytes, 8 KiB per line, and a 16 MiB body.

## Wave 2. Parallel assignments

Each owner takes the listed files and their sibling Blood checks. The first
column also names the namespace below `latech.core` for core work. The native
and WASM owners take their respective package sources. Their first deliverables
can use fixed input records until the producer is ready.

| Owner | Files and prerequisites | First observable result |
| --- | --- | --- |
| TeX runtime • `tex` | `tex/{mod,characters,bindings,register_map,scoping,counts,token_lists,expansion,conditionals,primitives,expressions,dimensions,runtime,streams,diagnostics,provenance}`. Start with source and the provider. Own `TexEngine` and command dispatch. | `TexEngine.next` returns origin-bearing `TexToken` values. `scopes.tex` reports local 42, global 40, and stages the exact bytes `scope=40\n`. |
| Math • `math` | `math`, `math/{commands,text,markup,color,layout,stretch,arrow,accent}`, `math_render`, `math_raster`. Publish the command names first for the TeX bootstrap. Use executed tokens and the font API for layout. | A fraction keeps its numerator and denominator in MathML. SVG, raster, and article layout agree on glyph origins and baseline geometry. |
| PDF input • `pdf_input` | `pdf_version`, `pdf_input`, `pdf_input/{syntax,filters,xref,page,form,info}`. Start with bytes and budgets. Exchange immutable import slots with the writer. | Read a selected page with inherited resources, page boxes, rotation, and a reusable form. Reject a repeated xref row and an over-budget stream. |
| Image and compression • `raster` | `deflate`, `deflate/encoder`, `raster`, `raster_png`, `raster_png/decoder`, `raster_jpeg`, `raster_jpeg/exif`. Start with byte slices and the existing `stream_memo`. | Supply checked PNG samples or reusable encoded streams and original JPEG bytes with density. Give the importer a bounded zlib decoder. |
| Bibliography • `bibtex` | `bibtex/{mod,filenames,auxiliary,bib,log,job}`, `bibtex/bib/{syntax,index}`, `bibtex/style/{mod,syntax,builtins,names,text,output}`. Needs spans and severity. | Release `index_entries` first for LSP. Then resolve AUX, BST and BIB in memory and return BBL, log, diagnostics, messages and status. |
| BibLaTeX • `biblatex` | `biblatex/{mod,xml,control,expression,unicode,names}`. Start with BCF parsing. Join the shared database reader when available. | A minimal BCF produces deterministic BBL and BLG bytes. Preserve separate refsections, datalists and locations. |
| PDF writer | PDF `lib`, `execution`, `source`, `source_objects`, `source_graphics`, `source_images`, `truetype`, `cff`, `raster`, `raster/srgb`. Start with `SourcePasses`, object allocation, and a rule-only page. | Reordering writes leaves a pass stable. A changed file triggers a rerun. A one-page PDF has valid xref offsets and the expected rule coordinates. |
| Host | Host `lib`, `watch`, `input_journal`, `texmf`, `texmf/cache`, `publication`, `publication/{platform,transaction}`. Agree on `PdfResource` with the writer first. | `LocalFiles` resolves overlay and disk inputs in order. A conflicting or changed destination leaves previous outputs intact. |
| CLI | CLI `main`, `lib`, `transcript`, `texmf`. Needs raw analysis first, then the host provider. | `check` reports file-local diagnostics and a meaningful exit code. `initex` reproduces the scoped write in a copied workspace. |
| LSP | LSP `main`, `json`, `protocol`, `uri`, `server_transport`, `interactive`, `semantic_tokens`. Needs JSON, wire and raw snapshots. | A framed initialize, open, incremental UTF-16 edit, shutdown and exit session returns current diagnostics. Cancelled or stale work cannot publish later. |
| WASM | WASM `lib`, `lines`, `wire_number`, `analysis`. Needs JSON and raw snapshots. Preserve `latech_abi_version`, upload, output and reset exports. | Analyze UTF-8 once through JSON and once through `latech_execute_analysis_v3`. Reconstruct the same spans, UTF-16 ranges, node words and names across an edit. |

### Contracts to agree before integration

- TeX reads a character with the current catcode only on demand. A saved
  argument keeps its original categories. `TexInputMode`, `TexCodeLimits`,
  and `TexInteractionMode` are independent. Keep the 2,000,000 default job
  tokens, 64,000,000 initialization tokens, 1,024,000,000 explicit ceiling,
  depth 128 and 4,096 unproductive expansions distinct. Report unsupported
  execution at its origin. Keep independent command enums under their
  subsystem namespaces, for example `latech.core.tex.boxes.Command`.
- The math owner provides `command_names` before depending on TeX execution.
  Layout then takes `TexToken` values, the corresponding `SourceMap` and
  font, and returns a `MathBox` with pieces, rules and source runs.
- `SourceImage` includes a shipped form. A form can itself contain image
  items. Share owned IDs or arena slots across the TeX and import owners.
  Keep `PdfInput.read`, `page_count`, `page`, `PageGeometry` and
  `PdfPageImage` independent of destination object numbers. The writer
  assigns those via `ImportSlot` and preserves `ImportObjectKey` identity.
- BibTeX preserves raw spelling, repeated entries, byte spans and
  `EntryIndex.complete`. Only a single literal field gets a preview span.
  `read_aux` selects the style. Its `READ` determines the database schema.
  Preserve `min_crossrefs`, stable sort ties, and job statuses 0 for success,
  1 for native failure, 2 for bibliography errors. BibTeX's `prepare_job`
  resolver takes a reference, kind and byte limit. BibLaTeX's takes a
  reference and byte limit. Both return staged jobs. The BibTeX owner
  exposes `read_biblatex_databases` for the shared BIB grammar.
- `SourcePasses.effective` carries unchanged files forward. `stable` compares
  path identity and exact contents independent of order and origins. Use
  the default of six passes and the allowed range of two through sixteen.
  CLI and WASM share this policy. The host supplies path equality.

## Wave 3. Complete the compiler paths

The order below follows data dependencies. Several reference modules attach
methods to the same engine. Keep a single owner for its state, dispatch table,
and saved opcodes. Other owners can implement pure operations against agreed
records without editing that state.

### Core TeX

These stems are relative to core's `src/tex/`.

| Order | Files | Integration point |
| --- | --- | --- |
| 1. Complete input and expansion | `input_nesting`, `end_of_file`, `generated_input`, `pseudo_input`, `outer`, `frozen`, `raw_runs`, `intrinsics`, `callbacks`, `latex`, `parameters`, `runtime/random`, `utilities`, `utilities/md5`, `pdfmatch` | Preserve file stacks, scoped meanings, replay, and generated-file snapshots. A fast token walk must stop at side effects. Keep INITEX separate from article bootstrap definitions. |
| 2. Add recovery and tracing | `input_transcript`, `command_tracing`, `restore_trace`, `stack_diagnostics`, `error_help`, `list_diagnostics`, `list_diagnostics/{math,paragraph}` | Attach traces, recovered errors and messages to the same source map. The list printers depend on the node types below. |
| 3. Pack TFM boxes | `fonts`, `fonts/microtype`, `boxes`, `indexed`, `leaders`, `text_runs`, `text_accent`, `reconstitution`, `alignments`, `alignment_tails` | Resolve font instances and register queries, then ligatures, kerns, glue, alignments, and box lists. Keep geometry in integer scaled points, 65,536 per TeX point. |
| 4. Build lists and pages | `math_execution`, `math_list`, `display_math`, `hyphenation`, `paragraph_hyphenation`, `line_break`, `paragraph`, `paragraph/{expansion,penalties,protrusion}`, `vertical_break`, `page_break`, `insertions`, `marks`, `page`, `page/direction` | Source math uses TFM families and two list passes. Preserve integer mu spacing and delimiter selection. Build paragraphs, apply break costs, and run the output routine. |
| 5. Ship pages | `specials`, `images`, `pdf_output`, `pdf_fonts`, `pdf_glyphs`, `pdf_savepos`, `pdf_graphics`, `pdf_graphics/{color,literal}`, `pdf_links`, `pdf_links/layout`, `pdf_objects`, `pdf_catalog`, `shipout` | Consume core PDF input and raster records. Produce `ShippedPage`, `ShippedItem`, forms, marks, specials, font snapshots, and output settings. Core `dvi` serializes pages with TFM identities and raw specials. |
| 6. Save and resume | `format`, `format_io`, `format_io/opcodes`, `format/envelope`, `format/persist`, `preamble`, `format/persist/checkpoint` | Start in-memory capture at `\dump` once the first commands work. Complete persistence as each state family stabilizes. Check independent jobs, their clocks, and one-time hooks before allowing warm replay. |

The [format contract](NATIVE-FORMAT.md#wire-format-and-compatibility) uses
little-endian fields, graph IDs, stable opcodes and a producer stamp.
`LTFMT` writes version 6 with profile 3 for new captures. Versions 4 and 5
have separate validation rules. Replay profile 2 needs explicit upgrade.
Preserve the 256 MiB encoded and 512 MiB decoded allocation ceilings.
`LTCHK` version 5 is a separate 96 MiB continuation with live cursor,
clock and charged work. The integrator needs a Blood producer identity in
place of the reference's core `build.rs`. Validate format compatibility
before replaying a persistent cache entry.

### Article and PDF

1. **Article layout.** Core `tex/plain_math` and
   `tex/plain_math/{bootstrap,macros}` may shortcut only expressions that
   return the same tokens, names and origins as the engine. Fall back to
   execution for assignments and uncertain macros. Core `content`,
   `article_parse`, `article`, and `tex_box_render` belong together.
   `compile_with_provider` and `compile_with_cancellation` return a
   `Document` with pages, lines, runs and rules. Both layout paths need
   `article_parse.push_run`. Divide packed box dimensions by
   `65536 * base_size_pt` at painting. Preserve U+FFFC for empty boxes,
   leader positions and ligature ranges. Reject a mismatched paint font.
2. **PDF dictionaries.** Core `pdf_input/{objects,catalog,links,annotations,threads}`,
   `pdf_input/objects/catalog`, and `pdf_input/catalog/ocg` validate typed
   dictionaries for TeX commands as well as output. Preserve ordered entries,
   duplicate keys where permitted, reference identities, and version requirements.
3. **Source rendering.** In PDF `execution`, `execute_source` drains the
   engine, diagnoses leftover document output, then moves pages and the source
   map into `SourceExecution`. Keep the originating engine alive for
   `prepare_render_data` or `render_dvi`. Diagnostics can skip font discovery.
   PDF `paint`, `paint/{font_map,ams,computer_modern,bitmap,pk,virtual_fonts}`,
   and `paint/virtual_fonts/packet` resolve only the used slots and expansions.
   `paint_source` asks the provider for explicit, local-or-indexed, or indexed
   resources. PDF `source` and `source/{bitmap,color,links}` paint the lists.
   Apply magnification and convert scaled points to PDF points using
   `7200 / (7227 * 65536)`. In DVI mode, reject PDF objects, page
   dictionaries and shipped PDF forms before calling `serialize_dvi`.
4. **Specials.** PDF `dvips`, `dvips/{color,eps}`, `postscript`,
   `postscript/{device,graphics,pdfmark}`, `postscript/pdfmark/{forms,oc,structure}`,
   and `postscript/pdfmark/structure/{associated_files,class_map,number_tree}`
   interpret the bounded backend language. PDF `pdfmark`,
   `pdfmark/{catalog,date,forms,oc,outline,structure,text,threads}`, and
   `pdfmark/structure/{associated_files,class_map,id_tree,namespaces,number_tree,postscript_forms,roles}`
   emit the corresponding objects. Unsupported specials need explicit diagnostics.

## Wave 4. Integrate the drivers

| Package | Remaining stems in dependency order | End-to-end behavior |
| --- | --- | --- |
| Host | `bibtex/{mod,lookup,files}`, `biblatex` after both core resolvers | Use the same overlays and indexed trees for bibliography and compilation. Observe every pass. Validate all protected inputs, destinations, and aliases before publishing any batch. |
| CLI | `font_input`, `font_metrics`, `font_glyph`, `type1_glyph`, `bibtex`, `biber`, then `native_format`, `native_format/replay`, `source`, `source/{passes,build}` | Keep `compile` on the article path. Compare `run-format`, `source-pdf`, and `source-dvi` on the same job. Stock `build` captures the kernel outside the project, uses in-memory intermediates and honors an existing BBL unless explicitly rebuilt. |
| CLI cache | `source/auxiliary_cache` and `source/auxiliary_cache/{checkpoint,observations,rehearsal,result,sha256,store}` | Enable only after cold jobs agree. A changed input, earlier miss, alias, or managed write must invalidate replay when the result changes. |
| LSP | `project`, `project/{labels,citations}`, `project/citations/{database,requests}`, `workspace`, `workspace/index`, then `compiler`, `source_profile`, `commands` | Resolve definitions, references, citations and workspace symbols with open-file precedence. Automatic analysis keeps the latest job per URI. Recheck generation and cancellation at admission. Publish `latech.compile` through the host transaction. |
| WASM | `messages`, `engine`, `source_pdf`, `source_pdf/{files,capture,passes,warm}` | Preserve analysis-only, math, and full-engine behavior. Use `MemoryFiles` and byte ranges for virtual resources. Retain font and format handles, validate release and reset, and compare fresh and warm jobs with the native result. |

## Where Blood can replace reference code

These decisions target Blood `v0.0.23`. A temporary `blood pkg lock` resolved
the first-party packages to `f3fc22cb`. Recheck signatures from a package
that declares the dependency. A development checkout can differ from the
release. Dotted package names `math.tex` and `ui.web` live under
`pkg/math/tex` and `pkg/ui/web`.

### Bytes, analysis and execution

| Reference area | Reuse | Behavior the adapter must retain |
| --- | --- | --- |
| Source and syntax | `std.bytes.Bytes`, `std.bytes.validate_utf8`, `std.text.from_utf8_slice` | Keep `[u8]` until UTF-8 is required. Preserve half-open byte spans, CR/LF/CRLF and zero-based UTF-16 columns. Reject positions inside scalars. `syntax.start` and `syntax.next` color a line. They cannot provide TeX tokens, syntax recovery, symbol scopes or catcodes. |
| JSON | `std.json.Cursor.new(bytes)` and `std.json.Doc.parse_bytes` for inspection, `std.json.decode<T>` for closed schemas | Retain number bytes including `-0`, decoded key equality, bounded writes and transport-specific limits. Check before constructing a full DOM. |
| Fonts, PK, VF, DVI, formats | `binfmt.span(bytes, at, len)`, `binfmt.u16_be`, `binfmt.u32_be`, `std.bytes.Bytes.push_u32_le` | Handle `None` with the original field and offset. Write DVI big-endian and LTFMT little-endian. Keep format-specific table, checksum, character-slot and offset validators. |
| Dimensions, glue and PDF numbers | `std.u64.mul_wide`, `std.u64.div_rem_wide` | Apply sign and rounding separately, including negative extremes and overflow. TFM fix words have 20 fractional bits. PDF decimal rounding uses ties to even. `math.Mat3.mul(a, b)` applies `b` first using column-major `f32`. Preserve the source renderer's `f64` geometry. |
| Utility digests and cache | `std.crypto.md5(bytes)`, `std.crypto.sha256(bytes)` | TeX MD5 takes classic bytes or UTF-8 before the first NUL in Unicode mode. Keep uppercase hex tokens and file observations. The format envelope uses MurmurHash3_x64_128 with seed zero and little-endian lanes. |
| TeX `pdfmatch` | `regex.Matcher.compile` with `.PosixEre`, byte mode and `longest: true` for evaluated cases | A probe of `(a\|ab)` on `ab` gave end 2 from `find_bytes_at` and end 1 from `captures(...).get(1)`. POSIX capture precedence and backreferences need a compatibility path. Preserve the subcount including slot 0, NUL cutoffs, and the previous match after an invalid pattern warns and returns −1. |

### Fonts, math and bibliography

- **Math.** Try `math.tex.parse_bytes` on UTF-8 and
  `math.tex.layout(doc, options, metrics)` or `typeset_with` with a
  `MathMetrics` adapter. `typeset` uses normalized fallback metrics.
  `expand_macros` is standalone. The package limits of 16,384 input bytes,
  8,192 tokens, and 4,096 placed items differ from Latech's 262,144 executed
  math tokens. Its y-up point placements lack expansion origins. Retain the
  Latech token path, em-based runs, semantic markup and outline renderer.
  Confirm the symbol table and colors separately. CSS green is `#008000`
  and xcolor green is `#00ff00`.
- **Font selection.** `math.tex.parse_font` returned `MissingTable` at
  offset 0 for both `assets/fonts/LibertinusSerif-Regular.ttf` and
  `conformance/fixtures/cff/lmroman10-regular.otf`. Latech allows fonts
  without MATH. Use the package only for suitable MATH fonts after comparing
  glyph metrics, assemblies and variant selection. Keep the general SFNT,
  CFF, Type 1 and TFM readers.
- **BibLaTeX.** Feed `xml.Scanner.try_push`, call `finish` and drain
  `next`. Copy needed token data before another feed. Match element names
  by local name. BibLaTeX 3.21 selects BBL 3.3. Preserve the 16 MiB input,
  depth 128 and 200,000 node limits in the adapter.
  `regex.compile_pcre` with `try_captures_at` reports `MatchLimitExceeded`
  separately from a miss. Preserve Unicode iteration, global zero-width
  matches, replacement case controls, source-map captures and precise
  unsupported-expression errors. The BibTeX style interpreter, names, sort
  rules and crossrefs still belong to Latech.

### PDF and images

- **Object reading.** Begin with `pdf.parse_doc(data)`,
  `pdf.collect_pages_strict(data, mut doc)`, and `pdf.check_doc(data, mut doc)`.
  Keep both input bytes and the document's object-stream buffer alive for
  `get_obj`, `resolve_obj` and arena spans. Verify PDF 1.0–1.7 and 2.0
  independently of the package's advertised 1.4–1.7 range. Reject encryption
  and external stream sources. Support Media, Crop, Bleed, Trim and Art boxes.
  Validate xref updates, generation numbers and duplicate rows before import.
- **Accounting.** Cap at 262,144 xref entries, 1,024 sections, 65,536 pages
  and 16 MiB per decoded stream. Charge object input, retained structure
  and decoded bytes against three independent 64 MiB job limits. Expanded
  objects get 128 MiB. The package allows an xref size of 2,000,000
  and only 128 sections in a chain. Keep a bounded reader wherever these
  requirements cannot be enforced before allocation.
- **Filters.** `pdf.decode_stream_with_dict(main, arena, objstm, dict_id, raw, limit)`
  handles Flate, PNG/TIFF predictors and ASCIIHex. Preserve opaque encoded
  streams only where permitted. `std.compress.deflate.inflate_zlib` accepts
  output and block limits. Use `inflate_zlib_consumed_into` and verify the
  consumed length when trailing data matters. Validate levels before
  `deflate_zlib_level` clamps them. Compare decoded contents first, then
  verify encoded bytes for deterministic output and stream reuse.
- **Writing.** `pdf.Writer.new`, `pdf.append_doc_pages`, and `pdf.finish_pdf`
  can split and merge fixtures. They renumber objects, prune links and write
  PDF 1.7. Latech must still generate content, embed and subset fonts, emit
  ToUnicode maps, resolve forward references, transform links, and respect
  the requested PDF version.
- **Raster I/O.** Use `image.inspect` with tight `image.Caps` and
  `std.hash.crc32`. Source PNG and JPEG have 16,384-pixel side and
  8,388,608-pixel area limits. The core PNG output path has a separate
  4,096-side and 4,194,304-area limit. `image.decode` normalizes to RGBA8.
  Preserve packed and 16-bit samples, ICC, density, transparency, compressed
  IDAT reuse, and original JPEG bytes including CMYK and EXIF metadata.
  `image.png_encode` and `image.diff` help verify rendered output.

### Drivers and tooling

- **Host and CLI.** `std.sys.Fs.read_regular_bounded` follows symlinks.
  Its `_nofollow` variant rejects one at the final component. Combine
  `lstat`, `std.path.resolve` and file IDs where available. `write_atomic`
  replaces one destination. Retain batch staging, alias checks, rollback
  and platform semantics. Feed `std.os.args_bytes()` to `cli.parse_bytes`
  with `std.path.OsPath` or `cli.RawOperand` where native bytes matter.
  Check help and exit status against the CLI contract.
- **LSP.** Read and write byte frames through `std.sys.Stdio`. Use a
  cancellation token plus a generation check before publishing. Retain
  the 128-open-document, 32 MiB individual and 64 MiB total limits.
- **WASM.** Reserve `ffi: Ffi { symbols: ["latech_*"] }` for exported
  symbols. A temporary `caps: []` package with only
  `@export("latech_abi_version")` built for `wasm32-unknown-unknown`.
  It returned 1 and had zero imports. Check every real artifact again.
  Keep the 1 MiB request, 32 MiB response, 64 MiB source upload, 96 MiB
  format and 128 MiB decoded format limits separate. Reacquire memory after
  growth and copy output before reset. Decide how to partition analysis,
  math and engine exports. At `a7eb2da1` the routes in `scripts/src/web.blood`
  expect `latech_analysis.wasm`, `latech_math.wasm` and `latech_wasm.wasm`
  alongside a separate adapter.
- **Workbench.** `ui.web.Surface.open` and `step` target `ui.App`.
  A temporary `ui.web` dependency failed to lock without a workspace grant
  for transitive `ui` FFI (13 C sources and 21 libraries) and callback
  `blood_ui_live_relayout_cb`.
  Decide whether to isolate that dependency in the Workbench. Keep the
  compiler independent and verify browser event and DOM glue separately.
- **Fixture tooling.** Use `zip.Archive.from_bytes_with` then `bytes` to
  force member decoding and CRC validation. For tarballs, bound
  `std.compress.gzip.decompress`, use `tar.Options.extract()`, walk
  `tar.Reader.next`, and require `expect_end`. Preserve upstream pins and
  licenses. Keep `verify.compare` in `test_deps` for differential checks
  such as incremental versus full analysis. Use `std.sys.MemFs` for
  controlled I/O and real directories for file identity and publication.

## Verification

Run the following from the workspace root. At `0e119c55`, `check` and
`lint` succeeded. Both test commands reported zero matching tests and exited
2. A bare `blood build` exited 2 because the workspace root has no package.

```sh
blood --version
blood check
blood test --list
blood test
blood lint
blood map --sig 'std.compress.deflate.*'
blood show --sig std.sys.Fs.write_atomic
```

The next checkpoint was a complete export of `a7eb2da1`, including benchmark
and web fixtures. `blood check` and `blood lint` passed. The two test commands
below ran 37/37 workspace checks and the same 25/25 core checks in isolation.
The benchmark tool also built. This checkpoint covers source, input, lexer,
memo and tooling behavior. The compiler and language server still need their
own executable checks.

```sh
BLOOD_NO_VERDICT_CACHE=1 blood test
BLOOD_NO_VERDICT_CACHE=1 blood test crates/latech-core/src/{source_tests,provenance_tests,input_extensions_tests,input_journal_tests,lexer,stream_memo}.blood
mkdir -p target
blood build latech.scripts.benchmarks.main -o target/benchmarks
```

Once entry points exist, build by qualified function for executables and
package name for the WASM library. These are proposed targets. The
`a7eb2da1` checkpoint lacked both main functions and WASM exports.

```sh
mkdir -p target
blood build latech.cli.main -o target/latech
blood build latech.lsp.main -o target/latech-lsp
blood build latech-wasm --emit cdylib --target wasm32-unknown-unknown -o target/latech_wasm.wasm
target/latech check examples/hello.tex
target/latech compile examples/hello.tex -o target/hello.pdf
target/latech run-format examples/format/init.tex examples/format/pages.tex
```

Run jobs with managed writes in a fresh copy of the manifest's workspace.
For example, run `latech initex scopes.tex` beside the copied input.
For every owner, report the exact focused `blood test` file, selected and
passed counts, manual command, input revision, output comparison and
remaining unsupported cases. Repeat the workspace checks after integration.

### Acceptance fixtures

The reference includes inline checks alongside the implementations.
Start with core `src/syntax/tests`, `src/cff/tests`, `src/raster_png/tests`,
`src/raster_jpeg/tests` and PDF `src/raster/tests` for malformed inputs
and boundary values. The following cases exercise the connections between
modules.

| Stage | Existing input and expected behavior | Additional reference checks at `3f0caf69` |
| --- | --- | --- |
| Analysis | [Editor project](../conformance/fixtures/editor/main.tex) and [diagnostic cases](../conformance/diagnostics.json). Compare raw tokens, symbols and ordered diagnostics before and after edits, including CRLF and non-BMP text. | Core `tests/{raw_syntax,provenance,citations}`, LSP `src/project/tests`, `src/semantic_tokens`, `src/interactive`. |
| TeX | [Scopes](../conformance/fixtures/scopes.tex) and [smoke cases](../conformance/cases.json). Capture [init](../examples/format/init.tex), then run [pages](../examples/format/pages.tex) and verify two semantic pages. | Core `tests/{input_scanning,macro_arguments,managed_outputs,shipout,preamble_checkpoint}` and `src/tex/format/envelope/tests`. |
| Fonts and math | [Source fractions](../examples/source-math/fractions.tex), [Type 1](../conformance/fixtures/type1/cmr10.pfb) and [CFF](../conformance/fixtures/cff/lmroman10-regular.otf). Compare advances, variant selection, MathML, SVG bounds and pixel coverage. | Core `tests/{font_metrics,variable_fonts,article_gsub,math_fractions,math_spacing,math_rendering}`. |
| Shipout and PDF | [Layout](../conformance/fixtures/shipout/layout.expected.json) and `layout.expected.tsv` give exact item order and scaled points. Compare annotation rectangles with `transformed_links.expected.tsv` and `fitr.expected.tsv` in the same directory. | Core `src/pdf_input/tests`, PDF `tests/{source_passes,tex_graphics,pdf_transformed_links}`. |
| Bibliography | [Article](../examples/source-bibliography/article.tex), adjacent `refs.bib`, and an indexed `plain.bst`. For BCF use `BIBER_BCF` and `BIBER_BIB` from the [browser parity inputs](../packages/latech-math/test/parity.mjs). Check warnings, exact outputs and stale BBL handling. | Core `src/bibtex/job` and `src/biblatex/mod`, CLI `tests/biblatex`. |
| Native jobs | [Hello](../examples/hello.tex) and [article](../examples/article.tex) require one and two pages with embedded fonts and searchable text. The [research paper](../examples/research-paper/main.tex) requires two letter pages, seven links and three bookmarks per the [matrix](../conformance/document-matrix.json). | Host `tests/input_journal`, CLI `tests/build_cache`. Repeat cold, warm and after changing an included source. |
| Editor and browser | Replay a real Content-Length-framed LSP session. Compare WASM results to the same native snapshots and [WASM contract](../conformance/check-wasm.mjs). Check stale names, cancellation, buffer growth and handle reuse. | LSP `src/main`, WASM `src/{analysis,engine,source_pdf}`. |

### Package probes against existing output

A temporary Blood program called the strict page collector and checker above,
then `pdf.extract_all_text`. All seven inputs passed structural checks.

| Input | Pages | Objects | Extraction |
| --- | ---: | ---: | --- |
| Archived PDF `tests/fixtures/grouped.pdf` | 1 | 5 | 14 raw bytes |
| Archived PDF `tests/fixtures/pageboxes.pdf` | 1 | 4 | 1 raw byte |
| Archived PDF `tests/fixtures/version17.pdf` | 1 | 5 | 13 raw bytes |
| [Charging curve](showcase/charging-curve/latech.pdf) | 1 | 43 | Unsupported ToUnicode |
| [Charging slides](showcase/charging-slides/latech.pdf) | 5 | 150 | Unsupported ToUnicode |
| [Lost sample](showcase/lost-sample/latech.pdf) | 1 | 66 | Unsupported ToUnicode |
| [Thermal ring](showcase/thermal-ring/latech.pdf) | 2 | 89 | Unsupported ToUnicode |

Inspecting before and after `image.decode` and `image.png_encode` preserved
opaque RGB headers for the archived PDF `tests/fixtures/pixel.png` (1×1)
and the [matrix image](../conformance/fixtures/document-matrix/pixel.png)
(16×8). Pixel parity and byte equality remain open.

Before claiming compiler parity, independently extract text, render pages,
inspect links and compare the required geometry. Exercise the
[kernel](../conformance/kernel.json), [upstream cases](../conformance/upstream.json)
and [pinned revisions](../conformance/upstreams.lock.json) locally. Apply the
[conformance result rules](../conformance/README.md#what-a-result-proves).
Report raw scans, expected rejections, unsupported, unadapted and skipped
cases separately from compiler passes. Time cold setup, warm jobs and edits
only after comparing equivalent outputs.

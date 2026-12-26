# Latech and TexLab on five LaTeX workspaces

Latech completed the scripted editor session sooner in **99 of 100 pairs**.
Its median session times ranged from 4.76 to 6.77 ms across the five
workspaces, compared with 6.62 to 11.71 ms for TexLab 5.25.1.
Latech returned the first diagnostic sooner in every pair and the edited
diagnostic sooner in 97. TexLab initialized sooner in 76 pairs, returned
document symbols sooner in 77 of 80, and returned workspace symbols sooner
in 75 of 80. Latech used 280–528 KiB more median peak memory per project.

These are client-observed latencies for short, single-core sessions with
warm filesystem caches, fresh processes and no external TeX tools. The
client requested a zero diagnostic delay. The [measured samples](lsp-texlab-6fb2159e.json)
contain the paired operations and process counters. The [separate defaults
control](lsp-texlab-6fb2159e-defaults.json) includes TeX discovery and
diagnostic scheduling and is excluded from all scores below.

## Session cost

Each cell gives the median from 20 fresh processes. Wall time includes
startup, all requests, an edit and repair, client checks, shutdown and
observing exit. Parentheses give the minimum and maximum. CPU is the median
of each process's combined user and system time. RSS is the median of the
peak resident sizes. A win means strictly less wall time within the same pair.

| Workspace | Latech wall ms | TexLab wall ms | Latech CPU ms | TexLab CPU ms | Latech RSS KiB | TexLab RSS KiB | TexLab / Latech wall | Latech wins |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| lost-sample | 5.359 (3.968–7.316) | 7.740 (5.928–307.824) | 4.306 | 6.691 | 8,340 | 8,014 | 1.44× | 20/20 |
| thermal-ring | 6.108 (5.168–9.500) | 9.821 (7.525–13.361) | 5.196 | 8.639 | 8,708 | 8,180 | 1.61× | 20/20 |
| charging-curve | 4.761 (4.053–7.386) | 6.702 (5.386–8.903) | 3.959 | 5.987 | 8,270 | 7,936 | 1.41× | 19/20 |
| research-paper | 6.774 (5.955–7.983) | 11.711 (8.409–12.878) | 5.825 | 10.382 | 8,408 | 8,050 | 1.73× | 20/20 |
| charging-slides | 4.836 (3.545–6.191) | 6.622 (4.874–8.381) | 3.716 | 5.867 | 7,964 | 7,684 | 1.37× | 20/20 |

The Linux client read storage counters from each exited child's
`/proc/<pid>/io` before reaping it with `wait4`. All 200 scored processes
reported zero physical read bytes, write bytes and major faults. They still
read cached files and exchanged messages through pipes. There were 36,480
minor faults for Latech and 35,767 for TexLab. Session wall time includes
the final exit check with a 100 μs polling interval. The individual requests
finish timing before that check. CPU, storage and RSS apply to whole server
sessions and exclude the benchmark client.

## Requests and checks

The [Blood client](../scripts/src/conformance/lsp_bench.blood) used
Content-Length framed JSON-RPC over stdio. Each pair used separate, identical
copies of the complete example directory, fresh private home directories,
`LC_ALL=C`, `TZ=UTC` and an empty directory for each server's `PATH`.
Both received the same capabilities and configuration notification with
`texlab.diagnosticsDelay` set to zero. The test exercised source analysis
without a compile command, format profile or build-on-save.

1. **Launch and initialize** starts before spawning the server and stops
   after parsing the matching initialize response. Both servers had to
   advertise incremental sync, hover, definition, symbols and completion.
2. **Open diagnostics** starts when sending the prepared `didOpen` frame.
   The unsaved buffer has one extra closing brace on its own line just
   before `\end{document}`. The client waits for the correct URI, error
   severity, brace diagnostic code and message, and exact single-character
   range. This measures the first open after initialization.
3. **Incremental edit diagnostics** inserts two spaces at the start of
   that line using a ranged `didChange`. The client requires the error to
   move from column 0 to 2, which rejects duplicate unversioned TexLab
   notifications. It checks document versions where supplied and requires
   them from Latech. Another ranged edit restores the exact source. A
   publication with no errors for the root is required before proceeding.
   Only the session total includes the repair.
4. **Interactive requests** run serially in the order shown below. The client
   times framing, writing and reading through the parsed matching response.
   It checks the response after stopping the clock. Hover and completion
   must cover the exact reference token in UTF-16. The cursor is three
   characters into an existing key. Completion must propose that key and
   the corresponding replacement edit. Definition must cover the declared
   key in the correct file. Document and workspace symbols must identify
   the expected section and cover its title. Workspace results must also
   point to the correct URI.

| Example | Main bytes | Reference key | Definition file | Workspace query | Required section |
| --- | ---: | --- | --- | --- | --- |
| [lost-sample](../examples/lost-sample/main.tex) | 3,375 | `sec:reconstruction` | main.tex | Reconstruction | Reconstruction |
| [thermal-ring](../examples/thermal-ring/main.tex) | 5,953 | `fig:ring` | main.tex | thermal | A closed thermal path |
| [charging-curve](../examples/charging-curve/main.tex) | 1,067 | `fig:charging` | main.tex | Charging | Charging an RC circuit |
| [research-paper](../examples/research-paper/main.tex) | 1,370 | `fig:lines` | [sections/results.tex](../examples/research-paper/sections/results.tex) | Reproducing | Reproducing the measurements |
| [charging-slides](../examples/charging-slides/main.tex) | 1,139 | — | — | — | — |

The Beamer slides have no shared section or `\ref` target. Only launch,
open and edit latency are scored there. The other four projects have
different response shapes. Latech hover gives the key and definition
line, while TexLab gives the section title or figure caption. TexLab
definitions can span an enclosing figure or section. On thermal-ring,
Latech returned ten top-level document symbols and TexLab returned four
with nested entries. These comparisons test the same navigation task.
They do not establish equal payloads, identical feature coverage or speed
on larger projects.

The client checked shutdown, exit status and stderr. An independent pass
through the saved messages and project copies found **zero failures** in
the 220 primary sessions and 80 control sessions, including warmups.
It checked the response IDs, nonempty query results, diagnostic movement,
successful repair and unchanged project bytes. No retries or samples were
discarded. The [validation code](../scripts/src/conformance/lsp_bench_inputs.blood)
and [negative cases](../scripts/src/conformance/lsp_bench_tests.blood)
cover missing and stale answers.

## Per-operation latency

Values are milliseconds, median (minimum–maximum). Ratios divide the
TexLab median by the Latech median before rounding. Values above 1 favor
Latech. Wins use the paired samples in chronological order. The effect of
scheduling and JSON processing can be substantial for sub-millisecond
requests. Small gaps with overlapping ranges are descriptive.

| Workspace · operation | Latech ms | TexLab ms | TexLab / Latech | Latech wins |
| --- | ---: | ---: | ---: | ---: |
| lost-sample · Launch and initialize | 2.332 (1.760–3.018) | 2.010 (1.528–3.030) | 0.86× | 4/20 |
| lost-sample · Open diagnostics | 0.557 (0.398–1.255) | 2.341 (1.412–301.148) | 4.20× | 20/20 |
| lost-sample · Incremental edit diagnostics | 0.314 (0.290–1.039) | 0.858 (0.754–1.451) | 2.73× | 19/20 |
| lost-sample · textDocument/hover | 0.084 (0.071–0.125) | 0.103 (0.089–0.173) | 1.23× | 17/20 |
| lost-sample · textDocument/definition | 0.060 (0.046–0.122) | 0.089 (0.075–0.148) | 1.47× | 18/20 |
| lost-sample · textDocument/documentSymbol | 0.355 (0.304–0.488) | 0.167 (0.147–0.581) | 0.47× | 1/20 |
| lost-sample · workspace/symbol | 0.191 (0.154–0.316) | 0.135 (0.097–0.262) | 0.70× | 1/20 |
| lost-sample · textDocument/completion | 0.071 (0.061–0.140) | 0.162 (0.129–0.589) | 2.26× | 19/20 |
| thermal-ring · Launch and initialize | 2.379 (1.846–3.947) | 2.120 (1.630–3.047) | 0.89× | 7/20 |
| thermal-ring · Open diagnostics | 0.751 (0.594–1.345) | 3.409 (2.186–5.198) | 4.54× | 20/20 |
| thermal-ring · Incremental edit diagnostics | 0.565 (0.484–1.056) | 1.176 (1.010–1.852) | 2.08× | 20/20 |
| thermal-ring · textDocument/hover | 0.081 (0.072–0.150) | 0.158 (0.115–0.200) | 1.96× | 19/20 |
| thermal-ring · textDocument/definition | 0.052 (0.045–0.113) | 0.087 (0.071–0.141) | 1.67× | 19/20 |
| thermal-ring · textDocument/documentSymbol | 0.494 (0.445–1.228) | 0.243 (0.200–0.651) | 0.49× | 1/20 |
| thermal-ring · workspace/symbol | 0.197 (0.170–0.298) | 0.169 (0.152–0.290) | 0.86× | 3/20 |
| thermal-ring · textDocument/completion | 0.064 (0.058–0.106) | 0.184 (0.135–0.602) | 2.88× | 20/20 |
| charging-curve · Launch and initialize | 2.261 (1.911–4.046) | 2.012 (1.561–3.262) | 0.89× | 4/20 |
| charging-curve · Open diagnostics | 0.421 (0.295–0.809) | 2.109 (1.325–2.903) | 5.00× | 20/20 |
| charging-curve · Incremental edit diagnostics | 0.277 (0.216–0.510) | 0.747 (0.639–1.412) | 2.70× | 20/20 |
| charging-curve · textDocument/hover | 0.085 (0.061–0.127) | 0.097 (0.087–0.213) | 1.13× | 18/20 |
| charging-curve · textDocument/definition | 0.059 (0.044–0.148) | 0.087 (0.070–0.150) | 1.47× | 18/20 |
| charging-curve · textDocument/documentSymbol | 0.182 (0.151–0.753) | 0.118 (0.085–0.155) | 0.65× | 1/20 |
| charging-curve · workspace/symbol | 0.184 (0.140–0.663) | 0.090 (0.075–0.130) | 0.49× | 0/20 |
| charging-curve · textDocument/completion | 0.063 (0.054–0.103) | 0.137 (0.111–0.596) | 2.19× | 20/20 |
| research-paper · Launch and initialize | 2.323 (1.953–2.967) | 2.040 (1.524–2.595) | 0.88× | 5/20 |
| research-paper · Open diagnostics | 1.132 (0.740–1.927) | 5.107 (3.228–6.006) | 4.51× | 20/20 |
| research-paper · Incremental edit diagnostics | 0.752 (0.644–1.471) | 1.214 (1.000–1.681) | 1.61× | 18/20 |
| research-paper · textDocument/hover | 0.093 (0.073–0.139) | 0.166 (0.102–0.353) | 1.78× | 20/20 |
| research-paper · textDocument/definition | 0.073 (0.048–0.131) | 0.098 (0.070–0.195) | 1.34× | 16/20 |
| research-paper · textDocument/documentSymbol | 0.247 (0.187–0.321) | 0.121 (0.092–0.218) | 0.49× | 0/20 |
| research-paper · workspace/symbol | 0.374 (0.316–0.502) | 0.143 (0.117–0.624) | 0.38× | 1/20 |
| research-paper · textDocument/completion | 0.075 (0.060–0.127) | 0.160 (0.127–0.675) | 2.11× | 20/20 |
| charging-slides · Launch and initialize | 2.403 (1.998–4.006) | 2.116 (1.639–3.030) | 0.88× | 4/20 |
| charging-slides · Open diagnostics | 0.591 (0.313–0.817) | 2.180 (1.298–3.114) | 3.69× | 20/20 |
| charging-slides · Incremental edit diagnostics | 0.288 (0.238–0.420) | 0.828 (0.644–1.318) | 2.87× | 20/20 |

**Outlier.** TexLab's open diagnostic took 301.148 ms on lost-sample pair
17 despite the zero-delay request. The configuration change is a notification
and has no acknowledgment. The delay resembles the default debounce, but its
cause is unconfirmed. The sample remains in the range, median and win count.

## Installed-default control

A separate run used `/usr/bin:/bin` for both servers and omitted the delay
override. It repeated each project for two warmup pairs and six measured
pairs. TexLab's per-project medians ranged from 367.202 to 375.986 ms for
open and 300.104 to 300.185 ms for the edit. The first hover immediately
after the repair also took about 300 ms. A separate trace of TexLab on
lost-sample showed `latex --version`, two `kpsewhich` invocations and reads
of TeX distribution indexes. This control changes both external discovery
and scheduling. It cannot isolate either cost. It is excluded from the
benchmark catalog.

## Measurement environment

- **Revision** `6fb2159e39d240263a9f4826b0d236350044da88`, tree
  `ed63cbc7e24bdadababcc86a7e8f9b0534db346d`. Blood 0.0.23
  (`304e45c1`, store vintage `ce5d0f30`) built both release binaries.
- **Host** Ubuntu 26.04.1 LTS, Linux 7.0.0-38-generic x86-64, KVM,
  AMD EPYC-Rome, eight logical CPUs. The client and both servers inherited
  CPU 3 affinity and nice 19. Other jobs ran on separate CPUs. Load averages
  before the run were 2.71, 2.55 and 2.66 over 1, 5 and 15 minutes.
- **Schedule** on 2026-12-26 UTC, primary 13:13:00–13:13:02 and control
  13:13:02–13:13:54. One-minute load before each measured pair ranged
  from 2.71 to 2.81 in the primary run and 2.16 to 2.67 in the control.
  Each project started with two excluded warmup pairs. Latech ran first
  in odd measured pairs, TexLab in even pairs. Each server exited before
  starting the next. The OS page cache stayed warm.
- **Profiling** used an additional untimed run with five pairs per project.
  Of 81 user-space CPU samples at 499 Hz, 14 were in the benchmark client.
  This small sample confirms client work contributes to latency. It does
  not assign specific request costs to either server's internals.

Ubuntu's signed `resolute/universe` amd64 package index supplied
`texlab=5.25.1-2` via `mirror.hetzner.com/ubuntu/packages`. The archive
keyring verified the InRelease signature from the Ubuntu Archive Automatic
Signing Key (2018). The downloaded package matched the index checksum.
The extracted executable reported `texlab 5.25.1` and was used only for
verification. The default control used the host's TeX Live packages
`texlive-base 2025.20260124-1` and `texlive-binaries 2025.20250727.75242+ds-5build1`.

| Artifact | SHA-256 |
| --- | --- |
| Latech LSP, 7,201,816 bytes | `927f32939c1fbaaafca2b7499bed1aa652b1f2fc147e9c89a0df613ee8c07274` |
| TexLab, 14,563,240 bytes | `9d648d49b8b14bc9db23e6355795e2b8a3118ded4369a40662f3a54d84debf0b` |
| TexLab amd64 package | `a351b0af8c3c38ddb8ec9f583c4427c5b3d0baf6708ef07ea11f75144516fffc` |
| Measured client | `659053f43abd408c9ea419fff7954ac500eab4e17c31f5aeed6746b66098ae5a` |

## Reproduce

Use Linux with readable procfs, the indicated Blood toolchain, a free CPU
and the Ubuntu package source above. From a repository containing this
report, prepare a private copy of the measured revision and add the four
client files as first committed. The subsequent [shared process accounting
helper](../scripts/src/conformance/process_usage.blood) was verified in
another 70 sessions and did not supply the published timings.

```bash
set -euo pipefail
run=$(mktemp -d)
rev=6fb2159e39d240263a9f4826b0d236350044da88
client=$(git log -1 --format=%H --diff-filter=A -- scripts/src/conformance/lsp_bench.blood)
git clone --quiet --local --no-checkout . "$run/source"
git -C "$run/source" checkout --quiet --detach "$rev"
git archive "$client" 'scripts/src/conformance/lsp_bench*.blood' | tar -xf - -C "$run/source"
(
    cd "$run"
    apt-get download texlab=5.25.1-2
    echo 'a351b0af8c3c38ddb8ec9f583c4427c5b3d0baf6708ef07ea11f75144516fffc  texlab_5.25.1-2_amd64.deb' | sha256sum -c
    dpkg-deb -x texlab_5.25.1-2_amd64.deb texlab
    texlab/usr/bin/texlab --version
)
cd "$run/source"
export BLOOD_THREADS=1 BLOOD_CACHE_MAX_GB=3
blood pkg fetch
blood build --release latech.lsp.main -o "$run/latech-lsp"
blood build --release latech.scripts.lsp_bench.main -o "$run/bench"
sha256sum "$run/latech-lsp" "$run/bench" "$run/texlab/usr/bin/texlab"
cmd=(taskset -c 3 nice -n 19 "$run/bench" --latech "$run/latech-lsp"
     --texlab "$run/texlab/usr/bin/texlab" --revision "$rev")
"${cmd[@]}" --output "$run/scored" --pairs 20
"${cmd[@]}" --output "$run/defaults" --pairs 6 --installed-defaults
```

The client writes `report.json` in each output directory and stores the
response frames, stderr log and workspace under each project and round.
Keep the per-session files local because the messages contain absolute URIs.

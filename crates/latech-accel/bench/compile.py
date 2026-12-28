"""Compare two-pass CVM, pdfLaTeX and Latech builds on Linux with Poppler and libpng 1.6."""

import argparse
import ctypes as ct
from dataclasses import dataclass
import hashlib
from itertools import combinations
import operator
import os
from pathlib import Path
import re
import shlex
import statistics
import subprocess
import sys
import tempfile
import time

HELLO = r"""\documentclass{article}
\begin{document}
Hello, world!

This is a short compile benchmark document.
\end{document}
"""

ARTICLE = r"""\documentclass[11pt]{article}
\title{A One-Page Typesetting Check}
\author{Latech Benchmark}
\date{2026}
\begin{document}
\maketitle
\begin{abstract}
This one-page article exercises \textbf{bold}, \textit{italic}, and \texttt{typewriter} text, the ligatures fi, fl, and ffi, the dashes -- and ---, and cross references such as Section~\ref{sec:features}.
\end{abstract}
\section{Typographic features}\label{sec:features}
The office staff finished a difficult proof with efficient tools and a refined profile. Five final figures fill the first fluid flow, and different affixes find their place in the text.
\subsection{Cross references}\label{subsec:refs}
Section~\ref{sec:features} introduced the sample words, and Section~\ref{sec:summary} closes the page.
\section{Summary}\label{sec:summary}
The proofreader compares the section numbers here with the entries in the auxiliary file.
\end{document}
"""

LONG_ARTICLE = r"""\documentclass[11pt]{article}
\title{Reading the River Office Ledgers}
\author{Field Survey Group}
\date{October 2026}
\begin{document}
\maketitle
\begin{abstract}
A river office may hold several accounts of the same flood. A gauge book gives water levels at fixed hours,
a diary describes the state of the road, and a map marks the edge of the water. This note describes a way
to prepare an edition in which a reader can follow each observation back to the original page. The examples
refer to an imaginary reach between a mill and a ferry.
\end{abstract}

\section{The reach}\label{sec:reach}
The survey begins at the old mill bridge, where a flight of steps leads down to a landing on the east bank.
A narrow road follows the river for half a mile before it turns inland around the foot of a bluff.
The road comes back into view at the ferry house. From there a line of low fields extends to the railway.
In summer the keeper can walk the entire reach along the bank. At high water the path ends at the mill.

The office keeps a book for each station. The mill book opens with a drawing of the steps and a note on
the position of the gauge. The ferry book begins with a list of boats and their owners. Both books have
columns for morning and evening readings. The keeper at the ferry also left space for the time of the
last crossing. Section~\ref{sec:time} considers how to read a time entered between two columns.

A fold in the survey map runs through the first bend. On one side of the fold a fine blue line follows the
bank. On the other side it cuts across a field to a ditch beside the road. A later hand has added the word
\textit{overflow} in pencil. The line and the pencil note may belong to different visits. Each needs its
own entry in the catalogue described in Section~\ref{sec:catalogue}.

\section{A catalogue of sources}\label{sec:catalogue}
Give each physical volume a short name that can appear in the margin of a printed edition. For example,
\texttt{Mill-A} can refer to the first mill book and \texttt{Ferry-B} to the second ferry book. Keep
the name of the station as a separate field. If the office later moves the gauge across the river,
the name on the cover of the book may stay the same.

\subsection{Leaves and inserts}
Number the leaves before taking the books apart for photography. A slip pinned to a page may cover
part of a reading. Photograph the page with the slip in place, then lift the slip and record the
writing beneath it. Enter both views under the same leaf number. A reader looking for the entry
on pages 14--15 needs to know which photograph shows the lower half of the evening column.

The keeper sometimes copied a week of entries onto a loose sheet and folded it into the back of the
book. Compare the dates on the sheet with those on the bound pages. If the two lists overlap, keep
both versions. A figure in the loose copy may be a correction, a rough estimate, or a copying error.
Write down which figure appears in each place and leave the question of priority open.

\subsection{Marks on the page}
In the first volume a heavy stroke across a row often extends through the date. A lighter stroke may
end at the edge of the column for the water level. Describe the extent of each mark before assigning
it a meaning. A note in the front cover may explain the office convention for a cancelled visit.
Look for a change in handwriting or ink near the date when that convention first appears.

\section{Transcribing an entry}\label{sec:entry}
Start with the date as it stands at the head of the page. A keeper who filled a page over several
days might put the month only on the first line. Supply the month in a separate index and keep the
short form in the transcript. A gap at the turn of the year calls for a look at the adjacent leaves,
especially when a loose sheet has been bound into the volume at a later date.

Record the printed heading of each column beside the corresponding text. A printer might use
\textbf{Depth} on one form and \textbf{Height} on the next. The keeper may have crossed out one word
and written another above it. For the edition, put the original heading in the page description
and quote the replacement in the note attached to the first affected row.

Some forms bear the imprint of a local printing office. A small specimen at the foot of a proof
shows the combinations fi, fl, and ffi beside the words field, flood, and office. A broken letter in
the imprint may help an editor group several undated sheets. Keep a photograph of the full line
with the specimen, including the space between the last word and the edge of the paper.

\section{Time of observation}\label{sec:time}
The morning column has a printed heading of eight o'clock. One entry gives a reading followed by
the words \textit{after the first boat}. The ferry diary places that boat at half past nine.
An editor could take the printed hour as the time of the visit, or read the note as an exception
to the usual round. The index can hold the scheduled hour and the reported hour in different fields.

\subsection{A night crossing}
Consider a boat that leaves the ferry at a quarter to midnight and returns after the date has changed.
The keeper writes both times beside the same date and draws a line beneath them. The next entry
begins with the morning reading. A passenger in a separate diary dates the return trip on the following
day. A note linking the two accounts should say which event each date describes.

The mill clock is visible from the landing in Section~\ref{sec:reach}. A note in the mill book says
that the clock stopped during a storm. The next page gives the hour when the miller set it again.
Between these entries the keeper may have used a watch. The transcript should retain each recorded
time even when the editor cannot identify the clock.

\section{The gauge at the mill}\label{sec:gauge}
A sketch inside the cover shows a wooden staff against the wall below the bridge. Its lowest mark is
level with the third step. A second sketch on a loose leaf shows a metal plate fixed to the opposite
wall. The two drawings give the distance to the water in different units. Enter the unit beside each
reading and give the drawing a separate reference in the index.

The first visit after a repair deserves a note. Suppose the keeper writes that the flood lifted the
staff out of its socket and left it leaning against the wall. The carpenter fixes it in place the
following afternoon. A reading on the morning between those events may refer to a temporary mark
cut into the stone. Look for an account of the repair among the loose bills at the back of the book.

The bill for the work might give the length of the new staff and the number of bolts. A line in the
margin --- perhaps an instruction to the carpenter --- might specify a distance below the top step.
Compare that distance with the drawing. If the top step has been rebuilt, the two accounts may refer
to different surfaces even when they use the same name.

\section{Notes for the map}\label{sec:map}
Return to the line across the field near the bluff. Trace it on a copy of the map and mark the places
where the fold interrupts the ink. Give each visible piece its own number. A reader can then compare
the ends of the pieces with the shape of the ditch in the surveyor's notebook. Leave the gap visible
on the copy that accompanies the transcript.

A field name can change between surveys. The title on a lease might refer to the whole meadow,
while the ferry keeper uses the same name for a small enclosure beside the road. Enter both uses
in the place index. Quote enough of each passage to show whether the writer was describing a boundary,
a route across the field, or the point at which the water first reached the road.

\subsection{A view from the bridge}
An undated photograph shows the ferry house beyond the bend. The edge of the print cuts through the
roof of a shed on the near bank. A pencilled arrow points towards a pale strip in the distance.
Before placing the photograph on the map, compare the angle of the roof with the survey drawing
and look for a second print that includes the full shed.

\section{Preparing a reading copy}\label{sec:copy}
For each day, print the entries from the two stations together. Give the volume and leaf number
beside each quotation. A short note may direct the reader to the relevant map in Section~\ref{sec:map}
or to the description of the staff in Section~\ref{sec:gauge}. Where the books disagree about the
hour, give the wording of both entries as discussed in Section~\ref{sec:time}.

A final index can list the keepers by the names they used to sign their reports. Some signed with
initials, others with a full name. Retain the initials in the transcript even if a payroll record
suggests a likely identification. Place a reference to that record in the index so that a reader
can examine the signature and the dates of employment together.

Leave space at the back of the reading copy for amendments. Each amendment needs a date, the name
of the person proposing it, and a reference to the leaf described in Section~\ref{sec:catalogue}.
If another volume turns up at the ferry house, the editor can add it to the catalogue and cite
the new evidence beside the earlier transcription.
\end{document}
"""

DOCS = {"hello": HELLO, "article": ARTICLE, "article-long": LONG_ARTICLE}


def includes(paths_file):
    paths = {}
    if paths_file:
        for line in paths_file.read_text().splitlines():
            if line.strip():
                path = Path(line.strip()).resolve()
                if not path.is_dir():
                    raise ValueError(f"{paths_file} contains a missing directory: {path}")
                paths[path] = None

    # Format capture can miss the class, PDF backend and Type 1 outlines used at shipout.
    resources = ["article.cls", "size10.clo", "size11.clo", "l3backend-pdftex.def"]
    for font in ("cmr10", "cmr12", "cmr17", "cmbx10", "cmbx12", "cmti10", "cmtt10"):
        resources.extend((f"{font}.tfm", f"{font}.pfb"))
    for name in resources:
        if not any((path / name).is_file() for path in paths):
            proc = subprocess.run(["kpsewhich", "-progname=pdflatex", name],
                                  capture_output=True, text=True, timeout=15)
            match = Path(proc.stdout.strip())
            if proc.returncode or not match.is_file():
                raise ValueError(f"kpsewhich could not locate {name}: {proc.stderr.strip()}")
            paths[match.parent.resolve()] = None
    return [arg for path in paths for arg in ("-I", path)]


def run(cmd, directory, *, compile_pass=0):
    start = time.perf_counter_ns()
    try:
        proc = subprocess.run(cmd, cwd=directory, capture_output=True, timeout=180)
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError(f"timeout running {shlex.join(map(str, cmd))}") from exc
    elapsed = (time.perf_counter_ns() - start) / 1e6
    logs = proc.stdout + b"\n" + proc.stderr
    if proc.returncode:
        reason = f"exit {proc.returncode}"
    elif not compile_pass and proc.stderr.strip():
        reason = "Poppler diagnostic"
    elif compile_pass and re.search(rb"^! |(?:^|\s)error\b|Missing character:", logs, re.I | re.M):
        reason = "compiler diagnostic"
    elif "--passes" in cmd and b"preamble=hit" not in proc.stderr:
        reason = "no preamble reuse"
    elif compile_pass == 2 and b"There were undefined references" in logs:
        reason = "unresolved references"
    else:
        return elapsed, proc.stdout
    tail = logs.decode(errors="replace").strip()[-1500:]
    raise RuntimeError(f"{reason} running {shlex.join(map(str, cmd))}\n{tail}".rstrip())


def trial(cmd, directory, name, source):
    directory.mkdir()
    (directory / f"{name}.tex").write_text(source)
    pdf = directory / f"{name}.pdf"
    aux = directory / f"{name}.aux"
    times = []
    for number in (1, 2):
        try:
            elapsed, _ = run(cmd, directory, compile_pass=number)
            for path in (pdf, aux):
                if not path.is_file() or not path.stat().st_size:
                    raise RuntimeError(f"missing or empty {path.name}")
            times.append(elapsed)
            if number == 1:
                pdf.unlink()  # Pass two must produce its own PDF. Keep the AUX for references.
        except (RuntimeError, OSError) as exc:
            raise RuntimeError(f"pass {number} {exc}") from exc
    return times


class PngImage(ct.Structure):
    """The png_image structure from libpng's simplified read API."""

    _fields_ = [
        ("opaque", ct.c_void_p), ("version", ct.c_uint32),
        ("width", ct.c_uint32), ("height", ct.c_uint32), ("format", ct.c_uint32),
        ("flags", ct.c_uint32), ("colormap_entries", ct.c_uint32),
        ("warning_or_error", ct.c_uint32), ("message", ct.c_char * 64),
    ]


def decode_png(path):
    png = ct.CDLL("libpng16.so.16")
    image = PngImage(version=1)
    try:
        if not png.png_image_begin_read_from_file(ct.byref(image), os.fsencode(path)):
            raise ValueError(f"{path.name}: {image.message.decode(errors='replace')}")
        image.format = 3  # PNG_FORMAT_RGBA, one native 32-bit word per pixel.
        pixels = ct.create_string_buffer(image.width * image.height * 4)
        if not png.png_image_finish_read(ct.byref(image), None, pixels, 0, None):
            raise ValueError(f"{path.name}: {image.message.decode(errors='replace')}")
        return image.width, image.height, pixels.raw
    finally:
        png.png_image_free(ct.byref(image))


@dataclass
class Output:
    fonts: bytes
    font_rows: list
    text: bytes
    aux: bytes
    pages: list[tuple[int, int, bytes]]


def inspect(directory, name):
    pdf = f"{name}.pdf"
    _, info = run(["pdfinfo", pdf], directory)
    count = re.search(rb"^Pages:\s+([1-9]\d*)$", info, re.M)
    if not count:
        raise ValueError("pdfinfo did not report a positive page count")
    _, fonts = run(["pdffonts", pdf], directory)
    rows = list(font_rows(fonts))
    if not rows:
        raise ValueError("pdffonts found no fonts")
    _, text = run(["pdftotext", "-layout", pdf, "-"], directory)
    if not text.strip() or b"??" in text:
        raise ValueError("empty text or unresolved references on pass 2")
    prefix = f"{name}.page"
    run(["pdftoppm", "-r", "144", "-png", pdf, prefix], directory)
    images = sorted((int(p.stem.split("-")[-1]), p) for p in directory.glob(f"{prefix}-*.png"))
    if [i for i, _ in images] != list(range(1, int(count[1]) + 1)):
        raise ValueError(f"pdfinfo reported {int(count[1])} pages, rendered {len(images)}")
    return Output(fonts, rows, text, (directory / f"{name}.aux").read_bytes(), [decode_png(p) for _, p in images])


def font_rows(table):
    for line in table.splitlines()[2:]:
        face, encoding, embedded, subset, unicode, _, _ = line.rsplit(None, 6)
        face = re.sub(rb"^[A-Z]{6}\+", b"", face)
        yield (face, embedded, subset, unicode), encoding


def compare(label, left, right):
    def state(a, b):
        return "equal" if a == b else "DIFF"

    print(label, "pages=" + state(len(left.pages), len(right.pages)),
          "pdffonts=" + state(left.fonts, right.fonts), "text=" + state(left.text, right.text),
          "aux=" + state(left.aux, right.aux), "pixels=" + state(left.pages, right.pages))
    if left.fonts != right.fonts:
        a, b = left.font_rows, right.font_rows
        print("  ignoring subset prefixes and object IDs:",
              "faces/flags=" + state({row[0] for row in a}, {row[0] for row in b}),
              "with_encoding=" + state(set(a), set(b)), f"rows={len(a)}/{len(b)}")
    for field in ("text", "aux"):
        a, b = getattr(left, field), getattr(right, field)
        if a != b:
            at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
            print(f"  {field} byte {at}: {a[at:at+80]!r} != {b[at:at+80]!r}")
    total = different = 0
    for page, ((w, h, a), (x, y, b)) in enumerate(zip(left.pages, right.pages), 1):
        if (w, h) != (x, y):
            print(f"  page {page}: size {w}x{h} != {x}x{y}")
            continue
        total += w * h
        if a != b:
            count = sum(map(operator.ne, memoryview(a).cast("I"), memoryview(b).cast("I")))
            different += count
            print(f"  page {page}: {count}/{w*h} pixels differ")
    print(f"  {different}/{total} pixels differ on equal-size paired pages at 144 dpi")
    return left == right


def summary(samples):
    return f"{statistics.median(samples):.3f} [{min(samples):.3f},{max(samples):.3f}]"


def benchmark(root, args, include, name, source):
    tex, pdf, aux = f"{name}.tex", f"{name}.pdf", f"{name}.aux"
    commands = {
        "cvm": [args.cvm_cli, *include, args.format, tex, pdf],
        "blood": [args.blood_cli, "source-pdf", tex, "--format", args.ltf, "--managed-output", aux,
                  "--texlive-root", args.texlive_root, "-o", pdf],
        "pdflatex": ["pdflatex", "-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", tex],
    }
    samples = {engine: [] for engine in commands}
    print(f"{name} source_sha256={hashlib.sha256(source.encode()).hexdigest()}", flush=True)
    for index in range(args.rounds + 1):
        if not samples:
            break
        engines = list(samples)
        start = index % len(engines)
        for engine in engines[start:] + engines[:start]:
            directory = root / f"{name}-{engine}-{index}"
            try:
                if engine == "cvm" and args.reuse_preamble:
                    directory.mkdir()
                    (directory / tex).write_text(source)
                    cmd = [args.cvm_cli, "--passes", "2", *commands[engine][1:]]
                    elapsed, _ = run(cmd, directory, compile_pass=1)
                    times = [elapsed]
                else:
                    times = trial(commands[engine], directory, name, source)
            except (OSError, RuntimeError) as exc:
                stage = f"round {index}" if index else "warm-up"
                print(f"{name} {engine} FAILED {stage} {exc}", flush=True)
                del samples[engine]
                continue
            if index:
                samples[engine].append((directory, times))

    outputs = {}
    for engine, trials in samples.items():
        try:
            for index, (directory, _) in enumerate(trials, 1):
                files = (directory / pdf).read_bytes(), (directory / aux).read_bytes()
                if index == 1:
                    first = files
                    result = inspect(directory, name)
                elif files != first:
                    other = inspect(directory, name)
                    if result != other:
                        compare(f"{name} {engine} rounds 1 vs {index}", result, other)
                        raise ValueError("inconsistent output between measured trials")
        except (OSError, RuntimeError, ValueError) as exc:
            print(f"{name} {engine} FAILED inspection in round {index}: {exc}", flush=True)
            continue
        outputs[engine] = result
        times = [pair for _, pair in trials]
        split = ["in process"]
        if len(times[0]) == 2:
            p1, p2 = zip(*times)
            split = ["pass1", summary(p1), "pass2", summary(p2)]
        print(name, engine, f"n={len(trials)}", "2pass", summary(list(map(sum, times))),
              *split, "pages", len(result.pages),
              "pdf_bytes", len(first[0]), flush=True)
        print(f"  round 1 pdf_sha256={hashlib.sha256(first[0]).hexdigest()} "
              f"aux_sha256={hashlib.sha256(first[1]).hexdigest()}")
        print(result.fonts.decode(errors="replace").rstrip())

    ok = len(outputs) == len(commands)
    for left, right in combinations(outputs, 2):
        if not compare(f"{name} {left} vs {right}", outputs[left], outputs[right]):
            ok = False
    return ok


def build_cvm(argv):
    parser = argparse.ArgumentParser(description="Build a standalone Linux x86-64-v3 CVM launcher")
    parser.add_argument("output", type=Path)
    parser.add_argument("--format", type=Path)
    parser.add_argument("--paths-file", type=Path)
    parser.add_argument("--train", type=Path, action="append", default=[], metavar="SOURCE")
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parent.parent
    cc = ["clang-21", "-std=c23", "-O3", "-march=x86-64-v3", "-fno-omit-frame-pointer",
          root / "bench/compile.c", root / "native/tex_cvm.c", root / "native/tex_scan_avx2.c",
          root / "native/flate_avx2.c"]
    if not args.train:
        subprocess.run([*cc, "-o", args.output], check=True)
        return
    if not args.format:
        parser.error("--train requires --format")
    fmt = args.format.resolve(strict=True)
    include = includes(args.paths_file)
    cc.extend(["-fuse-ld=lld-21", "-flto=thin"])
    with tempfile.TemporaryDirectory(prefix="cvm-pgo-") as work:
        tmp = Path(work)
        train = tmp / "train"
        subprocess.run([*cc, "-fprofile-instr-generate", "-o", train], check=True)
        env = dict(os.environ, LLVM_PROFILE_FILE=str(tmp / "%m.profraw"), LATECH_BUILD_CACHE="0")
        for i, source in enumerate(args.train):
            project = tmp / str(i)
            project.mkdir()
            cmd = [train, "--passes", "2", *include, fmt, source.resolve(strict=True), "output.pdf"]
            subprocess.run(cmd, check=True, cwd=project, stdout=subprocess.DEVNULL, env=env)
        profile = tmp / "cvm.profdata"
        subprocess.run(["llvm-profdata-21", "merge", "-o", profile, *tmp.glob("*.profraw")], check=True)
        subprocess.run([*cc, f"-fprofile-instr-use={profile}", "-o", args.output], check=True)


def main():
    if sys.argv[1:2] == ["build"]:
        return build_cvm(sys.argv[2:])
    parser = argparse.ArgumentParser(description=__doc__,
                                     epilog="Any failure or exact difference, including pdffonts, exits 1.")
    parser.add_argument("latech", type=Path, help="Latech source-pdf reference")
    parser.add_argument("format", type=Path, help="prebuilt pdflatex.cvm")
    parser.add_argument("--cvm-cli", type=Path, required=True, help="standalone CVM compile executable")
    parser.add_argument("--blood-cli", type=Path, help="override the Latech reference")
    parser.add_argument("--ltf", type=Path, help="prebuilt Latech snapshot (default: FORMAT with .ltf suffix)")
    parser.add_argument("--texlive-root", type=Path, required=True, help="TeX Live root for Latech")
    parser.add_argument("--paths-file", type=Path, help="extra CVM include directories, one per line")
    parser.add_argument("--reuse-preamble", action="store_true", help="run both CVM passes in one process")
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--cpu", default=2, type=int)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    try:
        args.blood_cli = (args.blood_cli or args.latech).resolve(strict=True)
        args.cvm_cli = args.cvm_cli.resolve(strict=True)
        args.format = args.format.resolve(strict=True)
        args.ltf = (args.ltf or args.format.with_suffix(".ltf")).resolve(strict=True)
        args.texlive_root = args.texlive_root.resolve(strict=True)
        os.sched_setaffinity(0, {args.cpu})
        os.environ.update(LATECH_BUILD_CACHE="0", LC_ALL="C", TZ="UTC")
        include = includes(args.paths_file)
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        parser.error(str(exc))
    print(f"median [min,max] ms, CPU {args.cpu}, warm formats, LATECH_BUILD_CACHE=0, "
          f"one warm-up excluded, {args.rounds} rotated two-pass trials", flush=True)
    with tempfile.TemporaryDirectory(prefix="latech-compile-") as work:
        ok = True
        for name, source in DOCS.items():
            if not benchmark(Path(work), args, include, name, source):
                ok = False
        return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())

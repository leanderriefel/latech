"""Measure identical TeX message workloads with three release executables on CPU 2."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import statistics
import subprocess
import tempfile
import time

PREAMBLE = "\\catcode123=1 \\catcode125=2 \\catcode35=6 \n"
PDFTEX = "/usr/bin/pdftex"
INIT = [PDFTEX, "-ini", "-etex", "-interaction=nonstopmode", "-halt-on-error"]


def loop(init, body, result, count=100_000):
    return (
        PREAMBLE + init + "\n"
        + r"\def\iterate{" + body + r"\advance\count0 by1 \ifnum\count0<"
        + str(count) + " \\expandafter\\iterate\\fi}\n"
        + r"\iterate\message{CVM[" + result + "]}\\end\n"
    )


def jobs():
    yield "tail", loop("", "", r"\the\count0", 1_000_000), "1000000"
    yield "expandafter", loop(
        r"\def\a{}\def\b{\advance\count1 by1 }",
        r"\expandafter\a" * 100 + r"\b", r"\the\count1", 32000,
    ), "32000"
    yield "csname", loop(
        r"\expandafter\def\csname key:0\endcsname{\advance\count2 by7 \count1=1 }"
        r"\expandafter\def\csname key:1\endcsname{\advance\count2 by9 \count1=0 }",
        r"\csname key:\the\count1\endcsname", r"\the\count2",
    ), "800000"
    yield "edef", loop(
        r"\def\prefix{abcdefghijklmnopqrstuvwxyz}",
        r"\edef\build{\prefix:\the\count0}", r"\build",
    ), "abcdefghijklmnopqrstuvwxyz:99999"
    yield "delimited", loop(
        r"\def\parse#1,#2;{\advance\count2 by#2 }"
        r"\def\args{\parse abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz,3;}",
        r"\args", r"\the\count2",
    ), "300000"
    yield "numexpr", loop(
        r"\count1=1 ", r"\count1=\numexpr(\count1+3)*2/2\relax ", r"\the\count1",
    ), "300001"
    x, y = 1, 0
    for _ in range(100_000):
        x, y = y, (x + y) % 1_000_000_000
    yield "fibonacci", loop(
        r"\count1=1 ",
        r"\count3=\numexpr\count1+\count2\relax \ifnum\count3>999999999 "
        r"\advance\count3 by-1000000000 \fi\count1=\count2 \count2=\count3 ",
        r"\the\count1",
    ), str(x)
    yield "seed", PREAMBLE + r"\def\text#1{hi:#1}\count2=37 \toks7={world}\dump" + "\n", ""
    yield "replay", r"\message{CVM[\text{\the\toks7}:\the\count2]}\end" + "\n", "hi:world:37"


def commands(cli, name):
    path = name + ".tex"
    if name == "seed":
        return (["./cvm", path, "save", "seed.cvm"], INIT + [path],
                [cli, "make-format", path, "-o", "seed.ltf"])
    if name == "replay":
        return (["./cvm", path, "load", "seed.cvm"],
                [PDFTEX, "-interaction=nonstopmode", "-halt-on-error", "-fmt=./seed", path],
                [cli, "run-format", "--format", "seed.ltf", path])
    return (["./cvm", path], INIT + [path], [cli, "initex", path, "--max-tokens", "50000000"])


def measure(directory, cli, rounds, name, source, answer):
    (directory / (name + ".tex")).write_text(source)
    runs = commands(cli, name)
    timings = [[], [], []]
    internal = []
    tokens = None
    expected = [f"CVM[{answer}]".encode()] if answer else []
    for i in range(rounds + 1):
        for j in (i % 3, (i + 1) % 3, (i + 2) % 3):
            start = time.perf_counter_ns()
            result = subprocess.run(runs[j], cwd=directory, capture_output=True, timeout=60)
            elapsed = (time.perf_counter_ns() - start) / 1e6
            messages = re.findall(rb"CVM\[[^]]*\]", result.stdout + result.stderr)
            if result.returncode or messages != expected:
                raise RuntimeError(result)
            if j == 0:
                if result.stdout != b"".join(expected):
                    raise RuntimeError(result)
                count, ns = map(int, re.search(rb"tokens=(\d+) ns=(\d+)", result.stderr).groups())
                if tokens is not None and count != tokens:
                    raise RuntimeError("CVM token count changed across runs")
                tokens = count
                if i:
                    internal.append(ns / 1e6)
            if i:
                timings[j].append(elapsed)
    wall = [statistics.median(t) for t in timings]
    digest = hashlib.sha256(b"".join(expected)).hexdigest()
    numbers = wall + [tokens / t / 1000 for t in wall] + [t / wall[0] for t in wall[1:]]
    print(name, tokens, *(f"{t:.3f}" for t in numbers), digest, f"{statistics.median(internal):.3f}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--rounds", default=6, type=int)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    os.sched_setaffinity(0, {2})
    with tempfile.TemporaryDirectory() as work:
        directory = Path(work)
        library = args.library.resolve(strict=True)
        subprocess.run(["clang", "-O3", "-std=c23", Path(__file__).with_name("cvm.c"),
                        library, f"-Wl,-rpath,{library.parent}", "-o", directory / "cvm"], check=True)
        print("job tokens cvm_ms pdftex_ms latech_ms cvm_Mt/s pdftex_Mt/s latech_Mt/s vs_pdftex vs_latech sha256 inner_ms")
        for job in jobs():
            measure(directory, args.cli.resolve(strict=True), args.rounds, *job)
        for image in ("seed.cvm", "seed.fmt", "seed.ltf"):
            print(image, (directory / image).stat().st_size, "bytes")


if __name__ == "__main__":
    main()

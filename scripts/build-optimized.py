#!/usr/bin/env python3
"""Build the latech CLI with profile-guided optimization.

Builds an instrumented CLI, runs it on example documents, merges the recorded
counts and builds the CLI again with them. Uses only the Python standard
library, Cargo and the `llvm-profdata` of the active Rust toolchain.
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "examples"
SUFFIX = ".exe" if os.name == "nt" else ""

# Documents to build. The other examples stay out so that they can measure the
# result on input the compiler has not seen.
PROJECTS = [
    EXAMPLES / "rain-gauge",
    EXAMPLES / "thermal-ring",
    EXAMPLES / "source-latex/main.tex",
    EXAMPLES / "source-latex/longtable.tex",
    EXAMPLES / "source-latex/tikz.tex",
]
# Code that never runs in training is compiled for size, so cover the commands
# that do not build a project as well.
COMMANDS = [
    ["compile", EXAMPLES / "article.tex", "-o", "article.pdf"],
    ["compile", EXAMPLES / "project/main.tex", "-o", "project.pdf"],
    ["math", EXAMPLES / "math.tex", "-o", "math.svg"],
    ["math", EXAMPLES / "math.tex", "-o", "math.png"],
    ["check", EXAMPLES / "research-paper/main.tex"],
    ["syntax", EXAMPLES / "research-paper/main.tex"],
]


class BuildError(Exception):
    pass


def output(argv: list[str]) -> str:
    try:
        return subprocess.run(argv, cwd=ROOT, check=True, capture_output=True, text=True).stdout
    except (OSError, subprocess.CalledProcessError) as error:
        raise BuildError(f"cannot run {argv[0]}: {error}") from error


def host_triple() -> str:
    for line in output(["rustc", "-vV"]).splitlines():
        if line.startswith("host: "):
            return line.removeprefix("host: ")
    raise BuildError("rustc did not report its host target")


def find_profdata(requested: Path | None, host: str) -> Path:
    if requested is not None:
        if not requested.is_file():
            raise BuildError(f"no llvm-profdata at {requested}")
        return requested.resolve()
    sysroot = Path(output(["rustc", "--print", "sysroot"]).strip())
    tool = sysroot / "lib/rustlib" / host / "bin" / f"llvm-profdata{SUFFIX}"
    if tool.is_file():
        return tool
    # A system LLVM of another version cannot be relied on to read the counts.
    raise BuildError(
        "llvm-profdata is missing; run `rustup component add llvm-tools` or pass --llvm-profdata"
    )


def cargo_build(host: str, target_dir: Path, flag: str) -> Path:
    environment = dict(os.environ)
    encoded = environment.pop("CARGO_ENCODED_RUSTFLAGS", None)
    flags = encoded.split("\x1f") if encoded else environment.pop("RUSTFLAGS", "").split()
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([*flags, flag])
    # An explicit target keeps the flag away from build scripts.
    argv = ["cargo", "build", "--release", "--locked", "-p", "latech-cli"]
    argv += ["--target", host, "--target-dir", str(target_dir)]
    if subprocess.run(argv, cwd=ROOT, env=environment).returncode:
        raise BuildError("cargo build failed")
    return target_dir / host / "release" / f"latech{SUFFIX}"


def train(binary: Path, scratch: Path, texlive_root: Path | None) -> None:
    environment = dict(os.environ, LATECH_CACHE_DIR=str(scratch / "cache"))
    environment.pop("LATECH_BUILD_CACHE", None)
    if texlive_root is not None:
        environment["LATECH_TEXLIVE_ROOT"] = str(texlive_root)

    def run(argv: list[object], cwd: Path, **extra: str) -> None:
        result = subprocess.run(
            [str(binary), *map(str, argv)], cwd=cwd, env=dict(environment, **extra),
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, errors="replace",
        )
        if result.returncode:
            name = " ".join(map(str, argv))
            raise BuildError(f"training run `latech {name}` failed in {cwd}:\n{result.stderr[-2000:]}")

    for index, project in enumerate(PROJECTS):
        directory = scratch / f"{index}-{project.stem}"
        if project.is_dir():
            shutil.copytree(project, directory)
        else:
            directory.mkdir()
            shutil.copyfile(project, directory / "main.tex")
        print(f"training on {project.relative_to(ROOT)}", flush=True)
        run(["build", "main.tex"], directory)
        run(["build", "main.tex"], directory, LATECH_BUILD_CACHE="1")
        run(["build", "main.tex"], directory, LATECH_BUILD_CACHE="1")
    for command in COMMANDS:
        run(command, scratch)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--output", type=Path, required=True, help="path of the optimized executable")
    parser.add_argument("--texlive-root", type=Path, help="TeX Live tree for the training documents")
    parser.add_argument("--llvm-profdata", type=Path, help="llvm-profdata matching the Rust toolchain")
    parser.add_argument("--target-dir", type=Path, default=ROOT / "target/pgo", help="Cargo build directory")
    options = parser.parse_args()
    try:
        host = host_triple()
        profdata = find_profdata(options.llvm_profdata, host)
        target_dir = options.target_dir.resolve()
        with tempfile.TemporaryDirectory(prefix="latech-pgo-") as name:
            scratch = Path(name)
            counts = target_dir / "counts"
            shutil.rmtree(counts, ignore_errors=True)
            instrumented = cargo_build(host, target_dir / "instrumented", f"-Cprofile-generate={counts}")
            train(instrumented, scratch, options.texlive_root and options.texlive_root.resolve())
            recorded = sorted(counts.glob("*.profraw"))
            if not recorded:
                raise BuildError("the training runs recorded no counts")
            merged = target_dir / "latech.profdata"
            output([str(profdata), "merge", "-o", str(merged), *map(str, recorded)])
        optimized = cargo_build(host, target_dir / "optimized", f"-Cprofile-use={merged}")
        options.output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(optimized, options.output)
    except BuildError as error:
        print(f"build-optimized: {error}", file=sys.stderr)
        return 1
    print(f"wrote {options.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

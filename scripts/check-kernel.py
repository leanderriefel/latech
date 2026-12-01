#!/usr/bin/env python3
"""Opt-in local real-kernel contract; never scheduled or downloaded implicitly."""
from pathlib import Path
import argparse
import os
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
ROOTS = [
    "tex/latex/base", "tex/latex/l3kernel", "tex/latex/firstaid",
    "fonts/tfm/public/cm", "fonts/tfm/public/latex-fonts",
    "tex/generic/hyphen", "tex/generic/unicode-data", "tex/generic/iftex",
    "tex/latex/amsmath", "tex/latex/graphics", "tex/latex/l3packages/xparse",
    "tex/latex/l3backend",
]

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--texmf-root", required=True, type=Path)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release" / ("latech.exe" if os.name == "nt" else "latech"))
    parser.add_argument("--reference-bin", type=Path, help="explicitly enable the installed reference engine")
    parser.add_argument("--timeout", type=float, default=150)
    parser.add_argument("--run-id")
    args = parser.parse_args()
    command = [sys.executable, str(ROOT / "scripts/conformance.py"), "--manifest", str(ROOT / "conformance/kernel.json"),
               "--suite", "full", "--filter", "kernel-", "--strict", "--binary", str(args.binary), "--timeout", str(args.timeout)]
    for suffix in ROOTS:
        directory = args.texmf_root / suffix
        if not directory.is_dir():
            parser.error(f"missing explicit kernel input root: {directory}")
        command += ["--include-dir", str(directory.resolve())]
    if args.reference_bin:
        command += ["--reference", "--reference-bin", str(args.reference_bin)]
    if args.run_id:
        command += ["--run-id", args.run_id]
    return subprocess.run(command, cwd=ROOT).returncode

if __name__ == "__main__":
    raise SystemExit(main())

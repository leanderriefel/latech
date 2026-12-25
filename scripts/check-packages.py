#!/usr/bin/env python3
"""Verify packed @latech/math and @latech/fast-math tarballs and fresh Node imports offline.

Requires built package output plus node and npm. Missing build artifacts are
errors with build instructions, never no-op passes. No network access, npm
installation, or registry credentials are used.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
NPM_ENV = {
    "CI": "1",
    "NO_COLOR": "1",
    "NO_UPDATE_NOTIFIER": "1",
    "npm_config_audit": "false",
    "npm_config_fund": "false",
    "npm_config_loglevel": "error",
    "npm_config_offline": "true",
    "npm_config_update_notifier": "false",
}

MATH_NODE_CHECK = r'''
import assert from "node:assert/strict";
import { stat } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { createLatechAnalyzer, createLatechMath, createLatechRenderer, ParseError } from "@latech/math";

const wasmUrl = new URL(import.meta.resolve("@latech/math/wasm"));
assert.equal(wasmUrl.protocol, "file:");
const wasmBytes = (await stat(fileURLToPath(wasmUrl))).size;
assert.ok(wasmBytes > 1_000_000, `unexpected WASM size: ${wasmBytes}`);

const engine = await createLatechMath();
let summary;
try {
  const rendered = engine.renderMath(String.raw`\frac{a}{b}`);
  const renderer = await createLatechRenderer();
  assert.deepEqual(renderer.renderMath(String.raw`\frac{a}{b}`), rendered);
  renderer.dispose();
  assert.ok(rendered.svg.startsWith("<svg"));
  assert.ok(rendered.mathml.startsWith('<math xmlns="http://www.w3.org/1998/Math/MathML"'));
  assert.ok(rendered.width > 0 && rendered.height > 0);
  const analysis = engine.analyze(String.raw`\section{Title}\label{intro}\label{intro}\ref{other}`);
  assert.equal(analysis.diagnostics.length, 2);
  const analyzer = await createLatechAnalyzer();
  assert.deepEqual(analyzer.analyze(String.raw`\section{Title}\label{intro}\label{intro}\ref{other}`), analysis);
  analyzer.dispose();
  assert.ok(analysis.symbols.length > 0);
  assert.ok(analysis.mathCommands.includes("frac"));
  const document = engine.compilePdf(String.raw`\documentclass{article}\begin{document}Hello from Latech.\end{document}`);
  assert.equal(document.pageCount, 1);
  assert.ok(document.pdf instanceof Uint8Array && document.pdf.length > 1000);
  assert.equal(String.fromCharCode(...document.pdf.subarray(0, 4)), "%PDF");
  let parseError;
  try {
    engine.renderMath("\\frac{");
  } catch (error) {
    parseError = error;
  }
  assert.ok(parseError instanceof ParseError);
  assert.equal(parseError.code, "compile");
  assert.deepEqual(parseError.inputSpan, { start: 5, end: 6 });
  const snapshot = engine.makeSourceFormat({ source: String.raw`\catcode123=1 \catcode125=2 \dump` });
  const format = engine.loadSourceFormat(snapshot);
  let dviBytes;
  try {
    const dvi = format.compileSourceDvi({ source: String.raw`\shipout\vbox{\hrule width 20pt height 2pt}\end` });
    assert.equal(dvi.pageCount, 1);
    assert.ok(dvi.dvi.length > 0);
    dviBytes = dvi.dvi.length;
  } finally {
    format.dispose();
  }
  summary = {
    svgBytes: rendered.svg.length,
    mathmlBytes: rendered.mathml.length,
    diagnostics: analysis.diagnostics.length,
    symbols: analysis.symbols.length,
    mathCommands: analysis.mathCommands.length,
    pdfBytes: document.pdf.length,
    formatBytes: snapshot.bytes.length,
    dviBytes,
  };
} finally {
  engine.dispose();
}
console.log(JSON.stringify({ package: "@latech/math", wasmBytes, ...summary }));
'''

FAST_NODE_CHECK = r'''
import assert from "node:assert/strict";
import { render, renderToString, ParseError } from "@latech/fast-math";

const inline = renderToString(String.raw`\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}`);
assert.ok(inline.startsWith('<math xmlns="http://www.w3.org/1998/Math/MathML">'));
assert.ok(inline.includes("<mfrac>"));
const display = renderToString("x^2", { displayMode: true });
assert.ok(display.startsWith('<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">'));
assert.ok(display.includes("<msup><mi>x</mi><mn>2</mn></msup>"));
assert.equal(typeof render, "function");
let parseError;
try {
  renderToString("\\frac{");
} catch (error) {
  parseError = error;
}
assert.ok(parseError instanceof ParseError);
assert.equal(parseError.position, 6);
console.log(JSON.stringify({
  package: "@latech/fast-math",
  inlineBytes: inline.length,
  displayBytes: display.length,
  errorPosition: parseError.position,
}));
'''

PACKAGES = [
    {
        "id": "math",
        "name": "@latech/math",
        "directory": "packages/latech-math",
        "artifacts": ["dist/index.js", "dist/index.d.ts", "latech_wasm.wasm", "latech_math.wasm", "latech_analysis.wasm", "README.md", "FONT-LICENSE.txt"],
        "build": "run `./scripts/build-wasm.ps1` from the repository root (Rust wasm32-unknown-unknown target, PowerShell, and TypeScript) or compile the wrapper with `tsc -p packages/latech-math/tsconfig.json`",
        "required": ["FONT-LICENSE.txt", "dist/index.js", "dist/index.d.ts", "latech_wasm.wasm", "latech_math.wasm", "latech_analysis.wasm"],
        "declarationProbe": "export declare function createLatechMath",
        "fontLicense": True,
        "wasm": ["latech_wasm.wasm", "latech_math.wasm", "latech_analysis.wasm"],
        "nodeCheck": MATH_NODE_CHECK,
    },
    {
        "id": "fast-math",
        "name": "@latech/fast-math",
        "directory": "packages/latech-fast-math",
        "artifacts": ["dist/index.js", "dist/index.d.ts", "README.md"],
        "build": "run `tsc -p packages/latech-fast-math/tsconfig.json` from the repository root (or `npm run build` in packages/latech-fast-math)",
        "required": ["dist/index.js", "dist/index.d.ts"],
        "declarationProbe": "export declare function renderToString",
        "fontLicense": False,
        "wasm": [],
        "nodeCheck": FAST_NODE_CHECK,
    },
]
PACKAGE_BY_ID = {package["id"]: package for package in PACKAGES}
LICENSE_NAMES = {"LICENSE", "LICENSE.md", "LICENSE.txt", "LICENCE", "LICENCE.md", "LICENCE.txt", "COPYING", "COPYING.md"}
FORBIDDEN_ROOTS = {"src", "demo", "bench", "node_modules"}
FORBIDDEN_FILES = {"tsconfig.json", ".gitignore"}


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def resolve_executable(value, label, flag):
    require(value, f"{label} is unavailable; pass {flag} <executable>")
    candidate = shutil.which(value) or value
    path = Path(candidate)
    require(path.is_file(), f"{label} executable not found: {value}")
    # Preserve symlink paths so multi-call shims such as npm dispatch by argv[0].
    return os.path.abspath(candidate)


def executable_command(executable, *arguments):
    if os.name == "nt" and Path(executable).suffix.lower() in {".cmd", ".bat"}:
        return ["cmd.exe", "/d", "/c", executable, *arguments]
    return [executable, *arguments]


def run_command(command, cwd, timeout, env):
    try:
        return subprocess.run(command, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              text=True, encoding="utf-8", errors="replace", timeout=timeout)
    except OSError as error:
        raise CheckError(f"could not execute {command[0]}: {error}") from error
    except subprocess.TimeoutExpired as error:
        raise CheckError(f"{command[0]} timed out after {timeout:g}s") from error


def check_build_artifacts(spec, package_dir):
    require(package_dir.is_dir(), f"package directory is missing: {package_dir}")
    missing = [name for name in spec["artifacts"] if not (package_dir / name).is_file()]
    require(not missing, f"{spec['name']} is missing build or package files: {', '.join(missing)}; {spec['build']}")
    return {"present": spec["artifacts"]}


def pack_package(spec, npm, package_dir, pack_dir, timeout):
    command = executable_command(npm, "pack", "--ignore-scripts", "--offline", "--json",
                                 "--pack-destination", str(pack_dir))
    process = run_command(command, package_dir, timeout, {**os.environ, **NPM_ENV})
    if process.returncode != 0:
        detail = process.stderr.strip() or process.stdout.strip()
        raise CheckError(f"npm pack failed for {spec['name']} with exit {process.returncode}: {detail}")
    tarballs = sorted(pack_dir.glob("*.tgz"))
    require(len(tarballs) == 1, f"expected one tarball for {spec['name']}, found {[path.name for path in tarballs]}")
    return str(tarballs[0])


def export_targets(value):
    if isinstance(value, str):
        if value.startswith("./"):
            yield value
    elif isinstance(value, dict):
        for condition in value.values():
            yield from export_targets(condition)


def inspect_tarball(spec, package_dir, tarball, extract_dir):
    with tarfile.open(tarball, "r:gz") as archive:
        members = archive.getmembers()
        files = {}
        regular = []
        for member in members:
            path = PurePosixPath(member.name)
            require(not path.is_absolute() and ".." not in path.parts, f"unsafe tarball path: {member.name}")
            require(member.name == "package" or member.name.startswith("package/"),
                    f"tarball entry is outside package/: {member.name}")
            if member.isdir():
                continue
            require(member.isreg(), f"unsupported tarball entry type: {member.name}")
            relative = member.name.removeprefix("package/")
            require(relative and relative not in files, f"duplicate or empty tarball path: {member.name}")
            files[relative] = member
            regular.append((relative, member))
        required = ["package.json", "README.md", *spec["required"]]
        missing = [name for name in required if name not in files]
        require(not missing, f"{spec['name']} tarball is missing required files: {', '.join(missing)}")
        forbidden = sorted(relative for relative in files
                           if relative in FORBIDDEN_FILES or relative.split("/", 1)[0] in FORBIDDEN_ROOTS)
        require(not forbidden, f"{spec['name']} tarball includes non-runtime files: {', '.join(forbidden)}")
        extract_dir.mkdir(parents=True, exist_ok=False)
        unpacked = extract_dir / "package"
        for relative, member in regular:
            destination = unpacked.joinpath(*PurePosixPath(relative).parts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            source = archive.extractfile(member)
            require(source is not None, f"tarball data is missing for {relative}")
            with destination.open("wb") as handle:
                shutil.copyfileobj(source, handle)

    source_manifest = json.loads((package_dir / "package.json").read_text(encoding="utf-8"))
    manifest = json.loads((unpacked / "package.json").read_text(encoding="utf-8"))
    require(manifest.get("name") == spec["name"], f"packed package name is unexpected: {manifest.get('name')!r}")
    require(isinstance(manifest.get("version"), str) and manifest["version"] == source_manifest.get("version"),
            "packed package version differs from the source manifest")
    require(manifest.get("type") == "module", "packed package.json must declare \"type\": \"module\"")
    root_export = manifest.get("exports", {}).get(".")
    require(isinstance(root_export, dict) and root_export.get("types") == "./dist/index.d.ts"
            and root_export.get("import") == "./dist/index.js",
            "root package export must expose types and import targets in dist")
    targets = list(export_targets(manifest.get("exports", {})))
    require(targets, "package.json exports must declare targets")
    for target in targets:
        require(target.startswith("./") and target[2:] in files, f"export target is absent from tarball: {target}")
    types = manifest.get("types")
    require(types == "./dist/index.d.ts", f"package.json types field must be ./dist/index.d.ts, found {types!r}")
    require(spec["declarationProbe"] in (unpacked / "dist/index.d.ts").read_text(encoding="utf-8"),
            f"{spec['name']} declarations do not expose the expected API")
    readme = (unpacked / "README.md").read_text(encoding="utf-8")
    escaping = re.findall(r"(?:\]\(|href=[\"'])(\.\./[^)\"'\s]*)", readme)
    require(not escaping, f"{spec['name']} README links escape the package root: {', '.join(escaping)}")
    if spec["fontLicense"]:
        font_license = (unpacked / "FONT-LICENSE.txt").read_text(encoding="utf-8")
        require("Libertinus" in font_license and re.search(r"SIL\s+OPEN\s+FONT\s+LICENSE", font_license, re.IGNORECASE),
                "FONT-LICENSE.txt does not contain the bundled Libertinus SIL OFL notice")
    for wasm in spec["wasm"]:
        with (unpacked / wasm).open("rb") as handle:
            require(handle.read(4) == b"\0asm", f"{spec['name']} tarball contains an invalid {wasm}")

    blockers = []
    if manifest.get("private") is True:
        blockers.append("package.json still sets \"private\": true, so npm publish refuses to publish")
    if not manifest.get("license"):
        blockers.append("package.json has no \"license\" field because no code license has been selected")
    if not any(name in files for name in LICENSE_NAMES):
        blockers.append("tarball contains no code LICENSE file (FONT-LICENSE.txt covers only the bundled font)"
                        if spec["fontLicense"] else "tarball contains no code LICENSE file")
    repository = manifest.get("repository")
    if not isinstance(repository, dict) or not repository.get("url"):
        blockers.append("package.json has no repository metadata")
    publish_config = manifest.get("publishConfig")
    if not isinstance(publish_config, dict) or publish_config.get("access") != "public":
        blockers.append("package.json does not request public access in publishConfig")
    return {
        "files": sorted(files),
        "exportTargets": sorted(set(targets)),
        "releaseBlockers": blockers,
    }


def run_fresh_import(spec, unpacked, consumer_dir, node, timeout):
    destination = consumer_dir / "node_modules" / spec["name"]
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(str(unpacked), str(destination))
    script = consumer_dir / "check.mjs"
    script.write_text(spec["nodeCheck"], encoding="utf-8")
    env = os.environ.copy()
    env.pop("NODE_PATH", None)
    env["NO_COLOR"] = "1"
    process = run_command([node, script.name], consumer_dir, timeout, env)
    if process.returncode != 0:
        detail = process.stderr.strip() or process.stdout.strip()
        raise CheckError(f"fresh Node import failed for {spec['name']} with exit {process.returncode}: {detail}")
    lines = [line for line in process.stdout.splitlines() if line.strip()]
    require(lines, f"fresh Node import for {spec['name']} produced no probe output")
    try:
        probe = json.loads(lines[-1])
    except json.JSONDecodeError as error:
        raise CheckError(f"fresh Node import produced invalid probe JSON: {lines[-1]!r}") from error
    require(probe.get("package") == spec["name"], f"fresh Node import probe reported {probe.get('package')!r}")
    return probe


def execute_case(entry, identity, action):
    try:
        detail = action()
    except (CheckError, OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as error:
        entry["checks"].append({"id": identity, "status": "FAIL", "reason": f"{type(error).__name__}: {error}"})
        print(f"FAIL  {entry['package']} {identity}: {error}", file=sys.stderr, flush=True)
        raise
    entry["checks"].append({"id": identity, "status": "PASS", "detail": detail})
    print(f"PASS  {entry['package']} {identity}", flush=True)
    return detail


def verify_package(spec, node, npm, work_root, timeout):
    entry = {"package": spec["name"], "status": "ERROR", "checks": [], "releaseBlockers": []}
    package_dir = ROOT / spec["directory"]
    try:
        execute_case(entry, "build-artifacts", lambda: check_build_artifacts(spec, package_dir))
        pack_dir = work_root / spec["id"] / "pack"
        pack_dir.mkdir(parents=True, exist_ok=True)
        tarball = Path(execute_case(entry, "npm-pack", lambda: pack_package(spec, npm, package_dir, pack_dir, timeout)))
        contents = execute_case(entry, "tarball-contents", lambda: inspect_tarball(
            spec, package_dir, tarball, work_root / spec["id"] / "extract"))
        entry["releaseBlockers"] = list(contents["releaseBlockers"])
        entry["tarball"] = str(tarball.relative_to(work_root))
        entry["size"] = tarball.stat().st_size
        entry["sha256"] = sha256_file(tarball)
        entry["files"] = contents["files"]
        entry["importProbe"] = execute_case(entry, "fresh-node-import", lambda: run_fresh_import(
            spec, work_root / spec["id"] / "extract" / "package", work_root / spec["id"] / "consumer",
            node, timeout))
        entry["status"] = "PASS"
    except (CheckError, OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as error:
        entry["reason"] = f"{type(error).__name__}: {error}"
    if entry["status"] == "PASS":
        for blocker in entry["releaseBlockers"]:
            print(f"BLOCKER {spec['name']}: {blocker}", flush=True)
    return entry


def prepare_work_root(artifacts):
    if artifacts is None:
        temporary = tempfile.TemporaryDirectory(prefix="latech-packages-")
        return Path(temporary.name), temporary
    root = artifacts.resolve()
    if root.exists():
        require(root.is_dir(), f"artifacts path is not a directory: {root}")
        require(not any(root.iterdir()), f"artifacts directory must be empty: {root}")
    else:
        root.mkdir(parents=True)
    return root, None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--only", choices=("both", "math", "fast-math"), default="both")
    parser.add_argument("--node", default=shutil.which("node"))
    parser.add_argument("--npm", default=shutil.which("npm"))
    parser.add_argument("--timeout", type=float, default=120)
    parser.add_argument("--artifacts", type=Path,
                        help="empty directory where tarballs, extracted packages, and report.json are kept")
    parser.add_argument("--strict-release", action="store_true",
                        help="fail when release blockers such as private flags or missing licenses remain")
    args = parser.parse_args(argv)
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    work_root, temporary = None, None
    try:
        node = resolve_executable(args.node, "Node", "--node")
        npm = resolve_executable(args.npm, "npm", "--npm")
        work_root, temporary = prepare_work_root(args.artifacts)
        selected = PACKAGES if args.only == "both" else [PACKAGE_BY_ID[args.only]]
        entries = [verify_package(spec, node, npm, work_root, args.timeout) for spec in selected]
        passed = all(entry["status"] == "PASS" for entry in entries)
        blockers = [f"{entry['package']}: {blocker}" for entry in entries for blocker in entry["releaseBlockers"]]
        report = {
            "version": 1,
            "passed": passed,
            "strictRelease": args.strict_release,
            "packages": entries,
            "releaseBlockers": blockers,
        }
        if args.artifacts is not None:
            write_json(work_root / "report.json", report)
        passed_count = sum(entry["status"] == "PASS" for entry in entries)
        print(f"{passed_count}/{len(entries)} package checks passed")
        if blockers:
            print(f"{len(blockers)} release blocker(s) remain; inspect BLOCKER lines above")
        if args.artifacts is not None:
            print(f"artifacts: {work_root}")
        if args.strict_release and blockers:
            print("Strict release readiness failed because release blockers remain.", file=sys.stderr)
            return 1
        return 0 if passed else 1
    except (CheckError, OSError, ValueError, subprocess.SubprocessError, tarfile.TarError) as error:
        print(f"ERROR: {type(error).__name__}: {error}", file=sys.stderr)
        return 1
    finally:
        if temporary is not None:
            temporary.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())

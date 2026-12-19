#!/usr/bin/env python3
"""Explicitly fetch pinned upstream inputs, or inventory their local offline cache.

No upstream build scripts are executed. Missing execution adapters remain gaps.
Only the fetch subcommand performs network operations.
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import functools
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time

from conformance import LATEX2E_SUPPORT_PATTERNS, LATEX2E_SUITES

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "target/conformance/upstream"
LOCK = ROOT / "conformance/upstreams.lock.json"
CATALOG = ROOT / "conformance/upstream.json"
MAX_LOG = 8 * 1024 * 1024


class CorpusError(Exception):
    pass


def write_json(path, value, newline=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline=newline) as stream:
        stream.write(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def contained(root, relative):
    relative = Path(relative)
    if relative.is_absolute() or ".." in relative.parts:
        raise CorpusError(f"expected a contained relative path: {relative}")
    result = (root / relative).resolve()
    if not result.is_relative_to(root.resolve()):
        raise CorpusError(f"path escapes its intended directory: {relative}")
    return result


def relative(path):
    return path.resolve().relative_to(ROOT).as_posix()


def digest(path):
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def load_lock():
    value = json.loads(LOCK.read_text(encoding="utf-8"))
    if value.get("version") != 1 or not isinstance(value.get("upstreams"), list):
        raise CorpusError("lock requires version:1 and an upstreams array")
    seen = set()
    for item in value["upstreams"]:
        identity = item.get("id", "")
        if not re.fullmatch(r"[a-z0-9][a-z0-9-]{0,63}", identity) or identity in seen:
            raise CorpusError(f"invalid or duplicate upstream identity: {identity!r}")
        seen.add(identity)
        if not re.fullmatch(r"https://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+\.git", item.get("remote", "")):
            raise CorpusError(f"expected an explicit primary GitHub HTTPS remote: {identity}")
        if not re.fullmatch(r"[0-9a-f]{40}", item.get("revision", "")):
            raise CorpusError(f"expected a full commit SHA: {identity}")
        if not item.get("sparse") or not all(isinstance(path, str) for path in item["sparse"]):
            raise CorpusError(f"missing sparse paths: {identity}")
        for path in item["sparse"]:
            contained(ROOT, path)
    return value["upstreams"]


def stop_owned(proc, metadata):
    if proc.poll() is not None:
        return
    if os.name == "nt":
        killed = subprocess.run(
            ["taskkill.exe", "/PID", str(proc.pid), "/T", "/F"],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=15,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        metadata["treeKill"] = {"exit": killed.returncode, "output": killed.stdout.decode(errors="replace")}
    else:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    try:
        proc.wait(timeout=15)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=15)


def git(args, cwd, records, label, timeout=60, allowed=(0,), network=False):
    """Keep per-command PIDs and logs; terminate only our live process group."""
    records.mkdir(parents=True, exist_ok=True)
    number = len(list(records.glob("*.process.json")))
    stem = records / f"{number:03d}-{label}"
    record = stem.with_suffix(".process.json")
    stdout_path, stderr_path = stem.with_suffix(".stdout.log"), stem.with_suffix(".stderr.log")
    command = ["git", "-c", "core.longpaths=true", "-c", "core.fsmonitor=false",
               "-c", "gc.auto=0", "-c", "maintenance.auto=false",
               "-c", "advice.detachedHead=false", *args]
    environment = dict(os.environ, GIT_TERMINAL_PROMPT="0", GCM_INTERACTIVE="never", GIT_NO_LAZY_FETCH="0" if network else "1")
    metadata = {"argv": command, "cwd": str(cwd), "startedUtc": dt.datetime.now(dt.timezone.utc).isoformat()}
    started = time.monotonic()
    with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
        process = subprocess.Popen(
            command, cwd=cwd, stdout=stdout, stderr=stderr, env=environment,
            creationflags=(subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW) if os.name == "nt" else 0,
            start_new_session=os.name != "nt",
        )
        metadata["pid"] = process.pid
        write_json(record, metadata)
        try:
            while process.poll() is None:
                if time.monotonic() - started > timeout:
                    metadata["timedOut"] = True
                    stop_owned(process, metadata)
                    break
                if stdout_path.stat().st_size > MAX_LOG or stderr_path.stat().st_size > MAX_LOG:
                    metadata["logLimit"] = True
                    stop_owned(process, metadata)
                    break
                time.sleep(0.05)
        finally:
            if process.poll() is None:
                stop_owned(process, metadata)
            metadata.update(exit=process.returncode, stopped=process.poll() is not None,
                            elapsedSeconds=round(time.monotonic() - started, 4))
            write_json(record, metadata)
    output = stdout_path.read_bytes()
    if process.returncode not in allowed or metadata.get("timedOut") or metadata.get("logLimit"):
        detail = stderr_path.read_text(encoding="utf-8", errors="replace")[-3000:]
        raise CorpusError(f"git {label} failed for {cwd.name}: {detail}; logs: {relative(records)}")
    return output.decode("utf-8", errors="strict").strip()


def repository(item, records, create=False):
    cache_root = contained(ROOT, "target/conformance/upstream")
    path = contained(cache_root, item["id"])
    fresh = not path.exists()
    if fresh:
        if not create:
            raise CorpusError(f"missing cache for {item['id']}; run fetch explicitly")
        path.mkdir(parents=True)
        git(["init", "--quiet"], path, records, "init")
        git(["remote", "add", "origin", item["remote"]], path, records, "add-origin")
        # Pin the checkout line endings explicitly: the catalog hashes and
        # byte counts are defined on the Windows-autocrlf form, with each
        # upstream repository's .gitattributes deciding which files stay LF.
        git(["config", "core.autocrlf", "true"], path, records, "autocrlf")
        git(["config", "core.safecrlf", "false"], path, records, "safecrlf")
    if not (path / ".git").is_dir() or (path / ".git").resolve().parent != path:
        raise CorpusError(f"cache must be its own ordinary Git checkout: {path}")
    top = Path(git(["rev-parse", "--show-toplevel"], path, records, "toplevel")).resolve()
    if top != path:
        raise CorpusError(f"cache resolves to another Git checkout: {path}")
    remote = git(["remote", "get-url", "origin"], path, records, "remote")
    if remote != item["remote"]:
        raise CorpusError(f"remote mismatch for {item['id']}: {remote!r}")
    dirty = git(["status", "--porcelain=v1", "--untracked-files=all"], path, records, "status")
    if dirty:
        raise CorpusError(f"cache has local changes; preserve or move it manually: {path}\n{dirty[:1000]}")
    head = git(["rev-parse", "--verify", "HEAD"], path, records, "head", allowed=(0, 128))
    if head and head != item["revision"]:
        raise CorpusError(f"revision mismatch for {item['id']}; expected {item['revision']}, found {head}; no reset was attempted")
    if not head and not create:
        raise CorpusError(f"unfinished cache for {item['id']}; run fetch explicitly")
    if head and not create:
        selected = git(["sparse-checkout", "list"], path, records, "sparse-list").splitlines()
        if sorted(selected) != sorted(item["sparse"]):
            raise CorpusError(f"sparse selection differs from the lock for {item['id']}; run fetch explicitly to update this clean cache")
    return path, head


def fetch(item, records, timeout):
    path, head = repository(item, records, create=True)
    if head:
        selected = git(["sparse-checkout", "list"], path, records, "sparse-list").splitlines()
        if sorted(selected) != sorted(item["sparse"]):
            git(["sparse-checkout", "set", "--cone", *item["sparse"]], path, records, "refresh-sparse", timeout=timeout, network=True)
            repository(item, records)
        print(f"CACHED {item['id']} {head}", flush=True)
        return
    # Configure sparse paths before the first checkout. Cone mode also keeps
    # every ancestor's root files, including licenses and build configuration.
    git(["config", "remote.origin.promisor", "true"], path, records, "promisor")
    git(["config", "remote.origin.partialclonefilter", "blob:none"], path, records, "filter")
    git(["sparse-checkout", "init", "--cone"], path, records, "sparse-init")
    git(["sparse-checkout", "set", "--cone", *item["sparse"]], path, records, "sparse-paths")
    git(["-c", "protocol.version=2", "fetch", "--depth=1", "--filter=blob:none", "--no-tags", "origin", item["revision"]],
        path, records, "fetch", timeout=timeout, network=True)
    # Lazy fetching of selected missing blobs is confined to this explicitly
    # requested fetch operation. Normal inventory never checks out files.
    git(["-c", "core.longpaths=true", "checkout", "--detach", item["revision"]],
        path, records, "checkout", timeout=timeout, network=True)
    repository(item, records)
    print(f"FETCHED {item['id']} {item['revision']}", flush=True)


def metadata(path, cache):
    return {"path": relative(path), "sourcePath": path.relative_to(cache).as_posix(),
            "sha256": digest(path), "bytes": path.stat().st_size}


def tree_metadata(path, stage, patterns=("*",)):
    """Pin membership and bytes without duplicating hundreds of file records."""
    if not path.is_dir():
        raise CorpusError(f"missing pinned upstream runtime directory: {path}; fetch all required pinned upstreams first")
    files = sorted({item for pattern in patterns for item in path.glob(pattern) if item.is_file()},
                   key=lambda item: item.relative_to(path).as_posix())
    members = [(item.relative_to(path).as_posix(), digest(item)) for item in files]
    if not members:
        raise CorpusError(f"pinned upstream runtime file set is empty: {path}")
    encoded = json.dumps(members, ensure_ascii=True, separators=(",", ":")).encode("ascii")
    return {"path": relative(path), "stage": stage, "patterns": list(patterns),
            "files": len(members), "sha256": hashlib.sha256(encoded).hexdigest()}


@functools.lru_cache(maxsize=1024)
def configuration_paths(directory, cache):
    parent = directory
    module = cache
    while parent != cache:
        if (parent / "build.lua").is_file():
            module = parent
            break
        parent = parent.parent
    files = {candidate for candidate in (cache / "build.lua", cache / "build-config.lua", module / "build.lua") if candidate.is_file()}
    files.update(candidate for candidate in module.glob("config*.lua") if candidate.is_file())
    return module, sorted(files, key=lambda path: path.as_posix().lower())


def case_id(upstream, path):
    stem = re.sub(r"[^A-Za-z0-9_.-]", "-", path.stem)[:48]
    unique = hashlib.sha256(path.as_posix().encode()).hexdigest()[:12]
    return f"upstream.{upstream}.{stem}.{unique}"


def baseline(path):
    extension = ".tlg" if path.suffix == ".lvt" else ".tpf"
    preferred = path.with_suffix(".pdftex" + extension)
    generic = path.with_suffix(extension)
    expectation = path.with_suffix(".lve") if path.suffix == ".lvt" else None
    choices = [candidate for candidate in (preferred, generic) if candidate.is_file()]
    if choices:
        return choices[0], "engine-reference" if choices[0] == preferred else "generic-reference"
    if expectation is not None and expectation.is_file():
        return expectation, "generated-expectation-input"
    return None, "missing-reference"


def latex3_format_runtime_trees(cache):
    texmf = cache / "texmf/tex"
    return [tree_metadata(cache / "l3kernel", "expl3", ("*.dtx", "*.ins")),
            tree_metadata(cache / "support", "expl3", ("docstrip.tex",)),
            tree_metadata(cache / "support", "format-support", ("texsys.cfg", "hyphen.cfg", "UShyphen.tex")),
            tree_metadata(texmf / "latex/base", "base"),
            tree_metadata(texmf / "generic/unicode-data", "unicode"),
            tree_metadata(texmf / "generic/pdftex", "pdftex", ("glyphtounicode.tex",)),
            tree_metadata(texmf / "generic/tex-ini-files", "pdftex-config", ("pdftexconfig.tex",)),
            tree_metadata(texmf / "latex/tex-ini-files", "latex-config", ("latex.ini",)),
            tree_metadata(cache / "support", "job-support", ("regression-test.cfg", "sRGB_v4_ICC_preference.icc")),
            tree_metadata(texmf / "latex/l3build", "job-support", ("regression-test.tex",)),
            tree_metadata(cache / "l3kernel/testfiles/support", "job-support", ("**/*",)),
            tree_metadata(cache, "provenance", ("build-config.lua", "LICENSE")),
            tree_metadata(cache / "l3kernel", "provenance", ("build.lua", "README.md")),
            tree_metadata(CACHE / "l3build", "normalizer", ("l3build-check.lua", "l3build-async.lua", "l3build-variables.lua", "LICENSE"))]


def add_latex2e_adapter(result, cache):
    source = Path(result["sourcePath"])
    for profile, suite in LATEX2E_SUITES.items():
        review = suite.review(source)
        if review is None or suite.upstream != result["upstream"]:
            continue
        if suite.upstream == "latex3":
            trees = latex3_format_runtime_trees(cache)
            if suite.support_trees is not None:
                trees += [tree_metadata(cache / directory, "job-support", patterns)
                          for directory, patterns in suite.support_trees]
            if suite.config:
                resolution = f"reviewed one-pass {suite.module}/{suite.config} pdftex DVI source-log protocol"
            else:
                resolution = "reviewed one-pass l3kernel/pdftex DVI source-log protocol"
        else:
            base_cache = CACHE / "latex2e" if suite.upstream == "l3build" else cache
            trees = [tree_metadata(base_cache / "base", "base"),
                     tree_metadata(base_cache / "support", "base", (
                         "glyphtounicode.tex", "hyphen.cfg", "UShyphen.tex", "ot1lmr.fd", "t1lmr.fd", "t1lmss.fd", "t1lmtt.fd", "ts1lmr.fd")),
                     tree_metadata(base_cache / "required/firstaid", "firstaid"),
                     tree_metadata(base_cache / "texmf/tex/latex/l3kernel", "expl3"),
                     tree_metadata(base_cache / "texmf/tex/generic/unicode-data", "unicode")]
            if suite.support_trees is None:
                trees += [tree_metadata(base_cache / "support", "job-support", LATEX2E_SUPPORT_PATTERNS),
                          tree_metadata(base_cache / "base/testfiles/helpers", "job-support")]
            else:
                support_cache = cache if suite.upstream == "l3build" else base_cache
                trees += [tree_metadata(support_cache / directory, "job-support", patterns)
                          for directory, patterns in suite.support_trees]
            if suite.upstream == "l3build":
                trees.append(tree_metadata(base_cache / "support", "job-support", ("etex.sty",)))
            trees += [tree_metadata(base_cache, "provenance", ("build-config.lua", "LICENSE")),
                      tree_metadata(CACHE / "l3build", "normalizer", ("l3build-check.lua", "l3build-async.lua", "l3build-variables.lua", "LICENSE"))]
            passes = {1: "one-pass", 2: "two-pass", 3: "three-pass"}.get(suite.checkruns, f"{suite.checkruns}-pass")
            prefix = f"{suite.module}/" if suite.module else ""
            config = f" ({prefix}{suite.config})" if suite.config else ""
            if suite.upstream == "l3build":
                resolution = f"reviewed {passes} {prefix}build.lua l3build source-log protocol"
            else:
                resolution = f"reviewed {passes} {prefix}pdftex{config} source-log protocol"
        if review.pdf_output:
            if suite.upstream == "latex3":
                raise CorpusError("reviewed PDF output mode requires the LaTeX2e l3build runtime")
            trees.append(tree_metadata(CACHE / "latex2e" / "texmf/tex/generic/tex-ini-files",
                                       "pdftex-config", ("pdftexconfig.tex",)))
            resolution += " with PDF output mode"
        if suite.package:
            provenance_stage = "package-provenance" if suite.upstream == "latex3" else "provenance"
            package_module = suite.package.module or suite.module
            trees.append(tree_metadata(cache / package_module, "package-unpack", suite.package.source_patterns))
            trees += [tree_metadata(cache / directory, "package-unpack", patterns)
                      for directory, patterns in suite.package.extra_sources]
            provenance_module = suite.module if suite.upstream == "l3build" else package_module
            trees += [tree_metadata(cache / provenance_module, provenance_stage, ("build.lua", "README.md", "manifest.txt")),
                      tree_metadata(CACHE / "l3build", "provenance", ("l3build-unpack.lua",))]
        result["adapter"] = {"profile": profile, "max_tokens": 512000000,
                             "l3build": {"checkruns": suite.checkruns, "configuration": suite.configuration,
                                         "runtime_trees": trees}}
        if review.managed_outputs:
            result["adapter"]["managed_outputs"] = list(review.managed_outputs)
        if review.typeset:
            result["adapter"]["l3build"]["typeset"] = True
        if review.diagnostics:
            result["adapter"]["l3build"]["diagnostics"] = True
        if review.compare_final_pass:
            result["adapter"]["l3build"]["compare_final_pass"] = True
        if review.pdf_output:
            result["adapter"]["l3build"]["pdf_output"] = True
        result["configuration"]["resolution"] = f"{resolution}; other configurations remain inventory-only"
        return


def test_case(item, path, cache, config_index):
    expected, expected_kind = baseline(path)
    module, configs = configuration_paths(path.parent, cache)
    for configuration in configs:
        key = relative(configuration)
        if key not in config_index:
            config_index[key] = metadata(configuration, cache)
    extension = ".tlg" if path.suffix == ".lvt" else ".tpf"
    baselines = sorted(path.parent.glob(path.stem + ".*" + extension))
    generic = path.with_suffix(extension)
    if generic.is_file():
        baselines.insert(0, generic)
    result = {
        "id": case_id(item["id"], path.relative_to(cache)),
        "suite": ["upstream", item["id"], "l3build"],
        "path": relative(path), "sourcePath": path.relative_to(cache).as_posix(),
        "upstream": item["id"], "revision": item["revision"],
        "remote": item["remote"], "sha256": digest(path),
        "expectedfile": relative(expected) if expected else None,
        "expectedSha256": digest(expected) if expected else None,
        "expectedKind": expected_kind, "baselineEngine": "pdftex",
        "targetprofile": "source-format", "kind": "l3build-log" if path.suffix == ".lvt" else "l3build-pdf",
        "baselines": [metadata(candidate, cache) for candidate in baselines],
        "configuration": {"module": module.relative_to(cache).as_posix(),
                          "files": [relative(candidate) for candidate in configs],
                          "resolution": "inventory-only; Lua configuration and exclusion rules have not been executed"},
        "license": item["license"],
    }
    if item["id"] == "l3build" and path.relative_to(cache).as_posix() == "testfiles-plain/plain-pdftex.lvt":
        # A reviewed bounded protocol, not a general Lua-configuration evaluator.
        # All executed Lua/docstrip inputs are pinned along with the test/log.
        runtime = [cache / name for name in ("l3build-check.lua", "l3build-async.lua", "l3build-variables.lua",
                                             "l3build.dtx", "l3build.ins", "build.lua", "config-plain.lua", "LICENSE")]
        result["adapter"] = {
            "profile": "l3build-plain", "workspace": relative(path.parent),
            "expect": {"exit": "nonzero"},
            "extra_files": {relative(path.parent / "support/regression-test.cfg"): "regression-test.cfg"},
            "l3build": {"configuration": "config-plain.lua", "checkruns": 1,
                        "runtime_files": [metadata(candidate, cache) for candidate in runtime],
                        "support_files": [metadata(path.parent / "support/regression-test.cfg", cache)]},
        }
        result["configuration"]["resolution"] = "reviewed bounded config-plain/pdftex protocol; other configurations remain inventory-only"
    if item["id"] == "latex3" and result["sourcePath"] == "l3kernel/testfiles-plain/m3plain002.lvt":
        trees = [tree_metadata(cache / "l3kernel", "kernel", ("*.dtx", "*.ins")),
                 tree_metadata(cache / "support", "kernel", ("docstrip.tex",)),
                 tree_metadata(cache / "support", "job-support", ("regression-test.cfg",)),
                 tree_metadata(cache / "texmf/tex/latex/l3build", "job-support", ("regression-test.tex",)),
                 tree_metadata(cache / "texmf/tex/generic/unicode-data", "unicode"),
                 tree_metadata(cache, "provenance", ("build-config.lua", "LICENSE")),
                 tree_metadata(cache / "l3kernel", "provenance", ("build.lua", "config-plain.lua")),
                 tree_metadata(CACHE / "l3build", "normalizer", ("l3build-check.lua", "l3build-async.lua", "LICENSE"))]
        result["adapter"] = {"profile": "l3build-plain", "max_tokens": 512000000,
                             "l3build": {"checkruns": 1, "configuration": "l3kernel/config-plain.lua",
                                         "runtime_trees": trees}}
        result["configuration"]["resolution"] = "reviewed one-pass plain/pdftex log and explicit error continuation protocol"
    if item["id"] in {"latex2e", "latex3", "l3build"}:
        add_latex2e_adapter(result, cache)
    return result


def protocol(item, cache, name, source, driver, expected, stages):
    path = cache / source
    expected_path = cache / expected if expected else None
    return {
        "id": f"upstream.texlive-source.{name}", "suite": ["upstream", "texlive-source"],
        "path": relative(path), "sourcePath": source, "upstream": item["id"],
        "revision": item["revision"], "remote": item["remote"], "sha256": digest(path),
        "expectedfile": relative(expected_path) if expected_path else None,
        "expectedSha256": digest(expected_path) if expected_path else None,
        "targetprofile": "protocol", "kind": "multi-stage-protocol", "license": item["license"],
        "protocol": {"driver": metadata(cache / driver, cache), "stages": stages,
                     "readiness": "UNADAPTED; preserved upstream protocol is not a single-file exit-code check"},
    }


def texlive_cases(item, cache):
    base = "texk/web2c/"
    trip = protocol(item, cache, "trip", base + "triptrap/trip.tex", base + "triptest.test", base + "triptrap/trip.log", [
        "PLtoTF and TFtoPL roundtrip of trip.pl",
        "INITEX with trip1.in, deliberately erroring transcript and trip.fmt capture",
        "Restored format with trip2.in; compare trip.log, trip.fot and tripos.tex",
        "DVItype level 2 at 72.27 dpi; compare trip.typ using only documented permitted normalization",
    ])
    etrip = protocol(item, cache, "etrip", base + "etexdir/etrip/etrip.tex", base + "etexdir/etriptest.test", base + "etexdir/etrip/etrip.log", [
        "TRIP in e-TeX compatibility mode, including format capture and restoration",
        "TRIP in e-TeX extended mode; compare compatibility and extended results",
        "etrip.pl PL/TFM roundtrip, etrip2.in INITEX and etrip3.in restored execution",
        "Compare etrip.log, etrip.out, terminal transcript and normalized DVItype result",
    ])
    expanded = protocol(item, cache, "expanded", base + "pdftexdir/tests/expanded.tex", base + "pdftexdir/expanded.test", base + "pdftexdir/tests/expanded.txt", [
        "INITEX/e-TeX source execution", "Compare the entire START..END diagnostic transcript with expanded.txt",
    ])
    expanded["targetprofile"] = "source-initex"
    expanded["kind"] = "source-regression"
    expanded["adapter"] = {
        "profile": "source-initex", "workspace": relative(cache / (base + "pdftexdir/tests")),
        "expect": {"exit": "nonzero", "transcript": {
            "path": expanded["expectedfile"], "channel": "tex-events", "start": "START", "end": "END",
        }},
    }
    expanded["protocol"]["readiness"] = "ADAPTED to exact complete pinned transcript; currently missing engine diagnostics remain compatibility gaps"
    image = protocol(item, cache, "pdfimage", base + "pdftexdir/tests/pdfimage.tex", base + "pdftexdir/pdfimage.test", None, [
        "INITEX using shared tests/basic.tex, capture pdfimage.fmt", "Restore format and exercise JPEG, PDF and PNG image inclusion",
    ])
    partoken = protocol(item, cache, "partoken", base + "tests/partoken-ok.tex", base + "pdftexdir/tests/partoken.test", None, [
        "Run partoken-ok.tex and require success", "Run partoken-xfail.tex and require its intended failure",
    ])
    return [trip, etrip, expanded, image, partoken]


def inventory(items, records, output):
    cases, upstreams = [], []
    configs = {}
    for item in items:
        cache, _ = repository(item, records / item["id"])
        tracked = git(["ls-files", "-z"], cache, records / item["id"], "tracked")
        files = [contained(cache, name) for name in tracked.split("\0") if name]
        present = [path for path in files if path.is_file()]
        missing = [name for name in item["sparse"] if name != "." and not (cache / name).is_dir()]
        # Historic bundle directories can disappear at a pinned upstream
        # revision. Report their absence rather than claiming empty coverage.
        for profile, suite in LATEX2E_SUITES.items():
            if suite.upstream != item["id"]:
                continue
            reviewed = cache / suite.module / suite.testfiles
            absent = sorted(name for name in suite.cases if not (reviewed / name).is_file())
            if absent:
                raise CorpusError(f"reviewed {profile} cases are missing from pinned {item['id']}: {', '.join(absent[:8])}")
            if suite.config and not (cache / suite.module / suite.config).is_file():
                raise CorpusError(f"reviewed {profile} configuration is missing from pinned {item['id']}: {suite.config}")
        tests = [path for path in present if path.suffix in (".lvt", ".pvt")]
        cases.extend(test_case(item, path, cache, configs) for path in tests)
        protocol_count = 0
        if item["id"] == "texlive-source":
            protocols = texlive_cases(item, cache)
            cases.extend(protocols)
            protocol_count = len(protocols)
        notices = [metadata(cache / name, cache) for name in item["notices"] if (cache / name).is_file()]
        expectations = [metadata(path, cache) for path in present if path.suffix == ".lve"]
        upstreams.append({"id": item["id"], "remote": item["remote"], "revision": item["revision"],
                          "cache": relative(cache), "license": item["license"], "notices": notices,
                          "missingNotices": [name for name in item["notices"] if not (cache / name).is_file()],
                          "sparse": item["sparse"], "missingSparseDirectories": missing,
                          "presentTrackedFiles": len(present), "lvtCases": sum(path.suffix == ".lvt" for path in tests),
                          "pvtCases": sum(path.suffix == ".pvt" for path in tests),
                          "protocolOrSourceCases": protocol_count, "expectationInputs": expectations,
                          "testScripts": [metadata(path, cache) for path in present if path.suffix == ".test"]})
        print(f"CATALOG {item['id']}: {len(tests)} l3build inputs, {protocol_count} protocol/source cases, {len(expectations)} expectation inputs", flush=True)
    cases.sort(key=lambda case: case["id"])
    if len({case["id"] for case in cases}) != len(cases):
        raise CorpusError("catalog case identities collided")
    lock_digest = hashlib.sha256(LOCK.read_bytes().replace(b"\r\n", b"\n")).hexdigest()
    result = {"version": 1, "lockSha256": lock_digest, "upstreams": upstreams,
              "configurations": [configs[key] for key in sorted(configs)], "cases": cases,
              "scope": "Pinned input inventory and explicit adapters; discovered or unadapted inputs are not compatibility passes"}
    write_json(output, result, newline="\r\n")
    print(f"WROTE {relative(output)}: {len(cases)} cases, {sum('adapter' in case for case in cases)} explicit adapters", flush=True)
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("fetch", "catalog", "verify"))
    parser.add_argument("--upstream", action="append", help="select upstream id (repeatable)")
    parser.add_argument("--timeout", type=float, default=180, help="bound each fetch/checkout command in seconds")
    parser.add_argument("--output", type=Path, default=CATALOG)
    args = parser.parse_args(argv)
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    run_id = dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%S") + f"-{os.getpid()}"
    records = contained(ROOT, "target/conformance/corpus-runs/" + run_id)
    records.mkdir(parents=True, exist_ok=False)
    try:
        items = load_lock()
        if args.upstream:
            unknown = set(args.upstream) - {item["id"] for item in items}
            if unknown:
                raise CorpusError(f"unknown upstream ids: {sorted(unknown)}")
            items = [item for item in items if item["id"] in args.upstream]
        if args.command == "fetch":
            for item in items:
                fetch(item, records / item["id"], args.timeout)
        if args.command == "verify":
            for item in items:
                repository(item, records / item["id"])
                print(f"VERIFIED {item['id']} {item['revision']}", flush=True)
        else:
            output = args.output.resolve()
            if not output.is_relative_to(ROOT):
                raise CorpusError("catalog output must stay within this workspace")
            if args.upstream and output == CATALOG:
                raise CorpusError("a partial inventory needs --output; the complete checked-in catalog is preserved")
            inventory(items, records, output)
        write_json(records / "result.json", {"complete": True, "command": args.command, "upstreams": [item["id"] for item in items]})
        return 0
    except (CorpusError, OSError, ValueError, subprocess.SubprocessError) as error:
        write_json(records / "result.json", {"complete": False, "error": str(error)})
        print(f"corpus: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())

#!/usr/bin/env python3
"""Run portable public WASM and framed-LSP contracts locally, without services.

Requires built native binaries and (unless --only lsp) the built TypeScript/WASM
package plus Node. Missing required artifacts are errors, never no-op passes.
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "conformance/fixtures/editor"
SUFFIX = ".exe" if os.name == "nt" else ""
JOURNAL = b"\\def\\Generated{second snapshot DiskProbe}\n"
MAX_LOG = 16 * 1024 * 1024


class CheckError(Exception):
    pass


def require(condition, message):
    if not condition:
        raise CheckError(message)


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stop_owned(process, metadata):
    if process.poll() is not None:
        return
    if os.name == "nt":
        try:
            killed = subprocess.run(["taskkill.exe", "/PID", str(process.pid), "/T", "/F"],
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=10,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            metadata["treeKill"] = {"exit": killed.returncode, "output": killed.stdout.decode(errors="replace")}
        except (OSError, subprocess.SubprocessError) as error:
            metadata["treeKillError"] = str(error)
    else:
        try:
            os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=10)


def run_process(command, cwd, directory, label, timeout):
    stdout_path, stderr_path = directory / (label + ".stdout.log"), directory / (label + ".stderr.log")
    metadata = {"argv": [str(part) for part in command], "cwd": str(cwd),
                "startedUtc": dt.datetime.now(dt.timezone.utc).isoformat()}
    started = time.monotonic()
    with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
        process = subprocess.Popen(metadata["argv"], cwd=cwd, stdout=stdout, stderr=stderr,
                                   creationflags=(subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW) if os.name == "nt" else 0,
                                   start_new_session=os.name != "nt")
        metadata["pid"] = process.pid
        write_json(directory / (label + ".process.json"), metadata)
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
                time.sleep(0.025)
        finally:
            if process.poll() is None:
                stop_owned(process, metadata)
            metadata.update(exit=process.returncode, stopped=process.poll() is not None,
                            elapsedSeconds=round(time.monotonic() - started, 4))
            write_json(directory / (label + ".process.json"), metadata)
    require(not metadata.get("timedOut") and not metadata.get("logLimit"), f"{label} exceeded its resource bound")
    return metadata


class LspClient:
    def __init__(self, executable, workspace, artifacts, timeout):
        self.artifacts, self.timeout = artifacts, timeout
        self.messages, self.errors = [], []
        self.events = queue.Queue()
        self.sequence = 0
        self.stderr_path = artifacts / "lsp.stderr.log"
        self.stderr = self.stderr_path.open("wb")
        try:
            self.process = subprocess.Popen([str(executable)], cwd=workspace, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            stderr=self.stderr, creationflags=(subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW) if os.name == "nt" else 0,
                                            start_new_session=os.name != "nt")
        except OSError:
            self.stderr.close()
            raise
        self.metadata = {"argv": [str(executable)], "cwd": str(workspace), "pid": self.process.pid,
                         "startedUtc": dt.datetime.now(dt.timezone.utc).isoformat()}
        write_json(artifacts / "lsp.process.json", self.metadata)
        self.thread = threading.Thread(target=self.read_frames, daemon=True)
        self.thread.start()

    def read_frames(self):
        try:
            total = 0
            while True:
                header = {}
                for _ in range(32):
                    line = self.process.stdout.readline(8193)
                    if not line:
                        self.events.put({"_eof": True})
                        return
                    require(len(line) <= 8192, "oversized LSP header")
                    if line in (b"\r\n", b"\n"):
                        break
                    key, value = line.decode("ascii").split(":", 1)
                    header[key.lower()] = value.strip()
                else:
                    raise CheckError("too many LSP headers")
                length = int(header["content-length"])
                require(0 <= length <= MAX_LOG, "invalid LSP frame length")
                data = bytearray()
                while len(data) < length:
                    block = self.process.stdout.read(length - len(data))
                    require(block, "truncated LSP frame")
                    data.extend(block)
                total += length
                require(total <= MAX_LOG and len(self.messages) < 2000, "LSP output limit exceeded")
                message = json.loads(data)
                self.messages.append(message)
                self.events.put(message)
        except (CheckError, OSError, ValueError, KeyError) as error:
            self.errors.append(str(error))
            self.events.put({"_readerError": str(error)})

    def send(self, method, params=None, identity=None):
        require(self.process.poll() is None, "LSP process exited before a request")
        value = {"jsonrpc": "2.0", "method": method, "params": params}
        if identity is not None:
            value["id"] = identity
        payload = json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        self.process.stdin.write(b"Content-Length: " + str(len(payload)).encode("ascii") + b"\r\n\r\n" + payload)
        self.process.stdin.flush()

    def next_event(self, deadline):
        require(self.stderr_path.stat().st_size <= MAX_LOG, "LSP stderr output limit exceeded")
        remaining = deadline - time.monotonic()
        require(remaining > 0, "LSP request or notification deadline expired")
        try:
            message = self.events.get(timeout=min(remaining, 0.25))
        except queue.Empty:
            require(not self.errors and self.process.poll() is None, "LSP reader failed or process exited")
            return None
        require(not message.get("_readerError"), f"invalid LSP framing: {message.get('_readerError')}")
        require(not message.get("_eof"), "unexpected LSP EOF")
        return message

    def request(self, method, params=None):
        self.sequence += 1
        identity = self.sequence
        self.send(method, params, identity)
        deadline = time.monotonic() + self.timeout
        while True:
            message = self.next_event(deadline)
            if message is not None and message.get("id") == identity:
                return message

    def wait(self, predicate, since=0):
        deadline = time.monotonic() + self.timeout
        while True:
            found = predicate(self.messages[since:])
            if found:
                return found
            self.next_event(deadline)

    def open(self, path, text, version=1):
        self.send("textDocument/didOpen", {"textDocument": {"uri": path.as_uri(), "languageId": "latex", "version": version, "text": text}})

    def change(self, path, text, version):
        self.send("textDocument/didChange", {"textDocument": {"uri": path.as_uri(), "version": version}, "contentChanges": [{"text": text}]})

    def compile(self, source, output):
        return self.request("workspace/executeCommand", {"command": "latech.compile", "arguments": [{"uri": source.as_uri(), "output": str(output)}]})

    def close(self):
        try:
            if self.process.poll() is None:
                stop_owned(self.process, self.metadata)
        finally:
            self.metadata.update(exit=self.process.poll(), stopped=self.process.poll() is not None)
            self.thread.join(timeout=2)
            for stream in (self.process.stdin, self.process.stdout):
                if stream and not stream.closed:
                    stream.close()
            self.stderr.close()
            write_json(self.artifacts / "lsp.process.json", self.metadata)
            write_json(self.artifacts / "lsp.messages.json", self.messages)


def diagnostics(messages, uri=None, version=None):
    found = []
    for message in messages:
        if message.get("method") != "textDocument/publishDiagnostics":
            continue
        params = message.get("params", {})
        if (uri is None or params.get("uri") == uri) and (version is None or params.get("version") == version):
            found.extend(params.get("diagnostics", []))
    return found


def lsp_checks(args, directory, native_pdf, cases):
    workspace = directory / "lsp-project"
    shutil.copytree(FIXTURES, workspace)
    source, package, generated = (workspace / name for name in ("main.tex", "probe.sty", "generated.tex"))
    main_text, package_text = source.read_text(encoding="utf-8"), package.read_text(encoding="utf-8")
    sentinel = b"Background analysis preserves this journal.\n"
    generated.write_bytes(sentinel)
    protected = workspace / "protected.pdf"
    protected.write_bytes(native_pdf.read_bytes())
    protected_bytes = protected.read_bytes()
    client = LspClient(args.lsp, workspace, directory, args.timeout)
    state = {"mainVersion": 1, "packageVersion": 1}

    def record(identity, action):
        try:
            cases.append({"id": identity, "status": "PASS", "observations": action()})
        except (CheckError, OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            cases.append({"id": identity, "status": "FAIL", "reason": f"{type(error).__name__}: {error}"})

    def initialization():
        response = client.request("initialize", {"processId": None, "rootUri": workspace.as_uri(), "capabilities": {}})
        capabilities = response.get("result", {}).get("capabilities", {})
        require("latech.compile" in capabilities.get("executeCommandProvider", {}).get("commands", []), "compile command was not advertised")
        client.send("initialized", {})
        start = len(client.messages)
        client.open(source, main_text)
        client.wait(lambda messages: any(item.get("source") == "latech compiler" and "Frontend background reached compiler" in item.get("message", "") for item in diagnostics(messages, source.as_uri(), 1)), start)
        require(not any(item.get("severity") == 1 for item in diagnostics(client.messages[start:], source.as_uri())), "valid main document has error diagnostics")
        require(generated.read_bytes() == sentinel and protected.read_bytes() == protected_bytes, "background compiler persisted output")
        return {"pid": client.process.pid, "mainUri": source.as_uri(), "backgroundJournalPreserved": True}

    def overlay_compile():
        overlay = package_text.replace("DiskProbe", "OverlayProbe").replace("\\endinput", "\\PackageWarning{probe}{Unsaved package reached compiler}\n\\endinput")
        state["overlay"] = overlay
        start = len(client.messages)
        client.open(package, overlay)
        client.wait(lambda messages: any("Unsaved package reached compiler" in item.get("message", "") for item in diagnostics(messages)), start)
        require(generated.read_bytes() == sentinel, "unsaved dependency background analysis changed the journal")
        result = client.compile(source, workspace / "overlay.pdf")
        require("result" in result, f"overlay compile failed: {result}")
        data = result["result"]
        require(data.get("mainSource") == 0 and data.get("sources", [])[0].get("uri") == source.as_uri(), "compile response lost its main source identity")
        require(all(item.get("managed") is False for item in data["sources"]), "ordinary LSP inputs were marked managed")
        require(generated.read_bytes() == JOURNAL.replace(b"DiskProbe", b"OverlayProbe"), "compile did not execute the unsaved dependency")
        require(sha(workspace / "overlay.pdf") != sha(native_pdf), "unsaved dependency had no PDF effect")
        require(package.read_text(encoding="utf-8") == package_text, "editor overlay was written to its disk input")
        require(data.get("generatedFiles", [])[0].get("text", "").encode() == generated.read_bytes(), "LSP journal differs from actual persisted bytes")
        write_json(directory / "lsp-overlay-result.json", data)
        return {"pdfSha256": sha(workspace / "overlay.pdf"), "journal": generated.read_text(encoding="utf-8"), "diskDependencyPreserved": True}

    def failure_preservation():
        before = generated.read_bytes()
        failure = main_text.replace("\\begin{document}", "\\errmessage{Frontend intentional failure}\n\\begin{document}")
        state["mainVersion"] += 1
        start = len(client.messages)
        client.change(source, failure, state["mainVersion"])
        client.wait(lambda messages: any(item.get("code") == "C0001" and "Frontend intentional failure" in item.get("message", "") for item in diagnostics(messages, source.as_uri(), state["mainVersion"])), start)
        require(generated.read_bytes() == before, "failed background compile changed the journal")
        result = client.compile(source, protected)
        require("error" in result and "Frontend intentional failure" in result["error"].get("message", ""), "explicit failure did not return its compiler error")
        require(generated.read_bytes() == before and protected.read_bytes() == protected_bytes, "failed compile changed an existing output")
        state["mainVersion"] += 1
        client.change(source, main_text, state["mainVersion"])
        collision = client.compile(source, source)
        require("error" in collision and source.read_text(encoding="utf-8") == main_text, "compile overwrote its main input")
        require(generated.read_bytes() == before and protected.read_bytes() == protected_bytes, "output collision persisted staged effects")
        return {"compileError": result["error"], "collisionError": collision["error"], "pdfAndJournalPreserved": True}

    def utf16_dependency_error():
        prefix = "\\message{😀}"
        line = prefix + "\\errmessage{Utf16 dependency failure}"
        broken = state.get("overlay", package_text).replace("\\endinput", line + "\n\\endinput")
        state["packageVersion"] += 1
        start = len(client.messages)
        before = generated.read_bytes()
        client.change(package, broken, state["packageVersion"])
        found = client.wait(lambda messages: next((item for item in diagnostics(messages, source.as_uri()) if item.get("code") == "C0001" and "Utf16 dependency failure" in item.get("message", "")), None), start)
        locations = [item.get("location", {}) for item in found.get("relatedInformation", [])]
        location = next((item for item in locations if item.get("uri") == package.as_uri()), None)
        require(location is not None, "included-source error lacks a physical dependency location")
        wanted = {"line": broken[:broken.index(line)].count("\n"), "character": len(prefix.encode("utf-16-le")) // 2}
        require(location["range"]["start"] == wanted, f"dependency location uses wrong UTF-16 position: {location} != {wanted}")
        require(generated.read_bytes() == before and protected.read_bytes() == protected_bytes, "diagnosing an unsaved dependency persisted outputs")
        return {"rootRange": found["range"], "dependencyLocation": location, "expectedUtf16Start": wanted}

    def special_scope():
        path = workspace / "catalog.tex"
        text = path.read_text(encoding="utf-8")
        client.open(path, text)
        line = text.splitlines()[1]
        start = line.index("\\special")
        common = {"textDocument": {"uri": path.as_uri()}}
        completion = client.request("textDocument/completion", {**common, "position": {"line": 1, "character": start + len("\\special")}})
        items = completion.get("result", [])
        if isinstance(items, dict):
            items = items.get("items", [])
        require(any(item.get("label") == "\\special" for item in items), "special completion is missing")
        hover = client.request("textDocument/hover", {**common, "position": {"line": 1, "character": start + 2}})
        content = hover.get("result", {}).get("contents", {})
        value = content.get("value", "") if isinstance(content, dict) else str(content)
        require(all(fragment in value for fragment in (
            "Source execution", "Source PDF rejects specials by default",
            "bounded dvips backend", "authorized header resources", "Unknown executed operations fail",
        )), "special hover blurs default rejection and explicit bounded backend support")
        changed = text.replace("\\begin{document}", "\\special{unsupported-backend}\n\\begin{document}")
        begin = len(client.messages)
        client.change(path, changed, 2)
        diagnostic = client.wait(lambda messages: next((item for item in diagnostics(messages, path.as_uri(), 2) if item.get("code") == "C0001" and "special" in item.get("message", "").lower()), None), begin)
        return {"completion": "\\special", "hover": value, "actualCompilerBoundary": diagnostic["message"]}

    def restore_disk():
        client.send("textDocument/didClose", {"textDocument": {"uri": package.as_uri()}})
        state["mainVersion"] += 1
        client.change(source, main_text, state["mainVersion"])
        result = client.compile(source, workspace / "restored.pdf")
        require("result" in result, f"disk compile failed after closing the overlay: {result}")
        require(sha(workspace / "restored.pdf") == sha(native_pdf), "closing the dependency overlay did not restore native disk output")
        require(generated.read_bytes() == JOURNAL, "closing the dependency overlay left virtual contents in the output journal")
        require(package.read_text(encoding="utf-8") == package_text and source.read_text(encoding="utf-8") == main_text, "editor verification changed disk sources")
        data = result["result"]
        origin = data["generatedFiles"][0]["origin"]
        require(origin["uri"] == source.as_uri(), "generated-file origin does not refer to the actual main document")
        require(data["mainSource"] == 0 and all(item["managed"] is False for item in data["sources"]), "restored response lost ordinary source metadata")
        write_json(directory / "lsp-restored-result.json", data)
        return {"sha256": sha(workspace / "restored.pdf"), "journal": generated.read_text(encoding="utf-8"), "generatedOrigin": origin}

    def shutdown():
        response = client.request("shutdown")
        require(response.get("result", "missing") is None, f"unexpected shutdown response: {response}")
        client.send("exit")
        client.process.stdin.close()
        client.process.wait(timeout=args.timeout)
        require(client.process.returncode == 0 and not client.errors, "LSP failed to shut down cleanly")
        client.stderr.flush()
        require(client.stderr_path.read_bytes() == b"", "LSP wrote unexpected stderr")
        return {"pid": client.process.pid, "exit": client.process.returncode, "stopped": client.process.poll() is not None}

    try:
        for identity, action in [
            ("lsp-initialize-and-background-readonly", initialization),
            ("lsp-unsaved-dependency-execution", overlay_compile),
            ("lsp-failure-and-collision-preservation", failure_preservation),
            ("lsp-included-source-utf16-diagnostics", utf16_dependency_error),
            ("lsp-special-completion-hover-and-boundary", special_scope),
            ("lsp-close-overlay-restores-disk", restore_disk),
            ("lsp-clean-shutdown", shutdown),
        ]:
            record(identity, action)
            print(f"{cases[-1]['status']:5} {identity}", flush=True)
    finally:
        client.close()
    return client.metadata


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--only", choices=("both", "wasm", "lsp"), default="both")
    parser.add_argument("--cli", type=Path, default=ROOT / ("target/debug/latech" + SUFFIX))
    parser.add_argument("--lsp", type=Path, default=ROOT / ("target/debug/latech-lsp" + SUFFIX))
    parser.add_argument("--wasm", type=Path, default=ROOT / "packages/latech-math/latech_wasm.wasm")
    parser.add_argument("--bridge", type=Path, default=ROOT / "packages/latech-math/dist/index.js")
    parser.add_argument("--node", default=shutil.which("node"))
    parser.add_argument("--timeout", type=float, default=20)
    parser.add_argument("--run-id")
    args = parser.parse_args(argv)
    if args.timeout <= 0:
        parser.error("timeout must be positive")
    identity = args.run_id or dt.datetime.now(dt.timezone.utc).strftime("%Y%m%dT%H%M%S") + f"-{os.getpid()}"
    if not re.fullmatch(r"[A-Za-z0-9_.-]+", identity):
        parser.error("invalid run id")
    directory = ROOT / "target/conformance/frontend" / identity
    directory.mkdir(parents=True, exist_ok=False)
    cases, processes = [], []
    expected_count = (5 if args.only in ("both", "wasm") else 0) + (7 if args.only in ("both", "lsp") else 0)
    report = {"version": 1, "complete": False, "scope": args.only, "runId": identity,
              "expectedCases": expected_count, "cases": cases, "processes": processes}
    try:
        args.cli, args.lsp, args.wasm, args.bridge = [path.resolve() for path in (args.cli, args.lsp, args.wasm, args.bridge)]
        require(args.cli.is_file(), f"missing native compiler: {args.cli}; build latech-cli first")
        if args.only in ("both", "lsp"):
            require(args.lsp.is_file(), f"missing language server: {args.lsp}; build latech-lsp first")
        if args.only in ("both", "wasm"):
            require(args.node and Path(args.node).is_file(), "Node is unavailable; provide --node <executable>")
            require(args.wasm.is_file() and args.bridge.is_file(), "WASM or TypeScript bridge is unavailable; build scripts/build-wasm.ps1 first, or provide --wasm and --bridge")
        workspace = directory / "native-project"
        shutil.copytree(FIXTURES, workspace)
        native_pdf = workspace / "native.pdf"
        baseline = run_process([args.cli, "compile", workspace / "main.tex", "-o", native_pdf], workspace, directory, "native-baseline", args.timeout)
        processes.append(baseline)
        require(baseline["exit"] == 0 and native_pdf.is_file(), "native baseline compile failed; inspect native-baseline.stderr.log")
        require((workspace / "generated.tex").read_bytes() == JOURNAL, "native baseline did not publish the expected final journal")
        report["nativeBaseline"] = {"sha256": sha(native_pdf), "bytes": native_pdf.stat().st_size, "journal": JOURNAL.decode()}
        if args.only in ("both", "wasm"):
            artifacts = directory / "wasm"
            artifacts.mkdir()
            process = run_process([args.node, ROOT / "conformance/check-wasm.mjs", args.wasm, args.bridge, FIXTURES, native_pdf, artifacts], ROOT, directory, "node-wasm", args.timeout)
            processes.append(process)
            require((artifacts / "report.json").is_file(), "Node did not produce a WASM check report")
            wasm = json.loads((artifacts / "report.json").read_text(encoding="utf-8"))
            require(process["exit"] == 0 or not wasm.get("passed"), "Node returned failure despite a passing WASM report")
            report["wasmReportPassed"] = wasm.get("passed") is True
            cases.extend(wasm["cases"])
            for case in wasm["cases"]:
                print(f"{case['status']:5} {case['id']}", flush=True)
        if args.only in ("both", "lsp"):
            processes.append(lsp_checks(args, directory, native_pdf, cases))
        report["complete"] = True
        report["passed"] = len(cases) == expected_count and all(case["status"] == "PASS" for case in cases) and report.get("wasmReportPassed", args.only == "lsp")
    except (CheckError, OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        cases.append({"id": "frontend-availability-or-setup", "status": "ERROR", "reason": f"{type(error).__name__}: {error}"})
        report["passed"] = False
        print(cases[-1]["reason"], file=sys.stderr)
    finally:
        write_json(directory / "report.json", report)
    print(f"{sum(case['status'] == 'PASS' for case in cases)}/{len(cases)} frontend contracts passed; artifacts: {directory}")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())

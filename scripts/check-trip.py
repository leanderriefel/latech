#!/usr/bin/env python3
"""Local TRIP and e-TRIP protocol adapter with exact difference artifacts.

The upstream protocol scripts are the source of truth for line normalization.
This adapter stages the unchanged inputs, runs the native CLI, reconstructs
ordered log and terminal event transcripts, applies the pinned sed filters, and
writes complete unified diffs for every comparison. It never changes reference
files or treats a filtered difference as a pass.
"""
from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_REFERENCE = ROOT / "target/conformance/upstream/texlive-source/texk/web2c"
DEFAULT_CATALOG = ROOT / "conformance/upstream.json"
TRIP_LAYOUT = {"error_line": "64", "half_error_line": "32", "max_print_line": "72"}
TRIP_FILES = (
    "triptrap/trip.tex",
    "triptrap/trip.pl",
    "triptrap/trip1.in",
    "triptrap/trip2.in",
    "triptrap/tripin.log",
    "triptrap/trip.log",
    "triptrap/trip.fot",
    "triptrap/trip.typ",
    "triptrap/tripos.tex",
    "triptest.test",
)
ETRIP_FILES = TRIP_FILES + (
    "etexdir/etrip/etrip.tex",
    "etexdir/etrip/etrip.pl",
    "etexdir/etrip/etrip1.in",
    "etexdir/etrip/etrip2.in",
    "etexdir/etrip/etrip3.in",
    "etexdir/etrip/etripin.log",
    "etexdir/etrip/etrip.log",
    "etexdir/etrip/etrip.fot",
    "etexdir/etrip/etrip.typ",
    "etexdir/etrip/etrip.out",
    "etexdir/etriptest.test",
)
PINNED_CASES = {"trip": "upstream.texlive-source.trip", "etrip": "upstream.texlive-source.etrip"}


class HarnessError(Exception):
    pass


# ---------------------------------------------------------------------------
# Exact upstream sed-filter interpreter (the filter subset used by triptest)
# ---------------------------------------------------------------------------


@dataclass
class SedCommand:
    kind: str
    address: str | None = None
    regex: re.Pattern[str] | None = None
    replacement: str | None = None
    delimiter: str = "/"
    global_flag: bool = False


def _unescaped_delimiter(text: str, start: int, delimiter: str) -> int:
    index = start
    while index < len(text):
        if text[index] == "\\":
            index += 2
            continue
        if text[index] == delimiter:
            return index
        index += 1
    raise HarnessError("unterminated sed command")


def _sed_bre_to_python(pattern: str) -> str:
    out: list[str] = []
    index = 0
    while index < len(pattern):
        char = pattern[index]
        if char == "\\":
            index += 1
            if index >= len(pattern):
                out.append(r"\\")
                break
            escaped = pattern[index]
            if escaped == "\n":
                out.append("\n")
            elif escaped in "(){}|+?":
                out.append(escaped)
            else:
                out.append(re.escape(escaped))
            index += 1
        elif char in "(){}|+?":
            out.append("\\" + char)
            index += 1
        elif char == "[":
            end = index + 1
            cls = "["
            if end < len(pattern) and pattern[end] == "^":
                cls += "^"
                end += 1
            if end < len(pattern) and pattern[end] == "]":
                cls += r"\]"
                end += 1
            while end < len(pattern) and pattern[end] != "]":
                if pattern[end] == "\\" and end + 1 < len(pattern):
                    cls += re.escape(pattern[end + 1])
                    end += 2
                else:
                    cls += pattern[end]
                    end += 1
            if end >= len(pattern):
                raise HarnessError("unterminated sed character class")
            out.append(cls + "]")
            index = end + 1
        else:
            out.append(char)
            index += 1
    return "".join(out)


def _expand_sed_replacement(replacement: str, match: re.Match[str], delimiter: str) -> str:
    out: list[str] = []
    index = 0
    while index < len(replacement):
        char = replacement[index]
        if char == "\\":
            index += 1
            if index >= len(replacement):
                break
            escaped = replacement[index]
            if escaped == "&":
                out.append("&")
            elif escaped == delimiter:
                out.append(delimiter)
            elif escaped == "\n":
                out.append("\n")
            elif escaped.isdigit():
                out.append(match.group(int(escaped)) or "")
            else:
                out.append(escaped)
            index += 1
        elif char == "&":
            out.append(match.group(0))
            index += 1
        else:
            out.append(char)
            index += 1
    return "".join(out)


def parse_sed_filter(script: str) -> list[SedCommand]:
    raw_lines = script.splitlines()
    commands: list[SedCommand] = []
    buffer: str | None = None
    for raw in raw_lines:
        if buffer is None:
            stripped = raw.lstrip(" \t")
            if not stripped or stripped.startswith("#"):
                continue
            buffer = stripped
        else:
            buffer += "\n" + raw
        backslashes = len(buffer) - len(buffer.rstrip("\\"))
        if backslashes % 2 == 1:
            continue
        command = buffer
        buffer = None
        if command.startswith("s") and len(command) > 1:
            delimiter = command[1]
            pattern_end = _unescaped_delimiter(command, 2, delimiter)
            replacement_end = _unescaped_delimiter(command, pattern_end + 1, delimiter)
            pattern = command[2:pattern_end]
            replacement = command[pattern_end + 1:replacement_end]
            flags = command[replacement_end + 1:]
            if flags not in ("", "g"):
                raise HarnessError(f"unsupported sed flags: {flags!r}")
            commands.append(SedCommand(
                kind="sub",
                regex=re.compile(_sed_bre_to_python(pattern)),
                replacement=replacement,
                delimiter=delimiter,
                global_flag="g" in flags,
            ))
        elif command.startswith("/") and command.endswith("/d") and len(command) >= 4:
            delimiter = "/"
            pattern_end = _unescaped_delimiter(command, 1, delimiter)
            if command[pattern_end + 1:] != "d":
                raise HarnessError(f"unsupported sed address command: {command!r}")
            commands.append(SedCommand(
                kind="delete",
                regex=re.compile(_sed_bre_to_python(command[1:pattern_end])),
            ))
        elif command in (":l", "N", "$!b l"):
            commands.append(SedCommand(kind="control", address=command))
        else:
            raise HarnessError(f"unsupported sed command: {command!r}")
    if buffer is not None:
        raise HarnessError("unterminated sed command at end of script")
    return commands


def apply_sed_filter(text: str, script: str) -> str:
    commands = parse_sed_filter(script)
    trailing_newline = text.endswith("\n")
    lines = text.splitlines()
    control = any(command.kind == "control" for command in commands)
    if control:
        # filter1 branches through N until EOF, building one pattern space.
        pattern = "\n".join(lines)
        for command in commands:
            if command.kind == "sub" and command.regex is not None:
                pattern = re.sub(
                    command.regex.pattern,
                    lambda match, command=command: _expand_sed_replacement(
                        command.replacement or "", match, command.delimiter
                    ),
                    pattern,
                    count=0 if command.global_flag else 1,
                    flags=re.S,
                )
        return pattern + ("\n" if trailing_newline and lines else "")
    out: list[str] = []
    for line in lines:
        deleted = False
        for command in commands:
            if command.kind == "delete":
                if command.regex is not None and command.regex.search(line):
                    deleted = True
                    break
            elif command.kind == "sub":
                if command.regex is None:
                    continue
                line = command.regex.sub(
                    lambda match, command=command: _expand_sed_replacement(
                        command.replacement or "", match, command.delimiter
                    ),
                    line,
                    count=0 if command.global_flag else 1,
                )
        if not deleted:
            out.append(line)
    return "\n".join(out) + ("\n" if trailing_newline and lines else "")


def extract_here_doc(path: Path, name: str) -> str:
    lines = path.read_text(encoding="utf-8").splitlines()
    blocks: list[str] = []
    index = 0
    marker = f"cat >{name} <<-\\_EOF"
    append = f"cat >>{name} <<-\\_EOF"
    while index < len(lines):
        stripped = lines[index].strip()
        if stripped in (marker, append):
            index += 1
            block: list[str] = []
            while index < len(lines) and lines[index].strip() != "_EOF":
                block.append(lines[index])
                index += 1
            blocks.append("\n".join(block))
        index += 1
    if not blocks:
        raise HarnessError(f"missing {name!r} here-doc in {path}")
    return "\n".join(blocks) + "\n"


# ---------------------------------------------------------------------------
# Latech diagnostic-event transcript reconstruction
# ---------------------------------------------------------------------------


@dataclass
class Event:
    severity: str
    label: str
    lines: list[str]

    @property
    def text(self) -> str:
        return "\n".join(self.lines)

    @property
    def log_only(self) -> bool:
        return self.label.endswith(" (log)")

    @property
    def terminal_only(self) -> bool:
        return self.label.endswith(" (terminal)")


EVENT_RE = re.compile(
    r"^(?:(?:.+):[0-9]+:[0-9]+: )?(error|warning): (TeX [^:]+): (.*)$"
)
BREAK_RE = re.compile(
    r"^(?:(?:.+):[0-9]+:[0-9]+: )?(?:error|warning|note): "
    r"|^(?:Expanded |Executed |Initialization execution|Shipped source page|Saved native format|latech: )"
)


def parse_events(stderr: str) -> list[Event]:
    events: list[Event] = []
    current: Event | None = None
    for line in stderr.splitlines():
        match = EVENT_RE.match(line)
        if match:
            if current is not None:
                events.append(current)
            current = Event(match.group(1), match.group(2), [match.group(3)])
        elif current is not None:
            if BREAK_RE.match(line):
                events.append(current)
                current = None
            else:
                current.lines.append(line)
        elif BREAK_RE.match(line):
            current = None
    if current is not None:
        events.append(current)
    return events


def transcript(events: list[Event], channel: str) -> str:
    selected = []
    for event in events:
        if channel == "log" and event.terminal_only:
            continue
        if channel == "terminal" and event.log_only:
            continue
        selected.append(event.text)
    return "\n".join(selected) + ("\n" if selected else "")


def log_transcript(stderr: str) -> str:
    return transcript(parse_events(stderr), "log")


def terminal_transcript(stderr: str) -> str:
    return transcript(parse_events(stderr), "terminal")


# ---------------------------------------------------------------------------
# Reference, comparison and protocol execution
# ---------------------------------------------------------------------------


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return sha256_bytes(path.read_bytes())


def resolve_reference(path: Path) -> Path:
    candidates = [path, path / "texk/web2c", path / "web2c"]
    for candidate in candidates:
        if (candidate / "triptrap/trip.tex").is_file():
            return candidate.resolve()
    raise HarnessError(
        f"reference directory has no triptrap/trip.tex: {path}; "
        "fetch the pinned corpus with blood run latech.scripts.conformance_corpus.main -- fetch or pass --reference-dir"
    )


def verify_reference(reference: Path, catalog: Path | None, required: tuple[str, ...]) -> dict:
    missing = [name for name in required if not (reference / name).is_file()]
    if missing:
        raise HarnessError("missing local TeX Live reference file(s): " + ", ".join(missing))
    files = {}
    for name in required:
        path = reference / name
        files[name] = {"sha256": sha256_file(path), "bytes": path.stat().st_size}
    pinned = {}
    if catalog is not None and catalog.is_file():
        data = json.loads(catalog.read_text(encoding="utf-8"))
        by_id = {case.get("id"): case for case in data.get("cases", [])}
        for protocol, case_id in PINNED_CASES.items():
            case = by_id.get(case_id)
            if case is None:
                continue
            for source_key, hash_key in (("path", "sha256"), ("expectedfile", "expectedSha256")):
                source_path = case.get(source_key)
                expected = case.get(hash_key)
                if not source_path or not expected:
                    continue
                relative = source_path
                if "texk/web2c/" in relative:
                    relative = relative.split("texk/web2c/", 1)[1]
                candidate = reference / relative
                if candidate.is_file() and sha256_file(candidate) != expected:
                    raise HarnessError(
                        f"reference file differs from pinned catalog: {candidate}"
                    )
            pinned[protocol] = {
                "id": case_id,
                "revision": case.get("revision"),
                "expected": case.get("expectedfile"),
                "expectedSha256": case.get("expectedSha256"),
            }
    return {"root": str(reference), "files": files, "pinned": pinned}


def change_counts(expected: list[str], actual: list[str]) -> dict:
    matcher = difflib.SequenceMatcher(a=expected, b=actual, autojunk=False)
    counts = {"missingLines": 0, "extraLines": 0, "replacedBlocks": 0,
              "expectedLines": len(expected), "actualLines": len(actual)}
    for tag, i1, i2, j1, j2 in matcher.get_opcodes():
        if tag == "delete":
            counts["missingLines"] += i2 - i1
        elif tag == "insert":
            counts["extraLines"] += j2 - j1
        elif tag == "replace":
            counts["replacedBlocks"] += 1
            counts["missingLines"] += i2 - i1
            counts["extraLines"] += j2 - j1
    return counts


def unified_diff(expected: list[str], actual: list[str], fromfile: str, tofile: str) -> str:
    lines = list(difflib.unified_diff(expected, actual, fromfile=fromfile, tofile=tofile, lineterm=""))
    return ("\n".join(lines) + "\n") if lines else ""


def write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def clean_directory(path: Path) -> None:
    if path.exists():
        shutil.rmtree(path)
    path.mkdir(parents=True)


class TripHarness:
    def __init__(self, args: argparse.Namespace, reference: Path):
        self.args = args
        self.reference = reference
        self.work = Path(args.work_dir).resolve()
        self.binary = Path(args.binary).resolve()
        if not self.binary.is_file():
            raise HarnessError(f"native binary does not exist: {self.binary}")
        self.tools = self._resolve_tools()
        self.trip_filter = extract_here_doc(reference / "triptest.test", "filter")
        self.etrip_filter = extract_here_doc(reference / "etexdir/etriptest.test", "filter")
        self.etrip_filter1 = extract_here_doc(reference / "etexdir/etriptest.test", "filter1")
        self.report: dict = {
            "version": 1,
            "binary": {"path": str(self.binary), "sha256": sha256_file(self.binary)},
            "workDir": str(self.work),
            "protocols": [],
            "summary": {},
        }

    def _resolve_tools(self) -> dict:
        bin_dir = Path(self.args.reference_bin).resolve() if self.args.reference_bin else None
        tools = {}
        for name in ("pltotf", "tftopl", "dvitype"):
            candidate = None
            if bin_dir is not None:
                for suffix in ("", ".exe"):
                    path = bin_dir / (name + suffix)
                    if path.is_file():
                        candidate = str(path)
                        break
            if candidate is None:
                candidate = shutil.which(name)
            tools[name] = candidate
        return tools

    def environment(self, protocol: str) -> dict[str, str]:
        env = {
            key: value for key, value in os.environ.items()
            if key not in {"SOURCE_DATE_EPOCH", "FORCE_SOURCE_DATE", "TEXMFCNF",
                           "TEXINPUTS", "TFMFONTS", "TEXFONTMAPS",
                           "error_line", "half_error_line", "max_print_line"}
        }
        config_dir = self.reference / ("etexdir/etrip" if protocol == "etrip" else "triptrap")
        env.update({
            "LANG": "C",
            "LC_ALL": "C",
            "LANGUAGE": "C",
            "TEXMFCNF": str(config_dir),
            "TEXINPUTS": ".",
            "TFMFONTS": ".",
            "TEXFONTMAPS": "triptrap",
            **TRIP_LAYOUT,
        })
        return env

    def run_process(self, stage_dir: Path, protocol: str, name: str, argv: list[str],
                    timeout: int, allow_missing: bool = False) -> dict:
        stdout_path = stage_dir / f"{name}.stdout"
        stderr_path = stage_dir / f"{name}.stderr"
        try:
            result = subprocess.run(
                argv,
                cwd=stage_dir,
                env=self.environment(protocol),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                timeout=timeout,
                check=False,
            )
        except FileNotFoundError as error:
            if allow_missing:
                return {"argv": argv, "missing": True, "error": str(error)}
            return {"argv": argv, "exit": None, "launchError": str(error)}
        except subprocess.TimeoutExpired as error:
            stdout_path.write_bytes(error.stdout or b"")
            stderr_path.write_bytes(error.stderr or b"")
            return {"argv": argv, "exit": None, "timeout": True,
                    "stdoutArtifact": str(stdout_path.relative_to(self.work)),
                    "stderrArtifact": str(stderr_path.relative_to(self.work))}
        stdout_path.write_bytes(result.stdout)
        stderr_path.write_bytes(result.stderr)
        return {
            "argv": argv,
            "exit": result.returncode,
            "stdoutArtifact": str(stdout_path.relative_to(self.work)),
            "stderrArtifact": str(stderr_path.relative_to(self.work)),
            "stdoutSha256": sha256_bytes(result.stdout),
            "stderrSha256": sha256_bytes(result.stderr),
            "stdout": result.stdout.decode("utf-8", errors="replace"),
            "stderr": result.stderr.decode("utf-8", errors="replace"),
        }

    def compare(self, stage_dir: Path, comparison_id: str, reference_path: Path,
                actual: str, filter_script: str | None, normalization: str) -> dict:
        expected_raw = reference_path.read_text(encoding="utf-8").replace("\r\n", "\n")
        actual_raw = actual.replace("\r\n", "\n")
        if filter_script is not None:
            expected_norm = apply_sed_filter(expected_raw, filter_script)
            actual_norm = apply_sed_filter(actual_raw, filter_script)
        else:
            expected_norm, actual_norm = expected_raw, actual_raw
        expected_lines = expected_raw.splitlines()
        actual_lines = actual_raw.splitlines()
        normalized_expected = expected_norm.splitlines()
        normalized_actual = actual_norm.splitlines()
        raw_counts = change_counts(expected_lines, actual_lines)
        norm_counts = change_counts(normalized_expected, normalized_actual)
        raw_diff = unified_diff(expected_lines, actual_lines,
                                f"reference/{reference_path.name}", f"actual/{comparison_id}.raw")
        norm_diff = unified_diff(normalized_expected, normalized_actual,
                                 f"reference/{reference_path.name}", f"actual/{comparison_id}.normalized")
        raw_path = stage_dir / f"{comparison_id}.raw.diff"
        norm_path = stage_dir / f"{comparison_id}.normalized.diff"
        write_text(raw_path, raw_diff)
        write_text(norm_path, norm_diff)
        write_text(stage_dir / f"{comparison_id}.normalized.expected", expected_norm)
        write_text(stage_dir / f"{comparison_id}.normalized.actual", actual_norm)
        status = "PASS" if expected_norm == actual_norm else "FAIL"
        if not actual_raw.strip():
            status = "FAIL"
        return {
            "id": comparison_id,
            "status": status,
            "reference": str(reference_path.relative_to(self.reference)),
            "referenceSha256": sha256_file(reference_path),
            "normalization": normalization,
            "rawDiffArtifact": str(raw_path.relative_to(self.work)),
            "normalizedDiffArtifact": str(norm_path.relative_to(self.work)),
            "rawCounts": raw_counts,
            "normalizedCounts": norm_counts,
            "normalizedSha256": sha256_bytes(actual_norm.encode("utf-8")),
            "expectedNormalizedSha256": sha256_bytes(expected_norm.encode("utf-8")),
        }

    def compare_bytes(self, reference_path: Path, actual_path: Path, comparison_id: str) -> dict:
        expected = reference_path.read_bytes()
        actual = actual_path.read_bytes() if actual_path.is_file() else None
        status = "PASS" if actual == expected else "FAIL"
        return {
            "id": comparison_id,
            "status": status,
            "reference": str(reference_path.relative_to(self.reference)),
            "expectedSha256": sha256_bytes(expected),
            "expectedBytes": len(expected),
            "actualSha256": sha256_bytes(actual) if actual is not None else None,
            "actualBytes": len(actual) if actual is not None else None,
        }

    def stage_font(self, stage_dir: Path, protocol: str, pl_name: str) -> dict:
        source_pl = stage_dir / pl_name
        tfm_name = source_pl.with_suffix(".tfm").name
        roundtrip = stage_dir / (source_pl.stem + ".roundtrip.pl")
        missing = [name for name in ("pltotf", "tftopl") if not self.tools[name]]
        if missing:
            return {
                "id": f"{protocol}.fonts",
                "status": "MISSING_TOOL",
                "reason": "missing reference tool(s): " + ", ".join(missing),
                "tfm": tfm_name,
            }
        first = self.run_process(stage_dir, protocol, f"{protocol}-pltotf",
                                 [self.tools["pltotf"], pl_name, tfm_name], self.args.timeout)
        second = None
        if first.get("exit") == 0 and (stage_dir / tfm_name).is_file():
            second = self.run_process(stage_dir, protocol, f"{protocol}-tftopl",
                                      [self.tools["tftopl"], tfm_name, roundtrip.name],
                                      self.args.timeout)
        expected_pl = self.reference / ("etexdir/etrip/etrip.pl" if protocol == "etrip" else "triptrap/trip.pl")
        exact = roundtrip.is_file() and roundtrip.read_bytes() == expected_pl.read_bytes()
        status = "PASS" if first.get("exit") == 0 and second and second.get("exit") == 0 and exact else "FAIL"
        result = {
            "id": f"{protocol}.fonts",
            "status": status,
            "pltotf": first,
            "tftopl": second,
            "plRoundTripMatches": exact,
            "tfm": tfm_name,
            "tfmSha256": sha256_file(stage_dir / tfm_name) if (stage_dir / tfm_name).is_file() else None,
            "expectedPlSha256": sha256_file(expected_pl),
        }
        return result

    def transcript_comparison(self, stage_dir: Path, protocol: str, process: dict,
                              comparison_id: str, reference_name: str, channel: str) -> dict:
        if process.get("stderr") is None:
            actual = ""
        else:
            actual = log_transcript(process["stderr"]) if channel == "log" else terminal_transcript(process["stderr"])
        reference_path = self.reference / reference_name
        filter_script = self.etrip_filter if protocol == "etrip" else self.trip_filter
        normalization = f"pinned upstream {'etriptest.test' if protocol == 'etrip' else 'triptest.test'} sed filter"
        result = self.compare(stage_dir, comparison_id, reference_path, actual, filter_script, normalization)
        if process.get("stderr") is not None:
            write_text(stage_dir / f"{comparison_id}.actual.{channel}.log", actual)
        return result

    def process_checks(self, process: dict, expected_nonzero: bool = True) -> list[dict]:
        failures = []
        if process.get("missing"):
            failures.append({"check": "tool", "status": "SKIP", "reason": process.get("error")})
        elif process.get("timeout"):
            failures.append({"check": "process", "status": "TIMEOUT"})
        elif process.get("launchError"):
            failures.append({"check": "process", "status": "ERROR", "reason": process["launchError"]})
        else:
            exit_code = process.get("exit")
            ok = (exit_code != 0) if expected_nonzero else (exit_code == 0)
            failures.append({
                "check": "exit",
                "status": "PASS" if ok else "FAIL",
                "expected": "nonzero" if expected_nonzero else 0,
                "actual": exit_code,
            })
        return failures

    def compare_dvitype(self, stage_dir: Path, protocol: str, dvi_name: str,
                        reference_typ: str, comparison_id: str) -> tuple[dict, dict]:
        if not self.tools["dvitype"]:
            process = {"missing": True, "error": "dvitype is not available"}
            return process, {"id": comparison_id, "status": "MISSING_TOOL",
                             "reason": "dvitype is not available"}
        process = self.run_process(
            stage_dir, protocol, comparison_id,
            [self.tools["dvitype"], "-output-level=2", "-dpi=72.27",
             "-page-start=*.*.*.*.*.*.*.*.*.*", dvi_name],
            self.args.timeout,
        )
        if process.get("stdout") is None:
            return process, {"id": comparison_id, "status": "ERROR",
                             "reason": "dvitype did not produce stdout"}
        typ_path = stage_dir / (Path(dvi_name).stem + ".typ")
        typ_path.write_text(process["stdout"], encoding="utf-8", newline="\n")
        filter_script = self.etrip_filter if protocol == "etrip" else self.trip_filter
        comparison = self.compare(
            stage_dir, comparison_id, self.reference / reference_typ,
            process["stdout"], filter_script,
            f"pinned upstream {'etriptest.test' if protocol == 'etrip' else 'triptest.test'} sed filter",
        )
        return process, comparison

    def run_trip(self) -> dict:
        protocol = "trip"
        stage_dir = self.work / "trip"
        clean_directory(stage_dir)
        for source, target in (
            ("triptrap/trip.tex", "trip.tex"),
            ("triptrap/trip.pl", "trip.pl"),
            ("triptrap/trip1.in", "trip1.in"),
            ("triptrap/trip2.in", "trip2.in"),
        ):
            shutil.copyfile(self.reference / source, stage_dir / target)
        stages: list[dict] = []
        fonts = self.stage_font(stage_dir, protocol, "trip.pl")
        stages.append(fonts)
        if fonts["status"] != "PASS":
            stages.append({"id": "trip.init", "status": "SKIP",
                           "reason": "trip.tfm was not produced by the pinned PL/TFM roundtrip"})
            return {"id": protocol, "stages": stages}

        init = self.run_process(
            stage_dir, protocol, "trip-init",
            [str(self.binary), "make-format", "trip.tex", "--input-mode", "classic-bytes",
             "--code-limits", "tex82", "--interaction=nonstopmode", "-o", "trip.ltf"],
            self.args.timeout,
        )
        init_checks = self.process_checks(init, expected_nonzero=True)
        init_format = stage_dir / "trip.ltf"
        init_checks.append({
            "check": "format-created",
            "status": "PASS" if init_format.is_file() and init_format.stat().st_size > 0 else "FAIL",
            "bytes": init_format.stat().st_size if init_format.is_file() else 0,
        })
        init_comparison = self.transcript_comparison(
            stage_dir, protocol, init, "trip.init.log", "triptrap/tripin.log", "log")
        stages.append({
            "id": "trip.init",
            "status": "PASS" if init_comparison["status"] == "PASS"
                and all(check["status"] == "PASS" for check in init_checks) else "FAIL",
            "process": {k: v for k, v in init.items() if k not in ("stdout", "stderr")},
            "checks": init_checks,
            "comparisons": [init_comparison],
        })
        if init_format.is_file() and init_format.stat().st_size > 0:
            for name in ("tripos.tex", "8terminal.tex"):
                (stage_dir / name).unlink(missing_ok=True)
            replay = self.run_process(
                stage_dir, protocol, "trip-replay-format",
                [str(self.binary), "run-format", "--format", "trip.ltf", "trip.tex",
                 "--interaction=nonstopmode", "--typeset",
                 "--managed-output", "tripos.tex", "--managed-output", "8terminal.tex"],
                self.args.timeout,
            )
            replay_checks = self.process_checks(replay, expected_nonzero=True)
            log_cmp = self.transcript_comparison(
                stage_dir, protocol, replay, "trip.replay.log", "triptrap/trip.log", "log")
            terminal_cmp = self.transcript_comparison(
                stage_dir, protocol, replay, "trip.replay.fot", "triptrap/trip.fot", "terminal")
            output_cmp = self.compare_bytes(
                self.reference / "triptrap/tripos.tex", stage_dir / "tripos.tex", "trip.tripos")
            generated = {}
            for name in ("tripos.tex", "8terminal.tex"):
                path = stage_dir / name
                generated[name] = {
                    "exists": path.is_file(),
                    "bytes": path.stat().st_size if path.is_file() else None,
                    "sha256": sha256_file(path) if path.is_file() else None,
                }
            replay_status = "PASS" if (
                replay_checks and all(c["status"] == "PASS" for c in replay_checks)
                and log_cmp["status"] == terminal_cmp["status"] == output_cmp["status"] == "PASS"
            ) else "FAIL"
            stages.append({
                "id": "trip.replay",
                "status": replay_status,
                "process": {k: v for k, v in replay.items() if k not in ("stdout", "stderr")},
                "checks": replay_checks,
                "comparisons": [log_cmp, terminal_cmp, output_cmp],
                "generatedFiles": generated,
            })

            for name in ("tripos.tex", "8terminal.tex", "trip.dvi"):
                (stage_dir / name).unlink(missing_ok=True)
            dvi_run = self.run_process(
                stage_dir, protocol, "trip-source-dvi",
                [str(self.binary), "source-dvi", "trip.tex", "--format", "trip.ltf",
                 "-o", "trip.dvi", "--interaction=nonstopmode",
                 "--managed-output", "tripos.tex", "--managed-output", "8terminal.tex"],
                self.args.timeout,
            )
            dvi_checks = self.process_checks(dvi_run, expected_nonzero=True)
            dvi_checks.append({
                "check": "dvi-created",
                "status": "PASS" if (stage_dir / "trip.dvi").is_file()
                    and (stage_dir / "trip.dvi").stat().st_size > 0 else "FAIL",
                "bytes": (stage_dir / "trip.dvi").stat().st_size if (stage_dir / "trip.dvi").is_file() else 0,
            })
            dvi_log = self.transcript_comparison(
                stage_dir, protocol, dvi_run, "trip.dvi.log", "triptrap/trip.log", "log")
            dvi_terminal = self.transcript_comparison(
                stage_dir, protocol, dvi_run, "trip.dvi.fot", "triptrap/trip.fot", "terminal")
            typ_process, typ_cmp = self.compare_dvitype(
                stage_dir, protocol, "trip.dvi", "triptrap/trip.typ", "trip.dvi.typ")
            dvi_status = "PASS" if (
                all(c["status"] == "PASS" for c in dvi_checks)
                and dvi_log["status"] == dvi_terminal["status"] == typ_cmp["status"] == "PASS"
            ) else "FAIL"
            stages.append({
                "id": "trip.dvi",
                "status": dvi_status,
                "process": {k: v for k, v in dvi_run.items() if k not in ("stdout", "stderr")},
                "dvitype": {k: v for k, v in typ_process.items() if k != "stdout"},
                "checks": dvi_checks,
                "comparisons": [dvi_log, dvi_terminal, typ_cmp],
            })
        return {"id": protocol, "stages": stages}

    def run_etrip(self) -> dict:
        protocol = "etrip"
        stage_dir = self.work / "etrip"
        clean_directory(stage_dir)
        copies = (
            ("etexdir/etrip/etrip.tex", "etrip.tex"),
            ("etexdir/etrip/etrip.pl", "etrip.pl"),
            ("etexdir/etrip/etrip1.in", "etrip1.in"),
            ("etexdir/etrip/etrip2.in", "etrip2.in"),
            ("etexdir/etrip/etrip3.in", "etrip3.in"),
            ("triptrap/trip.tex", "trip.tex"),
            ("triptrap/trip.pl", "trip.pl"),
            ("triptrap/trip1.in", "trip1.in"),
            ("triptrap/trip2.in", "trip2.in"),
        )
        for source, target in copies:
            shutil.copyfile(self.reference / source, stage_dir / target)
        stages: list[dict] = []
        fonts = self.stage_font(stage_dir, protocol, "etrip.pl")
        stages.append(fonts)
        stages.append({
            "id": "etrip.compatibility-trip",
            "status": "UNSUPPORTED",
            "reason": (
                "pinned cache has no ctrip/xtrip reference logs; the native engine always exposes "
                "e-TeX primitives and does not model the e-TeX compatibility-mode switch"
            ),
        })
        if fonts["status"] != "PASS":
            stages.append({"id": "etrip.init", "status": "SKIP",
                           "reason": "etrip.tfm was not produced by the pinned PL/TFM roundtrip"})
            return {"id": protocol, "stages": stages}

        init = self.run_process(
            stage_dir, protocol, "etrip-init",
            [str(self.binary), "make-format", "etrip.tex", "--input-mode", "classic-bytes",
             "--code-limits", "etex", "--interaction=nonstopmode", "-o", "etrip.ltf"],
            self.args.timeout,
        )
        init_checks = self.process_checks(init, expected_nonzero=True)
        init_format = stage_dir / "etrip.ltf"
        init_checks.append({
            "check": "format-created",
            "status": "PASS" if init_format.is_file() and init_format.stat().st_size > 0 else "FAIL",
            "bytes": init_format.stat().st_size if init_format.is_file() else 0,
        })
        init_comparison = self.transcript_comparison(
            stage_dir, protocol, init, "etrip.init.log", "etexdir/etrip/etripin.log", "log")
        stages.append({
            "id": "etrip.init",
            "status": "PASS" if init_comparison["status"] == "PASS"
                and all(check["status"] == "PASS" for check in init_checks) else "FAIL",
            "process": {k: v for k, v in init.items() if k not in ("stdout", "stderr")},
            "checks": init_checks,
            "comparisons": [init_comparison],
        })
        if init_format.is_file() and init_format.stat().st_size > 0:
            (stage_dir / "etrip.out").unlink(missing_ok=True)
            replay = self.run_process(
                stage_dir, protocol, "etrip-replay-format",
                [str(self.binary), "run-format", "--format", "etrip.ltf", "etrip.tex",
                 "--interaction=nonstopmode", "--typeset", "--managed-output", "etrip.out"],
                self.args.timeout,
            )
            replay_checks = self.process_checks(replay, expected_nonzero=True)
            log_cmp = self.transcript_comparison(
                stage_dir, protocol, replay, "etrip.replay.log", "etexdir/etrip/etrip.log", "log")
            terminal_cmp = self.transcript_comparison(
                stage_dir, protocol, replay, "etrip.replay.fot", "etexdir/etrip/etrip.fot", "terminal")
            output_cmp = self.compare_bytes(
                self.reference / "etexdir/etrip/etrip.out", stage_dir / "etrip.out", "etrip.out")
            replay_status = "PASS" if (
                all(c["status"] == "PASS" for c in replay_checks)
                and log_cmp["status"] == terminal_cmp["status"] == output_cmp["status"] == "PASS"
            ) else "FAIL"
            stages.append({
                "id": "etrip.replay",
                "status": replay_status,
                "process": {k: v for k, v in replay.items() if k not in ("stdout", "stderr")},
                "checks": replay_checks,
                "comparisons": [log_cmp, terminal_cmp, output_cmp],
            })

            for name in ("etrip.out", "etrip.dvi"):
                (stage_dir / name).unlink(missing_ok=True)
            dvi_run = self.run_process(
                stage_dir, protocol, "etrip-source-dvi",
                [str(self.binary), "source-dvi", "etrip.tex", "--format", "etrip.ltf",
                 "-o", "etrip.dvi", "--interaction=nonstopmode",
                 "--managed-output", "etrip.out"],
                self.args.timeout,
            )
            dvi_checks = self.process_checks(dvi_run, expected_nonzero=True)
            dvi_checks.append({
                "check": "dvi-created",
                "status": "PASS" if (stage_dir / "etrip.dvi").is_file()
                    and (stage_dir / "etrip.dvi").stat().st_size > 0 else "FAIL",
                "bytes": (stage_dir / "etrip.dvi").stat().st_size if (stage_dir / "etrip.dvi").is_file() else 0,
            })
            dvi_log = self.transcript_comparison(
                stage_dir, protocol, dvi_run, "etrip.dvi.log", "etexdir/etrip/etrip.log", "log")
            dvi_terminal = self.transcript_comparison(
                stage_dir, protocol, dvi_run, "etrip.dvi.fot", "etexdir/etrip/etrip.fot", "terminal")
            typ_process, typ_cmp = self.compare_dvitype(
                stage_dir, protocol, "etrip.dvi", "etexdir/etrip/etrip.typ", "etrip.dvi.typ")
            dvi_status = "PASS" if (
                all(c["status"] == "PASS" for c in dvi_checks)
                and dvi_log["status"] == dvi_terminal["status"] == typ_cmp["status"] == "PASS"
            ) else "FAIL"
            stages.append({
                "id": "etrip.dvi",
                "status": dvi_status,
                "process": {k: v for k, v in dvi_run.items() if k not in ("stdout", "stderr")},
                "dvitype": {k: v for k, v in typ_process.items() if k != "stdout"},
                "checks": dvi_checks,
                "comparisons": [dvi_log, dvi_terminal, typ_cmp],
            })
        return {"id": protocol, "stages": stages}

    def run(self, protocols: list[str]) -> dict:
        for protocol in protocols:
            self.report["protocols"].append(
                self.run_trip() if protocol == "trip" else self.run_etrip()
            )
        summary: dict[str, int] = {}
        for protocol in self.report["protocols"]:
            for stage in protocol["stages"]:
                summary[stage["status"]] = summary.get(stage["status"], 0) + 1
                for comparison in stage.get("comparisons", []):
                    key = f"comparison.{comparison['status']}"
                    summary[key] = summary.get(key, 0) + 1
        self.report["summary"] = summary
        return self.report


def print_summary(report: dict, show_diff: int) -> None:
    print(f"binary {report['binary']['path']} sha256={report['binary']['sha256']}")
    for protocol in report["protocols"]:
        print(f"protocol {protocol['id']}")
        for stage in protocol["stages"]:
            line = f"  {stage['id']}: {stage['status']}"
            if "reason" in stage:
                line += f" ({stage['reason']})"
            print(line)
            for check in stage.get("checks", []):
                if check["status"] not in ("PASS", "SKIP"):
                    print(f"    check {check['check']}: {check['status']} {check}")
            for comparison in stage.get("comparisons", []):
                counts = comparison.get("normalizedCounts")
                raw = comparison.get("rawCounts")
                detail = ""
                if counts:
                    detail = (
                        f" normalized missing={counts['missingLines']} extra={counts['extraLines']}"
                        f" replaced={counts['replacedBlocks']}"
                    )
                if raw:
                    detail += (
                        f" raw missing={raw['missingLines']} extra={raw['extraLines']}"
                        f" replaced={raw['replacedBlocks']}"
                    )
                print(f"    {comparison['id']}: {comparison['status']}{detail}")
                artifact = comparison.get("normalizedDiffArtifact")
                if artifact:
                    print(f"      diff: {report['workDir']}/{artifact}")
                    if show_diff and comparison["status"] == "FAIL":
                        path = Path(report["workDir"]) / artifact
                        if path.is_file():
                            lines = path.read_text(encoding="utf-8").splitlines()
                            for diff_line in lines[:show_diff]:
                                print("        " + diff_line)
                            if len(lines) > show_diff:
                                print(f"        ... {len(lines) - show_diff} more diff lines")
    print("summary: " + ", ".join(f"{key}={value}" for key, value in sorted(report["summary"].items())))


# ---------------------------------------------------------------------------
# Self-tests
# ---------------------------------------------------------------------------


def self_test() -> int:
    trip_script = (
        "\ts,^\\*\\*(\\./trip\\.tex ##,** \\&trip  trip \\\n"
        "\t(trip.tex ##,\n"
        "\ts/ (TeX Live 20[^)]*)//\n"
        "\ts/(preloaded format=.*tex)/(INITEX)/\n"
        "\ts/format=trip [^)][^)]*)/format=trip)/\n"
        "\ts/)  [0-9A-Z: ]*$/)/\n"
        "\ts/ 16341\\.999.*fil/ 16342.0fil/\n"
        "\ts/[1-9][0-9]* strings out of [1-9].*/XX strings out of YYY/\n"
    )
    source = (
        "This is TeX, Version 3.141592653 (TeX Live 2023) (preloaded format=tex)  22 JAN 2023 11:25\n"
        "** &trip  trip \n"
        "(trip.tex ##\n"
        " 1326 strings out of 1674\n"
        "format=trip 1776.7.4)\n"
        "\\vbox(1.0+0.0)x2.0, glue set 16341.99998fil\n"
        "**(./trip.tex ##\n"
    )
    filtered = apply_sed_filter(source, trip_script)
    expected = (
        "This is TeX, Version 3.141592653 (INITEX)\n"
        "** &trip  trip \n"
        "(trip.tex ##\n"
        " XX strings out of YYY\n"
        "format=trip)\n"
        "\\vbox(1.0+0.0)x2.0, glue set 16342.0fil\n"
        "** &trip  trip \n"
        "\t(trip.tex ##\n"
    )
    assert filtered == expected, (filtered, expected)

    etrip_script = (
        "\t/^\\*\\* \\&trip  trip/d\n"
        "\ts,^(trip\\.tex ##,**(./trip.tex ##,\n"
        "\ts/ (TeX Live 20[^)]*)//\n"
        "\ts/This is .*TeX,/This is *TeX,/\n"
        "\ts/ Version 3\\.141592653[^(]*(/ Version 3.141592653* (/\n"
    )
    etrip_source = (
        "** &trip  trip \n"
        "(trip.tex ##\n"
        "This is e-TeX, Version 3.141592653-2.6 (TeX Live 2023) (INITEX)  22 JAN 2023 11:25\n"
    )
    assert apply_sed_filter(etrip_source, etrip_script) == (
        "**(./trip.tex ##\n"
        "This is *TeX, Version 3.141592653* (INITEX)  22 JAN 2023 11:25\n"
    )

    filter1 = ":l\nN\n$!b l\ns/ inside a group at level 1).*bottom level/ inside a group at level 1)/\n"
    assert apply_sed_filter("a inside a group at level 1)\nbottom level\nb\n", filter1) == (
        "a inside a group at level 1)\nb\n"
    )

    stderr = (
        "job.tex:1:1: warning: TeX message: one\n"
        "job.tex:1:2: note: macro \"x\" defined here\n"
        "job.tex:2:1: warning: TeX diagnostic (log): \n"
        "### line\n"
        "job.tex:3:1: error: TeX diagnostic: ! Bad.\n"
        "l.3 x\n"
        "\n"
        "job.tex:4:1: warning: TeX diagnostic (terminal): terminal only\n"
        "Expanded saved source-format job (ignored)\n"
    )
    events = parse_events(stderr)
    assert len(events) == 4, events
    assert log_transcript(stderr) == "one\n\n### line\n! Bad.\nl.3 x\n\n", repr(
        log_transcript(stderr))
    assert terminal_transcript(stderr) == "one\n! Bad.\nl.3 x\n\nterminal only\n", repr(
        terminal_transcript(stderr))

    counts = change_counts(["a", "b", "c"], ["a", "c", "d"])
    assert counts["missingLines"] == 1 and counts["extraLines"] == 1
    diff = unified_diff(["a"], ["b"], "ref", "actual")
    assert "-a" in diff and "+b" in diff
    print("check-trip self-test: PASS")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--protocol", choices=("trip", "etrip", "all"), default="all")
    parser.add_argument("--binary", default=str(ROOT / "target/debug/latech"))
    parser.add_argument("--reference-dir", default=str(DEFAULT_REFERENCE))
    parser.add_argument("--catalog", default=str(DEFAULT_CATALOG))
    parser.add_argument("--work-dir", default=str(ROOT / "target/conformance/trip"))
    parser.add_argument("--reference-bin")
    parser.add_argument("--timeout", type=int, default=120)
    parser.add_argument("--show-diff", type=int, default=12,
                        help="print at most this many normalized diff lines per failed comparison (0 hides)")
    parser.add_argument("--report", help="write the complete JSON report to this path")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    try:
        reference = resolve_reference(Path(args.reference_dir))
        protocols = ["trip", "etrip"] if args.protocol == "all" else [args.protocol]
        required = ETRIP_FILES if "etrip" in protocols else TRIP_FILES
        reference_report = verify_reference(
            reference, Path(args.catalog) if args.catalog else None, required)
        harness = TripHarness(args, reference)
        report = harness.run(protocols)
        report["reference"] = reference_report
        if args.report:
            path = Path(args.report)
            write_text(path, json.dumps(report, indent=2, ensure_ascii=False) + "\n")
        print_summary(report, args.show_diff)
        failed = any(
            stage["status"] not in ("PASS", "SKIP", "UNSUPPORTED")
            for protocol in report["protocols"]
            for stage in protocol["stages"]
        )
        return 1 if failed else 0
    except (HarnessError, OSError, subprocess.SubprocessError) as error:
        print(f"check-trip: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())

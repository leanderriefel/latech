#!/usr/bin/env python3
"""Package an existing latech binary into a deterministic, verified archive.

Uses only the Python standard library. The archive contains the platform
executable, a machine-readable manifest and SHA256SUMS. Before publishing the
archive atomically, the script extracts it, validates every entry and checksum,
runs the packaged binary for --help and --version, and compares a representative
compile output hash with the input binary.
"""
from __future__ import annotations

import argparse
from dataclasses import dataclass
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import posixpath
import re
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_FIXTURE = ROOT / "examples" / "project" / "main.tex"
MANIFEST_NAME = "manifest.json"
CHECKSUM_NAME = "SHA256SUMS"


class PackageError(Exception):
    pass


@dataclass(frozen=True)
class Target:
    name: str
    os_name: str
    arch: str
    archive_format: str
    executable: str


TARGETS = {
    "x86_64-unknown-linux-gnu": Target("x86_64-unknown-linux-gnu", "linux", "x86_64", "tar.gz", "latech"),
    "aarch64-unknown-linux-gnu": Target("aarch64-unknown-linux-gnu", "linux", "aarch64", "tar.gz", "latech"),
    "x86_64-unknown-linux-musl": Target("x86_64-unknown-linux-musl", "linux", "x86_64", "tar.gz", "latech"),
    "aarch64-unknown-linux-musl": Target("aarch64-unknown-linux-musl", "linux", "aarch64", "tar.gz", "latech"),
    "x86_64-pc-windows-msvc": Target("x86_64-pc-windows-msvc", "windows", "x86_64", "zip", "latech.exe"),
    "aarch64-pc-windows-msvc": Target("aarch64-pc-windows-msvc", "windows", "aarch64", "zip", "latech.exe"),
    "x86_64-pc-windows-gnu": Target("x86_64-pc-windows-gnu", "windows", "x86_64", "zip", "latech.exe"),
    "x86_64-apple-darwin": Target("x86_64-apple-darwin", "macos", "x86_64", "tar.gz", "latech"),
    "aarch64-apple-darwin": Target("aarch64-apple-darwin", "macos", "aarch64", "tar.gz", "latech"),
}

SEMVER = re.compile(
    r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
)
CHECKSUM_LINE = re.compile(r"([0-9a-f]{64})  (.+)")


def target_spec(name: str) -> Target:
    spec = TARGETS.get(name)
    if spec is None:
        choices = ", ".join(sorted(TARGETS))
        raise PackageError(f"unsupported target {name!r}; expected one of: {choices}")
    return spec


def validate_version(version: str) -> None:
    if not SEMVER.fullmatch(version):
        raise PackageError(f"invalid version {version!r}; expected semantic version such as 0.1.0")


def host_os() -> str:
    if sys.platform.startswith("linux"):
        return "linux"
    if sys.platform == "darwin":
        return "macos"
    if os.name == "nt":
        return "windows"
    raise PackageError(f"unsupported host platform {sys.platform!r}")


def host_target() -> str:
    machine = platform.machine().lower()
    arch = {"x86_64": "x86_64", "amd64": "x86_64", "aarch64": "aarch64", "arm64": "aarch64"}.get(machine)
    if arch is None:
        raise PackageError(f"unsupported host architecture {platform.machine()!r}")
    names = {
        "linux": f"{arch}-unknown-linux-gnu",
        "macos": f"{arch}-apple-darwin",
        "windows": f"{arch}-pc-windows-msvc",
    }
    target = names[host_os()]
    if target not in TARGETS:
        raise PackageError(f"unsupported host target {target!r}")
    return target


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def detect_binary_format(data: bytes) -> tuple[str, str]:
    if data.startswith(b"\x7fELF"):
        if len(data) < 20:
            raise PackageError("truncated ELF header")
        if data[4] != 2:
            raise PackageError("unsupported 32-bit ELF binary")
        order = {1: "<", 2: ">"}.get(data[5])
        if order is None:
            raise PackageError("unsupported ELF byte order")
        machine = struct.unpack_from(order + "H", data, 18)[0]
        arch = {62: "x86_64", 183: "aarch64"}.get(machine)
        if arch is None:
            raise PackageError(f"unsupported ELF machine {machine:#x}")
        return "linux", arch
    if data.startswith(b"MZ"):
        if len(data) < 0x40:
            raise PackageError("truncated PE header")
        offset = struct.unpack_from("<I", data, 0x3C)[0]
        if offset + 6 > len(data) or data[offset : offset + 4] != b"PE\0\0":
            raise PackageError("invalid PE signature")
        machine = struct.unpack_from("<H", data, offset + 4)[0]
        arch = {0x8664: "x86_64", 0xAA64: "aarch64"}.get(machine)
        if arch is None:
            raise PackageError(f"unsupported PE machine {machine:#x}")
        return "windows", arch
    if len(data) >= 8 and data[:4] in (b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf"):
        order = "<" if data[:4] == b"\xcf\xfa\xed\xfe" else ">"
        cpu = struct.unpack_from(order + "I", data, 4)[0]
        arch = {0x01000007: "x86_64", 0x0100000C: "aarch64"}.get(cpu)
        if arch is None:
            raise PackageError(f"unsupported Mach-O CPU type {cpu:#x}")
        return "macos", arch
    if data[:4] in (b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca"):
        raise PackageError("universal Mach-O binaries are not supported; package a thin architecture binary")
    if data[:4] in (b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xce"):
        raise PackageError("unsupported 32-bit Mach-O binary")
    raise PackageError("unrecognized binary format; expected ELF, PE or 64-bit Mach-O")


def validate_binary_format(data: bytes, spec: Target) -> None:
    actual_os, actual_arch = detect_binary_format(data)
    if actual_os != spec.os_name:
        raise PackageError(f"binary format {actual_os} does not match target {spec.name} ({spec.os_name})")
    if actual_arch != spec.arch:
        raise PackageError(f"binary architecture {actual_arch} does not match target {spec.name} ({spec.arch})")


def build_manifest(spec: Target, version: str, binary_data: bytes) -> tuple[bytes, dict]:
    manifest = {
        "schemaVersion": 1,
        "name": "latech",
        "version": version,
        "target": spec.name,
        "os": spec.os_name,
        "archiveFormat": spec.archive_format,
        "executable": {
            "path": spec.executable,
            "mode": "0755",
            "size": len(binary_data),
            "sha256": sha256(binary_data),
        },
    }
    data = (json.dumps(manifest, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    return data, manifest


def build_checksums(spec: Target, binary_data: bytes, manifest_data: bytes) -> bytes:
    digests = {
        spec.executable: sha256(binary_data),
        MANIFEST_NAME: sha256(manifest_data),
    }
    return "".join(f"{digests[name]}  {name}\n" for name in sorted(digests)).encode("utf-8")


def archive_entries(spec: Target, binary_data: bytes, manifest_data: bytes, checksums_data: bytes) -> list[tuple[str, bytes, int]]:
    return [
        (spec.executable, binary_data, 0o755),
        (MANIFEST_NAME, manifest_data, 0o644),
        (CHECKSUM_NAME, checksums_data, 0o644),
    ]


def _build_tar_gz(entries: list[tuple[str, bytes, int]]) -> bytes:
    tar_buffer = io.BytesIO()
    with tarfile.open(fileobj=tar_buffer, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        for name, data, mode in entries:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mtime = 0
            info.mode = mode
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            info.type = tarfile.REGTYPE
            archive.addfile(info, io.BytesIO(data))
    compressed = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=compressed, mtime=0, compresslevel=9) as stream:
        stream.write(tar_buffer.getvalue())
    return compressed.getvalue()


def _build_zip(entries: list[tuple[str, bytes, int]]) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, mode="w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        for name, data, mode in entries:
            info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | mode) << 16
            archive.writestr(info, data)
    return buffer.getvalue()


def build_release_archive(spec: Target, version: str, binary_data: bytes) -> tuple[bytes, dict]:
    manifest_data, manifest = build_manifest(spec, version, binary_data)
    checksums_data = build_checksums(spec, binary_data, manifest_data)
    entries = archive_entries(spec, binary_data, manifest_data, checksums_data)
    if spec.archive_format == "tar.gz":
        return _build_tar_gz(entries), manifest
    if spec.archive_format == "zip":
        return _build_zip(entries), manifest
    raise PackageError(f"unsupported archive format {spec.archive_format!r}")


def validate_archive_member_name(name: str) -> None:
    if not name or "\x00" in name:
        raise PackageError("unsafe archive entry name: empty or NUL byte")
    if "\\" in name or name.startswith("/") or re.match(r"^[A-Za-z]:", name):
        raise PackageError(f"unsafe archive entry name {name!r}")
    parts = name.split("/")
    if any(part in ("", ".", "..") for part in parts) or posixpath.normpath(name) != name:
        raise PackageError(f"unsafe archive entry name {name!r}")


def validate_archive(path: Path, archive_format: str, expected_names: set[str]) -> None:
    seen: set[str] = set()
    try:
        if archive_format == "tar.gz":
            with tarfile.open(path, mode="r:gz") as archive:
                members = archive.getmembers()
            for member in members:
                validate_archive_member_name(member.name)
                if member.name not in expected_names:
                    raise PackageError(f"unexpected archive entry {member.name!r}")
                if member.name in seen:
                    raise PackageError(f"duplicate archive entry {member.name!r}")
                if not member.isfile():
                    raise PackageError(f"unsafe archive entry {member.name!r}: not a regular file")
                seen.add(member.name)
        elif archive_format == "zip":
            with zipfile.ZipFile(path) as archive:
                infos = archive.infolist()
                for info in infos:
                    validate_archive_member_name(info.filename)
                    if info.filename not in expected_names:
                        raise PackageError(f"unexpected archive entry {info.filename!r}")
                    if info.filename in seen:
                        raise PackageError(f"duplicate archive entry {info.filename!r}")
                    if info.is_dir():
                        raise PackageError(f"unsafe archive entry {info.filename!r}: directory entry")
                    mode = info.external_attr >> 16
                    kind = stat.S_IFMT(mode)
                    if kind == stat.S_IFLNK:
                        raise PackageError(f"unsafe archive entry {info.filename!r}: symbolic link")
                    if kind not in (0, stat.S_IFREG):
                        raise PackageError(f"unsafe archive entry {info.filename!r}: not a regular file")
                    if info.flag_bits & 0x1:
                        raise PackageError(f"unsafe archive entry {info.filename!r}: encrypted entry")
                    seen.add(info.filename)
                try:
                    corrupt = archive.testzip()
                except RuntimeError as error:
                    raise PackageError(f"unsafe archive entry: {error}") from error
                if corrupt is not None:
                    raise PackageError(f"corrupt archive entry {corrupt!r}")
        else:
            raise PackageError(f"unsupported archive format {archive_format!r}")
    except (OSError, EOFError, tarfile.TarError, zipfile.BadZipFile) as error:
        raise PackageError(f"cannot read archive {path}: {error}") from error
    missing = expected_names - seen
    if missing:
        raise PackageError(f"archive is missing entries: {', '.join(sorted(missing))}")


def _write_extracted(root: Path, name: str, data: bytes, mode: int) -> None:
    target = root / name
    if target.parent != root:
        raise PackageError(f"unsafe archive entry name {name!r}")
    with target.open("xb") as stream:
        stream.write(data)
    if os.name != "nt":
        os.chmod(target, mode)


def extract_archive(path: Path, archive_format: str, destination: Path, spec: Target, expected_names: set[str]) -> None:
    validate_archive(path, archive_format, expected_names)
    try:
        destination.mkdir(parents=True, exist_ok=False)
    except OSError as error:
        raise PackageError(f"cannot create extraction directory {destination}: {error}") from error
    root = destination.resolve()
    modes = {name: 0o755 if name == spec.executable else 0o644 for name in expected_names}
    try:
        if archive_format == "tar.gz":
            with tarfile.open(path, mode="r:gz") as archive:
                members = {member.name: member for member in archive.getmembers()}
                for name in sorted(expected_names):
                    info = members[name]
                    source = archive.extractfile(info)
                    if source is None:
                        raise PackageError(f"archive entry {name!r} is not readable")
                    data = source.read()
                    if len(data) != info.size:
                        raise PackageError(f"archive entry {name!r} has an unexpected size")
                    _write_extracted(root, name, data, modes[name])
        else:
            with zipfile.ZipFile(path) as archive:
                for name in sorted(expected_names):
                    data = archive.read(name)
                    _write_extracted(root, name, data, modes[name])
    except PackageError:
        raise
    except (OSError, EOFError, tarfile.TarError, zipfile.BadZipFile) as error:
        raise PackageError(f"cannot extract archive {path}: {error}") from error


def parse_checksums(data: bytes) -> dict[str, str]:
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as error:
        raise PackageError("SHA256SUMS is not valid UTF-8") from error
    if not text.endswith("\n"):
        raise PackageError("SHA256SUMS must end with a newline")
    checksums: dict[str, str] = {}
    for line in text.splitlines():
        match = CHECKSUM_LINE.fullmatch(line)
        if match is None:
            raise PackageError(f"malformed SHA256SUMS line: {line!r}")
        digest, name = match.groups()
        validate_archive_member_name(name)
        if name in checksums:
            raise PackageError(f"duplicate checksum entry {name!r}")
        checksums[name] = digest
    return checksums


def verify_extracted_release(directory: Path, spec: Target, version: str) -> dict:
    binary_path = directory / spec.executable
    manifest_path = directory / MANIFEST_NAME
    checksum_path = directory / CHECKSUM_NAME
    for path in (binary_path, manifest_path, checksum_path):
        if not path.is_file() or path.is_symlink():
            raise PackageError(f"extracted release is missing regular file {path.name}")
    binary_data = binary_path.read_bytes()
    manifest_data = manifest_path.read_bytes()
    checksums_data = checksum_path.read_bytes()
    checksums = parse_checksums(checksums_data)
    expected_names = {spec.executable, MANIFEST_NAME}
    if set(checksums) != expected_names:
        raise PackageError(
            f"SHA256SUMS entries {sorted(checksums)} do not match expected {sorted(expected_names)}"
        )
    if checksums[spec.executable] != sha256(binary_data):
        raise PackageError(f"checksum mismatch for {spec.executable}")
    if checksums[MANIFEST_NAME] != sha256(manifest_data):
        raise PackageError(f"checksum mismatch for {MANIFEST_NAME}")
    validate_binary_format(binary_data, spec)
    expected_manifest_data, expected_manifest = build_manifest(spec, version, binary_data)
    try:
        manifest = json.loads(manifest_data.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise PackageError(f"invalid {MANIFEST_NAME}: {error}") from error
    if manifest != expected_manifest:
        raise PackageError(f"{MANIFEST_NAME} does not match the archive target, version or executable")
    if os.name != "nt":
        if stat.S_IMODE(binary_path.stat().st_mode) != 0o755:
            raise PackageError(f"{spec.executable} does not have executable mode 0755")
    return manifest


def run_checked(argv: list[Path | str], cwd: Path, label: str, timeout: int = 120) -> str:
    try:
        result = subprocess.run(
            [str(part) for part in argv],
            cwd=cwd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise PackageError(f"{label} failed to run: {error}") from error
    stdout = result.stdout.decode("utf-8", "replace")
    stderr = result.stderr.decode("utf-8", "replace")
    if result.returncode != 0:
        detail = (stderr + stdout).strip()
        if len(detail) > 2000:
            detail = detail[-2000:]
        raise PackageError(f"{label} failed with exit {result.returncode}: {detail}")
    return stdout


def verify_archive(
    archive_path: Path,
    spec: Target,
    version: str,
    source_binary: Path,
    fixture: Path,
) -> str:
    expected_names = {spec.executable, MANIFEST_NAME, CHECKSUM_NAME}
    with tempfile.TemporaryDirectory(prefix="latech-release-verify-") as temporary:
        work = Path(temporary)
        extraction = work / "extracted"
        extract_archive(archive_path, spec.archive_format, extraction, spec, expected_names)
        verify_extracted_release(extraction, spec, version)
        executable = extraction / spec.executable
        help_output = run_checked([executable, "--help"], extraction, "packaged binary --help")
        if "Latech:" not in help_output or "Usage:" not in help_output:
            raise PackageError("packaged binary --help output is missing expected usage text")
        version_output = run_checked([executable, "--version"], extraction, "packaged binary --version")
        expected_version = f"latech {version}"
        if version_output.strip() != expected_version:
            raise PackageError(f"packaged binary reports {version_output.strip()!r}, expected {expected_version!r}")
        reference_pdf = work / "reference.pdf"
        packaged_pdf = work / "packaged.pdf"
        run_checked(
            [source_binary, "compile", str(fixture), "-o", str(reference_pdf)],
            work,
            "input binary compile verification",
        )
        run_checked(
            [executable, "compile", str(fixture), "-o", str(packaged_pdf)],
            work,
            "packaged binary compile verification",
        )
        if not reference_pdf.is_file() or not packaged_pdf.is_file():
            raise PackageError("compile verification did not produce both PDF outputs")
        reference_data = reference_pdf.read_bytes()
        packaged_data = packaged_pdf.read_bytes()
        if not packaged_data.startswith(b"%PDF-"):
            raise PackageError("packaged binary compile output is not a PDF")
        reference_hash = sha256(reference_data)
        packaged_hash = sha256(packaged_data)
        if reference_hash != packaged_hash:
            raise PackageError(
                f"packaged compile output hash {packaged_hash} differs from input binary output {reference_hash}"
            )
        return packaged_hash


def package_release(
    binary: Path,
    version: str,
    target: str,
    output: Path,
    fixture: Path | None = None,
) -> dict:
    spec = target_spec(target)
    validate_version(version)
    binary_path = Path(binary)
    if not binary_path.exists():
        raise PackageError(f"input binary does not exist: {binary_path}")
    if not binary_path.is_file():
        raise PackageError(f"input binary is not a regular file: {binary_path}")
    try:
        binary_data = binary_path.read_bytes()
    except OSError as error:
        raise PackageError(f"cannot read input binary {binary_path}: {error}") from error
    if not binary_data:
        raise PackageError(f"input binary is empty: {binary_path}")
    validate_binary_format(binary_data, spec)
    current_host = host_os()
    if spec.os_name != current_host:
        raise PackageError(
            f"target {spec.name} cannot be execution-verified on host {current_host}; run the packager on {spec.os_name}"
        )
    output_path = Path(os.path.abspath(os.path.expanduser(str(output))))
    if output_path.resolve() == binary_path.resolve():
        raise PackageError("output path must not overwrite the input binary")
    if output_path.exists() and output_path.is_dir():
        raise PackageError(f"output path is a directory: {output_path}")
    fixture_path = (fixture if fixture is not None else DEFAULT_FIXTURE).resolve()
    if not fixture_path.is_file():
        raise PackageError(f"verification fixture does not exist: {fixture_path}")
    version_output = run_checked(
        [binary_path.resolve(), "--version"],
        binary_path.resolve().parent,
        "input binary --version",
    )
    expected_version = f"latech {version}"
    if version_output.strip() != expected_version:
        raise PackageError(
            f"input binary reports {version_output.strip()!r}, expected {expected_version!r}"
        )
    archive_data, manifest = build_release_archive(spec, version, binary_data)
    archive_sha = sha256(archive_data)
    parent = output_path.parent
    try:
        parent.mkdir(parents=True, exist_ok=True)
    except OSError as error:
        raise PackageError(f"cannot create output directory {parent}: {error}") from error
    try:
        descriptor, temporary_name = tempfile.mkstemp(prefix=f".{output_path.name}.", suffix=".tmp", dir=parent)
    except OSError as error:
        raise PackageError(f"cannot create temporary archive beside {output_path}: {error}") from error
    temporary_path = Path(temporary_name)
    try:
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(archive_data)
            stream.flush()
            os.fsync(stream.fileno())
        if os.name != "nt":
            os.chmod(temporary_path, 0o644)
        compile_hash = verify_archive(
            temporary_path,
            spec,
            version,
            binary_path.resolve(),
            fixture_path,
        )
        os.replace(temporary_path, output_path)
        if os.name != "nt":
            try:
                directory_fd = os.open(parent, os.O_RDONLY)
                try:
                    os.fsync(directory_fd)
                finally:
                    os.close(directory_fd)
            except OSError:
                pass
    except OSError as error:
        raise PackageError(f"cannot publish archive {output_path}: {error}") from error
    finally:
        temporary_path.unlink(missing_ok=True)
    return {
        "archive": str(output_path),
        "archive_sha256": archive_sha,
        "compile_sha256": compile_hash,
        "manifest": manifest,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Create and verify a deterministic Latech release archive.",
    )
    parser.add_argument("--binary", required=True, type=Path, help="existing built latech binary")
    parser.add_argument("--version", required=True, help="release version, for example 0.1.0")
    parser.add_argument("--target", required=True, help="Rust-style target triple")
    parser.add_argument("--output", required=True, type=Path, help="archive output path")
    args = parser.parse_args(argv)
    try:
        report = package_release(args.binary, args.version, args.target, args.output)
    except PackageError as error:
        print(f"package-release: error: {error}", file=sys.stderr)
        return 1
    print(f"packaged: {report['archive']}")
    print(f"archive sha256: {report['archive_sha256']}")
    print(f"verified: --help, --version {args.version}, compile sha256: {report['compile_sha256']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

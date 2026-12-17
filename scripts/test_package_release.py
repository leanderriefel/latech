#!/usr/bin/env python3
"""Self-tests for scripts/package-release.py using a built release binary."""
from __future__ import annotations

import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

SCRIPT = Path(__file__).with_name("package-release.py")
ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(
    os.environ.get(
        "LATECH_RELEASE_BINARY",
        ROOT / "target" / "release" / ("latech.exe" if os.name == "nt" else "latech"),
    )
).resolve()

spec = importlib.util.spec_from_file_location("package_release", SCRIPT)
packager = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = packager
spec.loader.exec_module(packager)


def elf_stub(arch: str = "x86_64") -> bytes:
    data = bytearray(64)
    data[:4] = b"\x7fELF"
    data[4] = 2
    data[5] = 1
    data[6] = 1
    struct.pack_into("<H", data, 18, {"x86_64": 62, "aarch64": 183}[arch])
    return bytes(data)


def pe_stub(arch: str = "x86_64") -> bytes:
    data = bytearray(0x88)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<H", data, 0x84, {"x86_64": 0x8664, "aarch64": 0xAA64}[arch])
    return bytes(data)


def macho_stub(arch: str = "x86_64") -> bytes:
    data = bytearray(32)
    data[:4] = b"\xcf\xfa\xed\xfe"
    struct.pack_into("<I", data, 4, {"x86_64": 0x01000007, "aarch64": 0x0100000C}[arch])
    return bytes(data)


def extend_tar(path: Path, entries: list[tuple[str, bytes, str]]) -> None:
    with tarfile.open(path, "w:gz") as archive:
        for name, data, kind in entries:
            info = tarfile.TarInfo(name)
            info.mtime = 0
            if kind == "symlink":
                info.type = tarfile.SYMTYPE
                info.linkname = "/etc/passwd"
                info.size = 0
                archive.addfile(info)
            else:
                info.type = tarfile.REGTYPE
                info.size = len(data)
                info.mode = 0o644
                archive.addfile(info, io.BytesIO(data))


def extend_zip(path: Path, entries: list[tuple[str, bytes, int]]) -> None:
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, data, mode in entries:
            info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            info.external_attr = mode << 16
            archive.writestr(info, data)


def run_cli(*arguments: str | Path) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *[str(argument) for argument in arguments]],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=180,
        check=False,
    )


def read_member(path: Path, archive_format: str, name: str) -> bytes:
    if archive_format == "tar.gz":
        with tarfile.open(path, "r:gz") as archive:
            stream = archive.extractfile(name)
            if stream is None:
                raise AssertionError(f"missing tar member {name}")
            with stream:
                return stream.read()
    with zipfile.ZipFile(path) as archive:
        return archive.read(name)


class PackageReleaseTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not BINARY.is_file():
            raise RuntimeError(f"missing release binary {BINARY}; set LATECH_RELEASE_BINARY")

    def test_host_archive_is_deterministic_verified_and_complete(self):
        target = packager.host_target()
        spec = packager.target_spec(target)
        version_result = subprocess.run(
            [str(BINARY), "--version"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=30,
            check=True,
        )
        version = version_result.stdout.decode("utf-8").strip().split()[-1]
        binary_bytes = BINARY.read_bytes()
        with tempfile.TemporaryDirectory(prefix="latech-package-test-") as temporary:
            directory = Path(temporary)
            output_a = directory / ("latech-a." + spec.archive_format)
            output_b = directory / ("latech-b." + spec.archive_format)
            result_a = run_cli("--binary", BINARY, "--version", version, "--target", target, "--output", output_a)
            self.assertEqual(result_a.returncode, 0, result_a.stderr.decode())
            result_b = run_cli("--binary", BINARY, "--version", version, "--target", target, "--output", output_b)
            self.assertEqual(result_b.returncode, 0, result_b.stderr.decode())
            data_a = output_a.read_bytes()
            data_b = output_b.read_bytes()
            self.assertEqual(data_a, data_b, "archive bytes must be deterministic")
            archive_hash = packager.sha256(data_a)
            self.assertIn(f"archive sha256: {archive_hash}", result_a.stdout.decode())
            self.assertIn(f"verified: --help, --version {version}, compile sha256: ", result_a.stdout.decode())
            self.assertEqual(
                sorted(path.name for path in directory.iterdir()),
                sorted([output_a.name, output_b.name]),
            )
            if spec.archive_format == "tar.gz":
                with tarfile.open(output_a, "r:gz") as archive:
                    members = archive.getmembers()
                    self.assertEqual(
                        [member.name for member in members],
                        [spec.executable, "manifest.json", "SHA256SUMS"],
                    )
                    for member in members:
                        self.assertEqual(member.mtime, 0)
                        self.assertEqual((member.uid, member.gid), (0, 0))
                        self.assertEqual((member.uname, member.gname), ("", ""))
                        self.assertEqual(member.mode, 0o755 if member.name == spec.executable else 0o644)
                    stream = archive.extractfile(spec.executable)
                    self.assertIsNotNone(stream)
                    with stream:
                        self.assertEqual(stream.read(), binary_bytes)
            else:
                with zipfile.ZipFile(output_a) as archive:
                    self.assertEqual(archive.namelist(), [spec.executable, "manifest.json", "SHA256SUMS"])
                    executable = archive.getinfo(spec.executable)
                    self.assertEqual(executable.date_time, (1980, 1, 1, 0, 0, 0))
                    self.assertEqual(executable.create_system, 3)
                    self.assertEqual(stat.S_IMODE(executable.external_attr >> 16), 0o755)
                    self.assertEqual(archive.read(spec.executable), binary_bytes)
            manifest_data = read_member(output_a, spec.archive_format, "manifest.json")
            manifest = json.loads(manifest_data)
            self.assertEqual(manifest["schemaVersion"], 1)
            self.assertEqual(manifest["version"], version)
            self.assertEqual(manifest["target"], target)
            self.assertEqual(manifest["os"], spec.os_name)
            self.assertEqual(manifest["archiveFormat"], spec.archive_format)
            self.assertEqual(manifest["executable"]["path"], spec.executable)
            self.assertEqual(manifest["executable"]["size"], BINARY.stat().st_size)
            self.assertEqual(manifest["executable"]["sha256"], packager.sha256(binary_bytes))
            self.assertEqual(manifest["executable"]["mode"], "0755")
            checksum_text = read_member(output_a, spec.archive_format, "SHA256SUMS")
            self.assertEqual(
                packager.parse_checksums(checksum_text),
                {
                    spec.executable: packager.sha256(binary_bytes),
                    "manifest.json": packager.sha256(manifest_data),
                },
            )
            reference_pdf = directory / "reference.pdf"
            subprocess.run(
                [str(BINARY), "compile", str(packager.DEFAULT_FIXTURE), "-o", str(reference_pdf)],
                cwd=directory,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                timeout=120,
                check=True,
            )
            expected_compile_hash = packager.sha256(reference_pdf.read_bytes())
            self.assertIn(f"compile sha256: {expected_compile_hash}", result_a.stdout.decode())
            self.assertRegex(result_a.stdout.decode(), r"compile sha256: [0-9a-f]{64}")

    def test_missing_inputs_unsafe_arguments_and_existing_output_are_safe(self):
        target = packager.host_target()
        with tempfile.TemporaryDirectory(prefix="latech-package-fail-") as temporary:
            directory = Path(temporary)
            missing_output = directory / "missing.tar.gz"
            result = run_cli(
                "--binary",
                directory / "missing-latech",
                "--version",
                "0.1.0",
                "--target",
                target,
                "--output",
                missing_output,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("does not exist", result.stderr.decode())
            self.assertFalse(missing_output.exists())

            bad_version_output = directory / "bad-version.tar.gz"
            result = run_cli(
                "--binary",
                BINARY,
                "--version",
                "../0.1.0",
                "--target",
                target,
                "--output",
                bad_version_output,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("invalid version", result.stderr.decode())
            self.assertFalse(bad_version_output.exists())

            bad_target_output = directory / "bad-target.tar.gz"
            result = run_cli(
                "--binary",
                BINARY,
                "--version",
                "0.1.0",
                "--target",
                "../windows",
                "--output",
                bad_target_output,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("unsupported target", result.stderr.decode())
            self.assertFalse(bad_target_output.exists())

            foreign_target = (
                "x86_64-unknown-linux-gnu"
                if target.startswith("x86_64-pc-windows")
                else "x86_64-pc-windows-msvc"
            )
            format_output = directory / "format"
            result = run_cli(
                "--binary",
                BINARY,
                "--version",
                "0.1.0",
                "--target",
                foreign_target,
                "--output",
                format_output,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("does not match target", result.stderr.decode())
            self.assertFalse(format_output.exists())

            sentinel_output = directory / "sentinel.tar.gz"
            sentinel_output.write_bytes(b"previous archive")
            result = run_cli(
                "--binary",
                BINARY,
                "--version",
                "9.9.9",
                "--target",
                target,
                "--output",
                sentinel_output,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("reports", result.stderr.decode())
            self.assertEqual(sentinel_output.read_bytes(), b"previous archive")
            self.assertEqual(sorted(path.name for path in directory.iterdir()), ["sentinel.tar.gz"])

            copied_binary = directory / "latech-copy"
            shutil.copyfile(BINARY, copied_binary)
            copied_bytes = copied_binary.read_bytes()
            result = run_cli(
                "--binary",
                copied_binary,
                "--version",
                "0.1.0",
                "--target",
                target,
                "--output",
                copied_binary,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("must not overwrite", result.stderr.decode())
            self.assertEqual(copied_binary.read_bytes(), copied_bytes)
            self.assertEqual(
                sorted(path.name for path in directory.iterdir()),
                ["latech-copy", "sentinel.tar.gz"],
            )

            missing_fixture_output = directory / "missing-fixture.tar.gz"
            with self.assertRaisesRegex(packager.PackageError, "fixture does not exist"):
                packager.package_release(
                    BINARY,
                    "0.1.0",
                    target,
                    missing_fixture_output,
                    fixture=directory / "missing.tex",
                )
            self.assertFalse(missing_fixture_output.exists())

            bad_fixture = directory / "bad.tex"
            bad_fixture.write_text(
                "\\documentclass{article}\n\\begin{document}\n\\unknowncommand\n\\end{document}\n",
                encoding="utf-8",
            )
            atomic_output = directory / "atomic.tar.gz"
            atomic_output.write_bytes(b"old verified archive")
            before = sorted(path.name for path in directory.iterdir())
            with self.assertRaisesRegex(packager.PackageError, "compile verification failed"):
                packager.package_release(
                    BINARY,
                    "0.1.0",
                    target,
                    atomic_output,
                    fixture=bad_fixture,
                )
            self.assertEqual(atomic_output.read_bytes(), b"old verified archive")
            self.assertEqual(sorted(path.name for path in directory.iterdir()), before)
            self.assertFalse(any(path.suffix == ".tmp" for path in directory.iterdir()))

    def test_targets_binary_formats_and_archive_layouts(self):
        self.assertEqual(packager.target_spec("x86_64-unknown-linux-gnu").executable, "latech")
        self.assertEqual(packager.target_spec("aarch64-pc-windows-msvc").executable, "latech.exe")
        self.assertEqual(packager.target_spec("aarch64-apple-darwin").archive_format, "tar.gz")
        with self.assertRaisesRegex(packager.PackageError, "unsupported target"):
            packager.target_spec("../x86_64-unknown-linux-gnu")

        packager.validate_binary_format(elf_stub(), packager.target_spec("x86_64-unknown-linux-gnu"))
        packager.validate_binary_format(pe_stub(), packager.target_spec("x86_64-pc-windows-msvc"))
        packager.validate_binary_format(macho_stub(), packager.target_spec("x86_64-apple-darwin"))
        packager.validate_binary_format(macho_stub("aarch64"), packager.target_spec("aarch64-apple-darwin"))
        with self.assertRaisesRegex(packager.PackageError, "binary format"):
            packager.validate_binary_format(elf_stub(), packager.target_spec("x86_64-pc-windows-msvc"))
        with self.assertRaisesRegex(packager.PackageError, "binary architecture"):
            packager.validate_binary_format(elf_stub("aarch64"), packager.target_spec("x86_64-unknown-linux-gnu"))
        with self.assertRaisesRegex(packager.PackageError, "universal Mach-O"):
            packager.detect_binary_format(b"\xca\xfe\xba\xbe" + bytes(28))

        windows = packager.target_spec("x86_64-pc-windows-msvc")
        windows_data = pe_stub()
        windows_archive, windows_manifest = packager.build_release_archive(windows, "0.2.0", windows_data)
        self.assertEqual(windows_manifest["archiveFormat"], "zip")
        self.assertEqual(windows_manifest["executable"]["path"], "latech.exe")
        with tempfile.TemporaryDirectory(prefix="latech-package-layout-") as temporary:
            archive_path = Path(temporary) / "windows.zip"
            archive_path.write_bytes(windows_archive)
            with zipfile.ZipFile(archive_path) as archive:
                self.assertEqual(archive.namelist(), ["latech.exe", "manifest.json", "SHA256SUMS"])
                info = archive.getinfo("latech.exe")
                self.assertEqual(info.date_time, (1980, 1, 1, 0, 0, 0))
                self.assertEqual(info.create_system, 3)
                self.assertEqual(stat.S_IMODE(info.external_attr >> 16), 0o755)
                self.assertEqual(archive.read("latech.exe"), windows_data)
                self.assertEqual(
                    json.loads(archive.read("manifest.json")),
                    windows_manifest,
                )
            packager.validate_archive(
                archive_path,
                "zip",
                {"latech.exe", "manifest.json", "SHA256SUMS"},
            )

        macos = packager.target_spec("aarch64-apple-darwin")
        macos_data = macho_stub("aarch64")
        macos_archive, macos_manifest = packager.build_release_archive(macos, "0.2.0", macos_data)
        self.assertEqual(macos_manifest["archiveFormat"], "tar.gz")
        self.assertEqual(macos_manifest["executable"]["path"], "latech")
        with tempfile.TemporaryDirectory(prefix="latech-package-layout-") as temporary:
            archive_path = Path(temporary) / "macos.tar.gz"
            archive_path.write_bytes(macos_archive)
            with tarfile.open(archive_path, "r:gz") as archive:
                self.assertEqual(archive.getnames(), ["latech", "manifest.json", "SHA256SUMS"])
                executable = archive.getmember("latech")
                self.assertEqual(executable.mode, 0o755)
                self.assertEqual(executable.mtime, 0)
                self.assertEqual((executable.uid, executable.gid), (0, 0))
                stream = archive.extractfile("latech")
                self.assertIsNotNone(stream)
                with stream:
                    self.assertEqual(stream.read(), macos_data)
            packager.validate_archive(
                archive_path,
                "tar.gz",
                {"latech", "manifest.json", "SHA256SUMS"},
            )

    def test_unsafe_archive_entries_and_bad_checksums_are_rejected(self):
        expected = {"latech", "manifest.json", "SHA256SUMS"}
        with tempfile.TemporaryDirectory(prefix="latech-package-unsafe-") as temporary:
            directory = Path(temporary)
            traversal_tar = directory / "traversal.tar.gz"
            extend_tar(traversal_tar, [("../escape", b"bad", "file")])
            with self.assertRaisesRegex(packager.PackageError, "unsafe archive entry"):
                packager.validate_archive(traversal_tar, "tar.gz", expected)

            absolute_tar = directory / "absolute.tar.gz"
            extend_tar(absolute_tar, [("/absolute", b"bad", "file")])
            with self.assertRaisesRegex(packager.PackageError, "unsafe archive entry"):
                packager.validate_archive(absolute_tar, "tar.gz", expected)

            symlink_tar = directory / "symlink.tar.gz"
            extend_tar(symlink_tar, [("latech", b"", "symlink")])
            with self.assertRaisesRegex(packager.PackageError, "not a regular file"):
                packager.validate_archive(symlink_tar, "tar.gz", expected)

            missing_tar = directory / "missing.tar.gz"
            extend_tar(missing_tar, [("latech", b"exe", "file"), ("manifest.json", b"{}", "file")])
            with self.assertRaisesRegex(packager.PackageError, "missing entries"):
                packager.validate_archive(missing_tar, "tar.gz", expected)

            traversal_zip = directory / "traversal.zip"
            extend_zip(traversal_zip, [("../escape", b"bad", stat.S_IFREG | 0o644)])
            with self.assertRaisesRegex(packager.PackageError, "unsafe archive entry"):
                packager.validate_archive(traversal_zip, "zip", expected)

            symlink_zip = directory / "symlink.zip"
            extend_zip(symlink_zip, [("latech", b"/etc/passwd", stat.S_IFLNK | 0o777)])
            with self.assertRaisesRegex(packager.PackageError, "symbolic link"):
                packager.validate_archive(symlink_zip, "zip", expected)

            destination = directory / "extracted"
            with self.assertRaisesRegex(packager.PackageError, "unsafe archive entry"):
                packager.extract_archive(
                    traversal_tar,
                    "tar.gz",
                    destination,
                    packager.target_spec("x86_64-unknown-linux-gnu"),
                    expected,
                )
            self.assertFalse(destination.exists())
            self.assertFalse((directory.parent / "escape").exists())

            spec = packager.target_spec("x86_64-unknown-linux-gnu")
            binary_data = elf_stub()
            manifest_data, _ = packager.build_manifest(spec, "0.1.0", binary_data)
            checksums_data = packager.build_checksums(spec, binary_data, manifest_data)
            valid = directory / "valid"
            valid.mkdir()
            (valid / spec.executable).write_bytes(binary_data)
            os.chmod(valid / spec.executable, 0o755)
            (valid / "manifest.json").write_bytes(manifest_data)
            (valid / "SHA256SUMS").write_bytes(checksums_data)
            self.assertEqual(
                packager.verify_extracted_release(valid, spec, "0.1.0"),
                json.loads(manifest_data),
            )

            wrong_checksums = checksums_data.replace(packager.sha256(binary_data).encode(), b"0" * 64, 1)
            (valid / "SHA256SUMS").write_bytes(wrong_checksums)
            with self.assertRaisesRegex(packager.PackageError, "checksum mismatch"):
                packager.verify_extracted_release(valid, spec, "0.1.0")

            wrong_manifest = manifest_data.decode("utf-8").replace('"version": "0.1.0"', '"version": "9.9.9"')
            (valid / "manifest.json").write_text(wrong_manifest, encoding="utf-8")
            expected_sums = packager.build_checksums(
                spec,
                binary_data,
                wrong_manifest.encode("utf-8"),
            )
            (valid / "SHA256SUMS").write_bytes(expected_sums)
            with self.assertRaisesRegex(packager.PackageError, "does not match"):
                packager.verify_extracted_release(valid, spec, "0.1.0")


if __name__ == "__main__":
    unittest.main()

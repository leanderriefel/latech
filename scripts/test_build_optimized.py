#!/usr/bin/env python3
"""Tests for build-optimized.py that need neither Cargo nor TeX Live."""
from __future__ import annotations

import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

SCRIPT = Path(__file__).with_name("build-optimized.py")
SPEC = importlib.util.spec_from_file_location("build_optimized", SCRIPT)
build = importlib.util.module_from_spec(SPEC)
sys.modules["build_optimized"] = build
SPEC.loader.exec_module(build)


class BuildOptimizedTests(unittest.TestCase):
    def test_training_inputs_exist(self):
        for project in build.PROJECTS:
            source = project / "main.tex" if project.is_dir() else project
            self.assertTrue(source.is_file(), source)
        for command in build.COMMANDS:
            self.assertTrue(command[1].is_file(), command[1])

    def test_missing_profdata_names_the_component(self):
        with tempfile.TemporaryDirectory() as root:
            with mock.patch.object(build, "output", return_value=root + "\n"):
                with self.assertRaisesRegex(build.BuildError, "rustup component add llvm-tools"):
                    build.find_profdata(None, "some-host")
                tool = Path(root) / "lib/rustlib/some-host/bin" / f"llvm-profdata{build.SUFFIX}"
                tool.parent.mkdir(parents=True)
                tool.touch()
                self.assertEqual(build.find_profdata(None, "some-host"), tool)
            with self.assertRaisesRegex(build.BuildError, "no llvm-profdata at"):
                build.find_profdata(Path(root) / "absent", "some-host")

    def test_the_profile_flag_keeps_the_callers_flags(self):
        for inherited in ({"RUSTFLAGS": "-Ca=1 -Cb=2"}, {"CARGO_ENCODED_RUSTFLAGS": "-Ca=1\x1f-Cb=2"}):
            with mock.patch.dict(os.environ, inherited, clear=True), mock.patch.object(
                subprocess, "run", return_value=mock.Mock(returncode=0)
            ) as run:
                build.cargo_build("some-host", Path("out"), "-Cprofile-use=a path")
            environment = run.call_args.kwargs["env"]
            self.assertEqual(environment["CARGO_ENCODED_RUSTFLAGS"], "-Ca=1\x1f-Cb=2\x1f-Cprofile-use=a path")
            self.assertNotIn("RUSTFLAGS", environment)
            self.assertIn("--target", run.call_args.args[0])

    def test_a_failed_training_run_is_an_error(self):
        failed = mock.Mock(returncode=1, stderr="missing font")
        with tempfile.TemporaryDirectory() as root, mock.patch.object(subprocess, "run", return_value=failed):
            with self.assertRaisesRegex(build.BuildError, "missing font"):
                build.train(Path("latech"), Path(root), None)


if __name__ == "__main__":
    unittest.main()

"""Regression tests for the reproducible packaging script: pinned build
environment selection, checksums and the never-overwrite publication copy."""

import os
import pathlib
import shutil
import sys
import tempfile
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from scripts import package  # noqa: E402


class PackageBuildEnvironmentTests(unittest.TestCase):
    @mock.patch.dict(
        os.environ,
        {
            "CARGO_BUILD_TARGET": "aarch64-pc-windows-msvc",
            "CARGO_TARGET_DIR": "C:/poison/target",
            "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER": "wrong-link.exe",
            "CARGO_PROFILE_RELEASE_LTO": "false",
            "CARGO_ENCODED_RUSTFLAGS": "--cfg=poison",
            "RUSTFLAGS": "--cfg=poison",
            "RUSTC_WRAPPER": "wrapper.exe",
            "RUSTC_WORKSPACE_WRAPPER": "workspace-wrapper.exe",
            "RUSTC_BOOTSTRAP": "1",
        },
        clear=False,
    )
    def test_pinned_build_environment_ignores_inherited_cargo_overrides(self):
        toolchain_bin = pathlib.Path("C:/rust/1.97.0/bin")
        environment = package.pinned_build_environment(toolchain_bin, "1.97.0")

        self.assertTrue(environment["PATH"].startswith(str(toolchain_bin)))
        self.assertEqual(environment["RUSTUP_TOOLCHAIN"], "1.97.0")
        self.assertEqual(environment["RUSTC"], str(toolchain_bin / "rustc.exe"))
        self.assertEqual(environment["RUSTDOC"], str(toolchain_bin / "rustdoc.exe"))
        self.assertTrue(
            all(
                name not in environment
                for name in (
                    "CARGO_BUILD_TARGET",
                    "CARGO_TARGET_DIR",
                    "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER",
                    "CARGO_PROFILE_RELEASE_LTO",
                    "CARGO_ENCODED_RUSTFLAGS",
                    "RUSTFLAGS",
                    "RUSTC_WRAPPER",
                    "RUSTC_WORKSPACE_WRAPPER",
                    "RUSTC_BOOTSTRAP",
                )
            )
        )


class PackageChecksumTests(unittest.TestCase):
    def test_sha256_returns_the_known_digest_of_a_fixed_byte_string(self):
        self.assertEqual(
            package.sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        )

    def test_sha256_is_stable_for_empty_input(self):
        self.assertEqual(package.sha256(b""), package.sha256(b""))
        self.assertEqual(
            package.sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        )


class CopyNewTests(unittest.TestCase):
    def setUp(self):
        self.directory = pathlib.Path(tempfile.mkdtemp(prefix="verse-package-"))

    def tearDown(self):
        shutil.rmtree(self.directory, ignore_errors=True)

    def test_copy_new_copies_the_source_bytes(self):
        source = self.directory / "source.bin"
        destination = self.directory / "destination.bin"
        source.write_bytes(b"payload")

        package.copy_new(source, destination)

        self.assertEqual(destination.read_bytes(), b"payload")

    def test_copy_new_refuses_to_overwrite_an_existing_destination(self):
        source = self.directory / "source.bin"
        destination = self.directory / "destination.bin"
        source.write_bytes(b"replacement")
        destination.write_bytes(b"original")

        with self.assertRaises(FileExistsError):
            package.copy_new(source, destination)

        self.assertEqual(destination.read_bytes(), b"original")

    def test_copy_new_removes_the_partial_destination_when_the_copy_fails(self):
        source = self.directory / "source.bin"
        destination = self.directory / "destination.bin"
        source.write_bytes(b"payload")

        with mock.patch(
            "shutil.copyfileobj", side_effect=OSError("simulated copy failure")
        ):
            with self.assertRaises(OSError):
                package.copy_new(source, destination)

        self.assertFalse(destination.exists())


if __name__ == "__main__":
    unittest.main()

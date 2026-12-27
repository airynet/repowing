"""Offline tests of publishing decisions. No signing keys or Apple account needed."""
import argparse
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import release


class ReleaseTests(unittest.TestCase):
    def test_missing_target_reports_active_toolchain_and_only_missing_slice(self):
        args = argparse.Namespace(notary_profile=None, identity=None)
        with patch("release.shutil.which", return_value="/bin/tool"), \
                patch("release.run", side_effect=["toolchain (active)", release.TARGET["intel"]]):
            with self.assertRaisesRegex(ValueError, "rustup target add aarch64-apple-darwin --toolchain toolchain"):
                release.preflight(["intel", "arm64"], args)

    def test_unsupported_sdk_has_install_instructions(self):
        args = argparse.Namespace(notary_profile=None, identity=None)
        with patch("release.shutil.which", return_value="/bin/tool"), \
                patch("release.run", side_effect=["toolchain", release.TARGET["intel"],
                                                  subprocess.CalledProcessError(1, "xcrun")]):
            with self.assertRaisesRegex(ValueError, "xcode-select --install"):
                release.preflight(["intel"], args)

    def test_archive_layout_and_no_overwrite(self):
        for mode, expected in [("intel", ["intel"]), ("arm64", ["arm64"]),
                               ("both", ["intel", "arm64"]), ("universal", ["universal"])]:
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as directory:
                def stage(dest, arch, *_):
                    dest.mkdir()
                    (dest / "marker").write_text(arch)
                args = ["release.sh", "--arch", mode, "--output-root", directory]
                with patch.object(sys, "argv", args), patch("release.preflight"), \
                        patch("release.package", side_effect=stage), patch("release.build") as build:
                    release.main()
                    root, = Path(directory).iterdir()
                    self.assertEqual(sorted(expected), sorted(p.name for p in root.iterdir()))
                    for name in expected:
                        self.assertEqual((root / name / "marker").read_text(), name)
                    self.assertEqual(build.call_args.args[0], list(release.TARGET)
                                     if mode in ["both", "universal"] else [mode])
                    with self.assertRaisesRegex(ValueError, "已存在"):
                        release.main()
                    build.assert_called_once()

    def test_invalid_notarization_never_staples(self):
        with patch("release.run", return_value='{"status":"Invalid","id":"fixture"}') as run:
            with self.assertRaisesRegex(ValueError, "Invalid.*fixture"):
                release.notarize("test.zip", "test.app", "test-profile")
            run.assert_called_once()

    def test_stapling_occurs_only_after_acceptance(self):
        with patch("release.run", return_value='{"status":"Accepted"}') as run:
            release.notarize("test.zip", "test.app", "test-profile")
            self.assertEqual([c.args[2] for c in run.call_args_list], ["submit", "staple", "validate"])
            self.assertEqual(run.call_args.args[-1], "test.app")

    def test_rejects_build_machine_dylibs_and_newer_deployment_target(self):
        with patch("release.run", side_effect=["minos 12.0", "test:\n\t/opt/local/lib/sample.dylib"]):
            with self.assertRaisesRegex(ValueError, "动态库"):
                release.verify_linkage("test", ["arm64"])
        with patch("release.run", return_value="minos 14.0"):
            with self.assertRaisesRegex(ValueError, "最低系统版本"):
                release.verify_linkage("test", ["x86_64"])


if __name__ == "__main__":
    unittest.main()

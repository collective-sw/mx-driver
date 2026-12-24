"""Run with python3 scripts/test-release-version.py; no Rust toolchain needed."""

import importlib.util
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("release_version", Path(__file__).with_name("set-release-version.py"))
release_version = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_version)


class ReleaseVersionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        repo = Path(__file__).resolve().parent.parent
        self.original = {}
        for name in ("Cargo.toml", "Cargo.lock"):
            self.original[name] = (repo / name).read_text()
            (self.root / name).write_text(self.original[name])

    def test_only_root_version_changes_and_stamping_is_idempotent(self):
        for tag in ("v0.1.2", "v1.20.3"):
            for _ in range(2):
                self.assertEqual(release_version.stamp(self.root, tag), tag[1:])
                for name, original in self.original.items():
                    expected = original.replace(
                        'name = "mx-driver"\nversion = "0.0.0"',
                        f'name = "mx-driver"\nversion = "{tag[1:]}"',
                    )
                    self.assertEqual((self.root / name).read_text(), expected)

    def test_invalid_tags_leave_files_untouched(self):
        for tag in ("0.1.2", "v01.2.3", "v1.2", "v1.2.3-beta", "v4294967296.0.0", "v1.2.3\n"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                release_version.stamp(self.root, tag)
            for name, original in self.original.items():
                self.assertEqual((self.root / name).read_text(), original)

    def test_bad_lockfile_does_not_partially_stamp_manifest(self):
        (self.root / "Cargo.lock").write_text("")
        with self.assertRaises(ValueError):
            release_version.stamp(self.root, "v0.1.2")
        self.assertEqual((self.root / "Cargo.toml").read_text(), self.original["Cargo.toml"])


if __name__ == "__main__":
    unittest.main()

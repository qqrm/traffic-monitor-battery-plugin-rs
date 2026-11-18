"""Integrity controls for the offline license-notice generator."""

import importlib.util
import io
import json
from pathlib import Path
import tarfile
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location("rust_notices", Path(__file__).with_name("rust-notices.py"))
notices = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(notices)


class NoticeIntegrityTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="rust-notices-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.license_body = "Original copyright attribution: Café\r\nOriginal terms without final newline".encode()
        self.revision = "a" * 40

    def fixture(self, include_license=True, license_path="LICENSE-MIT"):
        package = "notice-fixture-1.0.0"
        self.archive = self.root / "registry/cache/test-index" / f"{package}.crate"
        self.archive.parent.mkdir(parents=True)
        manifest = ('[package]\nname="notice-fixture"\nversion="1.0.0"\n'
                    'license="MIT"\n' + f'license-file="{license_path}"\n')
        entries = {"Cargo.toml": manifest.encode(),
                   ".cargo_vcs_info.json": json.dumps({"git": {"sha1": self.revision}}).encode()}
        if include_license:
            entries[license_path] = self.license_body
        with tarfile.open(self.archive, "w:gz") as archive:
            for filename, body in entries.items():
                info = tarfile.TarInfo(f"{package}/{filename}")
                info.size = len(body)
                archive.addfile(info, io.BytesIO(body))
        source = "registry+https://github.com/rust-lang/crates.io-index"
        lock = (f'version = 4\n[[package]]\nname="notice-fixture"\nversion="1.0.0"\n'
                f'source="{source}"\nchecksum="{notices.sha256(self.archive.read_bytes())}"\n').encode()
        metadata = {"packages": [{
            "name": "notice-fixture", "version": "1.0.0", "source": source,
            "manifest_path": str(self.root / "registry/src/test-index" / package / "Cargo.toml"),
        }]}
        return lock, metadata

    def generate(self, fixture, supplement=None):
        return notices.generate_bundle(*fixture, self.root, {"packages": supplement or []})

    def supplement(self):
        repository = "https://github.com/example/notice-fixture"
        return [{"name": "notice-fixture", "version": "1.0.0", "repository": repository,
                 "revision": self.revision, "files": [{
                     "path": "LICENSE-MIT", "text": self.license_body.decode(),
                     "sha": notices.git_blob_sha(self.license_body),
                     "url": f"{repository}/blob/{self.revision}/LICENSE-MIT",
                 }]}]

    def test_preserves_original_bytes_and_custom_license_path(self):
        bundle, summary = self.generate(self.fixture(license_path="legal/original.txt"))
        self.assertIn(b"----- BEGIN ORIGINAL FILE -----\n" + self.license_body + b"\n----- END ORIGINAL FILE", bundle)
        self.assertIn(f"Text SHA-256: {notices.sha256(self.license_body)}".encode(), bundle)
        self.assertEqual((summary["packages"], summary["notice_files"], summary["verbatim_texts"]), (1, 1, 1))

    def test_corrupt_archive_fails_before_reading_its_contents(self):
        fixture = self.fixture()
        self.archive.write_bytes(b"Modified cached archive")
        with self.assertRaisesRegex(notices.NoticeError, "archive checksum mismatch"):
            self.generate(fixture)

    def test_spdx_expression_does_not_replace_missing_original_notices(self):
        with self.assertRaisesRegex(notices.NoticeError, "No original license/notice files"):
            self.generate(self.fixture(include_license=False))

    def test_stale_check_never_changes_existing_bundle(self):
        bundle, _ = self.generate(self.fixture())
        output = self.root / "THIRD_PARTY_RUST_LICENSES.txt"
        output.write_bytes(b"An older checked-in bundle")
        with self.assertRaisesRegex(notices.NoticeError, "Stale or missing notice bundle"):
            notices.check_or_write(output, bundle, write=False)
        self.assertEqual(output.read_bytes(), b"An older checked-in bundle")
        notices.check_or_write(output, bundle, write=True)
        notices.check_or_write(output, bundle, write=False)
        self.assertEqual(output.read_bytes(), bundle)

    def test_pinned_upstream_notice_requires_matching_packaged_revision(self):
        fixture = self.fixture(include_license=False)
        supplement = self.supplement()
        supplement[0]["revision"] = "b" * 40
        with self.assertRaisesRegex(notices.NoticeError, "source revision does not match"):
            self.generate(fixture, supplement)

    def test_pinned_upstream_notice_requires_matching_git_blob(self):
        fixture = self.fixture(include_license=False)
        supplement = self.supplement()
        supplement[0]["files"][0]["text"] += " changed"
        with self.assertRaisesRegex(notices.NoticeError, "Git blob mismatch"):
            self.generate(fixture, supplement)

    def test_verified_upstream_notice_is_preserved_with_provenance(self):
        bundle, summary = self.generate(self.fixture(include_license=False), self.supplement())
        self.assertIn(self.license_body, bundle)
        self.assertIn(f"Git blob SHA-1: {notices.git_blob_sha(self.license_body)}".encode(), bundle)
        self.assertEqual(summary["notice_files"], 1)


if __name__ == "__main__":
    unittest.main()

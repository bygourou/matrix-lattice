#!/usr/bin/env python3
"""Tests of minisign_ids.py, make_update_manifest.py and sign_packages.py (no cargo-packager run).

    python3 -I packaging/tools/test_update_manifest.py

`crates/platform/tests/packaging.rs` runs this file. The key and signature below are the throw-away
fixtures of `crates/platform/src/updater.rs` (a fake key, id 4c41545449434531 = "LATTICE1").
"""
import base64
import importlib.util
import io
import json
import os
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ids = load("minisign_ids")
manifest = load("make_update_manifest")
signing = load("sign_packages")

PUBKEY = "dW50cnVzdGVkIGNvbW1lbnQ6IGxhdHRpY2UgdGVzdCBrZXkKUldSTVFWUlVTVU5GTVFPaEI3L3p6aEMrSFhEZEdPZEx3SmxuNU5Zd202VU5YeDNjaG1RU1ZURzQK"
SIGNATURE = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZQpSVVJNUVZSVVNVTkZNZitvWkZOTmZjT1JXYVB2bDJrS093cE1BL255ZzFpbEN4ekQwbWNPZHNEWEc0cFRGVmFWM3k4TFRNdGM2TERPazJiNENubmlSdFFRVTE0cThPRWFUZ1E9CnRydXN0ZWQgY29tbWVudDogbGF0dGljZSB0ZXN0CmduSWZ5NDlTbTc3VU9RQ1AwY3ZieHlkZnVISVNXVEMzeEF2OUdIU2U3ZzlQYmxTbFdyTEJEZW1jMjQ5ampuSWhhT2dkVlliTTJVaUFUekNPZC9FakR3PT0K"
KEY_ID = "4c41545449434531"
REPO = "https://github.com/bygourou/matrix-lattice"


def other_key_signature():
    """The fixture signature with another key id."""
    text = base64.b64decode(SIGNATURE).decode().splitlines()
    raw = bytearray(base64.b64decode(text[1]))
    raw[2:10] = b"OTHERKEY"
    text[1] = base64.b64encode(bytes(raw)).decode()
    return base64.b64encode(("\n".join(text) + "\n").encode()).decode()


def packages(folder, sign=True, names=("lattice_1.0.0_amd64.AppImage", "lattice_1.0.0_x64-setup.exe", "Lattice.app.tar.gz")):
    for name in names:
        (folder / name).write_bytes(b"payload " + name.encode())
        if sign:
            (folder / f"{name}.sig").write_text(SIGNATURE + "\n")
    # Never updated, never signed.
    (folder / "lattice_1.0.0_amd64.deb").write_bytes(b"deb")
    (folder / "Lattice_1.0.0_aarch64.dmg").write_bytes(b"dmg")


class KeyIds(unittest.TestCase):
    def test_pubkey_and_signature_carry_the_same_id(self):
        self.assertEqual(ids.pubkey_id(PUBKEY), KEY_ID)
        self.assertEqual(ids.signature_id(SIGNATURE), KEY_ID)

    def test_the_real_release_key_parses(self):
        real = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY5RDg3RjJBQ0JBNkEzMDYKUldRR282YkxLbi9ZYWQwbERuK1NnVUNtMEVCZFdjeCtWYk9HSngyVG5QYzlzWTVTUzA2NmhXaEcK"
        self.assertEqual(ids.pubkey_id(real), "06a3a6cb2a7fd869")

    def test_garbage_is_refused(self):
        for bad in ("", "not base64!", base64.b64encode(b"hello").decode(), base64.b64encode(b"untrusted comment: x\nAAAA\n").decode()):
            with self.assertRaises(ids.KeyError_):
                ids.pubkey_id(bad)
            with self.assertRaises(ids.KeyError_):
                ids.signature_id(bad)

    def test_a_signature_is_not_a_key(self):
        with self.assertRaises(ids.KeyError_):
            ids.pubkey_id(SIGNATURE)


class Manifest(unittest.TestCase):
    def build(self, folder, **kwargs):
        args = dict(tag="v1.0.0", repo_url=REPO, notes="n", pub_date="2026-12-01T10:00:00Z", pubkey=PUBKEY)
        args.update(kwargs)
        return manifest.build(Path(folder), args.pop("tag"), args.pop("repo_url"), args.pop("notes"), args.pop("pub_date"), args.pop("pubkey"))

    def test_static_manifest_in_the_updater_format(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            result = self.build(tmp)
        self.assertEqual(result["version"], "1.0.0")
        self.assertEqual(result["notes"], "n")
        self.assertEqual(result["pub_date"], "2026-12-01T10:00:00Z")
        self.assertEqual(set(result["platforms"]), {"linux-x86_64", "windows-x86_64", "macos-aarch64"})
        linux = result["platforms"]["linux-x86_64"]
        self.assertEqual(linux["format"], "appimage")
        self.assertEqual(linux["url"], f"{REPO}/releases/download/v1.0.0/lattice_1.0.0_amd64.AppImage")
        self.assertEqual(linux["signature"], SIGNATURE)
        self.assertEqual(result["platforms"]["windows-x86_64"]["format"], "nsis")
        self.assertEqual(result["platforms"]["macos-aarch64"]["format"], "app")
        self.assertTrue(result["platforms"]["macos-aarch64"]["url"].endswith("/Lattice.app.tar.gz"))
        json.dumps(result)

    def test_main_writes_the_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            packages(folder)
            out = folder / "latest.json"
            code = manifest.main(["x", str(folder), "--tag", "v1.0.0", "--repo-url", REPO + "/", "--pubkey", PUBKEY, "--out", str(out)])
            self.assertEqual(code, 0)
            written = json.loads(out.read_text())
        self.assertIn("pub_date", written)
        self.assertNotIn("//releases", written["platforms"]["linux-x86_64"]["url"])

    def test_refuses_a_missing_signature(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            (Path(tmp) / "lattice_1.0.0_x64-setup.exe.sig").unlink()
            with self.assertRaises(SystemExit) as err:
                self.build(tmp)
        self.assertIn("setup.exe.sig", str(err.exception))

    def test_leaves_out_a_platform_that_was_not_built(self):
        # A Windows or macOS job skipped on a tag: its platform is not offered.
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp), names=("lattice_1.0.0_amd64.AppImage",))
            result = self.build(tmp)
        self.assertEqual(set(result["platforms"]), {"linux-x86_64"})

    def test_refuses_when_no_platform_was_built(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp), names=())
            with self.assertRaises(SystemExit) as err:
                self.build(tmp)
        self.assertIn("nothing to offer", str(err.exception))

    def test_refuses_a_doubled_platform(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp), names=("a.AppImage", "b.AppImage", "x-setup.exe", "Lattice.app.tar.gz"))
            with self.assertRaises(SystemExit) as err:
                self.build(tmp)
            self.assertIn("linux-x86_64", str(err.exception))

    def test_refuses_a_signature_of_another_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            (Path(tmp) / "Lattice.app.tar.gz.sig").write_text(other_key_signature())
            with self.assertRaises(SystemExit) as err:
                self.build(tmp)
        self.assertIn("not by the public key", str(err.exception))
        # Without a key to compare with, the signature is only checked for its shape.
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            (Path(tmp) / "Lattice.app.tar.gz.sig").write_text(other_key_signature())
            self.build(tmp, pubkey=None)

    def test_refuses_a_badly_formed_signature(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            (Path(tmp) / "lattice_1.0.0_amd64.AppImage.sig").write_text("garbage")
            with self.assertRaises(SystemExit):
                self.build(tmp)

    def test_refuses_a_bad_tag_and_a_renamed_asset(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            for tag in ("1.0.0", "v1.0", "vlatest", "v1.0.0 "):
                with self.assertRaises(SystemExit):
                    self.build(tmp, tag=tag)
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp), names=("Lattice 1.0.0.AppImage", "x-setup.exe", "Lattice.app.tar.gz"))
            with self.assertRaises(SystemExit) as err:
                self.build(tmp)
        self.assertIn("rename", str(err.exception))

    def test_prerelease_tag_keeps_its_suffix(self):
        with tempfile.TemporaryDirectory() as tmp:
            packages(Path(tmp))
            self.assertEqual(self.build(tmp, tag="v1.1.0-rc.1")["version"], "1.1.0-rc.1")


class Signing(unittest.TestCase):
    def test_app_tarball_has_the_bundle_as_top_folder_and_keeps_links(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "Lattice.app"
            (app / "Contents" / "MacOS").mkdir(parents=True)
            (app / "Contents" / "MacOS" / "lattice").write_bytes(b"bin")
            (app / "Contents" / "Frameworks").mkdir()
            (app / "Contents" / "Frameworks" / "Current").symlink_to("Versions/1.0")
            target = signing.tar_app(app)
            self.assertEqual(target.name, "Lattice.app.tar.gz")
            with tarfile.open(target) as tar:
                names = tar.getnames()
                link = tar.getmember("Lattice.app/Contents/Frameworks/Current")
            self.assertIn("Lattice.app/Contents/MacOS/lattice", names)
            self.assertTrue(all(name.startswith("Lattice.app") for name in names))
            self.assertTrue(link.issym())
            self.assertEqual(link.linkname, "Versions/1.0")

    def test_only_updatable_packages_are_signed(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            packages(folder, sign=False, names=("lattice_1.0.0_amd64.AppImage", "lattice_1.0.0_x64-setup.exe"))
            (folder / "lattice_1.0.0_x64_en-US.msi").write_bytes(b"msi")
            (folder / "Lattice.app").mkdir()
            (folder / "Lattice.app" / "x").write_bytes(b"x")
            names = sorted(p.name for p in signing.artifacts(folder))
        self.assertEqual(names, ["Lattice.app.tar.gz", "lattice_1.0.0_amd64.AppImage", "lattice_1.0.0_x64-setup.exe"])

    def test_refuses_to_run_without_the_key(self):
        keep = {name: os.environ.pop(name, None) for name in (signing.KEY, signing.PASSWORD)}
        try:
            self.assertEqual(signing.main(["x", tempfile.gettempdir()]), 1)
        finally:
            for name, value in keep.items():
                if value is not None:
                    os.environ[name] = value

    def test_scrub_hides_the_secrets(self):
        os.environ[signing.KEY] = "SECRETKEYVALUE"
        os.environ[signing.PASSWORD] = "hunter2"
        try:
            self.assertEqual(signing.scrub("bad key SECRETKEYVALUE / hunter2"), "bad key *** / ***")
        finally:
            del os.environ[signing.KEY], os.environ[signing.PASSWORD]


if __name__ == "__main__":
    unittest.main()

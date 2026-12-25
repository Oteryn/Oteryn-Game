#!/usr/bin/env python3
"""Tests stage_release.py with the committed gameplay and NPC inputs and a small World bundle.

usage: python3 deploy/admin-host-lifecycle/test_stage_release.py
"""
import hashlib
import json
import os
import pathlib
import tempfile
import tomllib
import unittest

import stage_release as stage

# A v9 and a v8 bundle header with an empty manifest, and the digest that `digest_of` in
# crates/world-bundle/src/bundle.rs gives each. They are fixed, so that the script cannot
# confirm its own rule.
V9 = (
    b"OTWB\x09\x00\x00\x00\x02\x00\x00\x00\x00\x00\x00\x00{}",
    "278169dbb08d02e9bd466d74ef755181bbbc9189ba28d808515ea7d55ddc6cd4",
)
V8 = (
    b"OTWB\x08\x00\x00\x00\x02\x00\x00\x00\x00\x00\x00\x00{}",
    "def889faeccf312cad5a5ac81b3d8fc619aba99d1ac48023cd4375c190d7be20",
)


class StageRelease(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name)
        self.releases = self.root / "releases"
        self.releases.mkdir()
        self.binary = self.root / "server"
        self.binary.write_bytes(b"server")
        self.bundle = self.root / "world.otwb"
        self.pin = json.loads(stage.WORLD_PIN.read_bytes())
        self.use(*V9)

    def use(self, body, digest):
        self.bundle.write_bytes(body + bytes.fromhex(digest))
        self.pin["digest"] = digest

    def stage(self, revision="game.0123456789ab"):
        pin = self.root / "pin.json"
        pin.write_text(json.dumps(self.pin))
        return stage.stage(self.binary, self.bundle, revision, self.releases, pin)

    def refused(self, reason, **arguments):
        with self.assertRaisesRegex(ValueError, reason):
            self.stage(**arguments)
        self.assertEqual(list(self.releases.iterdir()), [], "a refused release leaves nothing")

    def test_the_release_is_complete_and_named_by_its_manifest(self):
        previous = os.umask(0o002)
        self.addCleanup(os.umask, previous)
        package = self.stage()
        self.assertEqual([path.name for path in self.releases.iterdir()], [package])
        release = self.releases / package
        manifest = (release / stage.MANIFEST).read_bytes()
        self.assertEqual(hashlib.sha256(manifest).hexdigest(), package)
        listed = dict(line.split("  ")[::-1] for line in manifest.decode().splitlines())
        self.assertEqual(list(listed), sorted(listed))
        files = {
            path.relative_to(release).as_posix(): path
            for path in release.rglob("*")
            if path.is_file()
        }
        del files[stage.MANIFEST]
        self.assertEqual(
            listed,
            {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in files.items()},
        )
        for path in (release, *release.rglob("*")):
            executable = path.is_dir() or path == release / "bin/oteryn-game-server"
            self.assertEqual(path.stat().st_mode & 0o7777, 0o755 if executable else 0o644, path)
        # The paths that oteryn-game-server.service opens.
        for name in (
            "bin/oteryn-game-server",
            "gameplay/content/spells.manifest.json",
            "npc-data/PROJECT_SHA256",
            "npc-data/content/world/project.json",
            "world/world.otbundle",
        ):
            self.assertIn(name, files)
        start = self.pin["entry_start"]
        self.assertEqual(
            tomllib.loads((release / "nodespec/content.toml").read_text()),
            {
                "readiness": {
                    "content_revision": "game.0123456789ab",
                    "map_revision": self.pin["digest"],
                },
                "world_bundle": {
                    "content_revision": self.pin["content_revision"],
                    "digest": self.pin["digest"],
                    "project_format_version": self.pin["project_format_version"],
                    "start_floor": start["floor"],
                    "start_x": start["x"],
                    "start_y": start["y"],
                    "world_schema_version": self.pin["world_schema_version"],
                },
            },
        )
        # The same inputs give the same package, which is never replaced.
        with self.assertRaises(OSError):
            self.stage()
        self.assertEqual([path.name for path in self.releases.iterdir()], [package])

    def test_both_bundle_formats_of_the_node_are_accepted(self):
        for body, digest in (V9, V8):
            self.use(body, digest)
            self.assertEqual(stage.bundle_digest(self.bundle), digest)
            self.stage()

    def test_a_bundle_that_is_not_the_pinned_one_is_refused(self):
        self.pin["digest"] = "0" * 64
        self.refused("not the pinned one")
        self.bundle.write_bytes(b"x" + self.bundle.read_bytes())
        self.refused("damaged")
        # The digest of one format does not fit the other.
        self.use(V8[0], V9[1])
        self.refused("damaged")

    def test_a_bundle_larger_than_the_node_reads_is_refused_unread(self):
        # Sparse, so the file needs no space.
        with open(self.bundle, "r+b") as bundle:
            bundle.truncate(stage.MAX_BUNDLE_BYTES + 1)
        self.refused("larger")
        with self.assertRaisesRegex(ValueError, "larger"):
            stage.bundle_digest(self.bundle)

    def test_a_bundle_is_hashed_in_parts(self):
        body = V9[0] + bytes(range(256)) * 12289
        digest = hashlib.sha256(b"OTERYN_WORLD_BUNDLE/v9\0" + body).hexdigest()
        self.use(body, digest)
        self.assertEqual(stage.bundle_digest(self.bundle), digest)
        for size in (0, 5, 31, 32):
            self.bundle.write_bytes(b"x" * size)
            with self.assertRaisesRegex(ValueError, "damaged"):
                stage.bundle_digest(self.bundle)

    def test_values_that_the_node_refuses_are_refused(self):
        for revision in ("", "a/b", 'a"\n', "x" * 129):
            self.refused("revision", revision=revision)
        self.pin["entry_start"]["floor"] = 16
        self.refused("floor")

    def test_a_production_pin_and_another_project_are_refused(self):
        self.pin["production"] = True
        self.refused("non-production")
        self.pin |= {"production": False, "content_revision": "another-project"}
        self.refused("different projects")

    def test_entries_that_the_host_refuses_are_refused(self):
        release = self.root / "release"
        release.mkdir()
        (release / ".hidden").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "path"):
            stage.seal(release)
        (release / ".hidden").unlink()
        (release / "link").symlink_to(self.binary)
        with self.assertRaisesRegex(ValueError, "regular"):
            stage.seal(release)
        (release / "link").unlink()
        os.link(self.binary, release / "linked")
        with self.assertRaisesRegex(ValueError, "hard link"):
            stage.seal(release)
        self.assertEqual(self.binary.stat().st_nlink, 2, "the shared file stays")
        (release / "linked").unlink()
        (release / "world").mkdir()
        with self.assertRaisesRegex(ValueError, "world is an empty directory"):
            stage.seal(release)


if __name__ == "__main__":
    unittest.main()

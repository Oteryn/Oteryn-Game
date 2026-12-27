from __future__ import annotations

import hashlib
import subprocess
import sys
import tempfile
import unittest
from collections import Counter
from pathlib import Path

from producer import (
    build_snapshot,
    canonical_json_bytes,
    load_json_file,
    verify_snapshot,
    write_snapshot_files,
)


class PublicViewArtifactTests(unittest.TestCase):
    def test_rust_adapter_input_matches_the_physical_validator(self):
        root = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "catalog.json"
            subprocess.run(
                [sys.executable, "tools/game-platform-catalog/build.py", "--preproduction", output],
                cwd=root, check=True,
            )
            snapshot = load_json_file(output)
            verify_snapshot(snapshot)
            support = {row["capability_id"]: row["support"] for row in snapshot["capability_manifest"]}
            completeness = {row["capability_id"]: row["state"] for row in snapshot["completeness_manifest"]}
            records = snapshot["entities"] + snapshot["relations"]
            counts = Counter(row["capability_id"] for row in records)
            self.assertEqual(set(counts), {"item", "creature", "npc", "npc_shop", "creature_loot"})
            self.assertEqual(len(support), 8)
            self.assertEqual({cap for cap in support if support[cap] == "supported"}, set(counts))
            self.assertEqual(completeness["item"], "complete")
            self.assertEqual(completeness["creature_loot"], "partial")
            self.assertTrue(all(completeness[cap] == "unknown" for cap in support.keys() - counts.keys()))
            self.assertTrue(all(row["type"] == row["capability_id"] for row in records))
            self.assertTrue(all(row["data"]["payload_revision"] == 1 for row in records))
            item = next(row for row in snapshot["entities"] if row["content_key"] == "oteryn:item.tibia.i1000")
            self.assertEqual(item["data"], {
                "payload_revision": 1, "definition_revision": "definition-r1",
                "materializable": False, "stack_class": "Unknown", "name": "dry grass",
            })
            self.assertEqual(snapshot["tombstones"], [])

    def test_default_build_preserves_published_unsupported_profile(self):
        from build import build

        root = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "catalog.json"
            build(root, output)
            snapshot = load_json_file(output)
            verify_snapshot(snapshot)
            self.assertEqual(len(snapshot["capability_manifest"]), 8)
            self.assertEqual({row["support"] for row in snapshot["capability_manifest"]}, {"unsupported"})
            self.assertEqual({row["state"] for row in snapshot["completeness_manifest"]}, {"unknown"})
            self.assertEqual([snapshot[key] for key in ("entities", "relations", "tombstones")], [[], [], []])

    def test_towns_need_a_populated_mode(self):
        from build import build

        for mode in ({}, {"achievement_feed": True}):
            with self.subTest(mode=mode), self.assertRaisesRegex(ValueError, "towns need"):
                build(Path("."), Path("private.json"), towns=True, **mode)

    def test_build_uses_pinned_projection_and_producer(self):
        from unittest.mock import patch

        from build import build

        root = Path(__file__).resolve().parents[2]
        projection = "crates/gameplay/content/src/content/project/public_view.rs"
        producer = "tools/game-platform-catalog/producer.py"
        expected_ruleset = "oteryn:ruleset.public-catalog-candidate"
        changed_ruleset = "oteryn:ruleset.catalog-provenance-regression"

        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            checkout = directory / "checkout"
            subprocess.run(["git", "worktree", "add", "--quiet", "--detach", checkout, "HEAD"],
                           cwd=root, check=True)
            try:
                git_output = subprocess.check_output

                def git(*args):
                    return git_output(["git", *args], cwd=checkout, text=True).strip()

                before = git("rev-parse", "HEAD")
                projection_path = checkout / projection
                original_projection = projection_path.read_text(encoding="utf-8")
                self.assertIn(expected_ruleset, original_projection)
                projection_path.write_text(original_projection.replace(expected_ruleset, changed_ruleset),
                                           encoding="utf-8")
                producer_path = checkout / producer
                original_producer = producer_path.read_text(encoding="utf-8")
                producer_path.write_text(
                    original_producer.replace(
                        'CONTENT_AUTHORITY_ID = "oteryn-native"',
                        'CONTENT_AUTHORITY_ID = "oteryn-provenance-regression"',
                    ),
                    encoding="utf-8",
                )
                dirty = directory / "dirty.json"
                subprocess.run(
                    [sys.executable, "tools/game-platform-catalog/build.py", dirty],
                    cwd=checkout, check=True, capture_output=True,
                )
                dirty_snapshot = load_json_file(dirty)
                with self.subTest(source="dirty Rust projection"):
                    self.assertEqual(dirty_snapshot["source_revision"], before)
                    self.assertEqual(dirty_snapshot["ruleset_id"], expected_ruleset)
                with self.subTest(source="dirty Python producer"):
                    self.assertEqual(dirty_snapshot["content_authority_id"], "oteryn-native")
                producer_path.write_text(original_producer, encoding="utf-8")

                git("add", projection)
                git("-c", "user.name=Catalogue regression", "-c", "user.email=regression@example.invalid",
                    "commit", "--quiet", "-m", "Change projection metadata")
                after = git("rev-parse", "HEAD")
                git("switch", "--quiet", "--detach", before)

                def switch_after_revision(args, **kwargs):
                    result = git_output(args, **kwargs)
                    if args == ["git", "rev-parse", "HEAD"]:
                        git("switch", "--quiet", "--detach", after)
                    return result

                switched = directory / "switched.json"
                with patch("build.subprocess.check_output", side_effect=switch_after_revision):
                    build(checkout, switched)
                switched_snapshot = load_json_file(switched)
                with self.subTest(source="clean checkout switched after revision capture"):
                    self.assertEqual(git("rev-parse", "HEAD"), after)
                    self.assertEqual(switched_snapshot["source_revision"], before)
                    self.assertEqual(switched_snapshot["ruleset_id"], expected_ruleset)

            finally:
                subprocess.run(["git", "worktree", "remove", "--force", checkout], cwd=root, check=True)

    def test_same_content_produces_identical_bytes_and_transport_digest(self):
        source = load_json_file(Path(__file__).parent / "fixtures/unsupported-native-input.json")
        with tempfile.TemporaryDirectory() as temporary:
            first = Path(temporary) / "first.json"
            second = Path(temporary) / "second.json"
            for output in (first, second):
                write_snapshot_files(build_snapshot(source), output)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            digest = hashlib.sha256(first.read_bytes()).hexdigest()
            self.assertTrue(first.with_suffix(".json.sha256").read_text().startswith(digest))
            self.assertEqual(
                canonical_json_bytes(build_snapshot(source)) + b"\n", first.read_bytes()
            )


class AchievementFeedTests(unittest.TestCase):
    def test_achievement_feed_builds_pinned_private_pair(self):
        from build import build

        root = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "achievement-catalogue.json"
            try:
                build(root, output, achievement_feed=True)
            except TypeError as error:
                self.fail(f"G4_RED private build entry point unavailable: {error}")
            from producer import verify_achievement_catalogue_files
            catalogue = verify_achievement_catalogue_files(output)
            self.assertEqual(catalogue["source_revision"], subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=root, text=True).strip())
            self.assertEqual(catalogue["contract_version"], 1)
            self.assertGreater(len(catalogue["achievements"]), 1)
            self.assertTrue(any(row["featureable"] for row in catalogue["achievements"]))
            self.assertTrue(any(not row["featureable"] for row in catalogue["achievements"]))
            first = output.read_bytes()
            build(root, output, achievement_feed=True)
            self.assertEqual(first, output.read_bytes())

    def test_achievement_feed_refuses_invalid_catalogue_without_replacing_pair(self):
        import producer

        self.assertTrue(hasattr(producer, "write_achievement_catalogue_files"),
                        "G4_RED private pair validator unavailable")
        fixture = Path(__file__).resolve().parents[2] / (
            "docs/contracts/fixtures/achievement-feed-v1/catalogue.valid.json")
        catalogue = load_json_file(fixture)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "private.json"
            expected = catalogue["source_revision"]
            with self.assertRaisesRegex(producer.CatalogValidationError, "public upload"):
                producer.write_achievement_catalogue_files(
                    catalogue, path.with_name("game-platform-catalog.json"), expected
                )
            self.assertFalse(path.with_name("game-platform-catalog.json").exists())
            producer.write_achievement_catalogue_files(catalogue, path, expected)
            before = path.read_bytes(), path.with_suffix(".json.sha256").read_bytes()
            invalid_rows = [
                {"achievement_id": "oteryn:achievement/" + "a" * 142},
                {"version": "x" * 129}, {"name": "é" * 65}, {"name": "\n"},
                {"featureable": "false"}, {"featureable": {}},
            ]
            for change in invalid_rows:
                invalid = {**catalogue, "achievements": [
                    {**catalogue["achievements"][0], **change}
                ]}
                with self.subTest(change=change), self.assertRaises(producer.CatalogValidationError):
                    producer.write_achievement_catalogue_files(invalid, path, expected)
            for invalid in (
                {**catalogue, "achievements": catalogue["achievements"] * 4097},
                {**catalogue, "achievements": catalogue["achievements"] * 2},
                {**catalogue, "source_revision": "0" * 40},
            ):
                with self.assertRaises(producer.CatalogValidationError):
                    producer.write_achievement_catalogue_files(invalid, path, expected)
            sidecar = path.with_suffix(".json.sha256")
            self.assertEqual(before, (path.read_bytes(), sidecar.read_bytes()))
            self.assertEqual(producer.verify_achievement_catalogue_files(path), catalogue)
            maximum_rows = {**catalogue, "achievements": [
                {**catalogue["achievements"][0], "achievement_id": f"oteryn:achievement/id{i:04}"}
                for i in range(4096)
            ]}
            producer.verify_achievement_catalogue(maximum_rows)
            producer.verify_achievement_catalogue({**catalogue, "achievements": [{
                "achievement_id": "oteryn:achievement/" + "a" * 141, "version": "v" * 128,
                "name": "é" * 64, "featureable": False,
            }]})
            deep = Path(directory) / "deep.json"
            deep.write_bytes(b'{"contract_version":1,"contract_version":1}')
            with self.assertRaisesRegex(producer.CatalogValidationError, "duplicate JSON object key"):
                load_json_file(deep, producer.ACHIEVEMENT_MAX_FILE_BYTES)
            deep.write_bytes(b"[" * 2000 + b"]" * 2000)
            with self.assertRaises(producer.CatalogValidationError):
                producer.verify_achievement_catalogue_files(deep)
            oversized = Path(directory) / "oversized.json"
            oversized.write_bytes(b" " * (producer.ACHIEVEMENT_MAX_FILE_BYTES + 1))
            with self.assertRaisesRegex(producer.CatalogValidationError, "file size"):
                producer.verify_achievement_catalogue_files(oversized)
            sidecar.write_bytes(before[1] + b"x")
            with self.assertRaises(producer.CatalogValidationError):
                producer.verify_achievement_catalogue_files(path)
            sidecar.write_bytes(b"0" * 64 + b"\n")
            with self.assertRaises(producer.CatalogValidationError):
                producer.verify_achievement_catalogue_files(path)

    def test_public_upload_file_list_excludes_private_mode(self):
        import re

        from build import build

        root = Path(__file__).resolve().parents[2]
        workflow = (root / ".github/workflows/rust.yml").read_text()
        public_command = next(line for line in workflow.splitlines()
                              if "game-platform-catalog/build.py" in line)
        paths = re.search(r"name: game-platform-catalog\n\s+path: \|\n((?: +\$\{\{[^\n]+\n)+)",
                          workflow)
        self.assertIsNotNone(paths)
        names = {line.strip().rsplit("/", 1)[-1] for line in paths[1].splitlines()}

        def check(command, uploads):
            self.assertNotIn("--achievement-feed", command)
            self.assertEqual(uploads, {"game-platform-catalog.json",
                                       "game-platform-catalog.json.sha256"})

        with self.assertRaises(AssertionError):
            check(public_command + " --achievement-feed", names)
        print("G4_RED public upload check rejected private mode")
        with self.assertRaises(AssertionError):
            check(public_command, names | {"achievement-catalogue.json"})
        print("G4_RED public upload check rejected private file")
        check(public_command, names)
        from unittest.mock import patch
        with patch("build._materialize_tree", side_effect=AssertionError(
            "G4_RED private mode reached the public upload basename"
        )), self.assertRaisesRegex(ValueError, "public upload"):
            build(root, root / "game-platform-catalog.json", achievement_feed=True)
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "game-platform-catalog.json"
            build(root, output)
            self.assertEqual({p.name for p in output.parent.iterdir()
                              if not p.name.startswith(".")}, names)

    def test_resync_is_documented_operator_step(self):
        import re

        root = Path(__file__).resolve().parents[2]
        operator = re.compile(r"public-projection\s+resync")
        contract = (root / "docs/contracts/OTERYN_GAME_ACHIEVEMENT_FEED_V1.md").read_text()
        sources = [
            root / "tools/game-platform-catalog/build.py",
            root / "tools/game-platform-catalog/producer.py",
            root / ("crates/gameplay/progression/src/bin/"
                    "oteryn-game-platform-achievement-catalogue.rs"),
        ]

        def check(document, builds):
            self.assertRegex(document, operator)
            for source in builds:
                self.assertNotRegex(source, operator)
                self.assertNotIn("game_public_projection_resync", source)

        with self.assertRaises(AssertionError):
            check(contract, ["subprocess.run(['oteryn-game-ops', 'public-projection resync'])"])
        with self.assertRaises(AssertionError):
            check("", [])
        print("G4_RED operator guard rejected executable resync and missing contract step")
        check(contract, (path.read_text() for path in sources))

    def test_grep_featureability_has_one_owner(self):
        import ast
        import re

        root = Path(__file__).resolve().parents[2]
        rust_scopes = ["crates/gameplay/social/src", "crates/gameplay/durability/src"]
        # Look for both fields in one Rust condition, regardless of order or polarity.
        match = re.compile(r"\b(?:secret\b[^;{}]*?[&|,][^;{}]*?\bretired"
                           r"|retired\b[^;{}]*?[&|,][^;{}]*?\bsecret)\b")
        for injected in ("!entry.secret && !entry.retired", "!(x.retired || x.secret)",
                         "(false == x.secret) && (x.retired != true)",
                         "matches!((x.retired, x.secret), (false, false))"):
            self.assertRegex(injected, match)
        rust = subprocess.run(
            ["rg", "-l", r"\b(secret|retired)\b", "-g", "*.rs", *rust_scopes],
            cwd=root, check=True, capture_output=True, text=True)
        offenders = []
        for path in rust.stdout.splitlines():
            source = (root / path).read_text()
            code = re.sub(r"(?m)^\s*//.*$", "", source)
            if match.search(code):
                offenders.append(path)

        def sees_both(node):
            tokens = set()
            for child in ast.walk(node):
                if isinstance(child, ast.Attribute):
                    tokens.add(child.attr)
                elif isinstance(child, ast.Name):
                    tokens.add(child.id)
                elif isinstance(child, ast.Subscript) and isinstance(child.slice, ast.Constant):
                    tokens.add(child.slice.value)
                elif isinstance(child, ast.Call):
                    tokens.update(arg.value for arg in child.args if isinstance(arg, ast.Constant))
            return {"secret", "retired"} <= tokens

        def uses_inline_condition(tree):
            return [
                node.lineno for node in ast.walk(tree)
                if isinstance(node, (ast.BoolOp, ast.Compare, ast.BinOp)) and sees_both(node)
            ]

        for injected in ('not (row.get("retired") or row.get("secret"))',
                         'not row["secret"] and not row["retired"]',
                         'row.secret == row.retired == False'):
            self.assertTrue(uses_inline_condition(ast.parse(injected)))
        python_paths = subprocess.run(
            ["rg", "-l", r"\b(secret|retired)\b", "-g", "*.py", "tools"],
            cwd=root, check=True, capture_output=True, text=True)
        for path in python_paths.stdout.splitlines():
            for line in uses_inline_condition(ast.parse((root / path).read_text())):
                offenders.append(f"{path}:{line}")
        self.assertFalse(offenders, f"G4_RED inline featureability: {offenders}")


if __name__ == "__main__":
    unittest.main()

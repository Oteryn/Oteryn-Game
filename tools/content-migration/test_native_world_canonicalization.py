"""Exercise completion and copyback fences; native serialization is checked by G4."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import native_world_canonicalization as canonical
import prebuilt
import questpc7_thaian_authoring as thaian
import regenerate_content as regenerate


def encode(value):
    return (json.dumps(value, separators=(",", ":")) + "\n").encode()


class NativeWorldCompletion(unittest.TestCase):
    def setUp(self):
        environment = patch.dict(os.environ)
        environment.start()
        self.addCleanup(environment.stop)
        os.environ.pop("OTERYN_WORLD_CANONICALIZER_MANIFEST", None)
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        root = Path(self.temporary.name)
        self.repo = root / "repo"
        self.world = root / "separate-package"
        self.calls = []
        packet = Path(thaian.ROOT) / thaian.PACKET
        self.write(self.repo / thaian.PACKET, packet.read_bytes())
        self.write(
            self.repo / "tools/content-migration/creature_admission_stage.py",
            b"fixture mapper\n",
        )
        self.write(
            self.repo / "crates/gameplay/content/src/content/project/v2.rs",
            b"pub enum ProjectV2Family {\n    Presentation,\n    Creature,\n    Behavior,\n    Npc,\n    Dialogue,\n    Service,\n    Encounter,\n}\n",
        )
        documents = {locator: {} for locator in canonical.DOCUMENTS}
        documents["definitions/reference.json"] = {"records": []}
        documents["definitions/declarations.json"] = {
            "records": [],
            "authoring_profiles": [],
        }
        documents["provenance/sources.json"] = {
            "sources": [],
            "source_identity_bindings": [],
        }
        documents["provenance/imports.json"] = {"batches": []}
        documents["project.json"] = {"project_revision": "fixture-r1"}
        for locator, value in documents.items():
            self.write(self.world / locator, encode(value))
        manifest = {
            "package_key": "oteryn:fixture",
            "package_revision": "fixture-r1",
            "semantic_schema_version": "fixture-v1",
            "licensing_metadata": "fixture",
            "documents": [
                {"locator": locator}
                for locator in canonical.DOCUMENTS
                if locator not in {"manifest.json", "content.lock.json", "project.json"}
            ],
        }
        manifest_raw = encode(manifest)
        digest = hashlib.sha256(manifest_raw).hexdigest()
        values = [
            manifest[k]
            for k in [
                "package_key",
                "package_revision",
                "semantic_schema_version",
                "licensing_metadata",
            ]
        ] + [digest]
        provenance = hashlib.sha256(
            b"".join(len(v.encode()).to_bytes(4, "big") + v.encode() for v in values)
        ).hexdigest()
        lock_raw = encode(
            {
                "entries": [
                    {
                        "package_key": "oteryn:fixture",
                        "package_revision": "fixture-r1",
                        "package_provenance_digest": provenance,
                    }
                ]
            }
        )
        self.write(self.world / "manifest.json", manifest_raw)
        self.write(self.world / "content.lock.json", lock_raw)
        self.write(
            self.world / "project.json",
            encode(
                {
                    "project_revision": "fixture-r1",
                    "manifest_sha256": digest,
                    "content_lock_sha256": hashlib.sha256(lock_raw).hexdigest(),
                }
            ),
        )
        self.write(self.world / "unmanaged/sentinel", b"retain caller sibling\n")
        authoring = Path(__file__).resolve().parents[2] / (
            "content/services/trade/crystal-npc-trade.authoring.json"
        )
        shops = json.loads(authoring.read_bytes())["shops"]
        self.write(
            self.repo / "content/services/trade/crystal-npc-trade.authoring.json",
            encode({"shops": [shop for shop in shops if shop["npc"] == "gamon"]}),
        )
        self.add_gamon()
        self.original = canonical.read_documents(self.world)

    def add_gamon(self):
        from questpc7_world_seal import refresh

        path = self.world / "definitions/declarations.json"
        document = json.loads(path.read_bytes())
        document["records"].append(
            {
                "kind": "NPC",
                "identity": {"key": "oteryn:npc.gamon", "revision": "definition-r1"},
                "services": [
                    {
                        "family": "Service",
                        "key": "oteryn:service.trade.gamon",
                        "revision": "definition-r1",
                    }
                ],
            }
        )
        document["records"].append(
            {
                "kind": "Service",
                "identity": {
                    "key": "oteryn:service.trade.gamon",
                    "revision": "definition-r1",
                },
                "offers": [
                    {
                        "item": {
                            "family": "Item",
                            "key": "oteryn:item.tibia.i2998",
                            "revision": "definition-r1",
                        },
                        "direction": "SellToPlayer",
                        "unit_price": 25,
                    }
                ],
            }
        )
        self.write(path, encode(document))
        refresh(self.repo, self.world)

    @staticmethod
    def write(path, raw):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(raw)

    def native_output(self, command, *, cwd, check):
        self.assertEqual(cwd, self.repo)
        self.assertTrue(check)
        self.assertEqual(
            command[:8],
            [
                "cargo",
                "run",
                "--locked",
                "-p",
                "oteryn-gameplay-content",
                "--bin",
                "oteryn-world-project-canonicalize",
                "--",
            ],
        )
        source = Path(command[command.index("--input-root") + 1])
        output = Path(command[command.index("--output-root") + 1])
        self.assertNotEqual(source, self.world)
        self.assertFalse(output.exists())
        shutil.copytree(source, output)
        self.calls.append(output)
        return subprocess.CompletedProcess(command, 0)

    def test_staged_definition_order_matches_native_comparators(self):
        declarations = self.world / "definitions/declarations.json"
        reference = self.world / "definitions/reference.json"

        def identity(family, key, revision="r1"):
            return {"family": family, "key": key, "revision": revision}

        npc_a = {"kind": "NPC", "identity": {"key": "oteryn:npc.arden"}}
        npc_z = {"kind": "NPC", "identity": {"key": "oteryn:npc.zella"}}
        dialogue = {"kind": "Dialogue", "identity": {"key": "oteryn:dialogue.arden"}}
        encounter = {"kind": "Encounter", "identity": {"key": "oteryn:encounter.one"}}
        presentation_a = identity("Presentation", "oteryn:presentation.arden")
        presentation_b = identity("Presentation", "oteryn:presentation.arden", "r2")
        behavior = identity("Behavior", "oteryn:behavior.one")
        self.write(
            declarations,
            encode(
                {
                    "records": [npc_z, encounter, dialogue, npc_a],
                    "authoring_profiles": [
                        {"target": target}
                        for target in (behavior, presentation_b, presentation_a)
                    ],
                }
            ),
        )
        self.write(
            reference,
            encode(
                {
                    "records": [
                        {"identity": target} for target in (presentation_a, behavior)
                    ],
                }
            ),
        )

        canonical.sort_staged_definitions(self.repo, self.world)

        content = json.loads(declarations.read_bytes())
        self.assertEqual(content["records"], [npc_a, npc_z, dialogue, encounter])
        self.assertEqual(
            [row["target"] for row in content["authoring_profiles"]],
            [presentation_a, presentation_b, behavior],
        )
        self.assertEqual(
            [row["identity"] for row in json.loads(reference.read_bytes())["records"]],
            [behavior, presentation_a],
        )
        before = declarations.read_bytes(), reference.read_bytes()
        canonical.sort_staged_definitions(self.repo, self.world)
        self.assertEqual(before, (declarations.read_bytes(), reference.read_bytes()))

    def test_standalone_uses_native_completion_for_the_explicit_package(self):
        self.write(
            self.repo / "content/world/project.json",
            b"do not borrow repository output\n",
        )
        with patch.object(canonical.subprocess, "run", side_effect=self.native_output):
            extent = thaian.install(self.repo, self.world)
        self.assertEqual(len(self.calls), 1)
        self.assertEqual(extent["creatures"], 1)
        self.assertEqual(extent["references"], 3)
        self.assertEqual(extent["imports"], 1)
        completed = canonical.read_documents(self.world)
        changed = {
            locator
            for locator in completed
            if completed[locator] != self.original[locator]
        }
        self.assertEqual(changed, canonical.OWNED_DOCUMENTS)
        self.assertEqual(
            (self.world / "unmanaged/sentinel").read_bytes(), b"retain caller sibling\n"
        )
        self.assertEqual(
            (self.repo / "content/world/project.json").read_bytes(),
            b"do not borrow repository output\n",
        )

    def test_predecessor_materializer_uses_output_first(self):
        materializer = self.repo / "materialize_content_world_project_v2"
        self.write(materializer, b"fixture executable")

        def native(command, *, cwd, check):
            self.assertEqual(cwd, self.repo)
            self.assertTrue(check)
            self.assertEqual(command[:2], [str(materializer), "--output-root"])
            self.assertEqual(command[3], "--canonicalize-root")
            self.assertEqual(len(command), 5)
            output, staging = Path(command[2]), Path(command[4])
            self.assertNotEqual(staging, self.world)
            self.assertFalse(output.exists())
            shutil.copytree(staging, output)
            self.calls.append(output)

        with patch.object(canonical.subprocess, "run", side_effect=native):
            extent = canonical.complete_world_project(
                self.repo, self.world, materializer=materializer
            )
        self.assertEqual(len(self.calls), 1)
        self.assertEqual(extent["creatures"], 1)

    def test_native_failure_cannot_leave_staged_python_bytes_in_the_input(self):
        default_world = self.repo / "content/world"
        shutil.copytree(self.world, default_world)
        with (
            patch.object(
                canonical.subprocess,
                "run",
                side_effect=subprocess.CalledProcessError(1, "cargo"),
            ) as native,
            self.assertRaises(subprocess.CalledProcessError),
        ):
            thaian.install(self.repo)
        native.assert_called_once()
        self.assertEqual(canonical.read_documents(default_world), self.original)

    def test_qualification_installs_buddel_before_native_serialization(self):
        def native(command, **kwargs):
            staging = Path(command[command.index("--input-root") + 1])
            install_buddel.assert_called_once_with(self.repo, staging)
            prices.assert_called_once_with(self.repo, staging)
            dialogue.assert_called_once_with(self.repo, staging)
            return self.native_output(command, **kwargs)

        argv = [
            "native_world_canonicalization.py",
            "--repo-root",
            str(self.repo),
            "--input-root",
            str(self.world),
        ]
        with (
            patch.object(sys, "argv", argv),
            patch("buddel_travel.install_buddel") as install_buddel,
            patch("travel_route_corrections.project_routes"),
            patch("import_cyclopedia_global.apply_trade_source"),
            patch("import_cyclopedia_global.load_capture"),
            patch("questpc7_world_seal.refresh"),
            patch("regional_npc_prices.install") as prices,
            patch("regional_npc_dialogue.install") as dialogue,
            # The W4 donor facts and walk repairs read real captures; this
            # fixture proves only the installer order around the writer.
            patch("w4_content.install"),
            patch("npc_walk_source_repairs.install"),
            patch.object(canonical.subprocess, "run", side_effect=native),
        ):
            canonical.main()
        self.assertEqual(len(self.calls), 1)

    def test_qualification_installs_travel_and_trades_before_native_serialization(self):
        item = {
            "family": "Item",
            "key": "oteryn:item.tibia.i3361",
            "revision": "fixture-r1",
        }
        service = {"key": "oteryn:service.trade.dixi", "revision": "fixture-r1"}
        offer = {"item": item, "direction": "SellToPlayer", "unit_price": 31}
        reference_path = self.world / "definitions/reference.json"
        reference = json.loads(reference_path.read_bytes())
        reference["records"].append({"kind": "Item", "identity": item})
        self.write(reference_path, encode(reference))
        declarations_path = self.world / "definitions/declarations.json"
        initial = json.loads(declarations_path.read_bytes())
        initial["records"].extend(
            [
                {"kind": "Service", "identity": service, "offers": [offer]},
                {
                    "kind": "NPC",
                    "identity": {"key": "oteryn:npc.dixi"},
                    "services": [service],
                },
            ]
        )
        self.write(declarations_path, encode(initial))

        def native(command, **kwargs):
            staging = Path(command[command.index("--input-root") + 1])
            install_buddel.assert_called_once_with(self.repo, staging)
            project_routes.assert_called_once_with(self.repo, staging)
            capture.assert_called_once_with(self.repo)
            prices.assert_called_once_with(self.repo, staging)
            dialogue.assert_called_once_with(self.repo, staging)
            locator = "definitions/declarations.json"
            declarations = (staging / locator).read_bytes()
            dixi = next(
                row for row in json.loads(declarations)["records"]
                if row["identity"]["key"] == service["key"]
            )
            self.assertEqual(dixi["offers"], [dict(offer, unit_price=25)])
            trade_document = json.loads(
                (staging / "definitions/declarations.json").read_bytes()
            )
            self.assertEqual(
                [row["kind"] for row in trade_document["records"]],
                ["NPC", "NPC", "Service", "Service", "Service"],
            )
            records = {row["identity"]["key"]: row for row in trade_document["records"]}
            gamon = records["oteryn:npc.gamon"]
            linked_offers = [records[ref["key"]]["offers"] for ref in gamon["services"]]
            self.assertEqual(
                [
                    [(offer["item"]["key"], offer["unit_price"]) for offer in offers]
                    for offers in linked_offers
                ],
                [[("oteryn:item.tibia.i2800", 30)], [("oteryn:item.tibia.i2797", 50)]],
            )
            manifest = json.loads((staging / "manifest.json").read_bytes())
            (seal,) = [
                row for row in manifest["documents"] if row["locator"] == locator
            ]
            self.assertEqual(seal["sha256"], hashlib.sha256(declarations).hexdigest())
            return self.native_output(command, **kwargs)

        argv = [
            "native_world_canonicalization.py",
            "--repo-root",
            str(self.repo),
            "--input-root",
            str(self.world),
        ]
        with (
            patch.object(sys, "argv", argv),
            patch("buddel_travel.install_buddel") as install_buddel,
            patch("travel_route_corrections.project_routes") as project_routes,
            patch("regional_npc_prices.install") as prices,
            patch("regional_npc_dialogue.install") as dialogue,
            # The W4 donor facts and walk repairs read real captures; this
            # fixture proves only the installer order around the writer.
            patch("w4_content.install"),
            patch("npc_walk_source_repairs.install"),
            patch(
                "import_cyclopedia_global.load_capture",
                return_value={3361: {"npc_buy_from": [{"npc": "Dixi", "price": 25}]}},
            ) as capture,
            patch.object(canonical.subprocess, "run", side_effect=native),
        ):
            canonical.main()
        self.assertEqual(len(self.calls), 1)

    def test_staged_admissions_precede_writer_and_do_not_rewrite_checkout(self):
        import crystal_creature_parity as parity
        import crystal_spawn_creatures as spawn

        self.write(self.repo / parity.PACKET, b"fixture")
        self.write(self.repo / spawn.PATH, b"fixture")
        paths = [
            "crates/gameplay/content/src/content/npc_catalogue.rs",
            regenerate.PIN_PATH,
            "apps/game-server/tests/content_npc_catalogue.rs",
        ]
        for path in paths:
            self.write(self.repo / path, b"keep checkout untouched")

        def native(command, **kwargs):
            staged = Path(command[command.index("--input-root") + 1])
            install_spawn.assert_called_once_with(self.repo, staged)
            install_buddel.assert_called_once_with(self.repo, staged)
            install_parity.assert_called_once_with(self.repo, staged)
            prices.assert_called_once_with(self.repo, staged)
            dialogue.assert_called_once_with(self.repo, staged)
            self.native_output(command, **kwargs)
            raise subprocess.CalledProcessError(1, command)

        with (
            patch.object(spawn, "install") as install_spawn,
            patch("buddel_travel.install_buddel") as install_buddel,
            patch("travel_route_corrections.project_routes"),
            patch("import_cyclopedia_global.apply_trade_source"),
            patch("import_cyclopedia_global.load_capture"),
            patch("questpc7_world_seal.refresh"),
            patch("regional_npc_prices.install") as prices,
            patch("regional_npc_dialogue.install") as dialogue,
            # The W4 donor facts and walk repairs read real captures; this
            # fixture proves only the installer order around the writer.
            patch("w4_content.install"),
            patch("npc_walk_source_repairs.install"),
            patch.object(parity, "install_documents") as install_parity,
            patch.object(canonical.subprocess, "run", side_effect=native),
        ):
            with self.assertRaises(subprocess.CalledProcessError):
                canonical.complete_world_project(self.repo, self.world, include_world_successors=True)
        self.assertEqual(canonical.read_documents(self.world), self.original)
        for path in paths:
            self.assertEqual((self.repo / path).read_bytes(), b"keep checkout untouched")

    def test_normal_regeneration_completes_natively_before_refreshing_pins(self):
        world = self.repo / "content/world"
        shutil.copytree(self.world, world)
        index = self.repo / "content/items/index.json"
        shard = "content/items/definitions/items-00000-00000.json"
        self.write(index, encode({
            "schema": "OTERYN_FAMILY_INDEX/v1", "family": "Item", "record_count": 0,
        }))
        self.write(self.repo / shard, encode({
            "schema": "OTERYN_ITEM_AUTHORING_SHARD/v1",
            "family": "Item",
            "source_legacy_role": "content/world/definitions/reference.json",
            "shard": {"index": 0, "start": 0, "end": 0, "count": 1},
            "records": [{"definition": {"kind": "Item", "identity": {
                "family": "Item", "key": "oteryn:item.fixture", "revision": "fixture-r1",
            }}}],
        }))
        producer = self.repo / "materialize_content_world_project_v2"
        self.write(producer, b"fixture executable")
        canonical_outputs = []

        class Completed(Exception):
            pass

        def canonical_writer(command, *, cwd, check):
            self.assertEqual(command[0], str(producer))
            self.assertEqual(cwd, self.repo)
            self.assertTrue(check)
            source = Path(command[command.index("--canonicalize-root") + 1])
            output = Path(command[command.index("--output-root") + 1])
            self.assertNotEqual(source, world)
            install_buddel.assert_called_once_with(self.repo, source)
            project_routes.assert_called_once_with(self.repo, source)
            prices.assert_called_once_with(self.repo, source)
            dialogue.assert_called_once_with(self.repo, source)
            self.assertFalse(output.exists())
            for locator in canonical.DOCUMENTS:
                self.write(output / locator, (source / locator).read_bytes())
            canonical_outputs.append(output)

        def materialize():
            inventory = json.loads(index.read_bytes())
            self.assertEqual(inventory["record_count"], 1)
            self.assertEqual(inventory["shards"], [shard])
            canonical.complete_world_project(
                self.repo, world, include_world_successors=True,
                materializer=producer,
            )

        def measured():
            self.assertEqual(len(canonical_outputs), 1)
            self.assertNotEqual(canonical.read_documents(world), self.original)
            raise Completed

        with (
            patch.object(sys, "argv", ["regenerate_content.py"]),
            patch.object(regenerate, "ROOT", self.repo),
            patch.object(regenerate, "WORLD", world),
            patch.object(regenerate, "run"),
            patch.object(regenerate, "refresh_quest_callback_proof"),
            patch.object(regenerate, "materialize_world", side_effect=materialize),
            patch("regional_npc_prices.install") as prices,
            patch("regional_npc_dialogue.install") as dialogue,
            # The W4 donor facts and walk repairs read real captures; this
            # fixture proves only the installer order around the writer.
            patch("w4_content.install"),
            patch("npc_walk_source_repairs.install"),
            patch("buddel_travel.install_buddel") as install_buddel,
            patch("travel_route_corrections.project_routes") as project_routes,
            patch("import_cyclopedia_global.apply_trade_source"),
            patch("import_cyclopedia_global.load_capture"),
            patch("questpc7_world_seal.refresh"),
            patch.object(regenerate, "refresh_source_cohort_extent", side_effect=measured),
            patch.object(regenerate, "repin_rust_inventory") as repin,
            patch.object(canonical.subprocess, "run", side_effect=canonical_writer),
            self.assertRaises(Completed),
        ):
            regenerate.main()
        repin.assert_not_called()

    def test_world_canonicalizer_copies_only_a_complete_document_inventory(self):
        producer = self.repo / "materialize_content_world_project_v2"
        self.write(producer, b"fixture executable")
        world = self.repo / "content/world"
        for scenario in ("complete", "missing", "unexpected", "refused"):
            with self.subTest(scenario=scenario):
                shutil.copytree(self.world, world)

                def writer(command, *, cwd, check):
                    self.assertEqual(command[0], str(producer))
                    self.assertEqual(cwd, self.repo)
                    self.assertTrue(check)
                    source = Path(command[command.index("--canonicalize-root") + 1])
                    output = Path(command[command.index("--output-root") + 1])
                    self.assertFalse(output.exists())
                    if scenario == "refused":
                        raise subprocess.CalledProcessError(1, command)
                    shutil.copytree(source, output)
                    if scenario == "missing":
                        (output / "definitions/reference.json").unlink()
                    if scenario == "unexpected":
                        self.write(output / "unexpected.json", b"unexpected\n")

                with patch.object(canonical.subprocess, "run", side_effect=writer):
                    if scenario == "complete":
                        canonical.complete_world_project(
                            self.repo, world, materializer=producer
                        )
                        actual = canonical.read_documents(world)
                        changed = {key for key in actual if actual[key] != self.original[key]}
                        self.assertEqual(changed, canonical.OWNED_DOCUMENTS)
                    else:
                        with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                            canonical.complete_world_project(
                                self.repo, world, materializer=producer
                            )
                        self.assertEqual(canonical.read_documents(world), self.original)
                self.assertEqual(
                    (world / "unmanaged/sentinel").read_bytes(), b"retain caller sibling\n"
                )
                shutil.rmtree(world)

    def test_missing_extra_or_changed_unowned_output_refuses_every_replacement(self):
        def missing(output):
            (output / "project.json").unlink()

        def extra(output):
            (output / "unexpected.json").write_bytes(b"{}\n")

        def unowned(output):
            (output / "editor/author.json").write_bytes(b'{"drift":true}\n')

        for mutate in [missing, extra, unowned]:
            with self.subTest(mutation=mutate.__name__):

                def native(command, *, mutation=mutate, **kwargs):
                    result = self.native_output(command, **kwargs)
                    mutation(self.calls[-1])
                    return result

                with (
                    patch.object(canonical.subprocess, "run", side_effect=native),
                    self.assertRaises(ValueError),
                ):
                    canonical.complete_world_project(self.repo, self.world)
                self.assertEqual(canonical.read_documents(self.world), self.original)

    def test_native_output_cannot_drop_an_authored_source(self):
        def native(command, **kwargs):
            result = self.native_output(command, **kwargs)
            path = self.calls[-1] / "provenance/sources.json"
            document = json.loads(path.read_bytes())
            document["sources"] = []
            path.write_bytes(encode(document))
            return result

        with (
            patch.object(canonical.subprocess, "run", side_effect=native),
            self.assertRaisesRegex(ValueError, "source cohort"),
        ):
            canonical.complete_world_project(self.repo, self.world)
        self.assertEqual(canonical.read_documents(self.world), self.original)

    def test_live_input_change_is_not_overwritten_by_completed_output(self):
        replacement = b'{"concurrent":true}\n'

        def native(command, **kwargs):
            result = self.native_output(command, **kwargs)
            (self.world / "project.json").write_bytes(replacement)
            return result

        with (
            patch.object(canonical.subprocess, "run", side_effect=native),
            self.assertRaisesRegex(ValueError, "input changed"),
        ):
            canonical.complete_world_project(self.repo, self.world)
        expected = dict(self.original, **{"project.json": replacement})
        self.assertEqual(canonical.read_documents(self.world), expected)

    def test_staging_does_not_turn_a_managed_symlink_into_admissible_input(self):
        document = self.world / "editor/author.json"
        outside = self.repo / "outside.json"
        outside.write_bytes(document.read_bytes())
        document.unlink()
        document.symlink_to(outside)
        with (
            patch.object(canonical.subprocess, "run") as native,
            self.assertRaisesRegex(ValueError, "symlink"),
        ):
            canonical.complete_world_project(self.repo, self.world)
        native.assert_not_called()

    def prebuilt_writer(self):
        directory = self.repo / "prebuilt"
        directory.mkdir()
        binding = {
            "head": "1" * 40,
            "workspace": str(self.repo),
            "variant": prebuilt.VARIANT,
            "toolchain": "1.100.1",
            "profile": "dev",
        }
        manifest = dict(binding, executables={})
        for name, target in prebuilt.TARGETS.items():
            path = directory / target["name"]
            path.write_text(
                "#!/usr/bin/env python3\n"
                "import argparse, shutil\n"
                "p = argparse.ArgumentParser()\n"
                "p.add_argument('--input-root', required=True)\n"
                "p.add_argument('--output-root', required=True)\n"
                "args = p.parse_args()\n"
                "shutil.copytree(args.input_root, args.output_root)\n"
            )
            path.chmod(0o700)
            manifest["executables"][name] = dict(target, sha256=prebuilt.sha256(path))
        path = directory / "manifest.json"
        path.write_text(json.dumps(manifest))
        return path, binding

    def test_verified_prebuilt_writer_runs_on_the_explicit_staged_package(self):
        manifest, binding = self.prebuilt_writer()
        with patch.object(prebuilt, "identity", return_value=binding):
            extent = canonical.complete_world_project(
                self.repo, self.world, canonicalizer_manifest=manifest
            )
        self.assertEqual(extent["creatures"], 1)
        completed = canonical.read_documents(self.world)
        self.assertEqual(
            {name for name in completed if completed[name] != self.original[name]},
            canonical.OWNED_DOCUMENTS,
        )
        self.assertEqual(
            (self.world / "unmanaged/sentinel").read_bytes(), b"retain caller sibling\n"
        )

    def test_invalid_explicit_prebuilt_writer_cannot_fall_back_to_cargo(self):
        manifest, binding = self.prebuilt_writer()
        (manifest.parent / prebuilt.TARGETS["canonicalizer"]["name"]).write_bytes(
            b"changed"
        )
        for writer, environment in (
            ({"canonicalizer_manifest": manifest}, {}),
            (
                {"materializer": self.repo / "materializer"},
                {"OTERYN_WORLD_CANONICALIZER_MANIFEST": str(manifest)},
            ),
        ):
            with (
                self.subTest(writer=writer),
                patch.object(prebuilt, "identity", return_value=binding),
                patch.object(canonical.subprocess, "run") as native,
                patch.dict(canonical.os.environ, environment),
                self.assertRaisesRegex(ValueError, "checksum"),
            ):
                canonical.complete_world_project(self.repo, self.world, **writer)
            native.assert_not_called()
            self.assertEqual(canonical.read_documents(self.world), self.original)


if __name__ == "__main__":
    unittest.main()

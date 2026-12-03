import json
from pathlib import Path
import tempfile
import unittest

from drift_watch_world_authoring import PACKET, install


ROOT = Path(__file__).resolve().parents[2]


def write(path, document):
    path.write_text(json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n")


class DriftWatchWorldAuthoringTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.world = Path(temp.name)
        definitions = self.world / "definitions"
        definitions.mkdir()
        self.declarations = definitions / "declarations.json"
        self.reference = definitions / "reference.json"
        self.neighbors = [
            {"kind": "NPC", "identity": {"key": f"oteryn:npc.{name}", "revision": "definition-r1"}}
            for name in ("alice", "ruth")
        ]
        self.empty_package()

    def empty_package(self):
        write(self.declarations, {"records": self.neighbors, "authoring_profiles": []})
        write(self.reference, {"records": []})

    def snapshots(self):
        return self.declarations.read_bytes(), self.reference.read_bytes()

    def test_from_independent_source_then_repeat(self):
        self.assertTrue(install(ROOT, self.world))
        declarations, reference = map(json.loads, self.snapshots())
        alice, neris, ruth, dialogue = declarations["records"]
        self.assertEqual(self.neighbors, [alice, ruth])
        self.assertEqual(neris["identity"]["key"], "oteryn:npc.neris_vale")
        self.assertEqual(dialogue["identity"]["key"], neris["dialogue"]["key"])
        self.assertEqual(dialogue["keywords"][0]["triggers"], ["job"])
        profiles = {row["target"]["family"]: row for row in declarations["authoring_profiles"]}
        behavior, presentation = profiles["Behavior"], profiles["Presentation"]
        self.assertEqual(behavior["target"], neris["behavior"])
        self.assertFalse(behavior["data"]["profile"]["movement"]["can_walk"])
        self.assertEqual(presentation["target"], neris["presentation"])
        self.assertEqual(presentation["data"]["profile"]["asset_binding"], "canary.appearance:outfit/136")
        self.assertEqual(reference["records"][0]["identity"], behavior["target"])
        self.assertEqual(reference["records"][0]["client_projection"], "ServerOnly")
        self.assertEqual(reference["records"][1]["identity"], presentation["target"])
        self.assertEqual(reference["records"][1]["client_projection"], "ClientSafe")
        before = self.snapshots()
        self.assertFalse(install(ROOT, self.world))
        self.assertEqual(self.snapshots(), before)

    def test_conflicting_existing_owner_preserves_both_documents(self):
        packet = json.loads((ROOT / PACKET).read_bytes())
        cases = [
            (self.declarations, "records", "identity", packet["declarations"][1]),
            (self.declarations, "authoring_profiles", "target", packet["profiles"][1]),
            (self.reference, "records", "identity", packet["references"][0]),
        ]
        for path, group, field, owned in cases:
            with self.subTest(key=owned[field]["key"]):
                self.empty_package()
                document = json.loads(path.read_bytes())
                foreign = {**owned, field: {**owned[field], "revision": "foreign-r1"}}
                document[group].append(foreign)
                write(path, document)
                before = self.snapshots()
                with self.assertRaisesRegex(ValueError, "conflicts with existing World records"):
                    install(ROOT, self.world)
                self.assertEqual(self.snapshots(), before)

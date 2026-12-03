import json
import tempfile
import unittest
from pathlib import Path

from authored_world_contacts import install

ROOT = Path(__file__).resolve().parents[2]


class AuthoredWorldContactsTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.world = Path(temp.name)
        self.definitions = self.world / "definitions"
        self.definitions.mkdir()
        self.old = {"kind": "NPC", "identity": {"key": "oteryn:npc.other"}}
        self.declarations = self.definitions / "declarations.json"
        self.reference = self.definitions / "reference.json"
        self.declarations.write_text(
            json.dumps({"records": [self.old], "authoring_profiles": []})
        )
        self.reference.write_text('{"records":[]}')

    def test_from_independent_packet_then_repeat(self):
        install(ROOT, self.world)
        declarations = json.loads(self.declarations.read_bytes())
        by_key = {r["identity"]["key"]: r for r in declarations["records"]}
        npc = by_key["oteryn:npc.zella_fenwick"]
        self.assertEqual(self.old, by_key["oteryn:npc.other"])
        self.assertEqual("Zella Fenwick", npc["fields"][0]["value"]["value"])
        dialogue = by_key[npc["dialogue"]["key"]]
        self.assertEqual(dialogue["walkaway"], ["Mind the lantern."])
        profile = next(
            p
            for p in declarations["authoring_profiles"]
            if p["target"] == npc["presentation"]
        )
        self.assertEqual(
            profile["data"]["profile"]["asset_binding"], "canary.appearance:outfit/140"
        )
        references = json.loads(self.reference.read_bytes())["records"]
        self.assertEqual(
            [
                r["client_projection"]
                for r in references
                if r["identity"] == npc["presentation"]
            ],
            ["ClientSafe"],
        )
        before = self.declarations.read_bytes(), self.reference.read_bytes()
        install(ROOT, self.world)
        self.assertEqual(
            before, (self.declarations.read_bytes(), self.reference.read_bytes())
        )

    def test_conflicting_preexisting_dialogue_is_not_replaced(self):
        document = json.loads(self.declarations.read_bytes())
        document["records"].append(
            {
                "kind": "Dialogue",
                "identity": {"key": "oteryn:dialogue.npc.zella_fenwick"},
                "greet": ["Other"],
            }
        )
        self.declarations.write_text(json.dumps(document))
        before = self.declarations.read_bytes(), self.reference.read_bytes()
        with self.assertRaisesRegex(ValueError, "conflicts"):
            install(ROOT, self.world)
        self.assertEqual(
            before, (self.declarations.read_bytes(), self.reference.read_bytes())
        )

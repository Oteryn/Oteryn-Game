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
        self.declarations = self.definitions / "declarations.json"
        self.reference = self.definitions / "reference.json"
        self.declarations.write_text('{"records":[],"authoring_profiles":[]}')
        self.reference.write_text('{"records":[]}')

    def test_independent_packets_restore_both_gated_crossings(self):
        install(ROOT, self.world)
        declarations = json.loads(self.declarations.read_bytes())
        by_key = {r["identity"]["key"]: r for r in declarations["records"]}
        profiles = {
            r["target"]["key"]: r["data"]["profile"]
            for r in declarations["authoring_profiles"]
        }
        references = {
            r["identity"]["key"]
            for r in json.loads(self.reference.read_bytes())["records"]
        }
        for slug, expected_route, destination, level, outfit in [
            ("arden_cole", "radiant_expedition", (33991, 32638, 4), 300, 128),
            ("mira_sedge", "mainland_quay", (32312, 32210, 6), None, 136),
        ]:
            npc = by_key[f"oteryn:npc.{slug}"]
            self.assertTrue(by_key[npc["dialogue"]["key"]]["greet"])
            presentation = npc["presentation"]["key"]
            self.assertIn(presentation, references)
            self.assertEqual(
                profiles[presentation]["asset_binding"],
                f"canary.appearance:outfit/{outfit}",
            )
            (service,) = npc["services"]
            (route,) = by_key[service["key"]]["routes"]
            cell = route["destination"]
            self.assertEqual(tuple(cell[k] for k in ("x", "y", "floor")), destination)
            self.assertEqual(
                (
                    route["key"],
                    route.get("min_level"),
                    route["price"],
                    route["premium"],
                ),
                (expected_route, level, 0, False),
            )
            self.assertEqual(
                route["required_quest_tracks"],
                [
                    {
                        "track": "oteryn:quest-progress/radiant-expedition/briefing",
                        "minimum": 1,
                        "maximum": 1,
                    }
                ],
            )
        before = self.declarations.read_bytes(), self.reference.read_bytes()
        install(ROOT, self.world)
        self.assertEqual(
            before, (self.declarations.read_bytes(), self.reference.read_bytes())
        )

    def test_zella_uses_canonical_empty_fields_and_keeps_unowned_rows(self):
        old = {"kind": "NPC", "identity": {"key": "oteryn:npc.other"}}
        self.declarations.write_text(json.dumps({"records": [old], "authoring_profiles": []}))
        install(ROOT, self.world)
        records = json.loads(self.declarations.read_bytes())["records"]
        by_key = {row["identity"]["key"]: row for row in records}
        self.assertEqual(by_key[old["identity"]["key"]], old)
        contact = by_key["oteryn:npc.zella_fenwick"]
        dialogue = by_key[contact["dialogue"]["key"]]
        self.assertEqual(dialogue["walkaway"], ["Mind the lantern."])
        self.assertNotIn("keywords", dialogue)
        self.assertEqual(contact["services"], [])
        self.assertNotIn("oteryn:npc.neris_vale", by_key)

    def test_replay_accepts_native_zella_dialogue_and_refuses_a_foreign_overlay(self):
        install(ROOT, self.world)
        document = json.loads(self.declarations.read_bytes())
        native_dialogue = {
            "kind": "Dialogue",
            "identity": {
                "key": "oteryn:dialogue.npc.zella_fenwick",
                "revision": "definition-r1",
            },
            "greet": [
                "I keep the yard's signal book. Ask about the {lantern} if you can spare a moment."
            ],
            "farewell": ["Keep to the path."],
            "walkaway": ["Mind the lantern."],
            "fields": [],
        }
        index, = [
            i for i, row in enumerate(document["records"])
            if row["identity"] == native_dialogue["identity"]
        ]
        document["records"][index] = native_dialogue
        self.declarations.write_text(json.dumps(document))
        canonical = self.declarations.read_bytes(), self.reference.read_bytes()
        install(ROOT, self.world)
        self.assertEqual(canonical, (self.declarations.read_bytes(), self.reference.read_bytes()))

        native_dialogue["keywords"] = [
            {"key": "foreign", "triggers": ["foreign"], "reply": ["Foreign overlay."]}
        ]
        self.declarations.write_text(json.dumps(document))
        foreign = self.declarations.read_bytes(), self.reference.read_bytes()
        with self.assertRaisesRegex(ValueError, "oteryn:dialogue.npc.zella_fenwick:.*conflicts"):
            install(ROOT, self.world)
        self.assertEqual(foreign, (self.declarations.read_bytes(), self.reference.read_bytes()))

    def test_existing_service_cannot_be_replaced(self):
        self.declarations.write_text(
            '{"records":[{"kind":"Service","identity":{"key":"oteryn:service.travel.mira_sedge"},"routes":[]}],"authoring_profiles":[]}'
        )
        before = self.declarations.read_bytes(), self.reference.read_bytes()
        with self.assertRaisesRegex(ValueError, "conflicts"):
            install(ROOT, self.world)
        self.assertEqual(
            before, (self.declarations.read_bytes(), self.reference.read_bytes())
        )

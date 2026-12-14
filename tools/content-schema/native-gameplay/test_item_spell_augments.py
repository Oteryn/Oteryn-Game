import hashlib
import json
from pathlib import Path
import unittest
import xml.etree.ElementTree as ET
from item_spell_augments import parse_item_spell_augments, pinned_item_spell_augments


def item(kind, value="4", spell="fierce berserk"):
    return ET.fromstring(f'<item><attribute key="augments" value="1"><attribute key="{spell}" value="{kind}"><attribute key="value" value="{value}"/></attribute></attribute></item>')


class ItemSpellAugments(unittest.TestCase):
    def test_pinned_sanguine_legs_uses_accepted_spell_name(self):
        self.assertEqual(pinned_item_spell_augments(qualify_spell_names=True)[43876], [
            {"spell": "avatar of steel", "kind": "cooldown", "value": 900000},
            {"spell": "fierce berserk", "kind": "critical_extra_damage", "value": 800},
        ])

        self.assertEqual(pinned_item_spell_augments()[43876][1]["spell"], "fierce beserk")

    def test_sanguine_legs_conversion_refuses_drift_and_duplicates(self):
        from item_spell_augments import project_item_spell_augments

        revision = "47dfd51f45280a59a1d3e50ba7edd573d7234446"
        augment = {"spell": "fierce beserk", "kind": "critical_extra_damage", "value": 800}
        for source_revision, augments in (
            ("other revision", [augment]),
            (revision, [{**augment, "value": 801}]),
            (revision, [{**augment, "spell": "fierce berserk"}]),
            (revision, [augment, augment]),
            (revision, []),
        ):
            with self.subTest(revision=source_revision, augments=augments):
                with self.assertRaisesRegex(ValueError, "item augment conversion"):
                    project_item_spell_augments(source_revision, [
                        {"item_id": 43876, "augments": augments},
                    ])

        records = [
            {"item_id": 43876, "augments": [augment]},
            {"item_id": 43877, "augments": [augment]},
        ]
        self.assertEqual(project_item_spell_augments(revision, records)[43877], [augment])
        self.assertEqual(records[0]["augments"], [augment])
        with self.assertRaisesRegex(ValueError, "duplicate item augment source record"):
            project_item_spell_augments(revision, [records[0], records[0]])

    def test_pinned_sanguine_blade_units(self):
        # Canary 47dfd51f items.xml 43864; Crystal 201189f items.xml 43864.
        canary = parse_item_spell_augments(item("base damage"))
        crystal = parse_item_spell_augments(item("base", "400"), "crystal")
        self.assertEqual(canary, [{"spell": "fierce berserk", "kind": "base_damage", "value": 400}])
        self.assertEqual(canary[0], crystal[0])
        self.assertEqual(crystal[1]["kind"], "base_healing")

    def test_qualified_legs_augment_matches_active_fierce_berserk(self):
        content = Path(__file__).resolve().parents[3] / "content"
        manifest = json.loads((content / "spells.manifest.json").read_bytes())
        pin = manifest["catalog"]
        catalogue = (content / pin["path"]).read_bytes()
        self.assertEqual(hashlib.sha256(catalogue).hexdigest(), pin["sha256"])
        spell, = [
            entry["bundle"]["spell"]
            for entry in json.loads(catalogue)["bundles"]
            if entry["bundle"]["spell"]["name"] == "Fierce Berserk"
        ]
        self.assertEqual(spell["carrier"], "instant")
        facts = pinned_item_spell_augments(qualify_spell_names=True)
        self.assertEqual(
            [a["value"] for a in facts[43876]
             if a["kind"] == "critical_extra_damage" and a["spell"].lower() == spell["name"].lower()],
            [800],
        )
        self.assertIn(
            {"spell": "avatar of steel", "kind": "cooldown", "value": 900000},
            facts[43876],
        )

    def test_all_numeric_stages_and_cooldown_units(self):
        for kind in ("base healing", "critical hit chance", "critical extra damage", "mana leech", "life leech"):
            self.assertEqual(parse_item_spell_augments(item(kind, "8"))[0]["value"], 800)
        self.assertEqual(parse_item_spell_augments(item("cooldown", "2000"))[0]["value"], 2000)
        self.assertEqual(parse_item_spell_augments(item("ManaLeech", "800"), "crystal")[0]["value"], 800)

    def test_absence_disabled_unknown_and_bounds(self):
        self.assertEqual(parse_item_spell_augments(item("cooldown", "86400000"))[0]["value"], 86400000)
        node = item("base damage", "1000", "a" * 128)
        node[0].extend([node[0][0]] * 15)
        self.assertEqual(len(parse_item_spell_augments(node)), 16)
        self.assertEqual(parse_item_spell_augments(ET.fromstring("<item/>")), [])
        disabled = item("unsupported")
        disabled[0].set("value", "0")
        self.assertEqual(parse_item_spell_augments(disabled), [])
        for node in (item("wheel"), item("life leech", "-1"), item("base damage", "1001"), item("cooldown", "86400001")):
            with self.assertRaises(ValueError):
                parse_item_spell_augments(node)
        node = item("base damage")
        node[0].extend([node[0][0]] * 16)
        with self.assertRaises(ValueError):
            parse_item_spell_augments(node)

if __name__ == "__main__":
    unittest.main()

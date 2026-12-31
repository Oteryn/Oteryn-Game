import json
import unittest
from pathlib import Path

from native_item_consumer_facts import PREFIX, complete_plain_equipment

ROOT = Path(__file__).resolve().parents[2]
PROFILES = "content/items/definitions/spell-native-profiles.json"


def row(identifier, container=None):
    semantics = {"equipment": {"state": "KNOWN", "value": {}}}
    if container:
        semantics["container"] = container
    return {
        "production_definition": {"production_key": f"{PREFIX}{identifier}"},
        "admission": {"materializable": True},
        "semantics": semantics,
    }


class PlainEquipmentContainerTests(unittest.TestCase):
    def test_missing_fact_is_filled_except_for_a_client_container(self):
        objects = {1: {"flags": {}}, 2: {"flags": {"flags.container": True}}}
        rows = [row(1), row(1, {"state": "UNKNOWN"}), row(2), row(3)]
        complete_plain_equipment(rows, objects)
        self.assertEqual(
            [r["semantics"].get("container") for r in rows],
            [{"state": "NOT_APPLICABLE"}] * 2 + [None, None],
        )

    def test_every_published_wearable_states_its_container_fact(self):
        records = json.loads((ROOT / PROFILES).read_bytes())["records"]
        self.assertEqual(
            [
                r["production_definition"]["production_key"]
                for r in records
                if r["admission"]["materializable"]
                and r["semantics"].get("equipment", {}).get("state") == "KNOWN"
                and r["semantics"].get("container", {}).get("state")
                not in ("KNOWN", "NOT_APPLICABLE")
            ],
            [],
        )


if __name__ == "__main__":
    unittest.main()

import json
import unittest
from pathlib import Path

import capture_yalahar


class PalimuthConditionTests(unittest.TestCase):
    def test_palimuth_job_fix_is_exact_and_does_not_rewrite_other_conditions(self):
        source = 'if MsgContains(message, "job") and not player:getStorageValue(Storage.Quest.U8_4.InServiceOfYalahar.Questline) == 54 then'
        fixed = capture_yalahar.repair_palimuth_job_line(source)
        self.assertEqual(fixed, source.replace('not player:', 'player:').replace('== 54', '~= 54'))
        with self.assertRaises(ValueError):
            capture_yalahar.repair_palimuth_job_line(source.replace('54', '55'))

    def test_palimuth_takes_the_crest_and_grants_the_side_achievement(self):
        path = Path(capture_yalahar.__file__).with_name("npc") / "in_service_of_yalahar.json"
        rules = {rule["key"].rsplit("/", 1)[-1]: rule for rule in json.loads(path.read_text())["rules"]
                 if rule["npc"] == "oteryn:npc.palimuth"}
        for part, name in [("1", "Yalahari of Wisdom"), ("4", "Yalahari of Power")]:
            effects = rules["conversation-323-38-1-" + part]["effects"]
            self.assertEqual([e for e in effects if e["kind"] == "take_item"],
                             [{"kind": "take_item", "item": "oteryn:item.tibia.i9041", "count": 1}])
            self.assertEqual([e["name"] for e in effects if e["kind"] == "achievement"], [name])


if __name__ == "__main__":
    unittest.main()

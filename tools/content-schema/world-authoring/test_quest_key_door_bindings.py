"""Key-door captures must reproduce from the same triples used by the world."""

import json
import unittest

import quest_key_door_bindings as doors


class QuestKeyDoorBindingsTests(unittest.TestCase):
    def setUp(self):
        self.registry = json.loads(
            (doors.ROOT / "content/movement/doors.json").read_bytes()
        )

    def test_locked_forms_and_capture_match_the_pinned_routes(self):
        locked = doors.locked_appearances(self.registry)
        self.assertEqual(len(locked), 73)
        self.assertEqual(sorted(locked), [row[0] for row in self.registry["key_doors"]])
        self.assertEqual(doors.document(), json.loads(doors.OUTPUT.read_bytes()))

    def test_rejects_invalid_triples_and_ambiguous_locked_forms(self):
        first, second = self.registry["key_doors"][:2]
        for rows in (
            [],
            [first[:2]],
            [[True, *first[1:]]],
            [first, first],
            [second, first],
        ):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                doors.locked_appearances({"key_doors": rows})


if __name__ == "__main__":
    unittest.main()

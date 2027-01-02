"""Tests with small hand-written fixtures: python3 -m unittest discover -s tools/qualification/crystal_compare"""
import contextlib
import io
import json
import sys
import tempfile
import unittest
from fractions import Fraction
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402
import consistency  # noqa: E402
import items  # noqa: E402
import lua  # noqa: E402
import monsters  # noqa: E402
import npcs  # noqa: E402
import run  # noqa: E402
import spells  # noqa: E402
import world  # noqa: E402


class Tree(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def put(self, name, value):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value if isinstance(value, str) else json.dumps(value), encoding="utf-8")
        return path


class LuaTests(unittest.TestCase):
    def test_literals_tables_and_calls_keep_their_lines(self):
        assignments, calls = lua.Script('local a = { x = 2 * 3, "one", [7] = true }\n-- skip()\nrun(a.x, f(1))\n').scan()
        name, table, line = assignments[0]
        self.assertEqual((name.removeprefix("local "), table.named, table.array, line), ("a", {"x": 6, 7: True}, ["one"], 1))
        self.assertEqual([(call.name, call.line) for call in calls][0], ("run", 3))

    def test_a_computed_value_is_never_a_guess(self):
        value = lua.Script("price = math.random(5)").scan()[0][0][1]
        self.assertIsInstance(value, lua.Sym)
        self.assertIsNone(lua.literal(value))


class ClassTests(unittest.TestCase):
    def setUp(self):
        evidence = common.Evidence()
        evidence.add("rat", "health", 25, "decision 1")
        self.report = common.Report(evidence)

    def grade(self, ours, crystal, field="health"):
        self.report.compare("monster", "rat", field, ours, crystal, "a", "b")
        return self.report.rows[-1].grade

    def test_deliberate_needs_a_record_of_exactly_our_value(self):
        self.assertEqual(self.grade(25, 20), "deliberate")
        self.assertEqual(self.report.rows[-1].reason, "decision 1")
        self.assertEqual(self.grade(24, 20), "unclear")
        self.assertEqual(self.grade(25, 20, "speed"), "unclear")

    def test_a_missing_value_is_a_gap_and_an_extra_one_unclear(self):
        self.assertEqual(self.grade(None, 20), "gap")
        self.assertEqual(self.grade([], ["fire"]), "gap")
        self.assertEqual(self.grade(20, None), "unclear")

    def test_an_equal_value_gives_no_row(self):
        self.assertTrue(self.report.compare("monster", "rat", "health", 20, 20, "a", "b"))
        self.assertEqual(self.report.rows, [])


class CommonTests(Tree):
    def test_rows_stay_on_one_line_each(self):
        path = self.root / "out.tsv"
        common.write(path, [common.Row("k", "a\tb", "f", None, Fraction(1, 2), "x", "y", "gap", "one\ntwo")])
        self.assertEqual(path.read_text().splitlines(), ["\t".join(common.COLUMNS), "k\ta b\tf\t-\t0.5\tx\ty\tgap\tone two"])

    def test_item_references(self):
        self.assertEqual(common.item_id({"key": "oteryn:item.tibia.i3031"}), 3031)
        self.assertEqual(common.item_id("oteryn:world-object.tibia.i12"), 12)
        self.assertIsNone(common.item_id("oteryn:creature.rat"))

    def test_an_item_range_keeps_its_line(self):
        found = common.Items(self.put("items.xml", '<items>\n<item fromid="1" toid="3" name="Stone"/>\n</items>'))
        self.assertEqual((found.name(2), found.by_id[3][1], found.ids("stone")), ("Stone", 2, [1, 2, 3]))


class AreaTests(unittest.TestCase):
    def attack(self, source):
        return monsters.crystal_attack(lua.Script("monster.attacks = " + source).scan()[0][0][1])

    def test_a_monster_attack_gets_the_engine_defaults(self):
        found = self.attack('{ name = "combat", type = COMBAT_FIREDAMAGE, chance = 250, effect = CONST_ME_FIREAREA }')
        self.assertEqual((found["interval"], found["chance"], found["element"]), (2000, 100, "fire"))
        slow = self.attack('{ name = "speed", speedChange = -400 }')
        self.assertEqual((slow["operation"], slow["speed"], slow["duration"]), ("paralyze", Fraction(3, 5), 10000))

    def test_shop_offers_are_found_in_category_tables(self):
        table = lua.Script('shop = { tools = { { itemName = "rope", clientId = 1, buy = 50 } }, { clientId = 2 } }').scan()[0][0][1]
        self.assertEqual([entry.get("clientId") for entry in npcs.shop_entries(table, set())], [1])

    def test_talk_is_compared_by_its_wording(self):
        self.assertEqual(npcs.words("Hello,  {Trade}!"), npcs.words("hello trade"))
        self.assertNotEqual(npcs.words("hello |PLAYERNAME|"), npcs.words("hello"))

    def test_a_formula_tree_is_evaluated(self):
        tree = {"op": "floor", "args": [{"op": "div", "args": [{"var": "level"}, {"const": 3}]}]}
        self.assertEqual(spells.evaluate(tree, {"level": 100}), 33)

    def test_appearance_flags(self):
        flags = bytes([5 << 3, 1, 6 << 3, 1, 18 << 3 & 127 | 128, 18 << 3 >> 7, 1])
        entry = bytes([1 << 3, 100, 3 << 3 | 2, len(flags)]) + flags
        found = items.appearance_flags(bytes([1 << 3 | 2, len(entry)]) + entry)
        self.assertEqual({name for name, value in found[100].items() if value is True}, {"stackable", "pickupable", "movable", "container"})


class WorldTests(unittest.TestCase):
    def test_a_sector_gives_wanted_tiles_and_marked_items(self):
        # Two tiles: cell 0 with item 10, and cell 3 with item 20 that carries action 5 and count 9.
        body = bytes([2, 0, 1 << 3, 0 << 1, 2, 1 << 3, 1 << 1 | 1, 2 | 4, 9, 5])
        used = set()
        tiles, marks = world.sector(body, [10, 20], {3}, used)
        self.assertEqual((tiles, marks, used), ({3: [20]}, [("action", 5, 3, 20)], {0, 1}))


class ConsistencyTests(Tree):
    place = {"x": 32000, "y": 32001, "floor": -7}

    def board(self, tiles=None, marks=None):
        return type("Board", (), {"tiles": tiles or {}, "marks": marks or {}})()

    def test_a_selector_matches_the_map_a_mark_or_a_made_object(self):
        nothing = {"action": set(), "unique": set(), "place": set()}
        here, at = (32000, 32001, 7), {"position": self.place, "appearance": 50}
        check = consistency.unresolved
        self.assertIsNone(check(at, self.board({here: [1, 50]}), nothing, {}))
        self.assertIsNone(check(at, self.board({here: [1]}), nothing, {here: {50}}))
        self.assertEqual(check(at, self.board({here: [1]}), nothing, {})[0], "position")
        self.assertIsNone(check({"action": 9}, self.board(marks={("action", 9): [1]}), nothing, {}))
        self.assertEqual(check({"action": 9}, self.board(marks={("unique", 9): [1]}), nothing, {}), ("action", 9, None))

    def content(self):
        self.put(consistency.KILL_GOALS, {})
        return consistency.Content(self.root)

    def test_a_required_value_needs_a_writer(self):
        track = "oteryn:quest-progress/demo/"
        self.put("content/quests/demo.json", [
            {"track": track + "open", "minimum": 2, "maximum": 2, "set": 3},
            {"track": track + "fine", "minimum": 1, "maximum": 1, "set": 2},
            {"track": track + "fine", "minimum": 0, "maximum": 0, "set": 1},
        ])
        report = common.Report()
        consistency.progress(report, self.content())
        self.assertEqual([(row.key, row.crystal) for row in report.rows], [(track + "open", "2")])

    def test_held_records_are_not_live(self):
        for name in ("live.json", "world-callbacks-held/a.json", "definitions/b.json"):
            self.put("content/quests/" + name, {})
        self.assertEqual([name for name, _ in self.content().live("content/quests")], ["content/quests/live.json"])

    def test_script_ids(self):
        self.put("data/scripts/a.lua", "local ids = { [70] = 1, [71] = 2 }\nlocal one = Action()\nfor id, value in pairs(ids) do\n\tone:aid(id)\nend\none:register()\n")
        self.put("data-global/scripts/b.lua", "local step = MoveEvent()\nstep:position({ x = 1, y = 2, z = 3 })\nother:uid(5)\n")
        self.put("data-global/scripts/#off.lua", "local gone = Action()\ngone:aid(1)\n")
        found = [(short, line, method, value) for short, _, line, method, value in consistency.registrations(self.root)]
        self.assertEqual(found, [("a.lua", 4, "aid", 70), ("a.lua", 4, "aid", 71), ("b.lua", 2, "position", "1, 2, 3")])

    def test_a_script_without_a_handler_is_a_gap(self):
        ours, crystal = self.root / "ours", self.root / "crystal"
        for name in ("known", "lost"):
            self.put(f"crystal/data-global/scripts/quests/{name}.lua", "local use = Action()\nuse:aid(7)\n")
        self.put("ours/content/quests/live.json", {"sources": ["crystal:data-global/scripts/quests/known.lua:1"]})
        self.put("ours/" + consistency.KILL_GOALS, {})
        report = common.Report()
        consistency.scripts(report, ours, crystal, consistency.Content(ours), {}, set())
        self.assertEqual([(row.key, row.field, row.crystal, row.grade) for row in report.rows], [("quests/lost.lua", "aid", 7, "gap")])


class RunTests(Tree):
    def test_fields_are_grouped_for_the_summary(self):
        row = lambda kind, field: common.Row(kind, "k", field, 1, 2, "a", "b", "gap", "")
        self.assertEqual(run.group(row("loot", "loot gold coin (3031) chance")), "chance")
        self.assertEqual(run.group(row("loot", "loot gold coin (3031)")), "entry")
        self.assertEqual(run.group(row("talk", "keyword job")), "keyword")
        self.assertEqual(run.group(row("monster", "speed")), "speed")

    def test_the_result_never_goes_into_a_tree(self):
        self.put("crystal/data/items/items.xml", "<items/>")
        (self.root / "ours").mkdir()
        for out in ("ours/out", "crystal/out"):
            with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
                run.main(["--root", str(self.root / "ours"), "--crystal", str(self.root / "crystal"), "--out", str(self.root / out)])
            self.assertFalse((self.root / out).exists())


if __name__ == "__main__":
    unittest.main()

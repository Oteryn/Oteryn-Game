"""Static anchor pass checks. Run with python -B test_otui_anchors.py."""
import unittest
from textwrap import dedent

from import_otui import parse, resolve
from otui_anchors import resolve_anchors


def layout(source):
    nodes, warnings = parse(dedent(source))
    assert not warnings
    catalog = {"fixture.otui": {"nodes": nodes}}
    resolve(catalog)
    result, summary = resolve_anchors(catalog)
    return {row["path"][-1]: row for row in result["fixture.otui"]}, summary


class Anchors(unittest.TestCase):
    def test_expanded_equipment_requires_consistent_complete_grid(self):
        from import_otui import equipment_layout
        slots = [("amulet", 8, 19), ("sword", 8, 55), ("ring", 8, 91),
                 ("helmet", 44, 5), ("armor", 44, 41), ("legs", 44, 77),
                 ("boots", 44, 113), ("backpack", 80, 19), ("shield", 80, 55),
                 ("tools", 80, 91)]
        rows = [dict(path=["maininventorypanel", "onPanel", key], rect=[x, y, 34, 34])
                for key, x, y in slots]
        def grid(items):
            return equipment_layout({"game_inventory/inventory.otui": items})
        self.assertEqual(grid(rows), {"equipment.row": {"column_gap": 2, "width": 106},
                                      "equipment.column": {"row_gap": 2}})
        self.assertFalse(grid(rows[:-1]))
        self.assertFalse(grid(rows + rows[:1]))
        rows[-1]["rect"][1] += 1
        self.assertFalse(grid(rows))

    def test_inventory_uses_host_width_without_mutating_sources(self):
        host = "game_interface/gameinterface.otui"
        inv = "game_inventory/inventory.otui"
        child = ("PhantomMiniWindow\n  id: maininventorypanel\n  height: 162\n"
                 "  Button\n    id: standPosture\n    size: 20 20\n"
                 "    anchors.right: parent.right\n    margin-right: 7\n")
        panel = "GameSidePanel < UIMiniWindowContainer\n  width: 176\n"
        catalog = {inv: {"nodes": parse(child)[0]}}
        def left():
            return resolve_anchors(catalog)[0][inv][1]["rect"][0]
        self.assertIsNone(left())
        catalog[host] = {"nodes": parse(panel)[0]}
        self.assertEqual(left(), 149)
        catalog[host] = {"nodes": parse(panel.replace("176", "200"))[0]}
        self.assertEqual(left(), 173)
        catalog[host] = {"nodes": parse(panel * 2)[0]}
        self.assertIsNone(left())
        catalog[host] = {"nodes": parse(panel)[0]}
        catalog[inv] = {"nodes": parse(child.replace("height:", "width: 150\n  height:"))[0]}
        self.assertEqual(left(), 123)

    def test_compass_requires_a_complete_set_of_native_directions(self):
        from import_otui import compass_layout
        file = "game_minimap/minimap.otui"
        source = ("Panel\n  id: mainmappanel\n  Panel\n    id: rosePanel\n"
                  "    Panel\n      id: ambients\n      Button\n        @onClick: resetMap()\n")
        for direction in ("north","north-east","east","south-east","south","south-west","west","north-west"):
            source += f"    Button\n      @onClick: |\n        onClickRoseButton('{direction}')\n"
        def run(raw, x=1):
            nodes,warnings = parse(raw)
            rows = [{"index": n["index"],"rect":[x,2,8,7]} for n in nodes]
            return compass_layout(raw,{file:dict(nodes=nodes,warnings=warnings)},{file:rows})
        self.assertEqual(len(run(source)),9)
        self.assertEqual(run(source)["Rose centre"],dict(left=2,top=4,width=8,height=7))
        self.assertEqual(run(source.replace("'north'", "'east'")), {})
        self.assertEqual(run(source.replace("'east')","'east')\n        anotherCall()")), {})
        self.assertEqual(run(source,40), {})

    def test_fill_center_and_margins(self):
        rows, totals = layout("""
        Root
          size: 120 100
          padding: 3 4 5 6
          Panel
            id: fill
            anchors.fill: parent
            margin: 1 2
            margin-left: -2
            Panel
              id: child
              anchors.centerIn: parent
              size: 20 20
              margin: 2 3 4
              margin-left: 6
        """)
        self.assertEqual(rows["fill"]["rect"], [4, 4, 110, 90])
        self.assertEqual(rows["child"]["rect"], [48, 33, 20, 20])
        self.assertEqual(totals["complete"], 3)

    def test_neighbors_and_named_anchors(self):
        rows, _ = layout("""
        Root
          size: 300 180
          Widget
            id: first
            anchors.top: parent.top
            anchors.left: parent.left
            size: 20 30
            $hover:
              width: 18
          Widget
            id: mid
            anchors.top: prev.bottom
            anchors.left: first.right
            anchors.right: next.left
            anchors.bottom: next.top
            margin: 1
          Widget
            id: last
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            size: 50 40
        """)
        self.assertEqual(rows["mid"]["rect"], [20, 30, 230, 110])
        self.assertEqual(rows["last"]["rect"], [250, 140, 50, 40])

    def test_unmeasured_text_does_not_break_known_edges(self):
        rows, _ = layout("""
        Root
          size: 100 80
          Label
            id: text
            anchors.right: parent.right
            anchors.top: parent.top
          Widget
            id: second
            anchors.left: prev.right
            anchors.top: prev.bottom
            size: 5 5
        """)
        self.assertEqual(rows["text"]["rect"], [None, 0, None, None])
        self.assertEqual(rows["second"]["rect"], [99, None, 5, 5])

    def test_cycle_and_missing_sibling_only_affect_their_axes(self):
        rows, totals = layout("""
        Root
          size: 100 80
          Widget
            id: one
            anchors.left: next.right
            anchors.bottom: parent.bottom
            size: 20 30
          Widget
            id: two
            anchors.left: prev.right
            anchors.bottom: missing.top
            size: 12 16
        """)
        self.assertEqual(rows["one"]["rect"], [None, 50, 20, 30])
        self.assertIn("missing-target:missing", rows["two"]["issues"])
        self.assertGreater(totals["cycles"], 0)

    def test_dynamic_size_and_cross_axis_hook(self):
        rows, _ = layout("""
        Root
          size: 100 80
          Widget
            id: item
            anchors.left: parent.top
            anchors.verticalCenter: parent.verticalCenter
            width: $dynamicWidth
            height: 10
        """)
        self.assertEqual(rows["item"]["rect"], [None, 35, None, 10])
        self.assertIn("invalid-hook:left", rows["item"]["issues"])


if __name__ == "__main__":
    unittest.main()

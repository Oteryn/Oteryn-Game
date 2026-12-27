"""Regression cases for audit_otui.py. Run with python -B test_audit_otui.py."""
import unittest

from audit_otui import audit


class Coverage(unittest.TestCase):
    def test_inheritance_duplicates_and_event_blocks(self):
        def entry(line, kind, **props):
            return dict(line=line, path=[kind], kind=kind, lines=props)

        catalog = {
            "data/styles/base.otui": dict(nodes=[entry(1, "Base", width=2)], warnings=[]),
            "game_widgets/list.otui": dict(nodes=[
                entry(3, "Panel", height=4, **{"@onClick": 5}),
                entry(6, "@onChange"),
            ], warnings=[]),
        }
        report = dict(bindings=[dict(file="game_widgets/list.otui", source_line=4,
                                     origins=[("game_widgets/list.otui", 4),
                                              ("data/styles/base.otui", 2)])] * 2,
                      native_clicks=[("game_widgets/list.otui", 5, "ok", "Open")],
                      summary=dict(clicks=1, events_to_review=1, nodes=3, files=2, unresolved=0))
        result = audit(catalog, report)
        counts = result["total"]["counts"]
        self.assertEqual(counts["geometry_fields"], 2)
        self.assertEqual(counts["nodes_with_bindings"], 2)
        self.assertEqual(counts["events"], 2)
        self.assertEqual(result["modules"]["game_widgets"]["unbound_event_types"],
                         {"@onChange": 1})
        self.assertEqual(result["files"]["game_widgets/list.otui"]["unbound_node_lines"], [6])
        report["summary"]["clicks"] = 0
        with self.assertRaises(ValueError):
            audit(catalog, report)


if __name__ == "__main__":
    unittest.main()

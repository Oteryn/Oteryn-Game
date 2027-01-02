import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock
from live_preset import compile_preset, run, sync_typography, sync_grid

BAR = (b"id: options\r\nlayout:\r\n  type: grid\r\n  cell-size: 20 20\r\n"
       b"  cell-spacing: 2\r\nPanel\r\n  cell-size: 20 20\r\n")


class LivePreset(unittest.TestCase):
    def test_scale_change_fits_vip_and_restores_without_editing_preset(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            preset = root / "hud-preset.json"
            original = Path(__file__).with_name(preset.name).read_bytes()
            preset.write_bytes(original)
            bar = root / "ui.otui"
            bar.write_bytes(BAR)
            sheet = root / "widget-styles.json"
            sheet.write_text("{}")
            scale = root / "hud.scale"
            scale.write_text("122")
            heights = []

            def advance(_):
                styles = json.loads(sheet.read_bytes())
                heights.append(styles["imbuement_tracker.window"]["height"])
                self.assertEqual(styles["VIP"]["height"], 172)
                if len(heights) == 3:
                    raise KeyboardInterrupt
                scale.write_text("130" if len(heights) == 1 else "122")

            with mock.patch("live_preset.time.sleep", side_effect=advance):
                with self.assertRaises(KeyboardInterrupt):
                    run(preset, bar, True, preview_height=1205)
            self.assertEqual(heights, [204, 163, 204])
            self.assertEqual(preset.read_bytes(), original)

    def test_watcher_reloads_filter_file_and_restores_original_geometry(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "modules/game_battle/battle.otui"
            source.parent.mkdir(parents=True)
            original = ("MiniWindow\n  id: battleWindow\n  Panel\n    id: filterPanel\n"
                        "    margin-top: 20\n    layout:\n      type: grid\n"
                        "      num-columns: 6\n      cell-spacing: 2\n      cell-size: 20 20\n")
            source.write_text(original)
            sheet, bar, preset = (root / f for f in ("widget-styles.json", "ui.otui", "preset.json"))
            sheet.write_text("{}")
            bar.write_bytes(BAR)
            preset.write_text('{"rules":[{"names":["Skills"],"style":{"height":348}}]}')
            widths = []

            def advance(_):
                styles = json.loads(sheet.read_bytes())
                widths.append(styles["battle.filters.row"]["width"])
                self.assertEqual(styles["Skills"]["height"], 348)
                if len(widths) == 1:
                    source.write_text(original.replace("20 20", "18 18") + "\n")
                elif len(widths) == 2:
                    source.write_text(original)
                else:
                    raise KeyboardInterrupt

            with mock.patch("live_preset.time.sleep", side_effect=advance):
                with self.assertRaises(KeyboardInterrupt):
                    run(preset, bar, True, root)
            self.assertEqual(widths, [130, 118, 130])
            self.assertEqual(bar.read_bytes(), BAR)

    def test_imported_filter_geometry(self):
        from battle_grid import imported_grid
        from import_otui import parse
        raw = (Path(__file__).resolve().parents[1] /
               "src/bevy_shell/game_ui/sidebar.otui").read_text(encoding="utf8")
        base, _ = parse(raw)
        start = raw.index("id: filterPanel")
        updated = raw[start:].replace("margin-top: 20", "margin-top: 27", 1)
        updated = updated.replace("cell-size: 20 20", "cell-size: 18 18", 1)
        nodes, _ = parse(raw[:start] + updated)
        sheet = imported_grid(nodes, base)
        self.assertEqual(sheet["battle.filters"]["padding"], [7, 0, 0, 0])
        self.assertEqual(sheet["battle.filters.row"]["width"], 118)
        self.assertEqual(sheet["battle.filters.button"]["height"], 18)
        self.assertFalse(imported_grid(nodes + nodes, base))
        for bad in ("18 19", "0 0", "18", "x y"):
            invalid, _ = parse(raw[:start] + updated.replace("18 18", bad, 1))
            self.assertFalse(imported_grid(invalid, base))

    def test_battle_grid(self):
        raw, bar = compile_preset({"battle_grid": [20, 2, 7]}, b'{}', BAR)
        self.assertEqual(bar, BAR)
        sheet = json.loads(raw)
        self.assertEqual(sheet["battle.filters"], {"row_gap": 2, "padding": [7, 0, 0, 0]})
        self.assertEqual(sheet["battle.filters.row"], {"width": 130, "column_gap": 2})
        self.assertEqual(sheet["battle.filters.button"], {"width": 20, "height": 20})
        for bad in ([22, 6, 0], [20, 2, -1], [20, True, 0], [20, 2], None):
            with self.assertRaises(ValueError):
                compile_preset({"battle_grid": bad}, b'{}', BAR)

    def test_dock_import_ignores_nested_or_ambiguous_names(self):
        from import_otui import native_layout
        rows = {"game_skills/skills.otui": [
            {"path":["skillWindow"],"rect":[0,0,192,348]},
            {"path":["skillWindow","child"],"rect":[0,0,100,26]}]}
        self.assertEqual(native_layout(rows)[1]["Skills"], {"height":348})
        rows["game_skills/skills.otui"].append(rows["game_skills/skills.otui"][0])
        self.assertNotIn("Skills", native_layout(rows)[1])

    def test_import_below_preset_and_manual_and_remove_without_stale_rules(self):
        from unittest.mock import patch
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            sheet, bar, preset = (root/n for n in ("widget-styles.json","ui.otui","preset.json"))
            sheet.write_bytes(b'{"VIP":{"height":100}}')
            bar.write_bytes(BAR)
            preset.write_text('{"rules":[{"names":["Skills"],"style":{"height":348}}]}')
            def fake(command, check):
                (Path(command[-1])/"widget-styles.json").write_text(
                    '{"VIP":{"height":150},"Skills":{"height":150},"Containers":{"height":150}}')
            with patch("live_preset.subprocess.run", side_effect=fake):
                run(preset,bar,False,root)
                self.assertEqual(json.loads(sheet.read_bytes()), {
                    "Skills":{"height":348},"Containers":{"height":150},"VIP":{"height":100}})
                preset.write_text("{}")
                run(preset,bar,False,root)
                self.assertEqual(json.loads(sheet.read_bytes())["Skills"]["height"],150)
                run(preset,bar,False)
                self.assertEqual(json.loads(sheet.read_bytes()),{"VIP":{"height":100}})

    def test_multiple_widgets_and_grid(self):
        before = b'{"Skills":{"width":176}}'
        rules = [{"names": ["Skills", "VIP"], "style": {"padding": [0,2,0,2]}}]
        sheet, bar = compile_preset({"grid":[18,3], "rules":rules}, before, BAR)
        self.assertEqual(json.loads(sheet)["Skills"]["width"], 176)
        self.assertEqual(json.loads(sheet)["VIP"]["padding"], [0,2,0,2])
        self.assertIn(b"18 18\r\n  cell-spacing: 3\r\n", bar)
        self.assertTrue(bar.endswith(b"Panel\r\n  cell-size: 20 20\r\n"))

    def test_invalid_style_never_writes_grid(self):
        with tempfile.TemporaryDirectory() as d:
            sheet, bar, preset = (Path(d)/n for n in ("widget-styles.json","ui.otui","preset.json"))
            sheet.write_bytes(b"{}")
            bar.write_bytes(BAR)
            for style in ({"width":0},{"width":True},{"unknown":1},{"background":[0,0,0,256]}):
                preset.write_text(json.dumps({"grid":[19,2],"rules":[{"names":["Skills"],"style":style}]}))
                with self.assertRaises(ValueError):
                    run(preset,bar,False)
                self.assertEqual(bar.read_bytes(),BAR)
                self.assertEqual(sheet.read_bytes(),b"{}")

    def test_typography_is_independent_of_grid(self):
        changed = b"// Oteryn typography: 0 1 0\n" + BAR
        self.assertEqual(sync_typography(BAR, changed), changed)
        baseline = BAR.replace(b"20 20", b"19 19")
        self.assertEqual(sync_typography(BAR, changed, baseline), changed.replace(b"20 20", b"19 19"))
        with self.assertRaises(RuntimeError):
            sync_typography(BAR, changed.replace(b"20 20", b"19 19"))

    def test_f10_grid_preserves_rules_and_rejects_other_edits(self):
        changed = b"// Oteryn typography: 0 1 0\n" + BAR.replace(b"20 20", b"19 19", 1)
        preset = {"grid": [20, 2], "rules": [{"names":["VIP"],"style":{"height":175}}]}
        result = sync_grid(BAR, changed, preset)
        self.assertEqual(result["grid"], [19, 2])
        self.assertEqual(result["rules"], preset["rules"])
        with self.assertRaises(RuntimeError):
            sync_grid(BAR, changed + b"OtherPanel", preset)
        with self.assertRaises(ValueError):
            sync_grid(BAR, changed.replace(b"19 19", b"40 40"), preset)

    def test_restart_removes_overrides_but_respects_offline_edits(self):
        with tempfile.TemporaryDirectory() as d:
            sheet, bar, preset = (Path(d)/n for n in ("widget-styles.json","ui.otui","preset.json"))
            sheet.write_bytes(b'{"Skills":{"width":176}}')
            bar.write_bytes(BAR)
            preset.write_text('{"grid":[19,2],"rules":[{"names":["Skills"],"style":{"height":151}}]}')
            run(preset,bar,False)
            self.assertEqual(json.loads(sheet.read_bytes())["Skills"]["height"],151)
            preset.write_text("{}")
            run(preset,bar,False)
            self.assertEqual(json.loads(sheet.read_bytes()),{"Skills":{"width":176}})
            self.assertEqual(bar.read_bytes(),BAR)
            sheet.write_bytes(b'{"VIP":{"height":145}}')
            run(preset,bar,False)
            self.assertEqual(json.loads(sheet.read_bytes()),{"VIP":{"height":145}})

    def test_removing_the_grid_after_an_f10_edit_restores_the_original(self):
        with tempfile.TemporaryDirectory() as d:
            sheet, bar, preset = (Path(d)/n for n in ("widget-styles.json","ui.otui","preset.json"))
            sheet.write_bytes(b"{}")
            bar.write_bytes(BAR)
            preset.write_text('{"grid":[19,2]}')
            typography = b"// Oteryn typography: 0 1 0\n"
            seen = []

            def pause(_):
                seen.append(bar.read_bytes())
                if len(seen) == 1:
                    bar.write_bytes(typography + BAR.replace(b"20 20", b"18 18", 1))
                elif len(seen) == 2:
                    self.assertEqual(json.loads(preset.read_bytes())["grid"], [18, 2])
                    preset.write_text("{}")
                else:
                    raise KeyboardInterrupt

            with mock.patch("live_preset.time.sleep", pause), self.assertRaises(KeyboardInterrupt):
                run(preset, bar, True)
            self.assertEqual(seen, [BAR.replace(b"20 20", b"19 19", 1),
                                    typography + BAR.replace(b"20 20", b"18 18", 1),
                                    typography + BAR])

    def test_bad_grid(self):
        for pair in ([20,4],[12,3],[22,0],[20,False]):
            with self.assertRaises(ValueError):
                compile_preset({"grid":pair}, b"{}", BAR)


if __name__ == "__main__":
    unittest.main()

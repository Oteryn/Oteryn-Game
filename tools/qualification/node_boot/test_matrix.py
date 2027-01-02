#!/usr/bin/env python3
"""Coverage, knob and summary tests for the node boot shard planner."""
from pathlib import Path
import json
import re
import tempfile
import unittest

from node_boot_test_support import read_runner

import matrix

ROOT = matrix.ROOT
WORKFLOW = ROOT / ".github/workflows/node-boot-qualification.yml"


def harness_text():
    return read_runner(ROOT / matrix.NODE_BOOT_RUN)


def rust_text():
    return "\n".join(p.read_text() for p in sorted((ROOT / matrix.CLIENT_PHASES).glob("*.rs")))


def selected_rows(shard, indices):
    start, length = map(int, shard["env"]["OTERYN_E2E_ROW_BATCH"].split(":"))
    return [i for i in indices if start <= i < start + length]


class CoverageTests(unittest.TestCase):
    def setUp(self):
        self.groups = matrix.journey_groups()
        self.indices = matrix.row_indices()

    def assert_groups_once(self, shards):
        planned = [name for s in shards if s["env"].get("NODE_BOOT_E2E_ONLY", "rows") != "rows"
                   for name in s["env"]["NODE_BOOT_E2E_ONLY"].split(",")]
        self.assertEqual(sorted(planned), sorted(g for g in self.groups if g not in {"rows", "c19a", "corerows", "p16"} and not matrix.opt_in(g)))

    def test_full_set_runs_every_group_row_and_mode_once(self):
        shards = matrix.plan("full")
        self.assert_groups_once(shards)
        rows = [s for s in shards if s["env"].get("NODE_BOOT_E2E_ONLY") == "rows"]
        covered = [i for s in rows for i in selected_rows(s, self.indices)]
        self.assertEqual(sorted(covered), self.indices, "every row index in exactly one batch")
        self.assertTrue(all(selected_rows(s, self.indices) for s in rows), "no empty row batch")
        self.assertEqual(rows[-1]["env"]["OTERYN_E2E_ROW_BATCH"].split(":")[1], str(matrix.OPEN_END),
                         "the last batch is open-ended so new rows still run")
        names = [s["name"] for s in shards]
        for mode in ("basic", "spells", "game-platform"):
            self.assertEqual(names.count(mode), 1)

    def test_basic_pass_runs_on_exactly_one_shard(self):
        for set_name in ("pr", "full"):
            shards = matrix.plan(set_name)
            basic = [s for s in shards if s["env"].get("NODE_BOOT_WORLD") == "0"]
            self.assertEqual([s["name"] for s in basic], ["basic"])
            for s in shards:
                if s["entry"] == "node_boot" and s["world"]:
                    self.assertEqual(s["env"].get("NODE_BOOT_SKIP_BASIC"), "1", s["name"])

    def test_pr_set_matches_the_single_machine_row_batch(self):
        shards = matrix.plan("pr")
        self.assert_groups_once(shards)
        source = (ROOT / matrix.CLIENT_PHASES / "e2e_row_batch.rs").read_text()
        start, length = map(int, re.search(r"E2E_ROW_BATCH_DEFAULT: \(usize, usize\) = \((\d+), (\d+)\);", source).groups())
        rows = [s for s in shards if s["env"].get("NODE_BOOT_E2E_ONLY") == "rows"]
        covered = [i for s in rows for i in selected_rows(s, self.indices)]
        self.assertEqual(sorted(covered), [i for i in self.indices if start <= i < start + length])
        self.assertEqual(len(shards), 7)

    def test_repeat_runs_every_shard_again_on_its_own_machine(self):
        once = matrix.plan("pr")
        three = matrix.plan("pr", repeat="3")
        self.assertEqual(three[:len(once)], once)
        self.assertEqual([s["name"] for s in three[len(once):]],
                         [f"{s['name']}-r{copy}" for copy in (2, 3) for s in once])
        self.assertTrue(all(a["env"] == b["env"] for a, b in zip(three[len(once):], once * 2)))
        for bad in ("0", "6", "x", ""):
            with self.assertRaises(matrix.PlanError):
                matrix.plan("reference", repeat=bad)

    def test_every_offered_repeat_plans_within_the_shard_limit(self):
        custom = {
            "groups": ";".join(g for g in self.groups if g != "rows"),
            "rows": "all",
            "basic": True,
        }
        for set_name in matrix.SETS:
            for repeat in "12345":
                variants = ({}, {"spells": True}, {"game_platform": True},
                            {"spells": True, "game_platform": True})
                for optional in variants:
                    kwargs = {**custom, **optional} if set_name == "custom" else optional
                    shards = matrix.plan(set_name, repeat=repeat, **kwargs)
                    self.assertLessEqual(len(shards), matrix.MAX_SHARDS)
                kwargs = custom if set_name == "custom" else {}
                shards = matrix.plan(set_name, repeat=repeat, **kwargs)
                self.assertLessEqual(len(shards), matrix.MAX_SHARDS)
                self.assertEqual(len(shards) % int(repeat), 0)
                for copy in range(1, int(repeat) + 1):
                    suffix = "" if copy == 1 else f"-r{copy}"
                    rows = [i for s in shards
                            if "OTERYN_E2E_ROW_BATCH" in s["env"]
                            and (copy == 1 and not re.search(r"-r[2-5]$", s["name"])
                                 or copy > 1 and s["name"].endswith(suffix))
                            for i in selected_rows(s, self.indices)]
                    expected = (self.indices if set_name in ("full", "custom") else
                                [i for i in self.indices if set_name == "pr" and i < 15])
                    self.assertEqual(sorted(rows), expected,
                                     f"{set_name} repeat={repeat} copy={copy}")

    def test_reference_is_one_unchanged_machine(self):
        expected = matrix.shard("reference", "node_boot",
                                matrix.pinned_sha(ROOT, matrix.NODE_BOOT_RUN, "PLATFORM_SHA"), True, {})
        expected["expected_rows"] = matrix.expected_rows(expected, matrix.row_scenarios())
        self.assertEqual(matrix.plan("reference"), [expected])

    def test_position_restore_rows_map_to_their_literal_scenario(self):
        row = ("            if e2e_row_selected({n}) {{\n"
               "                character_prep::indexed_with_position_restore(\n"
               "                    \"{sid}\",\n                    clients,\n                    {idx},\n"
               "                    async |fixture| {call},\n                )\n"
               "                .await;\n            }}\n")
        good = "full_row_w10::run_packet(clients, fixture).await"
        with tempfile.TemporaryDirectory() as tmp:
            world = Path(tmp) / matrix.CLIENT_PHASES / "world.rs"
            world.parent.mkdir(parents=True)
            passed = ("            if e2e_row_selected(3) {{\n"
                      "                full_row_w11::run_packet(\"{sid}\", clients).await;\n            }}\n")
            (world.parent / "full_row_w11.rs").write_text(
                'format!("e2e_all scenario=W11.full status={status}")')
            world.write_text(row.format(n=1, sid="W23.full", idx=1, call=good)
                             + row.format(n=2, sid="C16b.client", idx="W10_CHARACTER",
                                          call="client_row_c16b::run_packet(clients, world, fixture).await")
                             + passed.format(sid="W11.full"))
            self.assertEqual(matrix.row_scenarios(Path(tmp)),
                             {1: "W23.full", 2: "C16b.client", 3: "W11.full"})
            for bad in (row.format(n=1, sid="bad id", idx=1, call=good),
                        row.format(n=1, sid="W23.full", idx=1, call="full_row_w10::other(clients).await"),
                        passed.format(sid="W12.full")):
                world.write_text(bad)
                with self.subTest(bad=bad), self.assertRaises(matrix.PlanError):
                    matrix.row_scenarios(Path(tmp))
        live = matrix.row_scenarios()
        self.assertEqual(sorted(live), matrix.row_indices())
        self.assertIn("W23.full", live.values())

    def test_custom_can_select_blessings_without_other_journeys(self):
        shards = matrix.plan("custom", groups="p16")
        self.assertEqual([shard["env"]["NODE_BOOT_E2E_ONLY"] for shard in shards], ["p16"])

    def test_custom_can_select_core_rows_without_the_map_walk(self):
        shards = matrix.plan("custom", groups="corerows")
        self.assertEqual([shard["env"]["NODE_BOOT_E2E_ONLY"] for shard in shards], ["corerows"])

    def test_custom_can_select_starter_without_other_journeys(self):
        shards = matrix.plan("custom", groups="c19a")
        self.assertEqual([shard["env"]["NODE_BOOT_E2E_ONLY"] for shard in shards], ["c19a"])

    def test_custom_set_splits_groups_and_row_ranges(self):
        shards = matrix.plan("custom", groups="core;f7clock", rows="20:45", batch="10", spells=True)
        self.assertEqual([s["name"] for s in shards],
                         ["g-core", "g-f7clock", "rows-020-030", "rows-030-040", "rows-040-045", "spells"])
        self.assertEqual(matrix.plan("custom", rows="all", batch="50")[-1]["env"]["OTERYN_E2E_ROW_BATCH"],
                         f"300:{matrix.OPEN_END}")

    def test_unknown_or_malformed_group_entry_is_an_error(self):
        registry = 'const GROUPS: &[(&str, &[&str])] = &[\n    ("rows", &[]),\n    %s\n];\n'
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / matrix.VERDICT
            path.parent.mkdir(parents=True)
            path.write_text(registry % '("npc_sweep", &["rows"]), // comment', encoding="utf-8")
            self.assertEqual(matrix.journey_groups(root), ["rows", "npc_sweep"])
            for entry in ('("Core", &[]),', '("core-2", &[]),', '("core", &[])', '("core"),', "EXTRA,"):
                path.write_text(registry % entry, encoding="utf-8")
                with self.subTest(entry=entry), self.assertRaisesRegex(matrix.PlanError, "GROUPS entry"):
                    matrix.journey_groups(root)

    def test_opt_in_sweeps_are_registered_and_planned_only_when_named(self):
        self.assertIn("npc_sweep", self.groups)
        self.assertTrue(matrix.opt_in("npc_sweep"))
        shards = matrix.plan("custom", groups="npc_sweep")
        self.assertEqual([(s["name"], s["env"]["NODE_BOOT_E2E_ONLY"]) for s in shards],
                         [("g-npc-sweep", "npc_sweep")])

    def test_invalid_inputs_fail_the_plan(self):
        for kwargs in ({"groups": "corr"}, {"groups": "rows"}, {"groups": "core;core"},
                       {"rows": "45:20"}, {"rows": "5"}, {"batch": "0"}, {"batch": "x"}, {}):
            with self.subTest(kwargs=kwargs), self.assertRaises(matrix.PlanError):
                matrix.plan("custom", **kwargs)
        with self.assertRaises(matrix.PlanError):
            matrix.plan("pr", groups="core")
        with self.assertRaises(matrix.PlanError):
            matrix.plan("nightly")


class KnobTests(unittest.TestCase):
    def test_every_emitted_knob_is_read_by_the_harness(self):
        harness, rust = harness_text(), rust_text()
        readers = {
            "NODE_BOOT_WORLD": harness, "NODE_BOOT_SKIP_BASIC": harness, "NODE_BOOT_SPELLS": harness,
            "NODE_BOOT_E2E_ONLY": rust, "OTERYN_E2E_ROW_BATCH": rust,
        }
        emitted = {key for set_name in ("reference", "pr", "full") for s in matrix.plan(set_name) for key in s["env"]}
        self.assertLessEqual(emitted, set(readers))
        for key in emitted:
            with self.subTest(key=key):
                pattern = rf'std::env::var\("{key}"\)' if readers[key] is rust else rf"\$\{{{key}[:}}]"
                self.assertRegex(readers[key], pattern)

    def test_typos_and_unknown_knobs_are_rejected(self):
        good = matrix.plan("pr")[1]
        for env in ({"NODE_BOOT_E2E_ONLY": "corr"}, {"NODE_BOOT_E2E_ONLY": "core,core"},
                    {"OTERYN_E2E_ROW_BATCH": "5"}, {"OTERYN_E2E_ROW_BATCH": "5:0"},
                    {"NODE_BOOT_SKIP_BASIC": "0"}, {"NODE_BOOT_E2E_ONLYY": "core"},
                    {"NODE_BOOT_E2E_ONLY": "core\nGITHUB_PATH=/tmp"}):
            with self.subTest(env=env), self.assertRaises(matrix.PlanError):
                matrix.validate_shard({**good, "env": env})
        for name in ("Bad", "a\nb", "-x", "x" * 64):
            with self.subTest(name=name), self.assertRaises(matrix.PlanError):
                matrix.export_env({**good, "name": name})

    def test_pins_match_the_lanes_that_check_them(self):
        lifecycle = (ROOT / "tools/qualification/game_platform/lifecycle.sh").read_text()
        portal = [s for s in matrix.plan("full") if s["entry"] == "game_platform"][0]
        self.assertIn(f"readonly GAME_PLATFORM_SHA={portal['platform_ref']}\n", lifecycle)

    def test_export_env_writes_only_validated_lines(self):
        text = matrix.export_env(matrix.plan("pr")[4])
        self.assertEqual(text, "SHARD_NAME=rows-000-005\nSHARD_ENTRY=node_boot\nSHARD_WORLD=1\n"
                               "NODE_BOOT_E2E_ONLY=rows\nNODE_BOOT_SKIP_BASIC=1\nOTERYN_E2E_ROW_BATCH=0:5\n")


def passes(rows):
    return "".join(f"SEAM_EVIDENCE e2e_all scenario={row} status=PASS seconds=1\n" for row in sorted(rows))


class EvidenceTests(unittest.TestCase):
    LOG = (
        "SEAM_EVIDENCE e2e_all scenario=C19a.full status=PASS seconds=3.832\n"
        "SEAM_EVIDENCE e2e_all scenario=S03.full status=MISSING-SERVER seconds=0.167 evidence=source:x.rs:17\n"
        "SEAM_EVIDENCE e2e_all scenario=W20a.full status=FAIL seconds=50.692 field=x\n"
        "SEAM_EVIDENCE e2e_all scenario=$(bad) status=PASS seconds=1\n"
        "SEAM_EVIDENCE E2EF1_INCOMPLETE full_row_failures_reported_to_e2e_all\n"
        "NODE_BOOT_RESULT=NODE_BOOT_FAIL\n"
    )

    def write(self, directory, name, text):
        path = Path(directory) / name
        path.write_text(text)
        return path

    def test_extract_keeps_only_the_closed_vocabulary(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = matrix.extract(self.write(tmp, "log", self.LOG), name="g-core", entry="node_boot",
                                    exit_code=1, seconds=60)
        self.assertEqual([(s["id"], s["status"]) for s in result["scenarios"]],
                         [("C19a.full", "PASS"), ("S03.full", "MISSING-SERVER"), ("W20a.full", "FAIL")])
        self.assertEqual(result["result"], "NODE_BOOT_FAIL")
        self.assertTrue(result["incomplete"])
        self.assertFalse(matrix.shard_passed(result))
        self.assertTrue(matrix.shard_passed({**result, "exit_code": 0, "result": "NODE_BOOT_PASS"}))
        self.assertFalse(matrix.shard_passed({**result, "exit_code": 1, "result": "NODE_BOOT_PASS"}))

    def test_unprivileged_pass_does_not_qualify_a_shard(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = self.write(tmp, "log", "NODE_BOOT_RESULT=NODE_BOOT_PASS mode=unprivileged\n")
            result = matrix.extract(log, name="g-core", entry="node_boot", exit_code=0, seconds=60)
        self.assertFalse(matrix.shard_passed(result))

    def test_summary_fails_on_missing_evidence_empty_world_shard_and_missing_status(self):
        shards = matrix.plan("pr")
        prefix = "node-boot-1-1-"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for s in shards[:3]:
                (root / f"{prefix}{s['name']}").mkdir()
                log = self.write(tmp, "log", self.LOG if s["name"].startswith("g-core") else "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
                result = matrix.extract(log, name=s["name"], entry="node_boot", exit_code=0, seconds=600)
                (root / f"{prefix}{s['name']}" / "result.json").write_text(json.dumps(result))
            markdown, problems = matrix.summarize(shards, root, prefix)
        self.assertIn("| basic | NODE_BOOT_PASS | 0 | 10.0 | 0 | 0 | 0 | 0 | 0 |", markdown)
        core = next(s["name"] for s in shards if s["name"].startswith("g-core"))
        self.assertIn(f"- `{core}` W20a.full FAIL", markdown)
        self.assertIn(f"{core}: 1 MISSING scenario(s)", problems)
        self.assertIn("g-f4-f5-f6: World shard ran no scenario", problems)
        self.assertIn("rows-010-015: no result evidence", problems)
        self.assertNotIn("basic: World shard ran no scenario", problems)
        # The gates report MISSING rows without failing on them; the rest stays fatal.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for s in shards[:3]:
                (root / f"{prefix}{s['name']}").mkdir()
                log = self.write(tmp, "log", self.LOG if s["name"].startswith("g-core") else "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
                result = matrix.extract(log, name=s["name"], entry="node_boot", exit_code=0, seconds=600)
                (root / f"{prefix}{s['name']}" / "result.json").write_text(json.dumps(result))
            markdown, problems = matrix.summarize(shards, root, prefix, missing_fatal=False)
        self.assertNotIn("1 MISSING scenario(s)", problems)
        self.assertIn("g-f4-f5-f6: World shard ran no scenario", problems)
        self.assertIn("rows-010-015: no result evidence", problems)

    def test_summary_passes_complete_evidence_and_reports_overlap(self):
        shards = matrix.plan("custom", groups="core;f4")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for s in shards:
                (root / s["name"]).mkdir()
                extra = ["I01.full"] if s["name"] == "g-f4" else []
                log = self.write(tmp, "log", passes([*matrix.group_rows(s, []), *extra])
                                 + "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
                result = matrix.extract(log, name=s["name"], entry="node_boot", exit_code=0, seconds=60)
                (root / s["name"] / "result.json").write_text(json.dumps(result))
            markdown, problems = matrix.summarize(shards, root, "")
        self.assertEqual(problems, ["g-f4: I01.full is not declared in GROUP_ROWS"])
        self.assertIn("I01.full (g-core, g-f4)", markdown)
        self.assertIn("### Opt-in groups not run\n\n- creature_sweep\n", markdown)

    def test_summary_reads_a_lone_artifact_extracted_without_its_directory(self):
        # download-artifact puts a single pattern match straight into its path (the reference set).
        shards = matrix.plan("reference")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "shards"
            root.mkdir()
            rows = {row["scenario"] for row in shards[0]["expected_rows"]} | matrix.group_rows(
                shards[0], matrix.journey_groups())
            log = self.write(tmp, "log", passes(rows) + "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
            result = matrix.extract(log, name="reference", entry="node_boot", exit_code=0, seconds=60)
            (root / "result.json").write_text(json.dumps(result))
            markdown, problems = matrix.summarize(shards, root, "node-boot-1-1-")
            self.assertEqual(problems, [])
            count = len(rows)
            self.assertIn(f"| reference | NODE_BOOT_PASS | 0 | 1.0 | {count} | {count} | 0 | 0 | 0 |", markdown)
            result["shard"] = "other"
            (root / "result.json").write_text(json.dumps(result))
            _, problems = matrix.summarize(shards, root, "node-boot-1-1-")
            self.assertEqual(problems, ["reference: no result evidence"])

    def row_summary(self, index, *lines):
        """Summarize one shard that runs one indexed row, with these evidence lines."""
        shards = matrix.plan("custom", rows=f"{index}:{index + 1}")
        with tempfile.TemporaryDirectory() as tmp:
            log = self.write(tmp, "log", "".join(f"SEAM_EVIDENCE {line}\n" for line in lines)
                             + "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
            result = matrix.extract(log, name=shards[0]["name"], entry="node_boot", exit_code=0, seconds=60)
            (Path(tmp) / "result.json").write_text(json.dumps(result))
            return matrix.summarize(shards, Path(tmp), "x-")

    def row_index(self, scenario):
        return next(index for index, name in matrix.row_scenarios().items() if name == scenario)

    def test_captured_row_passes_only_with_every_registered_replay(self):
        captured = "e2e_capture scenario=N02.client status=CAPTURED"
        first, second = matrix.registered_replays()["N02.client"]

        def replay(name, verdict):
            return f"e2e_all scenario=N02.client replay={name} status={verdict}"

        good = [replay(first, "PASS"), replay(second, "PASS")]
        index = self.row_index("N02.client")
        markdown, problems = self.row_summary(index, captured, *good)
        self.assertEqual(problems, [])
        self.assertIn("| 1 | 1 | 0 | 0 | 0 |", markdown)
        self.assertIn("indexed row verdicts: 1/1", markdown)
        for case in (
            [],
            good[:1],
            [good[0], replay(second, "FAIL cause=replay-failed")],
            [good[0], replay(second, "SKIPPED cause=server-skipped")],
            [*good, good[0]],
            [*good, replay("e2e_other", "PASS")],
        ):
            with self.subTest(case=case):
                markdown, problems = self.row_summary(index, captured, *case)
                self.assertEqual(len(problems), 1, problems)
                self.assertIn("N02.client is not proven", problems[0])
                self.assertIn("| 1 | 0 | 1 | 0 | 0 |", markdown)
        for case in ([captured, captured, *good],
                     [captured, "e2e_all scenario=N02.client status=PASS seconds=1", *good]):
            with self.subTest(case=case):
                self.assertTrue(self.row_summary(index, *case)[1])
        # Without a capture the replays prove nothing.
        self.assertIn("rows-%03d-%03d: missing terminal verdict for N02.client" % (index, index + 1),
                      self.row_summary(index, *good)[1])

    def test_server_pass_still_needs_its_registered_replay(self):
        name = matrix.registered_replays()["S18.client"][0]
        server = "e2e_all scenario=S18.client status=PASS seconds=1"
        index = self.row_index("S18.client")
        self.assertEqual(
            self.row_summary(index, server, f"e2e_all scenario=S18.client replay={name} status=PASS")[1], [])
        self.assertIn("reported nothing", self.row_summary(index, server)[1][0])

    def test_only_a_listed_reason_accepts_a_skip(self):
        index = self.row_index("S16c.full")
        reason = "content:no-dawnport-trial-tile-action-25000-25008-in-compiled-world"
        skip = "e2e_all scenario=S16c.full status=SKIPPED seconds=0.1"
        self.assertEqual(self.row_summary(index, f"{skip} evidence={reason}")[1], [])
        for line in (skip, f"{skip} evidence=not-today", f"{skip} evidence=x;{reason}"):
            with self.subTest(line=line):
                self.assertIn("skipped without an accepted reason", self.row_summary(index, line)[1][0])
        self.assertFalse(matrix.accepted_skip("C01.full", f"evidence={reason}"))
        sources = "".join(path.read_text() for path in (ROOT / matrix.CLIENT_PHASES).rglob("*.rs"))
        for _, accepted in matrix.ACCEPTED_SKIPS:
            self.assertIn(accepted, sources)

    def test_every_group_declares_rows_its_sources_report(self):
        groups = [name for name in matrix.journey_groups() if name != "rows" and not matrix.opt_in(name)]
        self.assertEqual(sorted(matrix.GROUP_ROWS), sorted(groups))
        sources = "".join(path.read_text() for path in (ROOT / matrix.CLIENT_PHASES).rglob("*.rs"))
        for name, rows in matrix.GROUP_ROWS.items():
            self.assertEqual(sorted(set(rows)), sorted(rows), name)
            for row in rows:
                with self.subTest(group=name, row=row):
                    short = row.removesuffix(".full")
                    self.assertRegex(sources, rf'"{re.escape(short)}"|scenario={re.escape(row)} ')

    def test_group_row_without_a_verdict_is_reported(self):
        shards = matrix.plan("custom", groups="f7add")
        rows = matrix.group_rows(shards[0], [])
        with tempfile.TemporaryDirectory() as tmp:
            log = self.write(tmp, "log", passes(rows - {"S13b.full"}) + "NODE_BOOT_RESULT=NODE_BOOT_PASS\n")
            result = matrix.extract(log, name="g-f7add", entry="node_boot", exit_code=0, seconds=60)
            (Path(tmp) / "result.json").write_text(json.dumps(result))
            _, problems = matrix.summarize(shards, Path(tmp), "x-")
        self.assertEqual(problems, ["g-f7add: missing terminal verdict for group row S13b.full"])

    def test_sweep_groups_run_only_when_named(self):
        sweeps = {name for name in matrix.journey_groups() if matrix.opt_in(name)}
        self.assertEqual(sweeps, {"creature_sweep", "interaction_sweep", "item_sweep", "npc_sweep", "quest_sweep"})
        for planned in (matrix.plan("pr"), matrix.plan("full")):
            names = {name for s in planned for name in s["env"].get("NODE_BOOT_E2E_ONLY", "").split(",")}
            self.assertFalse(names & sweeps)
        shard, = matrix.plan("custom", groups="quest_sweep")
        self.assertEqual((shard["name"], shard["env"]["NODE_BOOT_E2E_ONLY"]), ("g-quest-sweep", "quest_sweep"))

    def test_redact_drops_secret_bearing_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = self.write(tmp, "in", "keep\nPASSWORD=x\npostgres://u@h\npostgresql://u@h\nmysql://a\nSecret\nauth token\n"
                                           "api_key=1\nGRANT ALL\nkeep too\n")
            destination = Path(tmp) / "out"
            matrix.redact(source, destination)
            self.assertEqual(destination.read_text(), "keep\nkeep too\n")

    def test_redact_keeps_hotkey_event_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = self.write(tmp, "in", "event=hotkey_equip_rejected stage=fence command_id=348\n"
                                           "hotkey api_key=1\nhotkey token\n")
            destination = Path(tmp) / "out"
            matrix.redact(source, destination)
            self.assertEqual(destination.read_text(), "event=hotkey_equip_rejected stage=fence command_id=348\n")


class WorkflowTests(unittest.TestCase):
    def test_workflow_plans_with_this_tool_and_uploads_every_shard(self):
        text = WORKFLOW.read_text()
        for fragment in (
            "python3 tools/qualification/node_boot/test_matrix.py\n",
            "python3 tools/qualification/node_boot/matrix.py plan ",
            "      fail-fast: false\n",
            "        shard: ${{ fromJSON(needs.plan.outputs.shards) }}\n",
            "          ref: ${{ matrix.shard.platform_ref }}\n",
            "      - name: Upload redacted shard evidence\n        if: always()\n",
            "          name: node-boot-${{ github.run_id }}-${{ matrix.shard.name }}\n",
            "          overwrite: true\n",
            "          pattern: node-boot-${{ github.run_id }}-*\n",
            "          PREFIX: node-boot-${{ github.run_id }}-\n",
            "          test \"$SHARD_RESULT\" = success\n",
            "python3 tools/qualification/node_boot/matrix.py summarize ",
        ):
            self.assertIn(fragment, text)
        self.assertNotIn("redact_ci_log.py", text, "shard evidence uses the wider matrix.py filter")


if __name__ == "__main__":
    unittest.main()

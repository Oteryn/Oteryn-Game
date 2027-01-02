"""Offline donor identity, schema and deterministic materialization checks."""

import copy
import itertools
import json
import unittest

import qengine_rewards as q
import questpc7_encounters as encounters


class QuestPc7QuestRewards(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.outputs = q.build()
        cls.callbacks = json.loads(
            cls.outputs["content/quests/npc-callbacks/questpc7-programmes.json"]
        )
        cls.shared_callbacks = json.loads(
            cls.outputs["content/quests/shared-reward-callbacks.json"]
        )
        cls.author = json.loads(cls.outputs["content/cosmetics/outfits/authoring.json"])
        cls.schema = json.loads(
            (
                q.ROOT
                / "tools/content-schema/quest-authoring/shared-reward-callbacks.schema.json"
            ).read_text()
        )

    def test_classic_encounters_match_authored_runtime_documents(self):
        deaths = json.loads(
            (q.ROOT / "content/quests/classic-death-objectives.json").read_text()
        )
        self.assertEqual(deaths["objectives"], encounters.classic_objectives(q.ROOT))
        entry = json.loads(
            (
                q.ROOT / "content/quests/world-callbacks/black-knight-chamber.json"
            ).read_text()
        )
        self.assertEqual(entry["callbacks"], [encounters.black_knight_entry(q.ROOT)])
        self.assertEqual(
            entry["callbacks"][0]["storage"][0]["track"],
            deaths["objectives"][1]["stage"],
        )

    def test_golden_confirmation_topics_do_not_collide_with_other_king_routes(self):
        own = [
            c
            for c in self.callbacks["callbacks"]
            if c["key"].startswith("oteryn:quest-reward/questpc7-golden-")
            and "fee" in c
        ]
        others = [
            c
            for c in self.callbacks["callbacks"] + self.shared_callbacks["callbacks"]
            if c["npc"] == "oteryn:npc.king_tibianus"
            and not c["key"].startswith("oteryn:quest-reward/questpc7-golden-")
        ]
        self.assertEqual({c["topic"] for c in own}, {101, 102, 103})
        self.assertFalse({c["topic"] for c in own} & {c["topic"] for c in others})

    def test_out_of_order_prayers_have_an_explicit_reply_without_transition(self):
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        prayers = [o for o in offers if o["keywords"] == ["stake prayer"]]
        self.assertEqual(len(prayers), 10)
        for offer in prayers:
            self.assertEqual((offer["topic"], offer["next_topic"]), (0, 0))
            self.assertEqual(len(offer["storage"]), 1)
            self.assertTrue(offer["storage"][0]["preserve"])
            self.assertFalse(
                {"give", "take", "fee", "outfit", "transition"} & offer.keys()
            )

    def test_wayland_outfit_uses_the_full_menu_before_and_after_intro(self):
        npc = "oteryn:npc.wayland_smythers"
        intro = next(
            row
            for row in self.callbacks["callbacks"]
            if row["key"] == "oteryn:quest-reward/questpc7-illuminated-intro"
        )
        self.assertIn("outfit", intro["keywords"])
        for option in ("basic", "insignia", "halo"):
            self.assertIn(option, " ".join(intro["reply"]))
        offers = json.loads(self.outputs["content/quests/shared-reward-offers.json"])[
            "offers"
        ]
        menu = next(
            row for row in offers if row["npc"] == npc and row["keywords"] == ["outfit"]
        )
        self.assertEqual(menu["reply"], intro["reply"])
        self.assertEqual((menu["topic"], menu["next_topic"]), (0, 0))
        self.assertEqual(
            menu["storage"],
            [
                {
                    **intro["storage"][0],
                    "minimum": 0,
                    "maximum": 3,
                    "preserve": True,
                }
            ],
        )

    def test_formal_exhibition_requires_current_premium_and_consumed_button(self):
        worlds = [
            c
            for c in json.loads(
                self.outputs["content/quests/questpc7-world-callbacks.json"]
            )["callbacks"]
            if c["key"].startswith("oteryn:quest-callback/questpc7-formal-")
        ]
        self.assertEqual(len(worlds), 2)
        for callback in worlds:
            self.assertEqual(
                callback["requirements"],
                {"min_level": 20, "premium": True, "completed_quests": []},
            )
        entry = next(c for c in worlds if c["key"].endswith("-entry"))
        display = next(c for c in worlds if c["key"].endswith("-display"))
        self.assertEqual(
            entry["selector"]["position"], {"x": 32314, "y": 32170, "floor": -6}
        )
        self.assertEqual(entry["selector"]["appearance"], 464)
        self.assertEqual(display["selector"]["appearance"], 2110)
        self.assertEqual(
            display["effects"]["outfit_reward"],
            {"outfit": "oteryn:outfit.formal_dress", "addons": 0},
        )
        plume = next(
            c
            for c in self.callbacks["callbacks"]
            if c["key"] == "oteryn:quest-reward/questpc7-formal-plume"
        )
        self.assertEqual(
            plume["requirements"]["owned_cosmetics"],
            [{"outfit": "oteryn:outfit.formal_dress", "addons": 2}],
        )

    def test_ferumbras_guardians_and_passages_use_native_clear_source_cells(self):
        codec = q.load_module(
            "questpc7_ferumbras_test_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        import sys

        sys.path.insert(0, str(q.ROOT / "tools/content-schema/native-gameplay"))
        import build_source_item_profiles as source

        client = (
            q.ROOT
            / "content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat"
        )
        objects = source.engine_items.load_appearance_objects(client.read_bytes())
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        cache = {}

        def tile(p):
            path = f"content/world/placements/region-z{-p['floor']:02}-x{p['x'] // 256}-y{p['y'] // 256}.b3"
            if path not in cache:
                region = codec.decode_region((q.ROOT / path).read_bytes())
                cache[path] = {
                    (x, y): (flags, house, entries)
                    for _, cells in region[3]
                    for x, y, flags, house, _, entries in cells
                }
            return cache[path][(p["x"], p["y"])]

        rows = [
            r
            for r in json.loads(
                self.outputs["content/quests/questpc7-world-callbacks.json"]
            )["callbacks"]
            if r["quest"] == "oteryn:quest.ferumbras_ascension_quest"
        ]
        self.assertEqual(len(rows), 11)
        for row in rows:
            selector = row["selector"]
            flags, house, entries = tile(selector["position"])
            self.assertEqual(house, 0)
            self.assertIn(
                selector["appearance"],
                [palette[i]["source_item_id"] for i, depth, _ in entries if depth == 0],
            )
            self.assertLessEqual(len(row["storage"]), 8)
        objectives = [
            r
            for r in json.loads(
                self.outputs["content/quests/questpc7-death-objectives.json"]
            )["objectives"]
            if r["quest"] == "oteryn:quest.ferumbras_ascension_quest"
        ]
        self.assertEqual(len(objectives), 8)
        for objective in objectives:
            flags, house, entries = tile(objective["guardian"]["position"])
            self.assertEqual((flags & 1, house, len(entries)), (0, 0, 1))
            client_flags = objects[palette[entries[0][0]]["source_item_id"]]["flags"]
            self.assertTrue(client_flags.get("flags.bank"))
            self.assertFalse(client_flags.get("flags.unpass", False))

    def test_grave_twelve_sites_and_both_sirs_have_exact_native_bindings(self):
        programme = q.load_module(
            "questpc7_grave_test_programme",
            "tools/content-schema/quest-authoring/questpc7_grave_programme.py",
        )
        self.assertEqual(len(programme.GRAVES), 12)
        codec = q.load_module(
            "questpc7_grave_test_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        cache = {}
        for name, p, appearance, arrival, _ in programme.GRAVES:
            path = f"content/world/placements/region-z{-p[2]:02}-x{p[0] // 256}-y{p[1] // 256}.b3"
            if path not in cache:
                region = codec.decode_region((q.ROOT / path).read_bytes())
                cache[path] = {
                    (x, y): (
                        house,
                        [palette[i]["source_item_id"] for i, d, _ in es if d == 0],
                    )
                    for _, cells in region[3]
                    for x, y, _, house, _, es in cells
                }
            house, items = cache[path][p[:2]]
            self.assertEqual(house, 0, name)
            self.assertIn(appearance, items, name)
            self.assertLessEqual(
                max(abs(arrival[0] - p[0]), abs(arrival[1] - p[1])), 1, name
            )
        rows = [
            r
            for r in json.loads(
                self.outputs["content/quests/questpc7-world-callbacks.json"]
            )["callbacks"]
            if r["quest"] == programme.QUEST
        ]
        ritual_routes = [
            r
            for r in rows
            if "-zelos-tunnel-" in r["key"] or "-zelos-corner-" in r["key"]
        ]
        self.assertEqual(len(ritual_routes), 2 * len(programme.ZELOS_TUNNELS) + 4)
        # 23 journey rows, the four source boss levers, the Scarlett alcove wall and
        # the thirteen ways back on the city graves.
        self.assertEqual(len(rows), 41 + len(ritual_routes))
        lever = next(r for r in rows if r["key"].endswith("-zelos-lever"))
        self.assertEqual(lever["effects"]["encounter"]["phase"], "king_zelos")
        self.assertEqual(
            lever["selector"]["position"], programme.pos(programme.ZELOS_LEVER)
        )
        self.assertTrue(all(len(r["storage"]) <= 8 for r in rows))
        pair = next(r for r in rows if r["key"].endswith("knight-passage-4"))
        required = {
            r["track"]
            for r in pair["storage"]
            if r.get("preserve") and r["minimum"] == 1
        }
        self.assertTrue({programme.counter(4), programme.counter(5)} <= required)
        cobra = next(r for r in rows if r["key"].endswith("-cobra"))
        self.assertEqual(cobra["trigger"], "use")
        self.assertIn(
            {
                "track": programme.COBRA,
                "minimum": 1,
                "maximum": 1,
                "set": 1,
                "preserve": True,
            },
            cobra["storage"],
        )
        self.assertEqual(
            cobra["activation"], {"track": programme.TRACK, "minimum": 2, "maximum": 3}
        )
        self.assertIn(
            {
                "track": programme.counter(7),
                "minimum": -1,
                "maximum": 1,
                "set": 0,
                "at_least": True,
            },
            cobra["storage"],
        )
        wall = next(r for r in rows if r["key"].endswith("-scarlett-wall"))
        self.assertEqual(wall["teleport"], programme.pos(programme.SCARLETT_WALL_EXIT))
        objectives = json.loads(
            self.outputs["content/quests/questpc7-death-objectives.json"]
        )["objectives"]
        for boss_index, data in programme.BOSS_LEVERS.items():
            name = programme.BOSSES[boss_index][0]
            boss = next(
                o for o in objectives if o["key"].endswith("questpc7-grave-" + name)
            )
            self.assertEqual(
                (boss["minimum"], boss["maximum"]),
                tuple(programme.pos(p) for p in data["room"]),
            )

    def test_grave_every_stage_has_one_way_back_and_returns_keep_progress(self):
        programme = q.load_module(
            "questpc7_grave_ways_programme",
            "tools/content-schema/quest-authoring/questpc7_grave_programme.py",
        )
        rows = {
            r["key"].rsplit("-grave-", 1)[1]: r
            for r in json.loads(
                self.outputs["content/quests/questpc7-world-callbacks.json"]
            )["callbacks"]
            if r["quest"] == programme.QUEST
        }

        questline = "oteryn:quest-progress/quest/u12_20/grave_danger/questline"

        def matching(position, tracks):
            return [
                name
                for name, r in rows.items()
                if r["trigger"] == "use"
                and r["selector"]["position"] == programme.pos(position)
                and all(
                    s["minimum"] <= tracks.get(s["track"], -1) <= s["maximum"]
                    for s in r["storage"]
                )
            ]

        bindings = json.loads(
            (
                q.ROOT
                / "tools/content-schema/world-authoring/samples/quest-door-bindings.json"
            ).read_bytes()
        )
        found_doors = [
            r
            for v in bindings.values()
            if isinstance(v, list)
            for r in v
            if isinstance(r, dict) and "action" in r and "position" in r
        ]
        self.assertTrue(found_doors)
        door_actions = {
            (r["position"][0], r["position"][1], -r["position"][2]): r["action"]
            for r in found_doors
        }
        self.assertIn(46890, door_actions.values())
        entered = ["survey-11"] + [f"knight-passage-{n}" for n in range(5)]
        left = [f"knight-passage-{n}" for n in range(5)] + ["zelos-passage"]
        bosses = [(0,), (1,), (2,), (3,), (4, 5), (6,)]
        for stage, members in enumerate(bosses):
            site = programme.return_sites()[stage][0]
            # A source-bound object answers only a callback that names its action.
            for name in rows:
                if name.startswith((f"return-{stage}", f"onward-{stage}")):
                    self.assertEqual(
                        rows[name]["selector"]["action"],
                        door_actions.get(tuple(site)),
                        name,
                    )
            for dead in itertools.product((0, 1), repeat=len(members)):
                with self.subTest(stage=stage, dead=dead):
                    tracks = {
                        programme.TRACK: 1,
                        programme.VISITS: 12,
                        programme.PASSAGES: stage,
                        questline: 0 if stage < 5 else 2,
                        **{programme.counter(i): d for i, d in zip(members, dead)},
                    }
                    found = matching(site, tracks)
                    self.assertEqual(len(found), 1, found)
                    row = rows[found[0]]
                    if stage < 5:
                        self.assertFalse(matching(site, {**tracks, questline: 2}))
                    if all(dead):
                        passage = rows[left[stage]]
                        self.assertEqual(found[0], f"onward-{stage}")
                        self.assertEqual(row["teleport"], passage["teleport"])
                        self.assertEqual(row.get("state_ops"), passage.get("state_ops"))
                        self.assertEqual(
                            [s for s in row["storage"] if not s.get("preserve")],
                            [s for s in passage["storage"] if not s.get("preserve")],
                        )
                        self.assertTrue(
                            all(s in row["storage"] for s in passage["storage"])
                        )
                    else:
                        self.assertTrue(found[0].startswith(f"return-{stage}"))
                        self.assertEqual(
                            row["teleport"], rows[entered[stage]]["teleport"]
                        )
                        self.assertTrue(all(s["read_only"] for s in row["storage"]))
                        self.assertNotIn("state_ops", row)
                        self.assertFalse(row.get("completes"))
        for index, (_, grave, *_) in enumerate(programme.GRAVES):
            tracks = {programme.TRACK: 1, programme.VISITS: index, questline: 0}
            self.assertFalse(matching(grave, {**tracks, questline: 2}))
            self.assertEqual(matching(grave, tracks), [f"survey-{index}"])

    def test_hero_selected_bindings_exist_in_unchanged_source_map(self):
        rows = json.loads(self.outputs["content/quests/questpc7-world-callbacks.json"])[
            "callbacks"
        ]
        rows = [
            r
            for r in rows
            if r["key"].startswith("oteryn:quest-callback/questpc7-hero-")
        ]
        codec = q.load_module(
            "questpc7_hero_test_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        region = codec.decode_region(
            (q.ROOT / "content/world/placements/region-z14-x131-y124.b3").read_bytes()
        )
        tiles = {
            (x, y): (
                flags,
                house,
                [palette[p]["source_item_id"] for p, depth, _ in entries if not depth],
            )
            for _, cells in region[3]
            for x, y, flags, house, _, entries in cells
        }
        self.assertEqual(len(rows), 4)
        for row in rows:
            selector = row["selector"]
            position = selector["position"]
            flags, house, appearances = tiles[(position["x"], position["y"])]
            self.assertEqual((flags, house), (0, 0))
            self.assertIn(selector["appearance"], appearances)
        objectives = json.loads(
            self.outputs["content/quests/questpc7-death-objectives.json"]
        )["objectives"]
        boss = next(
            o
            for o in objectives
            if o["key"] == "oteryn:quest-death/questpc7-hero-maxxen"
        )
        construct = next(
            o
            for o in objectives
            if o["key"] == "oteryn:quest-death/questpc7-hero-construct"
        )
        self.assertEqual(
            (boss["stage"], boss["stage_value"]),
            (construct["counter"], construct["required"]),
        )

    def test_maxxen_chest_mints_one_bag_with_separate_crystal_rewards(self):
        callbacks = json.loads(
            self.outputs["content/quests/questpc7-world-callbacks.json"]
        )["callbacks"]
        reward = next(
            row["item_reward"]
            for row in callbacks
            if row["key"] == "oteryn:quest-callback/questpc7-hero-reward"
        )
        # The final authored correction matches questpc7_hero_fixtures::reward_quantities.
        self.assertEqual((reward["item"], reward["count"]), ("oteryn:item.tibia.i2853", 1))
        self.assertNotIn("backpack_outputs", reward)
        outputs = [(row["item"], row["count"]) for row in reward["contents"]]
        self.assertEqual(
            outputs,
            [
                (f"oteryn:item.tibia.i{item}", count)
                for item, count in [
                    (21897, 1),
                    *[(21203, 1)] * 4,
                    (3035, 5),
                    (836, 1),
                ]
            ],
        )

    def test_hidden_native_objectives_share_quota_and_use_admitted_empty_ground(self):
        rows = json.loads(
            self.outputs["content/quests/questpc7-death-objectives.json"]
        )["objectives"]
        rows = [r for r in rows if r["quest"] == "oteryn:quest.hidden_threats_quest"]
        self.assertEqual(
            {r["creature"] for r in rows},
            {
                "oteryn:creature.corym_" + s
                for s in ["charlatan", "skirmisher", "vanguard"]
            },
        )
        self.assertEqual(
            {r["counter"] for r in rows},
            {"oteryn:quest-progress/questpc7/hidden/kills"},
        )
        self.assertTrue(all(r["required"] == 5 for r in rows))
        self.assertEqual(sum(r["guardian"] is not None for r in rows), 1)
        codec = q.load_module(
            "questpc7_test_world_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        region = codec.decode_region(
            (q.ROOT / "content/world/placements/region-z13-x129-y125.b3").read_bytes()
        )
        tiles = {
            (x, y): [
                palette[p]["source_item_id"] for p, depth, _ in entries if not depth
            ]
            for _, cells in region[3]
            for x, y, _, _, _, entries in cells
        }
        for position in [(33078, 32015), (33079, 32015), (33080, 32015)]:
            self.assertEqual(tiles[position], [10113], position)
        self.assertIn(
            2469, tiles[(33080, 32014)], "the reward binds an existing physical chest"
        )

    def test_hydra_uses_existing_nest_and_personal_native_pickup_instead_of_a_claim(
        self,
    ):
        worlds = json.loads(
            self.outputs["content/quests/questpc7-world-callbacks.json"]
        )["callbacks"]
        rows = [r for r in worlds if r["quest"] == "oteryn:quest.hydra_egg_quest"]
        self.assertEqual(len(rows), 2)
        nest = next(r for r in rows if r["trigger"] == "use")
        self.assertTrue(nest["completes"])
        self.assertNotIn("item_reward", nest)
        self.assertEqual(
            nest["storage"],
            [
                {
                    "track": "oteryn:quest-progress/questpc7/hydra/programme",
                    "minimum": 1,
                    "maximum": 1,
                    "set": 2,
                }
            ],
        )
        self.assertEqual(
            nest["requirements"]["owned_items"],
            [
                {
                    "item": "oteryn:item.tibia.i4839",
                    "count": 1,
                    "map_source": (33004 << 32) | (32664 << 16) | (3 << 8) | 2,
                }
            ],
        )
        objectives = json.loads(
            self.outputs["content/quests/questpc7-death-objectives.json"]
        )["objectives"]
        objective = next(r for r in objectives if r["quest"] == nest["quest"])
        self.assertEqual(
            (objective["creature"], objective["required"]), ("oteryn:creature.hydra", 1)
        )
        codec = q.load_module(
            "questpc7_hydra_test_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        region = codec.decode_region(
            (q.ROOT / "content/world/placements/region-z03-x128-y127.b3").read_bytes()
        )
        tiles = {
            (x, y): [
                (palette[p]["source_item_id"], attrs)
                for p, depth, attrs in entries
                if not depth
            ]
            for _, cells in region[3]
            for x, y, _, _, _, entries in cells
        }
        self.assertEqual(
            tiles[(33004, 32664)], [(4402, None), (1063, None), (4839, {"count": 0})]
        )
        self.assertEqual(tiles[(33003, 32665)], [(1019, None)])
        self.assertEqual(tiles[(33005, 32665)], [(1019, None)])

    def test_hidden_valuables_are_one_exact_once_only_backpack_plan(self):
        rows = json.loads(self.outputs["content/quests/questpc7-world-callbacks.json"])[
            "callbacks"
        ]
        chest = next(
            r
            for r in rows
            if r["key"] == "oteryn:quest-callback/questpc7-hidden-valuables"
        )
        self.assertTrue(chest["completes"])
        self.assertEqual(chest["trigger"], "use")
        self.assertEqual(
            chest["activation"],
            {"track": chest["storage"][0]["track"], "minimum": 1, "maximum": 1},
        )
        self.assertEqual(chest["storage"][1]["minimum"], 5)
        self.assertTrue(chest["storage"][1]["preserve"])
        self.assertEqual(
            chest["item_reward"],
            {
                "item": "oteryn:item.tibia.i3040",
                "count": 2,
                "contents": [],
                "backpack_outputs": [
                    {"item": f"oteryn:item.tibia.i{i}", "count": 1}
                    for i in (3030, 3032, 3033)
                ],
            },
        )

    def test_jorge_lists_and_sells_all_replicas_for_twenty_tokens(self):
        rows = [
            row
            for row in self.callbacks["callbacks"]
            if row["key"].startswith("oteryn:quest-reward/questpc7-tokens-")
        ]
        expected_ids = {
            19151,
            28897,
            23682,
            28895,
            43511,
            25981,
            23679,
            22027,
            31265,
            25979,
            25980,
            23678,
            19153,
            19156,
            28896,
            23681,
            34210,
            23676,
            23683,
            31268,
            19152,
            37058,
            31267,
            37059,
            25982,
            23680,
            23677,
            22028,
            19150,
            28894,
            19155,
            22026,
            31266,
            43517,
            37060,
            19154,
            43510,
            49272,
            49273,
            51314,
            51315,
            51316,
            51317,
            51318,
            51319,
            51468,
            53633,
            53634,
            53635,
            53636,
            53637,
        }
        expected = {f"oteryn:item.tibia.i{item}" for item in expected_ids}
        purchases = [row for row in rows if row.get("give")]
        self.assertEqual(len(purchases), 102)
        self.assertEqual(
            {row["give"]["item"] for row in purchases if row.get("repeatable")},
            expected,
        )
        self.assertEqual(
            {row["give"]["item"] for row in purchases if not row.get("repeatable")},
            expected,
        )
        for row in purchases:
            self.assertEqual(
                row["take"], [{"item": "oteryn:item.tibia.i19083", "count": 20}]
            )
            self.assertEqual(row["give"]["count"], 1)
            self.assertEqual(row["next_topic"], 0)
        self.assertEqual(sum(row["completes"] for row in rows), 1)
        self.assertTrue(all(row["npc"] == "oteryn:npc.jorge" for row in rows))

    def test_hot_cuisine_cookbook_sources_match_the_live_recipe(self):
        rows = json.loads(
            self.outputs["content/quests/world-callbacks/hot-cuisine-books.json"]
        )["callbacks"]
        books = {
            row["item_reward"]["item"]: row
            for row in rows
            if row["key"].startswith("oteryn:quest-callback/hot-cuisine-cookbook-")
        }
        self.assertEqual(
            set(books), {"oteryn:item.tibia.i9093", "oteryn:item.tibia.i11541"}
        )
        for item, y in ((9093, 32531), (11541, 32529)):
            book = books[f"oteryn:item.tibia.i{item}"]
            self.assertEqual(book["trigger"], "use")
            self.assertEqual(
                book["selector"]["position"], {"x": 33064, "y": y, "floor": -5}
            )
            self.assertEqual(book["selector"]["appearance"], 2472)
            self.assertTrue(
                any(
                    guard["track"].endswith("/cookbook_door")
                    and guard["minimum"] == 1
                    and guard["preserve"]
                    for guard in book["storage"]
                )
            )
        second = books["oteryn:item.tibia.i11541"]["item_reward"]["text"]
        self.assertTrue(
            second.startswith("Coconut Shrimp Bake\n- 5 vials of coconut milk")
        )
        self.assertIn("Sweet Mangonaise Elixir\n- 40 eggs\n- 20 mangoes", second)
        self.assertNotIn("- 100 eggs", second)
        self.assertNotIn("- 50 mangoes", second)

    def test_hoist_binds_real_native_objects_without_donor_uids(self):
        callbacks = json.loads(
            self.outputs["content/quests/questpc7-world-callbacks.json"]
        )["callbacks"]
        rows = [
            c
            for c in callbacks
            if c["key"].startswith("oteryn:quest-callback/questpc7-hoist-")
        ]
        self.assertEqual(len(rows), 4)
        self.assertEqual(sum(c.get("completes", False) for c in rows), 1)
        bindings = json.loads(
            self.outputs["content/quests/native-world-callback-bindings.json"]
        )["bindings"]
        self.assertEqual(
            [b["expected"]["unique"] for b in bindings], [3059, 3060, 3061]
        )
        codec = q.load_module(
            "questpc7_hoist_test_codec",
            "tools/content-schema/world-authoring/world_region_codec.py",
        )
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        for floor in [9, 10, 11]:
            regions = {(125, 121)}
            for callback in rows:
                position = callback["selector"]["position"]
                if position["floor"] == -floor:
                    regions.add((position["x"] // 256, position["y"] // 256))
            tiles = {
                (x, y): [
                    (palette[p]["source_item_id"], attrs)
                    for p, depth, attrs in entries
                    if not depth
                ]
                for rx, ry in regions
                for _, cells in codec.decode_region(
                    (q.ROOT / f"content/world/placements/region-z{floor:02}-x{rx}-y{ry}.b3").read_bytes()
                )[3]
                for x, y, _, _, _, entries in cells
            }
            self.assertEqual(sum(i == 5770 for i, _ in tiles[(32157, 31125)]), 1)
            self.assertTrue(
                all(
                    not (attrs or {}).get("unique")
                    for _, attrs in tiles[(32157, 31125)]
                )
            )
            for callback in rows:
                position = callback["selector"]["position"]
                if position["floor"] == -floor:
                    self.assertIn(
                        callback["selector"]["appearance"],
                        [i for i, _ in tiles[(position["x"], position["y"])]],
                    )
        self.assertTrue(
            all(
                c["requirements"]["completed_quests"]
                == ["oteryn:quest.the_ice_islands_quest"]
                for c in rows
            )
        )

    def test_friends_services_preserve_programme_and_have_bounded_distinct_counters(
        self,
    ):
        from jsonschema import ValidationError

        selected = [
            c
            for c in self.callbacks["callbacks"]
            if c["key"].split("/")[-1].startswith("questpc7-friends-")
        ]
        npc = "oteryn:npc.a_sweaty_cyclops"
        qc = json.loads(
            (q.ROOT / "content/quests/npc-callbacks/qc-programmes.json").read_bytes()
        )["callbacks"]
        offers = json.loads(
            (q.ROOT / "content/quests/npc-offers/qc-programmes.json").read_bytes()
        )["offers"]
        self.assertEqual(len(selected), 18)
        track = "oteryn:quest-progress/questpc7/friends/program"
        for suffix, topic, stage, take in [
            ("intro", 2, -1, []),
            ("skirts", 4, 0, [{"item": "oteryn:item.tibia.i3560", "count": 3}]),
        ]:
            key = "oteryn:quest-reward/questpc7-friends-" + suffix
            confirmations = [
                row
                for row in offers + qc + selected
                if row["npc"] == npc
                and row["topic"] == topic
                and "yes" in row["keywords"]
            ]
            self.assertEqual([row.get("transition") for row in confirmations], [key])
            (transition,) = [row for row in selected if row["key"] == key]
            self.assertEqual(transition["take"], take)
            self.assertEqual(
                transition["storage"],
                [
                    {
                        "track": track,
                        "minimum": stage,
                        "maximum": stage,
                        "set": stage + 1,
                    }
                ],
            )
        steel = [
            row
            for row in qc + selected
            if row["npc"] == npc and row["topic"] == 6 and "yes" in row["keywords"]
        ]
        self.assertEqual(
            [row["key"] for row in steel],
            ["oteryn:quest-reward/qc-obsidian-draconian-steel"],
        )
        services = [c for c in selected if c.get("counter")] + steel
        self.assertEqual(len(services), 3)
        self.assertEqual(len({c["counter"]["track"] for c in services}), 3)
        self.assertTrue(
            all(
                c["counter"]["maximum"] == 1000000000000
                and all(s["preserve"] for s in c["storage"])
                for c in services
            )
        )
        self.assertEqual(sum(c.get("completes", False) for c in selected), 1)
        draconian = next(c for c in services if c["key"].endswith("-draconian-steel"))
        self.assertEqual(
            draconian["take"], [{"item": "oteryn:item.tibia.i3416", "count": 1}]
        )
        self.assertEqual(draconian["give"]["item"], "oteryn:item.tibia.i5889")
        self.assertEqual(draconian["topic"], 6)
        for mutation in ("zero", "collision", "completion"):
            bad = copy.deepcopy(self.callbacks)
            callback = next(
                c for c in bad["callbacks"] if c["key"] == services[0]["key"]
            )
            if mutation == "zero":
                callback["counter"]["maximum"] = 0
            elif mutation == "collision":
                callback["counter"]["track"] = callback["storage"][0]["track"]
            else:
                callback["completes"] = True
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)

    def test_selected_reward_requirements_are_bounded_and_use_canonical_parents(self):
        from jsonschema import ValidationError

        selected = {
            c["key"].split("/")[-1]: c
            for c in self.callbacks["callbacks"]
            if c.get("requirements")
        }
        self.assertEqual(
            selected["questpc7-hunter-intro"]["requirements"],
            {"min_level": 0, "premium": True, "completed_quests": []},
        )
        self.assertEqual(
            selected["questpc7-illuminated-intro"]["requirements"],
            {
                "min_level": 1000,
                "premium": True,
                "completed_quests": [],
            },
        )
        for mutation in ("level", "duplicate", "foreign"):
            bad = copy.deepcopy(self.callbacks)
            callback = next(
                c
                for c in bad["callbacks"]
                if c["key"] == selected["questpc7-illuminated-intro"]["key"]
            )
            if mutation == "level":
                callback["requirements"]["min_level"] = 1000001
            elif mutation == "duplicate":
                callback["requirements"]["completed_quests"] = [
                    "oteryn:quest.authored.make_believe_quest"
                ] * 2
            else:
                callback["requirements"]["completed_quests"] = ["unscoped:parent"]
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)

    def test_golden_selected_prices_and_fee_conservation(self):
        from jsonschema import ValidationError

        selected = [
            c
            for c in self.callbacks["callbacks"]
            if c["key"].split("/")[-1].startswith("questpc7-golden-")
        ]
        self.assertEqual(len(selected), 8)
        fees = {
            c["key"].split("questpc7-golden-")[-1]: c["fee"]
            for c in selected
            if c.get("fee")
        }
        self.assertEqual(
            fees,
            {
                name: {"gold": amount, "include_bank": True}
                for name, amount in [
                    ("base", 100000),
                    ("gloves", 50000),
                    ("helmet", 50000),
                ]
            },
        )
        order = sorted(
            (c for c in selected if c.get("fee") and "-legacy-" not in c["key"]),
            key=lambda c: c["storage"][0]["minimum"],
        )
        self.assertEqual([c["outfit"]["addons"] for c in order], [0, 1, 2])
        source = next(c for c in selected if c.get("fee"))
        for mutation in ("zero", "double"):
            bad = copy.deepcopy(self.callbacks)
            callback = next(c for c in bad["callbacks"] if c["key"] == source["key"])
            if mutation == "zero":
                callback["fee"]["gold"] = 0
            else:
                callback["take"] = [{"item": "oteryn:item.tibia.i3043", "count": 10}]
            with self.assertRaises((ValueError, ValidationError)):
                q.validate_callbacks(bad)
        self.assertEqual(sum(c.get("completes", False) for c in selected), 1)

    def test_selected_consumptive_grants_keep_explicit_pairs_and_real_ownership_guards(
        self,
    ):
        from jsonschema import ValidationError

        document = self.author["document"]
        formal = next(
            o for o in document["outfits"] if o["key"] == "oteryn:outfit.formal_dress"
        )
        self.assertEqual(
            (formal["female"]["id"], formal["male"]["id"], formal["addon_count"]),
            (1461, 1460, 2),
        )
        self.assertTrue(formal["premium"])
        self.assertFalse(formal["starter_female"] or formal["starter_male"])
        targets = {
            "oteryn:outfit.formal_dress",
            "oteryn:outfit.fiend_slayer",
            "oteryn:outfit.hand_of_the_inquisition",
        }
        item_aliases = [
            m
            for m in document["grant_mappings"]
            if m["grant_key"].startswith("oteryn:item-grant.")
        ]
        native = json.loads(
            self.outputs[
                "tools/content-schema/native-gameplay/item-cosmetic-actions-native.json"
            ]
        )
        self.assertEqual(
            sorted(row["grant_key"] for row in item_aliases),
            sorted(row["key"] for row in native["grants"]),
        )
        aliases = [m for m in item_aliases if m["target"].get("outfit_key") in targets]
        self.assertEqual(len(aliases), 9)
        self.assertEqual({m["target"]["outfit_key"] for m in aliases}, targets)
        self.assertTrue(
            all(
                m["compatible_provenance"] == ["crystal-item-cosmetics-201189f-v1"]
                for m in aliases
            )
        )
        callbacks = {c["key"].split("/")[-1]: c for c in self.callbacks["callbacks"]}
        self.assertEqual(
            callbacks["questpc7-fiend-second-token"]["requirements"]["owned_cosmetics"][
                0
            ]["addons"],
            1,
        )
        for stage in ("commission", "first-token", "second-token", "complete"):
            fiend = callbacks[f"questpc7-fiend-{stage}"]
            self.assertNotIn("completed_quests", fiend["requirements"], stage)
            self.assertEqual(
                fiend["requires"],
                [
                    {
                        "track": "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked/forgemaster_door/reward",
                        "minimum": 1,
                        "maximum": 1,
                    }
                ],
                stage,
            )
        self.assertNotIn("questpc7-inquisition-first-token", callbacks)
        self.assertNotIn("questpc7-inquisition-second-token", callbacks)
        for slug in ("fiend", "inquisition"):
            self.assertEqual(
                callbacks[f"questpc7-{slug}-complete"]["requirements"][
                    "owned_cosmetics"
                ][0]["addons"],
                3,
            )
            self.assertTrue(callbacks[f"questpc7-{slug}-complete"]["completes"])
        bad = copy.deepcopy(self.callbacks)
        callback = next(
            c
            for c in bad["callbacks"]
            if c["key"].endswith("questpc7-fiend-second-token")
        )
        callback["requirements"]["owned_cosmetics"][0]["addons"] = 4
        with self.assertRaises((ValueError, ValidationError)):
            q.validate_callbacks(bad)


class WaylandProgramme(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = q.ROOT / "content/quests/npc-callbacks/questpc7-programmes.json"
        cls.callbacks = json.loads(path.read_text())

    def test_wayland_exchanges_follow_the_authored_order(self):
        exchanges = {
            row["key"].rsplit("-", 1)[-1]: row
            for row in self.callbacks["callbacks"]
            if row["npc"] == "oteryn:npc.wayland_smythers" and row["take"]
        }
        for stage, name in enumerate(("basic", "insignia", "halo")):
            with self.subTest(exchange=name):
                exchange = exchanges[name]
                self.assertEqual(
                    exchange["storage"],
                    [
                        {
                            "track": "oteryn:quest-progress/questpc7/illuminated/programme",
                            "minimum": 0,
                            "maximum": stage,
                            "set": stage + 1,
                        }
                    ],
                )
                self.assertEqual(exchange.get("completes", False), name == "halo")

    def test_wayland_commission_can_continue_with_account_owned_parts(self):
        offers = json.loads(
            (q.ROOT / "content/quests/shared-reward-offers.json").read_text()
        )["offers"]
        npc = "oteryn:npc.wayland_smythers"
        intro = next(
            row
            for row in self.callbacks["callbacks"]
            if row["npc"] == npc and not row["take"]
        )
        start = intro["storage"][0]["set"]
        for name in ("insignia", "halo"):
            with self.subTest(exchange=name):
                confirm = next(
                    row
                    for row in self.callbacks["callbacks"]
                    if row["npc"] == npc and row["key"].endswith("-" + name)
                )
                selection = next(
                    row
                    for row in offers
                    if row["npc"] == npc and row["keywords"] == [name]
                )
                self.assertTrue(confirm["requires_outfits"])
                self.assertTrue(confirm["forbids_addons"])
                if name == "halo":
                    self.assertTrue(confirm["requires_addons"])
                for row in (selection, confirm):
                    stage = row["storage"][0]
                    self.assertLessEqual(stage["minimum"], start)
                    self.assertLessEqual(start, stage["maximum"])

    def test_wayland_selection_only_opens_the_confirmation_topic(self):
        offers = json.loads(
            (q.ROOT / "content/quests/shared-reward-offers.json").read_text()
        )["offers"]
        npc = "oteryn:npc.wayland_smythers"
        for name in ("basic", "insignia", "halo"):
            with self.subTest(exchange=name):
                exchange = next(
                    row
                    for row in self.callbacks["callbacks"]
                    if row["npc"] == npc and row["key"].endswith("-" + name)
                )
                self.assertEqual(exchange["keywords"], ["yes"])
                self.assertNotEqual(exchange["topic"], 0)
                self.assertEqual(exchange["next_topic"], 0)
                self.assertTrue(
                    any(
                        row["npc"] == npc
                        and row["keywords"] == [name]
                        and row["topic"] == 0
                        and row["next_topic"] == exchange["topic"]
                        for row in offers
                    )
                )
                self.assertTrue(
                    any(
                        row["npc"] == npc
                        and row["keywords"] == ["no"]
                        and row["topic"] == exchange["topic"]
                        and row["next_topic"] == 0
                        for row in offers
                    )
                )


class GrimvaleProgramme(unittest.TestCase):
    def test_personal_harvesting_and_exact_trap_input_keep_global_event_separate(self):
        import questpc7_grimvale_programme as grim

        worlds, objectives, contacts = grim.build(q.ROOT)
        plots = [c for c in worlds if "-nightshade-" in c["key"]]
        self.assertEqual(len(plots), 5)
        self.assertEqual(
            len({tuple(c["selector"]["position"].values()) for c in plots}), 5
        )
        for i, c in enumerate(plots):
            self.assertEqual(
                c["item_reward"],
                {"item": "oteryn:item.tibia.i22082", "count": 1, "contents": []},
            )
            self.assertEqual(
                c["activation"], {"track": grim.FLOWERS, "minimum": i, "maximum": i}
            )
            self.assertTrue(c["requirements"]["premium"])
        trap = next(
            c for c in worlds if c["key"].endswith("/questpc7-grimvale-deploy-trap")
        )
        self.assertEqual(
            trap["item_on_target"],
            {
                "item": "oteryn:item.tibia.i22074",
                "count": 1,
                "replacement": None,
                "target_replacement": None,
            },
        )
        afflicted = [o for o in objectives if o["counter"].endswith("/afflicted")]
        self.assertEqual(
            {o["creature"] for o in afflicted},
            {"oteryn:creature." + n for n in ["werewolf", "werebear", "wereboar"]},
        )
        self.assertTrue(all(o["required"] == 10 for o in afflicted))
        self.assertEqual(
            next(
                o for o in objectives if o["creature"] == "oteryn:creature.werehyaena"
            )["required"],
            20,
        )
        self.assertEqual(
            {c["npc"] for c in contacts}, {"oteryn:npc.rhargu", "oteryn:npc.domizian"}
        )

    def test_real_native_sites_and_once_only_rewards_have_two_earned_travel_directions(
        self,
    ):
        import sys

        import questpc7_grimvale_programme as grim

        sys.path.insert(0, str(q.ROOT / "tools/content-schema/world-authoring"))
        import world_region_codec as codec

        worlds, _, _ = grim.build(q.ROOT)
        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        cache = {}
        for c in worlds:
            p = c["selector"]["position"]
            x, y, z = p["x"], p["y"], p["floor"]
            path = (
                f"content/world/placements/region-z{-z:02}-x{x // 256}-y{y // 256}.b3"
            )
            if path not in cache:
                cache[path] = codec.decode_region((q.ROOT / path).read_bytes())[3]
            native = [
                palette[i]["source_item_id"]
                for _, cells in cache[path]
                for tx, ty, _, _, _, items in cells
                if (tx, ty) == (x, y)
                for i, depth, _ in items
                if depth == 0
            ]
            self.assertIn(c["selector"]["appearance"], native, c["key"])
        reward = next(c for c in worlds if c.get("completes"))
        self.assertEqual(reward["item_reward"]["item"], "oteryn:item.tibia.i27565")
        self.assertEqual(
            set(reward["achievements"]),
            {"oteryn:achievement/over_the_moon", "oteryn:achievement/drama_in_darama"},
        )
        travel = [c for c in worlds if "/questpc7-grimvale-earned-access-" in c["key"]]
        self.assertEqual(len(travel), 2)
        self.assertTrue(
            all(
                c["storage"]
                == [
                    {
                        "track": grim.ACCESS,
                        "minimum": 1,
                        "maximum": 1,
                        "set": 1,
                        "preserve": True,
                    }
                ]
                and c["teleport"]
                and c["requirements"]["premium"]
                for c in travel
            )
        )


class HeartProgramme(unittest.TestCase):
    def test_six_independent_source_arenas_and_exact_yana_reward(self):
        import questpc7_heart_programme as heart

        worlds, objectives, rewards = heart.build(q.ROOT, q.donor_inputs(), q.PIN)
        self.assertEqual(
            [o["creature"] for o in objectives],
            [
                "oteryn:creature." + n
                for n in [
                    "anomaly",
                    "rupture",
                    "realityquake",
                    "eradicator",
                    "outburst",
                    "world_devourer",
                ]
            ],
        )
        self.assertEqual(len({o["counter"] for o in objectives}), 6)
        self.assertTrue(
            all(
                o["required"] == 1 and o["guardian"]["respawn_ms"] == 60000
                for o in objectives
            )
        )
        lever = next(
            c for c in worlds if c["key"].endswith("/questpc7-heart-destabilizer")
        )
        self.assertEqual(
            lever["selector"]["position"], {"x": 32245, "y": 31244, "floor": -14}
        )
        self.assertEqual(lever["lever"], [8911, 8912])
        self.assertEqual(rewards[0]["npc"], "oteryn:npc.yana")
        self.assertEqual(
            rewards[0]["give"],
            {"item": "oteryn:item.tibia.i22721", "count": 5, "contents": []},
        )
        self.assertTrue(rewards[0]["completes"])
        self.assertEqual(
            rewards[0]["achievement"], "oteryn:achievement/ender_of_the_end"
        )
        self.assertEqual(
            rewards[0]["requirements"],
            {"min_level": 150, "premium": True, "completed_quests": []},
        )

    def test_powerful_learning_binds_only_the_source_named_families_to_native_completion(
        self,
    ):
        import questpc7_knowledge

        rules = [
            r
            for r in questpc7_knowledge.build(q.ROOT, q.donor_inputs(), q.PIN)["rules"]
            if "oteryn:quest.heart_of_destruction_quest" in r["any_completed_quests"]
        ]
        self.assertEqual(
            [(r["family"], r["tier"]) for r in rules], [(1, 3), (11, 3), (12, 3)]
        )
        for rule in rules:
            self.assertEqual(
                rule["any_completed_quests"],
                [
                    "oteryn:quest.heart_of_destruction_quest",
                    "oteryn:quest.forgotten_knowledge_quest",
                ],
            )
            self.assertTrue(
                any(
                    "data-global/npc/yana.lua:185-187:sha256:" in src
                    for src in rule["sources"]
                )
            )
            self.assertTrue(
                any(src.startswith("canonical:") for src in rule["sources"])
            )


class ForgottenProgramme(unittest.TestCase):
    def test_exact_selected_stages_source_terminal_bosses_and_tome_exchange(self):
        import questpc7_forgotten_programme as f

        worlds, objectives, rewards = f.build(q.ROOT, q.donor_inputs(), q.PIN)
        self.assertEqual(len(worlds), 15)
        (gate,) = f.shared_deaths()
        callbacks = {row["key"]: row for row in worlds}
        self.assertTrue(all(callbacks[key]["lever"] for key in gate["mechanisms"]))
        self.assertEqual(
            callbacks[gate["entry"]]["selector"]["position"], gate["portal"]
        )
        encounter = callbacks[f.PREFIX + "lloyd-lever"]["effects"]["encounter"]
        phase = encounter["phase"]["rebirth"]
        self.assertEqual(phase["boss"], encounter["monsters"][0]["creature"])
        self.assertIsNone(callbacks[gate["entry"]]["requirements"])
        self.assertEqual(len(phase["dormant_forms"]), len(encounter["monsters"]) - 1)
        self.assertEqual(
            [r["creature"] for r in objectives],
            [
                "oteryn:creature." + n
                for n in [
                    "lloyd",
                    "lady_tenebris",
                    "the_enraged_thorn_knight",
                    "soul_of_dragonking_zyrtarch",
                    "the_time_guardian",
                    "the_last_lore_keeper",
                ]
            ],
        )
        self.assertEqual([r["stage_value"] for r in objectives], [2, 3, 5, 7, 8, 9])
        self.assertEqual(len({r["counter"] for r in objectives}), 6)
        self.assertTrue(all(r["required"] == 1 for r in objectives))
        tome = next(r for r in worlds if r["key"].endswith("/questpc7-forgotten-tome"))
        self.assertEqual(
            tome["item_reward"],
            {"item": "oteryn:item.tibia.i23986", "count": 1, "contents": []},
        )
        take = next(r for r in rewards if r["key"].endswith("/questpc7-forgotten-tome"))
        self.assertEqual(
            take["take"], [{"item": "oteryn:item.tibia.i23986", "count": 1}]
        )
        self.assertEqual(len(rewards), 10)
        self.assertEqual(sum(r["npc"] == "oteryn:npc.ivalisse" for r in rewards), 4)
        self.assertEqual(
            [
                r["keywords"][0]
                for r in rewards
                if r["npc"] == "oteryn:npc.a_strange_chalice"
            ],
            ["chalice", "daughter", "story", "disguised", "thirsty", "learned"],
        )
        self.assertEqual(
            [r["key"] for r in rewards if r.get("completes")],
            ["oteryn:quest-reward/questpc7-forgotten-complete"],
        )
        self.assertTrue(
            all(
                r["requirements"]
                == {"min_level": 0, "premium": True, "completed_quests": []}
                for r in worlds + rewards
                if r["key"] != gate["entry"]
            )
        )

    def test_every_world_selector_exists_in_retained_native_map(self):
        import sys

        import questpc7_forgotten_programme as f

        sys.path.insert(0, str(q.ROOT / "tools/content-schema/world-authoring"))
        import world_region_codec as codec

        palette = json.loads(
            (q.ROOT / "content/world/placements/index.json").read_bytes()
        )["palette"]
        cache = {}
        worlds, _, _ = f.build(q.ROOT, q.donor_inputs(), q.PIN)
        for c in worlds:
            p = c["selector"]["position"]
            x, y, z = p["x"], p["y"], p["floor"]
            path = (
                f"content/world/placements/region-z{-z:02}-x{x // 256}-y{y // 256}.b3"
            )
            if path not in cache:
                cache[path] = codec.decode_region((q.ROOT / path).read_bytes())[3]
            native = [
                palette[i]["source_item_id"]
                for _, cells in cache[path]
                for tx, ty, _, _, _, items in cells
                if (tx, ty) == (x, y)
                for i, depth, _ in items
                if depth == 0
            ]
            self.assertIn(c["selector"]["appearance"], native, c["key"])
        egg = next(r for r in worlds if r["key"].endswith("/questpc7-forgotten-egg"))
        self.assertEqual(egg["selector"]["appearance"], 4839)

    def test_native_learning_matches_source_families_and_preserves_heart_alternatives(
        self,
    ):
        import questpc7_knowledge

        rules = questpc7_knowledge.build(q.ROOT, q.donor_inputs(), q.PIN)["rules"]
        self.assertEqual(
            [(r["family"], r["tier"]) for r in rules],
            [
                (f, 3)
                for f in [1, 3, 4, 5, 6, 7, 8, 10, 11, 12, 14, 15, 16, 17, 18, 19, 20]
            ],
        )
        for rule in rules:
            expected = ["oteryn:quest.forgotten_knowledge_quest"]
            if rule["family"] in [1, 11, 12]:
                expected.insert(0, "oteryn:quest.heart_of_destruction_quest")
            self.assertEqual(rule["any_completed_quests"], expected)
            self.assertTrue(
                any("data/XML/imbuements.xml:" in s for s in rule["sources"])
            )


class FeasterPrefix(unittest.TestCase):
    def test_norbert_mission_opens_the_death_knell_confirmation_topic(self):
        import questpc7_feaster_programme as feaster

        _, _, rewards = feaster.build(q.ROOT)
        confirmation = next(
            row for row in rewards if row["key"].endswith("-feaster-mission")
        )
        self.assertEqual(
            (
                confirmation["keywords"],
                confirmation["topic"],
                confirmation["next_topic"],
            ),
            (["yes"], 1, 0),
        )
        offer = feaster.mission_offer()
        self.assertEqual(
            (offer["npc"], offer["keywords"], offer["topic"], offer["next_topic"]),
            (confirmation["npc"], ["mission"], 0, confirmation["topic"]),
        )
        self.assertEqual(
            offer["storage"], [feaster.state(feaster.TRACK, -1, -1, -1, True)]
        )

    def test_personal_quota_tool_custody_and_exact_potion_inputs(self):
        import questpc7_feaster_programme as f

        worlds, objectives, rewards = f.build(q.ROOT)
        self.assertEqual((len(worlds), len(objectives), len(rewards)), (13, 0, 4))
        self.assertFalse(any(r.get("completes") for r in worlds + rewards))
        repeated = [r for r in worlds if any(s.get("add") for s in r["storage"])]
        self.assertEqual(
            {r["key"].rsplit("-", 1)[-1] for r in repeated},
            {"sample", "soul", "purify"},
        )
        for row in repeated:
            counters = [s for s in row["storage"] if s.get("add")]
            self.assertEqual(len(counters), 1)
            state = counters[0]
            self.assertEqual(
                (state["minimum"], state["maximum"], state["set"], state["add"]),
                (0, 19, 20, 1),
            )
            self.assertEqual(
                row["activation"],
                {"track": state["track"], "minimum": 0, "maximum": 19},
            )
            self.assertTrue(row["requirements"]["owned_items"])
        apparatus = next(r for r in worlds if r["key"].endswith("-apparatus"))
        self.assertEqual(
            apparatus["item_on_target"]["item"], "oteryn:item.tibia.i32602"
        )
        self.assertEqual(apparatus["offerings"][0]["item"], "oteryn:item.tibia.i3661")
        self.assertEqual(apparatus["item_reward"]["item"], "oteryn:item.tibia.i32584")
        self.assertEqual(
            [r["give"]["item"] for r in rewards if r.get("give")],
            [
                "oteryn:item.tibia.i32582",
                "oteryn:item.tibia.i32225",
                "oteryn:item.tibia.i32226",
            ],
        )
        phase_keys = {
            "oteryn:quest-callback/questpc7-feaster-entry",
            "oteryn:quest-callback/questpc7-feaster-purification-entry",
        }
        for row in worlds + rewards:
            if row["key"] in phase_keys:
                self.assertEqual(row["minimum_level"], 250)
                self.assertEqual(row["admission"], {"premium": True})
                self.assertTrue(row["requires_world_admission"])
                self.assertNotIn("requirements", row)
            else:
                self.assertTrue(
                    row["requirements"]["min_level"] == 250
                    and row["requirements"]["premium"]
                )

    def test_anchored_props_have_ground_only_source_constructors(self):
        import questpc7_props

        props = questpc7_props.build(q.ROOT)["props"]
        packet = json.loads(
            (
                q.ROOT
                / "tools/content-schema/native-gameplay/qengine-reward-item-profiles.json"
            ).read_bytes()
        )
        profiles = {
            r["production_definition"]["production_key"]: r for r in packet["records"]
        }
        self.assertEqual(len(props), 6)
        for prop in props:
            row = profiles[prop["item"]]
            self.assertEqual(
                row["admission"],
                {
                    "materializable": True,
                    "stack_class": "NonStackable",
                    "legal_destinations": ["Ground"],
                },
            )
            for field in ["movable", "pickupable"]:
                self.assertEqual(
                    row["semantics"]["physical"]["value"][field],
                    {"state": "KNOWN", "value": False},
                )


class FeasterRouteOwnership(unittest.TestCase):
    KEYS = frozenset(
        {
            "oteryn:quest-callback/questpc7-feaster-entry",
            "oteryn:quest-callback/questpc7-feaster-purification-entry",
        }
    )
    SHARD = "content/quests/definitions/quests-00100-00199.json"
    PHASE_OUTPUT = "content/quests/world-callbacks/feaster-phase-routes.json"

    def test_phase_entries_replay_the_complete_accepted_contract(self):
        import questpc7_feaster_programme as feaster

        worlds, objectives, rewards = feaster.build(q.ROOT)
        expected = json.loads((q.ROOT / self.PHASE_OUTPUT).read_bytes())["callbacks"]
        self.assertEqual([row for row in worlds if row["key"] in self.KEYS], expected)
        self.assertEqual((len(worlds), len(objectives), len(rewards)), (13, 0, 4))
        original = json.loads(
            (q.ROOT / "content/quests/questpc7-world-callbacks.json").read_bytes()
        )["callbacks"]
        self.assertEqual(
            [row for row in worlds if row["key"] not in self.KEYS],
            [
                row
                for row in original
                if row["quest"] == feaster.QUEST and row["key"] not in self.KEYS
            ],
        )

    def build_changed_shard(self, change):
        from pathlib import Path
        from tempfile import TemporaryDirectory

        import questpc7_feaster_programme as feaster

        document = json.loads((q.ROOT / self.SHARD).read_bytes())
        change(document)
        with TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / self.SHARD
            path.parent.mkdir(parents=True)
            path.write_text(json.dumps(document, ensure_ascii=False), encoding="utf-8")
            return feaster.build(root)

    def test_reviewed_overlay_preserves_the_historical_route_witness(self):
        import questpc7_feaster_programme as feaster
        from quest_data_reconcile import restore

        def remove_overlay(document):
            definition = next(
                row["definition"]
                for row in document["records"]
                if row["definition"]["identity"]["key"] == feaster.QUEST
            )
            self.assertTrue(definition["data_reconciliation"]["resolutions"])
            restore(definition)

        baseline_worlds, _, baseline_rewards = self.build_changed_shard(remove_overlay)
        worlds, _, rewards = feaster.build(q.ROOT)
        for baseline, reconciled in zip(
            baseline_worlds + baseline_rewards, worlds + rewards, strict=True
        ):
            if baseline["key"] in self.KEYS:
                self.assertEqual(reconciled, baseline)
            else:
                self.assertNotEqual(reconciled["sources"][0], baseline["sources"][0])
                self.assertEqual(
                    dict(reconciled, sources=baseline["sources"]), baseline
                )

    def test_full_definition_drift_cannot_inherit_the_historical_witness(self):
        import questpc7_feaster_programme as feaster

        for mutation in (
            "later_stage",
            "display_name",
            "revision",
            "requirements",
            "requirement_type",
        ):
            with self.subTest(mutation=mutation):

                def change(document, mutation=mutation):
                    definition = next(
                        row["definition"]
                        for row in document["records"]
                        if row["definition"]["identity"]["key"] == feaster.QUEST
                    )
                    if mutation == "later_stage":
                        definition["oteryn_recipe"]["payload"]["recipe"]["stages"][-1][
                            "count"
                        ] += 1
                    elif mutation == "display_name":
                        definition["display_name"] = "Changed Feaster definition"
                    elif mutation == "revision":
                        definition["identity"]["revision"] = "quest-r2"
                    elif mutation == "requirements":
                        definition["requirements"]["min_level"] += 1
                    else:
                        definition["requirements"]["premium"] = 1

                with self.assertRaisesRegex(
                    ValueError, "QUESTPC7_FEASTER_DEFINITION_DRIFT"
                ):
                    self.build_changed_shard(change)

    def test_neighbor_change_keeps_only_the_two_historical_route_witnesses(self):
        import questpc7_feaster_programme as feaster

        before, _, before_rewards = feaster.build(q.ROOT)

        def change(document):
            neighbor = next(
                row["definition"]
                for row in document["records"]
                if row["definition"]["identity"]["key"] != feaster.QUEST
            )
            neighbor["display_name"] = "Unrelated neighboring definition"

        after, _, after_rewards = self.build_changed_shard(change)
        for old, new in zip(
            before + before_rewards, after + after_rewards, strict=True
        ):
            if old["key"] in self.KEYS:
                self.assertEqual(new, old)
            else:
                self.assertNotEqual(new["sources"][0], old["sources"][0])
                new = copy.deepcopy(new)
                new["sources"] = old["sources"]
                self.assertEqual(new, old)

    def test_integration_preserves_120_callbacks_under_two_disjoint_owners(self):
        from types import SimpleNamespace
        from unittest.mock import Mock, patch

        import questpc7_feaster_programme as feaster
        import questpc7_integration as integration

        original = json.loads(
            (q.ROOT / "content/quests/questpc7-world-callbacks.json").read_bytes()
        )["callbacks"]
        unrelated = [row for row in original if row["quest"] != feaster.QUEST]
        # merge base 107, q115 train 1 +64, q115 train 3 +55 (non-Feaster
        # rows of questpc7-world-callbacks.json, counted at each head).
        # The four Grave Danger boss levers and the crackler room lever add five,
        # the Scarlett alcove wall one, the Grave Danger ways back thirteen,
        # the eighth Hero of Rathleton lava machine one.
        self.assertEqual(len(unrelated), 246)
        worlds, _, _ = feaster.build(q.ROOT)
        worlds = unrelated + worlds
        unchanged = copy.deepcopy(worlds)
        planned_props = {"content/world/placements/index.json": b"fixture index"}
        modules = {
            "questpc7_knowledge": SimpleNamespace(
                build=Mock(return_value={"schema": 1, "rules": []})
            ),
            "questpc7_props": SimpleNamespace(outputs=Mock(return_value=planned_props)),
            "questpc7_smith_programme": SimpleNamespace(placements=Mock()),
        }
        loader = Mock(side_effect=lambda name, path: modules[name])
        with patch("questpc7_index_witness.rebind") as rebind:
            result = integration.outputs(
                q.ROOT, {}, "fixture pin", loader, (worlds, [], [], [])
            )
        rebind.assert_called_once_with(q.ROOT, worlds, planned_props)
        main = json.loads(result["content/quests/questpc7-world-callbacks.json"])[
            "callbacks"
        ]
        phase = json.loads(result[self.PHASE_OUTPUT])["callbacks"]
        # The 246 unrelated rows plus the 11 Feaster world callbacks.
        self.assertEqual((len(main), len(phase)), (257, 2))
        self.assertEqual(
            main, [row for row in unchanged if row["key"] not in self.KEYS]
        )
        self.assertEqual(phase, [row for row in unchanged if row["key"] in self.KEYS])
        main_keys = {row["key"] for row in main}
        phase_keys = {row["key"] for row in phase}
        self.assertEqual(phase_keys, self.KEYS)
        self.assertTrue(main_keys.isdisjoint(phase_keys))
        # The 257 main rows plus the 2 phase rows, all keys distinct.
        self.assertEqual(len(main_keys | phase_keys), 259)
        self.assertEqual(worlds, unchanged)
        self.assertEqual(
            result["content/world/placements/index.json"], b"fixture index"
        )

    def test_missing_or_duplicate_phase_owner_stops_before_other_producers(self):
        from unittest.mock import Mock

        import questpc7_feaster_programme as feaster
        import questpc7_integration as integration

        worlds, _, _ = feaster.build(q.ROOT)
        for key in sorted(self.KEYS):
            for mutation in ("missing", "duplicate"):
                with self.subTest(key=key, mutation=mutation):
                    rows = copy.deepcopy(worlds)
                    if mutation == "missing":
                        rows = [row for row in rows if row["key"] != key]
                    else:
                        rows.append(
                            copy.deepcopy(
                                next(row for row in rows if row["key"] == key)
                            )
                        )
                    loader = Mock()
                    with self.assertRaisesRegex(
                        ValueError, "QUESTPC7_FEASTER_PHASE_OWNERSHIP_DRIFT"
                    ):
                        integration.outputs(
                            q.ROOT, {}, "fixture pin", loader, (rows, [], [], [])
                        )
                    loader.assert_not_called()
